//! An active event tap follows the keys and swallows the bound shortcut.
//! It needs the Accessibility permission, as does pasting.
use super::{keys, Hotkeys, Key};
use anyhow::Result;
use core_foundation::{
    base::{CFHash, CFType, CFTypeRef, TCFType},
    boolean::CFBoolean,
    dictionary::{CFDictionary, CFDictionaryRef},
    runloop::{kCFRunLoopCommonModes, CFRunLoop},
    string::{CFString, CFStringRef},
};
use core_graphics::{
    event::{
        CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions,
        CGEventTapPlacement, CGEventType, CallbackResult, EventField,
    },
    event_source::{CGEventSource, CGEventSourceStateID},
};
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use std::{
    collections::HashSet,
    ffi::c_void,
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
}
/// Identifies the focused window of a process, or 0 when it cannot tell.
fn window_of(pid: i32) -> u32 {
    if !trusted(false) {
        return 0;
    }
    unsafe {
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            return 0;
        }
        let app = CFType::wrap_under_create_rule(app);
        AXUIElementSetMessagingTimeout(app.as_CFTypeRef(), 0.2);
        let name = CFString::from_static_string("AXFocusedWindow");
        let mut window = std::ptr::null();
        if AXUIElementCopyAttributeValue(
            app.as_CFTypeRef(),
            name.as_concrete_TypeRef(),
            &mut window,
        ) != 0
            || window.is_null()
        {
            return 0;
        }
        // Equal elements hash equally.
        CFHash(CFType::wrap_under_create_rule(window).as_CFTypeRef()) as u32
    }
}
fn trusted(prompt: bool) -> bool {
    unsafe {
        let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
        let value = CFBoolean::from(prompt);
        let options = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), value.as_CFType())]);
        AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef())
    }
}

/// Mouse buttons share the state set with keys, above the keycode range.
const MOUSE: u16 = 0x100;

#[derive(Default)]
struct State {
    fired: bool,
    down: HashSet<u16>,
    swallow: HashSet<u16>,
    bound: Key,
}

fn mouse_vk(button: i64) -> u32 {
    match button {
        2 => 4,
        3 => 5,
        4 => 6,
        _ => 0,
    }
}
fn codes(vk: u32) -> Vec<u16> {
    match vk {
        4 => vec![MOUSE + 2],
        5 => vec![MOUSE + 3],
        6 => vec![MOUSE + 4],
        _ => keys::mac(vk).to_vec(),
    }
}
/// Per-side modifier bits (`NX_DEVICE*KEYMASK`) reported by flags events.
fn modifier_bit(code: u16) -> Option<u64> {
    Some(match code {
        59 => 0x1,
        56 => 0x2,
        60 => 0x4,
        55 => 0x8,
        54 => 0x10,
        58 => 0x20,
        61 => 0x40,
        62 => 0x2000,
        _ => return None,
    })
}
fn flags() -> Option<CGEventFlags> {
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
    Some(CGEvent::new(source).ok()?.get_flags())
}
/// False for a modifier that the system no longer reports as held.
fn still_held(code: u16, flags: CGEventFlags) -> bool {
    let needed = match code {
        54 | 55 => CGEventFlags::CGEventFlagCommand,
        56 | 60 => CGEventFlags::CGEventFlagShift,
        58 | 61 => CGEventFlags::CGEventFlagAlternate,
        59 | 62 => CGEventFlags::CGEventFlagControl,
        _ => return true,
    };
    flags.contains(needed)
}
fn mask(flags: CGEventFlags) -> u32 {
    (flags.contains(CGEventFlags::CGEventFlagAlternate) as u32)
        | (flags.contains(CGEventFlags::CGEventFlagControl) as u32) << 1
        | (flags.contains(CGEventFlags::CGEventFlagShift) as u32) << 2
        | (flags.contains(CGEventFlags::CGEventFlagCommand) as u32) << 3
}

fn handle(state: &Mutex<State>, kind: CGEventType, event: &CGEvent) -> CallbackResult {
    let mut s = state.lock().unwrap();
    let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
    match kind {
        CGEventType::KeyDown => {
            s.down.insert(code);
            let (m, vk) = s.bound;
            // Modifier-only and mouse shortcuts keep their normal action.
            if modifier_bit(code).is_none()
                && codes(vk).contains(&code)
                && mask(event.get_flags()) == m
            {
                // Remember the press itself: a tap can end between two polls.
                if s.swallow.insert(code) {
                    s.fired = true;
                }
            }
            if s.swallow.contains(&code) {
                return CallbackResult::Drop;
            }
        }
        CGEventType::KeyUp => {
            s.down.remove(&code);
            if s.swallow.remove(&code) {
                return CallbackResult::Drop;
            }
        }
        CGEventType::FlagsChanged => {
            if let Some(bit) = modifier_bit(code) {
                if event.get_flags().bits() & bit != 0 {
                    s.down.insert(code);
                } else {
                    s.down.remove(&code);
                }
            }
        }
        CGEventType::OtherMouseDown | CGEventType::OtherMouseUp => {
            let n = event.get_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER);
            if mouse_vk(n) != 0 {
                if matches!(kind, CGEventType::OtherMouseDown) {
                    s.down.insert(MOUSE + n as u16);
                } else {
                    s.down.remove(&(MOUSE + n as u16));
                }
            }
        }
        _ => {}
    }
    CallbackResult::Keep
}

fn tap(state: Arc<Mutex<State>>) -> Option<CFRunLoop> {
    let (ready, result) = mpsc::channel();
    thread::spawn(move || {
        let port = Arc::new(std::sync::atomic::AtomicPtr::<std::ffi::c_void>::new(
            std::ptr::null_mut(),
        ));
        let enabled = port.clone();
        let tap = CGEventTap::new(
            CGEventTapLocation::Session,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            vec![
                CGEventType::KeyDown,
                CGEventType::KeyUp,
                CGEventType::FlagsChanged,
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
            ],
            move |_, kind, event| {
                if matches!(
                    kind,
                    CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
                ) {
                    let p = enabled.load(std::sync::atomic::Ordering::SeqCst);
                    if !p.is_null() && trusted(false) {
                        unsafe { CGEventTapEnable(p, true) }
                    }
                    state.lock().unwrap().down.clear();
                    state.lock().unwrap().swallow.clear();
                    return CallbackResult::Keep;
                }
                handle(&state, kind, event)
            },
        );
        let Ok(tap) = tap else {
            let _ = ready.send(None);
            return;
        };
        port.store(
            tap.mach_port().as_concrete_TypeRef() as *mut std::ffi::c_void,
            std::sync::atomic::Ordering::SeqCst,
        );
        let Ok(source) = tap.mach_port().create_runloop_source(0) else {
            let _ = ready.send(None);
            return;
        };
        CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
        tap.enable();
        let _ = ready.send(Some(CFRunLoop::get_current()));
        CFRunLoop::run_current();
    });
    result.recv_timeout(Duration::from_secs(2)).ok().flatten()
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapEnable(port: *mut std::ffi::c_void, enable: bool);
}

struct Mac {
    state: Arc<Mutex<State>>,
    /// The tap thread's run loop; stopping it removes the tap.
    tapped: Option<CFRunLoop>,
    prompted: bool,
    checked: Instant,
}
impl Hotkeys for Mac {
    fn bind(&mut self, k: Key) -> bool {
        if self.tapped.is_none() {
            if !trusted(false) {
                if k.1 != 0 && !self.prompted {
                    self.prompted = true;
                    trusted(true);
                }
                return k.1 == 0;
            }
            self.tapped = tap(self.state.clone());
        }
        self.state.lock().unwrap().bound = k;
        k.1 == 0 || (self.tapped.is_some() && !codes(k.1).is_empty())
    }
    fn fired(&mut self) -> bool {
        std::mem::take(&mut self.state.lock().unwrap().fired)
    }
    // Ordinary keys are reported as events; modifiers and buttons are polled.
    fn edge(&self, (_, k): Key) -> bool {
        codes(k)
            .iter()
            .any(|c| modifier_bit(*c).is_some() || *c >= MOUSE)
    }
    fn down(&mut self, vk: u32) -> bool {
        let mut s = self.state.lock().unwrap();
        // Locking the screen can swallow a modifier's release.
        if s.down.iter().any(|c| modifier_bit(*c).is_some()) {
            if let Some(flags) = flags() {
                s.down.retain(|c| still_held(*c, flags));
            }
        }
        codes(vk).iter().any(|c| s.down.contains(c))
    }
    fn lost(&mut self) -> bool {
        if self.checked.elapsed() < Duration::from_secs(2) {
            return false;
        }
        self.checked = Instant::now();
        if self.tapped.is_none() || trusted(false) {
            return false;
        }
        if let Some(run_loop) = self.tapped.take() {
            run_loop.stop();
        }
        self.state.lock().unwrap().down.clear();
        self.state.lock().unwrap().swallow.clear();
        true
    }
}
pub fn hotkeys() -> Box<dyn Hotkeys> {
    Box::new(Mac {
        state: Default::default(),
        tapped: None,
        prompted: false,
        checked: Instant::now(),
    })
}

pub const ORT_LIB: &str = "libonnxruntime.dylib";
/// Right Option. F9 is a media key on Mac keyboards.
pub const DEFAULT_KEY: Key = (0, 165);
pub const TAKEN: &str = "단축키를 쓰려면 시스템 설정의 손쉬운 사용에서 Talky를 허용하세요.";
pub fn prepare() {}
pub fn esc_cancels() -> bool {
    true
}
/// macOS has no primary selection.
pub fn get_primary() -> Option<String> {
    None
}
pub fn set_primary(_: &str) {}
pub fn overlay(_: &tauri::WebviewWindow) {}
pub fn resize(_: &tauri::WebviewWindow, _: f64, _: f64) {}
pub fn release_focus(_: &tauri::AppHandle) {}
pub fn hotkey_note() -> String {
    if trusted(false) {
        String::new()
    } else {
        "시스템 설정 → 개인정보 보호 및 보안 → 손쉬운 사용에서 Talky를 허용하면 연결합니다.".into()
    }
}
pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("home directory"))
        .join("Library/Application Support/Talky")
}

/// The frontmost application's process id above its focused window, or 0
/// (copy only) when unknown.
pub fn foreground() -> isize {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map_or(0, |a| {
            let pid = a.processIdentifier();
            ((pid as isize) << 32) | window_of(pid) as isize
        })
}
pub fn appname(target: isize) -> String {
    NSRunningApplication::runningApplicationWithProcessIdentifier((target >> 32) as _)
        .and_then(|a| a.localizedName())
        .map(|n| n.to_string())
        .unwrap_or_default()
}
pub fn get_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}
pub fn set_text(text: &str) -> Result<()> {
    Ok(arboard::Clipboard::new()?.set_text(text)?)
}
pub fn modifiers_down() -> bool {
    flags().is_some_and(|f| mask(f) != 0)
}
pub fn paste() -> bool {
    if !trusted(false) {
        return false;
    }
    let Ok(source) = CGEventSource::new(CGEventSourceStateID::HIDSystemState) else {
        return false;
    };
    for down in [true, false] {
        let Ok(e) = CGEvent::new_keyboard_event(source.clone(), 9, down) else {
            return false;
        };
        e.set_flags(CGEventFlags::CGEventFlagCommand);
        e.post(CGEventTapLocation::HID);
    }
    true
}

#[repr(C)]
struct Property {
    selector: u32,
    scope: u32,
    element: u32,
}
#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyData(
        object: u32,
        property: *const Property,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut u32,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        object: u32,
        property: *const Property,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const u32,
    ) -> i32;
}
const fn property(selector: &[u8; 4], scope: &[u8; 4]) -> Property {
    Property {
        selector: u32::from_be_bytes(*selector),
        scope: u32::from_be_bytes(*scope),
        element: 0,
    }
}
const DEFAULT_OUTPUT: Property = property(b"dOut", b"glob");
const MUTE: Property = property(b"mute", b"outp");
const VOLUME: Property = property(b"vmvc", b"outp");
/// Every property used here holds four bytes.
fn read(object: u32, property: &Property) -> Option<u32> {
    let (mut size, mut data) = (4, 0);
    // SAFETY: `size` limits the write to `data`.
    let status = unsafe {
        AudioObjectGetPropertyData(object, property, 0, std::ptr::null(), &mut size, &mut data)
    };
    (status == 0).then_some(data)
}
fn write(object: u32, property: &Property, data: u32) -> bool {
    // SAFETY: `data` is four bytes and outlives the call.
    unsafe { AudioObjectSetPropertyData(object, property, 0, std::ptr::null(), 4, &data) == 0 }
}
/// The output device that was silenced and what to put back.
pub struct Muted {
    device: u32,
    property: &'static Property,
    before: u32,
}
impl Drop for Muted {
    fn drop(&mut self) {
        write(self.device, self.property, self.before);
    }
}
/// None when the output is already silent or has no control, like many
/// HDMI displays.
pub fn mute() -> Option<Muted> {
    const SYSTEM: u32 = 1;
    let device = read(SYSTEM, &DEFAULT_OUTPUT)?;
    // Some devices have a volume but no mute switch.
    for (property, silent) in [(&MUTE, 1), (&VOLUME, 0f32.to_bits())] {
        let Some(before) = read(device, property) else {
            continue;
        };
        if before == silent {
            return None;
        }
        if write(device, property, silent) {
            return Some(Muted {
                device,
                property,
                before,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Mutes the real speakers for a moment"]
    fn real_output_round_trip() {
        let device = read(1, &DEFAULT_OUTPUT).unwrap();
        let wait = || thread::sleep(Duration::from_millis(200));
        let volume = read(device, &VOLUME);
        assert_eq!(read(device, &MUTE), Some(0), "unmute the speakers first");
        let muted = mute().unwrap();
        wait();
        assert_eq!(read(device, &MUTE), Some(1));
        // Already silent: the user's own mute stays.
        assert!(mute().is_none());
        drop(muted);
        wait();
        assert_eq!(read(device, &MUTE), Some(0));
        assert_eq!(read(device, &VOLUME), volume);
        // The fallback for devices without a mute switch.
        let before = volume.unwrap();
        assert!(write(device, &VOLUME, 0f32.to_bits()));
        wait();
        assert_eq!(read(device, &VOLUME), Some(0f32.to_bits()));
        drop(Muted {
            device,
            property: &VOLUME,
            before,
        });
        wait();
        assert_eq!(read(device, &VOLUME), volume);
    }
    #[test]
    fn modifier_mask_matches_key_tuple() {
        let f = CGEventFlags::CGEventFlagControl | CGEventFlags::CGEventFlagCommand;
        assert_eq!(mask(f), 2 | 8);
        assert_eq!(mask(CGEventFlags::CGEventFlagAlternate), 1);
        assert_eq!(mask(CGEventFlags::CGEventFlagShift), 4);
        assert_eq!(codes(5), [MOUSE + 3]);
        assert!(still_held(59, f) && still_held(55, f) && still_held(9, f));
        assert!(!still_held(61, f) && !still_held(56, CGEventFlags::empty()));
    }
}
