//! X11: a passive grab plus keymap polling, paste with XTEST.
//! Wayland: evdev when the user may read it, otherwise the GlobalShortcuts
//! portal; paste with wtype (wlroots) or the RemoteDesktop portal.
//! `talky --toggle` works everywhere.
use super::{keys, Hotkeys, Key};
use anyhow::{Context, Result};
use arboard::{LinuxClipboardKind, SetExtLinux};
use ashpd::desktop::{
    global_shortcuts::{GlobalShortcuts, NewShortcut},
    remote_desktop::{DeviceType, KeyState, RemoteDesktop},
    PersistMode,
};
use futures_util::StreamExt;
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{AtomEnum, ConnectionExt, GrabMode, ModMask, Window},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

pub const ORT_LIB: &str = "libonnxruntime.so";
pub const DEFAULT_KEY: Key = (0, 120);
pub const TAKEN: &str =
    "다른 앱이 쓰고 있는 단축키이거나 이 데스크톱에서 전역 단축키를 쓸 수 없습니다.";

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}
pub fn home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").expect("home directory")).join(".local/share")
        })
        .join("talky")
}
/// Wayland does not let a window place itself, which the recording overlay
/// needs, so the windows run through XWayland.
pub fn prepare() {
    let x = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    if wayland() && x && std::env::var_os("GDK_BACKEND").is_none() {
        std::env::set_var("GDK_BACKEND", "x11");
    }
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
}
static NOTE: Mutex<String> = Mutex::new(String::new());
pub fn hotkey_note() -> String {
    NOTE.lock().unwrap().clone()
}
fn note(text: &str) {
    *NOTE.lock().unwrap() = text.into();
}

// ---- evdev -----------------------------------------------------------

struct Evdev {
    devices: Vec<evdev::Device>,
    scanned: Instant,
    state: evdev::AttributeSet<evdev::KeyCode>,
    read: Instant,
}
impl Evdev {
    fn scan() -> Vec<evdev::Device> {
        evdev::enumerate()
            .map(|(_, d)| d)
            .filter(|d| {
                d.supported_keys().is_some_and(|k| {
                    k.contains(evdev::KeyCode::KEY_ESC) || k.contains(evdev::KeyCode::BTN_SIDE)
                })
            })
            .collect()
    }
    fn open() -> Option<Self> {
        let devices = Self::scan();
        // A mouse alone is not enough to watch a keyboard shortcut.
        devices
            .iter()
            .any(|d| {
                d.supported_keys()
                    .is_some_and(|k| k.contains(evdev::KeyCode::KEY_A))
            })
            .then(|| Self {
                devices,
                scanned: Instant::now(),
                state: Default::default(),
                read: Instant::now() - Duration::from_secs(1),
            })
    }
    fn down(&mut self, code: u16) -> bool {
        if self.scanned.elapsed() > Duration::from_secs(5) {
            self.devices = Self::scan();
            self.scanned = Instant::now();
        }
        if self.read.elapsed() > Duration::from_millis(4) {
            self.state = Default::default();
            for d in &self.devices {
                if let Ok(keys) = d.get_key_state() {
                    for k in keys.iter() {
                        self.state.insert(k);
                    }
                }
            }
            self.read = Instant::now();
        }
        self.state.contains(evdev::KeyCode(code))
    }
}
impl Hotkeys for Evdev {
    fn bind(&mut self, (_, k): Key) -> bool {
        k == 0 || !keys::evdev(k).is_empty()
    }
    fn down(&mut self, vk: u32) -> bool {
        keys::evdev(vk).iter().any(|c| Evdev::down(self, *c))
    }
}

// ---- X11 -------------------------------------------------------------

struct X11 {
    conn: RustConnection,
    root: Window,
    grabbed: Vec<(u8, ModMask)>,
    map: [u8; 32],
    read: Instant,
    mouse: Option<Evdev>,
}
fn x_mods(m: u32) -> u16 {
    let mut x = 0;
    for (bit, mask) in [
        (1, ModMask::M1),
        (2, ModMask::CONTROL),
        (4, ModMask::SHIFT),
        (8, ModMask::M4),
    ] {
        if m & bit != 0 {
            x |= u16::from(mask);
        }
    }
    x
}
fn grabbable(vk: u32) -> bool {
    !matches!(vk, 4..=6 | 16..=18 | 91 | 92 | 160..=165)
}
impl X11 {
    fn open() -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        Ok(Self {
            conn,
            root,
            grabbed: vec![],
            map: [0; 32],
            read: Instant::now() - Duration::from_secs(1),
            mouse: Evdev::open(),
        })
    }
    fn key(&mut self, code: u16) -> bool {
        if self.read.elapsed() > Duration::from_millis(4) {
            if let Some(r) = self.conn.query_keymap().ok().and_then(|c| c.reply().ok()) {
                self.map = r.keys;
            }
            self.read = Instant::now();
        }
        let x = code as usize + 8;
        x < 256 && self.map[x / 8] & (1 << (x % 8)) != 0
    }
    fn release(&mut self) {
        for (code, mods) in self.grabbed.drain(..) {
            let _ = self.conn.ungrab_key(code, self.root, mods);
        }
        let _ = self.conn.flush();
    }
}
impl Hotkeys for X11 {
    fn bind(&mut self, (m, k): Key) -> bool {
        self.release();
        if k == 0 {
            return true;
        }
        let codes = keys::evdev(k);
        if codes.is_empty() {
            return false;
        }
        if !grabbable(k) {
            return true;
        }
        // Caps Lock and Num Lock must not disable the shortcut.
        let locks = [ModMask::from(0u16), ModMask::LOCK, ModMask::M2];
        let code = codes[0] as u8 + 8;
        for lock in [locks[0], locks[1], locks[2], locks[1] | locks[2]] {
            let mods = ModMask::from(x_mods(m)) | lock;
            let ok = self
                .conn
                .grab_key(
                    false,
                    self.root,
                    mods,
                    code,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .ok()
                .is_some_and(|c| c.check().is_ok());
            if !ok {
                self.release();
                return false;
            }
            self.grabbed.push((code, mods));
        }
        true
    }
    fn down(&mut self, vk: u32) -> bool {
        // The core protocol has no side buttons, only the middle one.
        if vk == 4 {
            return self
                .conn
                .query_pointer(self.root)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some_and(|r| u16::from(r.mask) & (1 << 9) != 0);
        }
        if matches!(vk, 5 | 6) {
            return self.mouse.as_mut().is_some_and(|e| Hotkeys::down(e, vk));
        }
        keys::evdev(vk).iter().any(|c| self.key(*c))
    }
    fn fired(&mut self) -> bool {
        // Drain the grabbed events; presses come from the keymap.
        while let Ok(Some(_)) = self.conn.poll_for_event() {}
        false
    }
}

// ---- GlobalShortcuts portal -------------------------------------------

fn runtime() -> &'static tokio::runtime::Runtime {
    static R: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    R.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("async runtime")
    })
}
/// Trigger in the XDG shortcuts format, for keys a desktop can bind.
fn trigger((m, k): Key) -> Option<String> {
    let name = match k {
        48..=57 => char::from(k as u8).to_string(),
        65..=90 => char::from(k as u8).to_ascii_lowercase().to_string(),
        112..=135 => format!("F{}", k - 111),
        32 => "space".into(),
        45 => "Insert".into(),
        36 => "Home".into(),
        35 => "End".into(),
        33 => "Page_Up".into(),
        34 => "Page_Down".into(),
        _ => return None,
    };
    let mut parts: Vec<&str> = [(2, "CTRL"), (1, "ALT"), (4, "SHIFT"), (8, "LOGO")]
        .iter()
        .filter(|(bit, _)| m & bit != 0)
        .map(|(_, n)| *n)
        .collect();
    parts.push(&name);
    Some(parts.join("+"))
}
#[derive(Default)]
struct Signals {
    held: AtomicBool,
    pressed: AtomicBool,
}
struct Portal {
    signals: Arc<Signals>,
    task: Option<tokio::task::JoinHandle<()>>,
    bound: Key,
}
async fn portal_session(
    k: Key,
    signals: Arc<Signals>,
    ready: std::sync::mpsc::Sender<bool>,
) -> Result<()> {
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session().await?;
    let trigger = trigger(k).context("unsupported key")?;
    // One id per key: desktops remember the trigger they stored for an id.
    let id = format!("dictate-{}-{}", k.0, k.1);
    let shortcut =
        NewShortcut::new(&id, "Talky 받아쓰기").preferred_trigger(Some(trigger.as_str()));
    let mut down = portal.receive_activated().await?;
    let mut up = portal.receive_deactivated().await?;
    let bound = portal
        .bind_shortcuts(&session, &[shortcut], None)
        .await?
        .response()?;
    let ok = !bound.shortcuts().is_empty();
    let _ = ready.send(ok);
    if !ok {
        return Ok(());
    }
    loop {
        tokio::select! {
            Some(e) = down.next() => if e.shortcut_id() == id {
                signals.held.store(true, SeqCst);
                signals.pressed.store(true, SeqCst);
            },
            Some(e) = up.next() => if e.shortcut_id() == id {
                signals.held.store(false, SeqCst);
            },
            else => break,
        }
    }
    Ok(())
}
impl Hotkeys for Portal {
    fn bind(&mut self, k: Key) -> bool {
        if k == self.bound && self.task.as_ref().is_some_and(|t| !t.is_finished()) {
            return true;
        }
        if k.1 == 0 {
            // Keep the session: rebinding would ask the user again.
            return true;
        }
        if trigger(k).is_none() {
            return false;
        }
        if let Some(t) = self.task.take() {
            t.abort();
        }
        self.signals = Default::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let signals = self.signals.clone();
        self.task = Some(runtime().spawn(async move {
            let _ = portal_session(k, signals, tx).await;
        }));
        let ok = rx.recv_timeout(Duration::from_secs(25)).unwrap_or(false);
        if ok {
            self.bound = k;
        }
        ok
    }
    fn fired(&mut self) -> bool {
        self.signals.pressed.swap(false, SeqCst)
    }
    fn edge(&self, _: Key) -> bool {
        false
    }
    fn down(&mut self, _: u32) -> bool {
        false
    }
    fn pressed(&mut self, k: Key) -> bool {
        k == self.bound && self.signals.held.load(SeqCst)
    }
}

struct Unavailable;
impl Hotkeys for Unavailable {
    fn bind(&mut self, k: Key) -> bool {
        k.1 == 0
    }
    fn down(&mut self, _: u32) -> bool {
        false
    }
}

pub fn hotkeys() -> Box<dyn Hotkeys> {
    const TOGGLE: &str =
        "데스크톱의 사용자 단축키에 talky --toggle 명령을 등록해도 녹음할 수 있습니다.";
    if !wayland() {
        return match X11::open() {
            Ok(x) => Box::new(x),
            Err(_) => {
                note(TOGGLE);
                Box::new(Unavailable)
            }
        };
    }
    if let Some(e) = Evdev::open() {
        return Box::new(e);
    }
    let portal = runtime().block_on(async { GlobalShortcuts::new().await.is_ok() });
    note(TOGGLE);
    if portal {
        Box::new(Portal {
            signals: Default::default(),
            task: None,
            bound: (0, 0),
        })
    } else {
        Box::new(Unavailable)
    }
}

// ---- focus, clipboard and paste ---------------------------------------

struct Desktop {
    conn: RustConnection,
    root: Window,
    active: u32,
}
fn desktop() -> Option<&'static Desktop> {
    static D: OnceLock<Option<Desktop>> = OnceLock::new();
    D.get_or_init(|| {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots[screen].root;
        let active = conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")
            .ok()?
            .reply()
            .ok()?
            .atom;
        Some(Desktop { conn, root, active })
    })
    .as_ref()
}
/// The focused window on X11. Wayland does not reveal it, so 1.
pub fn foreground() -> isize {
    if wayland() {
        return 1;
    }
    desktop()
        .and_then(|d| {
            d.conn
                .get_property(false, d.root, d.active, AtomEnum::WINDOW, 0, 1)
                .ok()?
                .reply()
                .ok()?
                .value32()?
                .next()
        })
        .filter(|w| *w != 0)
        .map_or(1, |w| w as isize)
}
pub fn appname(window: isize) -> String {
    if wayland() {
        return String::new();
    }
    desktop()
        .and_then(|d| {
            let r = d
                .conn
                .get_property(
                    false,
                    window as u32,
                    AtomEnum::WM_CLASS,
                    AtomEnum::STRING,
                    0,
                    256,
                )
                .ok()?
                .reply()
                .ok()?;
            // "instance\0Class\0"
            let class = r.value.split(|b| *b == 0).nth(1)?;
            Some(String::from_utf8_lossy(class).into_owned())
        })
        .unwrap_or_default()
}

/// The owner has to stay alive to serve pastes.
static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
fn with_clipboard<R>(f: impl FnOnce(&mut arboard::Clipboard) -> Result<R>) -> Result<R> {
    let mut slot = CLIPBOARD.lock().unwrap();
    if slot.is_none() {
        *slot = Some(arboard::Clipboard::new()?);
    }
    f(slot.as_mut().unwrap())
}
pub fn get_text() -> Option<String> {
    with_clipboard(|c| Ok(c.get_text()?)).ok()
}
pub fn set_text(text: &str) -> Result<()> {
    with_clipboard(|c| {
        // Shift+Insert reads the primary selection in some terminals.
        let _ = c.set().clipboard(LinuxClipboardKind::Primary).text(text);
        Ok(c.set_text(text)?)
    })
}
pub fn modifiers_down() -> bool {
    let mut keys = if wayland() {
        match Evdev::open() {
            Some(e) => Box::new(e) as Box<dyn Hotkeys>,
            None => return false,
        }
    } else {
        match X11::open() {
            Ok(x) => Box::new(x),
            Err(_) => return false,
        }
    };
    [16, 17, 18, 91, 92].iter().any(|v| keys.down(*v))
}

const SHIFT: u8 = 42;
const INSERT: u8 = 110;
fn xtest() -> Result<()> {
    let d = desktop().context("X11")?;
    // 2 is KeyPress, 3 is KeyRelease.
    for (kind, code) in [(2, SHIFT), (2, INSERT), (3, INSERT), (3, SHIFT)] {
        d.conn
            .xtest_fake_input(kind, code + 8, 0, d.root, 0, 0, 0)?
            .check()?;
    }
    d.conn.flush()?;
    Ok(())
}
fn wtype() -> bool {
    Command::new("wtype")
        .args(["-M", "shift", "-k", "Insert", "-m", "shift"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
/// GNOME and KDE ask once; the restore token keeps the permission.
async fn portal_paste() -> Result<()> {
    let token_file = crate::store::home().join("remote-desktop.token");
    let token = std::fs::read_to_string(&token_file).ok();
    let proxy = RemoteDesktop::new().await?;
    let session = proxy.create_session().await?;
    proxy
        .select_devices(
            &session,
            DeviceType::Keyboard.into(),
            token.as_deref(),
            PersistMode::ExplicitlyRevoked,
        )
        .await?
        .response()?;
    let devices = proxy.start(&session, None).await?.response()?;
    if let Some(t) = devices.restore_token() {
        let _ = std::fs::write(&token_file, t);
    }
    for (code, state) in [
        (SHIFT, KeyState::Pressed),
        (INSERT, KeyState::Pressed),
        (INSERT, KeyState::Released),
        (SHIFT, KeyState::Released),
    ] {
        proxy
            .notify_keyboard_keycode(&session, code.into(), state)
            .await?;
    }
    session.close().await?;
    Ok(())
}
pub fn paste() -> bool {
    if !wayland() {
        return xtest().is_ok();
    }
    wtype()
        || runtime()
            .block_on(async { tokio::time::timeout(Duration::from_secs(30), portal_paste()).await })
            .is_ok_and(|r| r.is_ok())
}
#[cfg(test)]
mod tests {
    use super::*;
    // Expected values: XDG shortcuts specification.
    #[test]
    fn portal_triggers() {
        assert_eq!(trigger((0, 120)).as_deref(), Some("F9"));
        assert_eq!(trigger((2 | 1, 68)).as_deref(), Some("CTRL+ALT+d"));
        assert_eq!(trigger((8 | 4, 32)).as_deref(), Some("SHIFT+LOGO+space"));
        assert_eq!(trigger((0, 163)), None);
    }
    #[test]
    fn x11_modifiers_and_grabs() {
        // X.h: ShiftMask 1, ControlMask 4, Mod1Mask 8, Mod4Mask 64.
        assert_eq!(x_mods(1 | 2 | 4 | 8), 8 | 4 | 1 | 64);
        assert!(grabbable(120) && !grabbable(163) && !grabbable(5));
    }
}
