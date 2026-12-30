//! The services and their keys are one encrypted unit. Never reuse a key
//! when the user switches services or hosts, or return it to a renderer.
use crate::{providers, store::crypt};
use anyhow::{ensure, Result};
use reqwest::{blocking::Client, Url};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Duration};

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

/// One connected transcription service.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Stt {
    pub base: String,
    pub key: String,
    pub secret: String,
    pub model: String,
}
/// Every connected transcription service by provider id. Kept beside the
/// profile in use, whose format older versions still read.
pub type Linked = BTreeMap<String, Stt>;

/// Settings of one correction service.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Fix {
    pub base: String,
    pub key: String,
    pub small: String,
    pub big: String,
    /// Only set in the database, where the key is then left out.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    borrowed: bool,
}
impl Fix {
    /// Whether it runs on the key of this transcription service.
    fn borrows(&self, id: &str, stt: &Stt) -> bool {
        self.key == stt.key && (id != "custom" || self.base == stt.base)
    }
}
/// Every correction service set up so far, so switching back needs no key.
pub type Fixes = BTreeMap<String, Fix>;
/// Correction that runs on a transcription key follows that key when it
/// changes and is forgotten together with it.
pub fn follow(fixes: &mut Fixes, id: &str, old: Option<&Stt>, new: Option<&Stt>) {
    let (Some(fix), Some(old)) = (fixes.get_mut(id), old) else {
        return;
    };
    if !fix.borrows(id, old) {
        return;
    }
    if let Some(new) = new {
        fix.key = new.key.clone();
        if fix.base == old.base {
            fix.base = new.base.clone();
        }
    } else {
        fixes.remove(id);
    }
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
    fn stt(&self) -> Stt {
        Stt {
            base: self.stt_base.clone(),
            key: self.stt_key.clone(),
            secret: self.stt_secret.clone(),
            model: self.stt_model.clone(),
        }
    }
    /// Whether correction runs on the key of this transcription service.
    pub fn borrows(&self, id: &str, stt: &Stt) -> bool {
        self.llm_provider == id
            && self.llm_key == stt.key
            && (id != "custom" || self.llm_base == stt.base)
    }
    /// The same correction settings behind another transcription service.
    pub fn using(&self, id: &str, stt: &Stt) -> Self {
        Self {
            stt_provider: id.into(),
            stt_base: stt.base.clone(),
            stt_key: stt.key.clone(),
            stt_secret: stt.secret.clone(),
            stt_model: stt.model.clone(),
            ..self.clone()
        }
    }
    /// The correction in use, unless it is off.
    pub fn fix(&self) -> Option<(String, Fix)> {
        (self.llm_provider != "off").then(|| {
            let fix = Fix {
                base: self.llm_base.clone(),
                key: self.llm_key.clone(),
                small: self.small.clone(),
                big: self.big.clone(),
                borrowed: false,
            };
            (self.llm_provider.clone(), fix)
        })
    }
    /// The same transcription with another correction service: as it was set up
    /// before, or on the key of the connected service of the same kind.
    pub fn fixing(&self, id: &str, linked: &Linked, fixes: &Fixes) -> Result<Self> {
        if id == self.llm_provider {
            return Ok(self.clone());
        }
        match fixes.get(id) {
            Some(f) => Ok(Self {
                llm_provider: id.into(),
                llm_base: f.base.clone(),
                llm_key: f.key.clone(),
                small: f.small.clone(),
                big: f.big.clone(),
                ..self.clone()
            }),
            None => self.correction(json!({"llm_provider":id}), linked),
        }
    }
    pub fn no_correction(&self) -> Self {
        Self {
            llm_provider: "off".into(),
            llm_base: String::new(),
            llm_key: String::new(),
            small: String::new(),
            big: String::new(),
            ..self.clone()
        }
    }
    /// One service on its own, to check it or to compare it.
    pub fn alone(id: &str, stt: &Stt) -> Self {
        Self {
            llm_provider: "off".into(),
            ..Self::default()
        }
        .using(id, stt)
    }
    /// Add or change one service. Returns the profile to use from now on: the
    /// first service is used at once, later ones wait to be chosen.
    pub fn link(value: &Value, linked: &mut Linked, now: Option<&Self>) -> Result<Self> {
        let id = value["id"].as_str().unwrap_or_default();
        let old = linked.get(id).cloned();
        let new = Self::merge(
            json!({"stt_provider":id,"stt_base":value["base"].as_str().unwrap_or(""),
                "stt_key":value["key"].as_str().unwrap_or(""),
                "stt_secret":value["secret"].as_str().unwrap_or(""),
                "stt_model":value["model"].as_str().unwrap_or(""),"llm_provider":"off"}),
            old.as_ref().map(|o| Self::alone(id, o)).as_ref(),
        )?;
        let stt = new.stt();
        linked.insert(id.into(), stt.clone());
        let Some(now) = now else { return Ok(new) };
        let mut next = if now.stt_provider == id {
            now.using(id, &stt)
        } else {
            now.clone()
        };
        // Correction borrowed this service's key, so it follows the new one.
        if let Some(o) = old.filter(|o| next.borrows(id, o)) {
            next.llm_key = stt.key;
            if next.llm_base == o.base {
                next.llm_base = stt.base;
            }
        }
        Ok(next)
    }
    /// Forget one service and its key. Correction that borrowed the key stops
    /// too. Returns nothing once no service is left.
    pub fn unlink(&self, id: &str, linked: &mut Linked) -> Option<Self> {
        let old = linked.remove(id);
        let mut next = if self.stt_provider == id {
            let (id, stt) = linked.iter().next()?;
            self.using(id, stt)
        } else {
            self.clone()
        };
        if old.is_some_and(|o| next.borrows(id, &o)) {
            next = next.no_correction();
        }
        Some(next)
    }
    /// Change correction only. Blank fields borrow from the connected service
    /// of the same kind.
    pub fn correction(&self, mut value: Value, linked: &Linked) -> Result<Self> {
        let id = value["llm_provider"].as_str().unwrap_or("").to_owned();
        if let Some(o) = linked.get(&id) {
            let blank = |k: &str| value[k].as_str().unwrap_or("").trim().is_empty();
            let same = value["llm_base"]
                .as_str()
                .is_some_and(|b| b.trim().trim_end_matches('/') == o.base);
            let (no_base, no_key) = (blank("llm_base"), blank("llm_key"));
            // A key this service had of its own stays, as for transcription.
            let own = id != "custom" && self.llm_provider == id;
            if id == "custom" && no_base {
                value["llm_base"] = json!(o.base);
            }
            if no_key && !own && (id != "custom" || no_base || same) {
                value["llm_key"] = json!(o.key);
            }
        }
        let mut all = serde_json::to_value(self)?;
        for k in ["llm_provider", "llm_base", "llm_key", "small", "big"] {
            all[k] = json!(value[k].as_str().unwrap_or(""));
        }
        Self::merge(all, Some(self))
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
    /// The services in `linked`, without their keys.
    pub fn list(linked: &Linked) -> Value {
        linked
            .iter()
            .map(|(id, s)| json!({"id":id,"base":s.base,"model":s.model}))
            .collect()
    }
    pub fn save_linked(db: &Connection, linked: &Linked) -> Result<()> {
        db.execute(
            "REPLACE INTO server (id,profile) VALUES (2,?)",
            [crypt(&serde_json::to_vec(linked)?, true)?],
        )?;
        Ok(())
    }
    pub fn list_fixes(fixes: &Fixes, linked: &Linked) -> Value {
        fixes
            .iter()
            .map(|(id, f)| {
                let borrowed = linked.get(id).is_some_and(|o| f.borrows(id, o));
                json!({"id":id,"base":f.base,"small":f.small,"big":f.big,"borrowed":borrowed})
            })
            .collect()
    }
    /// A borrowed key is stored once, with its transcription service, so that it
    /// is gone when an older version removes it there.
    pub fn save_fixes(db: &Connection, fixes: &Fixes, linked: &Linked) -> Result<()> {
        let mut fixes = fixes.clone();
        for (id, fix) in &mut fixes {
            if linked.get(id).is_some_and(|stt| fix.borrows(id, stt)) {
                fix.key.clear();
                fix.borrowed = true;
            }
        }
        db.execute(
            "REPLACE INTO server (id,profile) VALUES (3,?)",
            [crypt(&serde_json::to_vec(&fixes)?, true)?],
        )?;
        Ok(())
    }
    pub fn load_fixes(db: &Connection, now: Option<&Self>, linked: &Linked) -> Result<Fixes> {
        let row = db
            .query_row("SELECT profile FROM server WHERE id=3", [], |row| {
                row.get::<_, Vec<u8>>(0)
            })
            .optional()?;
        let mut fixes: Fixes = match row {
            Some(bytes) => serde_json::from_slice(&crypt(&bytes, false)?)?,
            None => Fixes::new(),
        };
        fixes.retain(|id, fix| {
            if !std::mem::take(&mut fix.borrowed) {
                return true;
            }
            let Some(stt) = linked.get(id) else {
                return false;
            };
            fix.key = stt.key.clone();
            if id == "custom" {
                fix.base = stt.base.clone();
            }
            true
        });
        fixes.extend(now.and_then(Self::fix));
        Ok(fixes)
    }
    /// Call after `load`. The service in use always counts as connected, also
    /// when an older version saved it.
    pub fn load_linked(db: &Connection, now: Option<&Self>) -> Result<Linked> {
        let row = db
            .query_row("SELECT profile FROM server WHERE id=2", [], |row| {
                row.get::<_, Vec<u8>>(0)
            })
            .optional()?;
        let mut linked: Linked = match row {
            Some(bytes) => serde_json::from_slice(&crypt(&bytes, false)?)?,
            None => Linked::new(),
        };
        if let Some(s) = now {
            linked.insert(s.stt_provider.clone(), s.stt());
        }
        Ok(linked)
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
    fn link(value: Value, linked: &mut Linked, now: Option<&Server>) -> Result<Server> {
        Server::link(&value, linked, now)
    }
    #[test]
    fn several_services_stay_connected() -> Result<()> {
        let mut linked = Linked::new();
        let first = link(json!({"id":"openai","key":"k1"}), &mut linked, None)?;
        assert_eq!(first.stt_provider, "openai");
        // A second service waits until it is chosen.
        let now = link(json!({"id":"gemini","key":"g1"}), &mut linked, Some(&first))?;
        assert_eq!((now.stt_provider.as_str(), linked.len()), ("openai", 2));
        let now = now.using("gemini", &linked["gemini"]);
        assert_eq!(now.stt_key, "g1");
        assert!(now.stt_base.contains("generativelanguage"));
        // A failed change leaves everything as it was.
        assert!(link(json!({"id":"groq","key":""}), &mut linked, Some(&now)).is_err());
        assert_eq!(linked.len(), 2);
        // A blank key keeps the stored one while the model changes.
        link(
            json!({"id":"openai","model":"whisper-1"}),
            &mut linked,
            Some(&now),
        )?;
        assert_eq!(
            (
                linked["openai"].key.as_str(),
                linked["openai"].model.as_str()
            ),
            ("k1", "whisper-1")
        );
        let listed = Server::list(&linked).to_string();
        assert!(!listed.contains("k1") && !listed.contains("g1"));
        Ok(())
    }
    #[test]
    fn correction_borrows_and_follows_a_connected_key() -> Result<()> {
        let mut linked = Linked::new();
        let gemini = link(json!({"id":"gemini","key":"g1"}), &mut linked, None)?;
        assert!(gemini
            .correction(json!({"llm_provider":"openai"}), &linked)
            .is_err());
        link(
            json!({"id":"openai","key":"k1"}),
            &mut linked,
            Some(&gemini),
        )?;
        let now = gemini.correction(json!({"llm_provider":"openai"}), &linked)?;
        assert_eq!((now.stt_key.as_str(), now.llm_key.as_str()), ("g1", "k1"));
        let now = link(json!({"id":"openai","key":"k2"}), &mut linked, Some(&now))?;
        assert_eq!((now.stt_key.as_str(), now.llm_key.as_str()), ("g1", "k2"));
        assert!(now.borrows("openai", &linked["openai"]));
        // A key typed for correction is its own and does not follow.
        let own = now.correction(json!({"llm_provider":"openai","llm_key":"own"}), &linked)?;
        let own = link(json!({"id":"openai","key":"k3"}), &mut linked, Some(&own))?;
        assert_eq!(own.llm_key, "own");
        assert!(!own.borrows("openai", &linked["openai"]));
        let own = own.correction(json!({"llm_provider":"openai","small":"m"}), &linked)?;
        assert_eq!((own.llm_key.as_str(), own.small.as_str()), ("own", "m"));
        // The key of your own server is never sent to another address.
        link(
            json!({"id":"custom","base":"https://a.example/v1","key":"c1","model":"stt"}),
            &mut linked,
            Some(&own),
        )?;
        let typed = |base: &str| json!({"llm_provider":"custom","llm_base":base,"small":"m"});
        let same = own.correction(typed(""), &linked)?;
        assert_eq!(
            (same.llm_base.as_str(), same.llm_key.as_str()),
            ("https://a.example/v1", "c1")
        );
        assert_eq!(
            own.correction(typed("https://b.example/v1"), &linked)?
                .llm_key,
            ""
        );
        Ok(())
    }
    #[test]
    fn correction_services_are_remembered() -> Result<()> {
        let mut linked = Linked::new();
        let mut fixes = Fixes::new();
        let now = link(json!({"id":"openai","key":"k1"}), &mut linked, None)?;
        let own = now.correction(
            json!({"llm_provider":"custom","llm_base":"https://a.example/v1","llm_key":"own","small":"m"}),
            &linked,
        )?;
        fixes.extend(own.fix());
        // A connected service corrects without being set up.
        let now = own.fixing("openai", &linked, &fixes)?;
        assert_eq!(
            (now.llm_key.as_str(), now.small.as_str()),
            ("k1", "gpt-6-luna")
        );
        fixes.extend(now.fix());
        // Back again without typing anything.
        let back = now.fixing("custom", &linked, &fixes)?;
        assert_eq!(
            (
                back.llm_base.as_str(),
                back.llm_key.as_str(),
                back.small.as_str()
            ),
            ("https://a.example/v1", "own", "m")
        );
        assert!(back.fixing("groq", &linked, &fixes).is_err());
        // Borrowed keys follow the service, own keys stay.
        let (old, new) = (
            linked["openai"].clone(),
            Stt {
                key: "k2".into(),
                ..linked["openai"].clone()
            },
        );
        follow(&mut fixes, "openai", Some(&old), Some(&new));
        follow(&mut fixes, "custom", Some(&old), None);
        assert_eq!((fixes["openai"].key.as_str(), fixes.len()), ("k2", 2));
        follow(&mut fixes, "openai", Some(&new), None);
        assert!(!fixes.contains_key("openai") && fixes.contains_key("custom"));
        // Encrypted, listed without keys, and not needed by older versions.
        let db = Connection::open_in_memory()?;
        Server::load(&db)?;
        fixes.extend(
            link(json!({"id":"openai","key":"k3"}), &mut linked, None)?
                .correction(json!({"llm_provider":"openai"}), &linked)?
                .fix(),
        );
        Server::save_fixes(&db, &fixes, &linked)?;
        let bytes: Vec<u8> =
            db.query_row("SELECT profile FROM server WHERE id=3", [], |r| r.get(0))?;
        assert!(!String::from_utf8_lossy(&bytes).contains("own"));
        assert_eq!(Server::load_fixes(&db, None, &linked)?, fixes);
        // An older version changed or removed the service meanwhile.
        linked.get_mut("openai").unwrap().key = "k4".into();
        let later = Server::load_fixes(&db, None, &linked)?;
        assert_eq!(later["openai"].key, "k4");
        let later = Server::load_fixes(&db, None, &Linked::new())?;
        assert!(!later.contains_key("openai") && later.contains_key("custom"));
        assert!(!Server::list_fixes(&fixes, &linked)
            .to_string()
            .contains("own"));
        assert_eq!(back.no_correction().fix(), None);
        Ok(())
    }
    #[test]
    fn unlinking_forgets_the_key_everywhere() -> Result<()> {
        let mut linked = Linked::new();
        let now = link(json!({"id":"openai","key":"k1"}), &mut linked, None)?;
        link(
            json!({"id":"groq","key":"quiet-key-1"}),
            &mut linked,
            Some(&now),
        )?;
        let now = now.correction(json!({"llm_provider":"openai"}), &linked)?;
        let now = now.unlink("openai", &mut linked).unwrap();
        assert_eq!(
            (
                now.stt_provider.as_str(),
                now.stt_key.as_str(),
                now.llm_provider.as_str()
            ),
            ("groq", "quiet-key-1", "off")
        );
        assert!(!serde_json::to_string(&now)?.contains("k1"));
        // Correction with a key of its own goes on.
        let own = now.correction(json!({"llm_provider":"groq","llm_key":"own"}), &linked)?;
        link(json!({"id":"gemini","key":"g1"}), &mut linked, Some(&own))?;
        let own = own.unlink("groq", &mut linked).unwrap();
        assert_eq!((own.stt_key.as_str(), own.llm_key.as_str()), ("g1", "own"));
        assert!(own.unlink("gemini", &mut linked).is_none());
        Ok(())
    }
    #[test]
    fn connected_services_survive_older_versions() -> Result<()> {
        let db = Connection::open_in_memory()?;
        assert!(Server::load(&db)?.is_none());
        // Saved by 0.4.1: one profile, no list.
        let old =
            Server::parse(json!({"stt_provider":"openai","stt_key":"k1","llm_provider":"off"}))?;
        old.save(&db)?;
        let mut linked = Server::load_linked(&db, Server::load(&db)?.as_ref())?;
        assert_eq!(linked["openai"].key, "k1");
        link(
            json!({"id":"groq","key":"quiet-key-1"}),
            &mut linked,
            Some(&old),
        )?;
        Server::save_linked(&db, &linked)?;
        let bytes: Vec<u8> =
            db.query_row("SELECT profile FROM server WHERE id=2", [], |r| r.get(0))?;
        assert!(!String::from_utf8_lossy(&bytes).contains("quiet-key-1"));
        assert_eq!(
            Server::load_linked(&db, Server::load(&db)?.as_ref())?,
            linked
        );
        Ok(())
    }
}
