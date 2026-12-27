//! Look HTTP server (port of core of `src/look/server.js`).
//!
//! In-process request handling plus an optional TCP listener. OSC / RossTalk /
//! static panel assets are out of the first slice except where needed for smoke
//! parity on the look-engine API surface.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use super::accounts::Role;
use super::engine::{ExecResult, LookEngine};
use super::files::{write_json_atomic, ShowFiles};
use super::hub::{Hub, LevelSub};
use super::params::range_of;
use super::resolve::{entry_value, overlay_level, ResolveOpts};
use super::effects::Generator;
use super::edit::{check_place, place_edit};
use super::program;
use super::show::{load_show, load_show_file, EntryVal, ShowLoad};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Short git commit this binary was built from (build.rs), "+dirty" with local changes.
pub const COMMIT: &str = env!("QLX_COMMIT");

#[path = "part_api.rs"]
mod part_api;

/// Everything a connection or the pump thread needs.
#[derive(Clone)]
pub(crate) struct Shared {
    demo: bool,
    engine: Arc<Mutex<LookEngine>>,
    doc: Arc<Mutex<Value>>,
    show_seq: Arc<Mutex<u64>>,
    warnings: Arc<Mutex<Vec<String>>>,
    show_path: PathBuf,
    started: f64,
    port: u16,
    hub: Arc<Hub>,
    access: Arc<super::access::Access>,
    settings: Arc<Mutex<Value>>,
    settings_file: PathBuf,
    files: Arc<super::files::ShowFiles>,
    /// OPEN SHOW: files read and checked, waiting to be taken (id → (name, doc, at ms, shows-folder name)).
    opens: Arc<Mutex<Vec<(String, String, Value, f64, Option<String>)>>>,
    sacn: Arc<Mutex<Option<super::sacn::SacnOut>>>,
    rdm: Arc<super::rdm_session::Slot>,
    mon: Option<Arc<super::sacn_monitor::SacnMonitor>>,
    capture: Arc<super::capture::Recorder>,
    player: Arc<super::player::Player>,
    fail_test: Arc<Mutex<Option<Value>>>,
    imports: Arc<Mutex<Vec<(String, StoredImport)>>>,
    parts: Arc<Mutex<Vec<(String, part_api::StoredPart)>>>,
    sim_busy: Arc<std::sync::atomic::AtomicBool>,
    /// Studio viewer: on unless `--no-viewer`; `--viewer-pack` / QLX_VIEWER_PACK (empty = no pack from the home folder).
    viewer_on: bool,
    viewer_pack: Option<String>,
    show_pack: PathBuf,
    /// The data folder's S3 store (`QLX_STORE`), when there is one.
    store: Option<Arc<super::store::DirStore>>,
    no_show_arg: bool,
    library_cli: bool,
    /// HTTPS beside HTTP: the certificate, its port, or why it is off.
    https: Arc<super::tls::HttpsState>,
    /// Remote locations for show files (folders, S3), and the status of AUTOSAVE ALSO TO.
    locations: Arc<super::locations::Locations>,
    auto_loc: Arc<Mutex<Value>>,
    /// TSL UMD tally out (None with `--no-tsl`).
    tsl: Option<Arc<Mutex<super::tsl::TslOut>>>,
    inputs: Arc<super::inputs::Inputs>,
    outputs: Arc<Mutex<super::outputs::OutputsHost>>,
    pair_cfg: Arc<Mutex<Value>>,
    pair_file: PathBuf,
    backup_cfg: Arc<Mutex<Value>>,
    backup_file: PathBuf,
    /// Last backup attempt: `{ at, ok, file, message }`.
    backup_last: Arc<Mutex<Value>>,
    pair_from_cli: bool,
    instance: String,
    pair: Arc<Mutex<Option<Arc<super::peer::PairRun>>>>,
    pair_ignored: Arc<Mutex<Option<String>>>,
    doc_tag: Arc<Mutex<(u64, String)>>,
    unicast_text: Option<String>,
    cli_view: Arc<Mutex<(u64, Option<Arc<Value>>)>>,
    handover_at: Arc<Mutex<Option<std::time::Instant>>>,
    companion_n: Arc<Mutex<u64>>,
    /// Decks whose Companion keys were made for another layout or show: deck id -> {kind, at, from}. Set by a press whose
    /// `v=` stamp differs from the saved layout, cleared by a press that matches.
    deck_stale: Arc<Mutex<std::collections::BTreeMap<String, Value>>>,
    dial_pos: Arc<Mutex<HashMap<String, usize>>>,
    /// One command bar per panel tab (and per deck or remote box): its selection, open item, history and question.
    bars: Arc<Mutex<indexmap::IndexMap<String, super::bar::Bar>>>,
    persist: Arc<super::persist::Persist>,
}

/// A connection that has not finished its request after this long is dropped, and so is one that stops taking its
/// answer. A tablet that sleeps or leaves Wi-Fi otherwise holds a thread for good. A panel's socket, once up, is not
/// on the read clock.
const IDLE_CONNECTION: std::time::Duration = std::time::Duration::from_secs(30);

impl Shared {
    /// A panic in one request poisons the locks it held, and every later `lock().unwrap()` then panics too: the panel
    /// stops answering while the output carries on. The data is used as it stands, as `relock` does for the output.
    fn heal(&self) {
        macro_rules! heal { ($($f:ident),+) => { $( if self.$f.is_poisoned() { self.$f.clear_poison(); super::faults::note(concat!("A fault left the ", stringify!($f), " lock broken; cleared")); } )+ } }
        heal!(engine, doc, show_seq, warnings, settings, opens, sacn, fail_test, imports, parts, auto_loc, outputs, pair_cfg, backup_cfg,
            backup_last, pair, pair_ignored, doc_tag, cli_view, handover_at, companion_n, deck_stale, dial_pos, bars);
        if let Some(t) = &self.tsl { if t.is_poisoned() { t.clear_poison(); } }
    }
}

/// What a request carries that the routes care about.
#[derive(Clone, Default)]
pub(crate) struct ReqCtx {
    /// `x-qlx-setup`: the Setup session key.
    pub setup: Option<String>,
    /// `x-qlx-pair`: the pair key the other copy sends.
    pub pair_key: Option<String>,
    /// `Host` and `x-forwarded-proto`, for Companion's Base URL.
    pub host: Option<String>,
    pub proto: Option<String>,
    pub addr: String,
    /// The browser is on this machine (its address is loopback or this machine's own).
    pub local: bool,
    /// A proxy forwarded the request (x-forwarded-for, forwarded, x-real-ip).
    pub forwarded: bool,
    /// A kiosk's own key: `x-qlx-kiosk`.
    pub kiosk_key: Option<String>,
    /// `x-qlx-operator`, `user-agent`, `x-qlx-mode`: who the log says sent a command.
    pub operator: Option<String>,
    pub device: Option<String>,
    pub mode: Option<String>,
    /// What this request's session (or, with none, its address) may do, and the account's name.
    pub role: Option<super::accounts::Role>,
    pub user: Option<String>,
}

#[derive(Clone, Default)]
pub struct LookServerOpts {
    pub show: Option<PathBuf>,
    pub port: u16,
    pub host: String,
    pub quiet: bool,
    /// Disable writing a trigger log file.
    pub log: bool,
    /// A fixed Setup PIN (`--setup-pin`); otherwise the first unlock sets one.
    pub setup_pin: Option<String>,
    /// Setup idle timeout in minutes (default 30).
    pub setup_timeout: Option<f64>,
    /// sACN out (None = off). `main` turns it on unless `--no-sacn`.
    pub sacn: Option<super::sacn::SacnConfig>,
    /// RossTalk TCP, closures UDP and OSC UDP ports (None = off, Some(0) = any free port).
    pub inputs: super::inputs::InputPorts,
    /// `--node`, `--peer`, `--pair-key`: override the pair file for this run.
    pub pair_cli: Value,
    /// Keep the state, trigger log and PATHS files (off in most tests).
    pub persist: bool,
    /// `--state=FILE`, `--log=FILE`, `--no-log`.
    pub state_file: Option<PathBuf>,
    pub log_file: Option<PathBuf>,
    pub no_log_file: bool,
    /// sACN monitor: None = on with sACN out (`--sacn-monitor` / `--no-sacn-monitor`).
    pub sacn_monitor: Option<bool>,
    /// The monitor's UDP port (tests use another).
    pub monitor_port: Option<u16>,
    /// `--no-viewer`, `--viewer-pack=DIR`.
    pub no_viewer: bool,
    pub viewer_pack: Option<String>,
    /// The data folder's S3 store, already restored (`QLX_STORE`); started and flushed with the server.
    pub store: Option<Arc<super::store::DirStore>>,
    /// HTTPS beside HTTP (None = off).
    pub https: Option<super::tls::HttpsOpts>,
    /// `--no-tsl`: no TSL tally out.
    pub no_tsl: bool,
    /// Started with no `--show`/`--data`: the show file was made here, and an empty first-start show offers demos.
    pub no_show_arg: bool,
    /// `--library=DIR`: the shows folder, fixed at start.
    pub library: Option<PathBuf>,
    /// Public demo (`QLX_DEMO=1`): only the routes in `demo_mode` answer, and visitors are not recorded.
    pub demo: bool,
    /// How long a connection may sit silent before its request is complete (None = `IDLE_CONNECTION`).
    pub head_timeout: Option<std::time::Duration>,
}

impl LookServerOpts {
    pub fn for_tests(show: impl AsRef<Path>) -> Self {
        Self {
            show: Some(show.as_ref().to_path_buf()),
            port: 0,
            host: "127.0.0.1".into(),
            quiet: true,
            log: false,
            setup_pin: None,
            setup_timeout: None,
            sacn: None,
            inputs: Default::default(),
            pair_cli: Value::Null,
            persist: false,
            state_file: None,
            log_file: None,
            no_log_file: false,
            sacn_monitor: Some(false),
            monitor_port: None,
            no_viewer: false,
            viewer_pack: None,
            no_tsl: true,
            no_show_arg: false,
            library: None,
            store: None,
            https: None,
            demo: false,
            head_timeout: None,
        }
    }
}

pub struct LookServer {
    sh: Shared,
    pub engine: Arc<Mutex<LookEngine>>,
    pub doc: Arc<Mutex<Value>>,
    pub show_path: PathBuf,
    pub port: u16,
    pub addr: SocketAddr,
    listener: Option<TcpListener>,
    https_addr: Option<SocketAddr>,
    pub hub: Arc<Hub>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

/// Start a look server. With `port: 0` binds an ephemeral port.
pub fn start_look_server(opts: LookServerOpts) -> Result<LookServer, String> {
    let show_path = opts
        .show
        .clone()
        .ok_or_else(|| "look server needs --show".to_string())?;
    if let Some(st) = &opts.store { st.start(); }
    let loaded = load_show_file(&show_path)?;
    if !loaded.errors.is_empty() {
        return Err(loaded.errors.join("\n"));
    }
    let ShowLoad {
        show,
        doc,
        warnings,
        ..
    } = loaded;
    let mut engine = LookEngine::new(show);
    engine.recordings.set_dir(sibling(&show_path, "recordings"));
    let persist = Arc::new(super::persist::Persist::new(&show_path, &base_of(&show_path), opts.persist, opts.state_file.clone(), opts.log_file.clone(), opts.no_log_file));
    {
        let p = persist.clone();
        engine.log_sink = Some(Arc::new(move |e| p.log_write(e)));
        if let Some(t) = persist.log.lock().unwrap().as_ref() { engine.log = t.tail(500); }
    }
    let host = if opts.host.is_empty() {
        "127.0.0.1"
    } else {
        opts.host.as_str()
    };
    let listener = TcpListener::bind((host, opts.port)).map_err(|e| e.to_string())?;
    listener.set_nonblocking(false).ok();
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let port = addr.port();
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0);

    let (mut resumed, mut parked) = (false, 0usize);
    if persist.on {
        let saved = std::fs::read_to_string(&*persist.state_file.lock().unwrap()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
        if let Some(st) = saved { resumed = engine.load_state(&st, false); }
        if resumed { parked = engine.park_programmer(); }
    }
    let at = engine.now();
    engine.log_push(json!({ "at": at, "input": "SYSTEM", "by": "system", "cmd": null, "ok": true,
        "message": format!("QLX {VERSION} STARTED{}{}", if resumed { " \u{b7} STATE RESUMED" } else { "" }, if parked > 0 { format!(" \u{b7} PROGRAMMER PARKED {parked}") } else { String::new() }) }));
    *persist.saved_seq.lock().unwrap() = engine.runtime.seq;
    {
        let dir = PathBuf::from(format!("{}.state-history", base_of(&show_path)));
        engine.on_reset = Some(Arc::new(move |st: &Value| {
            std::fs::create_dir_all(&dir).map_err(|e| format!("STATE NOT RESET: COPY FAILED ({e})"))?;
            let file = format!("{}__reset.state.json", crate::util::iso(crate::util::now_ms()).replace([':', '.'], "-"));
            write_json_atomic(&dir.join(&file), st).map_err(|e| format!("STATE NOT RESET: COPY FAILED ({e})"))?;
            let mut old: Vec<String> = std::fs::read_dir(&dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|f| f.ends_with(".state.json")).collect()).unwrap_or_default();
            old.sort();
            old.reverse();
            for f in old.into_iter().skip(20) { let _ = std::fs::remove_file(dir.join(f)); }
            Ok(file)
        }));
    }
    let engine = Arc::new(Mutex::new(engine));
    let doc = Arc::new(Mutex::new(doc));
    let show_seq = Arc::new(Mutex::new(1u64));
    let warnings = Arc::new(Mutex::new(warnings));

    let hub = Hub::new();
    let pair_start = {
        let mut raw = std::fs::read_to_string(sibling(&show_path, "pair.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(json!({}));
        if let (Some(c), Some(r)) = (opts.pair_cli.as_object(), raw.as_object_mut()) { for (k, v) in c { r.insert(k.clone(), v.clone()); } if c.get("peer").and_then(|p| p.as_str()).map_or(false, |p| !p.is_empty()) { r.insert("enabled".into(), json!(true)); } }
        super::pair::config(&raw)
    };
    // The demo shows output as on, so levels can be seen in the sACN monitor, but nothing goes onto a network.
    let mut sacn_out = match &opts.sacn {
        _ if opts.demo => Some(super::sacn::SacnOut::local_only().map_err(|e| format!("sACN: {e}"))?),
        Some(c) => Some(super::sacn::SacnOut::new(c.clone()).map_err(|e| format!("sACN: {e}"))?),
        None => None,
    };
    // The sender ID is this machine's, kept in the data folder, so receivers see the same source after a restart.
    if let Some(o) = sacn_out.as_mut() {
        let dir = show_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let (cid, err) = super::sacn::stored_cid(dir, pair_start["node"].as_str().unwrap_or("A"), &super::pair::hostname());
        o.set_cid(cid);
        if let Some(e) = err {
            let at = crate::util::now_ms();
            engine.lock().unwrap().log_push(json!({ "at": at, "input": "SYSTEM", "by": "system", "cmd": null, "ok": false, "message": format!("SACN CID NOT SAVED: {e}") }));
        }
    }
    let mon = if opts.demo || opts.sacn_monitor.unwrap_or(opts.sacn.is_some()) {
        let us: Vec<u16> = engine.lock().unwrap().show.spaces.values().flat_map(|s| s.universes.keys().copied()).collect();
        let m = super::sacn_monitor::SacnMonitor::new(&us, opts.sacn.as_ref().and_then(|c| c.iface), opts.monitor_port, !opts.demo); // the demo listens to nothing
        if let Some(o) = sacn_out.as_mut() {
            m.set_own_cid(&o.cid());
            let t = Arc::clone(&m);
            o.tap = Some(Arc::new(move |b: &[u8]| t.ingest(b, None, true)));
        }
        Some(m)
    } else { None };
    let sh = Shared {
        engine: Arc::clone(&engine),
        doc: Arc::clone(&doc),
        show_seq: Arc::clone(&show_seq),
        warnings: Arc::clone(&warnings),
        show_path: show_path.clone(),
        started,
        port,
        hub: Arc::clone(&hub),
        access: Arc::new(super::access::Access::new(sibling(&show_path, "access.json"), opts.setup_pin.clone(), opts.setup_timeout.unwrap_or(30.0)).open_to_all(opts.demo)),
        settings: Arc::new(Mutex::new(super::settings::from_raw(std::fs::read_to_string(sibling(&show_path, "settings.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).as_ref()))),
        settings_file: sibling(&show_path, "settings.json"),
        files: Arc::new(super::files::ShowFiles::new(&show_path, &base_of(&show_path))),
        opens: Arc::new(Mutex::new(Vec::new())),
        pair_cfg: Arc::new(Mutex::new(pair_start)),
        pair_file: sibling(&show_path, "pair.json"),
        backup_cfg: Arc::new(Mutex::new(super::backup::config(&std::fs::read_to_string(sibling(&show_path, "backup.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(json!({}))))),
        backup_file: sibling(&show_path, "backup.json"),
        backup_last: Arc::new(Mutex::new(Value::Null)),
        pair: Arc::new(Mutex::new(None)),
        pair_ignored: Arc::new(Mutex::new(None)),
        doc_tag: Arc::new(Mutex::new((0, String::new()))),
        cli_view: Arc::new(Mutex::new((0, None))),
        handover_at: Arc::new(Mutex::new(None)),
        companion_n: Arc::new(Mutex::new(0)),
        deck_stale: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        dial_pos: Arc::new(Mutex::new(HashMap::new())),
        bars: Arc::new(Mutex::new(indexmap::IndexMap::new())),
        persist: persist.clone(),
        pair_from_cli: opts.pair_cli.get("peer").and_then(|p| p.as_str()).map_or(false, |p| !p.is_empty()),
        instance: { let mut b = [0u8; 16]; getrandom::getrandom(&mut b).ok(); b.iter().map(|x| format!("{x:02x}")).collect() },
        outputs: Arc::new(Mutex::new(super::outputs::OutputsHost::new(show_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")), opts.sacn.as_ref().and_then(|c| c.iface).map(|i| i.to_string()).as_deref(), super::outputs::list_adapters()))),
        inputs: super::inputs::start(opts.inputs, Arc::clone(&engine), Arc::clone(&doc)),
        sacn: Arc::new(Mutex::new(sacn_out)),
        rdm: Arc::new(Mutex::new(None)),
        capture: super::capture::Recorder::new(Some(sibling(&show_path, "captures.json")), mon.clone()),
        player: Arc::new(super::player::Player::default()),
        mon,
        fail_test: Arc::new(Mutex::new(None)),
        imports: Arc::new(Mutex::new(vec![])),
        parts: Arc::new(Mutex::new(vec![])),
        sim_busy: Arc::new(Default::default()),
        viewer_on: !opts.no_viewer && crate::assets::exists("viewer/index.html"),
        viewer_pack: opts.viewer_pack.clone().or_else(|| std::env::var("QLX_VIEWER_PACK").ok()),
        show_pack: PathBuf::from(format!("{}.viewer", base_of(&show_path))),
        store: opts.store.clone(),
        demo: opts.demo,
        no_show_arg: opts.no_show_arg,
        library_cli: opts.library.is_some(),
        locations: Arc::new(super::locations::Locations::new(if opts.demo { Default::default() } else { std::env::vars().collect() }, Some(show_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf()),
            { let q = opts.quiet; Box::new(move |m: &str| if !q { eprintln!("{m}") }) })),
        auto_loc: Arc::new(Mutex::new(Value::Null)),
        https: Arc::new(super::tls::HttpsState::default()),
        tsl: (!opts.no_tsl).then(|| Arc::new(Mutex::new(super::tsl::TslOut::new()))),
        unicast_text: opts.sacn.as_ref().and_then(|c| c.unicast.as_ref()).map(|t| t.iter().map(|u| match &u.universes {
            Some(s) => { let mut v: Vec<_> = s.iter().collect(); v.sort(); format!("{}@{}", u.ip, v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("+")) }
            None => u.ip.to_string(),
        }).collect::<Vec<_>>().join(",")),
    };
    #[cfg(feature = "dev-tools")]
    super::devnotes::init(&show_path, Arc::clone(&sh.settings));
    {
        let dir = super::persist::absolute(&show_path).parent().map(|d| d.to_path_buf()).unwrap_or_default();
        let moved = persist.moved.lock().unwrap();
        let at = |id: &str| moved.get(id).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(|s| super::persist::resolve(&dir, s));
        if let Some(p) = at("history") { sh.files.set_hist(p); }
        if let Some(p) = at("shows") { sh.files.set_lib(p); }
        if let Some(p) = &opts.library { sh.files.set_lib(p.clone()); }
    }
    apply_outputs(&sh);
    { let s = sh.settings.lock().unwrap().clone(); apply_engine_settings(&sh, &s); }
    start_pair(&sh, false);
    {
        // RossTalk `CMD` and OSC `/qlx/cmd` lines run on a command bar of their own.
        let hsh = sh.clone();
        sh.inputs.set_hook(Arc::new(move |by, line, space, mode, wire| {
            hsh.engine.lock().unwrap().wire = Some((wire.to_string(), 0));
            let r = remote_line(&hsh, by, line, space, mode);
            hsh.engine.lock().unwrap().wire = None;
            r
        }));
    }
    sh.files.started(&sh.doc.lock().unwrap());
    let listener_accept = listener.try_clone().map_err(|e| e.to_string())?;
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let sh = sh.clone();
        let stop = Arc::clone(&stop);
        let idle = opts.head_timeout.unwrap_or(IDLE_CONNECTION);
        thread::spawn(move || {
            for stream in listener_accept.incoming() {
                if stop.load(std::sync::atomic::Ordering::SeqCst) { break; }
                // Out of handles or the like: wait rather than spin.
                let Ok(mut stream) = stream else { thread::sleep(std::time::Duration::from_millis(100)); continue };
                stream.set_read_timeout(Some(idle)).ok();
                stream.set_write_timeout(Some(IDLE_CONNECTION)).ok();
                let sh = sh.clone();
                // `thread::spawn` panics when the system refuses a thread, which would end this loop for good.
                if let Err(e) = thread::Builder::new().spawn(move || {
                    let _ = handle_connection(&mut stream, &sh);
                }) {
                    super::faults::note(&format!("No thread for a new connection: {e}"));
                    thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        });
    }
    // HTTPS beside HTTP: this box's own CA and engine certificate, or --cert/--key. A failure here leaves HTTP running.
    let mut https_addr = None;
    if let Some(h) = &opts.https {
        let own = h.cert.is_some() && h.key.is_some();
        let dir = match &h.cert { Some(c) if own => super::persist::absolute(c).parent().map(|p| p.to_path_buf()).unwrap_or_default(), _ => h.dir.clone() };
        let say = |m: &str| if !opts.quiet { eprintln!("{m}"); };
        let r = (if let (Some(c), Some(k)) = (&h.cert, &h.key) { super::tls::file_tls(c, k) } else { super::tls::box_tls(&h.dir, &super::tls::box_names(), &say) })
            .map(Arc::new)
            .and_then(|info| {
                let host = if opts.host == "0.0.0.0" || opts.host.is_empty() { "0.0.0.0".to_string() } else { opts.host.clone() };
                let back = if addr.ip().is_unspecified() { SocketAddr::from(([127, 0, 0, 1], addr.port())) } else { addr };
                super::tls::serve(&host, h.port, &info, back, Arc::clone(&stop)).map(|(p, l)| (info, p, l))
            });
        match r {
            Ok((info, p, l)) => {
                if !info.outside.is_empty() { say(&format!("HTTPS: the CA can't vouch for {}. Delete {} to make a new CA, then trust it on each tablet again.", info.outside.join(", "), info.dir.display())); }
                https_addr = l.local_addr().ok();
                sh.https.set(Some(info), Some(p), None, own, dir);
            }
            Err(e) => { say(&format!("HTTPS off: {e}")); sh.https.set(None, None, Some(e), own, dir); }
        }
    }
    install_failtest_hook(&sh);
    {
        let sh = sh.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || pump(&sh, &stop));
    }
    if sh.tsl.is_some() {
        let sh = sh.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || tsl_loop(&sh, &stop));
    }
    if sh.sacn.lock().unwrap().is_some() {
        let sh = sh.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || sacn_loop(&sh, &stop));
    }
    {
        let sh = sh.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || pair_alert_loop(&sh, &stop));
    }
    {
        let sh = sh.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || backup_loop(&sh, &stop));
    }
    {
        let sh = sh.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || autosave_loop(&sh, &stop));
    }
    {
        let sh = sh.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || lock_watchdog(&sh, &stop));
    }

    if !opts.quiet {
        eprintln!("QLX {VERSION} ({COMMIT}) look server on http://{addr}");
    }

    Ok(LookServer {
        sh,
        engine,
        doc,
        show_path,
        port,
        addr,
        listener: Some(listener),
        https_addr,
        hub,
        stop,
    })
}

impl LookServer {
    /// The HTTPS port, when HTTPS is on.
    pub fn https_port(&self) -> Option<u16> { self.sh.https.port() }

    /// In-process request (no TCP). `method` e.g. `"GET"`, path e.g. `"/api/look"`.
    pub fn request(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        self.request_as(method, path, body, ReqCtx::default())
    }

    pub(crate) fn request_as(&self, method: &str, path: &str, body: Option<Value>, ctx: ReqCtx) -> (u16, Value) {
        dispatch(&self.sh, method, path, body.unwrap_or(Value::Object(Map::new())), &ctx)
    }

    #[cfg(test)]
    pub(crate) fn tally(&self) -> Option<Arc<Mutex<super::tsl::TslOut>>> { self.sh.tsl.clone() }

    /// Unlock Setup in-process and return the session key (for tests and tools).
    pub fn unlock_setup(&self, pin: &str) -> Option<String> {
        let (_, r) = self.request("POST", "/api/setup/unlock", Some(json!({ "pin": pin })));
        r["key"].as_str().map(String::from)
    }

    pub fn close(mut self) {
        // Dropping the listener stops new accepts; accept thread exits on error.
        self.listener.take();
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        stop_pair(&self.sh);
        if let Some(m) = &self.sh.mon { m.close(); }
        { let (st, sq) = { let e = self.sh.engine.lock().unwrap(); (e.state_json(), e.runtime.seq) }; self.sh.persist.save_state(&st, sq, false); }
        // wake the accept thread so it sees the flag and lets go of the port
        let _ = TcpStream::connect(self.addr);
        if let Some(a) = self.https_addr { let _ = TcpStream::connect(a); }
        self.hub.close_all();
        // One last upload, at most 5 s, after the final state is written.
        if let Some(st) = &self.sh.store { st.flush(5000); }
    }
}

/// Read one request: headers, then the body up to Content-Length. `None` if the client went away.
fn read_request(stream: &mut TcpStream) -> Option<Vec<u8>> {
    const MAX: usize = 80 << 20;
    let mut buf: Vec<u8> = Vec::with_capacity(4096);
    let mut tmp = [0u8; 16384];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let want = header_value(&head, "content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(MAX);
    while buf.len() < head_end + want {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    Some(buf)
}

fn handle_connection(stream: &mut TcpStream, sh: &Shared) -> Result<(), String> {
    let Some(bytes) = read_request(stream) else { return Ok(()) };
    let raw = String::from_utf8_lossy(&bytes);
    let (method, path, body) = parse_http(&raw)?;
    // WebSocket: the panel's live feed.
    if method == "GET"
        && path.split('?').next() == Some("/ws")
        && header_value(&raw, "upgrade").map_or(false, |u| u.eq_ignore_ascii_case("websocket"))
    {
        let Some(key) = header_value(&raw, "sec-websocket-key") else {
            return write_response(stream, 400, &json!({"ok": false, "message": "BAD UPGRADE"}));
        };
        let resp = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
            crate::ws::accept_key(key)
        );
        stream.write_all(resp.as_bytes()).map_err(|e| e.to_string())?;
        return serve_socket(stream, sh);
    }
    // Cross-site write guard. The two deck calls are GETs that fire (Companion's keys), so they count as writes.
    let fires = matches!(path.split('?').next(), Some("/api/deck/press" | "/api/deck/dial"));
    if (fires || (method != "GET" && method != "HEAD")) && cross_site(&raw) {
        return write_response(stream, 403, &json!({"ok": false, "message": "CROSS SITE"}));
    }
    // Panel files (public/), embedded in the binary. GET only; everything else is the JSON API.
    if method == "GET" || method == "HEAD" {
        let (p, q) = query_map(&path);
        if p == "/help" {
            let title = format!("QLX command line \u{b7} {}", { let n = sh.engine.lock().unwrap().show.name.clone(); if n.is_empty() { "show".to_string() } else { n } });
            return write_raw(stream, 200, "text/html; charset=utf-8", qlx_cli::help::cheat_sheet_html(&title).as_bytes(), method == "HEAD");
        }
        if p == "/help.csv" {
            let body = qlx_cli::help::catalog_csv();
            let h = format!("HTTP/1.1 200 OK\r\nContent-Type: text/csv; charset=utf-8\r\nContent-Disposition: attachment; filename=\"qlx-commands.csv\"\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n", body.len());
            stream.write_all(h.as_bytes()).map_err(|e| e.to_string())?;
            return if method == "HEAD" { Ok(()) } else { stream.write_all(body.as_bytes()).map_err(|e| e.to_string()) };
        }
        // This box's CA certificate, for a tablet to trust once. On HTTP too: that is how a tablet gets it before it
        // trusts HTTPS. The public certificate only: the key never leaves the box.
        if p == "/qlx-ca.crt" {
            return match sh.https.ca_der() {
                None => write_raw(stream, 404, "text/plain", b"not found", method == "HEAD"),
                Some(der) => {
                    let h = format!("HTTP/1.1 200 OK\r\nContent-Type: application/x-x509-ca-cert\r\nContent-Disposition: attachment; filename=\"qlx-ca.crt\"\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", der.len());
                    stream.write_all(h.as_bytes()).map_err(|e| e.to_string())?;
                    if method == "HEAD" { Ok(()) } else { stream.write_all(&der).map_err(|e| e.to_string()) }
                }
            };
        }
        // The service worker is served from the root so it can control the whole panel (the installed app, tablets).
        if p == "/sw.js" {
            let body = crate::assets::serve("/look/sw.js", &format!("{VERSION}-")).map(|r| r.2).unwrap_or_default();
            if body.is_empty() { return write_raw(stream, 404, "text/plain", b"not found", method == "HEAD"); }
            let h = format!("HTTP/1.1 200 OK\r\nContent-Type: text/javascript; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nService-Worker-Allowed: /\r\nConnection: close\r\n\r\n", body.len());
            stream.write_all(h.as_bytes()).map_err(|e| e.to_string())?;
            return if method == "HEAD" { Ok(()) } else { stream.write_all(&body).map_err(|e| e.to_string()) };
        }
        // Browsers ask for /favicon.ico on their own; answer with the app icon (PNG bytes are fine under that name).
        if p == "/favicon.ico" {
            return match crate::assets::serve("/look/icons/qlx-192.png", &format!("{VERSION}")) {
                Some((st, _, bytes)) => write_raw(stream, st, "image/png", &bytes, method == "HEAD"),
                None => write_raw(stream, 404, "text/plain", b"not found", method == "HEAD"),
            };
        }
        if p == "/manifest.webmanifest" {
            // a copy of the show: an edit holds the engine and then takes the show, so never the other way round
            let d = sh.doc.lock().unwrap().clone();
            let key_ok = q.get("kiosk").map_or(false, |id| sh.access.kiosk_key_ok(id, q.get("key").map(|s| s.as_str()).unwrap_or("")) && super::kiosk::kiosk_of(&d, &sh.engine.lock().unwrap(), id).is_some());
            let m = manifest(&d, &q, key_ok);
            return write_raw(stream, 200, "application/manifest+json; charset=utf-8", m.to_string().as_bytes(), method == "HEAD");
        }
        if !sh.viewer_on && (p == "/viewer" || p.starts_with("/viewer/")) {
            return write_raw(stream, 404, "text/plain", b"not found", method == "HEAD");
        }
        // The plan editor under /viewer/room/: a fixed list of its files.
        if let Some(rest) = p.strip_prefix("/viewer/room") {
            let rest = rest.strip_prefix('/');
            if rest.is_none() && p == "/viewer/room" || rest == Some("") || rest == Some("editor") {
                let h = "HTTP/1.1 302 Found\r\nLocation: /viewer/room/editor/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                return stream.write_all(h.as_bytes()).map_err(|e| e.to_string());
            }
            if let Some(rest) = rest {
                let rel = if rest == "editor/" { "editor/index.html" } else { rest };
                let ok = matches!(rel, "editor/index.html" | "editor/editor.js" | "editor/model.js" | "room.js" | "eos.js")
                    || rel.strip_prefix("examples/").and_then(|n| n.strip_suffix(".room.json")).map_or(false, |n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
                if !ok { return write_raw(stream, 404, "text/plain", b"not found", method == "HEAD"); }
                return match crate::assets::serve(&format!("/viewer/room/{rel}"), &format!("{VERSION}")) {
                    Some((st, ct, bytes)) => write_raw(stream, st, ct, &bytes, method == "HEAD"),
                    None => write_raw(stream, 404, "text/plain", b"not found", method == "HEAD"),
                };
            }
        }
        if let Some(f) = p.strip_prefix("/viewer/pack/") {
            let ctype = super::viewer::PACK_FILES.iter().find(|(n, _)| *n == f).map(|(_, c)| *c);
            let data = ctype.and_then(|_| viewer_pack_dir(sh)).and_then(|d| std::fs::read(d.join(f)).ok());
            return match (ctype, data) {
                (Some(c), Some(d)) => write_raw(stream, 200, c, &d, method == "HEAD"),
                _ => write_raw(stream, 404, "text/plain", b"not found", method == "HEAD"),
            };
        }
        if let Some((status, ctype, bytes)) = crate::assets::serve(&path, &format!("{VERSION}")) {
            return write_raw(stream, status, ctype, &bytes, method == "HEAD");
        }
    }
    let tls_peer = super::tls::bridged_peer(stream.peer_addr().ok().map(|a| a.ip()), stream.local_addr().ok().map(|a| a.ip()), |h| header_value(&raw, h).map(String::from));
    let mut ctx = ReqCtx {
        setup: header_value(&raw, "x-qlx-setup").map(String::from),
        pair_key: header_value(&raw, "x-qlx-pair").map(String::from),
        host: header_value(&raw, "host").map(String::from),
        proto: header_value(&raw, "x-forwarded-proto").map(String::from),
        addr: stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default(),
        kiosk_key: header_value(&raw, "x-qlx-kiosk").map(String::from),
        operator: header_text(&raw, "x-qlx-operator", 40),
        device: header_text(&raw, "user-agent", 200),
        mode: header_value(&raw, "x-qlx-mode").filter(|m| matches!(*m, "run" | "edit" | "setup")).map(String::from),
        role: None,
        user: None,
        forwarded: header_value(&raw, "x-forwarded-for").is_some() || header_value(&raw, "forwarded").is_some() || header_value(&raw, "x-real-ip").is_some(),
        local: match (stream.peer_addr(), stream.local_addr()) {
            (Ok(p), Ok(l)) => p.ip().is_loopback() || p.ip() == l.ip(),
            _ => false,
        },
    };
    // A request that came through the HTTPS bridge: the browser's own address, not the loopback hop.
    if let Some((peer, local)) = tls_peer {
        ctx.local = peer.parse::<std::net::IpAddr>().map_or(false, |p| p.is_loopback() || peer == local);
        ctx.addr = peer;
    }
    let (status, json) = dispatch(sh, &method, &path, body, &ctx);
    if let Some(d) = json.get("download") {
        let name: String = d["name"].as_str().unwrap_or("download").chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' }).collect();
        let ctype = d["type"].as_str().unwrap_or("application/json; charset=utf-8");
        let h = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", d["body"].as_str().map_or(0, |b| b.len()));
        stream.write_all(h.as_bytes()).map_err(|e| e.to_string())?;
        return stream.write_all(d["body"].as_str().unwrap_or("").as_bytes()).map_err(|e| e.to_string());
    }
    write_response(stream, status, &json)
}

fn write_raw(stream: &mut TcpStream, status: u16, ctype: &str, body: &[u8], head: bool) -> Result<(), String> {
    let reason = if status == 200 { "OK" } else { "Not Found" };
    let h = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(h.as_bytes()).map_err(|e| e.to_string())?;
    if !head {
        stream.write_all(body).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The web app manifest. A kiosk's own (`?kiosk=id&key=...`) opens that kiosk; the key goes in the start address
/// only when it is right, because an iPad home-screen app doesn't share Safari's storage.
fn manifest(doc: &Value, q: &HashMap<String, String>, key_ok: bool) -> Value {
    let id = q.get("kiosk").filter(|s| !s.is_empty());
    let kiosk = id.and_then(|id| doc.get("kiosks").and_then(|k| k.get(id.as_str())));
    let valid_id = id.filter(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'));
    let start = match valid_id {
        Some(id) => format!("/kiosk/{id}{}", if key_ok { format!("?key={}", q.get("key").cloned().unwrap_or_default()) } else { String::new() }),
        None => "/".into(),
    };
    let label = match id {
        Some(id) => format!("QLX {}", kiosk.and_then(|k| k.get("name")).and_then(|n| n.as_str()).filter(|s| !s.is_empty()).unwrap_or(id).to_uppercase()),
        None => "QLX".into(),
    };
    json!({
        "name": label, "short_name": label.chars().take(12).collect::<String>(),
        "id": id.map(|i| format!("/kiosk/{i}")).unwrap_or_else(|| "/".into()), "start_url": start, "scope": "/",
        "display": "fullscreen", "display_override": ["fullscreen", "standalone"], "orientation": "any",
        "background_color": "#07090b", "theme_color": "#07090b",
        "icons": [
            { "src": "/look/icons/qlx-192.png", "sizes": "192x192", "type": "image/png", "purpose": "any" },
            { "src": "/look/icons/qlx-512.png", "sizes": "512x512", "type": "image/png", "purpose": "any maskable" },
        ],
    })
}

/// One WebSocket client: hello, then its subscriptions, until it goes away.
fn serve_socket(stream: &mut TcpStream, sh: &Shared) -> Result<(), String> {
    let id = sh.hub.add(stream).map_err(|e| e.to_string())?;
    sh.hub.send(id, &json!({ "type": "hello", "version": VERSION }));
    let reader = stream.try_clone().map_err(|e| e.to_string())?;
    crate::ws::read_loop(reader, |m| {
        match m.get("type").and_then(|t| t.as_str()) {
            Some("levels") => {
                let spaces: Vec<String> = m.get("spaces").and_then(|v| v.as_array()).map(|a| a.iter().take(50).map(|s| s.as_str().map(String::from).unwrap_or_else(|| s.to_string())).collect()).unwrap_or_default();
                let sub = if spaces.is_empty() { None } else { Some(LevelSub { spaces, stage: m.get("stage").and_then(|v| v.as_bool()) == Some(true), programmer: m.get("programmer").and_then(|v| v.as_bool()) == Some(true) }) };
                sh.hub.set_levels(id, sub);
            }
            // the show summary and state now, for a client that cannot fetch /api/look (another origin)
            // { type: 'sacn', on, universe, mini }: the monitor's snapshot four times a second
            Some("sacn") => {
                let sub = if m.get("on").and_then(|v| v.as_bool()) == Some(false) || sh.mon.is_none() { None } else {
                    let u = m.get("universe").and_then(|v| v.as_f64()).filter(|u| u.fract() == 0.0 && *u > 0.0 && *u < 65536.0).map(|u| u as u16);
                    Some((u, m.get("mini").and_then(|v| v.as_bool()) == Some(true)))
                };
                sh.hub.set_sacn(id, sub);
            }
            Some("show") => {
                let look = api_look(sh);
                sh.hub.send(id, &json!({ "type": "show", "show": look["show"] }));
                sh.hub.send(id, &json!({ "type": "state", "state": look["state"] }));
            }
            _ => {}
        }
    });
    sh.hub.remove(id);
    Ok(())
}

/// TSL tally out (Node: every 100 ms while this copy leads or runs alone): each space's `tsl` block gets its UMD text
/// and tallies; unchanged packets repeat every 2 s.
fn tsl_loop(sh: &Shared, stop: &std::sync::atomic::AtomicBool) {
    let mut last_force = std::time::Instant::now() - std::time::Duration::from_secs(10);
    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
        thread::sleep(std::time::Duration::from_millis(100));
        if sh.pair.lock().unwrap().as_ref().map_or(false, |p| !p.leading()) { continue; }
        let targets = tsl_targets(sh);
        let force = last_force.elapsed().as_millis() > 2000;
        if force { last_force = std::time::Instant::now(); }
        if let Some(t) = &sh.tsl { t.lock().unwrap().send(&targets, force); }
    }
}

/// Pair alert output: a UDP text line to `alertHost` while the pair is in trouble (3 s of it to raise, 1 s of health to
/// clear), repeated every 2 s so a relay bridge that restarted catches up. Nothing is sent with no `alertHost`.
/// Makes a hang visible: if the engine or show-document lock stays taken for 6 s, say so on the console (once, and again
/// when it frees). A request that never answers is otherwise silent.
fn lock_watchdog(sh: &Shared, stop: &std::sync::atomic::AtomicBool) {
    let mut stuck = 0u32;
    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
        thread::sleep(std::time::Duration::from_secs(2));
        // A few looks, not one: the output loop takes the engine every 25 ms, and a 2 s sleep can land on it every time.
        let (mut eng, mut doc) = (false, false);
        for _ in 0..40 {
            eng = eng || !matches!(sh.engine.try_lock(), Err(std::sync::TryLockError::WouldBlock));
            doc = doc || !matches!(sh.doc.try_lock(), Err(std::sync::TryLockError::WouldBlock));
            if eng && doc { break; }
            thread::sleep(std::time::Duration::from_millis(7));
        }
        let free = eng && doc;
        if free {
            if stuck >= 3 { super::faults::note("WATCHDOG: engine/show lock is free again"); }
            stuck = 0;
        } else {
            stuck += 1;
            if stuck == 3 { super::faults::note(&format!("WATCHDOG: engine or show lock held for over 6 s; requests will hang (a deadlock). Engine {} show {}. Build {VERSION} ({COMMIT})", if eng { "free" } else { "HELD" }, if doc { "free" } else { "HELD" })); }
        }
    }
}
fn pair_alert_loop(sh: &Shared, stop: &std::sync::atomic::AtomicBool) {
    let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") else { return };
    let mut al = super::pair_health::Alerter::new(3000.0, 1000.0);
    let mut last_send = 0.0f64;
    let mut sent_state: Option<bool> = None;
    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
        thread::sleep(std::time::Duration::from_millis(250));
        let now = now_ms();
        let st = pair_status(sh);
        let (code, text, bad) = super::pair_health::pair_health(&st);
        let changed = al.step(now, bad);
        if changed { eprintln!("Pair alert {} ({code}: {text})", if al.on { "ON" } else { "OFF" }); }
        let cfg = sh.pair_cfg.lock().unwrap().clone();
        let Some((host, port, on, off)) = super::pair_health::alert_cfg(&cfg) else { sent_state = None; continue };
        if changed || sent_state != Some(al.on) || now - last_send >= 2000.0 {
            if sent_state.is_none() && !al.on && !changed { sent_state = Some(false); last_send = now; continue; } // never announce "all well" at start
            if let Err(e) = super::pair_health::send_line(&sock, &host, port, if al.on { &on } else { &off }) { eprintln!("Pair alert: {e}"); }
            sent_state = Some(al.on);
            last_send = now;
        }
    }
}

fn backup_dir(sh: &Shared) -> PathBuf {
    let d = sh.backup_cfg.lock().unwrap()["dir"].as_str().unwrap_or("").to_string();
    if d.is_empty() { super::backup::default_dir(&base_of(&sh.show_path)) } else { PathBuf::from(d) }
}

fn backup_view(sh: &Shared) -> Value {
    let cfg = sh.backup_cfg.lock().unwrap().clone();
    json!({ "ok": true, "config": cfg, "defaults": super::backup::defaults(), "limits": super::backup::limits(), "dir": abs(&backup_dir(sh)),
        "defaultDir": abs(&super::backup::default_dir(&base_of(&sh.show_path))), "items": super::backup::list(&backup_dir(sh)), "last": sh.backup_last.lock().unwrap().clone() })
}

/// One backup of the live show now. `force` = write even when unchanged (BACK UP NOW).
fn run_backup(sh: &Shared, why: &str, force: bool) -> Value {
    let cfg = sh.backup_cfg.lock().unwrap().clone();
    let doc = sh.doc.lock().unwrap().clone();
    let copy = cfg["copyTo"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from);
    let now = now_ms();
    let r = super::backup::write(&doc, &backup_dir(sh), copy.as_deref(), why, force, cfg["keep"].as_u64().unwrap_or(48) as usize, cfg["keepDays"].as_i64().unwrap_or(14), now);
    let out = match r {
        Ok(Some(f)) => json!({ "ok": true, "at": now, "file": f, "message": format!("BACKED UP \u{b7} {}", f.to_uppercase()) }),
        Ok(None) => json!({ "ok": true, "at": now, "file": null, "message": "UNCHANGED SINCE THE LAST BACKUP" }),
        Err(e) => { eprintln!("Backup: {e}"); json!({ "ok": false, "at": now, "file": null, "message": format!("BACKUP FAILED: {}", e.to_uppercase()) }) }
    };
    *sh.backup_last.lock().unwrap() = out.clone();
    out
}

/// Scheduled backups: the first one a minute after start, then every `intervalMin` (a change of interval applies at the next one).
/// The store's state for the panel (null while the data folder is local only).
/// JS `String(v || '')`.
fn jss(v: &Value) -> String { if crate::util::truthy(v) { qlx_cli::util::js_str(v) } else { String::new() } }
/// Started with no show named, on the empty show made at first start: the demos and OPEN need no Setup PIN.
fn first_start(sh: &Shared) -> bool {
    sh.no_show_arg && {
        let d = sh.doc.lock().unwrap();
        let n = |k: &str| d.get(k).and_then(|v| v.as_object()).map_or(0, |o| o.len());
        d.get("_firstStart").map_or(false, crate::util::truthy) && n("fixtures") == 0 && n("looks") == 0
    }
}
fn loc_err(e: &super::locations::LErr) -> Value {
    json!({ "ok": false, "code": e.code, "message": e.message.to_uppercase().chars().take(160).collect::<String>() })
}
fn autosave_info(sh: &Shared) -> Value {
    let f = &sh.files;
    let mut o = json!({ "on": true, "file": f.show_path.display().to_string(), "at": f.save_info()["at"], "remote": remote_info(sh) });
    let a = sh.auto_loc.lock().unwrap().clone();
    if !a.is_null() { o["location"] = a; }
    o
}
fn remote_info(sh: &Shared) -> Value {
    let Some(st) = sh.store.as_ref().map(|s| s.status()) else { return Value::Null };
    if st["mode"] == "local-only" { return Value::Null; }
    json!({ "label": if truthy_str(&st["title"]) { st["title"].clone() } else { st["store"].clone() }, "mode": st["mode"], "lastSync": st["lastSync"], "pending": st["pending"], "error": st["error"] })
}
fn truthy_str(v: &Value) -> bool { v.as_str().map_or(false, |s| !s.is_empty()) }

/// AUTOSAVE ALSO TO (SETTINGS > SYSTEM > STORAGE): a location that gets every change too, a few seconds after the last
/// one, as "<show> (autosave).qlx.json". Status: `{ id, label, at, ok, message, file }`.
fn autosave_now(sh: &Shared) {
    let Some(id) = sh.locations.autosave() else { *sh.auto_loc.lock().unwrap() = Value::Null; return };
    let label = sh.locations.get(&id).map(|x| x.label.clone()).unwrap_or_else(|| id.to_uppercase());
    let name = format!("{} (autosave)", sh.files.saved_as().or_else(|| sh.doc.lock().unwrap().get("name").and_then(|v| v.as_str()).map(String::from)).unwrap_or_else(|| "show".into()).chars().take(53).collect::<String>()); // a file name holds 64
    let d = sh.doc.lock().unwrap().clone();
    let prev = sh.auto_loc.lock().unwrap().clone();
    let now = crate::util::iso(now_ms());
    let status = match sh.locations.save(&id, &name, &d, true) {
        Ok(r) => json!({ "id": id, "label": r["label"], "at": now, "ok": true, "message": null, "file": r["file"] }),
        Err(e) => {
            let message: String = e.message.to_uppercase().chars().take(120).collect();
            if prev["message"].as_str() != Some(message.as_str()) { eprintln!("Autosave to {label}: {}", e.message); }
            json!({ "id": id, "label": label, "at": prev["at"], "ok": false, "message": message, "file": prev["file"] })
        }
    };
    *sh.auto_loc.lock().unwrap() = status;
}
fn autosave_loop(sh: &Shared, stop: &std::sync::atomic::AtomicBool) {
    let (mut seen, mut changed_at, mut done) = (0u64, 0.0f64, 0u64);
    let mut was = false;
    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
        thread::sleep(std::time::Duration::from_millis(250));
        let on = sh.locations.autosave().is_some();
        if !on { if was { *sh.auto_loc.lock().unwrap() = Value::Null; was = false; } continue; }
        was = true;
        let cur = *sh.show_seq.lock().unwrap();
        if cur != seen { seen = cur; changed_at = now_ms(); }
        if seen != done && now_ms() - changed_at >= 3000.0 { done = seen; autosave_now(sh); }
    }
}

fn backup_loop(sh: &Shared, stop: &std::sync::atomic::AtomicBool) {
    let mut next = now_ms() + 60_000.0;
    let mut last_err_log = 0.0f64;
    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
        thread::sleep(std::time::Duration::from_secs(5));
        let cfg = sh.backup_cfg.lock().unwrap().clone();
        let now = now_ms();
        if cfg["enabled"] != true || now < next { continue; }
        next = now + cfg["intervalMin"].as_f64().unwrap_or(60.0) * 60_000.0;
        let r = run_backup(sh, "scheduled", false);
        if r["ok"] != true && now - last_err_log > 600_000.0 {
            last_err_log = now;
            sh.engine.lock().unwrap().log_fail("BACKUP", "backup", r["message"].as_str().unwrap_or("BACKUP FAILED"));
        }
    }
}

fn tsl_targets(sh: &Shared) -> Vec<super::tsl::Target> {
    use super::tsl::{umd_for, SpaceView, Target};
    let doc = sh.doc.lock().unwrap().clone();
    let e = sh.engine.lock().unwrap();
    let st = e.status(None);
    let mut out = vec![];
    for (id, sp_) in &e.show.spaces {
        let Some(cfg) = doc.get("spaces").and_then(|s| s.get(id)).and_then(|s| s.get("tsl")).filter(|t| t.is_object()) else { continue };
        let Some(s) = st.get(id) else { continue };
        let look = s["look"].as_str().filter(|l| !l.is_empty());
        let label = look.and_then(|l| e.show.looks.get(l)).map(|l| l.name.as_str());
        let chase = s["fx"].as_array().and_then(|a| a.first()).and_then(|f| f["fx"].as_str()).and_then(|f| e.show.effects.get(f)).map(|x| x.name.as_str());
        let view = SpaceView { name: &sp_.name, look, look_label: label, on_air: s["onAir"].as_bool().unwrap_or(false), panic: s["safe"].as_bool().unwrap_or(false), chase };
        let umd = umd_for(&view, cfg.get("label").and_then(|l| l.as_str()));
        if let Some(t) = Target::from_config(id, cfg, umd) { out.push(t); }
    }
    out
}

/// Take a lock that a panicking thread may have left poisoned, and clear the mark so the other threads go on too.
fn relock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| { m.clear_poison(); e.into_inner() })
}

/// The output loop: every frame at the show's rate, then stream terminated when the server stops.
fn sacn_loop(sh: &Shared, stop: &std::sync::atomic::AtomicBool) {
    let mut next = std::time::Instant::now();
    let mut period = std::time::Duration::from_millis(25);
    let mut frames = HashMap::new();
    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
        // Output must outlive a bug anywhere else: a panic here holds the last good frame, and one elsewhere leaves its
        // lock usable (`relock`).
        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut e = relock(&sh.engine);
            e.tick(None);
            let hz = e.show.output.rate_hz;
            let mut f = e.frames();
            // LABS player: its raw universes replace the engine's for the universes the show owns.
            super::player::play_over(&e.show, &e.runtime, &sh.player.frames(crate::util::now_ms()), &mut f);
            (std::time::Duration::from_secs_f64(1.0 / if hz.is_finite() && hz >= 1.0 { hz } else { 40.0 }), f)
        }));
        if let Ok((p, f)) = drawn { period = p; frames = f; }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let e = relock(&sh.engine);
            if let Some(out) = relock(&sh.sacn).as_mut() {
                out.tick(&e.show, &frames);
            }
        }));
        next += period;
        let now = std::time::Instant::now();
        if next > now {
            thread::sleep(next - now);
        } else {
            next = now; // fell behind: don't burst to catch up
        }
    }
    let e = relock(&sh.engine);
    if let Some(out) = relock(&sh.sacn).as_mut() {
        out.terminate(&e.show);
    }
}

/// The 100 ms pump (Node `setInterval`): tick the engine, push state when it changes (and at least twice a second),
/// push the show when its sequence changes, push levels to subscribers.
fn pump(sh: &Shared, stop: &std::sync::atomic::AtomicBool) {
    let (mut last_seq, mut last_show, mut last_state_at) = (u64::MAX, 0u64, None::<std::time::Instant>);
    let mut last_log = sh.engine.lock().unwrap().log_total;
    let mut last_poll = std::time::Instant::now();
    let mut last_rdm = std::time::Instant::now();
    let mut last_save = std::time::Instant::now();
    let (mut last_watch, mut last_sacn) = (0u64, std::time::Instant::now());
    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
        thread::sleep(std::time::Duration::from_millis(100));
        sh.heal();
        // This thread is the only feed to the panels: a bug in one pass must not end it. The tick is caught on its
        // own, so a tick that keeps failing still leaves the panels linked and showing the state.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { relock(&sh.engine).tick(None); }));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (seq, show_seq) = {
            let e = relock(&sh.engine);
            (e.runtime.seq, *sh.show_seq.lock().unwrap())
        };
        if last_save.elapsed().as_millis() >= 500 {
            last_save = std::time::Instant::now();
            let (st, sq) = { let e = sh.engine.lock().unwrap(); (e.state_json(), e.runtime.seq) };
            sh.persist.save_state(&st, sq, false);
        }
        if last_rdm.elapsed().as_secs() >= 5 { last_rdm = std::time::Instant::now(); rdm_with(sh, |c| super::rdm_session::expire(c)); }
        if last_poll.elapsed().as_secs() >= 5 { last_poll = std::time::Instant::now(); refresh_adapters(sh, false); }
        if let Some(m) = &sh.mon {
            let cur = *sh.show_seq.lock().unwrap();
            if cur != last_watch { last_watch = cur; for u in show_universes(sh) { m.watch(u as i64); } }
            if last_sacn.elapsed().as_millis() >= 250 {
                last_sacn = std::time::Instant::now();
                let mut cache: HashMap<(Option<u16>, bool), Value> = HashMap::new();
                for (id, k) in sh.hub.sacn_subs() {
                    let msg = cache.entry(k).or_insert_with(|| { let mut v = m.snapshot(k.0, k.1); v["type"] = "sacn".into(); v }).clone();
                    sh.hub.send(id, &msg);
                }
            }
        }
        if sh.hub.is_empty() {
            last_seq = u64::MAX; // a client that connects later gets state straight away
            last_log = sh.engine.lock().unwrap().log_total;
            return;
        }
        if show_seq != last_show {
            if last_show != 0 {
                let look = api_look(sh);
                sh.hub.broadcast_all(&json!({ "type": "show", "show": look["show"] }));
                last_seq = u64::MAX;
            }
            last_show = show_seq;
        }
        // Timed by the monotonic clock: a PC clock set back after sleep would otherwise hold the heartbeat back.
        if seq != last_seq || last_state_at.map_or(true, |t| t.elapsed().as_millis() >= 500) {
            last_seq = seq;
            last_state_at = Some(std::time::Instant::now());
            let look = api_look(sh);
            sh.hub.broadcast_all(&json!({ "type": "state", "state": look["state"] }));
        }
        // trigger log entries since last pass
        {
            let fresh_n = { let e = sh.engine.lock().unwrap(); (e.log_total.saturating_sub(last_log) as usize).min(e.log.len()) };
            if fresh_n > 0 {
                let view = cli_view(sh);
                // Copied out first: a panel that stopped reading must not hold the engine (and the output with it).
                let fresh: Vec<Value> = {
                    let e = sh.engine.lock().unwrap();
                    last_log = e.log_total;
                    e.log[e.log.len() - fresh_n.min(e.log.len())..].to_vec()
                };
                for entry in &fresh {
                    sh.hub.broadcast_events(&json!({ "type": "event", "event": log_entry(&view, entry) }));
                }
            }
        }
        for (id, sub) in sh.hub.subscriptions() {
            let msg = levels_message(&sh.engine, &sub, show_seq);
            sh.hub.send(id, &msg);
        }
        }));
    }
}

fn viewer_pack_dir(sh: &Shared) -> Option<PathBuf> {
    if !sh.viewer_on { return None; }
    let name = sh.engine.lock().unwrap().show.name.clone();
    super::viewer::pack_dir(sh.viewer_pack.as_deref(), &sh.show_pack, &name)
}

/// Where a room would be written: the pack in use when it was built from a room, else `<show>.viewer`.
fn room_dir(sh: &Shared, pack: Option<&Path>) -> PathBuf {
    match pack { Some(d) if d.join("room.json").exists() => d.to_path_buf(), _ => sh.show_pack.clone() }
}

/// STAGE plan placement on the show file: map { x, y } plus optional trim, aim and target. Kept undo (a Setup step).
fn viewer_map(sh: &Shared, b: &Value) -> Value {
    let fail = |m: String| json!({ "ok": false, "message": m });
    let maps: Option<Map<String, Value>> = match (b.get("fixtures"), b.get("id"), b.get("map")) {
        (Some(Value::Object(m)), _, _) => Some(m.clone()),
        (_, Some(id), Some(m)) if crate::util::truthy(m) => { let mut o = Map::new(); o.insert(qlx_cli::util::js_str(id), m.clone()); Some(o) }
        _ => None,
    };
    let Some(maps) = maps.filter(|m| !m.is_empty()) else { return fail("fixtures: { <id>: { x, y, trim?, aim?, target? } }".into()) };
    let mut eng = sh.engine.lock().unwrap();
    let before = sh.doc.lock().unwrap().clone();
    let mut doc = before.clone();
    for (id, raw) in &maps {
        let up = id.to_uppercase();
        if !doc["fixtures"].get(id).map_or(false, |f| f.is_object()) { return fail(format!("NO FIXTURE {up}")); }
        if raw.is_null() { doc["fixtures"][id].as_object_mut().unwrap().shift_remove("map"); continue; }
        let Some(r) = raw.as_object() else { return fail(format!("FIXTURE {up}: map must be {{ x, y, trim?, aim?, target? }}")) };
        if let Some(k) = super::edit::VIEW_KEYS.into_iter().find(|k| r.get(*k).map_or(false, |v| !v.is_null() && !super::edit::view_ok(k, v))) {
            return fail(format!("FIXTURE {up}: {}", match k { "trim" => "TRIM IS 0..200 FT", "aim" => "AIM IS DEGREES", _ => "TARGET IS [X %, Y %, HEIGHT FT]" }));
        }
        let cur = doc["fixtures"][id]["map"].as_object().cloned().unwrap_or_default();
        let pick = |k: &str| -> Option<Value> { match r.get(k) { Some(v) if !v.is_null() => Some(v.clone()), _ => cur.get(k).filter(|v| !v.is_null()).cloned() } };
        let mut m = Map::new();
        for k in ["x", "y"] { if let Some(v) = pick(k) { m.insert(k.into(), v); } }
        for k in super::edit::VIEW_KEYS { if let Some(v) = pick(k) { m.insert(k.into(), v); } }
        for k in super::edit::VIEW_KEYS { if r.get(k).map_or(false, |v| v.is_null()) { m.shift_remove(k); } }
        doc["fixtures"][id]["map"] = Value::Object(m);
    }
    let loaded = load_show(doc);
    if let Some(e) = loaded.errors.first() { return fail(format!("REFUSED: {}", e.to_uppercase())); }
    commit_keep_undo(sh, &mut eng, before, loaded, "VIEWER MAP");
    let out: Map<String, Value> = maps.keys().map(|id| (id.clone(), sh.doc.lock().unwrap()["fixtures"][id].get("map").cloned().unwrap_or(Value::Null))).collect();
    json!({ "ok": true, "message": format!("VIEWER MAP: {} FIXTURES, {} LOOKS", eng.show.fixtures.len(), eng.show.looks.len()), "fixtures": out })
}

/// Swap a checked document in as a Setup step on the undo stack (Node `replaceDoc(..., { keepUndo: true })`).
fn commit_keep_undo(sh: &Shared, eng: &mut LookEngine, before: Value, loaded: ShowLoad, label: &str) {
    eng.undo.push(super::engine::UndoStep { doc: before, label: label.into(), setup: true });
    if eng.undo.len() > 50 { eng.undo.remove(0); }
    eng.redo.clear();
    swap_in(eng, loaded, &sh.doc, &sh.show_seq, &sh.warnings, &sh.files);
    let ids: Vec<String> = eng.runtime.spaces.keys().cloned().collect();
    for id in ids { let fx: Vec<String> = eng.show.fixtures.keys().cloned().collect(); eng.rt(&id).programmer.retain(|e| fx.contains(&e.f)); }
    eng.runtime.seq += 1;
}

/// Import a capture cue (or every cue) as looks. `apply` false: preview only.
fn capture_import(sh: &Shared, b: &Value) -> Value {
    let fail = |m: String| json!({ "ok": false, "message": m });
    let unit = match b["unit"].as_str() { None => super::levels::Unit::Pct, Some(u) => match super::levels::Unit::parse(u) { Some(u) => u, None => return fail("UNITS: 255, 100 OR PCT".into()) } };
    let cap = sh.capture.view(Some(b["id"].as_str().unwrap_or("")));
    if cap["ok"] != true { return fail("NO SUCH CAPTURE".into()); }
    let cue = b["cue"].as_u64().map(|n| n as usize);
    let space = b["space"].as_str().filter(|s| !s.is_empty());
    let mut eng = sh.engine.lock().unwrap();
    let before = sh.doc.lock().unwrap().clone();
    let plan = match super::capture_import::plan(&before, &cap["capture"], unit, cue, space) { Ok(p) => p, Err(e) => return fail(e) };
    if !crate::util::truthy(&b["apply"]) { return json!({ "ok": true, "applied": false, "preview": plan.preview }); }
    let mut doc = before.clone();
    for (id, lk) in &plan.looks { doc["looks"][id.as_str()] = lk.clone(); }
    let loaded = load_show(doc);
    if let Some(e) = loaded.errors.first() { return fail(format!("REFUSED: {}", e.to_uppercase())); }
    commit_keep_undo(sh, &mut eng, before, loaded, "CAPTURE IMPORT");
    let ids: Vec<&str> = plan.looks.iter().map(|l| l.0.as_str()).collect();
    json!({ "ok": true, "applied": true, "looks": ids, "preview": plan.preview, "message": format!("IMPORTED {} LOOKS: {}", ids.len(), ids.join(", ").to_uppercase()) })
}

fn native_patch_apply(sh: &Shared, b: &Value) -> Value {
    let fail = |m: &str| json!({ "ok": false, "message": m });
    if b["confirm"].is_null() || !crate::util::truthy(&b["confirm"]) {
        return json!({ "ok": false, "message": "CONFIRMATION REQUIRED", "problems": [{ "code": "confirmation-required", "message": "Apply needs confirm: true" }] });
    }
    let token = qlx_cli::util::js_str(&b["token"]).trim().to_string();
    if token.is_empty() || b["token"].is_null() { return fail("TOKEN REQUIRED"); }
    let session = if crate::util::truthy(&b["session"]) { qlx_cli::util::js_str(&b["session"]) } else { "setup".into() };
    let mut applied = super::native::apply(&sh.show_path, &token, &session);
    if applied["ok"] != true { return applied; }
    let next = match super::show::load_show_file(&sh.show_path) {
        Ok(n) => n,
        Err(e) => return json!({ "ok": false, "message": format!("APPLIED ON DISK BUT RELOAD FAILED: {}", e.to_uppercase()) }),
    };
    if let Some(e) = next.errors.first() { return json!({ "ok": false, "message": format!("APPLIED ON DISK BUT RELOAD REFUSED: {}", e.to_uppercase()) }); }
    let mut eng = sh.engine.lock().unwrap();
    let before = sh.doc.lock().unwrap().clone();
    commit_keep_undo(sh, &mut eng, before, next, "NATIVE PATCH APPLY");
    applied["message"] = json!(format!("NATIVE PATCH APPLY: {} FIXTURES, {} LOOKS", eng.show.fixtures.len(), eng.show.looks.len()));
    applied["showFile"] = json!(sh.show_path.display().to_string());
    applied.as_object_mut().map(|o| { o.remove("bin"); o.remove("available"); o.remove("showPath"); o.remove("exitCode"); });
    applied
}

#[derive(Clone)]
pub(crate) struct StoredImport { imp: super::import::Imported, name: String, at: f64, room: Option<(Option<Value>, usize, Vec<String>)> }

fn new_uuid() -> String {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).ok();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn js_slice(s: &str, n: usize) -> String { s.chars().take(n).collect() }

/// Import options from the review screen: replace only for a whole show; sections and spaces from what was read.
fn import_opts(imp: &super::import::Imported, b: &Value) -> super::import::MergeOpts {
    use super::import::{MergeOpts, SECTIONS};
    let mode = match b["mode"].as_str() {
        Some("replace") if imp.whole => "replace",
        Some("new") if !imp.whole && !imp.spaces.is_empty() => "new",
        Some("sync") => "sync",
        _ => "merge",
    };
    let sections: Vec<String> = match b["sections"].as_array() {
        Some(a) => a.iter().filter_map(|s| s.as_str()).filter(|s| SECTIONS.contains(s)).map(String::from).collect(),
        None => SECTIONS.iter().map(|s| s.to_string()).collect(),
    };
    let txt = |k: &str, n: usize| if crate::util::truthy(&b[k]) { js_slice(qlx_cli::util::js_str(&b[k]).trim(), n) } else { String::new() };
    MergeOpts { mode: mode.into(), sections, spaces: imp.spaces.clone(), show_name: txt("showName", 80), space_name: txt("spaceName", 60), conflict: "theirs".into() }
}

fn import_read(sh: &Shared, b: &Value) -> Value {
    use super::import::{detect, merge_show, read_import, review, FileIn, SECTIONS};
    let fail = |m: &str| json!({ "ok": false, "message": m });
    let dec = |v: &Value| crate::util::b64_decode(&if v.is_null() { String::new() } else { qlx_cli::util::js_str(v) });
    let many: Vec<FileIn> = b["files"].as_array().map(|a| a.iter().take(4).map(|f| FileIn { name: js_slice(&if crate::util::truthy(&f["name"]) { qlx_cli::util::js_str(&f["name"]) } else { "file".into() }, 200), buf: dec(&f["data"]) }).collect()).unwrap_or_default();
    let name = if !many.is_empty() { many.iter().map(|f| f.name.clone()).collect::<Vec<_>>().join(" + ") } else { js_slice(&if crate::util::truthy(&b["name"]) { qlx_cli::util::js_str(&b["name"]) } else { "file".into() }, 200) };
    let (first_name, buf) = if !many.is_empty() { (many[0].name.clone(), many[0].buf.clone()) } else { (name.clone(), dec(&b["data"])) };
    if buf.is_empty() || many.iter().any(|f| f.buf.is_empty()) { return fail("EMPTY FILE"); }
    if many.is_empty() && detect(&first_name, &buf).ok().flatten().as_deref() == Some("qlx") {
        return json!({ "ok": false, "use": "open", "message": "QLX SHOW FILE: USE OPEN SHOW" });
    }
    let cur = sh.doc.lock().unwrap().clone();
    let opts = if b["options"].is_object() { b["options"].clone() } else { json!({}) };
    let rest: Vec<FileIn> = many.iter().skip(1).map(|f| FileIn { name: f.name.clone(), buf: f.buf.clone() }).collect();
    let mut imp = match read_import(&first_name, &buf, &rest, &opts, &cur) { Ok(i) => i, Err(e) => return fail(&e.to_uppercase()) };
    let room = if sh.viewer_on { imp.asc.as_ref().map(|t| super::room::room_from_asc(t, imp.spaces.first().map(|s| s.as_str()).unwrap_or("space"), if imp.title.is_empty() { None } else { Some(imp.title.as_str()) })) } else { None };
    imp.asc = None;
    let id = new_uuid();
    {
        let mut g = sh.imports.lock().unwrap();
        let now = now_ms();
        g.retain(|(_, v)| now - v.at <= 30.0 * 60_000.0);
        while g.len() >= 5 { g.remove(0); }
        g.push((id.clone(), StoredImport { imp: imp.clone(), name: name.clone(), at: now, room: room.clone() }));
    }
    let room_json = match &room {
        Some((_, placed, notes)) => {
            let dir = viewer_pack_dir(sh);
            let replaces = match &dir { Some(d) => if d.join("room.json").exists() { json!("room") } else { json!("pack") }, None => Value::Null };
            json!({ "placed": placed, "notes": notes.iter().take(8).collect::<Vec<_>>(), "replaces": replaces })
        }
        None => Value::Null,
    };
    let mode = if imp.whole { "replace" } else { "merge" };
    let sections: Vec<&str> = SECTIONS.iter().copied().filter(|s| imp.show[*s].as_object().map_or(false, |m| !m.is_empty())).collect();
    let mo = super::import::MergeOpts { mode: mode.into(), sections: sections.iter().map(|s| s.to_string()).collect(), spaces: imp.spaces.clone(), ..Default::default() };
    json!({ "ok": true, "id": id, "name": name, "format": imp.format, "label": imp.label, "report": imp.report, "options": imp.options, "whole": imp.whole,
        "spaces": imp.spaces, "sections": sections, "mode": mode, "room": room_json, "review": review(&cur, &merge_show(&cur, &imp, &mo)) })
}

/// Node `replaceDoc` for a whole document: checked, refused whole on the first error. keep_undo leaves a Setup step.
fn replace_doc_keep(sh: &Shared, new_doc: Value, why: &str, keep_undo: bool) -> Value {
    if !keep_undo { return replace_doc(sh, new_doc, why); }
    let loaded = load_show(new_doc);
    if let Some(e) = loaded.errors.first() { return json!({ "ok": false, "message": format!("REFUSED: {}", e.to_uppercase()) }); }
    let mut eng = sh.engine.lock().unwrap();
    let before = sh.doc.lock().unwrap().clone();
    commit_keep_undo(sh, &mut eng, before, loaded, why);
    json!({ "ok": true, "message": format!("{why}: {} FIXTURES, {} LOOKS", eng.show.fixtures.len(), eng.show.looks.len()) })
}

fn import_apply(sh: &Shared, b: &Value) -> Value {
    let imp = sh.imports.lock().unwrap().iter().find(|(k, _)| b["id"].as_str() == Some(k.as_str())).map(|(_, v)| v.clone());
    let Some(st) = imp else { return json!({ "ok": false, "message": "IMPORT EXPIRED: READ THE FILE AGAIN" }) };
    let o = import_opts(&st.imp, b);
    if o.mode == "new" && o.space_name.is_empty() { return json!({ "ok": false, "message": "NAME THE SPACE FIRST (FOR EXAMPLE STUDIO, CHAPEL, STAGE)" }); }
    let cur = sh.doc.lock().unwrap().clone();
    let kept = sh.files.snapshot(&cur, &format!("before import {}", st.name), false, None);
    let merged = super::import::merge_show(&cur, &st.imp, &o);
    let keep = o.mode == "merge" || o.mode == "sync";
    let mut r = replace_doc_keep(sh, merged, &format!("IMPORTED {}", st.imp.label.to_uppercase()), keep);
    if r["ok"] != true { return r; }
    if o.mode == "replace" || o.mode == "new" { sh.files.forget_saved_as(); }
    sh.imports.lock().unwrap().retain(|(k, _)| b["id"].as_str() != Some(k.as_str()));
    r["kept"] = json!(kept);
    r["viewer"] = Value::Null;
    if let Some((Some(spec), _, _)) = &st.room {
        if b["room"] != json!(false) { r["viewer"] = save_pack(sh, spec); }
    }
    r
}

/// Node `writePack`: room.json, rig.json, model.glb into `dir`; the files they replace go to `dir/.prev/`.
fn write_pack(dir: &Path, room: &Value, rig: &Value, glb: &[u8]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let old: Vec<&str> = ["room.json", "rig.json", "model.glb"].into_iter().filter(|f| dir.join(f).exists()).collect();
    if !old.is_empty() {
        let prev = dir.join(".prev");
        let _ = std::fs::remove_dir_all(&prev);
        std::fs::create_dir_all(&prev).map_err(|e| e.to_string())?;
        for f in &old { std::fs::copy(dir.join(f), prev.join(f)).map_err(|e| e.to_string())?; }
    }
    super::files::write_json_atomic(&dir.join("room.json"), room)?;
    super::files::write_json_atomic(&dir.join("rig.json"), rig)?;
    let tmp = dir.join(format!("model.glb.{}.tmp", std::process::id()));
    std::fs::write(&tmp, glb).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join("model.glb")).map_err(|e| e.to_string())
}

/// Node `savePack`: a pack from a room spec (with the live show's plan positions), written where the viewer reads it.
fn save_pack(sh: &Shared, spec: &Value) -> Value {
    let cur = sh.doc.lock().unwrap().clone();
    let p = match super::room::room_pack(spec, Some(&cur)) {
        Ok(p) => p,
        Err(problems) => return json!({ "ok": false, "message": format!("ROOM: {}", problems.iter().take(3).cloned().collect::<Vec<_>>().join("; ").to_uppercase()), "problems": problems }),
    };
    if !p.problems.is_empty() {
        return json!({ "ok": false, "message": format!("ROOM: {}", p.problems.iter().take(3).cloned().collect::<Vec<_>>().join("; ").to_uppercase()), "problems": p.problems });
    }
    let dir = room_dir(sh, viewer_pack_dir(sh).as_deref());
    if let Err(e) = write_pack(&dir, spec, &p.rig, &p.glb) { return json!({ "ok": false, "message": format!("ROOM: {}", e.to_uppercase()) }); }
    sh.hub.broadcast_all(&json!({ "type": "viewer", "pack": super::viewer::pack_info(&dir) }));
    json!({ "ok": true, "fixtures": p.rig["fixtures"].as_object().map_or(0, |m| m.len()), "notes": p.notes })
}

fn read_room(dir: &Path) -> Value {
    std::fs::read_to_string(dir.join("room.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(Value::Null)
}

fn show_universes(sh: &Shared) -> Vec<u16> {
    let e = sh.engine.lock().unwrap();
    let mut v: Vec<u16> = e.show.spaces.values().flat_map(|s| s.universes.keys().copied()).collect();
    v.sort();
    v.dedup();
    v
}

fn levels_message(engine: &Arc<Mutex<LookEngine>>, sub: &LevelSub, show_seq: u64) -> Value {
    let eng = engine.lock().unwrap();
    let now = eng.now();
    let spaces: Vec<&String> = sub.spaces.iter().filter(|s| eng.show.spaces.contains_key(*s)).collect();
    if sub.programmer {
        let mut out = Map::new();
        for id in spaces {
            // An Edit readout, not the live DMX: untouched fields come from the base and overlays.
            let sp_ = &eng.show.spaces[id];
            let mut rt = eng.runtime.spaces.get(id).cloned().unwrap_or_default();
            rt.manual.clear();
            rt.safe = false;
            rt.gm = None;
            rt.blackout = false;
            let opts = ResolveOpts { preview: true, bus: false, ..ResolveOpts::default() };
            let values = super::resolve::resolve_space(&eng.show, sp_, &rt, now, &opts);
            out.insert(id.clone(), fix_values_json(&values));
        }
        return json!({ "type": "programmerLevels", "seq": show_seq, "spaces": out });
    }
    let names: Vec<String> = spaces.iter().map(|s| (*s).clone()).collect();
    let out = levels_spaces(&eng, &names, sub.stage);
    json!({ "type": "levels", "stage": sub.stage, "spaces": out })
}

/// Swatches (`{i, c}`) per space, as the panel draws them. `stage` previews what the stage view shows.
pub(super) fn levels_spaces(eng: &LookEngine, spaces: &[String], stage: bool) -> Value {
    let now = eng.now();
    let opts = ResolveOpts { preview: stage, ..ResolveOpts::default() };
    let mut resolved = super::resolve::resolve(&eng.show, &eng.runtime, now, &opts);
    // A playing recording is raw DMX, not parameters: the swatches read it back through the patch.
    let playing = |id: &String| eng.runtime.spaces.get(id).is_some_and(|rt| rt.play.is_some() && !rt.blackout && !rt.safe && !(stage && !rt.programmer.is_empty()));
    if spaces.iter().any(|s| eng.show.spaces.contains_key(s) && playing(s)) {
        let frames = eng.frames();
        for id in spaces.iter().filter(|s| eng.show.spaces.contains_key(*s) && playing(s)) {
            let (Some(fr), Some(st)) = (frames.get(id), resolved.get_mut(id)) else { continue };
            for fid in &eng.show.spaces[id].fixtures {
                let f = &eng.show.fixtures[fid];
                let Some(data) = fr.get(&f.universe) else { continue };
                if f.mode.bicolour.is_some() { continue; }
                st.insert(fid.clone(), super::capture_import::frame_state(&f.mode, data, f.address).unwrap_or_default());
            }
        }
    }
    let mut out = Map::new();
    for id in spaces.iter().filter(|s| eng.show.spaces.contains_key(*s)) {
        out.insert(id.clone(), super::swatch::space_swatches(&eng.show.spaces[id].fixtures, resolved.get(id)));
    }
    Value::Object(out)
}

fn fix_values_json(space: &super::resolve::SpaceState) -> Value {
    let mut o = Map::new();
    for (f, vals) in space {
        let mut m = Map::new();
        for (p, v) in vals {
            if p == "_cm" {
                if let Some(cm) = super::resolve::cm_from_tag(*v) {
                    m.insert("_cm".into(), json!(cm));
                }
            } else {
                m.insert(p.clone(), json!(v));
            }
        }
        o.insert(f.clone(), Value::Object(m));
    }
    Value::Object(o)
}

fn header_value<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
    for line in raw.lines().skip(1) {
        if line.is_empty() || line == "\r" {
            break;
        }
        let line = line.trim_end_matches('\r');
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case(name) {
                return Some(v.trim());
            }
        }
    }
    None
}

/// Was this request made by a page from somewhere else? Sec-Fetch-Site says so where the browser sends it: over https
/// and on localhost. Over plain http to another machine it doesn't, so there the page's own address (Origin, or Referer
/// on a plain GET) must be the one it called. Companion, curl and the peer send none of these and pass.
fn cross_site(raw: &str) -> bool {
    if let Some(site) = header_value(raw, "sec-fetch-site") { return site != "same-origin" && site != "none"; }
    let Some(from) = header_value(raw, "origin").or_else(|| header_value(raw, "referer")).filter(|v| !v.is_empty()) else { return false };
    let bare = |h: &str| { let h = h.trim().to_ascii_lowercase(); h.strip_suffix(":80").or_else(|| h.strip_suffix(":443")).unwrap_or(&h).to_string() };
    let from = from.split_once("://").map_or("", |(_, r)| r.split(['/', '?', '#']).next().unwrap_or(""));
    // A proxy may call by an inner name: the public one is in x-forwarded-host. If it says nothing, there is nothing to compare.
    let public = header_value(raw, "x-forwarded-host").and_then(|h| h.split(',').next());
    let proxied = ["x-forwarded-for", "forwarded", "x-real-ip"].iter().any(|h| header_value(raw, h).is_some());
    if proxied && public.is_none() { return false; }
    // `proxy_set_header Host $host` drops the port the page was opened on: a name with no port is compared as a name.
    let name = |h: &str| h.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map_or(h.to_string(), |(n, _)| n.to_string());
    let from = bare(from);
    ![header_value(raw, "host"), public].into_iter().flatten().map(bare).any(|h| h == from || (name(&h) == h && h == name(&from)))
}

fn parse_http(raw: &str) -> Result<(String, String, Value), String> {
    let mut lines = raw.split("\r\n");
    let req = lines.next().ok_or("empty request")?;
    let mut parts = req.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    for line in lines.by_ref() {
        if line.is_empty() {
            break;
        }
        if let Some(v) = line
            .split_once(':')
            .filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .map(|(_, v)| v.trim().parse().unwrap_or(0))
        {
            content_length = v;
        }
    }
    let body_str = {
        // body follows blank line
        if let Some(idx) = raw.find("\r\n\r\n") {
            let b = &raw[idx + 4..];
            if content_length > 0 {
                b.chars().take(content_length).collect::<String>()
            } else {
                b.to_string()
            }
        } else {
            String::new()
        }
    };
    let body = if body_str.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(&body_str).unwrap_or(Value::Object(Map::new()))
    };
    Ok((method, path, body))
}

fn write_response(stream: &mut TcpStream, status: u16, body: &Value) -> Result<(), String> {
    let text = serde_json::to_string(body).unwrap_or_else(|_| "{}".into());
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
    stream.write_all(resp.as_bytes()).map_err(|e| e.to_string())
}

fn query_map(path: &str) -> (String, HashMap<String, String>) {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let mut map = HashMap::new();
    for pair in q.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(
            urlencoding_decode(k),
            urlencoding_decode(v),
        );
    }
    (p.to_string(), map)
}

fn urlencoding_decode(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: Option<&u8>| c.and_then(|c| (*c as char).to_digit(16)).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i], hex(b.get(i + 1)), hex(b.get(i + 2))) {
            (b'%', Some(h), Some(l)) => { out.push(h << 4 | l); i += 3; continue; }
            (b'+', ..) => out.push(b' '),
            (c, ..) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn header_text(raw: &str, name: &str, max: usize) -> Option<String> {
    let v = header_value(raw, name).filter(|s| !s.is_empty())?;
    let s = decode_component(v);
    let s: String = s.chars().filter(|c| !matches!(*c as u32, 0..=31 | 127)).collect();
    Some(s.trim().chars().take(max).collect::<String>()).filter(|s| !s.is_empty())
}

/// JavaScript's `decodeURIComponent`, or the text as it came when it is not valid.
fn decode_component(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            match s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) { Some(x) => { out.push(x); i += 3; continue; } None => return s.to_string() }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// The least role a request needs, or `None` when it needs no account check here: auth itself, the pair, kiosks
/// (their own keys), the parser, and the command routes (each command is checked as it runs, in `exec_one`).
/// Reading is open to every role. Anything else that changes or fires needs Operator, show files need Programmer;
/// SETUP routes also check the Setup session themselves.
fn role_needed(method: &str, path: &str) -> Option<Role> {
    let exempt = ["/api/auth/", "/api/setup/", "/api/peer/", "/api/k/", "/api/parse", "/api/print", "/api/sacn/watch", "/api/cmd", "/api/command", "/api/about/check"];
    if exempt.iter().any(|e| path.starts_with(e)) { return None; }
    if method == "GET" || method == "HEAD" {
        return matches!(path, "/api/deck/press" | "/api/deck/dial").then_some(Role::Operator); // these fire
    }
    Some(if path.starts_with("/api/show/") { Role::Programmer } else { Role::Operator })
}

fn dispatch(sh: &Shared, method: &str, path_full: &str, mut body: Value, ctx: &ReqCtx) -> (u16, Value) {
    let path_only = path_full.split('?').next().unwrap_or("");
    if method == "GET" && path_only == "/api/demo" { return (200, json!({ "ok": true, "demo": sh.demo })); } // demo.js asks every server
    if sh.demo {
        if !super::demo_mode::allowed(method, path_only) { return (403, json!({ "ok": false, "message": "NOT IN THE DEMO" })); }
        if method == "POST" && path_only == "/api/demo/reset" { super::demo_mode::request_reset(); return (200, json!({ "ok": true, "message": "RESETTING" })); }
        if super::demo_mode::changes(method, path_only) { super::demo_mode::touched(); }
    }
    let (role, user) = sh.access.who(ctx.setup.as_deref(), &ctx.addr, ctx.forwarded, method != "GET");
    let mut ctx = ctx.clone();
    ctx.role = Some(role);
    ctx.user = user.clone();
    // The log names the person: their account, not whatever the panel typed.
    if let Some(u) = &user {
        ctx.operator = Some(u.clone());
        if body.is_object() { body["by"] = json!(u); }
    }
    let ctx = &ctx;
    let need = role_needed(method, path_only);
    if let Some(n) = need.filter(|n| role < *n) {
        let m = if role == Role::View { "READ ONLY: SIGN IN TO CHANGE THINGS".to_string() } else { format!("NEEDS {}", n.name().to_uppercase()) };
        // A deck press that is refused for its role looks like "the keys light but do nothing" (Companion can't sign in and
        // its state poll is a read), so the log says who was refused and why.
        if matches!(path_only, "/api/deck/press" | "/api/deck/dial") {
            let from = ctx.addr.trim_start_matches("::ffff:");
            let by = format!("deck{}", if from.is_empty() { String::new() } else { format!(" {from}") });
            let what = if path_only.ends_with("dial") { "DIAL" } else { "PRESS" };
            sh.engine.lock().unwrap().log_fail(&format!("DECK {what} {}", path_full.split_once('?').map_or("", |x| x.1).chars().take(80).collect::<String>()), &by, &format!("{m} ({} ROLE, NOT TRUSTED OR NOT SIGNED IN)", role.name().to_uppercase()));
        }
        return (403, json!({ "ok": false, "message": m, "role": role.name() }));
    }
    let who = json!({ "ip": Some(ctx.addr.trim_start_matches("::ffff:")).filter(|s| !s.is_empty()), "operator": ctx.operator, "device": ctx.device, "mode": ctx.mode, "setup": sh.access.is_setup(ctx.setup.as_deref(), false), "role": role.name() });
    super::engine::WHO.with(|w| *w.borrow_mut() = (!sh.demo).then_some(who));
    let checked = !(path_only.starts_with("/api/peer/") || path_only.starts_with("/api/k/") || path_only.starts_with("/api/auth/"));
    super::accounts::ROLE.with(|r| r.set(checked.then_some(role)));
    let (status, json) = route(sh, method, path_full, body, ctx);
    super::accounts::ROLE.with(|r| r.set(None));
    super::engine::WHO.with(|w| *w.borrow_mut() = None);
    // a Setup-gated route that finds Setup locked answers 403, like Node
    if status == 200 && json.get("setup") == Some(&Value::Bool(false)) && json.get("ok") == Some(&Value::Bool(false)) {
        return (403, json);
    }
    (status, json)
}

fn route(sh: &Shared, method: &str, path_full: &str, body: Value, ctx: &ReqCtx) -> (u16, Value) {
    let Shared { engine, doc, show_seq, warnings, show_path, started, port, .. } = sh;
    let (started, port) = (*started, *port);
    let show_path = show_path.as_path();
    let is_setup = |touch: bool| sh.access.is_setup(ctx.setup.as_deref(), touch);
    let (path, q) = query_map(path_full);
    if let Some(rest) = path.strip_prefix("/api/k/") {
        let (id, fire) = match rest.strip_suffix("/fire") { Some(i) => (i, true), None => (rest, false) };
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') { return kiosk_call(sh, method, id, fire, &q, &body, ctx); }
    }
    let key = format!("{method} {path}");
    match key.as_str() {
        "GET /api/look" => (200, api_look(sh)),
        "GET /api/show" => (200, doc.lock().unwrap().clone()),
        "GET /api/state" => {
            let out = out_info(sh); // before the engine lock: out_info locks the engine too
            let eng = engine.lock().unwrap();
            let mut saved = sh.files.save_info();
            { let a = sh.auto_loc.lock().unwrap(); if !a.is_null() { saved["autoTo"] = a.clone(); } }
            (200, super::summary::runtime_state(&eng, *show_seq.lock().unwrap(), &saved, &out))
        }
        // ---- the show on disk ----
        "GET /api/show/saved" => {
            let f = &sh.files;
            let mut o = json!({ "ok": true, "file": f.show_path.display().to_string(), "library": f.lib().display().to_string(),
                "autosave": autosave_info(sh) });
            for (k, v) in f.save_info().as_object().unwrap() { o[k] = v.clone(); }
            (200, o)
        }
        "GET /api/show/history" => {
            let f = &sh.files;
            let d = doc.lock().unwrap().clone();
            (200, json!({ "ok": true, "dir": abs(&f.hist()), "showFile": abs(&f.show_path), "library": f.lib().display().to_string(),
                "current": { "show": d.get("name").cloned().unwrap_or(Value::Null), "savedAs": f.saved_as() }, "items": f.list_history(&d) }))
        }
        "GET /api/show/library" => {
            let f = &sh.files;
            let mut o = json!({ "ok": true, "dir": f.lib().display().to_string(), "sep": std::path::MAIN_SEPARATOR.to_string(), "remote": remote_info(sh),
                "autosave": autosave_info(sh),
                "items": f.list_library(), "savedAs": f.saved_as(), "local": ctx.local });
            if ctx.local {
                o["home"] = json!(std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok());
                o["localFolder"] = json!(sh.locations.local_folder());
            }
            (200, o)
        }
        "POST /api/show/save" => (200, sh.files.save_show_to(doc, sh.files.saved_as().as_deref(), "saved")),
        // The desktop shell or a browser wrote a copy on the person's computer: remember where (full path when known).
        "POST /api/show/copied" => {
            let place = body["where"].as_str().unwrap_or("THIS COMPUTER").chars().take(40).collect::<String>().to_uppercase();
            let path: String = body["path"].as_str().unwrap_or("").chars().take(500).collect();
            sh.files.note_copy(&place, &path);
            (200, json!({ "ok": true, "saved": sh.files.save_info() }))
        }
        "POST /api/show/saveas" => {
            let name: String = body["name"].as_str().unwrap_or("").trim().chars().take(64).collect();
            let slug = super::files::lib_slug(&name);
            if slug.is_empty() {
                return (200, json!({ "ok": false, "message": "NAME REQUIRED" }));
            }
            if sh.files.lib_file(&name).map_or(false, |p| sh.files.is_live(&p)) { return (200, json!({ "ok": false, "message": "THAT IS THE LIVE SHOW FILE" })); }
            let exists = sh.files.lib_file(&name).map_or(false, |p| p.exists());
            if exists && body["overwrite"].as_bool() != Some(true) && Some(&slug) != sh.files.saved_as().as_ref() {
                return (200, json!({ "ok": false, "exists": true, "message": format!("{} EXISTS IN THE SHOWS FOLDER", slug.to_uppercase()) }));
            }
            (200, sh.files.save_show_to(doc, Some(&slug), &format!("saved as {name}")))
        }
        "POST /api/show/saveto" => {
            if !ctx.local {
                return (200, json!({ "ok": false, "message": "FOLDER: ONLY IN A BROWSER ON THE QLX MACHINE" }));
            }
            let slug = super::files::lib_slug(body["name"].as_str().unwrap_or(""));
            let dir = body["dir"].as_str().unwrap_or("").trim().to_string();
            if slug.is_empty() { return (200, json!({ "ok": false, "message": "NAME REQUIRED" })); }
            if dir.is_empty() || !Path::new(&dir).is_absolute() { return (200, json!({ "ok": false, "message": "FULL FOLDER PATH REQUIRED" })); }
            let file = Path::new(&dir).join(format!("{slug}.qlx.json"));
            if abs(&file) == abs(show_path) { return (200, json!({ "ok": false, "message": "THAT IS THE LIVE SHOW FILE" })); }
            if file.exists() && body["overwrite"].as_bool() != Some(true) {
                return (200, json!({ "ok": false, "exists": true, "file": file.display().to_string(), "message": format!("{}.QLX.JSON IS ALREADY THERE", slug.to_uppercase()) }));
            }
            let d = doc.lock().unwrap().clone(); // the folder can be a slow one: edits don't wait for it
            match write_json_atomic(&file, &d) {
                Ok(()) => { sh.files.note_copy("THIS MACHINE", &file.display().to_string()); (200, json!({ "ok": true, "file": file.display().to_string(), "message": format!("SAVED A COPY: {}", file.display()), "saved": sh.files.save_info() })) }
                Err(e) => (200, json!({ "ok": false, "message": format!("NOT SAVED: {e}") })),
            }
        }
        // ---- remote locations (locations.rs). SAVE needs no PIN (as SAVE AS); OPEN and sign-in need Setup.
        "GET /api/locations" => (200, json!({ "ok": true, "items": sh.locations.list(), "problems": sh.locations.problems() })),
        "GET /api/locations/files" => {
            let loc = q.get("loc").cloned().unwrap_or_default();
            match sh.locations.files(&loc) {
                Ok(items) => (200, json!({ "ok": true, "loc": q.get("loc"), "items": items })),
                Err(e) => (200, loc_err(&e)),
            }
        }
        "POST /api/locations/save" => {
            let d = doc.lock().unwrap().clone();
            let name = if body["name"].is_null() { String::new() } else { qlx_cli::util::js_str(&body["name"]) };
            match sh.locations.save(&jss(&body["loc"]), &name, &d, body["replace"] == json!(true)) {
                Ok(r) => {
                    let mut o = json!({ "ok": true, "message": format!("SAVED TO {}", r["label"].as_str().unwrap_or("")) });
                    for (k, v) in r.as_object().unwrap() { o[k] = v.clone(); }
                    let place = r["label"].as_str().unwrap_or("LOCATION").to_uppercase();
                    let sep = if r["where"].as_str().unwrap_or("").contains('\\') { "\\" } else { "/" };
                    let path = format!("{}{sep}{}", r["where"].as_str().unwrap_or("").trim_end_matches(['/', '\\']), r["file"].as_str().unwrap_or(&name));
                    sh.files.note_copy(&place, &path);
                    o["saved"] = sh.files.save_info();
                    (200, o)
                }
                Err(e) => (200, loc_err(&e)),
            }
        }
        "POST /api/locations/open" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let file = jss(&body["file"]);
            match sh.locations.open(&jss(&body["loc"]), &file) {
                Ok(d) => {
                    let kept = sh.files.snapshot(&doc.lock().unwrap().clone(), &format!("before open {file}"), false, None);
                    let what = file.strip_suffix(".qlx.json").unwrap_or(&file).to_uppercase();
                    let mut r = replace_doc(sh, d, &format!("OPENED {what}"));
                    if r["ok"] == true { sh.files.mark_saved(None); r["kept"] = json!(kept); }
                    (200, r)
                }
                Err(e) => (200, loc_err(&e)),
            }
        }
        "POST /api/locations/connect" | "POST /api/locations/finish" | "POST /api/locations/disconnect" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let loc = jss(&body["loc"]);
            let r = match path.as_str() {
                "/api/locations/connect" => sh.locations.connect(&loc),
                "/api/locations/finish" => sh.locations.finish(&loc, &body["code"]),
                _ => sh.locations.disconnect(&loc),
            };
            match r { Ok(a) => (200, json!({ "ok": true, "auth": a })), Err(e) => (200, loc_err(&e)) }
        }
        // Config (locations.json): Setup PIN. Secrets are never sent back; a blank secret on EDIT keeps the saved one.
        "GET /api/locations/config" => {
            if !is_setup(false) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            match sh.locations.config_view_shown() {
                Ok(v) => { let mut o = json!({ "ok": true }); for (k, x) in v.as_object().unwrap() { o[k] = x.clone(); } (200, o) }
                Err(e) => (200, json!({ "ok": false, "message": e.message })),
            }
        }
        "POST /api/locations/config" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let op = body["op"].as_str().unwrap_or("").to_string();
            match sh.locations.edit_config(&body) {
                Ok(mut r) => {
                    let up = |v: &Value| v.as_str().unwrap_or("").to_uppercase();
                    let what = match op.as_str() {
                        "add" => "ADDED".to_string(), "edit" => "SAVED".to_string(), "remove" => "REMOVED".to_string(),
                        "detect" => (if crate::util::truthy(&body["detect"]) { "SYNC FOLDERS SHOWN" } else { "SYNC FOLDERS HIDDEN" }).to_string(),
                        "syncFolder" => format!("SYNC SUBFOLDER {}", up(&r["syncFolder"])),
                        "localFolder" => if r["localFolder"].is_null() { "LOCAL FOLDER \u{b7} DOCUMENTS".to_string() } else { format!("LOCAL FOLDER {}", r["localFolder"].as_str().unwrap_or("")) },
                        "autosave" => match r["autosave"].as_str() {
                            Some(a) => format!("AUTOSAVE ALSO TO {}", sh.locations.get(a).map(|x| x.label.to_uppercase()).unwrap_or_else(|| a.to_uppercase())),
                            None => "AUTOSAVE \u{b7} SHOW FILE ONLY".to_string(),
                        },
                        _ => String::new(),
                    };
                    if op == "autosave" { *sh.auto_loc.lock().unwrap() = Value::Null; if r["autosave"].is_string() { autosave_now(sh); } }
                    r["message"] = match r["id"].as_str() { Some(i) => json!(format!("{what} {}", i.to_uppercase())), None => json!(what) };
                    r["problems"] = json!(sh.locations.problems());
                    (200, r)
                }
                Err(e) => (200, loc_err(&e)),
            }
        }
        "POST /api/locations/test" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let id = if body["id"].is_null() { None } else { Some(qlx_cli::util::js_str(&body["id"]).to_lowercase()) };
            match sh.locations.test(&body["loc"], id.as_deref()) { Ok(r) => (200, r), Err(e) => (200, loc_err(&e)) }
        }
        "POST /api/locations/reload" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            sh.locations.load();
            (200, json!({ "ok": true, "problems": sh.locations.problems() }))
        }
        "GET /api/show/export" => {
            let d = doc.lock().unwrap();
            let slug = q.get("name").map(|n| super::files::lib_slug(n)).filter(|s| !s.is_empty());
            let name = match slug {
                Some(s) => format!("{s}.qlx.json"),
                None => {
                    let n = super::files::lib_slug(d.get("name").and_then(|v| v.as_str()).unwrap_or("show"));
                    format!("{}-{}.qlx.json", if n.is_empty() { "show".into() } else { n }, stamp_utc())
                }
            };
            (200, json!({ "download": { "name": name, "body": serde_json::to_string_pretty(&*d).unwrap_or_default() } }))
        }
        "GET /api/show/copy" => match sh.files.hist_file(q.get("file").map(|s| s.as_str()).unwrap_or("")) {
            Some(f) => (200, json!({ "download": { "name": f, "body": std::fs::read_to_string(sh.files.hist().join(&f)).unwrap_or_default() } })),
            None => (200, json!({ "ok": false, "message": "NO SUCH COPY" })),
        },
        "GET /api/backup" => (200, backup_view(sh)),
        "POST /api/backup" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            let cur = sh.backup_cfg.lock().unwrap().clone();
            let cfg = match super::backup::edit(&cur, body.get("set").unwrap_or(&Value::Null)) { Err(p) => return (200, json!({ "ok": false, "message": p[0], "problems": p })), Ok(c) => c };
            if let Err(e) = write_json_atomic(&sh.backup_file, &cfg) { return (200, json!({ "ok": false, "message": format!("NOT SAVED: {e}") })); }
            *sh.backup_cfg.lock().unwrap() = cfg;
            let mut v = backup_view(sh);
            v["message"] = json!("BACKUP SETTINGS SAVED");
            (200, v)
        }
        "POST /api/backup/now" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            let r = run_backup(sh, "manual", true);
            let mut v = backup_view(sh);
            v["ok"] = r["ok"].clone();
            v["message"] = r["message"].clone();
            (200, v)
        }
        "GET /api/backup/file" => match q.get("file").and_then(|f| super::backup::read(&backup_dir(sh), f).map(|_| f.clone())) {
            Some(f) => (200, json!({ "download": { "name": f, "body": std::fs::read_to_string(backup_dir(sh).join(&f)).unwrap_or_default() } })),
            None => (200, json!({ "ok": false, "message": "NO SUCH BACKUP" })),
        },
        "POST /api/backup/restore" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let f = body["file"].as_str().unwrap_or("");
            let Some(copy) = super::backup::read(&backup_dir(sh), f) else { return (200, json!({ "ok": false, "message": "NO SUCH BACKUP, OR IT CAN'T BE READ" })) };
            let kept = sh.files.snapshot(&doc.lock().unwrap().clone(), "before backup restore", false, None);
            let mut r = replace_doc(sh, copy, "RESTORED FROM BACKUP");
            if r["ok"] == true { sh.files.forget_saved_as(); r["kept"] = json!(kept); }
            (200, r)
        }
        "POST /api/show/restore" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let Some(f) = sh.files.hist_file(body["file"].as_str().unwrap_or("")) else { return (200, json!({ "ok": false, "message": "NO SUCH COPY" })) };
            let Some(copy) = sh.files.read_history_file(&f) else { return (200, json!({ "ok": false, "message": "THAT COPY CAN'T BE READ" })) };
            let kept = sh.files.snapshot(&doc.lock().unwrap().clone(), "before restore", false, None);
            let r = replace_doc(sh, copy, "RESTORED");
            if r["ok"] == true {
                sh.files.forget_saved_as();
                let mut r = r;
                r["kept"] = json!(kept);
                return (200, r);
            }
            (200, r)
        }
        "POST /api/show/open/read" => {
            if !first_start(sh) && !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let (name, text, lib) = if !body["loc"].is_null() {
                let loc = jss(&body["loc"]);
                let file = jss(&body["file"]);
                match sh.locations.read(&loc, &file) {
                    Ok(b) => (file, b, None),
                    Err(e) => return (200, loc_err(&e)),
                }
            } else if let Some(file) = body["file"].as_str() {
                match sh.files.lib_pick(file) {
                    Some((p, lib)) => (file.to_string(), std::fs::read(&p).unwrap_or_default(), lib),
                    _ => return (200, json!({ "ok": false, "message": "NO SUCH SHOW IN THE SHOWS FOLDER" })),
                }
            } else {
                (body["name"].as_str().unwrap_or("file").chars().take(200).collect(), crate::util::b64_decode(body["data"].as_str().unwrap_or("")), None)
            };
            if text.is_empty() { return (200, json!({ "ok": false, "message": "EMPTY FILE" })); }
            let Ok(d) = serde_json::from_slice::<Value>(&text) else {
                return (200, json!({ "ok": false, "use": "import", "format": null, "message": "NOT A QLX SHOW FILE (.QLX.JSON): USE IMPORT FOR CONSOLE EXPORTS" }));
            };
            let loaded = super::show::load_show(d.clone());
            if !loaded.errors.is_empty() {
                return (200, json!({ "ok": false, "errors": loaded.errors.iter().take(20).collect::<Vec<_>>(),
                    "message": format!("SHOW FILE HAS ERRORS ({}): {}", loaded.errors.len(), loaded.errors[0].to_uppercase()) }));
            }
            let id = format!("{:032x}", (now_ms() as u128) ^ ((std::process::id() as u128) << 64) ^ (sh.opens.lock().unwrap().len() as u128));
            {
                let mut o = sh.opens.lock().unwrap();
                let now = now_ms();
                o.retain(|e| now - e.3 <= 30.0 * 60_000.0);
                while o.len() >= 3 { o.remove(0); }
                o.push((id.clone(), name.clone(), d.clone(), now, lib));
            }
            let n = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_object()).map_or(0, |o| o.keys().filter(|k| !k.starts_with('_')).count());
            let cur = doc.lock().unwrap().clone();
            (200, json!({ "ok": true, "id": id, "name": name,
                "show": { "name": d.get("name").and_then(|v| v.as_str()).unwrap_or(""), "showKind": d.get("showKind").cloned().unwrap_or(Value::Null),
                    "spaces": n(&d, "spaces"), "fixtures": n(&d, "fixtures"), "looks": n(&d, "looks"), "presets": n(&d, "presets") },
                "current": { "name": cur.get("name").and_then(|v| v.as_str()).unwrap_or(""), "fixtures": n(&cur, "fixtures"), "looks": n(&cur, "looks") },
                "warnings": loaded.warnings.iter().take(20).collect::<Vec<_>>(), "warningCount": loaded.warnings.len(), "file": show_path.display().to_string() }))
        }
        "POST /api/show/open" => {
            if !first_start(sh) && !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let id = body["id"].as_str().unwrap_or("");
            let taken = {
                let mut o = sh.opens.lock().unwrap();
                o.iter().position(|e| e.0 == id).map(|i| o.remove(i))
            };
            let Some((_, name, d, _, lib)) = taken else { return (200, json!({ "ok": false, "message": "OPEN EXPIRED: PICK THE FILE AGAIN" })) };
            let kept = sh.files.snapshot(&doc.lock().unwrap().clone(), &format!("before open {name}"), false, None);
            let label = d.get("name").and_then(|v| v.as_str()).unwrap_or(&name).to_uppercase();
            let mut r = replace_doc(sh, d, &format!("OPENED {label}"));
            if r["ok"] != true { return (200, r); }
            // The file on disk is now the opened show: nothing pending. From the shows folder SAVE writes back there.
            sh.files.mark_saved(lib);
            r["kept"] = json!(kept);
            r["file"] = json!(show_path.display().to_string());
            for (k, v) in sh.files.save_info().as_object().unwrap() { r[k] = v.clone(); }
            (200, r)
        }
        "GET /api/setup/whoami" => (200, sh.access.whoami(ctx.setup.as_deref())),
        "POST /api/setup/unlock" => {
            // with accounts, the shared PIN opens SETUP only from a trusted network: anyone else signs in as themselves
            if sh.access.has_users() && !sh.access.trusted(&ctx.addr, ctx.forwarded) {
                return (200, json!({ "ok": false, "message": "SIGN IN WITH YOUR ACCOUNT" }));
            }
            let r = sh.access.unlock(&body["pin"], &ctx.addr);
            if r["override"] == true { log_setup(sh, "SETUP UNLOCKED WITH THE OVERRIDE PIN"); }
            (200, r)
        }
        // Admin only: a PIN session is an Admin one, so whoever chooses a PIN can make one.
        "POST /api/setup/override" => {
            if !matches!(sh.access.session(ctx.setup.as_deref(), true), Some((Role::Admin, _))) {
                return (403, json!({ "ok": false, "setup": false, "message": "UNLOCK SETUP AS ADMIN" }));
            }
            let Some(pin) = body["pin"].as_str() else { return (200, json!({ "ok": false, "message": "NO PIN GIVEN" })) };
            let r = sh.access.set_override(pin);
            if r["ok"] == true { log_setup(sh, r["message"].as_str().unwrap_or("OVERRIDE PIN CHANGED")); }
            (200, r)
        }
        k if k.starts_with("GET /api/auth/") || k.starts_with("POST /api/auth/") => auth_route(sh, method, &path, &body, ctx),
        "POST /api/setup/pin" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            (200, sh.access.pin_change(body["old"].as_str().unwrap_or(""), body["new"].as_str().unwrap_or("")))
        }
        "POST /api/setup/lock" => (200, sh.access.lock(ctx.setup.as_deref())),
        "GET /api/settings" => (200, json!({ "ok": true, "settings": sh.settings.lock().unwrap().clone(), "defs": super::settings::definitions() })),
        "POST /api/settings" => {
            if !is_setup(true) {
                return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" }));
            }
            let cur = sh.settings.lock().unwrap().clone();
            match super::settings::edit(&cur, body.get("set")) {
                Err(message) => (200, json!({ "ok": false, "message": message })),
                Ok((next, message)) => match write_json_atomic(&sh.settings_file, &next) {
                    Err(e) => (200, json!({ "ok": false, "message": format!("NOT SAVED: {e}") })),
                    Ok(()) => {
                        *sh.settings.lock().unwrap() = next.clone();
                        apply_engine_settings(sh, &next);
                        sh.hub.broadcast_all(&json!({ "type": "settings", "settings": next }));
                        (200, json!({ "ok": true, "settings": next, "message": message }))
                    }
                },
            }
        }
        "GET /api/deck/companion" | "GET /api/deck/companion-export" | "GET /api/deck/companion-export-all" | "GET /api/deck/companion-poll" | "GET /api/deck/companion-alert-jump" => deck_companion(sh, &path, &q, ctx),
        "POST /api/deck/companion-import" => {
            // Preview only: the plan and the deck it would make. The panel saves it as a normal DECKS config write.
            let doc = sh.doc.lock().unwrap().clone();
            let file = match &body["file"] { Value::String(t) => serde_json::from_str::<Value>(t).unwrap_or(Value::Null), v => v.clone() };
            if !file.is_object() { (200, json!({ "ok": false, "message": "NOT A COMPANION FILE (JSON)" })) }
            else {
                let id = body["deck"].as_str().unwrap_or("");
                let target = if id.is_empty() { None } else { super::deck::deck_of(&doc, id) };
                if !id.is_empty() && target.is_none() { (200, json!({ "ok": false, "message": "NO SUCH DECK" })) }
                else { (200, super::companion_import::plan(&doc, &file, target.as_ref(), body["name"].as_str().unwrap_or(""), body["append"] == true)) }
            }
        }
        "POST /api/parse" => (200, api_parse(sh, &body)),
        "POST /api/print" => {
            let view = cli_view(sh);
            let one = |c: &Value| print_line(&view, c, None, "");
            let lines: Vec<String> = body["cmds"].as_array().map(|a| a.iter().take(500).map(|c| match c.as_array() { Some(l) => l.iter().map(|x| one(x)).collect::<Vec<_>>().join(" ; "), None => one(c) }).collect()).unwrap_or_default();
            (200, json!({ "ok": true, "lines": lines }))
        }
        "GET /api/help" => {
            let t = q.get("topic").cloned().unwrap_or_default();
            match qlx_cli::help::help_for(&t) {
                None => (200, json!({ "ok": false, "message": format!("NO HELP FOR {}", t.to_uppercase()) })),
                Some(text) => { let d = qlx_cli::aliases::data(); (200, json!({ "ok": true, "text": text, "topics": d["topics"], "keys": d["keys"], "short": d["short"], "catalog": qlx_cli::help::command_catalog() })) }
            }
        }
        "GET /api/companion" => (200, companion_json(sh)),
        "GET /api/deck/press" => deck_press(sh, &q, ctx),
        "GET /api/deck/stale" => (200, json!({ "ok": true, "stale": sh.deck_stale.lock().unwrap().iter().map(|(k, v)| { let mut v = v.clone(); v["deck"] = json!(k); v }).collect::<Vec<_>>() })),
        "GET /api/deck/dial" => (200, deck_dial(sh, &q)),
        "GET /api/outputs" => {
            if q.get("refresh").map(|s| s.as_str()) == Some("1") { refresh_adapters(sh, true); }
            let kind = show_kind(sh);
            let mut v = outputs_view_json(sh, &kind);
            v["ok"] = json!(true);
            v["protocols"] = super::outputs::protocols_json();
            v["profiles"] = super::outputs::profiles_json();
            v["output"] = { let out = out_info(sh); super::summary::output_status(&sh.engine.lock().unwrap().show, &out, self_url(sh).as_deref()) };
            (200, v)
        }
        "POST /api/outputs/kill" | "POST /api/outputs/release" | "POST /api/outputs/mode" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            let by = format!("panel {}", ctx.addr);
            let action = if key.ends_with("release") { "release".to_string() } else if key.ends_with("mode") { body.get("mode").and_then(|v| v.as_str()).unwrap_or("").to_lowercase() } else { "kill".to_string() };
            let how = body.get("how").and_then(|v| v.as_str()).unwrap_or("stop").to_lowercase();
            let r = output_action(sh, &action, &how, by.trim());
            match r {
                Err(m) => (200, json!({ "ok": false, "message": m })),
                Ok(m) => (200, json!({ "ok": true, "message": m, "kill": sh.outputs.lock().unwrap().cfg.kill.clone() })),
            }
        }
        "GET /api/outputs/devices" => {
            refresh_adapters(sh, true);
            (200, json!({ "ok": true, "adapters": super::outputs::adapters_json(&sh.outputs.lock().unwrap().nics),
                "serialPorts": super::usbdmx::list_ports().iter().map(|(n, w)| json!({ "name": n, "what": w })).collect::<Vec<_>>() }))
        }
        "GET /api/rdm" => {
            if !is_setup(false) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            (200, rdm_with(sh, |c| super::rdm_session::status(c)))
        }
        "POST /api/rdm/open" | "POST /api/rdm/discover" | "POST /api/rdm/identify" | "POST /api/rdm/set" | "POST /api/rdm/close" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            use super::rdm_session as rs;
            let uid = body["uid"].as_str().unwrap_or("").to_string();
            let r = rdm_with(sh, |c| match key.as_str() {
                "POST /api/rdm/open" => rs::open(c, body["target"].as_str().unwrap_or(""), body["mine"] == true),
                "POST /api/rdm/discover" => rs::discover(c),
                "POST /api/rdm/identify" => rs::identify(c, &uid, body["on"] != false),
                "POST /api/rdm/set" => rs::set(c, &uid, body["address"].as_u64().map(|n| n.min(65535) as u16), body["personality"].as_u64().map(|n| n.min(255) as u8)),
                _ => rs::close(c, ""),
            });
            if key == "POST /api/rdm/open" || key == "POST /api/rdm/close" { sh.engine.lock().unwrap().log_push(json!({ "at": now_ms(), "input": "RDM", "by": "setup", "cmd": null, "ok": r["ok"], "message": r["message"] })); }
            (200, r)
        }
        "GET /api/outputs/live" => (200, outputs_live(sh, q.get("id").map(|s| s.as_str()).unwrap_or(""))),
        "POST /api/outputs" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            let set = body.get("set").cloned().unwrap_or(json!({}));
            if set.get("kill").is_some() || set.get("release").is_some() { return (200, json!({ "ok": false, "message": "USE /api/outputs/kill OR /release" })); }
            let kind = show_kind(sh);
            let op = if set.get("applyProfile") == Some(&json!(true)) { json!({ "applyProfile": kind }) } else { set };
            refresh_adapters(sh, false);
            let r = sh.outputs.lock().unwrap().edit(&op);
            match r {
                Err(m) => { let mut v = outputs_view_json(sh, &kind); v["ok"] = json!(false); v["message"] = json!(m); (200, v) }
                Ok(m) => {
                    apply_outputs(sh);
                    sh.engine.lock().unwrap().log_push(json!({ "at": now_ms(), "input": "SETUP OUTPUTS", "by": "panel", "cmd": null, "ok": true, "message": m }));
                    let mut v = outputs_view_json(sh, &kind);
                    v["ok"] = json!(true);
                    v["message"] = json!(m);
                    (200, v)
                }
            }
        }
        "GET /api/pair" => (200, pair_view(sh, &q, is_setup(false))),
        "POST /api/pair" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            if sh.pair_from_cli { return (200, json!({ "ok": false, "message": "SET BY --peer ON THE COMMAND LINE" })); }
            let cur = sh.pair_cfg.lock().unwrap().clone();
            let cfg = match super::pair::edit(&cur, body.get("set").unwrap_or(&Value::Null)) {
                Err(p) => return (200, json!({ "ok": false, "message": p[0], "problems": p })),
                Ok(c) => c,
            };
            let on = cfg["enabled"] == true && cfg["peer"] != "";
            if on && super::pair::points_at_self(cfg["peer"].as_str().unwrap_or(""), port) { return (200, json!({ "ok": false, "message": "PEER IS THIS COPY" })); }
            if on && super::pair::hello_peer(cfg["peer"].as_str().unwrap_or(""), cfg["key"].as_str().unwrap_or(""), cfg["node"].as_str(), Some(&sh.instance), std::time::Duration::from_millis(1500))["self"] == true {
                return (200, json!({ "ok": false, "message": "PEER IS THIS COPY" }));
            }
            if let Err(e) = write_json_atomic(&sh.pair_file, &cfg) { return (200, json!({ "ok": false, "message": format!("NOT SAVED: {e}") })); }
            let following = sh.pair.lock().unwrap().as_ref().map_or(false, |p| !p.leading());
            *sh.pair_cfg.lock().unwrap() = cfg.clone();
            start_pair(sh, !following);
            let m = if cfg["enabled"] == true { format!("PAIR ON \u{b7} {} \u{b7} PEER {}", cfg["node"].as_str().unwrap_or(""), cfg["peer"].as_str().unwrap_or("")) } else { "PAIR OFF".to_string() };
            sh.engine.lock().unwrap().log_push(json!({ "at": now_ms(), "input": "SETUP PAIR", "by": "panel", "cmd": null, "ok": true, "message": m }));
            let mut v = pair_view(sh, &q, false);
            v["message"] = json!(if cfg["enabled"] == true { format!("PAIRED AS {}", cfg["node"].as_str().unwrap_or("")) } else { "UNPAIRED".to_string() });
            (200, v)
        }
        "POST /api/pair/newkey" => (200, if is_setup(true) { json!({ "ok": true, "key": super::pair::new_key() }) } else { json!({ "ok": false, "setup": false, "message": "SETUP PIN" }) }),
        "POST /api/pair/test" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            let cfg = sh.pair_cfg.lock().unwrap().clone();
            let peer = body.get("peer").and_then(|v| v.as_str()).map(String::from).unwrap_or_else(|| cfg["peer"].as_str().unwrap_or("").to_string());
            let Some(url) = super::pair::peer_url(&peer) else { return (200, json!({ "ok": false, "message": "PEER: HOST OR HOST:PORT" })) };
            let key = body.get("key").and_then(|v| v.as_str()).filter(|k| !k.is_empty()).map(String::from).unwrap_or_else(|| cfg["key"].as_str().unwrap_or("").to_string());
            let node = body.get("node").and_then(|v| v.as_str()).map(|s| s.to_uppercase()).unwrap_or_else(|| cfg["node"].as_str().unwrap_or("A").to_string());
            if super::pair::points_at_self(&url, port) { return (200, json!({ "ok": false, "self": true, "reachable": true, "message": "PEER IS THIS COPY", "url": url, "notes": ["THIS MACHINE AND PORT"] })); }
            let mut r = super::pair::hello_peer(&url, &key, Some(&node), Some(&sh.instance), std::time::Duration::from_millis(1500));
            r["url"] = json!(url);
            if r["self"] == true { r["notes"] = json!([]); return (200, r); }
            let mut notes: Vec<String> = vec![];
            if r["ok"] == true && r["node"] == json!(node) { notes.push(format!("BOTH COPIES ARE NODE {node}")); }
            if let Some(v) = r["version"].as_str().filter(|v| *v != VERSION) { notes.push(format!("VERSION {v} THERE, {VERSION} HERE")); }
            let here = engine.lock().unwrap().show.name.clone();
            if let Some(s) = r["show"].as_str().filter(|_| r["ok"] == true).filter(|s| *s != here) { notes.push(format!("SHOW THERE: {}", s.to_uppercase())); }
            r["ok"] = json!(r["ok"] == true && r["node"] != json!(node));
            r["notes"] = json!(notes);
            (200, r)
        }
        "POST /api/pair/simulate" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            if sh.sim_busy.swap(true, std::sync::atomic::Ordering::SeqCst) { return (200, json!({ "ok": false, "message": "SIMULATION RUNNING" })); }
            let (show_doc, state, cfg) = (doc.lock().unwrap().clone(), engine.lock().unwrap().state_json(), sh.pair_cfg.lock().unwrap().clone());
            let show = { let e = engine.lock().unwrap(); super::show::load_show(show_doc.clone()); e.show.clone() };
            let mut r = super::failsim::simulate(&show, &show_doc, &state, &cfg);
            sh.sim_busy.store(false, std::sync::atomic::Ordering::SeqCst);
            if r.get("steps").is_some() {
                let ok = r["ok"] == true;
                let msg = format!("SIMULATE FAILOVER \u{b7} {}{}", if ok { "PASS" } else { "FAIL" }, r["takeoverMs"].as_i64().map_or(String::new(), |t| format!(" \u{b7} TAKEOVER {t} MS")));
                { let mut e = engine.lock().unwrap(); let at = e.now(); e.log_push(json!({ "at": at, "input": "SETUP PAIR", "by": "panel", "cmd": null, "ok": ok, "message": msg })); }
                r["message"] = json!(if ok { "FAILOVER OK".to_string() } else { r["steps"].as_array().and_then(|a| a.iter().find(|x| x["ok"] != true)).and_then(|x| x["label"].as_str()).unwrap_or("FAILED").to_string() });
            }
            (200, r)
        }
        "POST /api/pair/failtest" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            let by = format!("panel {}", ctx.operator.clone().unwrap_or_else(|| ctx.addr.clone())).trim().to_string();
            let cmd = json!({ "op": "pairtest", "holdMs": body.get("holdMs"), "confirm": true });
            let r = {
                let mut e = engine.lock().unwrap();
                e.setup = true;
                let r = exec_one(&mut e, &cmd, doc, show_seq, warnings, &sh.files, "SETUP PAIR", &by, false);
                e.setup = false;
                r
            };
            let mut v = pair_status(sh);
            v["ok"] = json!(r.ok);
            v["message"] = json!(r.message);
            (200, v)
        }
        "POST /api/pair/handover" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            let Some(p) = sh.pair.lock().unwrap().clone() else { return (200, json!({ "ok": false, "message": "NOT PAIRED" })) };
            let by = format!("panel {}", ctx.addr);
            let r = pair_handover(&p, by.trim());
            let mut v = pair_status(sh);
            for (k, x) in r.as_object().cloned().unwrap_or_default() { v[k] = x; }
            (200, v)
        }
        "POST /api/peer/hello" => {
            let cfg = sh.pair_cfg.lock().unwrap().clone();
            if cfg["enabled"] != true || cfg["key"] == "" { return (403, json!({ "ok": false, "paired": false, "version": VERSION, "instance": sh.instance })); }
            if !super::pair::key_matches(ctx.pair_key.as_deref(), cfg["key"].as_str().unwrap_or("")) { return (403, json!({ "ok": false, "paired": true, "version": VERSION, "instance": sh.instance })); }
            let name = engine.lock().unwrap().show.name.clone();
            let role = sh.pair.lock().unwrap().as_ref().map(|p| super::peer::role_name(p.role()));
            (200, json!({ "ok": true, "node": cfg["node"], "role": role, "version": VERSION, "show": name, "peer": cfg["peer"], "instance": sh.instance, "host": super::pair::hostname() }))
        }
        "POST /api/peer/recording" => {
            if !super::pair::key_matches(ctx.pair_key.as_deref(), sh.pair_cfg.lock().unwrap()["key"].as_str().unwrap_or("")) { return (403, json!({ "ok": false, "message": "PAIR KEY" })); }
            let lib = engine.lock().unwrap().recordings.clone();
            match lib.raw(body["id"].as_str().unwrap_or("")) { Some(c) => (200, json!({ "ok": true, "capture": c })), None => (200, json!({ "ok": false, "message": "NO LEVELS" })) }
        }
        "POST /api/peer/sync" | "POST /api/peer/kill" | "POST /api/peer/apply" | "POST /api/peer/promote" | "POST /api/peer/frames" | "POST /api/peer/handover" => {
            let Some(p) = sh.pair.lock().unwrap().clone() else { return (503, json!({ "ok": false, "paired": false, "message": "NOT PAIRED" })) };
            if !super::pair::key_matches(ctx.pair_key.as_deref(), sh.pair_cfg.lock().unwrap()["key"].as_str().unwrap_or("")) { return (403, json!({ "ok": false, "message": "PAIR KEY" })); }
            let r = match key.as_str() {
                "POST /api/peer/sync" => p.handle_sync(&body),
                "POST /api/peer/apply" => p.handle_apply(&body),
                "POST /api/peer/promote" => p.handle_promote(&body),
                "POST /api/peer/handover" => {
                    if !p.leading() { json!({ "ok": false, "message": "NOT LEADING" }) } else {
                        let by = format!("peer {}", body.get("by").and_then(|b| b.as_str()).unwrap_or("")).trim().to_string();
                        let r = p.handover(&by);
                        if r["ok"] == true { json!({ "ok": true, "leader": r["leader"] }) } else { json!({ "ok": false, "message": r["message"] }) }
                    }
                }
                "POST /api/peer/kill" => {
                    let k = body.get("kill").filter(|k| !k.is_null());
                    if !p.leading() { json!({ "ok": false, "message": "NOT LEADING" }) }
                    else if k.and_then(|k| k["how"].as_str()).map_or(false, |h| h != "stop" && h != "terminate") { json!({ "ok": false, "message": "KILL IS STOP OR TERMINATE" }) }
                    else {
                        let peer_node = p.status()["peer"]["node"].as_str().unwrap_or("").to_string();
                        let by = format!("peer {peer_node} {}", k.and_then(|k| k["by"].as_str()).unwrap_or("")).trim().to_string();
                        let op = match k { Some(k) => json!({ "kill": { "how": k["how"], "by": by } }), None => json!({ "release": true }) };
                        let r = sh.outputs.lock().unwrap().edit(&op);
                        match r {
                            Ok(m) => { apply_outputs(sh); kill_logged(sh, &by); json!({ "ok": true, "message": m }) }
                            Err(m) => json!({ "ok": false, "message": m }),
                        }
                    }
                }
                _ => {
                    let eng = engine.lock().unwrap();
                    let at = body.get("at").and_then(|a| a.as_f64()).unwrap_or_else(|| eng.now());
                    let frames = super::output::all_frames(&eng.show, &eng.resolved(Some(at)));
                    let mut spaces = serde_json::Map::new();
                    for (sp, us) in &frames {
                        let mut m = serde_json::Map::new();
                        let mut keys: Vec<&u16> = us.keys().collect();
                        keys.sort();
                        for u in keys { m.insert(u.to_string(), json!(crate::util::b64_encode(&us[u]))); }
                        spaces.insert(sp.clone(), Value::Object(m));
                    }
                    json!({ "ok": true, "at": at, "frames": spaces })
                }
            };
            (200, r)
        }
        "GET /api/health" => {
            // Read before the engine is taken: the tally sender holds its lock through a name lookup, the hub through a slow panel.
            let tally = sh.tsl.as_ref().map(|t| t.lock().unwrap().status.clone());
            let clients = sh.hub.len();
            let eng = engine.lock().unwrap();
            let rate = eng.show.output.rate_hz;
            let sacn = match sh.sacn.lock().unwrap().as_ref() {
                Some(o) => {
                    let mut us: Vec<u16> = eng.show.spaces.values().flat_map(|s| s.universes.keys().copied()).collect();
                    us.sort();
                    us.dedup();
                    json!({ "frames": o.stats.frames, "packets": o.stats.packets, "errors": o.stats.errors, "lastError": o.stats.last_error,
                        "universes": us, "rateHz": rate, "outputs": if o.stats.packets > 0 { "SENDING 1 NET" } else { "NONE" } })
                }
                None => json!({ "disabled": true }),
            };
            let mut o = json!({ "started": started, "version": VERSION, "commit": COMMIT, "now": now_ms(), "sacn": sacn, "tsl": tsl_health(sh, &eng, tally),
                "clients": clients, "faults": super::faults::count(), "showFile": show_path.display().to_string(), "warnings": warnings.lock().unwrap().len() });
            if let Some(u) = &sh.unicast_text { o["unicast"] = json!(u); }
            if let Some(st) = &sh.store { o["store"] = st.status(); }
            for (k, v) in sh.inputs.health.lock().unwrap().iter() { o[k] = v.clone(); }
            (200, o)
        }
        "GET /api/about" => {
            let eng = engine.lock().unwrap();
            (200, json!({ "ok": true, "product": "QLX", "version": VERSION,
                "build": { "version": VERSION, "git": false, "commit": COMMIT, "date": null, "branch": null, "tag": null, "dirty": false },
                "runtime": "rust", "platform": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
                "started": crate::util::iso(started), "uptime": ((now_ms() - started) / 1000.0).round() as i64,
                "show": { "name": eng.show.name, "file": show_path.display().to_string(), "station": null },
                "ports": { "http": port, "https": sh.https.port(), "rosstalk": sh.inputs.bound.rosstalk, "closures": sh.inputs.bound.closures, "osc": sh.inputs.bound.osc },
                "devTools": dev_tools_about(),
                "sacn": sh.sacn.lock().unwrap().is_some(), "tsl": sh.tsl.is_some(), "viewer": sh.viewer_on, "update": { "at": null, "ok": false, "message": "UPDATE CHECK OFF" }, "store": sh.store.as_ref().map(|s| s.status()), "https": sh.https.about() }))
        }
        "GET /api/levels" => {
            let eng = engine.lock().unwrap();
            let spaces: Vec<String> = match q.get("space").filter(|s| !s.is_empty()) {
                Some(s) => s.split(',').map(String::from).collect(),
                None => eng.show.spaces.keys().cloned().collect(),
            };
            let stage = q.get("stage").map(|s| s == "1").unwrap_or(false);
            (200, json!({ "spaces": levels_spaces(&eng, &spaces, stage) }))
        }
        "GET /api/library" => {
            let kind = q.get("kind").map(|s| s.as_str()).unwrap_or("");
            let id = q.get("id").map(|s| s.as_str()).unwrap_or("");
            let seq = *show_seq.lock().unwrap();
            (200, api_library(engine, kind, id, seq))
        }
        "GET /api/log" => {
            let n = q
                .get("n")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(200)
                .min(500);
            let view = cli_view(sh);
            let eng = engine.lock().unwrap();
            let start = eng.log.len().saturating_sub(n);
            (200, Value::Array(eng.log[start..].iter().map(|e| log_entry(&view, e)).collect()))
        }
        "GET /api/demos" => {
            let first = first_start(sh);
            let items: Vec<Value> = super::demos::list_demos(&super::demos::examples_dir()).into_iter().map(|mut d| { d.as_object_mut().unwrap().shift_remove("file"); d }).collect();
            (200, json!({ "ok": true, "firstStart": first, "kinds": super::demos::show_kinds(), "items": items }))
        }
        "POST /api/show/demo" | "POST /api/show/new" | "POST /api/show/wizard" => {
            use super::demos as d;
            if !first_start(sh) && !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let dir = d::examples_dir();
            let b = &body;
            let loc = |note: bool| -> Option<Value> {
                let g = |k: &str, n: usize| { let v = d::text(&b[k], n); if v.is_empty() { d::text(&b["location"][k], n) } else { v } };
                let (venue, site) = (g("venue", 80), g("site", 80));
                let version = if note { let v = g("version", 40); if v.is_empty() { g("note", 40) } else { v } } else { String::new() };
                let note_t = String::new();
                let mut m = Map::new();
                if !venue.is_empty() { m.insert("venue".into(), json!(venue)); }
                if !site.is_empty() { m.insert("site".into(), json!(site)); }
                if !version.is_empty() { m.insert("version".into(), json!(version)); }
                let _ = note_t;
                if !m.is_empty() { return Some(Value::Object(m)); }
                if !note { match &b["location"] { Value::String(s) => { let t: String = s.trim().chars().take(120).collect(); return Some(json!(t)); } l @ Value::Object(_) => return Some(l.clone()), _ => {} } }
                None
            };
            let (new_doc, why, extra): (Value, String, Value) = match key.as_str() {
                "POST /api/show/demo" => {
                    let Some((demo, doc)) = d::read_demo(body["id"].as_str().unwrap_or(""), &dir) else { return (200, json!({ "ok": false, "message": "NO SUCH DEMO" })) };
                    (doc, format!("OPENED DEMO {}", demo["name"].as_str().unwrap_or("").to_uppercase()), json!({ "_demo": demo["id"] }))
                }
                "POST /api/show/new" => {
                    let space = d::text(&b["space"], 40);
                    if space.is_empty() { return (200, json!({ "ok": false, "message": "NAME THE SPACE FIRST (FOR EXAMPLE STUDIO, CHAPEL, STAGE)" })); }
                    let name = d::text(&b["name"], 80);
                    let kind = d::text(&b["showKind"], 40);
                    (d::empty_show(d::EmptyShow { show_name: if name.is_empty() { "New show" } else { &name }, space_name: &space, first_start: false, show_kind: &kind, location: loc(false), spaces: None }), "NEW SHOW".into(), json!({}))
                }
                _ => {
                    let name = d::text(&b["name"], 80);
                    if name.is_empty() { return (200, json!({ "ok": false, "message": "NAME THE SHOW" })); }
                    let kind = d::text(&b["showKind"], 40);
                    let from_demo = Some(d::text(&b["fromDemo"], 80)).filter(|s| !s.is_empty());
                    let spaces: Option<Vec<Value>> = b["spaces"].as_array().map(|a| a.iter().map(|s| {
                        let n = |v: &Value| v.as_f64().filter(|x| *x != 0.0).map(|x| x.clamp(1.0, 63999.0));
                        let from = n(&s["from"]).unwrap_or(1.0);
                        json!({ "name": d::text(&s["name"], 60), "from": from, "to": n(&s["to"]).or(n(&s["from"])).unwrap_or(1.0) })
                    }).filter(|s| !s["name"].as_str().unwrap_or("").is_empty()).collect());
                    match d::wizard_show(&name, &kind, loc(true), from_demo.as_deref(), if from_demo.is_some() { None } else { spaces.as_ref() }, &dir) {
                        Err(m) => return (200, json!({ "ok": false, "message": m })),
                        Ok((doc, demo)) => {
                            let why = match &demo { Some(dm) => format!("WIZARD \u{b7} DEMO {}", dm["name"].as_str().unwrap_or("").to_uppercase()), None => "WIZARD \u{b7} NEW SHOW".into() };
                            (doc, why, json!({ "_demo": demo.map(|dm| dm["id"].clone()) }))
                        }
                    }
                }
            };
            let live = doc.lock().unwrap().clone();
            let kept = if d::is_empty_show(&live) { None } else {
                let w = match key.as_str() { "POST /api/show/demo" => format!("before demo {}", extra["_demo"].as_str().unwrap_or("")), "POST /api/show/new" => "before new show".into(), _ => "before wizard".into() };
                sh.files.snapshot(&live, &w, false, None)
            };
            let mut r = replace_doc(sh, new_doc, &why);
            if r["ok"] != true { return (200, r); }
            sh.files.forget_saved_as();
            r["kept"] = json!(kept);
            if key == "POST /api/show/wizard" { r["fromDemo"] = extra["_demo"].clone(); }
            (200, r)
        }
        "GET /api/preview" => {
            let sp = q.get("space").map(|s| s.as_str()).unwrap_or("");
            let look = q.get("look").map(|s| s.as_str()).filter(|s| !s.is_empty());
            (200, super::readapi::api_preview(&engine.lock().unwrap(), sp, look))
        }
        "GET /api/player" => (200, { let mut v = sh.player.status(); v["ok"] = json!(true); v }),
        "POST /api/player" => {
            let now = crate::util::now_ms();
            let r: Result<String, String> = match body.get("op").and_then(|v| v.as_str()).unwrap_or("") {
                "load" => {
                    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    match sh.capture.view(Some(id)) { v if v["ok"] == true => sh.player.load(&v["capture"]).map(|_| "LOADED: GO STARTS OUTPUT".to_string()), _ => Err("NO SUCH CAPTURE".into()) }
                }
                "go" => sh.player.go(now, body.get("fade").and_then(|v| v.as_f64())),
                "back" => sh.player.back(now),
                "release" => { sh.player.release(); Ok("RELEASED".into()) }
                _ => Err("UNKNOWN OP".into()),
            };
            let mut v = sh.player.status();
            match r { Ok(m) => { v["ok"] = json!(true); v["message"] = json!(m); } Err(m) => { v["ok"] = json!(false); v["message"] = json!(m); } }
            (200, v)
        }
        "GET /api/fx/templates" => (200, json!({ "ok": true, "templates": super::demos::fx_templates() })),
        // The effect editor's graph: compile what is on screen and sample it. Nothing is stored or sent.
        "POST /api/fx/preview" => {
            if body["effect"].to_string().len() > super::effects::MAX_EFFECT_JSON {
                return (200, json!({ "ok": false, "message": "EFFECT IS TOO LARGE" }));
            }
            // Sampled from a copy, so a slow graph never holds up the frame being sent.
            let show = sh.engine.lock().unwrap().show.clone();
            let (mut errors, mut warnings) = (Vec::new(), Vec::new());
            let def = super::effects::compile(body["effect"]["id"].as_str().unwrap_or("preview"), &body["effect"], &show, &mut errors, &mut warnings);
            match def {
                Some(def) => {
                    let mut v = json!(super::effects::preview::preview(&show, &def));
                    v["ok"] = json!(true);
                    (200, v)
                }
                None => (200, json!({ "ok": false, "message": errors.join("; ") })),
            }
        }
        "GET /api/capture" => (200, sh.capture.view(q.get("id").map(|s| s.as_str()))),
        "POST /api/capture" => {
            let ids = |b: &Value| -> Vec<u16> { b.get("universes").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as u16)).collect()).unwrap_or_default() };
            let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let r: Result<String, String> = match body.get("op").and_then(|v| v.as_str()).unwrap_or("") {
                "snapshot" => sh.capture.snapshot(&ids(&body), name).map(|c| format!("RECORDED {}", c["name"].as_str().unwrap_or(""))),
                "step" => sh.capture.step_start(&ids(&body), name).map(|c| format!("STEP RECORDING {} OPEN: STEP ADDS A CUE", c["name"].as_str().unwrap_or(""))),
                "stepadd" => sh.capture.step_add().map(|c| format!("CUE {} ADDED", c["cues"].as_array().map_or(0, |a| a.len()))),
                "timeline" => sh.capture.timeline_start(&ids(&body), name).map(|c| format!("TIMELINE {} RECORDING", c["name"].as_str().unwrap_or(""))),
                "stop" => sh.capture.stop().map(|c| format!("STOPPED {}", c["name"].as_str().unwrap_or(""))),
                "delete" => sh.capture.delete(id).map(|_| "DELETED".to_string()),
                "rename" => sh.capture.rename(id, name).map(|_| "RENAMED".to_string()),
                "save" => return (200, save_recording(sh, id, name, body["space"].as_str().unwrap_or(""), is_setup(false))),
                _ => Err("UNKNOWN OP".into()),
            };
            let mut v = sh.capture.view(None);
            match r { Ok(m) => { v["message"] = json!(m); } Err(m) => { v["ok"] = json!(false); v["message"] = json!(m); } }
            (200, v)
        }
        "POST /api/capture/import" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            (200, capture_import(sh, &body))
        }
        "GET /api/sacn" => (200, match &sh.mon {
            Some(m) => { let mut v = m.snapshot(q.get("universe").and_then(|u| u.parse::<u16>().ok()).filter(|u| *u > 0), q.get("mini").map(|s| s.as_str()) == Some("1")); v["ok"] = true.into(); v }
            None => json!({ "ok": false, "message": "SACN MONITOR OFF" }),
        }),
        "POST /api/sacn/watch" => (200, match &sh.mon {
            None => json!({ "ok": false, "message": "SACN MONITOR OFF" }),
            Some(m) => {
                let u = body.get("universe").map(|v| crate::util::to_num(v)).unwrap_or(f64::NAN);
                let ui = if u.is_finite() { u as i64 } else { 0 };
                if crate::util::truthy(body.get("off").unwrap_or(&Value::Null)) {
                    if show_universes(sh).iter().any(|x| *x as i64 == ui) { json!({ "ok": false, "message": format!("UNIVERSE {} IS IN THE SHOW", crate::util::num(u)) }) }
                    else { m.unwatch(ui); json!({ "ok": true }) }
                } else if m.watched_len() >= 64 && !m.is_watched(ui) { json!({ "ok": false, "message": "WATCH LIMIT 64 UNIVERSES" }) }
                else if m.watch(ui) { json!({ "ok": true }) } else { json!({ "ok": false, "message": "UNIVERSE 1-63999" }) }
            }
        }),
        "GET /api/viewer" => (200, if !sh.viewer_on { json!({ "ok": false, "message": "VIEWER OFF" }) } else {
            let dir = viewer_pack_dir(sh);
            let has_room = |d: &Path| d.join("room.json").exists();
            json!({ "ok": true, "pack": dir.as_ref().map(|d| super::viewer::pack_info(d)), "station": null, "plain": true, "room": true,
                "roomFile": has_room(&room_dir(sh, dir.as_deref())), "glbOnly": dir.as_ref().map_or(false, |d| !has_room(d)) })
        }),
        "GET /api/viewer/room" => (200, json!({ "ok": true, "room": read_room(&room_dir(sh, viewer_pack_dir(sh).as_deref())), "show": engine.lock().unwrap().show.name.clone() })),
        "POST /api/viewer/room" => (200, if !is_setup(true) { json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" }) }
            else if !crate::util::truthy(&body["room"]) || !(body["room"].is_object() || body["room"].is_array()) { json!({ "ok": false, "message": "NO ROOM" }) }
            else { save_pack(sh, &body["room"]) }),
        "POST /api/viewer/model" => (200, if !sh.viewer_on { json!({ "ok": false, "message": "VIEWER OFF" }) }
            else if !is_setup(true) { json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" }) }
            else {
                let glb = crate::util::b64_decode(body["glb"].as_str().unwrap_or(""));
                let mut rig = body["rig"].clone();
                if let Some(o) = rig.as_object_mut() { o.insert("qlxViewerPack".into(), json!(1)); o.entry("fixtures").or_insert_with(|| json!({})); }
                let dir = viewer_pack_dir(sh).unwrap_or_else(|| sh.show_pack.clone());
                match super::viewer::write_model(&dir, &glb, &rig) {
                    Ok(()) => { sh.hub.broadcast_all(&json!({ "type": "viewer", "pack": super::viewer::pack_info(&dir) })); json!({ "ok": true, "message": "MODEL SET", "bytes": glb.len() }) }
                    Err(e) => json!({ "ok": false, "message": format!("MODEL: {e}") }),
                }
            }),
        "POST /api/viewer/map" => {
            if !sh.viewer_on { return (200, json!({ "ok": false, "message": "VIEWER OFF" })); }
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP PIN" })); }
            (200, viewer_map(sh, &body))
        }
        "GET /api/native/profile" => (200, json!({ "ok": true, "available": true, "bin": "built in", "showFile": show_path.display().to_string(),
            "profiles": super::native::profile_catalog(&doc.lock().unwrap()), "readOnly": true })),
        "GET /api/native/profile/inspect" => {
            let (profile, mode) = (q.get("profile").cloned().unwrap_or_default(), q.get("mode").cloned().unwrap_or_default());
            if profile.is_empty() || mode.is_empty() { return (200, json!({ "ok": false, "message": "PROFILE AND MODE REQUIRED" })); }
            let d = doc.lock().unwrap().clone();
            let cat = super::native::profile_catalog(&d);
            let Some(entry) = cat.iter().find(|p| p["id"] == profile.as_str()) else { return (200, json!({ "ok": false, "message": format!("NO PROFILE {}", profile.to_uppercase()) })) };
            if !entry["modes"].as_array().map_or(false, |m| m.iter().any(|x| x == mode.as_str())) { return (200, json!({ "ok": false, "message": format!("NO MODE {}/{}", profile.to_uppercase(), mode.to_uppercase()) })); }
            (200, super::native::inspect(show_path, &d, &profile, &mode))
        }
        "GET /api/native/patch" => {
            if !is_setup(false) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            (200, json!({ "ok": true, "available": true, "bin": "built in", "showFile": show_path.display().to_string(),
                "profiles": super::native::profile_catalog(&doc.lock().unwrap()), "confirmRequired": true }))
        }
        "POST /api/native/patch/review" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let fail = |m: &str| (200, json!({ "ok": false, "message": m }));
            let (p, m) = (qlx_cli::util::js_str(&body["profile"]), qlx_cli::util::js_str(&body["mode"]));
            if body["profile"].is_null() || p.trim().is_empty() || body["mode"].is_null() || m.trim().is_empty() { return fail("PROFILE AND MODE REQUIRED"); }
            let Some(req) = super::native::request_from(&body) else { return fail("DRAFT_MODE REQUIRED") };
            let d = doc.lock().unwrap().clone();
            if let Err(e) = write_json_atomic(show_path, &d) { return (200, json!({ "ok": false, "message": format!("SHOW NOT WRITABLE: {}", e.to_uppercase()) })); }
            let session = if crate::util::truthy(&body["session"]) { qlx_cli::util::js_str(&body["session"]) } else { "setup".into() };
            (200, super::native::review(show_path, Value::Object(req), &session))
        }
        "POST /api/native/patch/apply" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            (200, native_patch_apply(sh, &body))
        }
        "POST /api/import/read" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            (200, import_read(sh, &body))
        }
        // LABS: talent people from an Eos ASCII export. Read-only: the panel applies the ticked people with `config talent`.
        "POST /api/labs/eos-talent" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let data = crate::util::b64_decode(&if body["data"].is_null() { String::new() } else { qlx_cli::util::js_str(&body["data"]) });
            if data.is_empty() { return (200, json!({ "ok": false, "message": "EMPTY FILE" })); }
            let cur = doc.lock().unwrap().clone();
            let opts = if body["options"].is_object() { body["options"].clone() } else { json!({}) };
            (200, match super::eos_talent::analyze(&data, &opts, &cur) { Ok(v) => v, Err(e) => json!({ "ok": false, "message": e.to_uppercase() }) })
        }
        "POST /api/import/review" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let imp = sh.imports.lock().unwrap().iter().find(|(k, _)| body["id"].as_str() == Some(k.as_str())).map(|(_, v)| v.clone());
            let Some(imp) = imp else { return (200, json!({ "ok": false, "message": "IMPORT EXPIRED: READ THE FILE AGAIN" })) };
            let cur = doc.lock().unwrap().clone();
            (200, json!({ "ok": true, "review": super::import::review(&cur, &super::import::merge_show(&cur, &imp.imp, &import_opts(&imp.imp, &body))) }))
        }
        "POST /api/import/apply" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            (200, import_apply(sh, &body))
        }
        // ---- restore by part (part_api.rs): the Setup PIN on all three ----
        "POST /api/part/read" | "POST /api/part/review" | "POST /api/part/apply" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            (200, match path.as_str() { "/api/part/read" => part_api::read(sh, &body), "/api/part/review" => part_api::review_route(sh, &body), _ => part_api::apply(sh, &body) })
        }
        "GET /api/part/export" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            part_api::export_route(sh, q.get("parts").map(String::as_str).unwrap_or(""))
        }
        "GET /api/layers" => (200, super::readapi::api_layers(&engine.lock().unwrap(), q.get("space").map(|s| s.as_str()).unwrap_or(""))),
        "GET /api/preset" => {
            let d = doc.lock().unwrap().clone();
            (200, super::readapi::api_preset(&engine.lock().unwrap(), &d, q.get("id").map(|s| s.as_str()).unwrap_or("")))
        }
        "GET /api/kiosk/keys" => {
            if !is_setup(false) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            (200, json!({ "ok": true, "keys": sh.access.kiosk_ids().into_iter().map(|id| (id, json!(true))).collect::<Map<String, Value>>() }))
        }
        "POST /api/kiosk/key" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let id = body["id"].as_str().unwrap_or("");
            let d = doc.lock().unwrap().clone(); // not held while the engine is taken: an edit takes them the other way round
            if super::kiosk::kiosk_of(&d, &engine.lock().unwrap(), id).is_none() { return (200, json!({ "ok": false, "message": format!("NO KIOSK {}", id.to_uppercase()) })); }
            match sh.access.kiosk_new_key(id) {
                Some(key) => (200, json!({ "ok": true, "key": key, "path": format!("/kiosk/{id}?key={key}"), "message": format!("NEW KEY FOR KIOSK {}: THE OLD LINK STOPS WORKING", id.to_uppercase()) })),
                None => (200, json!({ "ok": false, "message": "KEY NOT SAVED" })),
            }
        }
        "POST /api/kiosk/revoke" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            let id = body["id"].as_str().unwrap_or("");
            if !sh.access.kiosk_revoke(id) { return (200, json!({ "ok": false, "message": "NO KEY TO REVOKE" })); }
            (200, json!({ "ok": true, "message": format!("KIOSK {} LOCKED OUT", id.to_uppercase()) }))
        }
        "GET /api/log/export" => {
            let view = cli_view(sh);
            let csv = q.get("format").map(|s| s == "csv").unwrap_or(false);
            let rows = log_rows(sh, &view);
            let (name, ctype, body) = if csv {
                (format!("qlx-trigger-log-{}.csv", stamp_utc()), "text/csv; charset=utf-8", super::persist::log_csv(&rows))
            } else {
                (format!("qlx-trigger-log-{}.json", stamp_utc()), "application/json; charset=utf-8", serde_json::to_string_pretty(&Value::Array(rows)).unwrap_or_default())
            };
            (200, json!({ "download": { "name": name, "type": ctype, "body": body } }))
        }
        "GET /api/diagnostics/export" => {
            let part = match q.get("part").map(|s| s.as_str()) { Some("overview") => "overview", Some("sacn") => "sacn", _ => "all" };
            let view = cli_view(sh);
            let (_, about) = route(sh, "GET", "/api/about", Value::Null, ctx);
            let (_, health) = route(sh, "GET", "/api/health", Value::Null, ctx);
            let mut report = json!({ "product": "QLX", "report": part, "exportedAt": crate::util::iso(now_ms()), "about": about, "health": health });
            if part != "sacn" {
                report["state"] = sh.engine.lock().unwrap().state_json();
                report["warnings"] = json!(sh.warnings.lock().unwrap().clone());
            }
            if part != "overview" { report["sacn"] = match &sh.mon { Some(m) => m.snapshot(None, false), None => json!({ "disabled": true }) }; }
            if part == "all" { report["log"] = Value::Array(log_rows(sh, &view)); }
            (200, json!({ "download": { "name": format!("qlx-diagnostics-{part}-{}.json", stamp_utc()), "body": serde_json::to_string_pretty(&report).unwrap_or_default() } }))
        }
        "GET /api/paths" => (200, json!({ "ok": true, "rows": path_rows(sh), "openFolder": super::persist::same_machine(&ctx.addr, ctx.forwarded) && super::persist::has_desktop(),
            "base": abs(show_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))), "file": abs(&sh.persist.paths_file) })),
        "POST /api/paths" => {
            if !is_setup(true) { return (200, json!({ "ok": false, "setup": false, "message": "SETUP LOCKED" })); }
            (200, set_path(sh, &body))
        }
        "POST /api/paths/open" => {
            if !super::persist::same_machine(&ctx.addr, ctx.forwarded) || !super::persist::has_desktop() { return (200, json!({ "ok": false, "message": "OPEN FOLDER: ONLY ON THE QLX MACHINE ITSELF" })); }
            let id = body["id"].as_str().unwrap_or("");
            let rows = path_rows(sh);
            let Some(row) = rows.iter().find(|r| r["id"] == id && r["path"].is_string()) else { return (200, json!({ "ok": false, "message": "NO SUCH PATH" })) };
            let p = PathBuf::from(row["path"].as_str().unwrap());
            let dir = if row["kind"] == "folder" { p } else { p.parent().map(|d| d.to_path_buf()).unwrap_or_default() };
            if !dir.exists() { return (200, json!({ "ok": false, "message": "FOLDER NOT MADE YET" })); }
            let opener = if cfg!(windows) { "explorer.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
            let _ = std::process::Command::new(opener).arg(&dir).spawn();
            (200, json!({ "ok": true, "message": format!("OPENED {}", dir.display()) }))
        }
        "POST /api/devnotes" => {
            #[cfg(feature = "dev-tools")]
            { let seq = *show_seq.lock().unwrap(); let eng = engine.lock().unwrap(); (200, super::devnotes::request(&eng, seq, &body)) }
            #[cfg(not(feature = "dev-tools"))]
            (200, json!({ "ok": false, "message": "DEV NOTES NOT IN THIS BUILD" }))
        }
        "POST /api/cmd" => (200, api_cmd(sh, &body, is_setup(false))),
        "POST /api/command" => {
            let view = cli_view(sh);
            let mode = if body["mode"] == "run" { "run" } else { "edit" };
            let space = body["space"].as_str().filter(|s| view["spaces"].get(*s).is_some());
            let cmds: Vec<&Value> = match (body.get("cmds").and_then(|v| v.as_array()), body.get("cmd")) { (Some(a), _) => a.iter().collect(), (_, Some(c)) => vec![c], _ => vec![] };
            if cmds.iter().any(|c| c["op"] == "lookchannels") { return (200, json!({ "ok": false, "message": "BATCH CHANNEL EDITS NEED AN OPEN LIBRARY ITEM" })); }
            let echo = cmds.iter().map(|c| print_line(&view, c, space, mode)).collect::<Vec<_>>().join(" ; ");
            if let Some(batch) = cmds.iter().find(|c| c["op"] == "lookchannel" && !c["changes"].is_null()) {
                if cmds.len() != 1 { return (200, json!({ "ok": false, "message": "RE-RECORD MUST BE A SINGLE BATCH", "echo": echo })); }
                let rev = format!("{}:{}", sh.instance, *sh.show_seq.lock().unwrap());
                if batch["revision"] != rev.as_str() { return (200, json!({ "ok": false, "conflict": "revision", "message": "SHOW CHANGED · REVIEW DRAFT AGAINST CURRENT VALUES", "echo": echo })); }
                let sp = batch["space"].as_str().unwrap_or("");
                let id = batch["id"].as_str().unwrap_or("");
                let eng = engine.lock().unwrap();
                if let Some(rt) = eng.rt_ref(sp).filter(|_| eng.show.spaces.contains_key(sp)) {
                    let active = if batch["kind"] == "look" { rt.base.as_ref().and_then(|b| b.look.as_deref()) == Some(id) } else { rt.overlays.iter().any(|o| o.overlay == id) };
                    if rt.on_air && active && batch["confirmedOnAir"] != true { return (200, json!({ "ok": false, "conflict": "onAir", "message": "TARGET IS ON AIR · REVIEW AGAIN TO CONFIRM", "echo": echo })); }
                }
            }
            let by: String = body["by"].as_str().filter(|b| !b.is_empty()).unwrap_or("panel").chars().take(40).collect();
            let input = format!("PANEL \"{}\"", echo.chars().take(100).collect::<String>());
            let mut r = api_command(engine, doc, show_seq, warnings, &sh.files, &body, &input, &by, is_setup(cmds.iter().any(|c| program::needs_setup(c))));
            if !cmds.is_empty() && r.get("setup") != Some(&json!(false)) { r["echo"] = json!(echo); }
            (200, r)
        }
        "POST /api/about/check" => {
            (
                200,
                json!({ "ok": true, "version": VERSION, "update": { "message": "UPDATE CHECK OFF" } }),
            )
        }
        _ => (404, json!({ "ok": false, "message": "NOT FOUND" })),
    }
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// What the output banner reads from the sender.
fn out_info(sh: &Shared) -> super::summary::OutInfo {
    // The sender's lock is let go before outputs_info takes the outputs lock: apply_outputs takes them the other way round.
    let sent = sh.sacn.lock().unwrap().as_ref().map(|o| (o.hold, o.killed, o.last_send.clone()));
    let mut o = match sent {
        Some((hold, killed, last_send)) => super::summary::OutInfo { enabled: true, hold, killed, last_send, ..outputs_info(sh) },
        None => outputs_info(sh),
    };
    o.control = control_info(sh, &o);
    o
}

/// Who holds each of the show's universes (Node `control()`): needs the sACN monitor.
fn control_info(sh: &Shared, o: &super::summary::OutInfo) -> Option<Value> {
    use super::sacn::Sent;
    let mon = sh.mon.as_ref()?;
    let (us, source_name): (Vec<u16>, String) = {
        let eng = sh.engine.lock().unwrap();
        let mut us: Vec<u16> = eng.show.spaces.values().flat_map(|s| s.universes.keys().copied()).collect();
        us.sort(); us.dedup();
        (us, eng.show.output.source_name.clone())
    };
    let fresh = o.last_send.as_ref().filter(|l| now_ms() - l.at <= 1500.0 && !o.killed && !o.hold);
    let mut own = std::collections::BTreeMap::new();
    let mut sources = vec![];
    for &u in &us {
        if let Some(l) = fresh {
            let m = l.universes.get(&u).map(|v| v.iter().filter_map(|s| if let Sent::Pri(p) = s { Some(*p) } else { None }).max()).unwrap_or(None);
            if let Some(m) = m { own.insert(u, m); }
        }
        for (_, pr, name) in mon.live_foreign(u) { sources.push((u, pr.map(|p| p as i64), name)); }
    }
    let pc = sh.pair_cfg.lock().unwrap().clone();
    let paired = sh.pair.lock().unwrap().is_some();
    let node = pc["node"].as_str().unwrap_or("A").to_string();
    if paired {
        let peer_node = pair_status(sh)["peer"]["node"].as_str().map(String::from).unwrap_or_else(|| if node == "A" { "B".into() } else { "A".into() });
        let pn: String = format!("{source_name} {peer_node}").chars().take(63).collect();
        Some(super::summary::control_of(&us, &own, &sources, &format!("QLX {node}"), Some((&pn, &format!("QLX {peer_node}")))))
    } else {
        Some(super::summary::control_of(&us, &own, &sources, "QLX", None))
    }
}

fn outputs_info(sh: &Shared) -> super::summary::OutInfo {
    let h = sh.outputs.lock().unwrap();
    super::summary::OutInfo { pair: Some(pair_status(sh)), mode: h.cfg.mode.clone(), kill: h.cfg.kill.clone(), other: h.cfg.other.as_ref().map(|_| h.cfg.other_json()), ..Default::default() }
}

/// RDM session calls: the context the session module needs, built from the server's state.
fn rdm_with<R>(sh: &Shared, f: impl FnOnce(&super::rdm_session::Ctx) -> R) -> R {
    let on_air = sh.engine.lock().unwrap().status(None).values().any(|s| s["onAir"] == true);
    let follower = pair_status(sh)["role"] == "follower";
    let targets: Vec<(String, String, String)> = sh.outputs.lock().unwrap().cfg.targets.iter()
        .filter(|t| t.protocol == "usbpro" && t.enabled).filter_map(|t| t.port.clone().map(|p| (t.id.clone(), t.name.clone(), p))).collect();
    let wrap = |l: Box<dyn super::usbdmx::SerialLink>| super::rdm_usb::ProRdm::new(l);
    f(&super::rdm_session::Ctx { sacn: &sh.sacn, slot: &sh.rdm, on_air, follower, targets, wrap: &wrap })
}

/// Push the OUTPUTS list to the sender (after an edit, a kill, or an adapter coming or going).
/// OUTPUT ON | BACKUP | OFF | KILL [TERMINATE] | RELEASE: the one path for the OUTPUT panel and the command line.
/// Never call with the engine locked: the outputs lock is taken before the engine's elsewhere (outputs_info), so the
/// command path runs this on its own thread.
fn output_action(sh: &Shared, action: &str, how: &str, by: &str) -> Result<String, String> {
    let kill = action == "kill";
    let release = action == "release";
    if !kill && !release && !["on", "backup", "off"].contains(&action) { return Err("OUTPUT ON, BACKUP, OFF, KILL OR RELEASE".into()); }
    if release && sh.outputs.lock().unwrap().cfg.kill.is_none() { return Ok("NOT KILLED".into()); }
    if kill && how != "stop" && how != "terminate" { return Err("KILL IS STOP OR TERMINATE".into()); }
    let op = if kill { json!({ "kill": { "how": how, "by": by } }) } else if release { json!({ "release": true }) } else { json!({ "mode": action }) };
    // Following with a leader answering: the leader sets a kill or release too; this copy applies it at once either way.
    let pair = sh.pair.lock().unwrap().clone();
    let mut asked = false;
    if kill || release {
        if let Some(p) = pair.clone().filter(|p| !p.leading()) {
            let st = p.status();
            if st["peer"]["ok"] == true && st["peer"]["role"] == "leader" {
                let k = if release { Value::Null } else { json!({ "how": how, "by": by }) };
                asked = true;
                thread::spawn(move || { let _ = p.post_peer("/api/peer/kill", &json!({ "kill": k }), 2000); });
            }
        }
    }
    let r = sh.outputs.lock().unwrap().edit(&op);
    let m = r?;
    apply_outputs(sh);
    let msg = if release { "OUTPUT RELEASED".to_string() }
        else if kill { format!("OUTPUT KILLED \u{b7} {}", if how == "terminate" { "STREAM TERMINATED" } else { "STOPPED" }) }
        else { m.clone() };
    sh.engine.lock().unwrap().log_push(json!({ "at": now_ms(), "input": if kill || release { "KILL" } else { "OUTPUT" }, "by": by, "cmd": null, "ok": true,
        "message": format!("{msg} \u{b7} {}", by.to_uppercase()).chars().take(160).collect::<String>() }));
    let tail = match &pair { Some(p) if kill || release => if asked { " \u{b7} LEADER ASKED" } else if p.leading() { " \u{b7} FOLLOWER COPIES IT" } else { " \u{b7} THIS COPY ONLY (NO LEADER)" }, _ => "" };
    Ok(if kill || release { format!("{m}{tail}") } else { m })
}

fn apply_outputs(sh: &Shared) {
    let e = sh.engine.lock().unwrap();
    let h = sh.outputs.lock().unwrap();
    if let Some(o) = sh.sacn.lock().unwrap().as_mut() {
        o.set_targets(h.sender_targets());
        o.backup = h.cfg.mode == "backup";
        o.set_kill(h.cfg.kill.as_ref().map(|k| k["how"].as_str().unwrap_or("stop")), &e.show);
    }
}

/// SETUP > OUTPUTS: the config view, plus what the panel reads beside it.
fn outputs_view_json(sh: &Shared, show_kind: &str) -> Value {
    let eng = sh.engine.lock().unwrap();
    let h = sh.outputs.lock().unwrap();
    let s = sh.sacn.lock().unwrap();
    let stats: Vec<(String, super::sacn::TargetStats)> = s.as_ref().map_or(vec![], |o| o.target_stats());
    let (held, artnet_held) = match s.as_ref() { Some(o) => (o.hold, h.cfg.mode == "backup" || o.priority_offset > 0), None => (true, false) };
    let mut v = super::outputs::outputs_view(&h.cfg, &h.nics, &super::outputs::ViewOpts { stats: &stats, show_kind, held, artnet_held, ports: &super::usbdmx::list_ports() });
    v["file"] = json!(h.file.display().to_string());
    v["engine"] = json!(if s.is_some() { "on" } else { "off" });
    v["unicast"] = json!(sh.unicast_text);
    let uni: Vec<(u16, i64)> = eng.show.spaces.values().flat_map(|sp| sp.universes.iter().map(|(u, m)| (*u, m.priority))).collect();
    let tg: Vec<(String, Option<i64>, Option<Vec<u16>>)> = v["targets"].as_array().unwrap().iter()
        .filter(|t| t["enabled"] == true && t["protocol"] == "sacn" && t["live"] == true)
        .map(|t| (t["name"].as_str().unwrap_or("").to_string(), t["priority"].as_i64(), t["universes"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as u16)).collect()))).collect();
    let backup_offset = s.as_ref().map_or(10, |o| o.backup_offset);
    let pc = sh.pair_cfg.lock().unwrap().clone();
    let pair_offset = if pc["enabled"] == true && pc["peer"] != "" { pc["priorityOffset"].as_i64() } else { None };
    v["plan"] = super::outputs::priority_plan(&uni, &tg, &h.cfg.mode, backup_offset, pair_offset, &h.cfg.other);
    v["pairOffset"] = json!(pair_offset);
    v["backupOffset"] = json!(backup_offset);
    v
}

fn api_look(sh: &Shared) -> Value {
    let first = first_start(sh);
    // out_info takes the engine lock itself (control_info): build it before this function holds the engine.
    let out = out_info(sh);
    let eng = sh.engine.lock().unwrap();
    let seq = *sh.show_seq.lock().unwrap();
    let d = sh.doc.lock().unwrap();
    let w = sh.warnings.lock().unwrap();
    let mut show = super::summary::show_summary(&eng, &d, seq, &w);
    show["firstStart"] = json!(first);
    json!({
        "show": show,
        "state": super::summary::runtime_state(&eng, seq, &sh.files.save_info(), &out),
        "version": VERSION,
    })
}

fn api_library(engine: &Arc<Mutex<LookEngine>>, kind: &str, id: &str, seq: u64) -> Value {
    let eng = engine.lock().unwrap();
    let channels = |entries: &[super::show::Entry]| -> Vec<Value> {
        let mut by: HashMap<String, Map<String, Value>> = HashMap::new();
        for e in entries {
            let value = entry_value(&eng.show, e);
            let entry = by.entry(e.f.clone()).or_default();
            if value.is_none() && entry.get(&e.p).and_then(|v| v.get("value")).is_some() {
                continue;
            }
            let mut row = json!({ "name": e.p, "value": value });
            if let EntryVal::Preset(pid) = &e.v {
                if let Some(pre_) = eng.show.presets.get(pid) {
                    row.as_object_mut()
                        .unwrap()
                        .insert("palette".into(), json!(pre_.name));
                }
            }
            entry.insert(e.p.clone(), row);
        }
        let mut list: Vec<Value> = by
            .into_iter()
            .map(|(fixture, params)| {
                json!({
                    "fixture": fixture,
                    "params": params.into_values().collect::<Vec<_>>(),
                })
            })
            .collect();
        list.sort_by(|a, b| {
            a.get("fixture")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .cmp(b.get("fixture").and_then(|v| v.as_str()).unwrap_or(""))
        });
        list
    };
    match kind {
        "look" => {
            let Some(lk_) = eng.show.looks.get(id) else {
                return json!({ "ok": false, "message": "NO SUCH LIBRARY ITEM" });
            };
            json!({ "ok": true, "seq": seq, "channels": channels(&lk_.entries) })
        }
        "overlay" => {
            let Some(ov_) = eng.show.overlays.get(id) else {
                return json!({ "ok": false, "message": "NO SUCH LIBRARY ITEM" });
            };
            json!({ "ok": true, "seq": seq, "channels": channels(&ov_.entries) })
        }
        "fx" => {
            let Some(def) = eng.show.effects.get(id) else {
                return json!({ "ok": false, "message": "NO SUCH LIBRARY ITEM" });
            };
            let Generator::Recipe(recipe) = &def.generator else {
                return json!({ "ok": true, "seq": seq, "targets": def.fixtures });
            };
            let fx_def = &recipe.fx;
            if fx_def.type_ == "chase" {
                let steps: Vec<Value> = fx_def.steps.iter().map(|s| json!(channels(&s.entries))).collect();
                return json!({ "ok": true, "seq": seq, "steps": steps });
            }
            let p = fx_def.param.as_deref().unwrap_or("intensity");
            let (min, max) = range_of(p);
            let mut out = json!({ "ok": true, "seq": seq, "targets": def.fixtures, "param": p, "min": min, "max": max });
            if fx_def.mode.as_deref() == Some("rel") {
                out["size"] = json!(fx_def.size);
            } else {
                out["low"] = json!(fx_def.low);
                out["high"] = json!(fx_def.high);
            }
            out
        }
        _ => json!({ "ok": false, "message": "NO SUCH LIBRARY ITEM" }),
    }
}

/// `place`: the show document with the new plan positions, checked by compiling it, swapped in and saved (as Node's
/// engine edit + onShowChange). Playback state carries on: no space, fixture or look changes.
fn run_place(
    eng: &mut LookEngine,
    cmd: &Value,
    doc: &Arc<Mutex<Value>>,
    show_seq: &Arc<Mutex<u64>>,
    warnings: &Arc<Mutex<Vec<String>>>,
    files: &ShowFiles,
) -> ExecResult {
    let refuse = |message: String| ExecResult { ok: false, message, ignored: false, ask: None };
    if let Some(problem) = check_place(&eng.show, cmd) {
        return refuse(problem.to_uppercase());
    }
    let positions = cmd.get("positions").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let current = doc.lock().unwrap().clone();
    let (next, mut message) = match place_edit(&current, &positions) {
        Ok(r) => r,
        Err(m) => return refuse(m),
    };
    let loaded = load_show(next);
    if let Some(e) = loaded.errors.first() {
        return refuse(format!("REFUSED: {}", e.to_uppercase()));
    }
    eng.set_show(loaded.show);
    *show_seq.lock().unwrap() += 1;
    *warnings.lock().unwrap() = loaded.warnings;
    *doc.lock().unwrap() = loaded.doc.clone();
    files.changed(&loaded.doc);
    if let Some(m) = files.save_info()["message"].as_str() {
        message = format!("{message} · {m}");
    }
    ExecResult { ok: true, message, ignored: false, ask: None }
}

/// `studio-lx --show=FILE --recover-access=NAME`, run on the controller: make NAME an Admin with a new temporary
/// password (printed once), authenticator off. The only way back in that doesn't need the Setup PIN or another Admin.
pub fn recover_access(show: &Path, name: &str) -> Result<String, String> {
    super::access::Access::new(sibling(show, "access.json"), None, 30.0).recover(name)
}

/// `<show without .qlx.json>.<ext>`: the files Node keeps beside the show (`.access.json`, `.settings.json`, ...).
/// `/api/about` `devTools`: null in a build without the feature, else where the notes go.
fn dev_tools_about() -> Value {
    #[cfg(feature = "dev-tools")]
    { json!({ "dir": super::devnotes::dir_text() }) }
    #[cfg(not(feature = "dev-tools"))]
    { Value::Null }
}

fn sibling(show: &Path, ext: &str) -> PathBuf {
    PathBuf::from(format!("{}.{ext}", base_of(show)))
}

fn base_of(show: &Path) -> String {
    let s = show.to_string_lossy();
    s.strip_suffix(".qlx.json").or_else(|| s.strip_suffix(".json")).unwrap_or(&s).to_string()
}


/// Run one command wherever it belongs: forwarded to the leader of a pair, a show edit, or the engine. Logged either way.
#[allow(clippy::too_many_arguments)]
fn exec_one(eng: &mut LookEngine, c: &Value, doc: &Arc<Mutex<Value>>, show_seq: &Arc<Mutex<u64>>, warnings: &Arc<Mutex<Vec<String>>>, files: &ShowFiles, input: &str, by: &str, forward: bool) -> ExecResult {
    // An account's role (HTTP requests only): editing needs Programmer, anything else that acts needs Operator.
    if let Some(r) = super::accounts::current_role() {
        let op = c.get("op").and_then(|v| v.as_str()).unwrap_or("");
        let need = if op == "place" || EDIT_OPS.contains(&op) { Role::Programmer } else { Role::Operator };
        if r < need && !program::needs_setup(c) {
            let msg = if r == Role::View { "READ ONLY".to_string() } else { format!("NEEDS {}", need.name().to_uppercase()) };
            let at = eng.now();
            eng.log_push(json!({ "at": at, "input": input, "by": by, "cmd": c, "ok": false, "message": msg }));
            return ExecResult { ok: false, message: msg, ignored: false, ask: None };
        }
    }
    if program::needs_setup(c) && !eng.setup {
        let at = eng.now();
        eng.log_push(json!({ "at": at, "input": input, "by": by, "cmd": c, "ok": false, "message": "SETUP PIN" }));
        return ExecResult { ok: false, message: "SETUP PIN".into(), ignored: false, ask: None };
    }
    // TEST FAILOVER and OUTPUT run on the copy they were given on: the output mode is this machine's, and OUTPUT KILL and
    // RELEASE ask the leader themselves.
    if forward && !matches!(c.get("op").and_then(|v| v.as_str()), Some("pairtest" | "output")) { if let Some(r) = eng.forward(c, input, by) { return r; } }
    let op = c.get("op").and_then(|v| v.as_str()).unwrap_or("");
    if op == "devnote" {
        #[cfg(feature = "dev-tools")]
        { let (ok, message) = super::devnotes::run(eng, *show_seq.lock().unwrap(), c, by); return ExecResult { ok, message, ignored: false, ask: None }; }
        #[cfg(not(feature = "dev-tools"))]
        return ExecResult { ok: false, message: "DEV NOTES NOT IN THIS BUILD".into(), ignored: false, ask: None };
    }
    if op == "pairtest" {
        if let Some(h) = eng.on_pairtest.clone() { return h(eng, c, input, by); }
    }
    if op == "output" {
        let at = eng.now();
        let (action, how) = (c["action"].as_str().unwrap_or(""), c["how"].as_str().unwrap_or("stop"));
        if ["kill", "release", "off"].contains(&action) && c["confirm"] != true {
            let q = match action {
                "kill" if how == "terminate" => "KILL OUTPUT \u{b7} SEND STREAM TERMINATED, RECEIVERS DROP QLX AT ONCE, EVERY TARGET, BOTH PAIR COPIES",
                "kill" => "KILL OUTPUT \u{b7} STOP SENDING, RECEIVERS HOLD THE LAST LOOK, EVERY TARGET, BOTH PAIR COPIES",
                "off" => "OUTPUT OFF \u{b7} EVERY TARGET STOPS (STREAM TERMINATED)",
                _ => "OUTPUT RELEASE \u{b7} QLX SENDS AGAIN AT ITS PRIORITY",
            }.to_string();
            let label = match action { "kill" => "KILL", "off" => "OFF", _ => "RELEASE" };
            let mut again = c.clone(); again["confirm"] = json!(true);
            return ExecResult { ok: false, message: q.clone(), ignored: false, ask: Some(json!({ "question": q, "options": [{ "label": label, "cmd": again }] })) };
        }
        let (ok, message) = match eng.on_output.clone() {
            Some(h) => match h(action, how, by) { Ok(m) => (true, m), Err(m) => (false, m) },
            None => (false, "OUTPUT NOT AVAILABLE".to_string()),
        };
        eng.log_push(json!({ "at": at, "input": input, "by": by, "cmd": c, "ok": ok, "message": message }));
        return ExecResult { ok, message, ignored: false, ask: None };
    }
    if op == "place" || EDIT_OPS.contains(&op) {
        let r = match op {
            "place" => run_place(eng, c, doc, show_seq, warnings, files),
            _ => run_edit(eng, c, doc, show_seq, warnings, files),
        };
        let at = eng.now();
        eng.log_push(json!({ "at": at, "input": input, "by": by, "cmd": c, "ok": r.ok, "message": r.message }));
        return r;
    }
    eng.exec_raw_logged(c, input, by)
}

/// The bar's view of the server.
struct BarSh<'a>(&'a Shared);
impl super::bar::BarHost for BarSh<'_> {
    fn view(&self) -> Arc<Value> { cli_view(self.0) }
    fn exec(&self, cmd: &Value, input: &str, by: &str, setup: bool) -> ExecResult {
        let sh = self.0;
        let mut eng = sh.engine.lock().unwrap();
        eng.setup = setup;
        let r = exec_one(&mut eng, cmd, &sh.doc, &sh.show_seq, &sh.warnings, &sh.files, input, by, true);
        eng.setup = false;
        r
    }
    fn show_seq(&self) -> u64 { *self.0.show_seq.lock().unwrap() }
    fn now(&self) -> f64 { self.0.engine.lock().unwrap().now() }
    fn space_state(&self, space: &str) -> (bool, bool) {
        self.0.engine.lock().unwrap().rt_ref(space).map_or((false, false), |r| (!r.programmer.is_empty(), r.on_air))
    }
}

/// The bar for a client, made on first use; a bar whose space has gone moves to the first one.
fn with_bar<R>(sh: &Shared, client: &str, by: &str, f: impl FnOnce(&mut super::bar::Bar) -> R) -> R {
    let first = sh.engine.lock().unwrap().show.spaces.keys().next().cloned().unwrap_or_default();
    let mut bars = sh.bars.lock().unwrap();
    if !bars.contains_key(client) {
        if bars.len() > 200 { bars.shift_remove_index(0); }
        bars.insert(client.to_string(), super::bar::Bar::new(first.clone(), "edit", by));
    }
    let known = sh.engine.lock().unwrap().show.spaces.contains_key(bars[client].space());
    let b = bars.get_mut(client).unwrap();
    if !known { b.set_space(&first); }
    f(b)
}

fn run_line(sh: &Shared, bar: &mut super::bar::Bar, line: &str, o: &super::bar::EnterOpts) -> Value {
    let host = BarSh(sh);
    let mut r = bar.enter(&host, line, o);
    r["bar"] = bar.bar(&host);
    r["mode"] = json!(bar.mode());
    r
}

/// A typed line from a control-room box (RossTalk `CMD <line>`, OSC `/qlx/cmd`): in RUN unless it says EDIT.
fn remote_line(sh: &Shared, by: &str, line: &str, space: Option<&str>, mode: &str) -> Value {
    let r = with_bar(sh, &format!("{by}:{mode}"), by, |bar| {
        bar.set_mode(mode);
        if let Some(sp) = space.filter(|s| !s.is_empty()) {
            if !sh.engine.lock().unwrap().show.spaces.contains_key(sp) { return json!({ "ok": false, "message": format!("NO SPACE {}", sp.to_uppercase()) }); }
            bar.set_space(sp);
        }
        // Set up in advance on the box that sends it: no question over 50 channels (nobody there to answer).
        run_line(sh, bar, line, &super::bar::EnterOpts { confirmed: true, ..Default::default() })
    });
    // A line that never reached the engine (it does not parse, no such space) leaves its reason in the trigger log.
    if r["ok"] != true && (r.get("incomplete").is_some() || r.get("bar").is_none()) {
        let shown: String = line.chars().take(120).collect();
        sh.engine.lock().unwrap().log_fail(&format!("CLI \"{shown}\""), by, r["message"].as_str().unwrap_or(""));
    }
    r
}

/// `POST /api/cmd`: the command line. client: a tab's id; line, or answer: n, or mode: edit|run, or space.
fn api_cmd(sh: &Shared, b: &Value, setup: bool) -> Value {
    use super::bar::EnterOpts;
    let client: String = b["client"].as_str().map(|c| c.chars().take(64).collect()).unwrap_or_default();
    if client.is_empty() { return json!({ "ok": false, "message": "NO CLIENT" }); }
    let by: String = b["by"].as_str().filter(|x| !x.is_empty()).unwrap_or("panel").chars().take(40).collect();
    let show_seq = *sh.show_seq.lock().unwrap();
    let host = BarSh(sh);
    let has = |k: &str| b.get(k).is_some();
    if has("fixturePick") && b["expectedShow"] != json!(show_seq) { return json!({ "ok": false, "message": "CHANNEL SELECTION TARGET CHANGED" }); }
    with_bar(sh, &client, &by, |bar| {
        let tail = |bar: &super::bar::Bar, mut r: Value| { r["bar"] = bar.bar(&host); r["mode"] = json!(bar.mode()); r };
        if has("libraryChannels") || has("librarySelection") {
            let selecting = has("librarySelection");
            let payload = if selecting { &b["librarySelection"] } else { &b["libraryChannels"] };
            if !payload.is_object() { return json!({ "ok": false, "message": "INVALID LIBRARY CHANNEL REQUEST" }); }
            let expected_open = b["expectedOpen"].as_u64();
            let show_matches = b["expectedShow"] == json!(show_seq);
            let r = if selecting { bar.select_library_channels(&host, payload, expected_open, show_matches) } else { bar.edit_channels(&host, payload, expected_open, show_matches) };
            return tail(bar, r);
        }
        if let Some(m) = b["mode"].as_str().filter(|m| !m.is_empty()) { bar.set_mode(m); }
        if has("ui") && !b["ui"].is_null() { bar.ui = b["ui"].as_str().filter(|u| ["run", "edit", "setup"].contains(u)).map(String::from); }
        if let Some(sp) = b["space"].as_str().filter(|s| !s.is_empty()) {
            if !sh.engine.lock().unwrap().show.spaces.contains_key(sp) { return json!({ "ok": false, "message": format!("NO SPACE {}", sp.to_uppercase()) }); }
            bar.set_space(sp);
        }
        if has("fixturePick") && !b["fixturePick"].is_null() {
            let pick = &b["fixturePick"];
            let r = if pick.is_object() { bar.pick_fixtures(&host, pick) } else { json!({ "ok": false, "message": "INVALID FIXTURE SELECTION" }) };
            return tail(bar, r);
        }
        if b["clear"] == "selection" { bar.clear_selection(); }
        if b["clear"] == "open" { bar.set_open(None); }
        if !b["answer"].is_null() {
            let n = b["answer"].as_f64().map(|n| n as i64).unwrap_or(-1);
            let r = bar.answer(&host, n, &EnterOpts { setup, ..Default::default() });
            return tail(bar, r);
        }
        if b["line"].is_null() {
            return json!({ "ok": true, "bar": bar.bar(&host), "mode": bar.mode(), "history": bar.history.iter().take(20).collect::<Vec<_>>() });
        }
        let line: String = qlx_cli::util::js_str(&b["line"]).chars().take(500).collect();
        let expected_open = if has("expectedShow") && b["expectedShow"] != json!(show_seq) { None } else { b["expectedOpen"].as_u64() };
        let o = EnterOpts { expected_open, expected_item: b.get("expectedItem").filter(|v| v.is_object()).cloned(), setup, confirmed: false };
        let mut r = bar.enter(&host, &line, &o);
        r["bar"] = bar.bar(&host);
        r["mode"] = json!(bar.mode());
        r
    })
}

/// The show-file edits: record, update, delete, copy, move, label, fields, convert, lookchannel(s), palvalue, home, and UNDO / REDO.
const EDIT_OPS: [&str; 16] = ["recording", "effect", "record", "delete", "copy", "move", "label", "fields", "convert", "lookchannel", "lookchannels", "palvalue", "home", "undo", "redo", "config"];

fn up_(s: &str) -> String { s.to_uppercase() }

fn swap_in(eng: &mut LookEngine, loaded: ShowLoad, doc: &Arc<Mutex<Value>>, show_seq: &Arc<Mutex<u64>>, warnings: &Arc<Mutex<Vec<String>>>, files: &ShowFiles) -> Option<String> {
    eng.set_show(loaded.show);
    *show_seq.lock().unwrap() += 1;
    *warnings.lock().unwrap() = loaded.warnings;
    *doc.lock().unwrap() = loaded.doc.clone();
    files.changed(&loaded.doc);
    files.save_info()["message"].as_str().map(String::from)
}

/// SAVE AS RECORDING: keep a capture's levels, then add its settings to the show.
fn save_recording(sh: &Shared, capture: &str, name: &str, space: &str, setup: bool) -> Value {
    let refuse = |m: &str| json!({ "ok": false, "message": m });
    if sh.pair.lock().unwrap().as_ref().is_some_and(|p| !p.leading()) { return refuse("SAVE ON THE LEADER"); }
    let found = sh.capture.view(Some(capture));
    if found["ok"] != true { return refuse("NO SUCH CAPTURE"); }
    let (lib, taken) = { let e = sh.engine.lock().unwrap(); if !e.show.spaces.contains_key(space) { return refuse("NO SUCH SPACE"); } (e.recordings.clone(), e.show.recordings.keys().cloned().collect::<Vec<_>>()) };
    let id = (1..).map(|n| format!("rec{n}")).find(|i| !taken.contains(i) && lib.raw(i).is_none()).unwrap_or_default();
    let (mut levels, stamp) = (found["capture"].clone(), now_ms() as u64);
    levels["stamp"] = json!(stamp);
    if let Err(m) = lib.save(&id, &levels) { return refuse(&m); }
    let name = if name.trim().is_empty() { found["capture"]["name"].as_str().unwrap_or(&id) } else { name.trim() };
    let mut entry = json!({ "name": name, "space": space, "fadeIn": 0, "fadeOut": 1, "stamp": stamp });
    // How long was captured, for the editor's IN and OUT. A snapshot has none.
    let length = lib.get(&id).map_or(0.0, |d| d.duration_ms) / 1000.0;
    if length > 0.0 { entry["length"] = json!(length); }
    let cmd = json!({ "op": "recording", "id": id, "recording": entry });
    let mut eng = sh.engine.lock().unwrap();
    eng.setup = setup;
    let r = exec_one(&mut eng, &cmd, &sh.doc, &sh.show_seq, &sh.warnings, &sh.files, "SAVE AS RECORDING", "api", false);
    eng.setup = false;
    if !r.ok { lib.remove(&id); }
    json!({ "ok": r.ok, "message": r.message, "recording": id })
}

/// A paired copy asks the leader for the level data of any recording it does not have, or has an older file for.
fn fetch_recordings(sh: &Shared) {
    let Some(pair) = sh.pair.lock().unwrap().clone() else { return };
    let (lib, ids) = { let e = sh.engine.lock().unwrap(); (e.recordings.clone(), e.show.recordings.keys().cloned().collect::<Vec<_>>()) };
    let missing: Vec<String> = {
        let doc = sh.doc.lock().unwrap();
        ids.into_iter().filter(|i| lib.get(i).is_none_or(|d| d.stamp != doc["recordings"][i.as_str()]["stamp"].as_u64().unwrap_or(d.stamp))).collect()
    };
    if missing.is_empty() || FETCHING.swap(true, std::sync::atomic::Ordering::SeqCst) { return; }
    thread::spawn(move || {
        for id in missing {
            match pair.post_peer("/api/peer/recording", &json!({ "id": id }), 10_000) {
                Ok(v) if v["ok"] == true => { let _ = lib.save(&id, &v["capture"]); }
                // The leader has no levels for this one: the others can still come.
                Ok(_) => {}
                Err(_) => break,
            }
        }
        FETCHING.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}
static FETCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn run_edit(
    eng: &mut LookEngine,
    cmd: &Value,
    doc: &Arc<Mutex<Value>>,
    show_seq: &Arc<Mutex<u64>>,
    warnings: &Arc<Mutex<Vec<String>>>,
    files: &ShowFiles,
) -> ExecResult {
    let refuse = |message: String| ExecResult { ok: false, message, ignored: false, ask: None };
    let op = cmd["op"].as_str().unwrap_or("");
    let now = eng.now();
    if op == "undo" || op == "redo" {
        let (word, none) = if op == "undo" { ("UNDONE", "NOTHING TO UNDO") } else { ("REDONE", "NOTHING TO REDO") };
        let step = if op == "undo" { eng.undo.last().cloned() } else { eng.redo.last().cloned() };
        let Some(step) = step else { return refuse(none.into()) };
        if step.setup && !eng.setup { return refuse("SETUP PIN".into()); }
        let loaded = load_show(step.doc.clone());
        if let Some(e) = loaded.errors.first() { return refuse(format!("REFUSED: {}", up_(e))); }
        let current = doc.lock().unwrap().clone();
        let remembered = super::engine::UndoStep { doc: current, label: step.label.clone(), setup: step.setup };
        if op == "undo" { eng.undo.pop(); eng.redo.push(remembered); if eng.redo.len() > 50 { eng.redo.remove(0); } }
        else { eng.redo.pop(); eng.undo.push(remembered); if eng.undo.len() > 50 { eng.undo.remove(0); } }
        swap_in(eng, loaded, doc, show_seq, warnings, files);
        let ids: Vec<String> = eng.runtime.spaces.keys().cloned().collect();
        for id in ids {
            let show_fx: Vec<String> = eng.show.fixtures.keys().cloned().collect();
            eng.rt(&id).programmer.retain(|e| show_fx.contains(&e.f));
        }
        eng.runtime.seq += 1;
        return ExecResult { ok: true, message: format!("{word}: {}", up_(if step.label.is_empty() { "EDIT" } else { &step.label })), ignored: false, ask: None };
    }
    let current = doc.lock().unwrap().clone();
    if op == "effect" || op == "recording" {
        let edit = if op == "effect" { super::effects::effect_edit } else { super::recordings::edit };
        let (next, mut message) = match edit(&current, cmd) { Ok(r) => r, Err(m) => return refuse(m) };
        let loaded = load_show(next);
        if let Some(e) = loaded.errors.first() { return refuse(format!("REFUSED: {}", up_(e))); }
        eng.undo.push(super::engine::UndoStep { doc: current, label: message.clone(), setup: false });
        if eng.undo.len() > 50 { eng.undo.remove(0); }
        eng.redo.clear();
        if let Some(problem) = swap_in(eng, loaded, doc, show_seq, warnings, files) { message = format!("{message} \u{b7} {problem}"); }
        eng.runtime.seq += 1;
        return ExecResult { ok: true, message, ignored: false, ask: None };
    }
    let view = program::program_view(eng, &current);
    if let Some(problem) = program::check_edit(&view, cmd) { return refuse(up_(&problem)); }
    let sp = cmd["space"].as_str().unwrap_or("").to_string();
    // A channel edit of what is on air asks first.
    if (op == "lookchannel" || op == "lookchannels") && cmd["confirmOnAir"] != true && cmd["confirmedOnAir"] != true {
        let id = cmd["id"].as_str().unwrap_or("");
        if let Some(rt) = eng.rt_ref(&sp) {
            let live = if cmd["kind"] == "look" { rt.base.as_ref().and_then(|b| b.look.as_deref()) == Some(id) }
                else { rt.overlays.iter().any(|i| i.overlay == id && eng.show.overlays.get(id).map_or(false, |ov_| !super::resolve::overlay_done(ov_, i, now))) };
            if rt.on_air && live {
                let item_name = view[program::section_of(cmd["kind"].as_str().unwrap_or(""))][id]["name"].as_str().unwrap_or("").to_string();
                let change = if op == "lookchannels" { format!("SET {} CH AT {}%", cmd["fixtures"].as_array().map_or(0, |a| a.len()), qlx_cli::util::js_str(&cmd["level"])) }
                    else { format!("{} CHANNEL {}", if cmd["level"].is_null() { "REMOVE" } else { "SET" }, up_(&qlx_cli::util::js_str(&cmd["fixture"]))) };
                let question = format!("{} IS ON AIR · {change}?", up_(&item_name));
                let mut c2 = cmd.clone();
                c2["confirmOnAir"] = json!(true);
                return ExecResult { ok: false, message: question.clone(), ignored: false, ask: Some(json!({ "question": question, "options": [{ "label": "SAVE ON AIR", "cmd": c2 }] })) };
            }
        }
    }
    if op == "convert" {
        let kind = cmd["kind"].as_str().unwrap_or("");
        let id = cmd["id"].as_str().unwrap_or("");
        let ov_ = &view[program::section_of(kind)][id];
        if let Some(rt) = eng.rt_ref(ov_["space"].as_str().unwrap_or("")) {
            let name = up_(ov_["name"].as_str().unwrap_or(""));
            if kind == "look" && rt.base.as_ref().and_then(|b| b.look.as_deref()) == Some(id) { return refuse(format!("{name} IS UP · TAKE ANOTHER LOOK FIRST")); }
            if kind == "overlay" && rt.overlays.iter().any(|i| i.overlay == id && eng.show.overlays.get(id).map_or(false, |ov_| !super::resolve::overlay_done(ov_, i, now))) { return refuse(format!("{name} IS IN · TAKE IT OUT FIRST")); }
        }
    }
    let programmer: Vec<Value> = eng.rt_ref(&sp).map(|r| r.programmer.iter().map(super::runtime_json::entry_json).collect()).unwrap_or_default();
    let result = match op {
        "record" => {
            let stage = || {
                let sp_ = &eng.show.spaces[&sp];
                let mut rt = eng.rt_ref(&sp).cloned().unwrap_or_default();
                rt.safe = false;
                // The look, not a frame of whatever effect is running over it.
                let opts = ResolveOpts { preview: false, masters: false, bus: false };
                let st = super::resolve::resolve_space(&eng.show, sp_, &rt, now, &opts);
                let home = super::resolve::home_state(&eng.show, sp_);
                let (mut shown, mut homes) = (vec![], vec![]);
                for f in &sp_.fixtures {
                    let mut ps: Vec<&String> = eng.show.fixtures[f].params.iter().collect();
                    ps.sort_by_key(|p| (super::params::PARAMS.iter().position(|x| x == &p.as_str()).unwrap_or(99), p.to_string()));
                    for p in ps {
                        if let Some(v) = st.get(f).and_then(|m| m.get(p)) { shown.push((f.clone(), p.clone(), *v)); }
                        if let Some(h) = home.get(f).and_then(|m| m.get(p)) { homes.push((f.clone(), p.clone(), *h)); }
                    }
                }
                program::Stage { shown, home: homes }
            };
            let c = program::RecordCtx { show: &view, doc: &current, programmer: &programmer, stage: Some(&stage) };
            program::record(&c, cmd)
        }
        "convert" => program::convert(&view, &current, cmd),
        "home" => program::home_edit(&current, cmd),
        "palvalue" => program::palette_value(&view, &current, cmd),
        "config" => program::config_edit(&current, cmd),
        "lookchannel" | "lookchannels" => program::look_channel(&view, &current, cmd),
        _ => program::housekeeping(&view, &current, cmd),
    };
    let r = match result { Ok(r) => r, Err(s) => return ExecResult { ok: false, message: s.message, ignored: false, ask: s.ask } };
    let loaded = load_show(r.doc);
    if let Some(e) = loaded.errors.first() { return refuse(format!("REFUSED: {}", up_(e))); }
    eng.undo.push(super::engine::UndoStep { doc: current, label: r.message.clone(), setup: program::needs_setup(cmd) });
    if eng.undo.len() > 50 { eng.undo.remove(0); }
    eng.redo.clear();
    swap_in(eng, loaded, doc, show_seq, warnings, files);
    if let (Some(p), true) = (r.programmer, !sp.is_empty()) {
        let fixtures: Vec<String> = eng.show.fixtures.keys().cloned().collect();
        eng.rt(&sp).programmer = p.iter().filter_map(super::runtime_json::entry_of).filter(|e| fixtures.contains(&e.f)).collect();
    }
    eng.runtime.seq += 1;
    ExecResult { ok: true, message: r.message, ignored: false, ask: None }
}

fn api_command(
    engine: &Arc<Mutex<LookEngine>>,
    doc: &Arc<Mutex<Value>>,
    show_seq: &Arc<Mutex<u64>>,
    warnings: &Arc<Mutex<Vec<String>>>,
    files: &ShowFiles,
    body: &Value,
    input: &str,
    by: &str,
    setup: bool,
) -> Value {
    let cmds: Vec<Value> = if let Some(arr) = body.get("cmds").and_then(|v| v.as_array()) {
        arr.clone()
    } else if let Some(c) = body.get("cmd") {
        vec![c.clone()]
    } else {
        return json!({ "ok": false, "message": "NO COMMAND" });
    };
    if cmds.is_empty() {
        return json!({ "ok": false, "message": "NO COMMAND" });
    }
    if cmds.iter().any(program::needs_setup) && !setup { return json!({ "ok": false, "setup": false, "message": "SETUP PIN" }); }
    let mut eng = engine.lock().unwrap();
    eng.setup = setup;
    let mut last = ExecResult {
        ok: true,
        message: String::new(),
        ignored: false,
        ask: None,
    };
    for c in &cmds {
        last = exec_one(&mut eng, c, doc, show_seq, warnings, files, input, by, true);
        if !last.ok {
            break;
        }
    }
    eng.setup = false;
    let mut r = json!({ "ok": last.ok, "message": last.message });
    if last.ignored { r["ignored"] = json!(true); }
    if let Some(a) = last.ask { r["ask"] = a; }
    r
}

#[allow(dead_code)]
fn _ov_lvl(eng: &LookEngine, id: &str, now: f64) -> Option<f64> {
    let ov_ = eng.show.overlays.get(id)?;
    let rt = eng.rt_ref(&ov_.space)?;
    let i = rt.overlays.iter().find(|i| i.overlay == id)?;
    Some(overlay_level(ov_, i, now))
}

#[allow(dead_code)]
fn _opts() -> ResolveOpts {
    ResolveOpts::default()
}

fn abs(p: &Path) -> String {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).display().to_string()
}

/// `2026-12-15-0942` (UTC; Node uses the machine's local time).
fn stamp_utc() -> String {
    let t = crate::util::iso(now_ms());
    format!("{}-{}{}", &t[..10], &t[11..13], &t[14..16])
}

/// A whole new show document (OPEN, RESTORE): checked like a file from disk, refused whole on the first error, else
/// swapped in as an edit is (what is up stays up where it still exists).
fn replace_doc(sh: &Shared, new_doc: Value, why: &str) -> Value {
    let loaded = super::show::load_show(new_doc);
    if let Some(e) = loaded.errors.first() {
        return json!({ "ok": false, "message": format!("REFUSED: {}", e.to_uppercase()) });
    }
    let mut eng = sh.engine.lock().unwrap();
    eng.undo.clear();
    eng.redo.clear();
    eng.set_show(loaded.show);
    *sh.show_seq.lock().unwrap() += 1;
    *sh.warnings.lock().unwrap() = loaded.warnings;
    *sh.doc.lock().unwrap() = loaded.doc.clone();
    sh.files.changed(&loaded.doc);
    let msg = format!("{why}: {} FIXTURES, {} LOOKS", eng.show.fixtures.len(), eng.show.looks.len());
    json!({ "ok": true, "message": msg })
}

/// A log entry as the panel reads it (Node `logEntry`). `line` is the op until the command printer is ported.
/// The compiled show as the command parser reads it, rebuilt when the show changes.
pub(crate) fn cli_view(sh: &Shared) -> Arc<Value> {
    let seq = *sh.show_seq.lock().unwrap();
    let mut c = sh.cli_view.lock().unwrap();
    if let (true, Some(v)) = (c.0 == seq, c.1.as_ref()) { return Arc::clone(v); }
    let v = Arc::new(super::cli_view::parse_view(&sh.engine.lock().unwrap(), &sh.doc.lock().unwrap()));
    *c = (seq, Some(Arc::clone(&v)));
    v
}

/// A command as the canonical line (the log and the deck echo show this).
pub(crate) fn print_line(view: &Value, cmd: &Value, space: Option<&str>, mode: &str) -> String {
    qlx_cli::print::print_command(view, cmd, &qlx_cli::print::PCtx { space, mode })
}

pub(crate) fn log_entry(view: &Value, e: &Value) -> Value {
    let cmd = e.get("cmd").filter(|c| c.is_object());
    let mut o = json!({
        "at": e["at"], "input": e["input"], "by": e["by"], "ok": e["ok"],
        "message": e.get("message").cloned().unwrap_or(json!("")),
        "line": cmd.map_or(String::new(), |c| print_line(view, c, None, "")),
        "space": cmd.and_then(|c| c.get("space")).filter(|s| s.is_string()).cloned().unwrap_or(Value::Null),
    });
    if let Some(w) = e.get("who").filter(|w| w.is_object()) { o["who"] = w.clone(); }
    o
}

/// Every log entry (the file's, when there is one), shaped as `GET /api/log` does.
fn log_rows(sh: &Shared, view: &Value) -> Vec<Value> {
    let entries: Vec<Value> = match sh.persist.log.lock().unwrap().as_ref() {
        Some(t) => t.all(),
        None => sh.engine.lock().unwrap().log.clone(),
    };
    entries.iter().map(|e| log_entry(view, e)).collect()
}

fn stat_fields(p: &Path) -> Value {
    match std::fs::metadata(p) {
        Ok(m) => json!({ "exists": true, "size": if m.is_dir() { Value::Null } else { json!(m.len()) },
            "at": m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| crate::util::iso(d.as_secs_f64() * 1000.0)) }),
        Err(_) => json!({ "exists": false }),
    }
}

fn default_path(sh: &Shared, id: &str) -> PathBuf {
    let base = base_of(&sh.show_path);
    let dir = super::persist::absolute(&sh.show_path).parent().map(|d| d.to_path_buf()).unwrap_or_default();
    match id {
        "state" => PathBuf::from(format!("{base}.state.json")),
        "log" => PathBuf::from(format!("{base}.log.jsonl")),
        "history" => PathBuf::from(format!("{base}.history")),
        _ => if dir.file_name().map_or(false, |n| n == "shows") { dir } else { dir.join("shows") },
    }
}

/// SETTINGS > SYSTEM > PATHS rows: every file QLX writes, where it is, and the few that can move.
fn path_rows(sh: &Shared) -> Vec<Value> {
    let p = &sh.persist;
    let base = base_of(&sh.show_path);
    let moved = p.moved.lock().unwrap().clone();
    let row_mov = |id: &str, label: &str, scope: &str, path: PathBuf, note: &str, start: bool, start_opt: &str| {
        let (kind, _, _) = super::persist::movable(id).unwrap();
        let ap = super::persist::absolute(&path);
        let mut o = json!({ "id": id, "label": label, "scope": scope, "kind": kind, "path": ap.display().to_string(), "movable": !start,
            "why": if start { json!(format!("SET AT START ({start_opt})")) } else { Value::Null },
            "source": if start { "START OPTION" } else if moved.contains_key(id) { "MOVED" } else { "DEFAULT" },
            "default": super::persist::absolute(&default_path(sh, id)).display().to_string(), "note": note });
        for (k, v) in stat_fields(&ap).as_object().unwrap() { o[k] = v.clone(); }
        o
    };
    let fixed = |id: &str, label: &str, scope: &str, kind: &str, path: PathBuf, why: &str, note: Option<&str>| {
        let ap = super::persist::absolute(&path);
        let mut o = json!({ "id": id, "label": label, "scope": scope, "kind": kind, "path": ap.display().to_string(), "movable": false, "why": why, "note": note });
        for (k, v) in stat_fields(&ap).as_object().unwrap() { o[k] = v.clone(); }
        o
    };
    let out_file = sh.outputs.lock().unwrap().file.clone();
    let mut rows = vec![
        fixed("show", "SHOW FILE \u{b7} AUTOSAVE", "SHOW", "file", sh.show_path.clone(), "SET AT START (--show, --data). OPEN AND SAVE AS CHANGE THE SHOW, NOT THIS FILE", Some("EVERY CHANGE WRITTEN HERE")),
        row_mov("shows", "SHOWS FOLDER", "MACHINE", sh.files.lib(), "SAVE AS, OPEN", sh.library_cli, "--library"),
        row_mov("history", "SHOW HISTORY", "SHOW", sh.files.hist(), "COPIES ALREADY MADE STAY IN THE OLD FOLDER", false, ""),
        row_mov("state", "STATE", "SHOW", p.state_file.lock().unwrap().clone(), "LIVE LEVELS, PROGRAMMER, OVERLAYS, FX. MOVED LIVE; OLD FILE KEPT", p.start_state, "--state"),
        fixed("statehist", "STATE HISTORY", "SHOW", "folder", PathBuf::from(format!("{base}.state-history")), "FOLLOWS THE SHOW FILE", Some("RESET STATE COPIES")),
    ];
    if p.log.lock().unwrap().is_some() {
        rows.push(row_mov("log", "TRIGGER LOG", "SHOW", p.log_file.lock().unwrap().clone(), "ROLLS TO .1 .. .3 AT 5 MB; OLD FILE KEPT", p.start_log, "--log"));
    }
    rows.extend([
        fixed("rev", "SAVE VERSION", "SHOW", "file", PathBuf::from(format!("{base}.rev.json")), "FOLLOWS THE SHOW FILE", None),
        fixed("settings", "TABLET DEFAULTS", "SHOW", "file", sh.settings_file.clone(), "FOLLOWS THE SHOW FILE", None),
        fixed("access", "SETUP PIN, KIOSK KEYS", "SHOW", "file", PathBuf::from(format!("{base}.access.json")), "HOLDS THE SETUP PIN: STAYS BESIDE THE SHOW FILE", None),
        fixed("pair", "PAIR", "SHOW", "file", sh.pair_file.clone(), "FOLLOWS THE SHOW FILE; START OPTIONS OVERRIDE IT", None),
        fixed("paths", "PATHS", "SHOW", "file", p.paths_file.clone(), "HOLDS THESE MOVES: MUST BE FOUND BESIDE THE SHOW FILE", None),
        fixed("outputs", "OUTPUTS", "MACHINE", "file", out_file, "SET AT START (--outputs, --data)", None),
    ]);
    if let Some(f) = sh.locations.config_file() {
        rows.push(fixed("locations", "LOCATIONS", "MACHINE", "file", f, "SET AT START (QLX_LOCATIONS_FILE, --data)", None));
    }
    if let Some(d) = sh.locations.token_dir.clone() {
        rows.push(fixed("tokens", "LOCATION SIGN-INS", "MACHINE", "folder", d, "BESIDE LOCATIONS; TOKENS, NOT SHOWN", None));
    }
    if let Some(d) = sh.https.dir() {
        rows.push(fixed("tls", "HTTPS CERTIFICATES", "MACHINE", "folder", d, "SET AT START (--tls-dir, --cert)", None));
    }
    if sh.viewer_on {
        rows.push(fixed("viewer", "VIEWER PACK", "SHOW", "folder", viewer_pack_dir(sh).unwrap_or_else(|| sh.show_pack.clone()), "SET AT START (--viewer-pack) OR <show>.viewer", None));
    }
    rows
}

fn set_path(sh: &Shared, b: &Value) -> Value {
    use super::persist::{absolute, check_new_path, movable};
    let p = &sh.persist;
    let id = b["id"].as_str().unwrap_or("").to_string();
    let rows = path_rows(sh);
    let Some(row) = rows.iter().find(|r| r["id"] == id.as_str()) else { return json!({ "ok": false, "message": "NO SUCH PATH" }) };
    if row["movable"] != true { return json!({ "ok": false, "message": row["why"].as_str().unwrap_or("THIS PATH CAN'T MOVE") }); }
    let reset = b["reset"] == json!(true) || b["reset"] == json!(1);
    let base = absolute(&sh.show_path).parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let raw = if reset { default_path(sh, &id).display().to_string() } else { b["path"].as_str().unwrap_or("").to_string() };
    let others: Vec<PathBuf> = rows.iter().filter(|r| r["id"] != id.as_str()).filter_map(|r| r["path"].as_str().map(PathBuf::from)).collect();
    let newp = match check_new_path(&id, &raw, &base, &others, &[]) { Ok(x) => x, Err(m) => return json!({ "ok": false, "message": m }) };
    if newp == PathBuf::from(row["path"].as_str().unwrap_or("")) { return json!({ "ok": true, "message": "NO CHANGE", "rows": rows }); }
    if id == "state" && newp.exists() && b["overwrite"] != json!(true) { return json!({ "ok": false, "exists": true, "message": "A FILE IS THERE: REPLACE IT WITH THE RUNNING STATE?" }); }
    match id.as_str() {
        "state" => {
            let (st, sq) = { let e = sh.engine.lock().unwrap(); (e.state_json(), e.runtime.seq) };
            if let Err(e) = super::files::write_json_atomic(&newp, &st) { return json!({ "ok": false, "message": format!("NOT MOVED: {e}") }); }
            *p.state_file.lock().unwrap() = newp.clone();
            *p.saved_seq.lock().unwrap() = sq;
        }
        "log" => { *p.log.lock().unwrap() = Some(super::persist::TriggerLog::open(&newp)); *p.log_file.lock().unwrap() = newp.clone(); }
        "history" => sh.files.set_hist(newp.clone()),
        _ => sh.files.set_lib(newp.clone()),
    }
    {
        let mut m = p.moved.lock().unwrap();
        if reset { m.remove(&id); } else { m.insert(id.clone(), json!(newp.display().to_string())); }
        if let Err(e) = super::files::write_json_atomic(&p.paths_file, &Value::Object(m.clone())) { return json!({ "ok": false, "message": format!("NOT MOVED: {e}") }); }
    }
    let label = movable(&id).unwrap().2;
    let msg = format!("{label} \u{b7} {}", newp.display());
    json!({ "ok": true, "message": msg, "rows": path_rows(sh) })
}

/// A kiosk's own two calls: its state (GET) and a fire (POST .../fire), each with the kiosk's key.
fn kiosk_call(sh: &Shared, method: &str, id: &str, fire: bool, q: &HashMap<String, String>, body: &Value, ctx: &ReqCtx) -> (u16, Value) {
    let key = body["key"].as_str().map(String::from).or_else(|| q.get("key").cloned()).or_else(|| ctx.kiosk_key.clone()).unwrap_or_default();
    let d = sh.doc.lock().unwrap().clone();
    let mut eng = sh.engine.lock().unwrap();
    let def = super::kiosk::kiosk_of(&d, &eng, id);
    let kiosk_def = def.as_ref().filter(|_| sh.access.kiosk_key_ok(id, &key));
    // SETUP > KIOSKS previews a kiosk with the Setup session: what it shows, never a fire.
    let pv = q.get("preview").filter(|s| !s.is_empty());
    if kiosk_def.is_none() {
        if let (Some(pv), Some(def), false) = (pv, def.as_ref(), fire) {
            if sh.access.is_setup(Some(pv), false) { let mut o = super::kiosk::state(&eng, &d, def); o["preview"] = json!(true); return (200, o); }
        }
        if pv.is_some() { return (403, json!({ "ok": false, "message": "PREVIEW: UNLOCK SETUP AGAIN (THE SETUP SESSION ENDED)" })); }
        return (403, json!({ "ok": false, "message": "THIS KIOSK IS NOT SET UP: ASK FOR A NEW LINK" }));
    }
    let kiosk_def = kiosk_def.unwrap();
    if !fire { return (200, super::kiosk::state(&eng, &d, kiosk_def)); }
    if method != "POST" { return (405, json!({ "ok": false, "message": "POST" })); }
    if body.get("ext").map_or(false, |e| !e.is_null()) {
        let cmds = match super::kiosk::ext_cmds(&eng, kiosk_def, body) { Ok(c) => c, Err(r) => return (200, r) };
        let by = format!("KIOSK {}", kiosk_def["name"].as_str().unwrap_or(""));
        let mut last = ExecResult { ok: true, message: String::new(), ignored: false, ask: None };
        for c in &cmds {
            last = exec_one(&mut eng, c, &sh.doc, &sh.show_seq, &sh.warnings, &sh.files, &by, &format!("kiosk {id}"), true);
            if !last.ok { break; }
        }
        let mut o = json!({ "ok": last.ok, "message": last.message });
        o["state"] = super::kiosk::state(&eng, &d, kiosk_def);
        return (200, o);
    }
    let cmd = match super::kiosk::fire_cmd(&eng, &d, kiosk_def, body) { Ok(c) => c, Err(r) => return (200, r) };
    let r = exec_one(&mut eng, &cmd, &sh.doc, &sh.show_seq, &sh.warnings, &sh.files, &format!("KIOSK {}", kiosk_def["name"].as_str().unwrap_or("")), &format!("kiosk {id}"), true);
    let mut o = json!({ "ok": r.ok, "message": r.message });
    if r.ignored { o["ignored"] = json!(true); }
    o["state"] = super::kiosk::state(&eng, &d, kiosk_def);
    (200, o)
}

fn show_kind(sh: &Shared) -> String {
    sh.doc.lock().unwrap().get("showKind").and_then(|v| v.as_str()).unwrap_or("").to_string()
}

/// Re-read the adapters; rebind the sender when an address came or went (or on force).
fn refresh_adapters(sh: &Shared, force: bool) -> bool {
    let nics = super::outputs::list_adapters();
    {
        let mut h = sh.outputs.lock().unwrap();
        if !force && h.nics == nics { return false; }
        h.nics = nics;
    }
    apply_outputs(sh);
    true
}

/// SETUP > OUTPUTS > LIVE: the last frame of each universe this target sends.
fn outputs_live(sh: &Shared, id: &str) -> Value {
    let (t, view) = {
        let h = sh.outputs.lock().unwrap();
        let Some(t) = h.cfg.targets.iter().find(|x| x.id == id).cloned() else { return json!({ "ok": false, "message": format!("NO TARGET {id}") }) };
        drop(h);
        (t, outputs_view_json(sh, &show_kind(sh)))
    };
    let v = view["targets"].as_array().unwrap().iter().find(|x| x["id"] == id).cloned().unwrap_or(Value::Null);
    let mut frames: std::collections::BTreeMap<u16, Vec<u8>> = Default::default();
    if let Some(o) = sh.sacn.lock().unwrap().as_ref() {
        for sp in o.last.values() {
            for (u, data) in sp {
                if t.universes.as_ref().map_or(false, |l| !l.contains(u)) { continue; }
                let cur = frames.entry(*u).or_insert_with(|| vec![0; 512]);
                for (i, b) in data.iter().take(512).enumerate() { if *b > cur[i] { cur[i] = *b; } }
            }
        }
    }
    let sending = v["state"] == "ok";
    json!({ "ok": true, "id": id, "name": t.name, "protocol": v["protocolLabel"], "bind": v["bindText"], "state": v["state"], "stateText": v["stateText"],
        "packets": v["packets"], "errors": v["errors"],
        "universes": frames.iter().map(|(u, d)| json!({ "universe": u, "data": if sending { json!(crate::util::b64_encode(d)) } else { Value::Null } })).collect::<Vec<_>>() })
}

/// This machine's address on the link to the peer: the adapter in the peer's subnet, else the first adapter.
fn self_address(nics: &[super::outputs::Adapter], peer: &str) -> Option<String> {
    let host = peer.split_once("://").map(|x| x.1).unwrap_or(peer).rsplit_once(':').map(|x| x.0).unwrap_or("");
    if super::outputs::is_ipv4(host) {
        let n = |s: &str| s.split('.').fold(0u32, |a, x| (a << 8) | x.parse::<u32>().unwrap_or(0));
        if let Some(h) = nics.iter().find(|a| a.netmask.as_deref().map_or(false, |m| super::outputs::is_ipv4(m) && n(&a.ip) & n(m) == n(host) & n(m))) { return Some(h.ip.clone()); }
    }
    nics.first().map(|a| a.ip.clone())
}

fn pair_view(sh: &Shared, q: &HashMap<String, String>, revealed: bool) -> Value {
    let cfg = sh.pair_cfg.lock().unwrap().clone();
    let show_name = sh.engine.lock().unwrap().show.name.clone();
    let ov = outputs_view_json(sh, &show_kind(sh));
    let port = sh.port;
    let mut config = cfg.clone();
    config["keySet"] = json!(cfg["key"] != "");
    if !(q.contains_key("reveal") && revealed) { config.as_object_mut().unwrap().remove("key"); }
    let mut v = json!({ "ok": true });
    for (k, x) in pair_status(sh).as_object().cloned().unwrap_or_default() { v[k] = x; }
    v["self"] = json!({ "host": super::pair::hostname(), "instance": sh.instance, "port": port, "show": show_name, "version": VERSION });
    v["fromCli"] = json!(sh.pair_from_cli);
    v["defaults"] = super::pair::defaults();
    v["limits"] = super::pair::limits();
    v["version"] = json!(VERSION);
    v["show"] = json!(show_name);
    v["selfUrl"] = json!(self_url(sh));
    v["output"] = { let out = out_info(sh); super::summary::output_status(&sh.engine.lock().unwrap().show, &out, self_url(sh).as_deref()) };
    v["plan"] = ov["plan"].clone();
    v["config"] = config;
    v
}

/// `http://<this machine's address on the link>:<port>`.
fn self_url(sh: &Shared) -> Option<String> {
    let peer = sh.pair_cfg.lock().unwrap()["peer"].as_str().unwrap_or("").to_string();
    self_address(&sh.outputs.lock().unwrap().nics, &peer).map(|ip| format!("http://{ip}:{}", sh.port))
}

// ---------------------------------------------------------------- pair runtime

/// The pair's status as the panel reads it: the running pair's, or "not paired" (with why it is not running).
pub(crate) fn pair_status(sh: &Shared) -> Value {
    let mut v = pair_status_base(sh);
    if let Some(f) = sh.fail_test.lock().unwrap().as_ref() { v["failTest"] = f.clone(); }
    v
}

fn pair_status_base(sh: &Shared) -> Value {
    if let Some(p) = sh.pair.lock().unwrap().as_ref() { return p.status(); }
    let cfg = sh.pair_cfg.lock().unwrap().clone();
    let mut v = json!({ "paired": false, "node": cfg["node"], "role": null, "enabled": cfg["enabled"] });
    if let Some(i) = sh.pair_ignored.lock().unwrap().as_ref() { v["ignored"] = json!(i); }
    v
}

const PAIR_NO_KEY: &str = "PAIR KEY NEEDED \u{b7} RUNNING ALONE";
const PAIR_SELF: &str = "PAIR FILE POINTS AT THIS COPY \u{b7} IGNORED";

/// The show's identity, so the leader sends its show only when it changed (a new random tag per change).
fn doc_tag_get(sh: &Shared) -> String {
    let seq = *sh.show_seq.lock().unwrap();
    let mut t = sh.doc_tag.lock().unwrap();
    if t.0 != seq || t.1.is_empty() {
        let mut b = [0u8; 12];
        getrandom::getrandom(&mut b).ok();
        *t = (seq, b.iter().map(|x| format!("{x:02x}")).collect());
    }
    t.1.clone()
}

struct ServerEnv { sh: Shared }

impl super::peer::Env for ServerEnv {
    fn now(&self) -> f64 { now_ms() }
    fn log(&self, typ: &str, data: Value) {
        let detail = data.get("reason").or_else(|| data.get("input")).or_else(|| data.get("message")).and_then(|v| v.as_str());
        let message: String = format!("{}{}", typ.to_uppercase(), detail.map_or(String::new(), |d| format!(": {}", d.to_uppercase()))).chars().take(160).collect();
        let mut e = self.sh.engine.lock().unwrap();
        let at = e.now();
        e.log_push(json!({ "at": at, "input": "PAIR", "by": "pair", "cmd": null, "ok": typ != "error" && typ != "dropped", "message": message }));
    }
    fn looks_tag(&self) -> String { doc_tag_get(&self.sh) }
    fn state_seq(&self) -> i64 { self.sh.engine.lock().unwrap().runtime.seq as i64 }
    fn show_name(&self) -> String { self.sh.doc.lock().unwrap()["name"].as_str().unwrap_or("").to_string() }
    fn export_state(&self, with_looks: bool) -> Value {
        let tag = doc_tag_get(&self.sh);
        let runtime = self.sh.engine.lock().unwrap().state_json();
        let mut o = json!({ "runtime": runtime, "tag": tag, "kill": self.sh.outputs.lock().unwrap().cfg.kill });
        if with_looks { o["looks"] = self.sh.doc.lock().unwrap().clone(); }
        o
    }
    fn import_state(&self, snap: &Value) {
        let sh = &self.sh;
        if snap.get("kill").is_some() && sh.outputs.lock().unwrap().adopt_kill(&snap["kill"]) {
            apply_outputs(sh);
            kill_logged(sh, "PAIR LEADER");
        }
        if let (Some(looks), Some(tag)) = (snap.get("looks").filter(|l| l.is_object()), snap["tag"].as_str()) {
            if tag != doc_tag_get(sh) {
                let before = sh.doc.lock().unwrap().clone();
                sh.files.snapshot(&before, "pair copy", false, None);
                let r = replace_doc(sh, looks.clone(), "PAIR COPY");
                // Not under the pair lock: the log below takes the engine, and TEST FAILOVER holds the engine and takes the pair.
                let pair = sh.pair.lock().unwrap().clone();
                if r["ok"] == true {
                    // Another show than this copy had: SAVE here must not write it over the one named before.
                    if before["name"] != looks["name"] { sh.files.forget_saved_as(); }
                    let seq = *sh.show_seq.lock().unwrap();
                    *sh.doc_tag.lock().unwrap() = (seq, tag.to_string());
                    if let Some(p) = &pair { *p.copy_error.lock().unwrap() = None; }
                } else if let Some(p) = &pair {
                    let m = r["message"].as_str().unwrap_or("").to_string();
                    let changed = p.copy_error.lock().unwrap().as_deref() != Some(m.as_str());
                    if changed { *p.copy_error.lock().unwrap() = Some(m.clone()); self.log("error", json!({ "message": format!("SHOW COPY {m}") })); }
                }
            }
        }
        if let Some(rt) = snap.get("runtime") { sh.engine.lock().unwrap().load_state(rt, true); }
        fetch_recordings(sh);
    }
    fn exec(&self, env: &Value) -> Value {
        let mut e = self.sh.engine.lock().unwrap();
        let input = env["input"].as_str().map(String::from).unwrap_or_else(|| env["cmd"]["op"].as_str().unwrap_or("?").to_string());
        let by = env["by"].as_str().unwrap_or("api").to_string();
        let sh = &self.sh;
        e.setup = env["setup"] == true;
        let r = exec_one(&mut e, &env["cmd"], &sh.doc, &sh.show_seq, &sh.warnings, &sh.files, &input, &by, false);
        e.setup = false;
        let mut o = json!({ "ok": r.ok, "message": r.message });
        if r.ignored { o["ignored"] = json!(true); }
        if let Some(a) = r.ask { o["ask"] = a; }
        o
    }
    fn on_role(&self, role: &str, prev: Option<&str>, reason: &str) {
        if let Some(p) = prev { eprintln!("Pair: {p} -> {role} ({reason})"); }
        apply_role(&self.sh, Some(role));
    }
    fn wire_peer_leading(&self, peer_node: &str) -> bool {
        let Some(mon) = self.sh.mon.as_ref() else { return false };
        let (name, unis): (String, Vec<(u16, i64)>) = {
            let e = self.sh.engine.lock().unwrap();
            (format!("{} {peer_node}", e.show.output.source_name).chars().take(63).collect(),
             e.show.spaces.values().flat_map(|sp| sp.universes.iter().map(|(u, m)| (*u, m.priority))).collect())
        };
        // A target's own priority (OUTPUTS, the same on both machines) replaces the show's, so a standby is that less the offset.
        let own: Vec<(Option<i64>, Option<Vec<u16>>)> = self.sh.outputs.lock().unwrap().cfg.targets.iter().filter(|t| t.enabled && t.protocol == "sacn").map(|t| (t.priority, t.universes.clone())).collect();
        let lead = |u: u16, show: i64| own.iter().filter(|t| t.1.as_ref().map_or(true, |l| l.contains(&u))).map(|t| t.0.unwrap_or(show)).max().unwrap_or(show);
        unis.iter().map(|(u, pr)| (u, lead(*u, *pr))).any(|(u, pr)| mon.live_foreign(*u).iter().any(|(_, p, n)| *n == name && p.map_or(false, |p| p as i64 >= pr)))
    }
    fn on_self(&self) {
        let sh = self.sh.clone();
        thread::spawn(move || ignore_pair(&sh, "it answered with this copy's id"));
    }
}

struct HttpLink { peer: String, key: String, failover_ms: f64 }

impl super::peer::Link for HttpLink {
    fn post(&self, path: &str, body: &Value, ms: u64) -> Result<Value, String> { HttpLink::post(self, path, body, ms) }
    fn sync(&self, body: &Value) -> Result<Value, String> { self.post("/api/peer/sync", body, (self.failover_ms / 2.0).max(300.0) as u64) }
    fn apply(&self, body: &Value) -> Result<Value, String> { self.post("/api/peer/apply", body, 1500) }
    fn promote(&self, body: &Value) -> Result<Value, String> { self.post("/api/peer/promote", body, 5000) }
}
impl HttpLink {
    fn post(&self, path: &str, body: &Value, ms: u64) -> Result<Value, String> {
        let (status, v) = super::httpc::post_json(&self.peer, path, &[("x-qlx-pair", &self.key)], body, std::time::Duration::from_millis(ms))?;
        if !(200..300).contains(&status) && status != 409 { return Err(format!("peer answered {status}")); }
        Ok(v)
    }
}

/// What a role means for the sender: a follower sends at the pair offset below the show, a syncing copy holds.
fn apply_role(sh: &Shared, role: Option<&str>) {
    let (role, node) = match sh.pair.lock().unwrap().as_ref() {
        Some(p) => (role.map(String::from).unwrap_or_else(|| super::peer::role_name(p.role()).to_string()), Some(sh.pair_cfg.lock().unwrap()["node"].as_str().unwrap_or("A").to_string())),
        None => ("none".to_string(), None),
    };
    let offset = sh.pair_cfg.lock().unwrap()["priorityOffset"].as_i64().unwrap_or(10);
    if let Some(o) = sh.sacn.lock().unwrap().as_mut() {
        o.priority_offset = if role == "follower" { offset } else { 0 };
        o.hold = role == "syncing";
        o.source_suffix = node;
    }
    sh.hub.broadcast_all(&json!({ "type": "pair", "pair": pair_status(sh) }));
}

fn stop_pair(sh: &Shared) {
    if let Some(p) = sh.pair.lock().unwrap().take() { p.close(); }
    sh.engine.lock().unwrap().pair_hook = None;
    apply_role(sh, None);
}

fn ignore_pair(sh: &Shared, why: &str) {
    *sh.pair_ignored.lock().unwrap() = Some(PAIR_SELF.to_string());
    stop_pair(sh);
    let peer = sh.pair_cfg.lock().unwrap()["peer"].as_str().unwrap_or("").to_string();
    eprintln!("Pair: {peer} is this copy ({why}). Pair ignored; running alone. SETUP > PAIR to fix.");
    sh.engine.lock().unwrap().log_fail("PAIR", "pair", PAIR_SELF);
}

/// Start the pair from the saved config. `start_as_leader`: pairing a copy that is already running keeps its output.
fn start_pair(sh: &Shared, start_as_leader: bool) {
    stop_pair(sh);
    *sh.pair_ignored.lock().unwrap() = None;
    let cfg = sh.pair_cfg.lock().unwrap().clone();
    if cfg["enabled"] != true || cfg["peer"] == "" { return; }
    if cfg["key"] == "" {
        // Both copies would run alone, each at the full show priority.
        *sh.pair_ignored.lock().unwrap() = Some(PAIR_NO_KEY.to_string());
        eprintln!("Pair: a peer is set but no usable pair key (16-128 characters, A-Z a-z 0-9 _ -). Pair off; running alone.");
        sh.engine.lock().unwrap().log_fail("PAIR", "pair", PAIR_NO_KEY);
        return;
    }
    if super::pair::points_at_self(cfg["peer"].as_str().unwrap_or(""), sh.port) { ignore_pair(sh, "own address and port"); return; }
    let link = Arc::new(HttpLink { peer: cfg["peer"].as_str().unwrap_or("").to_string(), key: cfg["key"].as_str().unwrap_or("").to_string(), failover_ms: cfg["failoverMs"].as_f64().unwrap_or(1500.0) });
    let env = Arc::new(ServerEnv { sh: sh.clone() });
    // the hook first, so no command slips past between the role and the hook
    let p = super::peer::PairRun::start(cfg, sh.instance.clone(), start_as_leader, env, link);
    sh.engine.lock().unwrap().pair_hook = Some(super::engine::PairHook { q: p.queues(), public: Arc::clone(&p.public), role: p.role_handle() });
    *sh.pair.lock().unwrap() = Some(p);
    apply_role(sh, None);
}

fn pair_handover(p: &Arc<super::peer::PairRun>, by: &str) -> Value {
    if p.leading() {
        let r = p.handover(by);
        return if r["ok"] == true { json!({ "ok": true, "message": format!("{} LEADS", r["leader"].as_str().unwrap_or("")) }) }
            else { json!({ "ok": false, "message": super::pair::link_error(r["message"].as_str().unwrap_or("")).unwrap_or_else(|| "HANDOVER REFUSED".into()) }) };
    }
    let st = p.status();
    if st["peer"]["ok"] != true || st["peer"]["role"] != "leader" { return json!({ "ok": false, "message": "NO LEADER ANSWERING" }); }
    match p.post_peer("/api/peer/handover", &json!({ "by": by }), 6000) {
        Ok(r) if r["ok"] == true => json!({ "ok": true, "message": format!("{} LEADS", r["leader"].as_str().unwrap_or(st["node"].as_str().unwrap_or(""))) }),
        Ok(r) => json!({ "ok": false, "message": super::pair::link_error(r["message"].as_str().unwrap_or("")).unwrap_or_else(|| "HANDOVER REFUSED".into()) }),
        Err(e) => json!({ "ok": false, "message": super::pair::link_error(&e).unwrap_or_default() }),
    }
}

fn kill_logged(sh: &Shared, by: &str) {
    let k = sh.outputs.lock().unwrap().cfg.kill.clone();
    let message = match &k { Some(k) => format!("OUTPUT KILLED \u{b7} {}", if k["how"] == "terminate" { "STREAM TERMINATED" } else { "STOPPED" }), None => "OUTPUT RELEASED".to_string() };
    eprintln!("Outputs: {} ({by})", message.to_lowercase());
    sh.engine.lock().unwrap().log_push(json!({ "at": now_ms(), "input": "KILL", "by": by, "cmd": null, "ok": true,
        "message": format!("{message} \u{b7} {}", by.to_uppercase()).chars().take(160).collect::<String>() }));
}

// ---------------------------------------------------------------- Stream Deck and Companion

fn handover_armed(sh: &Shared) -> bool {
    sh.handover_at.lock().unwrap().map_or(false, |t| t.elapsed().as_millis() as u64 <= super::deck::HANDOVER_ARM_MS)
}

fn companion_json(sh: &Shared) -> Value {
    let st = Value::Object(sh.engine.lock().unwrap().status(None).into_iter().collect());
    let mut v = super::deck::companion_vars(&sh.doc.lock().unwrap(), &st);
    let n = { let mut n = sh.companion_n.lock().unwrap(); *n = (*n + 1) % 1_000_000_000; *n };
    let os = { let out = out_info(sh); super::summary::output_status(&sh.engine.lock().unwrap().show, &out, self_url(sh).as_deref()) };
    v.insert("out_state".into(), os["label"].clone());
    v.insert("out_live".into(), json!((os["state"] == "live") as i32));
    v.insert("out_killed".into(), json!((!os["kill"].is_null()) as i32));
    v.insert("out_priority".into(), if os["priority"].is_null() { json!("") } else { os["priority"].clone() });
    v.insert("out_text".into(), json!(super::deck::output_text(&os)));
    for (k, x) in super::deck::companion_pair_vars(&pair_status(sh), n, handover_armed(sh)) { v.insert(k, x); }
    let (attn, why) = super::deck::attention(&v);
    v.insert("attn".into(), json!(attn as i32));
    v.insert("attn_text".into(), json!(why));
    let stale = sh.deck_stale.lock().unwrap();
    v.insert("deck_stale".into(), json!((!stale.is_empty()) as i32));
    v.insert("deck_stale_text".into(), json!(stale.iter().map(|(k, x)| format!("{} {}", k.to_uppercase(), x["kind"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(" \u{b7} ")));
    Value::Object(v)
}

fn deck_press(sh: &Shared, q: &HashMap<String, String>, ctx: &ReqCtx) -> (u16, Value) {
    let doc = sh.doc.lock().unwrap().clone();
    let deck_id = q.get("deck").cloned().unwrap_or_default();
    let d = super::deck::deck_of(&doc, &deck_id);
    let page: i64 = q.get("page").and_then(|p| p.trim().parse().ok()).unwrap_or(0);
    let k: i64 = q.get("key").and_then(|p| p.trim().parse().ok()).unwrap_or(-1);
    let pg = d.as_ref().and_then(|d| d["pages"].as_array()).and_then(|a| usize::try_from(page).ok().and_then(|i| a.get(i)));
    let own = super::deck::key_from_query(&doc, q);
    let key: Option<Value> = match &own {
        Ok(Some(o)) => Some(o.clone()),
        Err(_) => None,
        Ok(None) => pg.and_then(|p| p["keys"].get(k.to_string()).cloned()),
    };
    // The keys carry a stamp of the layout they were exported from (`v=`). A press that doesn't match this server's saved deck
    // still fires when the key names its own action, but is flagged: the panel and the Companion variables say RE-EXPORT.
    let stale = match (q.get("v").filter(|v| !v.is_empty()), &d) {
        (Some(_), None) => Some("NO SUCH DECK HERE"),
        (Some(v), Some(dd)) if *v != super::deck::layout_rev(dd) => Some("LAYOUT CHANGED"),
        _ => None,
    };
    if q.get("v").map_or(false, |v| !v.is_empty()) {
        let key_id = if let Some(dd) = &d { dd["id"].as_str().filter(|i| !i.is_empty()).unwrap_or(&deck_id).to_string() } else { deck_id.clone() };
        let mut m = sh.deck_stale.lock().unwrap();
        match stale {
            None => { m.remove(&key_id); m.remove(&deck_id); }
            Some(kind) => {
                let first = m.get(&key_id).map_or(true, |x| x["kind"] != kind);
                m.insert(key_id.clone(), json!({ "kind": kind, "at": now_ms(), "from": ctx.addr.trim_start_matches("::ffff:") }));
                drop(m);
                if first {
                    sh.engine.lock().unwrap().log_fail(&format!("DECK {} KEYS", key_id.to_uppercase().chars().take(40).collect::<String>()), &format!("deck {}", ctx.addr.trim_start_matches("::ffff:")), &format!("COMPANION KEYS DO NOT MATCH THIS SHOW ({kind}) \u{b7} RE-EXPORT"));
                }
            }
        }
    }
    let Some(key) = key else {
        let message = match own { Err(m) => m, _ => if d.is_none() { format!("NO DECK {} ON THIS SERVER", deck_id.to_uppercase().chars().take(40).collect::<String>()) } else { "NO SUCH KEY ON THIS SERVER".into() } };
        let message = if stale.is_some() { format!("{message} \u{b7} RE-EXPORT COMPANION") } else { message };
        let from = ctx.addr.trim_start_matches("::ffff:");
        let by = q.get("by").cloned().unwrap_or_else(|| format!("deck{}", if from.is_empty() { String::new() } else { format!(" {from}") }));
        let input = format!("DECK {} PAGE {} KEY {}", if deck_id.is_empty() { "?".to_string() } else { deck_id.chars().take(40).collect() }, page + 1, k + 1);
        sh.engine.lock().unwrap().log_fail(&input, &by.chars().take(60).collect::<String>(), &message);
        return (404, json!({ "ok": false, "message": message }));
    };
    let deck_name = d.as_ref().map(|d| d["name"].as_str().unwrap_or("").to_string()).unwrap_or_else(|| if deck_id.is_empty() { "COMPANION".into() } else { deck_id.clone() });
    let page_name = pg.and_then(|p| p["name"].as_str()).filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| format!("PAGE {}", page + 1));
    let dflt = format!("deck {}", d.as_ref().map(|d| d["id"].as_str().unwrap_or("").to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| if deck_id.is_empty() { "companion".into() } else { deck_id.clone() }));
    let by: String = q.get("by").filter(|b| !b.is_empty()).cloned().unwrap_or(dflt).chars().take(60).collect();
    let input = format!("DECK {deck_name} {page_name} KEY {}", k + 1);
    match key["do"].as_str().unwrap_or("") {
        "page" => return (200, json!({ "ok": true, "page": key["page"], "message": format!("PAGE {}", key["page"].as_i64().unwrap_or(-1) + 1) })),
        "pair" => return (200, json!({ "ok": true, "message": super::deck::pair_text(&pair_status(sh)) })),
        "alert" => { let v = companion_json(sh); return (200, json!({ "ok": true, "message": if v["attn"] == 1 { v["attn_text"].as_str().unwrap_or("").to_string() } else { "OK".into() } })); }
        "handover" => {
            let Some(p) = sh.pair.lock().unwrap().clone() else { return (200, json!({ "ok": false, "message": "NOT PAIRED" })) };
            if !handover_armed(sh) { *sh.handover_at.lock().unwrap() = Some(std::time::Instant::now()); return (200, json!({ "ok": true, "armed": true, "message": "HAND OVER ARMED \u{b7} PRESS AGAIN" })); }
            *sh.handover_at.lock().unwrap() = None;
            let mut r = pair_handover(&p, &by);
            let msg = format!("HAND OVER \u{b7} {}", r["message"].as_str().unwrap_or(""));
            sh.engine.lock().unwrap().log_push(json!({ "at": now_ms(), "input": input, "by": by, "cmd": null, "ok": r["ok"], "message": msg }));
            r["pair"] = pair_status(sh);
            return (200, r);
        }
        "output" => {
            // OUTPUT KILL key: STOP sending; the next press releases. Operator level like STUDIO OFF (the panel's KILL needs the Setup PIN).
            let release = sh.outputs.lock().unwrap().cfg.kill.is_some();
            return match output_action(sh, if release { "release" } else { "kill" }, "stop", &by) {
                Ok(message) => (200, json!({ "ok": true, "message": message, "killed": !release })),
                Err(message) => { sh.engine.lock().unwrap().log_fail(&input, &by, &message); (200, json!({ "ok": false, "message": message })) }
            };
        }
        "line" => {
            // A saved deck key is set up in advance: no question over 50 channels.
            let id = d.as_ref().and_then(|d| d["id"].as_str()).filter(|i| !i.is_empty()).unwrap_or("companion").to_string();
            let line = qlx_cli::util::js_str(&key["line"]);
            let r = with_bar(sh, &format!("deck:{id}"), &by, |bar| run_line(sh, bar, &line, &super::bar::EnterOpts { confirmed: true, ..Default::default() }));
            return (200, r);
        }
        _ => {}
    }
    let eng = sh.engine.lock().unwrap();
    let st = Value::Object(eng.status(None).into_iter().collect());
    let Some(cmd) = super::deck::key_command(&doc, &st, &key) else { return (200, json!({ "ok": false, "message": "NOTHING TO DO" })) };
    drop(eng);
    let echo = print_line(&cli_view(sh), &cmd, q.get("space").map(|s| s.as_str()), "run");
    let r = sh.engine.lock().unwrap().exec_logged(&cmd, &input, &by);
    (200, json!({ "ok": r.ok, "message": r.message, "echo": echo }))
}

fn deck_dial(sh: &Shared, q: &HashMap<String, String>) -> Value {
    let doc = sh.doc.lock().unwrap().clone();
    let deck = super::deck::deck_of(&doc, q.get("deck").map(|s| s.as_str()).unwrap_or(""));
    let i: usize = q.get("dial").and_then(|d| d.trim().parse().ok()).unwrap_or(usize::MAX);
    let sp = deck.as_ref().and_then(|d| d["dials"].get(i)).and_then(|s| s.as_str()).filter(|s| doc["spaces"].get(*s).is_some()).map(String::from);
    let (Some(d), Some(sp)) = (deck, sp) else { return json!({ "ok": false, "message": "NO SUCH DIAL" }) };
    let looks: Vec<String> = doc["looks"].as_object().map(|o| o.iter().filter(|(_, l)| l["space"] == sp.as_str() && l["archived"] != true).map(|(id, _)| id.clone()).collect()).unwrap_or_default();
    if looks.is_empty() { return json!({ "ok": false, "message": "NO LOOKS" }); }
    let live = sh.engine.lock().unwrap().status(None).get(&sp).and_then(|s| s["look"].as_str().map(String::from));
    let key = format!("{}:{i}", d["id"].as_str().unwrap_or(""));
    let mut pos_map = sh.dial_pos.lock().unwrap();
    // the kept place may be past the end: looks get deleted, archived or replaced under a dial
    let mut pos = pos_map.get(&key).copied().filter(|p| *p < looks.len()).unwrap_or_else(|| live.as_ref().and_then(|l| looks.iter().position(|x| x == l)).unwrap_or(0)) as i64;
    if let Some(step) = q.get("step").filter(|s| !s.is_empty()) {
        let n = looks.len() as i64;
        pos = (pos + step.parse::<f64>().unwrap_or(0.0).trunc() as i64 % n).rem_euclid(n);
    }
    pos_map.insert(key, pos as usize);
    let id = looks[pos as usize].clone();
    let name = doc["looks"][&id]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&id).to_string();
    let text = format!("{name}{}", if live.as_deref() == Some(id.as_str()) { " \u{b7} LIVE" } else { "" });
    if q.get("push").map_or(false, |p| !p.is_empty()) {
        let cmd = json!({ "op": "fire", "space": sp, "look": id });
        let echo = print_line(&cli_view(sh), &cmd, q.get("space").map(|s| s.as_str()), "run");
        let r = sh.engine.lock().unwrap().exec_logged(&cmd, &format!("DECK {} DIAL {}", d["name"].as_str().unwrap_or(""), i + 1), &format!("deck {}", d["id"].as_str().unwrap_or("")));
        return json!({ "ok": r.ok, "message": r.message, "text": text, "echo": echo });
    }
    json!({ "ok": true, "text": text, "look": id })
}

/// Companion's Base URL: `base=`, else the address this request reached the controller on.
fn companion_base(q: &HashMap<String, String>, ctx: &ReqCtx) -> String {
    let given = q.get("base").map(|s| s.trim().to_string()).unwrap_or_default();
    if !given.is_empty() {
        let l = given.to_lowercase();
        let g = if l.starts_with("http://") || l.starts_with("https://") { given } else { format!("http://{given}") };
        return g.trim_end_matches('/').to_string();
    }
    let proto = ctx.proto.as_deref().unwrap_or("http").split(',').next().unwrap_or("http").trim().to_string();
    format!("{proto}://{}", ctx.host.as_deref().unwrap_or("CONTROLLER:8080")).trim_end_matches('/').to_string()
}

fn deck_companion(sh: &Shared, path: &str, q: &HashMap<String, String>, ctx: &ReqCtx) -> (u16, Value) {
    use super::companion_export as ce;
    let doc = sh.doc.lock().unwrap().clone();
    let cfg = sh.pair_cfg.lock().unwrap().clone();
    let base = companion_base(q, ctx);
    let paired = q.get("pair").map(|s| s.as_str()) != Some("0") && cfg["enabled"] == true && cfg["peer"].as_str().map_or(false, |p| !p.is_empty());
    let pair = if paired {
        let peer = q.get("peer").and_then(|p| super::pair::peer_url(p)).unwrap_or_else(|| cfg["peer"].as_str().unwrap_or("").to_string());
        Some(if cfg["node"] == "B" { (peer, base.clone()) } else { (base.clone(), peer) })
    } else { None };
    let opts = ce::Opts { base: base.clone(), key: q.get("key").map(|s| s.as_str()) == Some("1"), build: format!("qlx {VERSION}"), pair, start: 1 };
    let deck_id = q.get("deck").cloned().unwrap_or_default();
    let deck = super::deck::deck_of(&doc, &deck_id);
    let bad = |m: &str| (200, json!({ "ok": false, "message": m }));
    let dl = |name: String, ctype: Option<&str>, body: String| {
        let mut d = json!({ "name": name, "body": body });
        if let Some(c) = ctype { d["type"] = json!(c); }
        (200, json!({ "download": d }))
    };
    if path == "/api/deck/companion-poll" {
        let name = if opts.pair.is_some() { "qlx-tally-poll-pair.companionconfig" } else { "qlx-tally-poll.companionconfig" };
        return dl(name.into(), None, ce::pretty(&ce::poll_export(&opts)));
    }
    if path == "/api/deck/companion-alert-jump" {
        let surface = q.get("surface").map(|s| s.trim().to_string()).unwrap_or_default();
        let num = |k: &str| q.get(k).filter(|p| !p.is_empty()).map(|p| p.trim().parse::<u32>().ok().filter(|n| (1..=99).contains(n)));
        let Some(Some(page)) = num("page") else { return bad("PAGE 1 TO 99 REQUIRED") };
        if surface.is_empty() || surface.len() > 80 { return bad("SURFACE ID REQUIRED (COMPANION > SURFACES)"); }
        let back = match num("back") { None => None, Some(Some(b)) => Some(b), Some(None) => return bad("BACK PAGE 1 TO 99") };
        return dl("qlx-alert-jump.companionconfig".into(), None, ce::pretty(&ce::alert_jump_export(&opts, &surface, page, back)));
    }
    let Some(d) = deck else { return bad("NO SUCH DECK") };
    let did = d["id"].as_str().unwrap_or("").to_string();
    match path {
        "/api/deck/companion" => dl(format!("companion-{did}.md"), Some("text/markdown; charset=utf-8"), ce::sheet(&doc, &did, &d, &base)),
        "/api/deck/companion-export" => {
            let n = q.get("page").filter(|p| !p.is_empty()).map_or(Some(0.0), |p| p.trim().parse::<f64>().ok()).unwrap_or(f64::NAN);
            if n.fract() != 0.0 || n < 0.0 || d["pages"].get(n as usize).is_none() { return bad("NO SUCH PAGE"); }
            let n = n as usize;
            let name = format!("qlx-{}-p{}-{}.companionconfig", ce::file_slug(&did), n + 1, ce::file_slug(d["pages"][n]["name"].as_str().unwrap_or("")));
            match ce::page_export(&doc, &did, &d, n, &opts) { Ok(v) => dl(name, None, ce::pretty(&v)), Err(e) => bad(&e) }
        }
        _ => {
            if d["pages"].as_array().map_or(true, |a| a.is_empty()) { return bad("NO PAGES"); }
            let start = q.get("start").filter(|p| !p.is_empty()).map_or(Some(1.0), |p| p.trim().parse::<f64>().ok()).unwrap_or(f64::NAN);
            if start.fract() != 0.0 || start < 1.0 { return bad("BAD START PAGE"); }
            let opts = ce::Opts { start: start as usize, ..opts };
            match ce::deck_export(&doc, &did, &d, &opts) { Ok(v) => dl(format!("qlx-{}-all-pages.companionconfig", ce::file_slug(&did)), None, ce::pretty(&v)), Err(e) => bad(&e) }
        }
    }
}

const PLAYBACK_OPS: [&str; 14] = ["fire", "overlay", "release", "back", "fx", "fxrate", "bus", "fxgm", "buskill", "panic", "gm", "blackout", "onair", "talent"];

/// A line to commands without running it: the trigger editor types a trigger the way the command line does.
fn api_parse(sh: &Shared, b: &Value) -> Value {
    let view = cli_view(sh);
    let first = view["spaces"].as_object().and_then(|o| o.keys().next().cloned()).unwrap_or_default();
    let sp = b["space"].as_str().filter(|s| view["spaces"].get(*s).is_some()).map(String::from).unwrap_or(first);
    let ctx = qlx_cli::parse::Ctx { space: sp.clone(), mode: "run".into(), ..Default::default() };
    let p = qlx_cli::parse::parse(b["line"].as_str().unwrap_or(""), &ctx, &view);
    if p["ok"] != true { return json!({ "ok": false, "message": p["message"], "echo": p["echo"], "incomplete": p["incomplete"] == true, "at": p["at"] }); }
    let cmds: Vec<Value> = p["commands"].as_array().cloned().unwrap_or_default().into_iter().map(|mut c| {
        if c.get("space").map_or(true, |s| s.is_null()) && ["release", "back", "panic", "gm", "blackout", "onair"].contains(&c["op"].as_str().unwrap_or("")) { c["space"] = json!(sp); }
        c
    }).collect();
    if b["playback"].as_bool().unwrap_or(false) && cmds.iter().any(|c| !PLAYBACK_OPS.contains(&c["op"].as_str().unwrap_or(""))) { return json!({ "ok": false, "message": "TRIGGERS CARRY PLAYBACK COMMANDS ONLY", "echo": p["echo"] }); }
    if cmds.is_empty() { return json!({ "ok": false, "message": "NOTHING TO RUN", "echo": p["echo"] }); }
    json!({ "ok": true, "echo": p["echo"], "commands": cmds })
}


// ---------------------------------------------------------------- TEST FAILOVER

const FAILTEST_DEFAULT_MS: u64 = 10000;
const FAILTEST_MIN_MS: u64 = 3000;
const FAILTEST_MAX_MS: u64 = 120000;

fn fail_test_hold_ms(v: &Value) -> u64 {
    let n = if v.is_null() || v == "" { f64::NAN } else { crate::util::to_num(v) };
    if n.is_finite() { (n.round().max(FAILTEST_MIN_MS as f64).min(FAILTEST_MAX_MS as f64)) as u64 } else { FAILTEST_DEFAULT_MS }
}

fn fail_test_problem(sh: &Shared, eng: &LookEngine) -> Option<String> {
    let Some(p) = sh.pair.lock().unwrap().clone() else { return Some("NOT PAIRED".into()) };
    if sh.fail_test.lock().unwrap().as_ref().map_or(false, |f| f["running"] == true) { return Some("TEST FAILOVER RUNNING".into()); }
    if p.role() == super::peer::ROLE_SYNCING { return Some("SYNCING".into()); }
    let st = p.status();
    if st["peer"]["ok"] != true { return Some("PEER NOT ANSWERING".into()); }
    if st["peer"]["role"] == "syncing" { return Some("PEER SYNCING".into()); }
    if p.leader_letter().is_none() { return Some("NO LEADER".into()); }
    let mut air: Vec<String> = eng.runtime.spaces.iter().filter(|(_, rt)| rt.on_air).map(|(id, _)| id.to_uppercase()).collect();
    air.sort();
    if !air.is_empty() { return Some(format!("ON AIR ({})", air.join(", "))); }
    None
}

fn install_failtest_hook(sh: &Shared) {
    let sh3 = sh.clone();
    // Runs on its own thread: the command path holds the engine, and this takes the outputs lock first (outputs_info does too).
    sh.engine.lock().unwrap().on_output = Some(Arc::new(move |action: &str, how: &str, by: &str| {
        if !["on", "backup", "off", "kill", "release"].contains(&action) { return Err("OUTPUT ON, BACKUP, OFF, KILL OR RELEASE".into()); }
        if action == "kill" && how != "stop" && how != "terminate" { return Err("KILL IS STOP OR TERMINATE".into()); }
        let (sh4, a, hw, b) = (sh3.clone(), action.to_string(), how.to_string(), by.to_string());
        thread::spawn(move || if let Err(m) = output_action(&sh4, &a, &hw, &b) {
            sh4.engine.lock().unwrap().log_push(json!({ "at": now_ms(), "input": "OUTPUT", "by": b, "cmd": null, "ok": false, "message": m }));
        });
        Ok(match action { "kill" => format!("OUTPUT KILLED \u{b7} {}", if how == "terminate" { "STREAM TERMINATED" } else { "STOPPED" }), "release" => "OUTPUT RELEASED".to_string(), m => format!("OUTPUT {}", m.to_uppercase()) })
    }));
    let sh2 = sh.clone();
    sh.engine.lock().unwrap().on_pairtest = Some(Arc::new(move |eng: &mut LookEngine, cmd: &Value, input: &str, by: &str| {
        let sh = &sh2;
        let at = eng.now();
        let done = |eng: &mut LookEngine, ok: bool, message: String| {
            eng.log_push(json!({ "at": at, "input": input, "by": by, "cmd": cmd, "ok": ok, "message": message }));
            ExecResult { ok, message, ignored: false, ask: None }
        };
        if !eng.setup { return done(eng, false, "SETUP PIN".into()); }
        if let Some(problem) = fail_test_problem(sh, eng) { return done(eng, false, format!("TEST FAILOVER REFUSED \u{b7} {problem}")); }
        let hold = fail_test_hold_ms(&cmd["holdMs"]);
        let p = sh.pair.lock().unwrap().clone().unwrap();
        let node = sh.pair_cfg.lock().unwrap()["node"].as_str().unwrap_or("A").to_string();
        let from = p.leader_letter().unwrap_or_default();
        let to = if from == node { p.status()["peer"]["node"].as_str().unwrap_or("").to_string() } else { node };
        let what = format!("{to} LEADS FOR {} S WITH REAL OUTPUT, THEN HANDS BACK TO {from}", qlx_cli::util::js_num(hold as f64 / 1000.0));
        if cmd["confirm"] != true {
            let q = format!("TEST FAILOVER \u{b7} {what}");
            return ExecResult { ok: false, message: q.clone(), ignored: false, ask: Some(json!({ "question": q, "options": [{ "label": "TEST", "cmd": { "op": "pairtest", "holdMs": hold, "confirm": true } }] })) };
        }
        let (sh3, by3) = (sh.clone(), by.to_string());
        thread::spawn(move || run_fail_test(&sh3, p, hold, &by3));
        done(eng, true, format!("TEST FAILOVER \u{b7} {what}"))
    }));
}

fn fail_test_show(sh: &Shared, patch: Value) {
    {
        let mut g = sh.fail_test.lock().unwrap();
        let mut cur = g.take().unwrap_or_else(|| json!({}));
        for (k, v) in patch.as_object().cloned().unwrap_or_default() { cur[k] = v; }
        *g = Some(cur);
    }
    sh.hub.broadcast_all(&json!({ "type": "pair", "pair": pair_status(sh) }));
}

fn decode_frames(v: &Value) -> super::failsim::Frames {
    let mut out = super::failsim::Frames::new();
    for (sp, us) in v.as_object().into_iter().flatten() {
        let m = out.entry(sp.clone()).or_default();
        for (u, b) in us.as_object().into_iter().flatten() {
            if let Ok(u) = u.parse::<u16>() { m.insert(u, crate::util::b64_decode(b.as_str().unwrap_or(""))); }
        }
    }
    out
}

/// The leading copy's levels at a time: here, or asked of the other copy. None when it can't say.
fn leader_frames(sh: &Shared, p: &Arc<super::peer::PairRun>, at: f64) -> Option<super::failsim::Frames> {
    if p.leading() {
        let e = sh.engine.lock().unwrap();
        return Some(super::output::all_frames(&e.show, &e.resolved(Some(at))));
    }
    match p.post_peer("/api/peer/frames", &json!({ "at": at }), 3000) {
        Ok(r) if r["ok"] == true && r["frames"].is_object() => Some(decode_frames(&r["frames"])),
        _ => None,
    }
}

fn levels_text(d: &Option<(u64, u64)>) -> String {
    match d { None => "LEVELS NOT CHECKED".into(), Some((c, 0)) => { let _ = c; "LEVELS MATCH".into() } Some((c, x)) => format!("LEVELS DIFFER \u{b7} {x} OF {c}") }
}
fn diff_json(d: &Option<(u64, u64)>) -> Value { d.map_or(Value::Null, |(c, x)| json!({ "compared": c, "differ": x })) }

fn wait_until(ms: u64, f: impl Fn() -> bool) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while !f() && std::time::Instant::now() < end { thread::sleep(std::time::Duration::from_millis(50)); }
    f()
}

fn run_fail_test(sh: &Shared, p: Arc<super::peer::PairRun>, hold: u64, by: &str) {
    let node = sh.pair_cfg.lock().unwrap()["node"].as_str().unwrap_or("A").to_string();
    let from = p.leader_letter().unwrap_or_default();
    let to = if from == node { p.status()["peer"]["node"].as_str().unwrap_or("").to_string() } else { node.clone() };
    let tag = format!("TEST FAILOVER {by}").trim().to_string();
    let log = |ok: bool, message: String| {
        let mut e = sh.engine.lock().unwrap();
        let at = e.now();
        e.log_push(json!({ "at": at, "input": "SETUP PAIR", "by": if by.is_empty() { "panel" } else { by }, "cmd": null, "ok": ok, "message": message.chars().take(200).collect::<String>() }));
    };
    let finish = |ok: bool, message: String| {
        fail_test_show(sh, json!({ "running": false, "step": "DONE", "ok": ok, "message": message, "at": now_ms() }));
        log(ok, format!("TEST FAILOVER \u{b7} {message}"));
    };
    *sh.fail_test.lock().unwrap() = Some(json!({ "running": true, "step": "TAKEOVER", "startedAt": now_ms(), "holdMs": hold, "by": by, "from": from, "to": to,
        "takeoverMs": null, "handbackMs": null, "levelsTakeover": null, "levelsHandback": null, "ok": null, "message": format!("{to} TAKING OVER") }));
    fail_test_show(sh, json!({}));
    log(true, format!("TEST FAILOVER \u{b7} START \u{b7} {from} \u{2192} {to} \u{b7} HOLD {} S", qlx_cli::util::js_num(hold as f64 / 1000.0)));
    let mut at = sh.engine.lock().unwrap().now();
    let before = leader_frames(sh, &p, at);
    let t0 = std::time::Instant::now();
    let r1 = p.handover(&tag);
    if r1["ok"] != true { return finish(false, format!("TAKEOVER REFUSED \u{b7} {} \u{b7} {from} STILL LEADS", r1["message"].as_str().unwrap_or(""))); }
    let takeover_ms = t0.elapsed().as_millis() as i64;
    wait_until(2000, || p.leader_letter().as_deref() == Some(to.as_str()));
    let after = before.as_ref().and_then(|_| leader_frames(sh, &p, at));
    let lt: Option<(u64, u64)> = match (&before, &after) { (Some(b), Some(a)) => Some(super::failsim::frame_diff(b, a)), _ => None };
    fail_test_show(sh, json!({ "step": "HOLD", "takeoverMs": takeover_ms, "levelsTakeover": diff_json(&lt), "holdUntil": now_ms() + hold as f64,
        "message": format!("{to} LEADS \u{b7} TAKEOVER {takeover_ms} MS \u{b7} {}", levels_text(&lt)) }));
    log(lt.map_or(true, |d| d.1 == 0), format!("TEST FAILOVER \u{b7} {to} LEADS \u{b7} TAKEOVER {takeover_ms} MS \u{b7} {}", levels_text(&lt)));
    thread::sleep(std::time::Duration::from_millis(hold));
    if !sh.pair.lock().unwrap().as_ref().map_or(false, |x| Arc::ptr_eq(x, &p)) { return finish(false, "PAIR CHANGED DURING THE TEST".into()); }
    wait_until(2000, || p.leader_letter().is_some());
    if p.leader_letter().as_deref() != Some(to.as_str()) {
        return finish(false, match p.leader_letter() { Some(l) => format!("{l} TOOK THE LEAD DURING THE HOLD \u{b7} NOT HANDED BACK"), None => "NO LEADER AFTER THE HOLD".into() });
    }
    fail_test_show(sh, json!({ "step": "HANDBACK", "message": format!("HANDING BACK TO {from}") }));
    at = sh.engine.lock().unwrap().now();
    let before2 = leader_frames(sh, &p, at);
    let t1 = std::time::Instant::now();
    let r2 = pair_handover(&p, &tag);
    if r2["ok"] != true { return finish(false, format!("HANDBACK REFUSED \u{b7} {} \u{b7} {to} STILL LEADS \u{b7} FORCE FAILOVER TO GO BACK", r2["message"].as_str().unwrap_or(""))); }
    let handback_ms = t1.elapsed().as_millis() as i64;
    wait_until(2000, || p.leader_letter().as_deref() == Some(from.as_str()));
    let after2 = before2.as_ref().and_then(|_| leader_frames(sh, &p, at));
    let lh: Option<(u64, u64)> = match (&before2, &after2) { (Some(b), Some(a)) => Some(super::failsim::frame_diff(b, a)), _ => None };
    fail_test_show(sh, json!({ "handbackMs": handback_ms, "levelsHandback": diff_json(&lh) }));
    let differ = lt.map_or(false, |d| d.1 > 0) || lh.map_or(false, |d| d.1 > 0);
    let levels = if differ { format!("LEVELS DIFFER (TAKEOVER {}, HANDBACK {})", lt.map_or("\u{2014}".to_string(), |d| d.1.to_string()), lh.map_or("\u{2014}".to_string(), |d| d.1.to_string())) }
        else if lt.is_some() && lh.is_some() { "LEVELS MATCH".into() } else { "LEVELS NOT CHECKED".into() };
    finish(!differ, format!("{} \u{b7} TAKEOVER {takeover_ms} MS \u{b7} HANDBACK {handback_ms} MS \u{b7} {levels} \u{b7} {from} LEADS", if differ { "FAIL" } else { "PASS" }));
}

fn tsl_health(sh: &Shared, eng: &LookEngine, tally: Option<Map<String, Value>>) -> Value {
    let Some(tally) = tally else { return json!({ "disabled": true }) };
    let doc = sh.doc.lock().unwrap();
    let spaces: Vec<&String> = eng.show.spaces.keys().filter(|id| doc.get("spaces").and_then(|s| s.get(id.as_str())).and_then(|s| s.get("tsl")).map_or(false, |t| t.is_object())).collect();
    json!({ "destinations": Value::Object(tally), "spaces": spaces })
}

/// A Trigger Log row for a change to who can get into SETUP. Never the PIN itself.
fn log_setup(sh: &Shared, message: &str) {
    let mut eng = sh.engine.lock().unwrap();
    let at = eng.now();
    eng.log_push(json!({ "at": at, "input": "SETUP", "by": "panel", "cmd": null, "ok": true, "message": message }));
}

fn auth_whoami(sh: &Shared, ctx: &ReqCtx) -> Value {
    let a = &sh.access;
    let role = ctx.role.unwrap_or(Role::View);
    let mut out = json!({
        "setup": a.is_setup(ctx.setup.as_deref(), false), "pinSet": a.pin_set(),
        "accounts": a.has_users(), "user": ctx.user, "role": role.name(),
        "trusted": a.trusted(&ctx.addr, ctx.forwarded), "policy": a.policy(),
    });
    if a.is_open() { out["open"] = json!(true); }
    out
}

/// `/api/auth/*`: sign in and out, your own password and authenticator, and (Admin) accounts and policy.
fn auth_route(sh: &Shared, method: &str, path: &str, body: &Value, ctx: &ReqCtx) -> (u16, Value) {
    let a = &sh.access;
    let role = ctx.role.unwrap_or(Role::View);
    let s = |k: &str| body[k].as_str().unwrap_or("");
    let denied = |m: &str| (403, json!({ "ok": false, "message": m }));
    let me = || ctx.user.as_deref();
    let r = match (method, path) {
        ("GET", "/api/auth/whoami") => auth_whoami(sh, ctx),
        ("POST", "/api/auth/login") => a.login(s("user").trim(), s("password"), body["code"].as_str(), &ctx.addr, a.trusted(&ctx.addr, ctx.forwarded)),
        ("POST", "/api/auth/logout") => a.lock(ctx.setup.as_deref()),
        ("POST", "/api/auth/password") => match me() { Some(u) => a.password_change(u, s("old"), s("new"), ctx.setup.as_deref()), None => return denied("SIGN IN FIRST") },
        ("POST", "/api/auth/totp/begin") => match me() { Some(u) => a.totp_begin(u), None => return denied("SIGN IN FIRST") },
        ("POST", "/api/auth/totp/confirm") => match me() { Some(u) => a.totp_confirm(u, s("code")), None => return denied("SIGN IN FIRST") },
        _ => {
            if role < Role::Admin { return denied("ADMIN ONLY"); }
            match (method, path) {
                ("GET", "/api/auth/users") => json!({ "ok": true, "users": a.users_list(), "policy": a.policy() }),
                ("POST", "/api/auth/user") => a.user_create(s("name").trim(), s("password"), s("role")),
                ("POST", "/api/auth/user/set") => a.user_set(s("name"), body),
                ("POST", "/api/auth/user/delete") => a.user_delete(s("name")),
                ("POST", "/api/auth/policy") => a.policy_set(body),
                _ => return (404, json!({ "ok": false, "message": "NOT FOUND" })),
            }
        }
    };
    (200, r)
}

/// The settings the engine itself reads: TALENT TIMEOUT (minutes, 0 = off) and MANUAL AFTER AUTO.
fn apply_engine_settings(sh: &Shared, s: &Value) {
    let mut e = sh.engine.lock().unwrap();
    e.talent_timeout_min = s["talentTimeout"].as_f64().unwrap_or(60.0);
    e.manual_after_auto = s["manualAfterAuto"].as_bool().unwrap_or(true);
}
