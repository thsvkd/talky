use serde_json::Value;
use std::thread;

pub const START: &[u8] = include_bytes!("../assets/ready.wav");
pub const END: &[u8] = include_bytes!("../assets/finish.wav");

fn volume(cfg: &Value) -> u64 {
    if cfg["chime"] == false {
        return 0;
    }
    cfg["chimeVolume"].as_u64().unwrap_or(50).min(100)
}

// Both embedded WAVs have a 44-byte header and mono 16-bit PCM.
// Keep the original start level at 50%. Never change the Windows mixer.
fn scaled(wav: &[u8], level: u64) -> Vec<u8> {
    let mut data = wav.to_vec();
    for pair in data[44..].as_chunks_mut::<2>().0.iter_mut() {
        let sample = i16::from_le_bytes([pair[0], pair[1]]);
        let adjusted = (i32::from(sample) * level as i32 / 50).clamp(-32768, 32767);
        pair.copy_from_slice(&(adjusted as i16).to_le_bytes());
    }
    data
}

pub fn play(cfg: &Value, wav: &'static [u8]) {
    let level = volume(cfg);
    if level == 0 {
        return;
    }
    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(data: *const u16, module: isize, flags: u32) -> i32;
    }
    const SND_MEMORY: u32 = 4;
    const SND_NODEFAULT: u32 = 2;
    let _ = thread::Builder::new()
        .name("recording-chime".into())
        .spawn(move || {
            let data = scaled(wav, level);
            // SAFETY: synchronous SND_MEMORY playback keeps the WAV alive until return.
            unsafe {
                PlaySoundW(data.as_ptr().cast(), 0, SND_MEMORY | SND_NODEFAULT);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn existing_preferences_and_mute() {
        assert_eq!(volume(&json!({})), 50);
        assert_eq!(volume(&json!({"chime":false,"chimeVolume":90})), 0);
        assert_eq!(volume(&json!({"chimeVolume":0})), 0);
        assert_eq!(volume(&json!({"chimeVolume":200})), 100);
    }

    #[test]
    fn embedded_pcm_and_gain() {
        for wav in [START, END] {
            assert_eq!(&wav[..4], b"RIFF");
            assert_eq!(&wav[8..16], b"WAVEfmt ");
            assert_eq!(&wav[20..24], &[1, 0, 1, 0]);
            assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 24000);
            assert_eq!(&wav[34..40], b"\x10\x00data");
            assert!((4800..24000).contains(&wav.len()));
            assert_eq!(scaled(wav, 50), wav);
            assert!(scaled(wav, 0)[44..].iter().all(|b| *b == 0));
            let peak = |data: &[u8]| {
                data[44..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| i16::from_le_bytes(*p).unsigned_abs())
                    .max()
                    .unwrap()
            };
            assert!(peak(wav) > 0);
            assert_eq!(peak(&scaled(wav, 100)), 2 * peak(wav));
        }
    }
}
