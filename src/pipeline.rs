use crate::*;
use std::{io::Cursor, sync::mpsc};
/// A press with nothing said is not a failure worth reporting loudly.
pub const NO_VOICE: &str = "음성이 감지되지 않았습니다.";
type Pending = mpsc::Receiver<Result<String>>;
fn send(api: &api::Api, a: &[i16]) -> Pending {
    let api = api.clone();
    let wav = a.to_vec();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(api.transcribe(&wav));
    });
    rx
}
fn join(p: Pending, s: &Core) -> Result<String> {
    loop {
        ensure!(s.phase.load(SeqCst) != 3, "취소");
        match p.recv_timeout(Duration::from_millis(40)) {
            Ok(x) => return x,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            _ => anyhow::bail!("전사 요청이 중단됐습니다."),
        }
    }
}
fn live(
    app: &AppHandle,
    api: &api::Api,
    cfg: &V,
    samples: &mut Vec<i16>,
) -> Result<(String, Instant)> {
    let core = app.state::<Core>();
    // Whatever the computer still plays when the microphone opens gets transcribed.
    let session = core.mute.session(cfg, platform::mute);
    let (device, rx) = audio::mic(cfg["mic"].as_str().unwrap_or(""))?;
    // Speech waits in `rx` while the overlay appears.
    notify(app);
    let _ = layout(app, false);
    if core.phase.load(SeqCst) == 1 {
        chime::start(cfg, core.mute.active());
    }
    stream(
        &core,
        api,
        || {
            drop(device);
            if core.phase.load(SeqCst) == 2 {
                chime::end(&core.config(), session);
            }
        },
        rx,
        |bands| {
            let _ = app.emit("levels", bands);
        },
        |line| {
            let _ = app.emit("preview", line);
        },
        || stop(app),
        samples,
    )
}
/// The longest test recording.
const TRY: usize = 60 * 16000;
/// Record a test sentence without sending it anywhere. Returns its length.
pub fn capture(app: &AppHandle, cfg: &V) -> Result<V> {
    let core = app.state::<Core>();
    let session = core.mute.session(cfg, platform::mute);
    let (device, rx) = audio::mic(cfg["mic"].as_str().unwrap_or(""))?;
    notify(app);
    let mut samples: Vec<i16> = vec![];
    let (mut pos, mut voice) = (0, 0);
    let mut heard = Instant::now();
    let mut vad = core.vad.lock().unwrap();
    let v = vad
        .as_mut()
        .context("음성 감지 모델을 불러오지 못했습니다.")?;
    v.reset();
    while core.phase.load(SeqCst) == 1 && samples.len() < TRY {
        match rx.recv_timeout(Duration::from_millis(18)) {
            Ok(chunk) => {
                ensure!(!chunk.is_empty(), "마이크 연결이 끊겼습니다.");
                samples.extend(chunk);
                heard = Instant::now();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                ensure!(heard.elapsed().as_secs() < 4, "마이크에 입력이 없습니다.");
            }
            Err(_) => anyhow::bail!("마이크 입력이 중지됐습니다."),
        }
        while pos + 512 <= samples.len() {
            let (speech, bands) = v.process(&samples[pos..pos + 512])?;
            pos += 512;
            voice += speech as usize;
            let _ = app.emit("levels", bands);
        }
    }
    stop(app);
    drop(device);
    drop(session);
    samples.extend(rx.try_iter().flatten());
    ensure!(core.phase.load(SeqCst) != 3, "취소");
    ensure!(voice >= 2, NO_VOICE);
    let length = json!(samples.len() as f64 / 16000.);
    *core.clip.lock().unwrap() = samples;
    Ok(length)
}
// The last argument is filled so a failed transcription keeps the audio.
#[allow(clippy::too_many_arguments)]
pub fn stream(
    core: &Core,
    api: &api::Api,
    close_mic: impl FnOnce(),
    rx: mpsc::Receiver<Vec<i16>>,
    mut meter: impl FnMut(Vec<f32>),
    mut preview: impl FnMut(&str),
    stop_recording: impl FnOnce(),
    samples: &mut Vec<i16>,
) -> Result<(String, Instant)> {
    let mut vad = core.vad.lock().unwrap();
    let v = vad
        .as_mut()
        .context("음성 감지 모델을 불러오지 못했습니다.")?;
    v.reset();

    samples.reserve(16000 * 30);
    let mut jobs: Vec<Pending> = vec![];
    let mut ready = Vec::<String>::new();
    let mut spec: Option<Pending> = None;
    let mut partial = None::<String>;
    let (mut off, mut pos, mut voice, mut gap, mut last) = (0, 0, 0, 0, 0i64);
    let begin = Instant::now();
    let mut last_data = Instant::now();
    let mut prev = String::new();
    let mut level = Instant::now() - Duration::from_secs(1);
    while core.phase.load(SeqCst) == 1 && begin.elapsed().as_secs() < 300 {
        match rx.recv_timeout(Duration::from_millis(18)) {
            Ok(chunk) => {
                ensure!(!chunk.is_empty(), "마이크 연결이 끊겼습니다.");
                samples.extend(chunk);
                last_data = Instant::now()
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                ensure!(
                    last_data.elapsed().as_secs() < 4,
                    "마이크에 입력이 없습니다."
                );
                continue;
            }
            Err(_) => anyhow::bail!("마이크 입력이 중지됐습니다."),
        }
        while pos + 512 <= samples.len() {
            let (speech, bands) = v.process(&samples[pos..pos + 512])?;
            pos += 512;
            if level.elapsed() >= Duration::from_millis(24) {
                meter(bands);
                level = Instant::now();
            }
            if speech {
                voice += 1;
                gap = 0;
                spec = None;
                partial = None
            } else {
                gap += 1
            }
            let n = (pos - off) / 512;
            if api.live()
                && voice >= 6
                && ((n >= 250 && gap >= 17) || (n >= 500 && gap >= 10) || n >= 1875)
            {
                if let Some(t) = partial.take() {
                    let (tx, rx) = mpsc::channel();
                    let _ = tx.send(Ok(t));
                    jobs.push(rx)
                } else {
                    jobs.push(spec.take().unwrap_or_else(|| send(api, &samples[off..pos])))
                }
                off = pos;
                gap = 0;
                voice = 0;
            } else if api.live()
                && voice >= 6
                && gap == 7
                && (50..600).contains(&n)
                && (last == 0 || pos as i64 - last >= 125 * 512)
            {
                spec = Some(send(api, &samples[off..pos]));
                last = pos as i64;
            }
            if let Some(Ok(t)) = spec.as_ref().and_then(|r| r.try_recv().ok()) {
                partial = Some(t);
                spec = None;
            }
            while !jobs.is_empty() {
                match jobs[0].try_recv() {
                    Ok(r) => {
                        jobs.remove(0);
                        ready.push(r.unwrap_or_default());
                    }
                    _ => break,
                }
            }
            let line = ready
                .iter()
                .chain(partial.iter())
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            if line != prev {
                preview(&line);
                prev = line
            }
        }
    }
    let end = Instant::now();
    if core.phase.load(SeqCst) == 1 {
        stop_recording()
    }
    close_mic();
    for more in rx.try_iter() {
        samples.extend(more)
    }
    drop(vad);
    ensure!(core.phase.load(SeqCst) != 3, "취소");
    ensure!(
        voice >= 2 || !jobs.is_empty() || !ready.is_empty(),
        NO_VOICE
    );
    let tiny = off > 0 && voice > 0 && samples.len() - off < 13 * 512;
    if tiny {
        return Ok((join(send(api, samples), core)?, end));
    }
    if voice > 0 || off == 0 {
        if let Some(t) = partial {
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(Ok(t));
            jobs.push(rx)
        } else {
            jobs.push(spec.unwrap_or_else(|| send(api, &samples[off..])))
        }
    }
    for job in jobs {
        let part = join(job, core);
        // A hosted service got the whole recording: report its error, don't pay twice.
        ready.push(if api.live() {
            part.unwrap_or_default()
        } else {
            part?
        })
    }
    ensure!(core.phase.load(SeqCst) != 3, "취소");
    let raw = if ready.iter().any(String::is_empty) {
        join(send(api, samples), core)?
    } else {
        ready.join(" ")
    };
    Ok((raw, end))
}
pub fn silent(e: &anyhow::Error) -> bool {
    let text = e.to_string();
    text == NO_VOICE || text == providers::NO_SPEECH
}
/// Store a recording that could not be transcribed, so it can be tried again.
fn keep_failed(
    app: &AppHandle,
    s: &Core,
    samples: &[i16],
    name: &str,
    service: &str,
    e: anyhow::Error,
) -> anyhow::Error {
    let keep = s.config()["keep"].as_u64().unwrap_or(0);
    if silent(&e) {
        return e;
    }
    // Under a second holds nothing worth sending again.
    if keep != 2 || samples.len() < 16000 || s.phase.load(SeqCst) == 3 {
        return e;
    }
    let mut item = json!({"time":store::now(),"source":name,"duration":samples.len() as f64/16000.,
        "live":false,"stt":0.,"llm":0.,"text":"전사에 실패한 녹음입니다. 다시 전사해 주세요.","raw":"",
        "mode":s.mode.lock().unwrap()["name"],"state":"전사 실패","icon":"microphone","service":service});
    let saved = store::put(
        &s.db.lock().unwrap(),
        &mut item,
        Some(&audio::wav(samples)),
        keep,
    );
    if saved.is_err() {
        return e;
    }
    let _ = app.emit_to("main", "done", json!({"row":item,"open":false}));
    anyhow::anyhow!("{e} 녹음은 기록에 남겼습니다.")
}
/// The space lets the next dictation continue on the same line.
fn ending(mut text: String, cfg: &V) -> String {
    if cfg["space"] == true && !text.ends_with(char::is_whitespace) {
        text.push(' ');
    }
    text
}
#[test]
fn trailing_space_is_optional() {
    let end = |text: &str, cfg: V| ending(text.into(), &cfg);
    // Settings saved by older versions have no "space" entry.
    assert_eq!(end("끝.", json!({})), "끝.");
    assert_eq!(end("끝.", json!({"space":false})), "끝.");
    assert_eq!(end("끝.", json!({"space":true})), "끝. ");
    assert_eq!(end("- 하나\n", json!({"space":true})), "- 하나\n");
}
pub fn run(app: &AppHandle, job: Job, cfg: V, target: isize, name: String) -> Result<V> {
    let s = app.state::<Core>();
    let client = s.api.lock().unwrap().clone();
    let api = client
        .context("음성 모델을 먼저 연결하세요.")?
        .with_words(&cfg);
    let api = &api;
    let live_job = matches!(job, Job::Mic(_));
    let start = Instant::now();
    let mut service = api.server.stt_provider.clone();
    let (samples, raw, end) = match job {
        Job::Mic(_) => {
            let mut samples = vec![];
            match live(app, api, &cfg, &mut samples) {
                Ok((raw, end)) => (samples, raw, end),
                Err(e) => return Err(keep_failed(app, &s, &samples, &name, &service, e)),
            }
        }
        Job::Test => unreachable!(),
        Job::Redo(id, false) => {
            let rows = store::list(&s.db.lock().unwrap())?;
            let row = rows
                .iter()
                .find(|v| v["id"] == id)
                .context("삭제된 기록입니다.")?;
            // Correcting again keeps the transcript, so it keeps its origin.
            service = row["service"].as_str().unwrap_or("").into();
            (vec![], row["raw"].as_str().unwrap_or("").to_string(), start)
        }
        other => {
            let a = match other {
                Job::File(path) => audio::decode(Box::new(std::fs::File::open(path)?))?,
                Job::Redo(id, true) => {
                    let b = store::audio(&s.db.lock().unwrap(), id)?;
                    audio::decode(Box::new(Cursor::new(b)))?
                }
                _ => unreachable!(),
            };
            let mut i = 0;
            let mut parts = vec![];
            while i < a.len() {
                ensure!(s.phase.load(SeqCst) != 3, "취소");
                let mut j = a.len().min(i + 60 * 16000);
                if j < a.len() {
                    let band = j - 8 * 16000;
                    let index = a[band..j]
                        .as_chunks::<1600>()
                        .0
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, chunk)| {
                            chunk.iter().map(|x| (*x as i64).pow(2)).sum::<i64>()
                        })
                        .unwrap()
                        .0;
                    j = band + index * 1600 + 800;
                }
                let _ = app.emit("preview", format!("파일 전사 중   {}%", i * 100 / a.len()));
                match join(send(api, &a[i..j]), &s) {
                    Ok(part) => parts.push(part),
                    // One quiet stretch must not fail the whole file.
                    Err(e) if e.to_string() == providers::NO_SPEECH => {}
                    Err(e) => return Err(e),
                }
                i = j;
            }
            (a, parts.join(" "), start)
        }
    };
    ensure!(!raw.trim().is_empty(), "음성을 인식할 수 없습니다.");
    ensure!(s.phase.load(SeqCst) != 3, "취소");
    let stt = end.elapsed().as_secs_f64();
    let mark = Instant::now();
    let mode = s.mode.lock().unwrap().clone();
    let _ = app.emit("preview", &raw);
    let (tx, rx) = mpsc::channel();
    let worker = api.clone();
    let original = raw.clone();
    let options = cfg.clone();
    let use_mode = mode.clone();
    thread::spawn(move || {
        let _ = tx.send(worker.correct(&original, &use_mode, &options));
    });
    let (text, status) = loop {
        ensure!(s.phase.load(SeqCst) != 3, "취소");
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(result) => break result,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            _ => break (raw.clone(), "원문 보호"),
        }
    };
    ensure!(s.phase.load(SeqCst) != 3, "취소");
    let mut item = json!({"time":store::now(),"source":name,"duration":samples.len() as f64/16000.,"live":live_job,"stt":stt,"llm":mark.elapsed().as_secs_f64(),"text":text,"raw":raw,"mode":mode["name"],"state":status,"icon":"microphone","service":service});
    let current = s.config();
    let keep = current["keep"].as_u64().unwrap_or(0);
    let bytes = if keep == 2 && !samples.is_empty() {
        Some(audio::wav(&samples))
    } else {
        None
    };
    if s.phase.compare_exchange(2, 4, SeqCst, SeqCst).is_err() {
        anyhow::bail!("취소");
    }
    let result = store::put(&s.db.lock().unwrap(), &mut item, bytes.as_deref(), keep);
    if result.is_err() {
        let _ = app.emit("notice", "기록 저장 실패. 결과를 복사해 주세요.");
    }
    if target != 0 {
        let paste = cfg["paste"] == true;
        if paste {
            platform::release_focus(app);
        }
        let ok = platform::clipboard(
            ending(text, &cfg),
            if paste { target } else { 0 },
            cfg["restore"] == true,
        );
        if !matches!(ok, Ok(true)) {
            let _ = app.emit(
                "notice",
                if ok.is_err() {
                    "클립보드를 열 수 없습니다."
                } else {
                    "결과를 클립보드에 복사했습니다."
                },
            );
        }
    }
    Ok(item)
}
