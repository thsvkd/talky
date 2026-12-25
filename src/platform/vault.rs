//! At-rest encryption for macOS and Linux: AES-256-GCM with a per-user key
//! held in the Keychain or Secret Service. Without one, the key is a 0600
//! file next to the database.
use aes_gcm::{
    aead::{rand_core::RngCore, Aead, OsRng},
    Aes256Gcm, KeyInit, Nonce,
};
use anyhow::{anyhow, ensure, Context, Result};
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path};

pub trait Keyring {
    fn get(&self) -> Result<Option<Vec<u8>>>;
    fn set(&self, key: &[u8]) -> Result<()>;
}

const FILE: &str = "key";
const MARKER: &str = "key.keyring";

fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(())
}

/// Never replaces an existing key: a locked or missing keyring is an error.
pub fn key(dir: &Path, ring: &dyn Keyring) -> Result<Vec<u8>> {
    fs::create_dir_all(dir)?;
    let file = dir.join(FILE);
    let key = if file.exists() {
        fs::read(file)?
    } else if dir.join(MARKER).exists() {
        ring.get()
            .context("키 저장소를 열 수 없습니다. 잠금을 해제하고 다시 실행하세요.")?
            .context("키 저장소에서 Talky 암호화 키를 찾을 수 없습니다.")?
    } else {
        match ring.get() {
            // There is one entry per user: another data folder's key is ours too.
            Ok(Some(key)) => {
                write_private(&dir.join(MARKER), b"1")?;
                key
            }
            found => {
                let mut key = vec![0; 32];
                OsRng.fill_bytes(&mut key);
                // An entry that cannot be read must not be written over.
                let stored = found.is_ok()
                    && ring.set(&key).is_ok()
                    && matches!(ring.get(), Ok(Some(k)) if k == key);
                if stored {
                    write_private(&dir.join(MARKER), b"1")?;
                } else {
                    write_private(&file, &key)?;
                }
                key
            }
        }
    };
    ensure!(key.len() == 32, "암호화 키 형식 오류");
    Ok(key)
}

pub fn crypt(key: &[u8], bytes: &[u8], seal: bool) -> Result<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| anyhow!("암호화 키 형식 오류"))?;
    if seal {
        let mut nonce = [0; 12];
        OsRng.fill_bytes(&mut nonce);
        let mut out = nonce.to_vec();
        out.extend(
            cipher
                .encrypt(Nonce::from_slice(&nonce), bytes)
                .map_err(|_| anyhow!("암호화 실패"))?,
        );
        Ok(out)
    } else {
        ensure!(bytes.len() >= 28, "저장된 데이터가 손상됐습니다.");
        cipher
            .decrypt(Nonce::from_slice(&bytes[..12]), &bytes[12..])
            .map_err(|_| anyhow!("저장된 데이터를 복호화할 수 없습니다."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, os::unix::fs::PermissionsExt};

    #[derive(Default)]
    struct Fake {
        value: RefCell<Option<Vec<u8>>>,
        broken: bool,
    }
    impl Keyring for Fake {
        fn get(&self) -> Result<Option<Vec<u8>>> {
            ensure!(!self.broken, "locked");
            Ok(self.value.borrow().clone())
        }
        fn set(&self, key: &[u8]) -> Result<()> {
            ensure!(!self.broken, "locked");
            *self.value.borrow_mut() = Some(key.to_vec());
            Ok(())
        }
    }
    fn dir(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("talky-vault-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn keyring_key_is_stable_and_never_replaced() -> Result<()> {
        let d = dir("ring");
        let ring = Fake::default();
        let first = key(&d, &ring)?;
        assert_eq!(key(&d, &ring)?, first);
        assert!(!d.join(FILE).exists());
        let locked = Fake {
            broken: true,
            ..Fake::default()
        };
        assert!(key(&d, &locked).is_err());
        assert!(key(&d, &Fake::default()).is_err());
        assert!(!d.join(FILE).exists());
        fs::remove_dir_all(d)?;
        Ok(())
    }

    #[test]
    fn a_second_data_folder_keeps_the_first_readable() -> Result<()> {
        let (a, b) = (dir("first"), dir("second"));
        let ring = Fake::default();
        let first = key(&a, &ring)?;
        assert_eq!(key(&b, &ring)?, first);
        assert_eq!(key(&a, &ring)?, first);
        fs::remove_dir_all(a)?;
        fs::remove_dir_all(b)?;
        Ok(())
    }

    #[test]
    fn without_keyring_uses_private_file() -> Result<()> {
        let d = dir("file");
        let locked = Fake {
            broken: true,
            ..Fake::default()
        };
        let first = key(&d, &locked)?;
        assert_eq!(
            fs::metadata(d.join(FILE))?.permissions().mode() & 0o777,
            0o600
        );
        // A keyring that appears later must not orphan the data.
        assert_eq!(key(&d, &Fake::default())?, first);
        fs::remove_dir_all(d)?;
        Ok(())
    }

    #[test]
    fn seal_and_open() -> Result<()> {
        let k = [7; 32];
        let a = crypt(&k, "개인 기록".as_bytes(), true)?;
        assert_ne!(a, crypt(&k, "개인 기록".as_bytes(), true)?);
        assert!(!a.windows(6).any(|w| w == "개인".as_bytes()));
        assert_eq!(crypt(&k, &a, false)?, "개인 기록".as_bytes());
        assert!(crypt(&[8; 32], &a, false).is_err());
        let mut tampered = a.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(crypt(&k, &tampered, false).is_err());
        assert!(crypt(&k, b"short", false).is_err());
        Ok(())
    }
}
