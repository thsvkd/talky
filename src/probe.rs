use crate::*;
#[test]
#[ignore = "Sends the selected sample to the configured private ASR and correction endpoints"]
fn timed_public_sample() -> Result<()> {
    let dll = std::env::current_dir()?
        .join("target/release")
        .join(platform::ORT_LIB);
    ort::init_from(dll.to_string_lossy()).commit()?;
    let server = server::Server::parse(
        json!({"base":std::env::var("TALKY_TEST_URL")?,"token":std::env::var("TALKY_TEST_TOKEN").unwrap_or_default(),"speech":"asr-hq","small":"small","big":"big"}),
    )?;
    let api = api::Api::new(server)?;
    let cfg = store::defaults();
    let (keys, _rx) = mpsc::channel();
    let core = Core {
        cfg: Mutex::new(cfg.clone()),
        db: Mutex::new(rusqlite::Connection::open_in_memory()?),
        linked: Mutex::default(),
        fixes: Mutex::default(),
        clip: Mutex::default(),
        trying: AtomicBool::new(false),
        api: Mutex::new(None),
        vad: Mutex::new(Some(audio::Vad::new()?)),
        mode: Mutex::new(V::Null),
        last: Mutex::new(V::Null),
        keys,
        phase: AtomicU8::new(1),
        editing: AtomicBool::new(false),
        hooked: AtomicBool::new(false),
        overlay: AtomicBool::new(false),
        pos: Mutex::new(None),
        dragged: AtomicBool::new(false),
        moved: Mutex::new(None),
        mute: mute::Mute::new(),
        update: Mutex::new(json!({})),
    };
    let f = std::fs::File::open(std::env::var("TALKY_PUBLIC_SAMPLE")?)?;
    let mut samples = audio::decode(Box::new(f))?;
    if std::env::var_os("TALKY_TRIM_TAIL").is_some() {
        let mut end = 0;
        let mut detect = audio::Vad::new()?;
        for (i, part) in samples.as_chunks::<512>().0.iter().enumerate() {
            if detect.process(part)?.0 {
                end = (i + 1) * 512;
            }
        }
        if end > 0 {
            samples.truncate(end + 1024);
        }
    }
    let seconds = samples.len() as f64 / 16000.;
    let (tx, rx) = mpsc::channel();
    let tx2 = tx.clone();
    let mut previews = 0;
    let mut frames = 0;
    let mut recorded = vec![];
    let (raw, end) = thread::scope(|scope| {
        scope.spawn(|| {
            let start = Instant::now();
            for (i, chunk) in samples.chunks(512).enumerate() {
                thread::sleep(
                    (start + Duration::from_millis(i as u64 * 32))
                        .saturating_duration_since(Instant::now()),
                );
                if tx2.send(chunk.to_vec()).is_err() {
                    return;
                }
            }
            thread::sleep(Duration::from_millis(32));
            core.phase.store(2, SeqCst);
        });
        pipeline::stream(
            &core,
            &api,
            || drop(tx),
            rx,
            |_| frames += 1,
            |line| {
                if !line.is_empty() {
                    previews += 1
                }
            },
            || {},
            &mut recorded,
        )
    })?;
    let stt = end.elapsed().as_secs_f64();
    let (text, state) = api.correct(&raw, &current(&cfg), &cfg);
    println!("sample {seconds:.2}s, frames {frames}, previews {previews}, stt {stt:.3}s, total {:.3}s, {state}",end.elapsed().as_secs_f64());
    ensure!(!text.trim().is_empty(), "empty transcript");
    Ok(())
}
