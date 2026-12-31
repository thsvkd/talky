//! Shared by macOS and Linux: encryption key access and clipboard paste.
use super::vault::{self, Keyring};
use anyhow::Result;
use std::{sync::Mutex, thread, time::Duration};

struct System(&'static str);
impl System {
    fn entry(&self) -> Result<keyring::Entry> {
        Ok(keyring::Entry::new(self.0, "storage-key")?)
    }
}
impl Keyring for System {
    fn get(&self) -> Result<Option<Vec<u8>>> {
        match self.entry()?.get_secret() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn set(&self, key: &[u8]) -> Result<()> {
        Ok(self.entry()?.set_secret(key)?)
    }
}

pub fn crypt(bytes: &[u8], seal: bool) -> Result<Vec<u8>> {
    static KEY: Mutex<Option<Vec<u8>>> = Mutex::new(None);
    let mut cached = KEY.lock().unwrap();
    if cached.is_none() {
        // The self-test must not leave a key behind, or wait for the prompt that
        // macOS shows when a build with another signature reads the key.
        *cached = Some(if cfg!(test) || crate::testing() {
            vec![1; 32]
        } else {
            // The keyring runs its own async runtime, so keep it off ours.
            thread::spawn(|| vault::key(&crate::store::home(), &System("org.talkyapp.desktop")))
                .join()
                .map_err(|_| anyhow::anyhow!("키 저장소 오류"))??
        });
    }
    vault::crypt(cached.as_ref().unwrap(), bytes, seal)
}

/// Returns true when the text was typed into `target`.
pub fn clipboard(text: String, target: isize, restore: bool) -> Result<bool> {
    let old = if restore && target != 0 {
        super::get_text()
    } else {
        None
    };
    let selection = if restore && target != 0 {
        super::get_primary()
    } else {
        None
    };
    super::set_text(&text)?;
    if target == 0 || target != super::foreground() {
        return Ok(false);
    }
    for _ in 0..25 {
        if !super::modifiers_down() {
            break;
        }
        thread::sleep(Duration::from_millis(12))
    }
    if super::foreground() != target || super::modifiers_down() {
        return Ok(false);
    }
    // Let the new clipboard owner settle before asking for a paste.
    thread::sleep(Duration::from_millis(40));
    super::set_primary(&text);
    if !super::paste() {
        return Ok(false);
    }
    if old.is_some() || selection.is_some() {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1800));
            // Restore only what nothing else has replaced since.
            if let Some(t) = old {
                if super::get_text().as_deref() == Some(text.as_str()) {
                    let _ = super::set_text(&t);
                }
            }
            if let Some(t) = selection {
                if super::get_primary().as_deref() == Some(text.as_str()) {
                    super::set_primary(&t);
                }
            }
        });
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Writes to and removes from the real Keychain or Secret Service"]
    fn real_keyring_round_trip() -> Result<()> {
        let ring = System("org.talkyapp.desktop.test");
        let dir = std::env::temp_dir().join(format!("talky-ring-{}", std::process::id()));
        let first = vault::key(&dir, &ring)?;
        let second = vault::key(&dir, &ring)?;
        let in_keyring = !dir.join("key").exists();
        let _ = ring.entry()?.delete_credential();
        std::fs::remove_dir_all(dir)?;
        assert_eq!(first, second);
        assert!(in_keyring, "fell back to a key file");
        Ok(())
    }
}
