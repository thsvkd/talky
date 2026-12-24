use crate::*;
use std::{ptr::null_mut, sync::mpsc};
use windows_sys::Win32::{
    Foundation::*,
    System::{DataExchange::GetClipboardSequenceNumber, Threading::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
pub fn foreground() -> isize {
    unsafe { GetForegroundWindow() as isize }
}
pub fn appname(w: isize) -> String {
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(w as _, &mut id);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if p.is_null() {
            return String::new();
        }
        let mut buf = [0; 1024];
        let mut n = 1024;
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut n);
        CloseHandle(p);
        if ok == 0 {
            return String::new();
        }
        std::path::Path::new(&String::from_utf16_lossy(&buf[..n as usize]))
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}
pub fn clipboard(text: String, target: isize, restore: bool) -> Result<bool> {
    let mut clip = arboard::Clipboard::new()?;
    let old = if restore && target != 0 {
        clip.get_text().ok()
    } else {
        None
    };
    clip.set_text(text)?;
    drop(clip);
    if target == 0 || target != foreground() {
        return Ok(false);
    }
    for _ in 0..25 {
        if ![16, 17, 18, 91, 92].iter().any(|x| down(*x)) {
            break;
        }
        thread::sleep(Duration::from_millis(12))
    }
    if foreground() != target || [16, 17, 18, 91, 92].iter().any(|x| down(*x)) {
        return Ok(false);
    }
    let seq = unsafe { GetClipboardSequenceNumber() };
    unsafe {
        for (vk, f) in [(17, 0), (86, 0), (86, 2), (17, 2)] {
            keybd_event(vk, 0, f, 0)
        }
    }
    if let Some(t) = old {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1800));
            if unsafe { GetClipboardSequenceNumber() } == seq {
                if let Ok(mut c) = arboard::Clipboard::new() {
                    let _ = c.set_text(t);
                }
            }
        });
    }
    Ok(true)
}
fn down(v: u32) -> bool {
    unsafe { GetAsyncKeyState(v as i32) < 0 }
}
pub type Key = (u32, u32);
pub type Request = (Key, mpsc::SyncSender<bool>);
pub fn key(c: &V) -> Key {
    (
        c["key"][0].as_u64().unwrap_or(0) as u32,
        c["key"][1].as_u64().unwrap_or(0) as u32,
    )
}
fn pressed((m, k): Key) -> bool {
    down(k)
        && (m & 1 == 0 || down(18))
        && (m & 2 == 0 || down(17))
        && (m & 4 == 0 || down(16))
        && (m & 8 == 0 || down(91) || down(92))
}
fn special(k: u32) -> bool {
    matches!(k,4..=6|16..=18|91|92|160..=165)
}
fn bind((m, k): Key) -> bool {
    k == 0 || special(k) || unsafe { RegisterHotKey(null_mut(), 73, 0x4000 | m, k) != 0 }
}
pub fn register(s: &Core, k: Key) -> bool {
    let (tx, rx) = mpsc::sync_channel(1);
    if s.keys.send((k, tx)).is_err() {
        return false;
    }
    rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
}
pub fn listen(app: AppHandle, rx: mpsc::Receiver<Request>) {
    thread::spawn(move || {
        let mut bound = (0, 0);
        let mut was = false;
        let mut held = None::<Instant>;
        let s = app.state::<Core>();
        let mut last = Instant::now();
        let mut next_retry = Instant::now();
        loop {
            if bound.1 == 0
                && !s.editing.load(SeqCst)
                && next_retry.elapsed() > Duration::from_secs(3)
            {
                next_retry = Instant::now();
                let desired = key(&s.config());
                if desired.1 != 0 && bind(desired) {
                    bound = desired;
                    was = pressed(bound);
                    s.hooked.store(true, SeqCst);
                    notify(&app);
                }
            }
            if let Ok((next, tx)) = rx.try_recv() {
                unsafe {
                    UnregisterHotKey(null_mut(), 73);
                }
                let ok = bind(next);
                if ok {
                    bound = next
                } else if !bind(bound) {
                    bound = (0, 0)
                }
                s.hooked.store(bound.1 != 0, SeqCst);
                was = pressed(bound);
                let _ = tx.send(ok);
            }
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            let mut fire = false;
            unsafe {
                while PeekMessageW(&mut msg, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0 {
                    fire |= msg.wParam == 73;
                }
            }
            let active = bound.1 != 0 && pressed(bound);
            fire |= special(bound.1) && active && !was;
            was = active;
            let stage = s.phase.load(SeqCst);
            if stage == 0 {
                held = None
            }
            if !s.editing.load(SeqCst) {
                if stage != 0 && bound.1 != 27 && down(27) {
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
            if last.elapsed() > Duration::from_secs(3600) {
                let cfg = s.config();
                if let Ok(db) = s.db.lock() {
                    let _ = store::purge(&db, &cfg);
                }
                last = Instant::now();
            }
            thread::sleep(Duration::from_millis(if stage == 1 || special(bound.1) {
                10
            } else {
                20
            }))
        }
    });
}
