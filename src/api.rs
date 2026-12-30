use crate::{providers, server::Server};
use anyhow::{ensure, Context, Result};
use regex::Regex;
use reqwest::blocking::Client;
use serde_json::{json, Value as V};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
#[derive(Clone)]
pub struct Api {
    client: Client,
    pub server: Arc<Server>,
    token: Arc<Mutex<Option<(String, u64)>>>,
    words: Arc<Vec<String>>,
}
impl Api {
    pub fn new(server: Server) -> Result<Self> {
        Ok(Self {
            client: server.client()?,
            server: Arc::new(server),
            token: Arc::default(),
            words: Arc::default(),
        })
    }
    /// The vocabulary to send along with the audio.
    pub fn with_words(mut self, cfg: &V) -> Self {
        self.words = Arc::new(
            cfg["words"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|w| w.as_str().map(str::to_owned))
                .collect(),
        );
        self
    }
    /// Only your own server receives audio while you are still speaking:
    /// hosted services bill every request.
    pub fn live(&self) -> bool {
        self.server.stt_provider == "custom"
    }
    pub fn verify(&self) -> Result<bool> {
        let s = &self.server;
        if !providers::check(&self.client, s, &self.token)? {
            return Ok(false);
        }
        if s.llm_provider == "off" {
            return Ok(true);
        }
        let mut r = self
            .client
            .get(format!("{}/models", s.llm_base))
            .timeout(Duration::from_secs(7));
        if !s.llm_key.is_empty() {
            r = r.bearer_auth(&s.llm_key);
        }
        let r = r.send()?.error_for_status()?;
        // Hosted lists differ in shape; reaching one already proves the key.
        if s.llm_provider != "custom" {
            return Ok(true);
        }
        let list: V = r.json()?;
        Ok(list["data"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v["id"] == s.small.as_str())))
    }
    pub fn transcribe(&self, samples: &[i16]) -> Result<String> {
        providers::transcribe(
            &self.client,
            &self.server,
            &self.token,
            samples,
            &self.words,
        )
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
        let server = &self.server;
        let model = if mode["model"] == "big" {
            &server.big
        } else {
            &server.small
        };
        let body = providers::chat_body(
            &server.llm_provider,
            model,
            4096.min(96 + n * 2),
            json!([{"role":"system","content":prompt},{"role":"user","content":format!("<transcript>{text}</transcript>")}]),
        );
        // Your own server may have to swap models first, which takes about 8 s.
        // Hosted reasoning models need a little longer to answer at all.
        let floor = if server.llm_provider == "custom" {
            12
        } else {
            8
        };
        let mut request = self
            .client
            .post(format!("{}/chat/completions", server.llm_base))
            .timeout(Duration::from_secs(24.min(floor + n as u64 / 100)))
            .json(&body);
        if !server.llm_key.is_empty() {
            request = request.bearer_auth(&server.llm_key);
        }
        let data: V = request.send()?.error_for_status()?.json()?;
        let ch = &data["choices"][0];
        // Together may report the model's own end token instead.
        let done = &ch["finish_reason"];
        ensure!(
            done == "stop" || done == "eos" && server.llm_provider == "together",
            "미완료"
        );
        Ok(normalize(
            ch["message"]["content"]
                .as_str()
                .context("교정 오류")?
                .trim(),
        ))
    }
    pub fn correct(&self, raw: &str, m: &V, cfg: &V) -> (String, &'static str) {
        let (text, state) = self.polish(raw, m, cfg);
        (replace(text, m, cfg), state)
    }
    /// Correction alone, before the replacements.
    pub fn polish(&self, raw: &str, m: &V, cfg: &V) -> (String, &'static str) {
        if m["kind"] == "raw" {
            return (raw.into(), "원문");
        }
        let text = normalize(raw);
        if m["kind"] == "quick" {
            (text, "용어 적용")
        } else if cfg["fix"] == false || self.server.llm_provider == "off" {
            (text, "교정 꺼짐")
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
        }
    }
}
/// Apply the user's replacements unless they are switched off.
pub fn replace(text: String, m: &V, cfg: &V) -> String {
    if m["kind"] == "raw" || cfg["swap"] == false {
        text
    } else {
        apply_pairs(text, &cfg["pairs"])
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
            r"(?i)(^|[^\w])({})(은|는|이|가|을|를|로|의|와|과|도|랑|에서|에)?\b{{end-half}}",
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
fn steps_can_be_switched_off() -> Result<()> {
    // Nothing listens there: a request would report a failed correction.
    let server = Server::parse(
        json!({"stt_provider":"custom","stt_base":"http://127.0.0.1:9",
        "stt_model":"s","llm_provider":"custom","small":"m"}),
    )?;
    let api = Api::new(server)?;
    let mut cfg = json!({"words":[],"pairs":[["토키","Talky"]]});
    let mode = |kind: &str| json!({"kind":kind,"prompt":""});
    let run = |kind: &str, cfg: &V| api.correct("토키를 켜고 말해 보자", &mode(kind), cfg);
    let on = ("Talky를 켜고 말해 보자".to_owned(), "교정 실패 · 원문 사용");
    assert_eq!(run("safe", &cfg), on);
    cfg["fix"] = json!(false);
    assert_eq!(run("safe", &cfg), (on.0, "교정 꺼짐"));
    cfg["swap"] = json!(false);
    assert_eq!(run("safe", &cfg).0, "토키를 켜고 말해 보자");
    cfg["swap"] = json!(true);
    assert_eq!(run("raw", &cfg).0, "토키를 켜고 말해 보자");
    Ok(())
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
    // Rules that end in a symbol.
    assert_eq!(
        apply_pairs("씨플플 C++ 로".into(), &json!([["C++", "Cpp"]])),
        "씨플플 Cpp 로"
    );
}
