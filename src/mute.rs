//! Silences the computer while the microphone is open, so that what it plays
//! does not end up in the transcript.
use serde_json::Value;
use std::sync::Mutex;

/// Dropping `M` brings the sound back.
pub struct Mute<M>(Mutex<Option<M>>);
/// The sound comes back when this is dropped.
pub struct Session<'a, M>(&'a Mute<M>);
impl<M> Mute<M> {
    pub fn new() -> Self {
        Self(Mutex::new(None))
    }
    /// The computer is silent once this returns, so open the microphone after it.
    pub fn session(&self, cfg: &Value, silence: impl FnOnce() -> Option<M>) -> Session<'_, M> {
        if cfg["mute"] != false {
            *self.0.lock().unwrap() = silence();
        }
        Session(self)
    }
    pub fn active(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }
    pub fn release(&self) {
        *self.0.lock().unwrap() = None;
    }
}
impl<M> Drop for Session<'_, M> {
    fn drop(&mut self) {
        self.0.release()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    struct Speaker<'a>(&'a Cell<bool>);
    impl Drop for Speaker<'_> {
        fn drop(&mut self) {
            self.0.set(false)
        }
    }
    fn silence(muted: &Cell<bool>) -> Option<Speaker<'_>> {
        muted.set(true);
        Some(Speaker(muted))
    }

    #[test]
    fn on_by_default_until_the_recording_ends() {
        // Settings saved by older versions have no "mute" entry.
        for cfg in [json!({}), json!({"mute":true}), crate::store::defaults()] {
            let muted = Cell::new(false);
            let mute = Mute::new();
            let session = mute.session(&cfg, || silence(&muted));
            assert!(muted.get() && mute.active());
            drop(session);
            assert!(!muted.get() && !mute.active());
        }
    }

    #[test]
    fn can_be_turned_off() {
        let muted = Cell::new(false);
        let mute = Mute::new();
        let _session = mute.session(&json!({"mute":false}), || silence(&muted));
        assert!(!muted.get() && !mute.active());
    }

    #[test]
    fn quitting_brings_the_sound_back() {
        let muted = Cell::new(false);
        let mute = Mute::new();
        let _session = mute.session(&json!({}), || silence(&muted));
        mute.release();
        assert!(!muted.get());
    }
}
