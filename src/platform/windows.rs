use super::{Hotkeys, Key};
use ::windows::{
    core::{Interface, Result as ComResult, HSTRING},
    Win32::{
        Media::Audio::{
            eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
            ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
            COINIT_MULTITHREADED,
        },
    },
};
use anyhow::{ensure, Result};
use std::{
    path::PathBuf,
    ptr::{null, null_mut},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::Cryptography::*,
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
fn special(k: u32) -> bool {
    matches!(k,4..=6|16..=18|91|92|160..=165)
}
struct Win {
    fire: bool,
}
impl Hotkeys for Win {
    fn bind(&mut self, (m, k): Key) -> bool {
        unsafe {
            UnregisterHotKey(null_mut(), 73);
        }
        k == 0 || special(k) || unsafe { RegisterHotKey(null_mut(), 73, 0x4000 | m, k) != 0 }
    }
    fn fired(&mut self) -> bool {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        let mut fire = std::mem::take(&mut self.fire);
        unsafe {
            while PeekMessageW(&mut msg, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0 {
                fire |= msg.wParam == 73;
            }
        }
        fire
    }
    fn edge(&self, (_, k): Key) -> bool {
        special(k)
    }
    fn down(&mut self, v: u32) -> bool {
        down(v)
    }
}
pub fn hotkeys() -> Box<dyn Hotkeys> {
    Box::new(Win { fire: false })
}
pub const ORT_LIB: &str = "onnxruntime.dll";
pub const DEFAULT_KEY: Key = (0, 120);
pub const TAKEN: &str = "다른 앱이 쓰고 있거나 Windows가 예약한 단축키입니다.";
pub fn prepare() {}
pub fn esc_cancels() -> bool {
    true
}
pub fn overlay(_: &tauri::WebviewWindow) {}
pub fn resize(_: &tauri::WebviewWindow, _: f64, _: f64) {}
pub fn release_focus(_: &tauri::AppHandle) {}
pub fn hotkey_note() -> String {
    String::new()
}
pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("local profile"))
        .join("Talky")
        .join("desktop")
}
pub fn crypt(bytes: &[u8], seal: bool) -> Result<Vec<u8>> {
    let data = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_ptr() as _,
    };
    unsafe {
        let mut out = std::mem::zeroed();
        let ok = if seal {
            CryptProtectData(&data, null(), null(), null(), null(), 1, &mut out)
        } else {
            CryptUnprotectData(&data, null_mut(), null(), null(), null(), 1, &mut out)
        };
        ensure!(ok != 0, "Windows 계정 암호화 정보를 확인하세요.");
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        Ok(result)
    }
}
/// The session IDs of the apps that were muted.
pub struct Muted(Vec<HSTRING>);
impl Drop for Muted {
    fn drop(&mut self) {
        each_app(|id, volume| unsafe {
            if self.0.contains(&id) {
                let _ = volume.SetMute(false, std::ptr::null());
            }
        });
    }
}
/// Mutes the apps on every output rather than the default output itself. Mixers
/// like Voicemeeter ignore that mute and play on through another device, and
/// some USB speakers stay silent after their own mute is lifted.
/// None when there is nothing to mute.
// shortcut: an app that first opens an output during a recording is heard,
// add an IAudioSessionNotification if that matters.
pub fn mute() -> Option<Muted> {
    let mut muted = Vec::new();
    each_app(|id, volume| unsafe {
        let on = volume.GetMute().is_ok_and(|muted| !muted.as_bool());
        if on && volume.SetMute(true, std::ptr::null()).is_ok() {
            muted.push(id);
        }
    });
    (!muted.is_empty()).then_some(Muted(muted))
}
fn each_app(mut f: impl FnMut(HSTRING, &ISimpleAudioVolume)) {
    let _ = with_devices(|devices| unsafe {
        let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..outputs.GetCount()? {
            // An output that was just unplugged must not keep the others from changing.
            let _ = outputs.Item(i).and_then(|output| apps_on(&output, &mut f));
        }
        Ok(())
    });
}
unsafe fn apps_on(
    output: &IMMDevice,
    f: &mut impl FnMut(HSTRING, &ISimpleAudioVolume),
) -> ComResult<()> {
    let manager: IAudioSessionManager2 = output.Activate(CLSCTX_ALL, None)?;
    let sessions = manager.GetSessionEnumerator()?;
    for i in 0..sessions.GetCount()? {
        let session: IAudioSessionControl2 = sessions.GetSession(i)?.cast()?;
        let raw = session.GetSessionInstanceIdentifier()?;
        let id = HSTRING::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0 as _));
        f(id, &session.cast()?);
    }
    Ok(())
}
fn with_devices<T>(f: impl FnOnce(&IMMDeviceEnumerator) -> ComResult<T>) -> ComResult<T> {
    unsafe {
        // Fails when the thread already runs COM in another mode, which works too.
        let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let result = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).and_then(|d| f(&d));
        if started {
            CoUninitialize();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn silent() -> Vec<bool> {
        let mut all = Vec::new();
        each_app(|_, volume| all.push(unsafe { volume.GetMute().unwrap().as_bool() }));
        all
    }
    #[test]
    #[ignore = "Mutes every app for a moment and needs a desktop session"]
    fn real_apps_round_trip() {
        let before = silent();
        assert!(before.contains(&false), "nothing to mute");
        let muted = mute().unwrap();
        assert!(silent().iter().all(|silent| *silent));
        // Already silent: the user's own mutes stay.
        assert!(mute().is_none());
        drop(muted);
        assert_eq!(silent(), before);
    }
}
