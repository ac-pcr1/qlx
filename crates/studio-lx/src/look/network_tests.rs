//! Access control and the network surface: requests from other sites, damaged packets, slow clients, lock order.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::server::{start_look_server, LookServer, LookServerOpts, ReqCtx};

fn sample_copy() -> PathBuf {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/sample-show.qlx.json");
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("qlx-net-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join("show.qlx.json");
    std::fs::copy(&src, &dest).unwrap();
    dest
}

fn start(f: impl FnOnce(&mut LookServerOpts)) -> LookServer {
    let mut o = LookServerOpts::for_tests(sample_copy());
    o.setup_pin = Some("1234".into());
    f(&mut o);
    start_look_server(o).expect("start")
}

fn raw(port: u16, req: &str) -> (u16, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let status = out.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_str(out.split_once("\r\n\r\n").unwrap().1).unwrap_or(Value::Null))
}

fn setup_ctx(s: &LookServer) -> ReqCtx { ReqCtx { setup: s.unlock_setup("1234"), ..Default::default() } }

fn look_up(s: &LookServer) -> Value { s.request("GET", "/api/state", None).1["spaces"]["interview"]["look"].clone() }

#[test]
fn osc_bundles_nested_thousands_deep_are_refused() {
    use super::inputs::decode_osc;
    let mut p = super::inputs::encode_osc("/qlx/release", &[]);
    while p.len() + 20 <= 65_000 {
        let mut b = b"#bundle\0\0\0\0\0\0\0\0\x01".to_vec();
        b.extend((p.len() as i32).to_be_bytes());
        b.extend(p);
        p = b;
    }
    assert!(decode_osc(&p).is_err());
    // a bundle in a bundle is ordinary
    let one = super::inputs::encode_osc("/qlx/release", &[]);
    let wrap = |x: Vec<u8>| { let mut b = b"#bundle\0\0\0\0\0\0\0\0\x01".to_vec(); b.extend((x.len() as i32).to_be_bytes()); b.extend(x); b };
    assert_eq!(decode_osc(&wrap(wrap(one))).unwrap().len(), 1);
}

#[test]
fn a_web_page_cannot_post_rosstalk_lines() {
    let s = start(|o| o.inputs = super::inputs::InputPorts { rosstalk: Some(0), closures: None, osc: None });
    let port = s.request("GET", "/api/about", None).1["ports"]["rosstalk"].as_u64().unwrap() as u16;
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = "\nTAKE day\n";
    let _ = c.write_all(format!("POST / HTTP/1.1\r\nHost: x\r\nOrigin: http://evil.example\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
    std::thread::sleep(Duration::from_millis(400));
    assert_ne!(look_up(&s), "day");
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.write_all(b"TAKE day\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(look_up(&s), "day");
    s.close();
}

#[test]
fn a_dial_survives_looks_being_deleted() {
    let s = start(|_| {});
    let ctx = setup_ctx(&s);
    let (_, r) = s.request_as("POST", "/api/command", Some(json!({ "cmd": { "op": "config", "section": "decks", "value": { "plus": { "name": "Plus", "model": "plus", "pages": [{ "name": "P1", "keys": {} }], "dials": ["interview", null, null, null] } } } })), ctx.clone());
    assert_eq!(r["ok"], true, "{r}");
    // the sample's triggers name the look this deletes
    let (_, r) = s.request_as("POST", "/api/command", Some(json!({ "cmd": { "op": "config", "section": "triggers", "value": {} } })), ctx);
    assert_eq!(r["ok"], true, "{r}");
    let d = |q: &str| s.request("GET", &format!("/api/deck/dial?deck=plus&dial=0{q}"), None).1;
    let last = d("&step=-1");
    assert_eq!(last["ok"], true, "{last}");
    let id = last["look"].as_str().unwrap().to_string();
    let (_, r) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "delete", "kind": "look", "id": id, "confirm": true } })));
    assert_eq!(r["ok"], true, "{r}");
    let r = d("");
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(d("&step=1e30")["ok"], true);
    assert_eq!(d("&step=1")["ok"], true);
    s.close();
}

#[test]
fn password_tries_sent_at_once_still_stop_at_five() {
    let a = std::sync::Arc::new(super::access::Access::new(std::env::temp_dir().join(format!("qlx-net-pw-{}.access.json", std::process::id())), None, 30.0));
    assert_eq!(a.user_create("eng", "right-one", "engineer")["ok"], true);
    let gate = std::sync::Arc::new(std::sync::Barrier::new(24));
    let t: Vec<_> = (0..24).map(|i| { let (a, g) = (a.clone(), gate.clone()); std::thread::spawn(move || { g.wait(); a.login("eng", &format!("guess-{i}"), None, "10.0.0.9", true)["message"].as_str().unwrap().to_string() }) }).collect();
    let checked = t.into_iter().map(|t| t.join().unwrap()).filter(|m| m == "WRONG NAME OR PASSWORD").count();
    assert_eq!(checked, 5);
    // the right password doesn't use up a try
    let b = super::access::Access::new(std::env::temp_dir().join(format!("qlx-net-pw-{}.access.json", std::process::id())), None, 30.0);
    for _ in 0..8 { assert_eq!(b.login("eng", "right-one", None, "10.0.0.9", true)["ok"], true); }
}

#[test]
fn a_stuck_panel_does_not_hold_the_engine() {
    let s = start(|_| {});
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    c.write_all(b"GET /ws HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(400));
    // a client that stops reading, and enough log to fill its socket
    let big = "X".repeat(200_000);
    { let mut e = s.engine.lock().unwrap(); for _ in 0..100 { e.log_push(json!({ "at": 0, "input": "T", "by": "t", "cmd": null, "ok": true, "message": big })); } }
    let (t, mut worst) = (Instant::now(), Duration::ZERO);
    while t.elapsed() < Duration::from_secs(5) {
        let w = Instant::now();
        drop(s.engine.lock().unwrap());
        worst = worst.max(w.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(worst < Duration::from_millis(1000), "the engine was held for {worst:?}");
    drop(c);
    s.close();
}

#[test]
fn a_status_page_waiting_on_the_tally_does_not_hold_the_engine() {
    let s = std::sync::Arc::new(start(|o| o.no_tsl = false));
    let tally = s.tally().unwrap();
    let g = tally.lock().unwrap(); // as during a slow name lookup
    let s2 = s.clone();
    let t = std::thread::spawn(move || s2.request("GET", "/api/health", None));
    std::thread::sleep(Duration::from_millis(300));
    let free = s.engine.try_lock().is_ok() || { std::thread::sleep(Duration::from_millis(200)); s.engine.try_lock().is_ok() };
    drop(g);
    assert_eq!(t.join().unwrap().0, 200);
    assert!(free, "the engine was held while /api/health waited for the tally sender");
}

#[test]
fn opening_a_kiosk_never_deadlocks_with_an_edit() {
    let s = std::sync::Arc::new(start(|_| {}));
    let ctx = setup_ctx(&s);
    let (_, r) = s.request_as("POST", "/api/command", Some(json!({ "cmd": { "op": "config", "section": "kiosks", "value": { "desk": { "name": "Desk", "space": "interview", "items": [{ "look": "day" }] } } } })), ctx.clone());
    assert_eq!(r["ok"], true, "{r}");
    let (_, k) = s.request_as("POST", "/api/kiosk/key", Some(json!({ "id": "desk" })), ctx);
    let key = k["key"].as_str().unwrap().to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    let (s1, tx1) = (s.clone(), tx.clone());
    std::thread::spawn(move || { for _ in 0..400 { raw(s1.port, &format!("GET /manifest.webmanifest?kiosk=desk&key={key} HTTP/1.1\r\nHost: x\r\n\r\n")); } tx1.send(()).ok(); });
    let s2 = s.clone();
    std::thread::spawn(move || { for i in 0..400 { s2.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { "key-l": { "x": i % 100, "y": 50 } } } }))); } tx.send(()).ok(); });
    for _ in 0..2 { rx.recv_timeout(Duration::from_secs(60)).expect("deadlock: the show and engine locks were taken in opposite orders"); }
}

#[test]
fn a_page_on_another_site_cannot_run_commands() {
    let s = start(|_| {});
    let body = r#"{"cmd":{"op":"fire","look":"day","fade":0}}"#;
    let host = format!("127.0.0.1:{}", s.port);
    let post = |extra: &str| raw(s.port, &format!("POST /api/command HTTP/1.1\r\nHost: {host}\r\n{extra}Content-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}", body.len()));
    let get = |extra: &str| raw(s.port, &format!("GET /api/deck/press?do=look&id=day HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n"));
    // over plain http to an address browsers leave Sec-Fetch-Site out: Origin is all there is
    for e in ["Origin: http://evil.example\r\n", "Origin: null\r\n", "Origin: http://127.0.0.1:1\r\n", "Sec-Fetch-Site: cross-site\r\n"] {
        assert_eq!(post(e).0, 403, "POST {e}");
        assert_eq!(get(e).0, 403, "GET {e}");
    }
    assert_eq!(get("Referer: http://evil.example/x\r\n").0, 403);
    assert_ne!(look_up(&s), "day");
    // the panel itself, a proxy that keeps the public name in x-forwarded-host, Companion and curl
    assert_eq!(post(&format!("Origin: http://{host}\r\n")).0, 200);
    assert_eq!(post("Sec-Fetch-Site: same-origin\r\nOrigin: https://qlx.example\r\n").0, 200);
    assert_eq!(post("Origin: https://qlx.example\r\nX-Forwarded-For: 10.0.0.1\r\nX-Forwarded-Host: qlx.example\r\n").0, 200);
    assert_eq!(post("Origin: https://qlx.example\r\nX-Forwarded-For: 10.0.0.1\r\n").0, 200);
    // a proxy on another port that passes the name without it (nginx: X-Forwarded-Host $host)
    assert_eq!(post("Origin: http://qlx.example:8088\r\nX-Forwarded-For: 10.0.0.1\r\nX-Forwarded-Host: qlx.example\r\n").0, 200);
    assert_eq!(post("Origin: http://evil.example:8088\r\nX-Forwarded-For: 10.0.0.1\r\nX-Forwarded-Host: qlx.example\r\n").0, 403);
    assert_eq!(post("").0, 200);
    assert_eq!(get("").0, 200);
    s.close();
}

#[test]
fn a_name_with_accents_in_a_link_is_read_as_utf8() {
    let s = start(|_| {});
    let (_, r) = raw(s.port, "GET /api/deck/press?do=look&id=caf%C3%A9 HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(r["message"], "NO LOOK CAF\u{c9} ON THIS SERVER");
    s.close();
}

/// Damaged and hostile commands: each answers; none leaves the engine locked or the server dead.
#[test]
fn damaged_commands_never_panic() {
    let s = start(|_| {});
    let ctx = setup_ctx(&s);
    let (_, r) = s.request_as("POST", "/api/command", Some(json!({ "cmd": { "op": "config", "section": "kiosks", "value": { "desk": { "name": "Desk", "space": "interview", "extended": true, "groups": ["keys"], "fixtures": ["key-l"], "items": [{ "look": "day" }] } } } })), ctx.clone());
    assert_eq!(r["ok"], true, "{r}");
    let key = s.request_as("POST", "/api/kiosk/key", Some(json!({ "id": "desk" })), ctx.clone()).1["key"].as_str().unwrap().to_string();
    let mut seed = std::env::var("FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0x9e3779b97f4a7c15u64);
    let n: usize = std::env::var("FUZZ_N").ok().and_then(|v| v.parse().ok()).unwrap_or(400);
    let mut rnd = |m: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % m as u64) as usize };
    let ops = ["position", "positionimport", "fire", "overlay", "release", "back", "panic", "gm", "blackout", "onair", "fx", "rec", "fxrate", "bus", "fxgm", "buskill", "set", "clear", "parked", "talent", "reset", "place", "recording", "effect", "record", "delete", "copy", "move", "label", "fields", "convert", "lookchannel", "lookchannels", "palvalue", "home", "undo", "redo", "config"];
    let keys = ["space", "look", "overlay", "fx", "recipe", "rec", "id", "kind", "section", "to", "from", "set", "values", "presets", "targets", "fixture", "fixtures", "level", "time", "fade", "on", "section", "value", "key", "line", "layer", "rate", "effect", "recording", "changes", "name", "number", "param", "value", "mode", "confirm", "position", "positions", "person", "action", "type", "ids", "layers", "entries", "steps", "ref", "preset", "group", "label", "text", "only", "source", "slot", "field", "delay"];
    let vals = [json!(null), json!(true), json!(false), json!(0), json!(-1), json!(1), json!(50), json!(1e308), json!(-1e308), json!(u64::MAX), json!(0.5), json!(""), json!("day"), json!("interview"), json!("flash1"), json!("all"), json!("key-l"), json!("fix:key-l"), json!("group:keys"), json!("keys"), json!("look"), json!("overlay"), json!("fx"), json!("group"), json!("preset"), json!("manual"), json!("programmer"), json!("goal"), json!("back-pulse"), json!("home-white"), json!("intensity"), json!("\u{e9}\u{1F600}"), json!("caf\u{e9}"), json!("talent"), json!("fixtures"), json!("spaces"), json!("triggers"), json!("output"), json!("kiosks"), json!("decks"), json!("profiles"), json!([]), json!({}), json!(["key-l"]), json!(["fix:key-l", null, 3]), json!({ "intensity": 50 }), json!({ "key-l": { "intensity": 1e300 } }), json!({ "bpm": 0 }), json!({ "hz": -1 }), json!({ "name": "x", "space": "interview" }), json!({ "x": 1, "y": 2 }), json!([[[[]]]]), json!("desk"), json!("desk_a"), json!("record"), json!("update"), json!("stage"), json!("house"), json!("999"), json!("1.5")];
    for _ in 0..n {
        let mut c = json!({ "op": ops[rnd(ops.len())] });
        for _ in 0..rnd(8) { c[keys[rnd(keys.len())]] = vals[rnd(vals.len())].clone(); }
        if rnd(3) == 0 { c["space"] = json!("interview"); }
        if rnd(3) == 0 { c["kind"] = json!(["look", "overlay", "fx", "group", "preset"][rnd(5)]); }
        let route = rnd(12);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match route {
            0 => s.request_as("POST", "/api/k/desk/fire", Some({ let mut b = c.clone(); b["key"] = json!(key); b["ext"] = json!("set"); b }), ctx.clone()),
            1 => s.request_as("POST", "/api/cmd", Some({ let mut b = c.clone(); b["client"] = json!("t"); b["line"] = c["name"].clone(); b["fixturePick"] = c["positions"].clone(); b }), ctx.clone()),
            2 => s.request_as("POST", "/api/print", Some(json!({ "cmds": [c.clone(), [c.clone()]] })), ctx.clone()),
            _ => s.request_as("POST", "/api/command", Some(json!({ "cmd": c })), ctx.clone()),
        }));
        assert!(r.is_ok(), "panicked on route {route}: {c}");
        assert!(!s.engine.is_poisoned() && !s.doc.is_poisoned(), "locks poisoned by {c}");
        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { let mut e = s.engine.lock().unwrap(); e.tick(None); e.frames().len() }));
        assert!(drawn.is_ok(), "output panicked after {c}");
    }
    let qs = ["space", "look", "id", "kind", "deck", "page", "key", "do", "dial", "step", "push", "topic", "n", "universe", "mini", "start", "surface", "back", "profile", "mode", "file", "kspace", "v", "q", "name"];
    let qv = ["", "0", "-1", "1", "99999999999999999999", "1e30", "NaN", "day", "interview", "%", "%f", "%e9%", "%C3%A9", "..%2F..", "look", "line", "output", "desk", "*", "%00", "\u{e9}"];
    let paths = ["/api/look", "/api/show", "/api/state", "/api/levels", "/api/library", "/api/log", "/api/layers", "/api/preset", "/api/preview", "/api/settings", "/api/companion", "/api/deck/press", "/api/deck/dial", "/api/deck/companion", "/api/deck/companion-export", "/api/deck/companion-export-all", "/api/deck/companion-poll", "/api/deck/companion-alert-jump", "/api/help", "/api/viewer", "/api/outputs/live", "/api/pair", "/api/sacn", "/api/capture", "/api/player", "/api/native/profile/inspect", "/api/show/copy", "/api/backup/file", "/api/show/library", "/api/k/desk", "/manifest.webmanifest"];
    for _ in 0..n {
        let mut p = format!("{}?", paths[rnd(paths.len())]);
        for _ in 0..rnd(5) { p.push_str(&format!("{}={}&", qs[rnd(qs.len())], qv[rnd(qv.len())])); }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.request_as("GET", &p, None, ctx.clone())));
        assert!(r.is_ok() && !s.engine.is_poisoned(), "panicked on {p}");
    }
    let words = ["GO", "LOOK", "GROUP", "CH", "AT", "FULL", "1", "0", "1.5", "THRU", "+", "-", "/", "*", "@", "FX", "RATE", "BPM", "99999999999999999999", "1e400", "SPACE", "INTERVIEW", "RECORD", "UPDATE", "DELETE", "COPY", "TO", "TIME", "DELAY", "SAFE", "ON", "OFF", "BACK", "RELEASE", "\"", "\"caf\u{e9}\"", "\u{1F600}", ";", "CP", "HOME", "LABEL", "MOVE", "UNDO", "CLEAR", "TALENT", "SETUP", "PATCH", "TAB", "KIOSK", "?", "COLOUR", "R", "G", "#", "%", "RECORDING", "BLACKOUT", "ONAIR", "GM", "SUB", "OVERLAY", "ADDRESS", "1/512", "U6"];
    for _ in 0..n {
        let line = (0..rnd(9)).map(|_| words[rnd(words.len())]).collect::<Vec<_>>().join(if rnd(4) == 0 { "" } else { " " });
        let mode = ["run", "edit"][rnd(2)];
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { s.request_as("POST", "/api/parse", Some(json!({ "line": line })), ctx.clone()); s.request_as("POST", "/api/cmd", Some(json!({ "client": "f", "mode": mode, "line": line })), ctx.clone()) }));
        assert!(r.is_ok() && !s.engine.is_poisoned(), "panicked on {mode} line {line}");
    }
    for p in ["/api/look", "/api/state", "/api/levels", "/api/log", "/api/companion", "/api/health", "/api/log/export?format=csv", "/api/show/export"] { assert_eq!(s.request("GET", p, None).0, 200, "{p}"); }
    s.close();
}
