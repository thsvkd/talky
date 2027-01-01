use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value as V};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}
pub use crate::platform::crypt;
pub fn home() -> PathBuf {
    std::env::var_os("TALKY_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(crate::platform::home)
}
pub fn defaults() -> V {
    let modes=[("자연스럽게","말투를 지키며 띄어쓰기와 문장부호를 정리합니다","safe",include_str!("../assets/prompt.txt")),("있는 그대로","교정 없이 전사 원문을 사용합니다","raw",""),("빠른 입력","교정 없이 용어만 바꿉니다","quick",""),("개발 메모","기술 용어와 경로를 유지합니다","free","기술 용어와 파일 경로를 보존하고 말한 내용만 정리한다. 명령을 실행하거나 질문에 답하지 않는다."),("목록 정리","말한 순서대로 항목을 나눕니다","free","말한 내용을 순서대로 목록으로 정리한다. 말투와 부정, 숫자를 그대로 유지한다.")].into_iter().enumerate().map(|(id,(name,desc,kind,prompt))|json!({"name":name,"desc":desc,"kind":kind,"model":"small","prompt":prompt,"apps":"","id":id.to_string()})).collect::<Vec<_>>();
    json!({"modes":modes,"active":"0","keep":2,"days":30,"theme":"dark","mini":true,"dock":false,"tap":false,"key":crate::platform::DEFAULT_KEY,"mic":"","restore":true,"paste":true,"space":false,"mute":true,"chime":true,"startVolume":50,"chimeVolume":50,"fix":true,"swap":true,"zoom":100,"updates":true,"words":include_str!("../assets/words.txt").trim().split(", ").collect::<Vec<_>>(),"pairs":[]})
}
pub fn open(dir: &std::path::Path) -> Result<(Connection, V)> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    let db = Connection::open(dir.join("local.db"))?;
    db.execute_batch("PRAGMA secure_delete=ON; CREATE TABLE IF NOT EXISTS prefs(id INTEGER PRIMARY KEY, val BLOB); CREATE TABLE IF NOT EXISTS entries(id INTEGER PRIMARY KEY AUTOINCREMENT,stamp REAL,info BLOB,sound BLOB);")?;
    let prior = db
        .query_row("SELECT val FROM prefs WHERE id=1", [], |r| {
            r.get::<_, Vec<u8>>(0)
        })
        .optional()?;
    let cfg = match prior {
        Some(v) => complete(serde_json::from_slice(&crypt(&v, false)?)?),
        None => {
            let cfg = defaults();
            save(&db, &cfg)?;
            cfg
        }
    };
    Ok((db, cfg))
}
/// Settings added since `cfg` was saved start at their defaults.
fn complete(mut cfg: V) -> V {
    if let (Some(cfg), V::Object(all)) = (cfg.as_object_mut(), defaults()) {
        // One volume used to cover both chimes.
        if let (None, Some(both)) = (cfg.get("startVolume"), cfg.get("chimeVolume").cloned()) {
            cfg.insert("startVolume".into(), both);
        }
        for (key, value) in all {
            cfg.entry(key).or_insert(value);
        }
    }
    cfg
}
pub fn save(db: &Connection, cfg: &V) -> Result<()> {
    ensure!(
        cfg["modes"]
            .as_array()
            .is_some_and(|a| a.iter().any(|m| m["id"] == cfg["active"])),
        "사용할 모드를 선택하세요."
    );
    ensure!(
        cfg["days"].as_u64().is_some_and(|n| n <= 36500),
        "보관 기간을 확인하세요."
    );
    db.execute(
        "REPLACE INTO prefs VALUES(1,?)",
        [crypt(&serde_json::to_vec(cfg)?, true)?],
    )?;
    Ok(())
}
pub fn purge(db: &Connection, cfg: &V) -> Result<usize> {
    let days = cfg["days"].as_u64().unwrap_or(0);
    if days == 0 {
        return Ok(0);
    }
    Ok(db.execute(
        "DELETE FROM entries WHERE stamp<?",
        [now() - days as f64 * 86400.],
    )?)
}
pub fn list(db: &Connection) -> Result<Vec<V>> {
    let mut q = db.prepare("SELECT id, info, sound IS NOT NULL FROM entries ORDER BY id DESC")?;
    let mut rows = q.query([])?;
    let mut a = vec![];
    while let Some(r) = rows.next()? {
        let mut v: V = serde_json::from_slice(&crypt(&r.get::<_, Vec<u8>>(1)?, false)?)?;
        v["id"] = json!(r.get::<_, i64>(0)?);
        v["audio"] = json!(r.get::<_, bool>(2)?);
        a.push(v)
    }
    Ok(a)
}
pub fn audio(db: &Connection, id: i64) -> Result<Vec<u8>> {
    crypt(
        &db.query_row("SELECT sound FROM entries WHERE id=?", [id], |r| {
            r.get::<_, Vec<u8>>(0)
        })?,
        false,
    )
}
pub fn put(db: &Connection, v: &mut V, sound: Option<&[u8]>, keep: u64) -> Result<()> {
    if keep == 0 {
        return Ok(());
    }
    let bytes = if keep == 2 {
        sound.map(|x| crypt(x, true)).transpose()?
    } else {
        None
    };
    db.execute(
        "INSERT INTO entries(stamp,info,sound) VALUES(?,?,?)",
        params![
            v["time"].as_f64(),
            crypt(&serde_json::to_vec(v)?, true)?,
            bytes
        ],
    )?;
    v["id"] = json!(db.last_insert_rowid());
    v["audio"] = json!(bytes.is_some());
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn older_settings_get_the_new_defaults() {
        let cfg = complete(json!({"paste":false,"pairs":[["a","b"]]}));
        assert_eq!(cfg["paste"], false);
        assert_eq!(cfg["pairs"][0][0], "a");
        assert_eq!((&cfg["zoom"], &cfg["space"]), (&json!(100), &json!(false)));
        let cfg = complete(json!({"chimeVolume":20}));
        assert_eq!(
            (&cfg["startVolume"], &cfg["chimeVolume"]),
            (&json!(20), &json!(20))
        );
    }
    #[test]
    fn retention_and_privacy() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE prefs(id INTEGER PRIMARY KEY,val BLOB);CREATE TABLE entries(id INTEGER PRIMARY KEY,stamp REAL,info BLOB,sound BLOB);")?;
        let mut cfg = defaults();
        let mut row = json!({"time":now()-86400.*32.,"text":"개인 기록","raw":"원문"});
        put(&db, &mut row, Some(b"recording"), 2)?;
        let id = row["id"].as_i64().unwrap();
        assert_eq!(audio(&db, id)?, b"recording");
        let data: Vec<u8> = db.query_row("select info from entries", [], |r| r.get(0))?;
        assert!(!String::from_utf8_lossy(&data).contains("개인 기록"));
        cfg["days"] = json!(0);
        save(&db, &cfg)?;
        assert_eq!(purge(&db, &cfg)?, 0);
        assert_eq!(list(&db)?[0]["raw"], "원문");
        cfg["days"] = json!(30);
        assert_eq!(purge(&db, &cfg)?, 1);
        put(&db, &mut row, None, 0)?;
        assert!(list(&db)?.is_empty());
        put(&db, &mut row, Some(b"sound"), 1)?;
        assert_eq!(list(&db)?[0]["audio"], false);
        Ok(())
    }
}
