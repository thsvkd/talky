//! Silences the computer while the microphone is open, so that what it plays
//! does not end up in the transcript.
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// Dropping `M` brings the sound back. The number tells recordings apart.
pub struct Mute<M>(Mutex<(u64, Option<M>)>);
/// The sound comes back when this is dropped, unless a newer recording needs
/// the silence.
pub struct Session<M>(Arc<Mute<M>>, u64);
impl<M> Mute<M> {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new((0, None))))
    }
    /// The computer is silent once this returns, so open the microphone after it.
    pub fn session(
        self: &Arc<Self>,
        cfg: &Value,
        silence: impl FnOnce() -> Option<M>,
    ) -> Session<M> {
        let mut state = self.0.lock().unwrap();
        state.0 += 1;
        // The previous recording may still be playing its end chime.
        state.1 = None;
        if cfg["mute"] != false {
            state.1 = silence();
        }
        Session(self.clone(), state.0)
    }
    pub fn active(&self) -> bool {
        self.0.lock().unwrap().1.is_some()
    }
    pub fn release(&self) {
        self.0.lock().unwrap().1 = None;
    }
}
#[cfg(any(windows, test))]
impl<M> Session<M> {
    pub fn active(&self) -> bool {
        let state = self.0 .0.lock().unwrap();
        state.0 == self.1 && state.1.is_some()
    }
}
impl<M> Drop for Session<M> {
    fn drop(&mut self) {
        let mut state = self.0 .0.lock().unwrap();
        if state.0 == self.1 {
            state.1 = None;
        }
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
    fn the_next_recording_keeps_its_silence() {
        let muted = Cell::new(false);
        let mute = Mute::new();
        let first = mute.session(&json!({}), || silence(&muted));
        let second = mute.session(&json!({}), || silence(&muted));
        assert!(muted.get() && second.active() && !first.active());
        // The first one ends late, after its chime.
        drop(first);
        assert!(muted.get() && mute.active());
        drop(second);
        assert!(!muted.get());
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
