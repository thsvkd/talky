//! Silences the computer while the microphone is open, so that what it plays
//! does not end up in the transcript.
use serde_json::Value;
use std::sync::Mutex;

enum State<M> {
    Idle,
    Recording,
    /// Dropping `M` brings the sound back.
    Muted(M),
}
/// The number of the latest recording, and its state.
pub struct Mute<M>(Mutex<(u64, State<M>)>);
/// The sound comes back when this is dropped.
pub struct Session<'a, M> {
    mute: &'a Mute<M>,
    pub id: u64,
}
impl<M> Mute<M> {
    pub fn new() -> Self {
        Self(Mutex::new((0, State::Idle)))
    }
    pub fn session(&self, cfg: &Value) -> Session<'_, M> {
        let mut latest = self.0.lock().unwrap();
        latest.0 += 1;
        if cfg["mute"] != false {
            latest.1 = State::Recording;
        }
        Session {
            mute: self,
            id: latest.0,
        }
    }
    /// The start chime calls this when it ends, which may be after recording `id`.
    pub fn engage(&self, id: u64, silence: impl FnOnce() -> Option<M>) {
        let mut latest = self.0.lock().unwrap();
        if latest.0 == id && matches!(latest.1, State::Recording) {
            if let Some(muted) = silence() {
                latest.1 = State::Muted(muted);
            }
        }
    }
    pub fn release(&self) {
        self.0.lock().unwrap().1 = State::Idle;
    }
}
impl<M> Drop for Session<'_, M> {
    fn drop(&mut self) {
        self.mute.release()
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
            let session = mute.session(&cfg);
            mute.engage(session.id, || silence(&muted));
            assert!(muted.get());
            drop(session);
            assert!(!muted.get());
        }
    }

    #[test]
    fn can_be_turned_off() {
        let muted = Cell::new(false);
        let mute = Mute::new();
        let session = mute.session(&json!({"mute":false}));
        mute.engage(session.id, || silence(&muted));
        assert!(!muted.get());
    }

    #[test]
    fn a_late_start_chime_does_not_mute_a_finished_recording() {
        let muted = Cell::new(false);
        let mute = Mute::new();
        let first = mute.session(&json!({}));
        let id = first.id;
        drop(first);
        mute.engage(id, || silence(&muted));
        assert!(!muted.get());
        // Nor the next one, whose own start chime is still playing.
        let next = mute.session(&json!({}));
        mute.engage(id, || silence(&muted));
        assert!(!muted.get());
        mute.engage(next.id, || silence(&muted));
        assert!(muted.get());
    }

    #[test]
    fn quitting_brings_the_sound_back() {
        let muted = Cell::new(false);
        let mute = Mute::new();
        let session = mute.session(&json!({}));
        mute.engage(session.id, || silence(&muted));
        mute.release();
        assert!(!muted.get());
        mute.engage(session.id, || silence(&muted));
        assert!(!muted.get());
    }
}
