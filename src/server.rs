//! The services and their keys are one encrypted unit. Never reuse a key
//! when the user switches services or hosts, or return it to a renderer.
use crate::{providers, store::crypt};
use anyhow::{ensure, Result};
use reqwest::{blocking::Client, Url};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(deny_unknown_fields, default)]
pub struct Server {
    pub stt_provider: String,
    pub stt_base: String,
    pub stt_key: String,
    pub stt_secret: String,
    pub stt_model: String,
    pub llm_provider: String,
    pub llm_base: String,
    pub llm_key: String,
    pub small: String,
    pub big: String,
}

fn address(base: &str) -> Result<String> {
    let url = Url::parse(base.trim()).map_err(|_| anyhow::anyhow!("서버 주소를 확인하세요."))?;
    let local = matches!(url.host(),Some(url::Host::Ipv4(ip)) if ip.is_loopback())
        || matches!(url.host(),Some(url::Host::Ipv6(ip)) if ip.is_loopback())
        || url.host_str() == Some("localhost");
    ensure!(
        url.scheme() == "https" || local && url.scheme() == "http",
        "원격 서버에는 HTTPS가 필요합니다."
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "주소에서 인증 정보와 쿼리를 제거하세요."
    );
    Ok(url.as_str().trim_end_matches('/').to_owned())
}
fn name(model: &str) -> Result<()> {
    ensure!(
        !model.is_empty() && model.len() <= 200 && !model.chars().any(char::is_control),
        "모델 이름을 확인하세요."
    );
    Ok(())
}
fn key(value: &str) -> Result<()> {
    ensure!(
        value.bytes().all(|b| (0x20..0x7f).contains(&b)),
        "API 키에 사용할 수 없는 문자가 있습니다."
    );
    Ok(())
}

impl Server {
    pub fn parse(value: Value) -> Result<Self> {
        Self::merge(value, None)
    }
    /// Validate new settings. A blank key keeps the old one only for the same
    /// hosted service and address; for a typed-in server blank means no key.
    pub fn merge(value: Value, old: Option<&Self>) -> Result<Self> {
        let mut s: Self = serde_json::from_value(Self::upgrade(value))
            .map_err(|_| anyhow::anyhow!("서버 설정 형식을 확인하세요."))?;
        for field in [
            &mut s.stt_base,
            &mut s.stt_key,
            &mut s.stt_secret,
            &mut s.stt_model,
            &mut s.llm_base,
            &mut s.llm_key,
            &mut s.small,
            &mut s.big,
        ] {
            *field = field.trim().to_owned();
        }

        let stt = providers::find(providers::STT, &s.stt_provider)?;
        s.stt_base = address(if stt.base.is_empty() {
            &s.stt_base
        } else {
            stt.base
        })?;
        if s.stt_model.is_empty() {
            s.stt_model = stt.model.into();
        }
        if !matches!(stt.id, "azure" | "clova") {
            name(&s.stt_model)?;
        }
        if let Some(o) = old.filter(|o| {
            stt.id != "custom" && o.stt_provider == s.stt_provider && o.stt_base == s.stt_base
        }) {
            if s.stt_key.is_empty() {
                s.stt_key = o.stt_key.clone();
            }
            if s.stt_secret.is_empty() {
                s.stt_secret = o.stt_secret.clone();
            }
        }
        if stt.id != "custom" {
            ensure!(!s.stt_key.is_empty(), "전사 API 키를 입력하세요.");
        }
        if stt.id == "rtzr" {
            ensure!(!s.stt_secret.is_empty(), "Client Secret을 입력하세요.");
        } else {
            s.stt_secret.clear();
        }

        let llm = providers::find(providers::LLM, &s.llm_provider)?;
        if llm.id == "off" {
            (s.llm_base, s.llm_key) = Default::default();
            (s.small, s.big) = Default::default();
        } else {
            // One server of your own for both steps: ask for it once.
            if llm.id == "custom"
                && stt.id == "custom"
                && (s.llm_base.is_empty() || s.llm_base.trim_end_matches('/') == s.stt_base)
            {
                s.llm_base = s.stt_base.clone();
                if s.llm_key.is_empty() {
                    s.llm_key = s.stt_key.clone();
                }
            }
            s.llm_base = address(if llm.base.is_empty() {
                &s.llm_base
            } else {
                llm.base
            })?;
            if s.small.is_empty() {
                s.small = llm.model.into();
            }
            if s.big.is_empty() {
                s.big = s.small.clone();
            }
            name(&s.small)?;
            name(&s.big)?;
            if llm.id != "custom" && s.llm_key.is_empty() {
                // One account usually serves both steps, so follow a replaced
                // transcription key unless correction had a key of its own.
                let shared = s.llm_provider == s.stt_provider;
                if let Some(o) = old.filter(|o| {
                    o.llm_provider == s.llm_provider && (!shared || o.llm_key != o.stt_key)
                }) {
                    s.llm_key = o.llm_key.clone();
                }
                if s.llm_key.is_empty() && shared {
                    s.llm_key = s.stt_key.clone();
                }
                ensure!(!s.llm_key.is_empty(), "교정 API 키를 입력하세요.");
            }
        }
        for value in [&s.stt_key, &s.stt_secret, &s.llm_key] {
            key(value)?;
        }
        Ok(s)
    }
    /// Settings saved before 0.3 described one OpenAI-compatible server.
    fn upgrade(value: Value) -> Value {
        if value.get("base").is_none() {
            return value;
        }
        json!({"stt_provider":"custom","stt_base":value["base"],"stt_key":value["token"],
            "stt_model":value["speech"],"llm_provider":"custom","llm_base":value["base"],
            "llm_key":value["token"],"small":value["small"],"big":value["big"]})
    }
    pub fn client(&self) -> Result<Client> {
        Ok(Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(28))
            .build()?)
    }
    pub fn public(&self) -> Value {
        json!({"stt_provider":self.stt_provider,"stt_base":self.stt_base,"stt_model":self.stt_model,
            "llm_provider":self.llm_provider,"llm_base":self.llm_base,"small":self.small,"big":self.big})
    }
    pub fn save(&self, db: &Connection) -> Result<()> {
        db.execute(
            "REPLACE INTO server (id,profile) VALUES (1,?)",
            [crypt(&serde_json::to_vec(self)?, true)?],
        )?;
        Ok(())
    }
    pub fn load(db: &Connection) -> Result<Option<Self>> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS server(id INTEGER PRIMARY KEY,profile BLOB NOT NULL);",
        )?;
        let row = db
            .query_row("SELECT profile FROM server WHERE id=1", [], |row| {
                row.get::<_, Vec<u8>>(0)
            })
            .optional()?;
        row.map(|bytes| Self::parse(serde_json::from_slice(&crypt(&bytes, false)?)?))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn old(base: &str) -> Value {
        json!({"base":base,"token":"fixture-value","speech":"stt","small":"fast","big":"full"})
    }
    #[test]
    fn endpoint_policy() {
        for addr in [
            "http://example.org/v1",
            "https://a:b@example.org",
            "file:///secret",
            "https://example.org/?query=1",
            "http://localhost.example.org",
        ] {
            assert!(Server::parse(old(addr)).is_err());
        }
        for addr in [
            "http://127.0.0.1:9988/v1",
            "http://[::1]:8000/v1",
            "https://example.org/v1/",
        ] {
            assert!(Server::parse(old(addr)).is_ok());
        }
    }
    #[test]
    fn profile_round_trip() -> Result<()> {
        let db = Connection::open_in_memory()?;
        assert!(Server::load(&db)?.is_none());
        Server::parse(old("https://example.org/v1/"))?.save(&db)?;
        let bytes: Vec<u8> = db.query_row("SELECT profile FROM server", [], |r| r.get(0))?;
        assert!(!String::from_utf8_lossy(&bytes).contains("fixture-value"));
        let loaded = Server::load(&db)?.unwrap();
        assert_eq!(loaded.stt_base, "https://example.org/v1");
        assert_eq!(loaded.llm_provider, "custom");
        assert_eq!(loaded.stt_key, "fixture-value");
        assert!(!loaded.public().to_string().contains("fixture-value"));
        Ok(())
    }
    #[test]
    fn one_typed_server_serves_both_steps() -> Result<()> {
        let s = Server::parse(
            json!({"stt_provider":"custom","stt_base":"https://example.org/v1",
            "stt_key":"k","stt_model":"stt","llm_provider":"custom","small":"fast"}),
        )?;
        assert_eq!(
            (s.llm_base.as_str(), s.llm_key.as_str()),
            ("https://example.org/v1", "k")
        );
        // Saving again with the address filled in still shares the key,
        // and a key typed for correction is kept.
        let again = |llm_key: &str| {
            json!({"stt_provider":"custom","stt_base":"https://example.org/v1","stt_key":"k2",
                "stt_model":"stt","llm_provider":"custom","llm_base":"https://example.org/v1/",
                "llm_key":llm_key,"small":"fast"})
        };
        assert_eq!(Server::merge(again(""), Some(&s))?.llm_key, "k2");
        assert_eq!(Server::merge(again("own"), Some(&s))?.llm_key, "own");
        Ok(())
    }
    #[test]
    fn hosted_services_keep_their_address_and_key() -> Result<()> {
        let first = Server::parse(
            json!({"stt_provider":"openai","stt_base":"https://evil.example",
            "stt_key":"k1","llm_provider":"openai"}),
        )?;
        assert_eq!(first.stt_base, "https://api.openai.com/v1");
        assert_eq!(first.llm_key, "k1");
        assert_eq!(first.small, "gpt-6-luna");
        let again = json!({"stt_provider":"openai","llm_provider":"off"});
        assert_eq!(Server::merge(again, Some(&first))?.stt_key, "k1");
        let rotated = json!({"stt_provider":"openai","stt_key":"k9","llm_provider":"openai"});
        assert_eq!(Server::merge(rotated, Some(&first))?.llm_key, "k9");
        // Another service never receives the old key.
        let other = json!({"stt_provider":"groq","llm_provider":"off"});
        assert!(Server::merge(other, Some(&first)).is_err());
        let azure = json!({"stt_provider":"azure","stt_base":"https://a.cognitiveservices.azure.com",
            "stt_key":"k2","llm_provider":"off"});
        let azure = Server::parse(azure)?;
        let moved =
            json!({"stt_provider":"azure","stt_base":"https://b.example","llm_provider":"off"});
        assert!(Server::merge(moved, Some(&azure)).is_err());
        Ok(())
    }
}
