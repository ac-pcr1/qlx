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
