use super::{Hotkeys, Key};
use ::windows::{
    core::{Interface, Result as ComResult, HSTRING, PWSTR},
    Win32::{
        Media::Audio::{
            eConsole, eRender, AudioSessionStateActive, AudioSessionStateExpired,
            Endpoints::IAudioEndpointVolume, IAudioClient, IAudioRenderClient,
            IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
            ISimpleAudioVolume, MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            DEVICE_STATE_ACTIVE, WAVEFORMATEX,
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
    sync::Mutex,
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
/// What Talky silenced and has not given back yet. Windows remembers the mute of
/// an app that closes its output, and applies it when the app plays again.
struct Ours {
    recording: bool,
    watching: bool,
    apps: Vec<HSTRING>,
}
static OURS: Mutex<Ours> = Mutex::new(Ours {
    recording: false,
    watching: false,
    apps: Vec::new(),
});
impl Ours {
    fn give_back(&mut self, kept: &[HSTRING]) {
        let mut found = Vec::new();
        each_app(|app| unsafe {
            if self.apps.contains(&app.id)
                && !kept.contains(&app.instance)
                && app.volume.SetMute(false, null()).is_ok()
            {
                found.push(app.id.clone());
            }
        });
        self.apps.retain(|id| !found.contains(id));
    }
}
/// The sessions that were already silent, which stay so.
pub struct Muted(Vec<HSTRING>);
impl Drop for Muted {
    fn drop(&mut self) {
        let mut ours = OURS.lock().unwrap();
        ours.recording = false;
        ours.give_back(&self.0);
        if ours.apps.is_empty() || ours.watching {
            return;
        }
        let kept = std::mem::take(&mut self.0);
        ours.watching = thread::Builder::new()
            .name("sound-restore".into())
            .spawn(move || wait_for_closed_apps(&kept))
            .is_ok();
    }
}
// shortcut: quitting Talky before the app plays again leaves that app muted in
// the volume mixer, save the list if that matters.
fn wait_for_closed_apps(kept: &[HSTRING]) {
    let mut pause = 1;
    loop {
        thread::sleep(Duration::from_secs(pause));
        pause = (pause + 1).min(30);
        let mut ours = OURS.lock().unwrap();
        if !ours.recording {
            ours.give_back(kept);
        }
        if ours.apps.is_empty() {
            ours.watching = false;
            return;
        }
    }
}
/// Mutes the apps on every output rather than the default output itself. Mixers
/// like Voicemeeter ignore that mute and play on through another device, and
/// some USB speakers stay silent after their own mute is lifted.
/// None when there is nothing to mute.
// shortcut: an app that first opens an output during a recording is heard,
// add an IAudioSessionNotification if that matters.
pub fn mute() -> Option<Muted> {
    let mut ours = OURS.lock().unwrap();
    let mut kept = Vec::new();
    each_app(|app| unsafe {
        if app.volume.GetMute().is_ok_and(|muted| muted.as_bool()) {
            if !ours.apps.contains(&app.id) {
                kept.push(app.instance);
            }
        } else if app.volume.SetMute(true, null()).is_ok() && !ours.apps.contains(&app.id) {
            ours.apps.push(app.id);
        }
    });
    ours.recording = !ours.apps.is_empty();
    ours.recording.then_some(Muted(kept))
}
/// Plays a WAV while the other apps are muted. A mixer that passes the default
/// output on to the speakers is silent too, so this goes straight to every
/// output an app is using, scaled by the volume of the default output.
pub fn play_past_mute(wav: &[u8]) {
    let _ = with_devices(|devices| unsafe {
        let usual = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let name = owned(usual.GetId()?);
        let level: IAudioEndpointVolume = usual.Activate(CLSCTX_ALL, None)?;
        let gain = if level.GetMute()?.as_bool() {
            0.
        } else {
            level.GetMasterVolumeLevelScalar()?
        };
        let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut playing = Vec::new();
        for i in 0..outputs.GetCount()? {
            let output = outputs.Item(i)?;
            if owned(output.GetId()?) == name {
                playing.extend(start(&output, wav, 1.));
                continue;
            }
            let mut used = false;
            let _ = apps_on(&output, &mut |app| used |= app.active);
            if used {
                playing.extend(start(&output, wav, gain));
            }
        }
        let bytes_per_second = u32::from_le_bytes([wav[28], wav[29], wav[30], wav[31]]);
        let length = (wav.len() - 44) as f64 / f64::from(bytes_per_second);
        // Extra time for the device buffers to drain.
        thread::sleep(Duration::from_secs_f64(length + 0.2));
        Ok(())
    });
}
/// Copies a string that Windows allocated and frees the original.
unsafe fn owned(raw: PWSTR) -> HSTRING {
    let text = HSTRING::from_wide(raw.as_wide());
    CoTaskMemFree(Some(raw.0 as _));
    text
}
/// `wav` has a 44-byte header and mono 16-bit PCM.
unsafe fn start(output: &IMMDevice, wav: &[u8], gain: f32) -> ComResult<IAudioClient> {
    let rate = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]);
    let format = WAVEFORMATEX {
        wFormatTag: 1,
        nChannels: 1,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let samples = wav[44..].as_chunks::<2>().0;
    let frames = samples.len() as u32;
    let client: IAudioClient = output.Activate(CLSCTX_ALL, None)?;
    client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
        i64::from(frames) * 10_000_000 / i64::from(rate) + 1_000_000,
        0,
        &format,
        None,
    )?;
    let frames = frames.min(client.GetBufferSize()?);
    let render: IAudioRenderClient = client.GetService()?;
    let buffer = render.GetBuffer(frames)?;
    let buffer = std::slice::from_raw_parts_mut(buffer.cast::<i16>(), frames as usize);
    for (out, sample) in buffer.iter_mut().zip(samples) {
        *out = (f32::from(i16::from_le_bytes(*sample)) * gain) as i16;
    }
    render.ReleaseBuffer(frames, 0)?;
    client.Start()?;
    Ok(client)
}
struct App {
    /// The same whenever the app plays on this output.
    id: HSTRING,
    instance: HSTRING,
    active: bool,
    volume: ISimpleAudioVolume,
}
fn each_app(mut f: impl FnMut(App)) {
    let _ = with_devices(|devices| unsafe {
        let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..outputs.GetCount()? {
            // An output that was just unplugged must not keep the others from changing.
            let _ = outputs.Item(i).and_then(|output| apps_on(&output, &mut f));
        }
        Ok(())
    });
}
/// Every app but Talky, whose chimes must stay audible. A closed app can stay
/// listed for a while, but changing it then has no lasting effect.
unsafe fn apps_on(output: &IMMDevice, f: &mut impl FnMut(App)) -> ComResult<()> {
    let manager: IAudioSessionManager2 = output.Activate(CLSCTX_ALL, None)?;
    let sessions = manager.GetSessionEnumerator()?;
    for i in 0..sessions.GetCount()? {
        let session: IAudioSessionControl2 = sessions.GetSession(i)?.cast()?;
        if session
            .GetProcessId()
            .is_ok_and(|id| id == std::process::id())
        {
            continue;
        }
        let state = session.GetState()?;
        if state == AudioSessionStateExpired {
            continue;
        }
        f(App {
            id: owned(session.GetSessionIdentifier()?),
            instance: owned(session.GetSessionInstanceIdentifier()?),
            active: state == AudioSessionStateActive,
            volume: session.cast()?,
        });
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
        each_app(|app| all.push(unsafe { app.volume.GetMute().unwrap().as_bool() }));
        all
    }
    #[test]
    #[ignore = "Mutes every app for a moment and needs a desktop session"]
    fn real_apps_round_trip() {
        assert!(silent().contains(&false), "nothing to mute");
        // One app the user silenced: it must stay so.
        let by_hand = |on: bool| {
            let mut done = false;
            each_app(|app| unsafe {
                if !done && app.volume.GetMute().unwrap().as_bool() != on {
                    app.volume.SetMute(on, null()).unwrap();
                    done = true;
                }
            });
        };
        let before = silent();
        by_hand(true);
        let mine = silent();
        let muted = mute();
        let during = silent();
        drop(muted);
        let after = silent();
        if !before.contains(&true) {
            by_hand(false);
        }
        assert!(during.iter().all(|silent| *silent));
        assert_eq!(after, mine);
    }
    #[test]
    #[ignore = "Plays the start chime while every app is muted"]
    fn start_chime_past_mute() {
        let muted = mute().unwrap();
        for wav in [crate::chime::START, crate::chime::END] {
            play_past_mute(&crate::chime::scaled(wav, 50));
        }
        drop(muted);
    }
    #[test]
    #[ignore = "Mutes every app for a few seconds and needs a desktop session"]
    fn closed_app_gets_its_sound_back() {
        let dir = std::env::temp_dir().join("talky-sound-test");
        std::fs::create_dir_all(&dir).unwrap();
        let (app, quiet) = (dir.join("talkyprobe.exe"), dir.join("quiet.wav"));
        let root = std::env::var("SystemRoot").unwrap();
        let shell = format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe");
        std::fs::copy(shell, &app).unwrap();
        let mut wav = crate::chime::START.to_vec();
        wav[44..].fill(0);
        std::fs::write(&quiet, wav).unwrap();
        let play = || {
            let script = format!(
                "$p=New-Object Media.SoundPlayer '{}';$p.PlayLooping();Start-Sleep 20",
                quiet.display()
            );
            std::process::Command::new(&app)
                .args(["-NoProfile", "-Command", &script])
                .spawn()
                .unwrap()
        };
        let state = || {
            let mut found = None;
            each_app(|app| {
                if app.id.to_string().contains("talkyprobe") {
                    found = Some(unsafe { app.volume.GetMute().unwrap().as_bool() });
                }
            });
            found
        };
        let wait = |want| {
            (0..100).any(|_| {
                thread::sleep(Duration::from_millis(100));
                state() == want
            })
        };
        let mut first = play();
        assert!(wait(Some(false)), "the app plays");
        let muted = mute().unwrap();
        assert_eq!(state(), Some(true));
        first.kill().unwrap();
        first.wait().unwrap();
        assert!(wait(None), "the app is gone");
        drop(muted);
        let mut second = play();
        assert!(wait(Some(true)), "Windows remembers the mute");
        assert!(wait(Some(false)), "Talky lifts it");
        second.kill().unwrap();
        second.wait().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
