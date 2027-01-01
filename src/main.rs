#![cfg_attr(not(test), windows_subsystem = "windows")]
mod api;
mod audio;
mod chime;
mod mute;
mod pipeline;
mod platform;
#[cfg(test)]
mod probe;
mod providers;
mod server;
mod store;
mod update;
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value as V};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering::SeqCst},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition};
struct Core {
    cfg: Mutex<V>,
    db: Mutex<rusqlite::Connection>,
    api: Mutex<Option<api::Api>>,
    linked: Mutex<server::Linked>,
    fixes: Mutex<server::Fixes>,
    /// The last test recording. Never written to disk.
    clip: Mutex<Vec<i16>>,
    trying: AtomicBool,
    vad: Mutex<Option<audio::Vad>>,
    keys: mpsc::Sender<platform::Request>,
    phase: AtomicU8,
    hooked: AtomicBool,
    editing: AtomicBool,
    mode: Mutex<V>,
    overlay: AtomicBool,
    last: Mutex<V>,
    pos: Mutex<Option<(i32, i32)>>,
    /// The overlay is where the user put it; the last move waits to be saved.
    dragged: AtomicBool,
    moved: Mutex<Option<Instant>>,
    mute: Arc<mute::Mute<platform::Muted>>,
    /// The newer version, and how far its installation is.
    update: Mutex<V>,
}
impl Core {
    fn config(&self) -> V {
        self.cfg.lock().unwrap().clone()
    }
}
enum Job {
    Mic(bool),
    /// Record only, to try services on it.
    Test,
    File(PathBuf),
    Redo(i64, bool),
}
fn current(c: &V) -> V {
    c["modes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == c["active"])
        .cloned()
        .unwrap_or_else(|| c["modes"][0].clone())
}
fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}
fn layout(app: &AppHandle, reset: bool) -> Result<()> {
    let s = app.state::<Core>();
    let cfg = s.config();
    let rec = app.get_webview_window("rec").context("녹음 창")?;
    if cfg["dock"] != true && !s.overlay.load(SeqCst) {
        rec.hide()?;
        return Ok(());
    }
    let mini = cfg["mini"] == true;
    let (w, h) = if mini { (145., 40.) } else { (430., 125.) };
    let pos = *s.pos.lock().unwrap();
    // Not every desktop reports the pointer.
    let mouse = rec.cursor_position().ok();
    // macOS places monitors in logical points, each scaled differently there
    // in physical terms; elsewhere physical pixels form one space. Not
    // monitor_from_point: it takes logical coordinates on macOS and GTK.
    let mac = cfg!(target_os = "macos");
    let unit = |m: &tauri::Monitor| if mac { m.scale_factor() } else { 1. };
    let screens = rec.available_monitors()?;
    let at = |x: f64, y: f64| {
        screens.iter().find(|m| {
            let (p, size, u) = (m.position(), m.size(), unit(m));
            let (left, top) = (p.x as f64 / u, p.y as f64 / u);
            (left..left + size.width as f64 / u).contains(&x)
                && (top..top + size.height as f64 / u).contains(&y)
        })
    };
    let primary = rec.primary_monitor()?;
    // The pointer is reported in the primary monitor's scale.
    let base = primary.as_ref().map_or(1., unit);
    let mon = pos
        .and_then(|(x, y)| at(x as f64, y as f64))
        .or(mouse.and_then(|m| at(m.x / base, m.y / base)))
        .cloned()
        .or(primary)
        .context("디스플레이")?;
    let area = mon.work_area();
    let u = unit(&mon);
    let scale = mon.scale_factor() / u;
    let (left, top) = (
        (area.position.x as f64 / u) as i32,
        (area.position.y as f64 / u) as i32,
    );
    let (right, bottom) = (
        left + (area.size.width as f64 / u) as i32,
        top + (area.size.height as f64 / u) as i32,
    );
    let (width, height) = ((w * scale) as i32, (h * scale) as i32);
    let (x, y) = pos.unwrap_or(((left + right) / 2, bottom - (44. * scale) as i32));
    let point = (
        (x - width / 2).clamp(left, (right - width).max(left)),
        (y - height / 2).clamp(top, (bottom - height).max(top)),
    );
    if reset || !rec.is_visible()? {
        s.dragged.store(false, SeqCst);
        rec.set_size(LogicalSize::new(w, h))?;
        platform::resize(&rec, w, h);
        if mac {
            rec.set_position(tauri::LogicalPosition::new(point.0, point.1))?;
        } else {
            rec.set_position(PhysicalPosition::new(point.0, point.1))?;
        }
        rec.show()?;
    }
    Ok(())
}
fn state(app: &AppHandle) -> V {
    let s = app.state::<Core>();
    let cfg = s.config();
    let stage = s.phase.load(SeqCst);
    let m = if stage == 0 {
        current(&cfg)
    } else {
        s.mode.lock().unwrap().clone()
    };
    json!({"configured":s.api.lock().unwrap().is_some(),"test":testing(),"phase":stage,"mode":m["name"],"modeid":m["id"],"cfg":cfg,"hooked":s.hooked.load(SeqCst),"trying":s.trying.load(SeqCst),"overlay":s.overlay.load(SeqCst),"os":std::env::consts::OS,"hotkeyNote":platform::hotkey_note(),"esc":platform::esc_cancels(),"version":update::VERSION,"update":*s.update.lock().unwrap()})
}
fn notify(app: &AppHandle) {
    let _ = app.emit("state", state(app));
}
fn stop(app: &AppHandle) {
    let s = app.state::<Core>();
    if s.phase.compare_exchange(1, 2, SeqCst, SeqCst).is_ok() {
        notify(app)
    }
}
fn cancel(app: &AppHandle) {
    let s = app.state::<Core>();
    if s.phase
        .try_update(SeqCst, SeqCst, |p| {
            if p == 1 || p == 2 {
                Some(3)
            } else {
                None
            }
        })
        .is_ok()
    {
        s.overlay.store(false, SeqCst);
        notify(app);
        let _ = layout(app, false);
    }
}
fn start(app: &AppHandle, job: Job) -> Result<()> {
    let s = app.state::<Core>();
    let cfg = s.config();
    ensure!(
        s.api.lock().unwrap().is_some(),
        "음성 모델을 먼저 연결하세요."
    );
    let external = matches!(job, Job::Mic(true));
    let stage = if matches!(job, Job::Mic(_) | Job::Test) {
        1
    } else {
        2
    };
    ensure!(
        s.phase.compare_exchange(0, stage, SeqCst, SeqCst).is_ok(),
        "진행 중인 작업을 마쳐주세요."
    );
    let mut target = if external { platform::foreground() } else { 0 };
    let source = match &job {
        Job::File(p) => p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        Job::Mic(true) => platform::appname(target),
        Job::Mic(false) => "Talky".into(),
        _ => "다시 처리".into(),
    };
    // Wayland cannot name the focused window, but it can tell it is ours.
    let own = external
        && app
            .get_webview_window("main")
            .is_some_and(|w| w.is_focused().unwrap_or(false));
    if own || source.eq_ignore_ascii_case("talky") {
        target = 0
    }
    let m = cfg["modes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| {
            external
                && !source.is_empty()
                && m["apps"].as_str().unwrap_or("").split(',').any(|x| {
                    x.trim()
                        .trim_end_matches(".exe")
                        .eq_ignore_ascii_case(&source)
                })
        })
        .cloned()
        .unwrap_or_else(|| current(&cfg));
    *s.mode.lock().unwrap() = m;
    s.overlay.store(external, SeqCst);
    s.trying.store(matches!(job, Job::Test), SeqCst);
    let app = app.clone();
    thread::spawn(move || {
        let s = app.state::<Core>();
        // A recording does this itself, once the microphone is open.
        if stage != 1 {
            notify(&app);
            let _ = layout(&app, false);
        }
        let test = matches!(job, Job::Test);
        let result = if test {
            pipeline::capture(&app, &cfg)
        } else {
            pipeline::run(&app, job, cfg, target, source)
        };
        let cancelled = s.phase.load(SeqCst) == 3;
        s.overlay.store(false, SeqCst);
        s.phase.store(0, SeqCst);
        notify(&app);
        let _ = layout(&app, false);
        if !cancelled {
            match result {
                Ok(length) if test => {
                    let _ = app.emit_to("main", "clip", length);
                }
                Ok(item) => {
                    *s.last.lock().unwrap() = item.clone();
                    let _ = app.emit_to("main", "done", json!({"row":item,"open":target==0}));
                }
                Err(e) => {
                    // The notice lives in the main window, which is hidden
                    // while dictating into another app.
                    if external && !pipeline::silent(&e) {
                        show(&app);
                    }
                    let _ = app.emit("notice", e.to_string());
                }
            }
        }
    });
    Ok(())
}
fn persist(app: &AppHandle, new: V) -> Result<()> {
    let s = app.state::<Core>();
    let old = s.config();
    ensure!(
        new["modes"]
            .as_array()
            .is_some_and(|a| a.iter().any(|m| m["id"] == new["active"])),
        "모드 선택 오류"
    );
    let change = new["key"] != old["key"]
        || (!s.hooked.load(SeqCst) && platform::key(&new).1 != 0 && s.editing.load(SeqCst));
    if change {
        ensure!(s.phase.load(SeqCst) == 0, "녹음을 마친 뒤 변경하세요.");
        ensure!(
            platform::register(&s, platform::key(&new)),
            "{}",
            platform::TAKEN
        );
    }
    {
        let db = s.db.lock().unwrap();
        store::save(&db, &new)?;
        store::purge(&db, &new)?;
    }
    if new["active"] != old["active"] && s.phase.load(SeqCst) == 1 {
        *s.mode.lock().unwrap() = current(&new);
    }
    let reposition = new["mini"] != old["mini"] || new["dock"] != old["dock"];
    let zoomed = new["zoom"] != old["zoom"];
    let changed = [chime::Chime::Start, chime::Chime::End]
        .into_iter()
        .find(|c| c.level(&new) != c.level(&old));
    if let Some(chime) = changed.filter(|_| s.phase.load(SeqCst) == 0 && !testing()) {
        chime::preview(&new, chime, &s.mute, platform::mute);
    }
    *s.cfg.lock().unwrap() = new;
    notify(app);
    if zoomed {
        zoom(app)?
    }
    if reposition {
        layout(app, true)?
    }
    Ok(())
}
/// Scale the main window's page as chosen; the overlay keeps its size.
fn zoom(app: &AppHandle) -> Result<()> {
    let percent = app.state::<Core>().config()["zoom"].as_f64();
    let w = app.get_webview_window("main").context("메인 창")?;
    w.set_zoom(percent.unwrap_or(100.).clamp(50., 200.) / 100.)?;
    Ok(())
}
/// Change the connected services and the profile in use together; without a
/// profile nothing stays connected.
fn connect(
    app: &AppHandle,
    change: impl FnOnce(
        Option<&server::Server>,
        &mut server::Linked,
        &mut server::Fixes,
    ) -> Result<Option<server::Server>>,
) -> Result<()> {
    let s = app.state::<Core>();
    ensure!(s.phase.load(SeqCst) == 0, "진행 중인 작업을 마쳐주세요.");
    let mut linked = s.linked.lock().unwrap();
    let mut fixes = s.fixes.lock().unwrap();
    let now = s.api.lock().unwrap().as_ref().map(|a| a.server.clone());
    let (mut new, mut kept) = (linked.clone(), fixes.clone());
    let profile = change(now.as_deref(), &mut new, &mut kept)?;
    kept.extend(profile.as_ref().and_then(server::Server::fix));
    let client = profile.map(api::Api::new).transpose()?;
    {
        let mut db = s.db.lock().unwrap();
        let tx = db.transaction()?;
        match &client {
            Some(c) => {
                c.server.save(&tx)?;
                server::Server::save_linked(&tx, &new)?;
                server::Server::save_fixes(&tx, &kept, &new)?;
            }
            None => {
                tx.execute("DELETE FROM server", [])?;
                new.clear();
                kept.clear();
            }
        }
        tx.commit()?;
    }
    *s.api.lock().unwrap() = client;
    *linked = new;
    *fixes = kept;
    drop(linked);
    drop(fixes);
    notify(app);
    Ok(())
}
fn single(s: &Core, id: &V) -> Result<api::Api> {
    let id = id.as_str().unwrap_or_default();
    let linked = s.linked.lock().unwrap();
    let stt = linked.get(id).context("먼저 서비스를 연결하세요.")?;
    api::Api::new(server::Server::alone(id, stt))
}
fn call(app: AppHandle, cmd: String, arg: V) -> Result<V> {
    let s = app.state::<Core>();
    if testing() && cmd == "test" {
        let bit = match arg.as_str() {
            Some("main") => 1,
            Some("rec") => 2,
            why => {
                report(&format!("render failure: {}", why.unwrap_or_default()));
                std::process::exit(4)
            }
        };
        if REPORT.fetch_or(bit, SeqCst) | bit == 3 {
            report("OK Tauri main + overlay, Pretendard, IPC, VAD");
            app.exit(0);
        }
        return Ok(V::Null);
    }
    let id = arg.as_i64().unwrap_or(-1);
    match cmd.as_str() {
        "state" => return Ok(state(&app)),
        "save" => persist(&app, arg)?,
        "edit" => {
            let enabled = arg == true;
            ensure!(
                !enabled || s.phase.load(SeqCst) == 0,
                "녹음 중에는 바꿀 수 없습니다."
            );
            s.editing.store(enabled, SeqCst);
            if enabled {
                platform::register(&s, (0, 0));
            } else {
                platform::register(&s, platform::key(&s.config()));
                notify(&app);
            }
        }
        "rows" => return Ok(V::Array(store::list(&s.db.lock().unwrap())?)),
        "delete" => {
            s.db.lock()
                .unwrap()
                .execute("DELETE FROM entries WHERE id=?", [id])?;
            let mut last = s.last.lock().unwrap();
            if last["id"] == id {
                *last = V::Null;
            }
        }
        "audio" => {
            use base64::Engine;
            let bytes = store::audio(&s.db.lock().unwrap(), id)?;
            let kind = if bytes.starts_with(b"fLaC") {
                "flac"
            } else {
                "wav"
            };
            return Ok(json!(format!(
                "data:audio/{kind};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )));
        }
        "modes" => {
            let cfg = s.config();
            let rec = app.get_webview_window("rec").unwrap();
            let mut menu = tauri::menu::MenuBuilder::new(&rec);
            for (i, m) in cfg["modes"].as_array().unwrap().iter().enumerate() {
                let name = m["name"].as_str().unwrap_or("").replace("&", "&&");
                menu = menu.text(
                    format!("mode-{i}"),
                    format!(
                        "{}{}",
                        if cfg["active"] == m["id"] {
                            "✓   "
                        } else {
                            "     "
                        },
                        name
                    ),
                );
            }
            rec.popup_menu(&menu.build()?)?;
        }
        "devices" => return Ok(json!(audio::devices())),
        "server" => {
            let linked = s.linked.lock().unwrap();
            let api = s.api.lock().unwrap();
            let now = api.as_ref().map(|a| &a.server);
            let config = now.map(|n| n.public());
            let fixes = server::Server::list_fixes(&s.fixes.lock().unwrap(), &linked);
            let linked = server::Server::list(&linked);
            return Ok(
                json!({"config":config,"linked":linked,"fixes":fixes,"stt":providers::STT,"llm":providers::LLM}),
            );
        }
        "link" => connect(&app, |now, linked, fixes| {
            let id = arg["id"].as_str().unwrap_or_default();
            let old = linked.get(id).cloned();
            let next = server::Server::link(&arg, linked, now)?;
            server::follow(fixes, id, old.as_ref(), linked.get(id));
            Ok(Some(next))
        })?,
        "use" => connect(&app, |now, linked, _| {
            let id = arg.as_str().unwrap_or_default();
            let stt = linked.get(id).context("먼저 서비스를 연결하세요.")?;
            Ok(Some(now.context("전사 서비스")?.using(id, stt)))
        })?,
        "correction" => connect(&app, |now, linked, fixes| {
            let now = now.context("전사 서비스를 먼저 연결하세요.")?;
            let id = arg["llm_provider"].as_str().unwrap_or_default();
            // A blank key keeps the one this service was set up with.
            let base = if fixes.contains_key(id) {
                now.fixing(id, linked, fixes)?
            } else {
                now.clone()
            };
            let next = base.correction(arg.clone(), linked)?;
            // Set up for a comparison only: dictation keeps what it uses.
            if arg["use"] == false && id != now.llm_provider {
                fixes.extend(next.fix());
                return Ok(Some(now.clone()));
            }
            Ok(Some(next))
        })?,
        "correct" => connect(&app, |now, linked, fixes| {
            now.context("전사 서비스를 먼저 연결하세요.")?
                .fixing(arg.as_str().unwrap_or_default(), linked, fixes)
                .map(Some)
        })?,
        "forget" => connect(&app, |now, _, fixes| {
            let now = now.context("전사 서비스")?;
            let id = arg.as_str().unwrap_or_default();
            fixes.remove(id);
            Ok(Some(if now.llm_provider == id {
                now.no_correction()
            } else {
                now.clone()
            }))
        })?,
        "unlink" => connect(&app, |now, linked, fixes| {
            let id = arg.as_str().unwrap_or_default();
            server::follow(fixes, id, linked.get(id), None);
            Ok(now.context("전사 서비스")?.unlink(id, linked))
        })?,
        // One service alone: whether it answers, or what it makes of a recording.
        "check" => return Ok(json!(single(&s, &arg)?.verify().unwrap_or(false))),
        "hear" => {
            let api = single(&s, &arg["service"])?.with_words(&s.config());
            // Without an entry, the last test recording.
            let samples = if let Some(id) = arg["id"].as_i64() {
                let sound = store::audio(&s.db.lock().unwrap(), id)?;
                audio::decode(Box::new(std::io::Cursor::new(sound)))?
            } else {
                s.clip.lock().unwrap().clone()
            };
            ensure!(!samples.is_empty(), "시험할 녹음이 없습니다.");
            ensure!(
                samples.len() <= 300 * 16000,
                "5분보다 긴 녹음은 시험할 수 없습니다."
            );
            let start = Instant::now();
            let text = api.transcribe(&samples)?;
            return Ok(json!({"text":text,"seconds":start.elapsed().as_secs_f64()}));
        }
        // The steps after transcription, with the settings being tried.
        "polish" => {
            let mut cfg = s.config();
            for k in ["fix", "swap"] {
                cfg[k] = json!(arg[k] == true);
            }
            let mut mode = cfg["modes"]
                .as_array()
                .and_then(|a| a.iter().find(|m| m["id"] == arg["mode"]))
                .cloned()
                .context("모드")?;
            if arg["prompt"].is_string() {
                mode["prompt"] = arg["prompt"].clone();
            }
            let api = s.api.lock().unwrap().clone().context("전사 서비스")?;
            let api = match arg["llm"].as_str() {
                Some(id) if arg["fix"] == true => {
                    let (linked, fixes) = (s.linked.lock().unwrap(), s.fixes.lock().unwrap());
                    api::Api::new(api.server.fixing(id, &linked, &fixes)?)?
                }
                _ => api,
            };
            let start = Instant::now();
            let raw = arg["raw"].as_str().context("전사 원문")?;
            let (text, state) = api.polish(raw, &mode, &cfg);
            let seconds = start.elapsed().as_secs_f64();
            let out = api::replace(text.clone(), &mode, &cfg);
            return Ok(json!({"text":text,"out":out,"state":state,"seconds":seconds}));
        }
        "health" => {
            let api = s.api.lock().unwrap().clone();
            return Ok(json!(api.and_then(|a| a.verify().ok()).unwrap_or(false)));
        }
        "copy" => {
            platform::clipboard(arg.as_str().context("복사할 내용")?.into(), 0, false)?;
        }
        "record" => start(&app, Job::Mic(arg == true))?,
        "try" => start(&app, Job::Test)?,
        "cancel" => cancel(&app),
        "stop" => stop(&app),
        "file" => {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    "오디오",
                    &[
                        "mp3", "wav", "flac", "m4a", "ogg", "aac", "mp4", "mkv", "mov", "aiff",
                    ],
                )
                .pick_file()
            {
                start(&app, Job::File(path))?
            }
        }
        "redo" => start(
            &app,
            Job::Redo(arg["id"].as_i64().context("기록")?, arg["sound"] == true),
        )?,
        "show" => show(&app),
        "drag" => s.dragged.store(true, SeqCst),
        "reset" => {
            let mut cfg = s.config();
            *s.pos.lock().unwrap() = None;
            *s.moved.lock().unwrap() = None;
            cfg["overlay_pos"] = V::Null;
            persist(&app, cfg)?;
            layout(&app, true)?;
        }
        "update" => update::check(&app)?,
        "install" => update::install(&app)?,
        "notes" => update::notes()?,
        "quit" => {
            ensure!(s.phase.load(SeqCst) == 0, "현재 작업을 마쳐주세요.");
            app.exit(0);
        }
        _ => anyhow::bail!("알 수 없는 작업"),
    }
    Ok(V::Null)
}
#[tauri::command]
async fn rpc(
    window: tauri::WebviewWindow,
    app: AppHandle,
    cmd: String,
    arg: Option<V>,
) -> std::result::Result<V, String> {
    if window.label() != "main"
        && !matches!(
            cmd.as_str(),
            "state" | "record" | "stop" | "cancel" | "modes" | "save" | "drag" | "test"
        )
    {
        return Err("지원하지 않는 창입니다.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        // The windows can ask before setup has finished initialising.
        while app.try_state::<Core>().is_none() {
            thread::sleep(Duration::from_millis(10));
        }
        call(app, cmd, arg.unwrap_or_default()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
fn init() -> Result<(Core, mpsc::Receiver<platform::Request>)> {
    let (db, cfg) = if testing() {
        let db = rusqlite::Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE prefs(id INTEGER PRIMARY KEY,val BLOB);CREATE TABLE entries(id INTEGER PRIMARY KEY,stamp REAL,info BLOB,sound BLOB);",
        )?;
        (db, store::defaults())
    } else {
        store::open(&store::home())?
    };
    store::purge(&db, &cfg)?;
    let pos = serde_json::from_value(cfg["overlay_pos"].clone()).ok();
    let (keys, rx) = mpsc::channel();
    audio::runtime()?;
    let profile = server::Server::load(&db)?;
    let linked = server::Server::load_linked(&db, profile.as_ref())?;
    let fixes = server::Server::load_fixes(&db, profile.as_ref(), &linked)?;
    let api = profile.map(api::Api::new).transpose()?;
    let core = Core {
        cfg: Mutex::new(cfg),
        db: Mutex::new(db),
        api: Mutex::new(api),
        linked: Mutex::new(linked),
        fixes: Mutex::new(fixes),
        clip: Mutex::default(),
        trying: AtomicBool::new(false),
        vad: Mutex::new(Some(audio::Vad::new()?)),
        mode: Mutex::new(V::Null),
        last: Mutex::new(V::Null),
        keys,
        phase: AtomicU8::new(0),
        editing: AtomicBool::new(false),
        hooked: AtomicBool::new(false),
        overlay: AtomicBool::new(false),
        pos: Mutex::new(pos),
        dragged: AtomicBool::new(false),
        moved: Mutex::new(None),
        mute: mute::Mute::new(),
        update: Mutex::new(json!({"done":!testing() && update::finished()})),
    };
    Ok((core, rx))
}
/// `talky --toggle` lets a desktop shortcut drive an already running app.
#[derive(Debug, PartialEq)]
enum Command {
    Show,
    Toggle,
    Cancel,
    Background,
}
fn command(args: &[String]) -> Command {
    let has = |flag: &str| args.iter().skip(1).any(|a| a == flag);
    if has("--toggle") {
        Command::Toggle
    } else if has("--cancel") {
        Command::Cancel
    } else if has("--background") {
        Command::Background
    } else {
        Command::Show
    }
}
fn run_command(app: &AppHandle, cmd: Command) {
    match cmd {
        Command::Show | Command::Background => show(app),
        Command::Cancel => cancel(app),
        Command::Toggle => {
            if app.state::<Core>().phase.load(SeqCst) == 0 {
                if let Err(e) = start(app, Job::Mic(true)) {
                    let _ = app.emit("notice", e.to_string());
                    show(app);
                }
            } else {
                stop(app)
            }
        }
    }
}
fn testing() -> bool {
    std::env::args().nth(1).as_deref() == Some("--self-test")
}
static REPORT: AtomicU8 = AtomicU8::new(0);
fn report(msg: &str) {
    // Windows release builds have no console; installed builds cannot write
    // next to the executable.
    println!("{msg}");
    if let Ok(p) = std::env::current_exe() {
        let _ = std::fs::write(p.with_file_name("selftest.txt"), msg);
    }
}
fn main() {
    platform::prepare();
    if testing() {
        thread::spawn(|| {
            thread::sleep(Duration::from_secs(25));
            report("webview timeout");
            std::process::exit(2);
        });
    }

    if let Err(e) = boot() {
        fail(&e)
    }
}
fn fail(e: &anyhow::Error) -> ! {
    if testing() {
        report(&format!("{e:#}"));
        std::process::exit(1);
    }
    let _ = std::fs::create_dir_all(store::home());
    let _ = std::fs::write(store::home().join("startup.log"), e.to_string());
    rfd::MessageDialog::new()
        .set_title("Talky")
        .set_description(format!("시작할 수 없습니다. {e}"))
        .show();
    std::process::exit(1)
}
fn boot() -> Result<()> {
    use tauri::{
        menu::MenuBuilder,
        tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    };
    let mut context = tauri::generate_context!();
    if testing() {
        context.config_mut().identifier = "org.talkyapp.desktop.test".into();
    }
    // Initialised in setup, after the single-instance check: a second
    // `talky --toggle` only forwards and must not load the model and keyring.
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|a, args, _| {
            if a.try_state::<Core>().is_some() {
                run_command(a, command(&args))
            }
        }))
        .invoke_handler(tauri::generate_handler![rpc])
        .setup(move |app| {
            let rx = match init() {
                Ok((core, rx)) => {
                    app.manage(core);
                    rx
                }
                Err(e) => fail(&e),
            };
            let k = platform::key(&app.state::<Core>().config());
            let a = app.handle().clone();
            let _ = zoom(&a);
            if testing() {
                return Ok(());
            }
            if let Some(rec) = app.get_webview_window("rec") {
                platform::overlay(&rec);
            }
            platform::listen(a.clone(), rx);
            // A desktop may show a dialog first; the windows must not wait.
            let waiting = a.clone();
            thread::spawn(move || {
                platform::register(&waiting.state::<Core>(), k);
                notify(&waiting);
            });
            notify(&a);
            app.get_webview_window("rec")
                .unwrap()
                .on_menu_event(|w, e| {
                    if let Some(i) =
                        e.id.as_ref()
                            .strip_prefix("mode-")
                            .and_then(|n| n.parse::<usize>().ok())
                    {
                        let h = w.app_handle().clone();
                        let mut cfg = h.state::<Core>().config();
                        if cfg["modes"][i]["id"].is_string() {
                            cfg["active"] = cfg["modes"][i]["id"].clone();
                            let _ = persist(&h, cfg);
                        }
                    }
                });
            #[cfg(target_os = "macos")]
            {
                use tauri::menu::{Menu, MenuItem};
                // The default menu keeps copy and paste; only its Quit is replaced.
                let bar = Menu::default(app.handle())?;
                if let Some(own) = bar.items()?.first().and_then(|i| i.as_submenu()) {
                    own.remove_at(own.items()?.len() - 1)?;
                    own.append(&MenuItem::with_id(
                        app,
                        "exit",
                        "Talky 종료",
                        true,
                        Some("Cmd+Q"),
                    )?)?;
                }
                app.set_menu(bar)?;
            }
            let menu = MenuBuilder::new(app)
                .text("show", "Talky 열기")
                .text("copy", "최근 결과 복사")
                .separator()
                .text("exit", "종료")
                .build()?;
            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Talky")
                .menu(&menu)
                // Linux trays deliver no click events, only the menu.
                .show_menu_on_left_click(cfg!(target_os = "linux"))
                .on_tray_icon_event(|t, e| {
                    if matches!(
                        e,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    ) {
                        show(t.app_handle())
                    }
                })
                .on_menu_event(|a, e| match e.id.as_ref() {
                    "show" => show(a),
                    "exit" => {
                        if a.state::<Core>().phase.load(SeqCst) == 0 {
                            a.exit(0)
                        } else {
                            show(a);
                            let _ = a.emit("notice", "녹음을 마치거나 취소한 뒤 종료하세요.");
                        }
                    }
                    "copy" => {
                        let s = a.state::<Core>();
                        let last = s.last.lock().unwrap().clone();
                        if let Some(text) = last["text"].as_str() {
                            let _ = platform::clipboard(text.into(), 0, false);
                        }
                    }
                    _ => {}
                })
                .build(app)?;
            let _ = layout(&a, true);
            let updated = a.state::<Core>().update.lock().unwrap()["done"] == true;
            update::watch(a.clone());
            if updated || command(&std::env::args().collect::<Vec<_>>()) == Command::Show {
                show(&a);
            }
            Ok(())
        })
        .on_window_event(|w, ev| {
            if let tauri::WindowEvent::Moved(at) = ev {
                if let Some(s) = w.try_state::<Core>() {
                    if w.label() == "rec" && s.dragged.load(SeqCst) {
                        if let Ok(size) = w.outer_size() {
                            // Stored in the same space layout() reads.
                            let u = if cfg!(target_os = "macos") {
                                w.scale_factor().unwrap_or(1.)
                            } else {
                                1.
                            };
                            *s.pos.lock().unwrap() = Some((
                                ((at.x as f64 + size.width as f64 / 2.) / u) as i32,
                                ((at.y as f64 + size.height as f64 / 2.) / u) as i32,
                            ));
                            *s.moved.lock().unwrap() = Some(Instant::now());
                        }
                    }
                }
            }
            if w.label() == "main" {
                match ev {
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = w.hide();
                        let a = w.app_handle().clone();
                        if a.state::<Core>().editing.load(SeqCst) {
                            thread::spawn(move || {
                                let _ = call(a, "edit".into(), json!(false));
                            });
                        }
                    }
                    tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) => {
                        if let Some(path) = paths.first() {
                            if let Err(e) = start(w.app_handle(), Job::File(path.clone())) {
                                let _ = w.emit("notice", e.to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
        })
        .build(context)?
        .run(|app, event| match event {
            // Quitting ends the process without finishing the recording.
            tauri::RunEvent::Exit => app.state::<Core>().mute.release(),
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show(app),
            _ => {}
        });
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_line() {
        let parse = |a: &[&str]| command(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(parse(&["talky"]), Command::Show);
        assert_eq!(parse(&["talky", "--toggle"]), Command::Toggle);
        assert_eq!(parse(&["talky", "--cancel"]), Command::Cancel);
        assert_eq!(parse(&["talky", "--background"]), Command::Background);
        // The program path is not a flag.
        assert_eq!(parse(&["--toggle"]), Command::Show);
    }
}
