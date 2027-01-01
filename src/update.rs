//! Updates from GitHub Releases. Only a file listed in a `SHA256SUMS` signed
//! with the release key is ever installed.
use crate::*;
use minisign_verify::{PublicKey, Signature};
use reqwest::blocking::{Client, Response};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    process::Command as Run,
};

const KEY: &str = "RWS3JvPAW/FhwfyDqUqibjiURb8T+9qw2EMEAdDljKQZ8SEoG4iwXryf";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What this build is distributed as, after `Talky_<version>`.
const SUFFIX: &str = if cfg!(windows) {
    "_windows_x64.zip"
} else if cfg!(target_os = "macos") {
    "_aarch64.dmg"
} else if cfg!(target_arch = "aarch64") {
    "_arm64.deb"
} else {
    "_amd64.deb"
};

/// Another address is for testing; its files need the same signature.
fn site() -> String {
    std::env::var("TALKY_UPDATE_URL")
        .unwrap_or_else(|_| "https://github.com/thsvkd/talky/releases".into())
}

#[derive(Debug, PartialEq)]
struct Release {
    version: String,
    file: String,
    digest: String,
}
fn number(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}
/// The file for `suffix` in a signed list.
fn listed(sums: &str, signature: &str, key: &str, suffix: &str) -> Result<Release> {
    PublicKey::from_base64(key)?
        .verify(sums.as_bytes(), &Signature::decode(signature)?, false)
        .context("업데이트 파일의 서명이 맞지 않습니다.")?;
    sums.lines()
        .find_map(|line| {
            let (digest, file) = line.split_once("  ")?;
            let version = file.strip_prefix("Talky_")?.strip_suffix(suffix)?;
            number(version)?;
            Some(Release {
                version: version.into(),
                file: file.into(),
                digest: digest.into(),
            })
        })
        .context("이 운영체제용 파일이 새 버전에 없습니다.")
}
fn get(client: &Client, path: &str) -> Result<Response> {
    client
        .get(format!("{}/{path}", site()))
        .send()
        .and_then(Response::error_for_status)
        .context("업데이트 서버에서 파일을 받지 못했습니다.")
}
fn client(limit: u64) -> Result<Client> {
    Ok(Client::builder()
        .user_agent("Talky")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(limit))
        .build()?)
}
/// The latest release, if it is newer than this build.
fn newer() -> Result<Option<Release>> {
    let client = client(30)?;
    let sums = get(&client, "latest/download/SHA256SUMS")?.text()?;
    let signature = get(&client, "latest/download/SHA256SUMS.minisig")?.text()?;
    let release = listed(&sums, &signature, KEY, SUFFIX)?;
    Ok((number(&release.version) > number(VERSION)).then_some(release))
}

fn set(app: &AppHandle, key: &str, value: V) {
    app.state::<Core>().update.lock().unwrap()[key] = value;
    notify(app);
}
pub fn check(app: &AppHandle) -> Result<()> {
    let found = newer()?.map(|r| r.version);
    if let Some(tray) = app.tray_by_id("main") {
        let tip = found.as_ref().map(|v| format!("Talky · 새 버전 {v}"));
        let _ = tray.set_tooltip(Some(tip.as_deref().unwrap_or("Talky")));
    }
    app.state::<Core>().update.lock().unwrap()["checked"] = json!(true);
    set(app, "version", json!(found));
    Ok(())
}
/// Look for a new version now and then, unless turned off.
pub fn watch(app: AppHandle) {
    thread::spawn(move || {
        clean();
        thread::sleep(Duration::from_secs(15));
        loop {
            if app.state::<Core>().config()["updates"] != false {
                let _ = check(&app);
            }
            thread::sleep(Duration::from_secs(6 * 3600));
        }
    });
}

/// Download, verify and install the new version, then start it.
pub fn install(app: &AppHandle) -> Result<()> {
    let s = app.state::<Core>();
    {
        let mut update = s.update.lock().unwrap();
        ensure!(update["step"].is_null(), "이미 업데이트하고 있습니다.");
        update["step"] = json!(0);
    }
    notify(app);
    let result = (|| {
        let release = newer()?.context("이미 최신 버전입니다.")?;
        let dir = staging()?;
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)
            .context("Talky가 설치된 폴더에 쓸 수 없습니다. 새 버전을 직접 내려받아 주세요.")?;
        let package = dir.join(&release.file);
        download(&release, &package, |n| set(app, "step", json!(n)))?;
        set(app, "step", json!("install"));
        // Dictation goes on during the download, but not while files change.
        while s.phase.compare_exchange(0, 4, SeqCst, SeqCst).is_err() {
            thread::sleep(Duration::from_millis(200));
        }
        let done = apply(&dir, &package);
        s.phase.store(0, SeqCst);
        done
    })();
    if result.is_err() {
        if let Ok(dir) = staging() {
            let _ = fs::remove_dir_all(dir);
        }
        set(app, "step", V::Null);
        return result;
    }
    let _ = fs::write(marker(), "");
    app.restart()
}
fn download(release: &Release, to: &Path, progress: impl Fn(u64)) -> Result<()> {
    let path = format!("download/v{}/{}", release.version, release.file);
    let mut body = get(&client(1800)?, &path)?;
    let total = body.content_length().unwrap_or(0).max(1);
    let (mut file, mut hash) = (fs::File::create(to)?, Sha256::new());
    let (mut buffer, mut size, mut shown) = (vec![0; 1 << 16], 0, 0);
    loop {
        let n = body.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n])?;
        size += n as u64;
        let percent = (size * 100 / total).min(100);
        if percent != shown {
            shown = percent;
            progress(percent);
        }
    }
    ensure!(
        format!("{:x}", hash.finalize()) == release.digest,
        "내려받은 파일이 손상되었습니다. 다시 시도하세요."
    );
    Ok(())
}

/// Left for the next start, which then opens the window and says so.
fn marker() -> PathBuf {
    store::home().join("updated")
}
pub fn finished() -> bool {
    fs::remove_file(marker()).is_ok()
}
/// Remove what the update replaced, once the previous process has let go.
fn clean() {
    let Ok(dir) = staging() else { return };
    for _ in 0..20 {
        if !dir.exists() || fs::remove_dir_all(&dir).is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// What gets replaced: the app bundle on macOS, otherwise the program itself.
#[cfg(not(target_os = "linux"))]
fn installed() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if cfg!(windows) {
        return Ok(exe);
    }
    let app = exe.ancestors().nth(3).filter(|p| {
        p.extension().is_some_and(|e| e == "app")
            // macOS runs a quarantined app from a read-only copy.
            && !p.components().any(|c| c.as_os_str() == "AppTranslocation")
    });
    Ok(app
        .context("Talky.app을 응용 프로그램 폴더로 옮긴 뒤 다시 시도하세요.")?
        .into())
}
/// On the same volume as the app, so that files can be moved into place.
#[cfg(not(target_os = "linux"))]
fn staging() -> Result<PathBuf> {
    Ok(installed()?.with_file_name(".talky-update"))
}
#[cfg(target_os = "linux")]
fn staging() -> Result<PathBuf> {
    Ok(store::home().join("update"))
}

fn run(command: &mut Run) -> Result<()> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // CREATE_NO_WINDOW
    let out = command.output()?;
    ensure!(
        out.status.success(),
        "업데이트를 설치하지 못했습니다. {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

/// Move each `(new, current)` into place, keeping what was there in `old`.
/// Running programs can be moved but not overwritten. All or nothing.
#[cfg(not(target_os = "linux"))]
fn swap(files: &[(PathBuf, PathBuf)], old: &Path) -> Result<()> {
    fn shift(from: &Path, to: &Path) -> std::io::Result<()> {
        // A virus scanner may hold a new file for a moment.
        for _ in 0..20 {
            if fs::rename(from, to).is_ok() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(100));
        }
        fs::rename(from, to)
    }
    fs::create_dir_all(old)?;
    let mut moved = vec![];
    let result = (|| {
        for (i, (new, current)) in files.iter().enumerate() {
            if let Some(dir) = current.parent() {
                fs::create_dir_all(dir)?;
            }
            let kept = old.join(i.to_string());
            if current.exists() {
                shift(current, &kept)?;
                moved.push((current.clone(), kept));
            }
            shift(new, current)?;
            moved.push((new.clone(), current.clone()));
        }
        Ok(())
    })();
    if result.is_err() {
        for (from, to) in moved.iter().rev() {
            let _ = shift(to, from);
        }
    }
    result
}

#[cfg(windows)]
fn apply(dir: &Path, package: &Path) -> Result<()> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                walk(&path, out)?
            } else {
                out.push(path)
            }
        }
        Ok(())
    }
    let system = PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot")?);
    // Windows includes a tar that reads zip files.
    run(Run::new(system.join("System32/tar.exe"))
        .arg("-xf")
        .arg(package.file_name().context("zip")?)
        .current_dir(dir))?;
    let exe = installed()?;
    let root = dir.join("Talky");
    let mut files = vec![];
    walk(&root, &mut files)?;
    let program = root.join("talky.exe");
    ensure!(
        files.contains(&program),
        "업데이트 파일이 올바르지 않습니다."
    );
    // The program goes last and keeps the name it is started by.
    files.retain(|f| *f != program);
    let mut pairs = vec![];
    for file in files {
        let to = exe.with_file_name("").join(file.strip_prefix(&root)?);
        pairs.push((file, to));
    }
    pairs.push((program, exe));
    swap(&pairs, &dir.join("old"))
}
#[cfg(target_os = "macos")]
fn apply(dir: &Path, package: &Path) -> Result<()> {
    let (disk, new) = (dir.join("disk"), dir.join("Talky.app"));
    run(Run::new("/usr/bin/hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
        .args([&disk, package]))?;
    let copied = run(Run::new("/usr/bin/ditto").args([&disk.join("Talky.app"), &new]));
    let _ = run(Run::new("/usr/bin/hdiutil")
        .args(["detach", "-force"])
        .arg(&disk));
    copied?;
    swap(&[(new, installed()?)], &dir.join("old"))
}
#[cfg(target_os = "linux")]
fn apply(_: &Path, package: &Path) -> Result<()> {
    ensure!(
        std::env::current_exe()? == Path::new("/usr/bin/talky"),
        "deb 패키지로 설치한 Talky만 여기서 업데이트할 수 있습니다."
    );
    // The desktop asks for an administrator's password.
    run(Run::new("pkexec")
        .args(["env", "DEBIAN_FRONTEND=noninteractive"])
        .args(["apt-get", "install", "-y"])
        .arg(package))
}

/// The page that says what changed, where the files can also be downloaded.
pub fn notes() -> Result<()> {
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Run::new(opener)
        .arg("https://github.com/thsvkd/talky/releases/latest")
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    // Signed with a key made for this test and thrown away.
    const TEST: &str = "RWQEeRXe9itb8SzgrPor9ySgOzBn6QmMsI2ydCuZUHlmE8J857T22i1a";
    const SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RUQEeRXe9itb8QWuzqZ/adk0SLie3cPYK026/mEP0o9FtFreFsjd0XTKnvcomveqv+RppQox8cGWPc1tR9P20//x7v3heeZobAM=
trusted comment: timestamp:1798808751\tfile:SHA256SUMS\thashed
tJ9w0m05tHdi44EcZ9pH50iE3OFpZ59KCv9rWVAgSS2elR0uxJrKxBJJlTeS/LnvqMVdMpxF3krefA3srkJwCA==
";
    fn sums() -> String {
        ["windows_x64.zip", "aarch64.dmg", "amd64.deb", "arm64.deb"]
            .map(|f| {
                let digest = "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb";
                format!("{digest}  Talky_1.10.0_{f}\n")
            })
            .concat()
    }
    #[test]
    fn only_a_signed_list_counts() {
        let found = listed(&sums(), SIGNATURE, TEST, SUFFIX).unwrap();
        assert_eq!(found.version, "1.10.0");
        assert_eq!(found.file, format!("Talky_1.10.0{SUFFIX}"));
        assert!(found.digest.starts_with("ca978112"));
        assert!(listed(&sums(), SIGNATURE, TEST, "_other.zip").is_err());
        let forged = sums().replace("1.10.0", "1.11.0");
        assert!(listed(&forged, SIGNATURE, TEST, SUFFIX).is_err());
        assert!(listed(&sums(), SIGNATURE, KEY, SUFFIX).is_err());
    }
    #[test]
    fn versions_compare_by_number() {
        assert!(number("1.10.0") > number("1.9.9"));
        assert!(number("1.0").or(number("1.0.0-beta")).is_none());
        assert!(number(VERSION).is_some());
    }
    /// Run from inside an installed copy, with `TALKY_UPDATE_URL` serving a
    /// newer signed release.
    #[test]
    #[ignore = "Replaces the app this test binary was copied into"]
    fn real_update() -> Result<()> {
        let release = newer()?.context("no newer release")?;
        let dir = staging()?;
        fs::create_dir_all(&dir)?;
        let package = dir.join(&release.file);
        download(&release, &package, |_| ())?;
        apply(&dir, &package)?;
        clean();
        assert!(!dir.exists());
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    #[test]
    fn a_failed_swap_puts_everything_back() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("talky-swap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("new"))?;
        let at = |p: &str| dir.join(p);
        fs::write(at("a"), "old")?;
        fs::write(at("new/a"), "new")?;
        fs::write(at("new/b"), "new")?;
        let mut files = vec![
            (at("new/a"), at("a")),
            (at("new/b"), at("sub/b")),
            (at("new/missing"), at("c")),
        ];
        assert!(swap(&files, &at("old")).is_err());
        assert_eq!(fs::read_to_string(at("a"))?, "old");
        assert!(!at("sub/b").exists() && at("new/b").exists());
        files.pop();
        swap(&files, &at("old"))?;
        assert_eq!(fs::read_to_string(at("a"))?, "new");
        assert_eq!(fs::read_to_string(at("sub/b"))?, "new");
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
