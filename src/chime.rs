use serde_json::Value;
use std::thread;

pub const START: &[u8] = include_bytes!("../assets/ready.wav");
pub const END: &[u8] = include_bytes!("../assets/finish.wav");

#[derive(Clone, Copy)]
pub enum Chime {
    Start,
    End,
}
impl Chime {
    /// The volume setting, even while the chimes are off.
    pub fn level(self, cfg: &Value) -> u64 {
        let key = match self {
            Self::Start => "startVolume",
            Self::End => "chimeVolume",
        };
        cfg[key].as_u64().unwrap_or(50).min(100)
    }
    fn volume(self, cfg: &Value) -> u64 {
        if cfg["chime"] == false {
            return 0;
        }
        self.level(cfg)
    }
    fn wav(self) -> &'static [u8] {
        match self {
            Self::Start => START,
            Self::End => END,
        }
    }
}

// Both embedded WAVs have a 44-byte header and mono 16-bit PCM.
// Squared, so that the slider feels even: 50% halves the file, 100% doubles it.
// Never change the system mixer.
pub fn scaled(wav: &[u8], level: u64) -> Vec<u8> {
    let mut data = wav.to_vec();
    for pair in data[44..].as_chunks_mut::<2>().0.iter_mut() {
        let sample = i16::from_le_bytes([pair[0], pair[1]]);
        let adjusted = (i32::from(sample) * (level * level) as i32 / 5000).clamp(-32768, 32767);
        pair.copy_from_slice(&(adjusted as i16).to_le_bytes());
    }
    data
}

/// Played once the microphone is open. macOS and Linux silence the output
/// itself, so there it is only heard when the computer is not muted.
pub fn start(cfg: &Value, muted: bool) {
    if !muted {
        play(cfg, Chime::Start);
    }
    #[cfg(windows)]
    if muted {
        past_mute(cfg, Chime::Start, || ());
    }
}
/// Played once the microphone is closed; `session` brings the sound back.
pub fn end<M: Send + 'static>(cfg: &Value, session: crate::mute::Session<M>) {
    #[cfg(windows)]
    if session.active() && Chime::End.volume(cfg) > 0 {
        // The other apps come back after the chime: a mixer would repeat it late.
        return past_mute(cfg, Chime::End, move || drop(session));
    }
    drop(session);
    play(cfg, Chime::End);
}
/// Plays a chime as loud as a recording would, for the volume settings.
pub fn preview<M: Send + 'static>(
    cfg: &Value,
    chime: Chime,
    mute: &std::sync::Arc<crate::mute::Mute<M>>,
    silence: impl FnOnce() -> Option<M>,
) {
    if cfg!(windows) && chime.volume(cfg) > 0 {
        let session = mute.session(cfg, silence);
        #[cfg(windows)]
        if session.active() {
            return past_mute(cfg, chime, move || drop(session));
        }
        drop(session);
    }
    play(cfg, chime);
}
#[cfg(windows)]
fn past_mute(cfg: &Value, chime: Chime, then: impl FnOnce() + Send + 'static) {
    let level = chime.volume(cfg);
    let _ = thread::Builder::new()
        .name("recording-chime".into())
        .spawn(move || {
            if level > 0 {
                crate::platform::play_past_mute(&scaled(chime.wav(), level));
            }
            then()
        });
}
fn play(cfg: &Value, chime: Chime) {
    let level = chime.volume(cfg);
    if level == 0 {
        return;
    }
    let _ = thread::Builder::new()
        .name("recording-chime".into())
        .spawn(move || sound(&scaled(chime.wav(), level)));
}

#[cfg(windows)]
fn sound(data: &[u8]) {
    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(data: *const u16, module: isize, flags: u32) -> i32;
    }
    const SND_MEMORY: u32 = 4;
    const SND_NODEFAULT: u32 = 2;
    // SAFETY: synchronous SND_MEMORY playback keeps the WAV alive until return.
    unsafe {
        PlaySoundW(data.as_ptr().cast(), 0, SND_MEMORY | SND_NODEFAULT);
    }
}

/// Linear resample of the mono chime to the output device's rate.
#[cfg(any(unix, test))]
fn resample(wav: &[u8], rate: u32) -> Vec<f32> {
    let src: Vec<f32> = wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| f32::from(i16::from_le_bytes(*p)) / 32768.)
        .collect();
    let from = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]);
    let n = src.len() as u64 * u64::from(rate) / u64::from(from);
    (0..n)
        .map(|i| {
            let at = i as f64 * f64::from(from) / f64::from(rate);
            let j = at as usize;
            let a = src[j.min(src.len() - 1)];
            let b = src[(j + 1).min(src.len() - 1)];
            a + (b - a) * (at - j as f64) as f32
        })
        .collect()
}

#[cfg(unix)]
fn sound(data: &[u8]) {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    fn run<T: cpal::SizedSample + cpal::FromSample<f32>>(
        dev: &cpal::Device,
        cfg: &cpal::StreamConfig,
        samples: Vec<f32>,
    ) -> anyhow::Result<()> {
        let channels = cfg.channels as usize;
        let length =
            std::time::Duration::from_secs_f64(samples.len() as f64 / f64::from(cfg.sample_rate.0));
        let mut next = samples.into_iter();
        let stream = dev.build_output_stream(
            cfg,
            move |out: &mut [T], _| {
                for frame in out.chunks_mut(channels) {
                    frame.fill(T::from_sample_(next.next().unwrap_or(0.)));
                }
            },
            |_| {},
            None,
        )?;
        stream.play()?;
        // Extra time for the device buffer to drain.
        thread::sleep(length + std::time::Duration::from_millis(250));
        Ok(())
    }
    let play = || -> anyhow::Result<()> {
        let dev = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| anyhow::anyhow!("no output device"))?;
        let format = dev.default_output_config()?;
        let cfg = format.config();
        let samples = resample(data, cfg.sample_rate.0);
        match format.sample_format() {
            cpal::SampleFormat::F32 => run::<f32>(&dev, &cfg, samples),
            cpal::SampleFormat::I16 => run::<i16>(&dev, &cfg, samples),
            cpal::SampleFormat::U16 => run::<u16>(&dev, &cfg, samples),
            cpal::SampleFormat::I32 => run::<i32>(&dev, &cfg, samples),
            f => anyhow::bail!("unsupported output format {f}"),
        }
    };
    let _ = play();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn existing_preferences_and_mute() {
        for (chime, key) in [(Chime::Start, "startVolume"), (Chime::End, "chimeVolume")] {
            assert_eq!(chime.volume(&json!({})), 50);
            assert_eq!(chime.volume(&json!({"chime":false,key:90})), 0);
            assert_eq!(chime.volume(&json!({key:0})), 0);
            assert_eq!(chime.volume(&json!({key:200})), 100);
        }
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
            assert_eq!(peak(&scaled(wav, 50)), peak(wav) / 2);
            assert_eq!(peak(&scaled(wav, 100)), 2 * peak(wav));
        }
    }

    #[test]
    fn resampling_keeps_duration() {
        let samples = (START.len() - 44) / 2;
        // The embedded files are 24 kHz.
        assert_eq!(resample(START, 24000).len(), samples);
        assert_eq!(resample(START, 48000).len(), samples * 2);
        assert!(resample(START, 44100).iter().any(|s| s.abs() > 0.01));
    }
}
