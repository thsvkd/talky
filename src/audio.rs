use anyhow::{ensure, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ort::{session::Session, value::Tensor};
use rustfft::{num_complex::Complex, FftPlanner};
use std::{sync::mpsc, time::Duration};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    formats::FormatOptions,
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    probe::Hint,
};
/// Next to the executable, or where the Linux package and the Mac bundle
/// put resources.
pub fn runtime_path() -> Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().context("실행 경로")?;
    let name = crate::platform::ORT_LIB;
    ["", "../lib/Talky", "../Resources"]
        .iter()
        .map(|p| dir.join(p).join(name))
        .find(|p| p.exists())
        .with_context(|| format!("{name} 파일이 필요합니다."))
}
pub fn runtime() -> Result<()> {
    ort::init_from(runtime_path()?.to_string_lossy()).commit()?;
    Ok(())
}
pub struct Vad {
    session: Session,
    state: Vec<f32>,
    context: Vec<f32>,
    fft: std::sync::Arc<dyn rustfft::Fft<f32>>,
}
impl Vad {
    pub fn new() -> Result<Self> {
        Ok(Self {
            session: Session::builder()?
                .with_intra_threads(1)?
                .with_inter_threads(1)?
                .commit_from_memory(include_bytes!("../assets/vad.onnx"))?,
            state: vec![0.; 256],
            context: vec![0.; 64],
            fft: FftPlanner::new().plan_fft_forward(512),
        })
    }
    pub fn reset(&mut self) {
        self.context.fill(0.);
        self.state.fill(0.)
    }
    pub fn process(&mut self, s: &[i16]) -> Result<(bool, Vec<f32>)> {
        let mut frame = self.context.clone();
        frame.extend(s.iter().map(|x| *x as f32 / 32768.));
        self.context.copy_from_slice(&frame[512..]);
        let out = self.session.run(ort::inputs![
            Tensor::from_array(([1, 576], frame))?,
            Tensor::from_array(([2, 1, 128], self.state.clone()))?,
            Tensor::from_array((Vec::<usize>::new(), vec![16000i64]))?
        ])?;
        self.state
            .copy_from_slice(out[1].try_extract_tensor::<f32>()?.1);
        let prob = out[0].try_extract_tensor::<f32>()?.1[0];
        let mut buf: Vec<_> = s
            .iter()
            .enumerate()
            .map(|(i, x)| {
                Complex::new(
                    *x as f32 * (std::f32::consts::PI * i as f32 / 511.).sin().powi(2),
                    0.,
                )
            })
            .collect();
        self.fft.process(&mut buf);
        Ok((
            prob > 0.30,
            buf[..128]
                .iter()
                .map(|z| ((z.norm() / 240.).ln_1p() / 5.8 - 0.065).clamp(0., 1.))
                .collect(),
        ))
    }
}
pub fn devices() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .map(|d| d.filter_map(|x| x.name().ok()).collect())
        .unwrap_or_default()
}
struct Rate {
    src: u32,
    phase: u32,
    sum: f64,
    count: u32,
}
impl Rate {
    fn new(src: u32) -> Self {
        Self {
            src,
            phase: 0,
            sum: 0.,
            count: 0,
        }
    }
    fn add(&mut self, x: f32, out: &mut Vec<i16>) {
        self.sum += x as f64;
        self.count += 1;
        self.phase += 16000;
        if self.phase >= self.src {
            let val = ((self.sum / self.count as f64).clamp(-1., 1.) * 32767.).round() as i16;
            while self.phase >= self.src {
                out.push(val);
                self.phase -= self.src;
            }
            self.sum = 0.;
            self.count = 0;
        }
    }
}
pub fn mic(name: &str) -> Result<(cpal::Stream, mpsc::Receiver<Vec<i16>>)> {
    let host = cpal::default_host();
    let dev = if name.is_empty() {
        host.default_input_device()
    } else {
        host.input_devices()?
            .find(|v| v.name().ok().as_deref() == Some(name))
    }
    .context("마이크 연결을 확인하세요.")?;
    let fmt = dev.default_input_config()?;
    let cfg = fmt.config();
    let (tx, rx) = mpsc::channel();
    fn stream<T: cpal::SizedSample + cpal::Sample>(
        dev: &cpal::Device,
        cfg: &cpal::StreamConfig,
        tx: mpsc::Sender<Vec<i16>>,
    ) -> Result<cpal::Stream>
    where
        f32: cpal::FromSample<T>,
    {
        let mut rate = Rate::new(cfg.sample_rate.0);
        let n = cfg.channels as usize;
        let fail = tx.clone();
        Ok(dev.build_input_stream(
            cfg,
            move |data: &[T], _| {
                let mut out = Vec::with_capacity(data.len() / n);
                for row in data.chunks_exact(n) {
                    rate.add(
                        row.iter().map(|v| v.to_sample::<f32>()).sum::<f32>() / n as f32,
                        &mut out,
                    );
                }
                if !out.is_empty() {
                    let _ = tx.send(out);
                }
            },
            move |_| {
                let _ = fail.send(vec![]);
            },
            Some(Duration::from_secs(3)),
        )?)
    }
    let input = match fmt.sample_format() {
        cpal::SampleFormat::F32 => stream::<f32>(&dev, &cfg, tx)?,
        cpal::SampleFormat::I16 => stream::<i16>(&dev, &cfg, tx)?,
        cpal::SampleFormat::U16 => stream::<u16>(&dev, &cfg, tx)?,
        cpal::SampleFormat::I32 => stream::<i32>(&dev, &cfg, tx)?,
        _ => anyhow::bail!("지원하지 않는 마이크 형식입니다."),
    };
    input.play()?;
    Ok((input, rx))
}
pub fn wav(s: &[i16]) -> Vec<u8> {
    let n = (s.len() * 2) as u32;
    let mut b = b"RIFF".to_vec();
    b.extend((n + 36).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data");
    b.extend(n.to_le_bytes());
    b.extend(s.iter().flat_map(|v| v.to_le_bytes()));
    b
}
pub fn decode(source: Box<dyn MediaSource>) -> Result<Vec<i16>> {
    let mut f = symphonia::default::get_probe()
        .format(
            &Hint::new(),
            MediaSourceStream::new(source, Default::default()),
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )?
        .format;
    let track = f
        .tracks()
        .iter()
        .find(|t| t.codec_params.channels.is_some() || t.codec_params.sample_rate.is_some())
        .context("오디오 트랙이 없습니다.")?;
    let id = track.id;
    let mut dec =
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
    let mut samples = Vec::new();
    let mut rate = None;
    loop {
        let packet = match f.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break
            }
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != id {
            continue;
        }
        let a = dec.decode(&packet)?;
        let spec = *a.spec();
        let mut b = SampleBuffer::<f32>::new(a.capacity() as u64, spec);
        b.copy_interleaved_ref(a);
        let r = rate.get_or_insert_with(|| Rate::new(spec.rate));
        let n = spec.channels.count();
        ensure!(n > 0 && spec.rate > 0, "파일 형식 오류");
        for row in b.samples().chunks_exact(n) {
            r.add(row.iter().sum::<f32>() / n as f32, &mut samples);
        }
        ensure!(
            samples.len() <= 16000 * 1800,
            "30분 이하의 파일을 선택하세요."
        );
    }
    ensure!(!samples.is_empty(), "음성 데이터가 없습니다.");
    Ok(samples)
}
