//! What differs between hosted services: address, auth, request and response.
//! Contracts come from each provider's API reference (checked 2026-12).
use crate::{audio, server::Server};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::blocking::{
    multipart::{Form, Part},
    Client, RequestBuilder, Response,
};
use serde::Serialize;
use serde_json::{json, Value as V};
use std::{
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

#[derive(Serialize)]
pub struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    /// Empty: the user types the address.
    pub base: &'static str,
    pub model: &'static str,
    pub note: &'static str,
}
const fn p(
    id: &'static str,
    label: &'static str,
    base: &'static str,
    model: &'static str,
    note: &'static str,
) -> Provider {
    Provider {
        id,
        label,
        base,
        model,
        note,
    }
}
const OPENAI: &str = "https://api.openai.com/v1";
const GROQ: &str = "https://api.groq.com/openai/v1";
const TOGETHER: &str = "https://api.together.ai/v1";
const MISTRAL: &str = "https://api.mistral.ai/v1";
const GEMINI: &str = "https://generativelanguage.googleapis.com/v1beta";
const ASSEMBLY: &str = "https://sync.assemblyai.com";

pub const STT: &[Provider] = &[
    p("custom", "직접 입력 (OpenAI 호환)", "", "", ""),
    p("openai", "OpenAI", OPENAI, "gpt-transcribe", ""),
    p("groq", "Groq", GROQ, "whisper-large-v3-turbo", ""),
    p(
        "together",
        "Together AI",
        TOGETHER,
        "openai/whisper-large-v3",
        "",
    ),
    p(
        "mistral",
        "Mistral",
        MISTRAL,
        "voxtral-mini-transcribe-latest",
        "",
    ),
    p(
        "deepgram",
        "Deepgram",
        "https://api.deepgram.com/v1",
        "nova-3",
        "",
    ),
    p(
        "elevenlabs",
        "ElevenLabs",
        "https://api.elevenlabs.io/v1",
        "scribe_v3",
        "",
    ),
    p(
        "assemblyai",
        "AssemblyAI",
        ASSEMBLY,
        "universal-3-6-pro",
        "",
    ),
    p(
        "gemini",
        "Google Gemini",
        GEMINI,
        "gemini-transcribe-1",
        "API 키는 Google AI Studio에서 만드세요.",
    ),
    p(
        "azure",
        "Azure AI Speech",
        "",
        "",
        "리소스의 키와 엔드포인트를 입력하세요. 무료(F0) 요금제는 지원되지 않습니다.",
    ),
    p(
        "clova",
        "NAVER CLOVA Speech",
        "",
        "",
        "장문 인식 도메인의 Invoke URL과 Secret Key를 입력하세요.",
    ),
    p(
        "rtzr",
        "리턴제로 RTZR",
        "https://openapi.vito.ai/v1",
        "sommers",
        "Client ID와 Client Secret을 입력하세요.",
    ),
];
pub const LLM: &[Provider] = &[
    p("off", "교정 안 함", "", "", ""),
    p("custom", "직접 입력 (OpenAI 호환)", "", "", ""),
    p("openai", "OpenAI", OPENAI, "gpt-6-luna", ""),
    p("groq", "Groq", GROQ, "openai/gpt-oss-20b", ""),
    p("together", "Together AI", TOGETHER, "Qwen/Qwen3.5-9B", ""),
    p("mistral", "Mistral", MISTRAL, "mistral-small-latest", ""),
    p(
        "gemini",
        "Google Gemini",
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "gemini-helium",
        "",
    ),
];

pub fn find(list: &'static [Provider], id: &str) -> Result<&'static Provider> {
    list.iter()
        .find(|p| p.id == id)
        .context("지원하지 않는 서비스입니다.")
}

/// Vocabulary terms that fit the given limits.
fn terms(words: &[String], count: usize, chars: usize) -> Vec<&str> {
    let mut used = 0;
    words
        .iter()
        .map(|w| w.trim())
        .filter(|w| !w.is_empty() && !w.contains(['<', '>', '\r', '\n', ',']))
        .take(count)
        .take_while(|w| {
            used += w.chars().count() + 2;
            used <= chars
        })
        .collect()
}
/// RTZR's keyword rules: 20 characters; sommers reads Hangul only.
fn rtzr_keyword(w: &str, model: &str) -> bool {
    w.chars().count() <= 20
        && w.chars().all(|c| {
            ('가'..='힣').contains(&c)
                || c == ' '
                || model != "sommers" && c.is_ascii_alphanumeric()
        })
}
fn wav_part(wav: Vec<u8>) -> Result<Part> {
    Ok(Part::bytes(wav)
        .file_name("input.wav")
        .mime_str("audio/wav")?)
}
fn json_part(v: V) -> Result<Part> {
    Ok(Part::text(v.to_string()).mime_str("application/json")?)
}
/// Also how a file transcription recognises a silent part.
pub const NO_SPEECH: &str = "음성을 찾을 수 없습니다.";
pub fn auth_error(status: u16, body: &str) -> bool {
    matches!(status, 401 | 403) || status == 400 && body.contains("API_KEY_INVALID")
}
fn fail(status: u16, body: &str) -> anyhow::Error {
    if auth_error(status, body) {
        anyhow::anyhow!("API 키를 확인하세요. ({status})")
    } else {
        anyhow::anyhow!("전사 서버 연결 실패 {status}")
    }
}

fn request(c: &Client, s: &Server, wav: Vec<u8>, words: &[String]) -> Result<RequestBuilder> {
    let (base, key, model) = (&s.stt_base, s.stt_key.as_str(), s.stt_model.clone());
    let url = |path: &str| format!("{base}/{path}");
    Ok(match s.stt_provider.as_str() {
        "custom" | "openai" | "groq" | "together" | "mistral" => {
            let mut form = Form::new()
                .part("file", wav_part(wav)?)
                .text("model", model.clone());
            form = if s.stt_provider == "openai" && model.starts_with("gpt-transcribe") {
                form.text("languages[]", "ko")
            } else {
                form.text("language", "ko")
            };
            // Mistral documents no response_format.
            if s.stt_provider != "mistral" {
                form = form.text("response_format", "json");
            }
            match s.stt_provider.as_str() {
                "openai" if model.starts_with("gpt-transcribe") => {
                    for w in terms(words, 100, 2000) {
                        form = form.text("keywords[]", w.to_owned());
                    }
                }
                "groq" | "together" => {
                    let hint = terms(words, 100, 150).join(", ");
                    if !hint.is_empty() {
                        form = form.text("prompt", hint);
                    }
                }
                "mistral" => {
                    for w in terms(words, 100, 2000) {
                        form = form.text("context_bias", w.to_owned());
                    }
                }
                _ => {}
            }
            let r = c.post(url("audio/transcriptions")).multipart(form);
            if key.is_empty() {
                r
            } else {
                r.bearer_auth(key)
            }
        }
        "deepgram" => {
            let mut query = vec![
                ("model", model.as_str()),
                ("language", "ko"),
                ("smart_format", "true"),
                ("mip_opt_out", "true"),
            ];
            if model.starts_with("nova-3") {
                query.extend(terms(words, 50, 400).into_iter().map(|w| ("keyterm", w)));
            }
            c.post(url("listen"))
                .query(&query)
                .header("Authorization", format!("Token {key}"))
                .header("Content-Type", "audio/wav")
                .body(wav)
        }
        // No keyterms here: ElevenLabs charges extra for them.
        "elevenlabs" => c
            .post(url("speech-to-text"))
            .header("xi-api-key", key)
            .multipart(
                Form::new()
                    .text("model_id", model)
                    .text("language_code", "kor")
                    .text("tag_audio_events", "false")
                    .part("file", wav_part(wav)?),
            ),
        "assemblyai" => {
            let mut config = json!({"language_codes":["ko"]});
            let hints = terms(words, 100, 8000);
            if !hints.is_empty() {
                config["keyterms_prompt"] = json!(hints);
            }
            // The API requires the config part before the audio.
            c.post(url("v1/transcribe"))
                .header("Authorization", key)
                .header("X-AAI-Model", model)
                .multipart(
                    Form::new()
                        .part("config", json_part(config)?)
                        .part("audio", wav_part(wav)?),
                )
        }
        "gemini" => {
            let mut config = json!({"languageCodes":["ko-KR"]});
            let hints = terms(words, 1000, 20_000);
            if !hints.is_empty() {
                config["customVocabulary"] = json!(hints);
            }
            c.post(url(&format!("models/{model}:generateContent")))
                .header("x-goog-api-key", key)
                .json(&json!({
                    "contents":[{"parts":[{"inlineData":{"mimeType":"audio/wav","data":STANDARD.encode(wav)}}]}],
                    "generationConfig":{"audioTranscriptionConfig":config}
                }))
        }
        "azure" => {
            let mut def = json!({"locales":["ko-KR"],"profanityFilterMode":"None"});
            let hints = terms(words, 500, 20_000);
            if !hints.is_empty() {
                def["phraseList"] = json!({"phrases":hints});
            }
            c.post(url(
                "speechtotext/transcriptions:transcribe?api-version=2025-10-15",
            ))
            .header("Ocp-Apim-Subscription-Key", key)
            .multipart(
                Form::new()
                    .part("audio", wav_part(wav)?)
                    .part("definition", json_part(def)?),
            )
        }
        "clova" => {
            let mut params = json!({"language":"ko-KR","completion":"sync","fullText":true,
                "wordAlignment":false,"diarization":{"enable":false}});
            let hints = terms(words, 500, 5000);
            if !hints.is_empty() {
                params["boostings"] = json!([{"words":hints.join(",")}]);
            }
            c.post(url("recognizer/upload"))
                .header("X-CLOVASPEECH-API-KEY", key)
                .multipart(
                    Form::new()
                        .part("media", wav_part(wav)?)
                        .part("params", json_part(params)?),
                )
        }
        other => bail!("지원하지 않는 전사 서비스: {other}"),
    })
}

/// The transcript. Silence is an empty string, so only a malformed reply is an error.
fn text(provider: &str, r: &V) -> Result<String> {
    let found = match provider {
        "deepgram" => {
            ensure!(r["results"]["channels"].is_array(), "전사 응답 오류");
            r["results"]["channels"][0]["alternatives"][0]["transcript"]
                .as_str()
                .unwrap_or("")
                .to_owned()
        }
        "gemini" => {
            ensure!(
                r["promptFeedback"]["blockReason"].is_null(),
                "서비스가 요청을 거절했습니다."
            );
            r["candidates"][0]["content"]["parts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    p["audioTranscription"]["text"]
                        .as_str()
                        .or_else(|| p["text"].as_str())
                })
                .collect::<Vec<_>>()
                .join(" ")
        }
        "azure" => {
            ensure!(r["combinedPhrases"].is_array(), "전사 응답 오류");
            r["combinedPhrases"][0]["text"]
                .as_str()
                .unwrap_or("")
                .to_owned()
        }
        "clova" => {
            ensure!(r["result"] == "COMPLETED", "전사 응답 오류 {}", r["result"]);
            r["text"].as_str().unwrap_or("").to_owned()
        }
        _ => r["text"].as_str().context("전사 응답 오류")?.to_owned(),
    };
    Ok(found.trim().to_owned())
}

/// Send once, and once more on a transport error, 429 or 5xx.
fn send(build: impl Fn() -> Result<RequestBuilder>) -> Result<Response> {
    for attempt in 0..2 {
        match build()?.send() {
            Ok(r) if r.status().is_success() => return Ok(r),
            Ok(r) => {
                let status = r.status().as_u16();
                if attempt == 1 || status != 429 && status < 500 {
                    return Err(fail(status, &r.text().unwrap_or_default()));
                }
            }
            Err(e) if attempt == 1 => {
                return Err(anyhow::Error::new(e.without_url()).context("전사 서버 연결 실패"))
            }
            Err(_) => {}
        }
        thread::sleep(Duration::from_millis(450));
    }
    bail!("전사 실패")
}

pub fn transcribe(
    c: &Client,
    s: &Server,
    token: &Mutex<Option<(String, u64)>>,
    samples: &[i16],
    words: &[String],
) -> Result<String> {
    let wav = audio::wav(samples);
    let secs = samples.len() as u64 / 16_000;
    let limit = Duration::from_secs(28.max(20 + secs / 2));
    let found = if s.stt_provider == "rtzr" {
        rtzr(c, s, token, wav, words, limit)?
    } else {
        let r: V = send(|| Ok(request(c, s, wav.clone(), words)?.timeout(limit)))?.json()?;
        text(&s.stt_provider, &r)?
    };
    ensure!(!found.is_empty(), NO_SPEECH);
    Ok(found)
}

fn now() -> u64 {
    crate::store::now() as u64
}
/// RTZR trades the client id and secret for a token that lasts six hours.
fn rtzr_token(c: &Client, s: &Server, token: &Mutex<Option<(String, u64)>>) -> Result<String> {
    let mut held = token.lock().unwrap();
    if let Some((t, until)) = held.as_ref() {
        if *until > now() + 60 {
            return Ok(t.clone());
        }
    }
    let r: V = send(|| {
        Ok(c.post(format!("{}/authenticate", s.stt_base)).form(&[
            ("client_id", s.stt_key.as_str()),
            ("client_secret", s.stt_secret.as_str()),
        ]))
    })?
    .json()?;
    let t = r["access_token"]
        .as_str()
        .context("인증 응답 오류")?
        .to_owned();
    *held = Some((t.clone(), r["expire_at"].as_u64().unwrap_or(0)));
    Ok(t)
}
/// RTZR has no synchronous file API: submit, then poll.
fn rtzr(
    c: &Client,
    s: &Server,
    token: &Mutex<Option<(String, u64)>>,
    wav: Vec<u8>,
    words: &[String],
    limit: Duration,
) -> Result<String> {
    let bearer = rtzr_token(c, s, token)?;
    let mut config =
        json!({"model_name":s.stt_model,"language":"ko","use_paragraph_splitter":false});
    let mut hints = terms(words, 500, 20_000);
    hints.retain(|w| rtzr_keyword(w, &s.stt_model));
    if !hints.is_empty() {
        config["keywords"] = json!(hints);
    }
    let r: V = send(|| {
        Ok(c.post(format!("{}/transcribe", s.stt_base))
            .bearer_auth(&bearer)
            .timeout(limit)
            .multipart(
                Form::new()
                    .part("file", wav_part(wav.clone())?)
                    .text("config", config.to_string()),
            ))
    })?
    .json()?;
    let id = r["id"].as_str().context("전사 응답 오류")?.to_owned();
    let deadline = Instant::now() + limit + Duration::from_secs(30);
    let mut wait = Duration::from_millis(800);
    while Instant::now() < deadline {
        thread::sleep(wait);
        // The job keeps running on the server, so a lost poll is not the end.
        let Ok(poll) = c
            .get(format!("{}/transcribe/{id}", s.stt_base))
            .bearer_auth(&bearer)
            .send()
        else {
            continue;
        };
        // Polling too fast is refused; the documented interval is five seconds.
        if poll.status().as_u16() == 429 || poll.status().is_server_error() {
            wait = Duration::from_secs(5);
            continue;
        }
        let status = poll.status().as_u16();
        if !poll.status().is_success() {
            return Err(fail(status, ""));
        }
        let r: V = poll.json()?;
        match r["status"].as_str() {
            Some("completed") => {
                return Ok(r["results"]["utterances"]
                    .as_array()
                    .context("전사 응답 오류")?
                    .iter()
                    .filter_map(|u| u["msg"].as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .trim()
                    .to_owned())
            }
            Some("failed") => bail!("전사 실패"),
            _ => {}
        }
    }
    bail!("전사 시간이 초과됐습니다.")
}

/// Whether the transcription key is accepted, without transcribing where possible.
pub fn check(c: &Client, s: &Server, token: &Mutex<Option<(String, u64)>>) -> Result<bool> {
    let (base, key) = (&s.stt_base, s.stt_key.as_str());
    let get = |url: String| c.get(url).timeout(Duration::from_secs(7));
    let request = match s.stt_provider.as_str() {
        "custom" => {
            let r = get(format!("{base}/models"));
            let r = if key.is_empty() {
                r
            } else {
                r.bearer_auth(key)
            };
            let list: V = r.send()?.error_for_status()?.json()?;
            return Ok(list["data"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v["id"] == s.stt_model.as_str())));
        }
        "openai" | "groq" | "together" | "mistral" => {
            get(format!("{base}/models")).bearer_auth(key)
        }
        "deepgram" => {
            get(format!("{base}/projects")).header("Authorization", format!("Token {key}"))
        }
        "elevenlabs" => get(format!("{base}/user")).header("xi-api-key", key),
        "assemblyai" => {
            let host = if base == ASSEMBLY {
                "https://api.assemblyai.com"
            } else {
                base
            };
            get(format!("{host}/v2/transcript?limit=1")).header("Authorization", key)
        }
        "gemini" => get(format!("{base}/models")).header("x-goog-api-key", key),
        "azure" => get(format!(
            "{base}/speechtotext/transcriptions/locales?api-version=2025-10-15"
        ))
        .header("Ocp-Apim-Subscription-Key", key),
        "rtzr" => {
            *token.lock().unwrap() = None;
            return Ok(rtzr_token(c, s, token).is_ok());
        }
        // CLOVA has no free check: a silent clip tells whether the key passes.
        "clova" => request(c, s, audio::wav(&[0; 16_000]), &[])?.timeout(Duration::from_secs(10)),
        other => bail!("지원하지 않는 전사 서비스: {other}"),
    };
    let r = request.send()?;
    let status = r.status();
    if s.stt_provider == "clova" {
        // A wrong address can answer anything; CLOVA always reports a result.
        return Ok(!matches!(status.as_u16(), 401 | 403)
            && r.text().unwrap_or_default().contains("\"result\""));
    }
    if status.is_success() {
        return Ok(true);
    }
    // A key limited to transcription may not read the account.
    Ok(s.stt_provider == "elevenlabs"
        && matches!(status.as_u16(), 401 | 403)
        && !r.text().unwrap_or_default().contains("invalid_api_key"))
}

/// The correction request: each service accepts different parameters.
pub fn chat_body(provider: &str, model: &str, max: usize, messages: V) -> V {
    let mut body = json!({"model":model,"messages":messages});
    let extra = match provider {
        "openai" => json!({"temperature":0,"reasoning_effort":"none","max_completion_tokens":max}),
        // Reasoning tokens share the budget, so leave room for them.
        "groq" if model.contains("gpt-oss") => json!({"temperature":0,"reasoning_effort":"low",
            "include_reasoning":false,"max_completion_tokens":max + 512}),
        "groq" => json!({"temperature":0,"max_completion_tokens":max}),
        "together" => json!({"temperature":0,"max_tokens":max,"reasoning":{"enabled":false},
            "chat_template_kwargs":{"enable_thinking":false}}),
        "mistral" => json!({"temperature":0,"max_tokens":max,"reasoning_effort":"none"}),
        "gemini" => json!({"reasoning_effort":"minimal"}),
        _ => {
            json!({"temperature":0,"max_tokens":max,"chat_template_kwargs":{"enable_thinking":false}})
        }
    };
    if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        body.extend(extra.clone());
    }
    body
}

#[cfg(test)]
#[path = "providers_test.rs"]
mod tests;
