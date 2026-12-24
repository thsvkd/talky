//! The endpoint and its token are one encrypted unit. Never reuse a token
//! when the user switches hosts or return it to a renderer.
use crate::store::crypt;
use anyhow::{ensure, Result};
use reqwest::{
    blocking::Client,
    header::{HeaderMap, HeaderValue, AUTHORIZATION},
    Url,
};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    base: String,
    token: String,
    pub speech: String,
    pub small: String,
    pub big: String,
}
impl Server {
    pub fn parse(value: Value) -> Result<Self> {
        let mut s: Self = serde_json::from_value(value)
            .map_err(|_| anyhow::anyhow!("서버 설정 형식을 확인하세요."))?;
        let url =
            Url::parse(s.base.trim()).map_err(|_| anyhow::anyhow!("서버 주소를 확인하세요."))?;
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
        s.base = url.as_str().trim_end_matches('/').to_owned();
        for model in [&mut s.speech, &mut s.small, &mut s.big] {
            *model = model.trim().to_owned();
            ensure!(
                !model.is_empty() && model.len() <= 200 && !model.chars().any(char::is_control),
                "모델 이름을 확인하세요."
            );
        }
        Ok(s)
    }
    pub fn endpoint(&self, path: &str) -> String {
        format!("{}/{}", self.base, path)
    }
    pub fn client(&self) -> Result<Client> {
        let mut h = HeaderMap::new();
        if !self.token.trim().is_empty() {
            let mut auth = HeaderValue::from_str(&format!("Bearer {}", self.token.trim()))?;
            auth.set_sensitive(true);
            h.insert(AUTHORIZATION, auth);
        }
        Ok(Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .default_headers(h)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(28))
            .build()?)
    }
    pub fn public(&self) -> Value {
        json!({"base":self.base,"speech":self.speech,"small":self.small,"big":self.big})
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
    fn config(base: &str) -> Value {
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
            assert!(Server::parse(config(addr)).is_err());
        }
        for addr in [
            "http://127.0.0.1:9988/v1",
            "http://[::1]:8000/v1",
            "https://example.org/v1/",
        ] {
            assert!(Server::parse(config(addr)).is_ok());
        }
    }
    #[test]
    fn profile_round_trip() -> Result<()> {
        let db = Connection::open_in_memory()?;
        assert!(Server::load(&db)?.is_none());
        Server::parse(config("https://example.org/v1/"))?.save(&db)?;
        let bytes: Vec<u8> = db.query_row("SELECT profile FROM server", [], |r| r.get(0))?;
        assert!(!String::from_utf8_lossy(&bytes).contains("fixture-value"));
        let loaded = Server::load(&db)?.unwrap();
        assert_eq!(loaded.endpoint("models"), "https://example.org/v1/models");
        assert_eq!(loaded.token, "fixture-value");
        assert!(loaded.public().get("token").is_none());
        Ok(())
    }
}
