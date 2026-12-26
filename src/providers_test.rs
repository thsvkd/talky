//! No real keys: each request is captured by a local server and answered with
//! the example response from the provider's reference.
use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
};

/// Answer the requests in order and hand back what was received.
fn mock(replies: Vec<(u16, V)>) -> (String, mpsc::Receiver<String>) {
    mock_after(Duration::ZERO, replies)
}
fn mock_after(delay: Duration, replies: Vec<(u16, V)>) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for (status, body) in replies {
            let (mut socket, _) = listener.accept().unwrap();
            let (mut got, mut buf) = (vec![], [0; 8192]);
            loop {
                let n = socket.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_ascii_lowercase();
                let Some(head) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let length = text
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .map_or(0, |l| l.trim().parse().unwrap());
                if n == 0 || got.len() >= head + 4 + length {
                    break;
                }
            }
            tx.send(String::from_utf8_lossy(&got).into_owned()).unwrap();
            thread::sleep(delay);
            let body = body.to_string();
            write!(socket, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    (base, rx)
}
fn server(provider: &str, base: String) -> Server {
    let p = find(STT, provider).unwrap();
    Server {
        stt_provider: provider.into(),
        stt_base: base,
        stt_key: "KEY".into(),
        stt_secret: "SECRET".into(),
        stt_model: if p.model.is_empty() {
            "my-model".into()
        } else {
            p.model.into()
        },
        llm_provider: "off".into(),
        ..Default::default()
    }
}
fn words() -> Vec<String> {
    vec!["토키".into(), "Talky".into()]
}
fn run(s: &Server) -> Result<String> {
    transcribe(&Client::new(), s, &Mutex::new(None), &[0; 1600], &words())
}
fn has(request: &str, parts: &[&str]) {
    let lower = request.to_ascii_lowercase();
    for part in parts {
        assert!(
            lower.contains(&part.to_ascii_lowercase()),
            "missing {part:?} in\n{request}"
        );
    }
}
fn field(name: &str, value: &str) -> String {
    format!("name=\"{name}\"\r\n\r\n{value}")
}

#[test]
fn single_request_services() {
    let plain = json!({"text":" 안녕 "});
    let cases: Vec<(&str, V, Vec<String>)> = vec![
        ("custom", plain.clone(), vec!["POST /audio/transcriptions ".into(), "authorization: Bearer KEY".into(), field("model", "my-model"), field("language", "ko"), field("response_format", "json")]),
        ("openai", plain.clone(), vec!["POST /audio/transcriptions ".into(), field("model", "gpt-transcribe"), field("languages[]", "ko"), field("keywords[]", "토키")]),
        ("groq", plain.clone(), vec![field("model", "whisper-large-v3-turbo"), field("language", "ko"), field("prompt", "토키, Talky")]),
        ("together", plain.clone(), vec![field("model", "openai/whisper-large-v3"), field("language", "ko")]),
        ("mistral", plain.clone(), vec![field("model", "voxtral-mini-transcribe-latest"), field("context_bias", "Talky")]),
        ("deepgram", json!({"results":{"channels":[{"alternatives":[{"transcript":"안녕"}]}]}}), vec!["POST /listen?model=nova-3&language=ko&smart_format=true&mip_opt_out=true&keyterm=%ED%86%A0%ED%82%A4&keyterm=Talky ".into(), "authorization: Token KEY".into(), "content-type: audio/wav".into(), "RIFF".into()]),
        ("elevenlabs", plain.clone(), vec!["POST /speech-to-text ".into(), "xi-api-key: KEY".into(), field("model_id", "scribe_v3"), field("language_code", "kor"), field("tag_audio_events", "false")]),
        ("assemblyai", plain.clone(), vec!["POST /v1/transcribe ".into(), "authorization: KEY".into(), "x-aai-model: universal-3-6-pro".into(), "\"language_codes\":[\"ko\"]".into(), "name=\"audio\"; filename=\"input.wav\"".into()]),
        ("gemini", json!({"candidates":[{"content":{"parts":[{"audioTranscription":{"text":"안녕"}}]}}]}), vec!["POST /models/gemini-transcribe-1:generateContent ".into(), "x-goog-api-key: KEY".into(), "\"languageCodes\":[\"ko-KR\"]".into(), "\"mimeType\":\"audio/wav\"".into(), "\"customVocabulary\"".into()]),
        ("azure", json!({"combinedPhrases":[{"text":"안녕"}]}), vec!["POST /speechtotext/transcriptions:transcribe?api-version=2025-10-15 ".into(), "ocp-apim-subscription-key: KEY".into(), "name=\"audio\"".into(), "name=\"definition\"".into(), "\"profanityFilterMode\":\"None\"".into()]),
        ("clova", json!({"result":"COMPLETED","text":"안녕"}), vec!["POST /recognizer/upload ".into(), "x-clovaspeech-api-key: KEY".into(), "name=\"media\"".into(), "\"completion\":\"sync\"".into(), "\"words\":\"토키,Talky\"".into()]),
    ];
    for (provider, reply, expect) in cases {
        let (base, rx) = mock(vec![(200, reply)]);
        assert_eq!(run(&server(provider, base)).unwrap(), "안녕", "{provider}");
        let request = rx.recv().unwrap();
        has(
            &request,
            &expect.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        if provider == "assemblyai" {
            assert!(request.find("name=\"config\"") < request.find("name=\"audio\""));
        }
    }
}

#[test]
fn rtzr_authenticates_submits_and_polls() {
    let (base, rx) = mock(vec![
        (
            200,
            json!({"access_token":"JWT","expire_at":4_000_000_000u64}),
        ),
        (200, json!({"id":"abc"})),
        (502, json!({})),
        (200, json!({"status":"transcribing"})),
        (
            200,
            json!({"status":"completed","results":{"utterances":[{"msg":"안녕"},{"msg":"하세요"}]}}),
        ),
    ]);
    assert_eq!(run(&server("rtzr", base)).unwrap(), "안녕 하세요");
    has(
        &rx.recv().unwrap(),
        &["POST /authenticate ", "client_id=KEY&client_secret=SECRET"],
    );
    let submit = rx.recv().unwrap();
    has(
        &submit,
        &[
            "POST /transcribe ",
            "authorization: Bearer JWT",
            "\"model_name\":\"sommers\"",
            "토키",
        ],
    );
    // The default model takes Hangul keywords only.
    assert!(!submit.contains("\"Talky\""));
    has(&rx.recv().unwrap(), &["GET /transcribe/abc "]);
}

#[test]
fn keywords_follow_the_model_rules() {
    assert!(rtzr_keyword("토키 앱", "sommers"));
    assert!(!rtzr_keyword("Talky", "sommers"));
    assert!(rtzr_keyword("Talky2", "whisper"));
    assert!(!rtzr_keyword("C++", "whisper"));
    assert!(!rtzr_keyword(&"가".repeat(21), "whisper"));
}

#[test]
fn errors_and_silence() {
    let (base, _rx) = mock(vec![(401, json!({"error":"no"}))]);
    assert!(run(&server("groq", base))
        .unwrap_err()
        .to_string()
        .contains("API 키"));
    let (base, _rx) = mock(vec![(
        400,
        json!({"error":{"details":[{"reason":"API_KEY_INVALID"}]}}),
    )]);
    assert!(run(&server("gemini", base))
        .unwrap_err()
        .to_string()
        .contains("API 키"));
    // A server error is retried once.
    let (base, rx) = mock(vec![(500, json!({})), (200, json!({"text":"안녕"}))]);
    assert_eq!(run(&server("openai", base)).unwrap(), "안녕");
    assert_eq!(rx.iter().count(), 2);
    for (provider, silent) in [
        ("openai", json!({"text":""})),
        (
            "deepgram",
            json!({"results":{"channels":[{"alternatives":[]}]}}),
        ),
        ("gemini", json!({"candidates":[{"finishReason":"STOP"}]})),
        ("azure", json!({"combinedPhrases":[]})),
    ] {
        let (base, _rx) = mock(vec![(200, silent)]);
        let error = run(&server(provider, base)).unwrap_err().to_string();
        assert!(
            error.contains("음성을 찾을 수 없습니다"),
            "{provider}: {error}"
        );
    }
    let (base, _rx) = mock(vec![(200, json!({"result":"FAILED"}))]);
    assert!(run(&server("clova", base)).is_err());
}

#[test]
fn chat_bodies_match_each_service() {
    let body = |p: &str, m: &str| chat_body(p, m, 100, json!([]));
    assert_eq!(body("openai", "m")["max_completion_tokens"], 100);
    assert_eq!(body("openai", "m")["reasoning_effort"], "none");
    assert_eq!(
        body("groq", "openai/gpt-oss-20b")["max_completion_tokens"],
        612
    );
    assert!(body("gemini", "m").get("temperature").is_none());
    for hosted in ["openai", "groq", "mistral", "gemini"] {
        assert!(body(hosted, "m").get("chat_template_kwargs").is_none());
    }
    assert_eq!(
        body("custom", "m")["chat_template_kwargs"]["enable_thinking"],
        false
    );
}

#[test]
#[ignore = "Calls every hosted service with a made-up key (network)"]
fn real_endpoints_reject_a_fake_key() {
    // CLOVA's address is issued per account, so it is not probed here.
    let azure = find(STT, "azure").unwrap();
    for p in STT.iter().filter(|p| !p.base.is_empty()).chain([azure]) {
        let base = if p.id == "azure" {
            "https://koreacentral.api.cognitive.microsoft.com"
        } else {
            p.base
        };
        let s = server(p.id, base.into());
        let error = run(&s).unwrap_err().to_string();
        println!("{}: {error}", p.id);
        // An address or method mistake gives 404 or 405, not an auth refusal.
        assert!(error.contains("API 키"), "{}: {error}", p.id);
        let ok = check(&Client::new(), &s, &Mutex::new(None));
        println!("{}: check {ok:?}", p.id);
        assert!(!ok.unwrap_or(false), "{}", p.id);
    }
    for p in LLM.iter().filter(|p| !p.base.is_empty()) {
        let r = Client::new()
            .post(format!("{}/chat/completions", p.base))
            .bearer_auth("invalid-key-for-probe")
            .json(&chat_body(
                p.id,
                p.model,
                100,
                json!([{"role":"user","content":"x"}]),
            ))
            .send()
            .unwrap();
        let status = r.status().as_u16();
        println!("{} chat: {status}", p.id);
        let body = r.text().unwrap();
        // Gemini's compatible path names the problem only in the message.
        assert!(
            auth_error(status, &body) || body.contains("valid API key"),
            "{}: {status} {body}",
            p.id
        );
    }
}

/// A home server that has to load the correction model first takes about 8 s.
#[test]
fn correction_waits_for_a_model_to_load() {
    let reply = json!({"choices":[{"finish_reason":"stop","message":{"content":"내일 회의는 세 시에 시작합니다."}}]});
    let (base, _rx) = mock_after(Duration::from_secs(8), vec![(200, reply)]);
    let api = crate::api::Api::new(Server {
        llm_provider: "custom".into(),
        llm_base: base,
        small: "small".into(),
        ..server("custom", "http://127.0.0.1:9".into())
    })
    .unwrap();
    let (text, state) = api.correct(
        "내일 회의는 세 시에 시작합니다",
        &json!({"kind":"safe","model":"small","prompt":""}),
        &json!({"words":[],"pairs":[]}),
    );
    assert_eq!(
        (text.as_str(), state),
        ("내일 회의는 세 시에 시작합니다.", "교정 완료")
    );
}
