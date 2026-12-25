//! Everything that differs between Windows, macOS and Linux.
//! Key codes are Windows virtual-key codes on every platform, so saved
//! settings and the web key editor stay the same.
use crate::*;
use std::sync::mpsc;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

#[cfg(unix)]
mod keys;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
mod vault;
#[cfg(unix)]
pub use unix::{clipboard, crypt};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

/// (modifier mask: 1 Alt, 2 Ctrl, 4 Shift, 8 Win/Cmd/Super, virtual key)
pub type Key = (u32, u32);
pub type Request = (Key, mpsc::SyncSender<bool>);

pub trait Hotkeys {
    /// Releases the previous key and claims `k`. A zero key only releases.
    fn bind(&mut self, k: Key) -> bool;
    /// The system reported the bound key as pressed.
    fn fired(&mut self) -> bool {
        false
    }
    /// Whether a press has to be detected from the key state.
    fn edge(&self, _k: Key) -> bool {
        true
    }
    fn down(&mut self, vk: u32) -> bool;
    /// Whether to keep trying after a failed bind. Not when each try asks
    /// the user.
    fn retry(&self) -> bool {
        true
    }
    /// The bound key stopped working and has to be claimed again.
    fn lost(&mut self) -> bool {
        false
    }
    fn pressed(&mut self, (m, k): Key) -> bool {
        self.down(k)
            && (m & 1 == 0 || self.down(18))
            && (m & 2 == 0 || self.down(17))
            && (m & 4 == 0 || self.down(16))
            && (m & 8 == 0 || self.down(91) || self.down(92))
    }
}

/// A plain or combined key shortcut does not start with more modifiers held.
fn extra_modifiers(keys: &mut dyn Hotkeys, (m, k): Key) -> bool {
    if matches!(k, 4..=6 | 16..=18 | 91 | 92 | 160..=165) {
        return false;
    }
    [(1, 18), (2, 17), (4, 16), (8, 91), (8, 92)]
        .iter()
        .any(|(bit, vk)| m & bit == 0 && keys.down(*vk))
}

pub fn key(c: &V) -> Key {
    (
        c["key"][0].as_u64().unwrap_or(0) as u32,
        c["key"][1].as_u64().unwrap_or(0) as u32,
    )
}
pub fn register(s: &Core, k: Key) -> bool {
    let (tx, rx) = mpsc::sync_channel(1);
    if s.keys.send((k, tx)).is_err() {
        return false;
    }
    // A desktop may ask the user to confirm the shortcut.
    rx.recv_timeout(Duration::from_secs(if cfg!(windows) { 2 } else { 30 }))
        .unwrap_or(false)
}
pub fn listen(app: AppHandle, rx: mpsc::Receiver<Request>) {
    thread::spawn(move || {
        let mut keys = hotkeys();
        let mut bound = (0, 0);
        let mut was = false;
        let mut held = None::<Instant>;
        let s = app.state::<Core>();
        let mut last = Instant::now();
        let mut next_retry = Instant::now();
        loop {
            if keys.lost() {
                bound = (0, 0);
                s.hooked.store(false, SeqCst);
                notify(&app);
            }
            if bound.1 == 0
                && keys.retry()
                && !s.editing.load(SeqCst)
                && next_retry.elapsed() > Duration::from_secs(3)
            {
                next_retry = Instant::now();
                let desired = key(&s.config());
                if desired.1 != 0 && keys.bind(desired) {
                    bound = desired;
                    was = keys.pressed(bound);
                    s.hooked.store(true, SeqCst);
                    notify(&app);
                }
            }
            if let Ok((next, tx)) = rx.try_recv() {
                let ok = keys.bind(next);
                if ok {
                    bound = next
                } else if !keys.bind(bound) {
                    bound = (0, 0)
                }
                s.hooked.store(bound.1 != 0, SeqCst);
                was = bound.1 != 0 && keys.pressed(bound);
                let _ = tx.send(ok);
            }
            let mut fire = keys.fired();
            let active = bound.1 != 0 && keys.pressed(bound);
            fire |= keys.edge(bound) && active && !was && !extra_modifiers(keys.as_mut(), bound);
            // A cleared shortcut must not fire, whatever the backend still holds.
            fire &= bound.1 != 0;
            was = active;
            let stage = s.phase.load(SeqCst);
            if stage == 0 {
                held = None
            }
            if !s.editing.load(SeqCst) {
                if stage != 0 && bound.1 != 27 && keys.down(27) {
                    cancel(&app);
                    held = None
                } else if fire && stage == 0 {
                    if start(&app, Job::Mic(true)).is_ok() {
                        held = Some(Instant::now())
                    }
                } else if stage == 1 {
                    if held.is_some() && !active {
                        let t = held.take().unwrap().elapsed();
                        if t >= Duration::from_millis(280)
                            || !s.config()["tap"].as_bool().unwrap_or(false)
                        {
                            stop(&app)
                        }
                    } else if fire && held.is_none() {
                        stop(&app)
                    }
                }
            }
            // Save where the overlay was dragged once it has come to rest.
            let settled = s
                .moved
                .lock()
                .unwrap()
                .take_if(|t| t.elapsed() > Duration::from_millis(500));
            if settled.is_some() {
                let mut cfg = s.config();
                cfg["overlay_pos"] = serde_json::json!(*s.pos.lock().unwrap());
                let _ = persist(&app, cfg);
            }
            if last.elapsed() > Duration::from_secs(3600) {
                let cfg = s.config();
                if let Ok(db) = s.db.lock() {
                    let _ = store::purge(&db, &cfg);
                }
                last = Instant::now();
            }
            thread::sleep(Duration::from_millis(if stage == 1 || keys.edge(bound) {
                10
            } else {
                20
            }))
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake(Vec<u32>);
    impl Hotkeys for Fake {
        fn bind(&mut self, _: Key) -> bool {
            true
        }
        fn down(&mut self, vk: u32) -> bool {
            self.0.contains(&vk)
        }
    }
    #[test]
    fn a_shortcut_needs_exactly_its_modifiers() {
        assert!(!extra_modifiers(&mut Fake(vec![120]), (0, 120)));
        assert!(extra_modifiers(&mut Fake(vec![18, 120]), (0, 120)));
        assert!(!extra_modifiers(&mut Fake(vec![17, 68]), (2, 68)));
        assert!(extra_modifiers(&mut Fake(vec![17, 16, 68]), (2, 68)));
        assert!(extra_modifiers(&mut Fake(vec![92, 68]), (2, 68)));
        // Modifier-only and mouse shortcuts work while other keys are held.
        assert!(!extra_modifiers(&mut Fake(vec![16, 165]), (0, 165)));
        assert!(!extra_modifiers(&mut Fake(vec![17, 5]), (0, 5)));
    }
}
