//! The controller's start-up: command-line options, the server, and a clean stop.
//! `main.rs` calls `run`; on Windows `winsvc` calls it too, when the Service Control Manager starts the process.
//! A stop (SIGTERM or Ctrl+C on Linux and Mac, Stop and Shutdown from the Windows service manager) closes the server,
//! which sends sACN stream-terminated so the other copy of a failover pair takes over at once.
//! sACN output that can't open makes the start fail (exit 1), so a service manager restarts the copy later.
use crate::look::{start_look_server, LookServerOpts};
use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

/// Ask a running controller to stop, as SIGTERM does.
pub fn request_stop() { STOP.store(true, Ordering::SeqCst); }
fn stop_requested() -> bool { STOP.load(Ordering::SeqCst) }

#[cfg(unix)]
fn install_stop_handlers() {
    extern "C" fn on_signal(_: i32) { STOP.store(true, Ordering::SeqCst); }
    extern "C" { fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize; }
    unsafe { signal(2, on_signal); signal(15, on_signal); } // SIGINT, SIGTERM
}
#[cfg(not(unix))]
fn install_stop_handlers() {}

pub fn run(argv: Vec<String>) -> i32 {
    let mut o = LookServerOpts { port: 8080, host: "0.0.0.0".into(), log: true, persist: true, ..Default::default() };
    let (mut no_sacn, mut unicast, mut iface): (bool, Option<String>, Option<std::net::Ipv4Addr>) = (false, None, None);
    o.pair_cli = serde_json::json!({});
    if let Ok(k) = std::env::var("QLX_PAIR_KEY") { o.pair_cli["key"] = k.into(); }
    let (mut no_https, mut https_port, mut cert, mut key, mut tls_dir): (bool, u16, Option<std::path::PathBuf>, Option<std::path::PathBuf>, Option<std::path::PathBuf>) = (std::env::var("QLX_HTTPS").map_or(false, |v| v == "0"), 8443, None, None, std::env::var("QLX_TLS_DIR").ok().map(Into::into));
    let mut seed: Option<std::path::PathBuf> = None;
    let mut ports: (u16, u16, u16) = (7788, 7789, 8000);
    let mut recover: Option<String> = None;
    let mut data: Option<std::path::PathBuf> = None;
    for a in argv {
        match a.strip_prefix("--").and_then(|r| Some(r.split_once('=').unwrap_or((r, "")))) {
            Some(("show", v)) => o.show = Some(v.into()),
            Some(("data", v)) => data = Some(v.into()),
            Some(("library", v)) => o.library = Some(v.into()),
            Some(("port", v)) => o.port = v.parse().unwrap_or_else(|_| die("bad --port")),
            Some(("host", v)) => o.host = v.into(),
            Some(("no-sacn", _)) => no_sacn = true,
            Some(("no-viewer", _)) => o.no_viewer = true,
            Some(("viewer-pack", v)) => o.viewer_pack = Some(v.into()),
            Some(("no-sacn-monitor", _)) => o.sacn_monitor = Some(false),
            Some(("sacn-monitor", _)) => o.sacn_monitor = Some(true),
            Some(("no-tsl", _)) => o.no_tsl = true,
            Some(("seed", v)) => seed = Some(v.into()),
            Some(("no-https", _)) => no_https = true,
            Some(("https-port", v)) => https_port = v.parse().unwrap_or_else(|_| die("bad --https-port")),
            Some(("cert", v)) => cert = Some(v.into()),
            Some(("key", v)) => key = Some(v.into()),
            Some(("tls-dir", v)) => tls_dir = Some(v.into()),
            Some(("unicast", v)) => unicast = Some(v.to_string()),
            Some(("iface", v)) => iface = Some(v.parse().unwrap_or_else(|_| die("bad --iface"))),
            Some(("state", v)) => o.state_file = Some(v.into()),
            Some(("log", v)) => o.log_file = Some(v.into()),
            Some(("no-log", _)) => o.no_log_file = true,
            Some(("setup-pin", v)) => o.setup_pin = Some(v.into()),
            Some(("recover-access", v)) => recover = Some(v.into()),
            Some(("setup-timeout", v)) => o.setup_timeout = v.parse().ok(),
            Some(("public", v)) => crate::assets::use_folder(v),
            Some(("rosstalk", v)) => ports.0 = v.parse().unwrap_or_else(|_| die("bad --rosstalk")),
            Some(("closures", v)) => ports.1 = v.parse().unwrap_or_else(|_| die("bad --closures")),
            Some(("osc", v)) => ports.2 = v.parse().unwrap_or_else(|_| die("bad --osc")),
            Some(("node", v)) => o.pair_cli["node"] = v.into(),
            Some(("peer", v)) => o.pair_cli["peer"] = v.into(),
            Some(("pair-key", v)) => o.pair_cli["key"] = v.into(),
            Some(("help", _)) => usage(0),
            _ => usage(2),
        }
    }
    // The demo ignores the show, data folder, store, accounts and every network option it was given.
    let demo = crate::look::demo_mode::enabled();
    let again: Vec<String> = std::env::args().skip(1).collect();
    if demo {
        let file = crate::look::demo_mode::fresh_show().unwrap_or_else(|e| die(&format!("demo show: {e}")));
        o = LookServerOpts { port: o.port, host: o.host, log: false, persist: false, demo: true, no_tsl: true, sacn_monitor: Some(false), show: Some(file), pair_cli: serde_json::json!({}), ..Default::default() };
        data = None;
        recover = None;
        seed = None;
        no_https = true;
        no_sacn = true;
        ports = (0, 0, 0);
    }
    // No --show: the show lives in --data (or ./shows), made empty the first time; the panel then offers the demos.
    if o.show.is_none() {
        let dir = data.clone().unwrap_or_else(|| "shows".into());
        let file = dir.join("show.qlx.json");
        if !file.exists() {
            let doc = crate::look::demos::empty_show(crate::look::demos::EmptyShow { show_name: "", space_name: "", first_start: true, show_kind: "", location: None, spaces: None });
            if let Err(e) = crate::look::files::write_json_atomic(&file, &doc) { die(&format!("{}: {e}", file.display())); }
            eprintln!("No show given: started an empty show at {}", file.display());
        }
        o.show = Some(file);
        o.no_show_arg = true;
    }
    if let Some(name) = recover {
        return match crate::look::server::recover_access(o.show.as_ref().unwrap(), &name) {
            Ok(pw) => { println!("Account {name}: Admin, authenticator off, password {pw}\nSign in, then change the password (USER > PASSWORD). Restart is not needed."); 0 }
            Err(e) => die(&e),
        };
    }
    if !no_https {
        let dir = tls_dir.unwrap_or_else(|| o.show.as_ref().and_then(|s| s.parent().map(|p| p.to_path_buf())).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| ".".into()).join("tls"));
        o.https = Some(crate::look::tls::HttpsOpts { port: https_port, cert, key, dir });
    }
    let on = |p: u16| (p != 0).then_some(p);
    o.inputs = crate::look::inputs::InputPorts { rosstalk: on(ports.0), closures: on(ports.1), osc: on(ports.2) };
    if !no_sacn {
        let u = match unicast.as_deref().map(crate::look::sacn::parse_unicast).transpose() { Ok(u) => u.flatten(), Err(e) => die(&e) };
        o.sacn = Some(crate::look::sacn::SacnConfig { unicast: u, iface, port: None, art_port: None });
    }
    // QLX_STORE (hosted deploy): the data folder (the show's folder) kept in that S3 store. Its copies come down before
    // the show is read. Unset: no store, nothing changes.
    if !demo && std::env::var("QLX_STORE").map_or(false, |v| !v.trim().is_empty()) {
        let dir = o.show.as_ref().and_then(|s| s.parent().map(|p| p.to_path_buf())).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| ".".into());
        let env: std::collections::HashMap<String, String> = std::env::vars().collect();
        if let Some(st) = crate::look::store::store_from_env(&env, &dir, Box::new(|m| eprintln!("{m}"))) {
            st.restore();
            o.store = Some(std::sync::Arc::new(st));
        }
    }
    // --seed=FILE: the first start with no show file copies FILE there. After the store restore, so a show kept in
    // the bucket is never replaced by the sample.
    if let (Some(from), Some(show)) = (&seed, &o.show) {
        if !show.exists() {
            if let Some(d) = show.parent().filter(|p| !p.as_os_str().is_empty()) { let _ = std::fs::create_dir_all(d); }
            if let Err(e) = std::fs::copy(from, show) { die(&format!("--seed: {}: {e}", from.display())); }
        }
    }
    install_stop_handlers();
    if !demo {
        let beside = o.show.as_ref().and_then(|s| s.parent()).filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf()).unwrap_or_else(|| ".".into());
        crate::look::faults::record(beside.join("qlx-faults.log"));
    }
    match start_look_server(o) {
        Ok(server) => {
            while !stop_requested() {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if demo && crate::look::demo_mode::reset_due() { restart(&again); }
            }
            eprintln!("studio-lx: stopping");
            server.close();
            // The output thread sends sACN stream-terminated once it sees the stop; give it a moment to go out.
            std::thread::sleep(std::time::Duration::from_millis(500));
            0
        }
        Err(e) => die(&e),
    }
}

/// Start over as a new process, which writes a fresh demo show. Sockets close on exec, so the port is free again.
fn restart(args: &[String]) -> ! {
    std::thread::sleep(std::time::Duration::from_millis(300)); // let the RESET reply go out
    let exe = std::env::current_exe().unwrap_or_else(|e| die(&e.to_string()));
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    #[cfg(unix)]
    { use std::os::unix::process::CommandExt; die(&format!("demo reset: {}", cmd.exec())) }
    #[cfg(not(unix))]
    { let _ = cmd.spawn(); std::process::exit(0) }
}

fn die(m: &str) -> ! { eprintln!("studio-lx: {m}"); std::process::exit(1) }
fn usage(code: i32) -> ! {
    eprintln!("usage: studio-lx [--show=FILE] [--data=DIR] [--library=DIR] [--port=8080] [--host=0.0.0.0] [--public=DIR] [--setup-pin=PIN] [--recover-access=NAME] [--setup-timeout=MIN] [--rosstalk=7788] [--closures=7789] [--osc=8000] [--node=A|B --peer=HOST[:PORT] --pair-key=KEY] [--state=FILE] [--log=FILE|--no-log] [--no-sacn] [--no-tsl] [--seed=FILE] [--no-https] [--https-port=8443] [--cert=FILE --key=FILE] [--tls-dir=DIR] [--unicast=IP[@universes],...] [--iface=IP]");
    std::process::exit(code)
}
