//! X11: a passive grab plus keymap polling, paste with XTEST.
//! Wayland: evdev when the user may read it, otherwise the GlobalShortcuts
//! portal; paste with wtype (wlroots) or the RemoteDesktop portal.
//! `talky --toggle` works everywhere.
use super::{keys, Hotkeys, Key};
use anyhow::{Context, Result};
use arboard::{GetExtLinux, LinuxClipboardKind, SetExtLinux};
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
    protocol::Event,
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
/// The overlay must never take the keyboard from the app being dictated into.
/// Some compositors focus any "normal" XWayland window that appears.
pub fn overlay(window: &tauri::WebviewWindow) {
    use gtk::prelude::GtkWindowExt;
    if let Ok(w) = window.gtk_window() {
        w.set_type_hint(gtk::gdk::WindowTypeHint::Utility);
    }
}
/// GTK leaves a fixed window at its 200×200 default and ignores set_size.
pub fn resize(window: &tauri::WebviewWindow, width: f64, height: f64) {
    use gtk::prelude::WidgetExt;
    let w = window.clone();
    let _ = window.run_on_main_thread(move || {
        if let Ok(w) = w.gtk_window() {
            w.set_size_request(width as i32, height as i32);
        }
    });
}
/// labwc takes the keyboard away from the target while the overlay is mapped,
/// and gives it back once it is gone. So hide it before pasting.
pub fn release_focus(app: &tauri::AppHandle) {
    use tauri::Manager;
    if !wayland() {
        return;
    }
    if let Some(rec) = app.get_webview_window("rec") {
        let _ = rec.hide();
        std::thread::sleep(Duration::from_millis(250));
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
    /// Time of the last release, to tell autorepeat from a new press.
    released: u32,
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
            released: 0,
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
            // Side buttons are only visible through evdev.
            if matches!(k, 5 | 6) && self.mouse.is_none() {
                return false;
            }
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
    // Grabbed keys arrive as events, so a tap shorter than a poll still counts.
    fn edge(&self, (_, k): Key) -> bool {
        !grabbable(k)
    }
    fn fired(&mut self) -> bool {
        let mut fire = false;
        // While the grab is held every key arrives here; only ours matter.
        let ours = self.grabbed.first().map(|g| g.0);
        while let Ok(Some(event)) = self.conn.poll_for_event() {
            match event {
                Event::KeyPress(e) if Some(e.detail) == ours => fire |= e.time != self.released,
                Event::KeyRelease(e) if Some(e.detail) == ours => self.released = e.time,
                _ => {}
            }
        }
        fire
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
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    bound: Key,
}
async fn portal_session(
    k: Key,
    signals: Arc<Signals>,
    ready: std::sync::mpsc::Sender<bool>,
    mut stop: tokio::sync::oneshot::Receiver<()>,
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
    let request = async {
        anyhow::Ok(
            portal
                .bind_shortcuts(&session, &[shortcut], None)
                .await?
                .response()?,
        )
    };
    // The caller gives up by dropping the sender, which also closes the dialog.
    let ok = tokio::select! {
        r = request => r.is_ok_and(|b| !b.shortcuts().is_empty()),
        _ = &mut stop => false,
    };
    if ok && ready.send(true).is_ok() {
        loop {
            tokio::select! {
                Some(e) = down.next() => if e.shortcut_id() == id {
                    signals.held.store(true, SeqCst);
                    signals.pressed.store(true, SeqCst);
                },
                Some(e) = up.next() => if e.shortcut_id() == id {
                    signals.held.store(false, SeqCst);
                },
                _ = &mut stop => break,
                else => break,
            }
        }
    }
    session.close().await?;
    Ok(())
}
impl Hotkeys for Portal {
    fn bind(&mut self, k: Key) -> bool {
        // Keep the session when unbinding: rebinding would ask the user again.
        let live = self.stop.as_ref().is_some_and(|s| !s.is_closed());
        if k.1 == 0 || (k == self.bound && live) {
            return true;
        }
        if trigger(k).is_none() {
            return false;
        }
        let signals = Arc::new(Signals::default());
        let (ready, result) = std::sync::mpsc::channel();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let shared = signals.clone();
        runtime().spawn(async move {
            let _ = portal_session(k, shared, ready, stopped).await;
        });
        if !result
            .recv_timeout(Duration::from_secs(25))
            .unwrap_or(false)
        {
            return false;
        }
        if let Some(old) = self.stop.replace(stop) {
            let _ = old.send(());
        }
        self.signals = signals;
        self.bound = k;
        true
    }
    fn retry(&self) -> bool {
        false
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

static NO_ESC: AtomicBool = AtomicBool::new(false);
/// The portal and the command line cannot see Esc being held.
pub fn esc_cancels() -> bool {
    !NO_ESC.load(SeqCst)
}
pub fn hotkeys() -> Box<dyn Hotkeys> {
    const TOGGLE: &str =
        "데스크톱의 사용자 단축키에 talky --toggle 명령을 등록해도 녹음할 수 있습니다.";
    if !wayland() {
        return match X11::open() {
            Ok(x) => Box::new(x),
            Err(_) => {
                note(TOGGLE);
                NO_ESC.store(true, SeqCst);
                Box::new(Unavailable)
            }
        };
    }
    if let Some(e) = Evdev::open() {
        return Box::new(e);
    }
    let portal = runtime().block_on(async { GlobalShortcuts::new().await.is_ok() });
    note(TOGGLE);
    NO_ESC.store(true, SeqCst);
    if portal {
        Box::new(Portal {
            signals: Default::default(),
            stop: None,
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
/// A stuck clipboard owner must not stall dictation, so reading gives up.
pub fn get_text() -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(arboard::Clipboard::new().and_then(|mut c| c.get_text()));
    });
    rx.recv_timeout(Duration::from_millis(1500)).ok()?.ok()
}
pub fn set_text(text: &str) -> Result<()> {
    with_clipboard(|c| Ok(c.set_text(text)?))
}
/// Shift+Insert reads the primary selection in some terminals, so a paste
/// sets both and puts the user's own selection back afterwards.
pub fn get_primary() -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(
            arboard::Clipboard::new()
                .and_then(|mut c| c.get().clipboard(LinuxClipboardKind::Primary).text()),
        );
    });
    rx.recv_timeout(Duration::from_millis(1500)).ok()?.ok()
}
pub fn set_primary(text: &str) {
    let _ = with_clipboard(|c| Ok(c.set().clipboard(LinuxClipboardKind::Primary).text(text)?));
}
pub fn modifiers_down() -> bool {
    // Opening every input device on each call is slow.
    static KEYS: Mutex<Option<Box<dyn Hotkeys + Send>>> = Mutex::new(None);
    let mut slot = KEYS.lock().unwrap();
    if slot.is_none() {
        *slot = if wayland() {
            Evdev::open().map(|e| Box::new(e) as Box<dyn Hotkeys + Send>)
        } else {
            X11::open()
                .ok()
                .map(|x| Box::new(x) as Box<dyn Hotkeys + Send>)
        };
    }
    slot.as_mut()
        .is_some_and(|keys| [16, 17, 18, 91, 92].iter().any(|v| keys.down(*v)))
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
    let asked = Instant::now();
    let start = async {
        proxy
            .select_devices(
                &session,
                DeviceType::Keyboard.into(),
                token.as_deref(),
                PersistMode::ExplicitlyRevoked,
            )
            .await?
            .response()?;
        anyhow::Ok(proxy.start(&session, None).await?.response()?)
    };
    let devices = tokio::time::timeout(Duration::from_secs(30), start).await;
    let result = match devices {
        Ok(Ok(devices)) => {
            if let Some(t) = devices.restore_token() {
                let _ = std::fs::write(&token_file, t);
            }
            // A dialog took the focus: leave the text on the clipboard.
            if asked.elapsed() > Duration::from_millis(1500) {
                Err(anyhow::anyhow!("permission dialog shown"))
            } else {
                type_paste(&proxy, &session).await
            }
        }
        Ok(Err(e)) => Err(e),
        Err(e) => Err(e.into()),
    };
    let _ = session.close().await;
    result
}
async fn type_paste(
    proxy: &RemoteDesktop<'_>,
    session: &ashpd::desktop::Session<'_, RemoteDesktop<'_>>,
) -> Result<()> {
    let mut result = Ok(());
    for code in [SHIFT, INSERT] {
        if result.is_ok() {
            result = proxy
                .notify_keyboard_keycode(session, code.into(), KeyState::Pressed)
                .await;
        }
    }
    // Release both even after a failure.
    for code in [INSERT, SHIFT] {
        let released = proxy
            .notify_keyboard_keycode(session, code.into(), KeyState::Released)
            .await;
        result = result.and(released);
    }
    Ok(result?)
}
pub fn paste() -> bool {
    if !wayland() {
        return xtest().is_ok();
    }
    wtype() || runtime().block_on(portal_paste()).is_ok()
}
fn pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl")
        .env("LC_ALL", "C")
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}
/// The name of the output that was muted.
pub struct Muted(String);
impl Drop for Muted {
    fn drop(&mut self) {
        pactl(&["set-sink-mute", &self.0, "0"]);
    }
}
/// None when the output is already muted, or without PulseAudio or PipeWire.
pub fn mute() -> Option<Muted> {
    let sink = pactl(&["get-default-sink"])?;
    if pactl(&["get-sink-mute", &sink])? != "Mute: no" {
        return None;
    }
    pactl(&["set-sink-mute", &sink, "1"])?;
    Some(Muted(sink))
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
