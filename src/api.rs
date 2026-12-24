use crate::{audio, server::Server};
use anyhow::{ensure, Context, Result};
use regex::Regex;
use reqwest::blocking::{
    multipart::{Form, Part},
    Client,
};
use serde_json::{json, Value as V};
use std::{sync::Arc, thread, time::Duration};
#[derive(Clone)]
pub struct Api(Client, pub Arc<Server>);
impl Api {
    pub fn new(server: Server) -> Result<Self> {
        Ok(Self(server.client()?, Arc::new(server)))
    }
    pub fn verify(&self) -> Result<bool> {
        let r: V = self
            .0
            .get(self.1.endpoint("models"))
            .timeout(Duration::from_secs(7))
            .send()?
            .error_for_status()?
            .json()?;
        Ok([self.1.small.as_str(), self.1.speech.as_str()]
            .iter()
            .all(|x| {
                r["data"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|v| v["id"] == *x))
            }))
    }
    pub fn transcribe(&self, samples: &[i16]) -> Result<String> {
        let b = audio::wav(samples);
        for attempt in 0..2 {
            let form = Form::new()
                .part(
                    "file",
                    Part::bytes(b.clone())
                        .file_name("input.wav")
                        .mime_str("audio/wav")?,
                )
                .text("model", self.1.speech.clone())
                .text("language", "ko")
                .text("response_format", "json");
            match self
                .0
                .post(self.1.endpoint("audio/transcriptions"))
                .multipart(form)
                .send()
                .and_then(|v| v.error_for_status())
            {
                Ok(r) => {
                    let data: V = r.json()?;
                    let text = data["text"].as_str().context("전사 응답 오류")?.trim();
                    ensure!(!text.is_empty(), "음성을 찾을 수 없습니다.");
                    return Ok(text.into());
                }
                Err(e)
                    if attempt == 0
                        && e.status()
                            .is_none_or(|n| n.as_u16() == 429 || n.is_server_error()) =>
                {
                    thread::sleep(Duration::from_millis(450))
                }
                Err(e) => anyhow::bail!(
                    "전사 서버 연결 실패 {}",
                    e.status().map(|x| x.to_string()).unwrap_or_default()
                ),
            }
        }
        anyhow::bail!("전사 실패")
    }
    fn chat(&self, text: &str, mode: &V, cfg: &V) -> Result<String> {
        let words = cfg["words"]
            .as_array()
            .context("용어 사전")?
            .iter()
            .filter_map(V::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let prompt = format!(
            "{}\n참고 표기\n{}",
            mode["prompt"].as_str().unwrap_or_default(),
            words
        );
        let n = text.chars().count();
        let body = json!({"temperature":0,"model":if mode["model"]=="big" {&self.1.big}else{&self.1.small},"max_tokens":4096.min(96+n*2),"chat_template_kwargs":{"enable_thinking":false},"messages":[{"role":"system","content":prompt},{"role":"user","content":format!("<transcript>{text}</transcript>")}]});
        let data: V = self
            .0
            .post(self.1.endpoint("chat/completions"))
            .timeout(Duration::from_secs(24.min(4 + n as u64 / 100)))
            .json(&body)
            .send()?
            .error_for_status()?
            .json()?;
        let ch = &data["choices"][0];
        ensure!(ch["finish_reason"] == "stop", "미완료");
        Ok(normalize(
            ch["message"]["content"]
                .as_str()
                .context("교정 오류")?
                .trim(),
        ))
    }
    pub fn correct(&self, raw: &str, m: &V, cfg: &V) -> (String, &'static str) {
        if m["kind"] == "raw" {
            return (raw.into(), "원문");
        }
        let text = normalize(raw);
        let (out, state) = if m["kind"] == "quick" {
            (text, "용어 적용")
        } else if text.chars().count() < 6 {
            (text, "짧은 입력")
        } else {
            match self.chat(&text, m, cfg) {
                Ok(t) if !t.is_empty() && (m["kind"] == "free" || safe(&text, &t)) => {
                    (t, "교정 완료")
                }
                Ok(_) => (text, "원문 보호"),
                Err(_) => (text, "교정 실패 · 원문 사용"),
            }
        };
        (apply_pairs(out, &cfg["pairs"]), state)
    }
}
fn apply_pairs(mut s: String, pairs: &V) -> String {
    if let Some(a) = pairs.as_array() {
        let mut rules = a
            .iter()
            .filter_map(|p| Some((p[0].as_str()?, p[1].as_str()?)))
            .filter(|(a, _)| !a.is_empty())
            .collect::<Vec<_>>();
        rules.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
        if rules.is_empty() {
            return s;
        }
        let pat = format!(
            r"(?i)(^|[^\w])({})(은|는|이|가|을|를|로|의|와|과|도|랑|에서|에)?\b",
            rules
                .iter()
                .map(|(k, _)| regex::escape(k))
                .collect::<Vec<_>>()
                .join("|")
        );
        if let Ok(re) = Regex::new(&pat) {
            s = re
                .replace_all(&s, |c: &regex::Captures| {
                    let to = rules
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&c[2]))
                        .map(|(_, v)| *v)
                        .unwrap_or(&c[2]);
                    format!("{}{}{}", &c[1], to, c.get(3).map_or("", |v| v.as_str()))
                })
                .into_owned();
        }
    }
    s
}
fn normalize(raw: &str) -> String {
    let mut s = raw.trim().replace("했잖아.", "했잖아?");
    if ["전사", "음성", "ASR", "모델", "LLM"]
        .iter()
        .any(|x| s.contains(x))
    {
        s = Regex::new(r"코(?:이어|이|히어|히어어)\s*2\.0")
            .unwrap()
            .replace_all(&s, "Cohere 2.0")
            .into_owned();
    }
    s = Regex::new(r"(?:트랜스크립트|트랜스크라이브)\s*(?:그\s*)?2\.0")
        .unwrap()
        .replace_all(&s, "Transcribe 2.0")
        .into_owned();
    s=Regex::new(r"(GPT|ChatGPT|Gemini|제미나이)(나|와|랑|하고|,)\s*(?:이제\s*)?클라우드(에서|로|를|랑|와|[ ,.?]|$)").unwrap().replace_all(&s,"$1$2 Claude$3").into_owned();
    for (from, to) in [
        (r"맥\s*미니", "Mac mini"),
        (r"맥\s*스튜디오", "Mac Studio"),
        ("코덱스", "Codex"),
        ("클로드", "Claude"),
        (r"오픈\s*위스퍼", "OpenWhispr"),
        ("프리캐드", "FreeCAD"),
        ("테일스케일", "Tailscale"),
        (r"오픈\s*AI", "OpenAI"),
        (r"챗\s*지피티", "ChatGPT"),
    ] {
        let re = Regex::new(&format!(
            r"(?i)(^|[^가-힣a-z]){from}($|[\s.,!?은는이가를을와랑도에의로한])"
        ))
        .unwrap();
        s = re.replace_all(&s, format!("${{1}}{to}${{2}}")).into_owned();
    }
    s
}
pub fn safe(a: &str, b: &str) -> bool {
    if b.is_empty()
        || b.chars().count() > a.chars().count() * 145 / 100 + 8
        || b.contains('<') && !a.contains('<')
        || a.matches('?').count() > b.matches('?').count()
    {
        return false;
    }
    for pat in [
        r"\d+",
        r"\b(?:내가|제가|나는|저는|절대|안|못)\b",
        r"않|말고|말아|아니|없|금지|빼고|제외",
        r"잖아요?|습니다|세요|주세요|보자|거든요?|해줘|감사합니다|부탁|요",
    ] {
        let re = Regex::new(pat).unwrap();
        if re
            .find_iter(a)
            .map(|x| x.as_str())
            .ne(re.find_iter(b).map(|x| x.as_str()))
        {
            return false;
        }
    }
    fn norm(s: &str) -> String {
        let mut words = s
            .split_whitespace()
            .filter(|w| {
                !matches!(
                    *w,
                    "어" | "음" | "아" | "그" | "저기" | "이제" | "어어" | "어음"
                )
            })
            .collect::<Vec<_>>();
        words.dedup();
        words
            .join("")
            .to_lowercase()
            .chars()
            .filter(|x| x.is_alphanumeric())
            .collect()
    }
    norm(a) == norm(b)
}
#[test]
fn tone() {
    assert!(!safe("했잖아? 넣어보자", "했잖아요. 넣어보겠습니다."));
    assert!(!safe("15번 안 돼", "16번 돼"));
    assert_eq!(
        normalize("맥 미니에서 코이어 2.0 전사했잖아."),
        "Mac mini에서 Cohere 2.0 전사했잖아?"
    );
    assert_eq!(
        apply_pairs("토키를 토키가".into(), &json!([["토키", "Talky"]])),
        "Talky를 Talky가"
    );
}
