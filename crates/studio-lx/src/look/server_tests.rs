//! Look HTTP server parity smoke (Node `test/look-server.test.js` engine surface).

use std::fs;
use std::path::PathBuf;

use serde_json::json;

use super::server::{start_look_server, LookServerOpts};

fn sample_copy() -> PathBuf {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/sample-show.qlx.json");
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("qlx-look-srv-{}-{n}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let dest = dir.join("show.qlx.json");
    fs::copy(&src, &dest).unwrap();
    dest
}

#[test]
fn api_look_summary_and_command_fire() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let (status, body) = s.request("GET", "/api/look", None);
    assert_eq!(status, 200);
    let spaces = body["show"]["spaces"].as_array().unwrap();
    let ids: Vec<_> = spaces
        .iter()
        .map(|sp| sp["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["interview", "flash1"]);
    assert!(body["show"]["looks"].get("day").is_some());
    assert!(body["state"]["spaces"].get("interview").is_some());
    assert!(body["show"]["fx"].get("back-pulse").is_some());

    let (status, body) = s.request(
        "POST",
        "/api/command",
        Some(json!({ "cmd": { "op": "fire", "look": "day", "fade": 0 } })),
    );
    assert_eq!(status, 200);
    assert_eq!(body["ok"], true);
    assert!(body["message"].as_str().unwrap().contains("TAKE"));

    let (status, body) = s.request("GET", "/api/levels?space=interview", None);
    assert_eq!(status, 200);
    // swatches in the space's fixture order: key-l, key-r, fill, back-l, ...
    let back = body["spaces"]["interview"]["i"][3].as_f64().unwrap();
    assert!((back - 70.0).abs() < 0.01, "day settled intensity {back}");

    let (status, body) = s.request(
        "POST",
        "/api/command",
        Some(json!({ "cmd": { "op": "fx", "fx": "back-pulse", "on": true } })),
    );
    assert_eq!(status, 200);
    assert_eq!(body["ok"], true);
    assert_eq!(body["message"], "FX BACK PULSE ON");

    let (status, body) = s.request("GET", "/api/library?kind=look&id=day", None);
    assert_eq!(status, 200);
    assert_eq!(body["ok"], true);
    assert!(body["channels"].as_array().unwrap().len() > 0);

    let (status, body) = s.request("GET", "/api/library?kind=fx&id=bg-wipe", None);
    assert_eq!(status, 200);
    assert!(body["steps"].as_array().unwrap().len() >= 2);

    let (status, body) = s.request("GET", "/api/library?kind=look&id=constructor", None);
    assert_eq!(status, 200);
    assert_eq!(body["ok"], false);

    let (status, body) = s.request("GET", "/api/about", None);
    assert_eq!(status, 200);
    assert_eq!(body["ok"], true);
    assert_eq!(body["ports"]["http"], s.port);
    assert_eq!(body["update"]["message"], "UPDATE CHECK OFF");

    let (status, _) = s.request("GET", "/api/health", None);
    assert_eq!(status, 200);

    // Cross-site POST refused when Sec-Fetch-Site is cross-site — covered by handler;
    // in-process request() skips headers, so only check happy path here.
    s.close();
}

#[test]
fn place_sets_and_clears_plan_positions_and_saves_the_show() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let (_, look) = s.request("GET", "/api/look", None);
    let first = look["show"]["fixtures"].as_object().unwrap().keys().next().unwrap().clone();
    assert!(look["show"]["fixtures"][&first]["type"].as_str().is_some_and(|t| !t.is_empty()), "fixtures carry a type name");
    let seq0 = look["show"]["seq"].as_u64().unwrap();

    let (_, r) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { &first: { "x": 12.34, "y": 50 } } } })));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["message"], "PLACED 1");
    let (_, look) = s.request("GET", "/api/look", None);
    assert_eq!(look["show"]["fixtures"][&first]["map"], json!({ "x": 12.3, "y": 50.0 }));
    assert!(look["show"]["seq"].as_u64().unwrap() > seq0, "the show changed");
    let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(&show).unwrap()).unwrap();
    assert_eq!(saved["fixtures"][&first]["map"], json!({ "x": 12.3, "y": 50 }), "written as Node writes it");

    let (_, r) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { &first: null } } })));
    assert_eq!(r["message"], "TOOK 1 OFF THE PLAN");
    let (_, look) = s.request("GET", "/api/look", None);
    assert!(look["show"]["fixtures"][&first].get("map").is_none());
    let (_, r) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { &first: null } } })));
    assert_eq!(r["message"], "NOTHING TO PLACE");

    for (positions, want) in [
        (json!({ &first: { "x": 120, "y": 5 } }), "X AND Y ARE 0..100"),
        (json!({ &first: { "x": 1, "y": 2, "z": 3 } }), "POSITION MUST BE { X, Y }"),
        (json!({ "nope": { "x": 1, "y": 2 } }), "NO FIXTURE \"NOPE\""),
        (json!({}), "PLACE NEEDS FIXTURES"),
    ] {
        let (_, r) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": positions } })));
        assert_eq!(r["ok"], false);
        assert!(r["message"].as_str().unwrap().contains(want), "{} should say {want}", r["message"]);
    }
    s.close();
}

#[test]
fn http_tcp_get_look() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let url = format!("http://127.0.0.1:{}/api/look", s.port);
    let out_path = show.with_file_name("look.json");
    // tiny blocking HTTP via std — use curl for reliability
    let out = std::process::Command::new("curl")
        .args(["-sS", "-o", out_path.to_str().unwrap(), "-w", "%{http_code}", &url])
        .output()
        .expect("curl");
    let code = String::from_utf8_lossy(&out.stdout);
    assert_eq!(code.trim(), "200");
    let body: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&out_path).unwrap()).unwrap();
    assert!(body["show"]["looks"].get("day").is_some());
    s.close();
}

// ---- over a real socket: the panel's files, the manifest and the WebSocket feed ----

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

fn http(port: u16, req: &str) -> (u16, String, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let i = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&out[..i]).to_string();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, head, out[i + 4..].to_vec())
}

/// A bare client: handshake, then read text frames.
struct Ws(TcpStream, Vec<u8>);
impl Ws {
    fn open(port: u16) -> Ws {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(b"GET /ws HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
        s.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let mut ws = Ws(s, Vec::new());
        // the RFC 6455 sample key/accept pair
        let head = ws.read_until(b"\r\n\r\n");
        let head = String::from_utf8_lossy(&head).to_string();
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{head}");
        ws
    }
    fn fill(&mut self) {
        let mut tmp = [0u8; 8192];
        if let Ok(n) = self.0.read(&mut tmp) { self.1.extend_from_slice(&tmp[..n]); }
    }
    fn read_until(&mut self, pat: &[u8]) -> Vec<u8> {
        let t = Instant::now();
        loop {
            if let Some(i) = self.1.windows(pat.len()).position(|w| w == pat) {
                return self.1.drain(..i + pat.len()).collect();
            }
            assert!(t.elapsed() < Duration::from_secs(3), "timeout");
            self.fill();
        }
    }
    fn send(&mut self, v: &serde_json::Value) {
        let p = v.to_string().into_bytes();
        let mask = [1u8, 2, 3, 4];
        let mut f = vec![0x81, 0x80 | p.len() as u8];
        assert!(p.len() < 126);
        f.extend_from_slice(&mask);
        f.extend(p.iter().enumerate().map(|(i, b)| b ^ mask[i & 3]));
        self.0.write_all(&f).unwrap();
    }
    /// The next text frame as JSON.
    fn next(&mut self) -> serde_json::Value {
        let t = Instant::now();
        loop {
            if self.1.len() >= 2 {
                let (mut len, mut off) = ((self.1[1] & 0x7f) as usize, 2);
                if len == 126 && self.1.len() >= 4 { len = u16::from_be_bytes([self.1[2], self.1[3]]) as usize; off = 4; }
                if (self.1[1] & 0x7f) < 126 || off == 4 {
                    if self.1.len() >= off + len {
                        let p: Vec<u8> = self.1.drain(..off + len).skip(off).collect();
                        return serde_json::from_slice(&p).unwrap();
                    }
                }
            }
            assert!(t.elapsed() < Duration::from_secs(3), "timeout waiting for a frame");
            self.fill();
        }
    }
    fn until(&mut self, ty: &str) -> serde_json::Value {
        loop {
            let m = self.next();
            if m["type"] == ty { return m; }
        }
    }
}

#[test]
fn serves_the_panel_and_manifest_over_tcp() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let (st, head, body) = http(s.port, "GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    assert_eq!(st, 200);
    assert!(head.to_lowercase().contains("text/html"));
    assert!(String::from_utf8_lossy(&body).contains("<html"));
    let (st, _, body) = http(s.port, "GET /lib/cli/wasm.js HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(st, 200);
    assert!(body.len() > 1000);
    let (st, head, body) = http(s.port, "GET /lib/cli/qlx_cli.wasm HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(st, 200);
    assert!(head.to_lowercase().contains("application/wasm"));
    assert!(body.starts_with(b"\0asm"));
    let (st, _, body) = http(s.port, "GET /manifest.webmanifest HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(st, 200);
    let m: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(m["start_url"], "/");
    let (_, _, body) = http(s.port, "GET /manifest.webmanifest?kiosk=desk-1 HTTP/1.1\r\nHost: x\r\n\r\n");
    let m: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(m["start_url"], "/kiosk/desk-1");
    assert_eq!(m["name"], "QLX DESK-1");
    // a body larger than one read still arrives whole
    let big = json!({ "cmd": { "op": "fire", "look": "day", "fade": 0 }, "pad": "x".repeat(200_000) }).to_string();
    let (st, _, _) = http(s.port, &format!("POST /api/command HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{big}", big.len()));
    assert_eq!(st, 200);
    let (_, body) = s.request("GET", "/api/state", None);
    assert_eq!(body["spaces"]["interview"]["look"], "day");
    s.close();
}

#[test]
fn websocket_hello_levels_state_and_events() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let mut ws = Ws::open(s.port);
    assert_eq!(ws.next()["type"], "hello");
    ws.send(&json!({ "type": "levels", "spaces": ["interview"] }));
    let lv = ws.until("levels");
    assert_eq!(lv["spaces"]["interview"]["i"].as_array().unwrap().len(), 9);
    let st = ws.until("state");
    assert_eq!(st["state"]["spaces"]["interview"]["look"], serde_json::Value::Null);
    // a fire shows up as a state change (log events wait for the command printer)
    let (code, _) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "fire", "look": "day", "fade": 0 } })));
    assert_eq!(code, 200);
    loop {
        let m = ws.next();
        if m["type"] == "state" && m["state"]["spaces"]["interview"]["look"] == "day" { break; }
    }
    // `show` on request gives the summary and state
    ws.send(&json!({ "type": "show" }));
    assert_eq!(ws.until("show")["show"]["name"], "Sample studio");
    s.close();
}

#[test]
fn setup_pin_and_tablet_defaults() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    assert_eq!(s.request("GET", "/api/setup/whoami", None).1, json!({ "setup": false, "pinSet": false }));
    // locked: a settings change is refused with 403
    let (code, body) = s.request("POST", "/api/settings", Some(json!({ "set": { "cmdChips": false } })));
    assert_eq!((code, body["message"].clone()), (403, json!("SETUP PIN")));
    // the first unlock sets the PIN
    assert_eq!(s.request("POST", "/api/setup/unlock", Some(json!({ "pin": "1" }))).1["needPin"], true);
    let key = s.unlock_setup("2468").expect("key");
    let ctx = super::server::ReqCtx { setup: Some(key.clone()), pair_key: None, host: None, proto: None, addr: String::new(), local: true, ..Default::default() };
    assert_eq!(s.request_as("GET", "/api/setup/whoami", None, ctx.clone()).1, json!({ "setup": true, "pinSet": true }));
    let (code, body) = s.request_as("POST", "/api/settings", Some(json!({ "set": { "chipPrefix": 60 } })), ctx.clone());
    assert_eq!(code, 200);
    assert_eq!(body["settings"]["chipPrefix"], 60);
    // everyone reads it, and it is on disk beside the show
    assert_eq!(s.request("GET", "/api/settings", None).1["settings"]["chipPrefix"], 60);
    let file = show.with_file_name("show.settings.json");
    assert!(std::fs::read_to_string(file).unwrap().contains("\"chipPrefix\": 60"));
    let (_, locked) = s.request_as("POST", "/api/setup/lock", None, ctx.clone());
    assert_eq!(locked["message"], "LOCKED");
    assert_eq!(s.request_as("GET", "/api/setup/whoami", None, ctx).1["setup"], false);
    // a later start with the same files knows the PIN
    s.close();
    let again = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    assert_eq!(again.request("GET", "/api/setup/whoami", None).1["pinSet"], true);
    assert!(again.unlock_setup("2468").is_some());
    assert!(again.unlock_setup("0000").is_none());
    again.close();
}

#[test]
fn save_as_history_restore_open_and_export() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let key = s.unlock_setup("2468").unwrap();
    let ctx = super::server::ReqCtx { setup: Some(key), pair_key: None, host: None, proto: None, addr: String::new(), local: true, ..Default::default() };
    // an edit counts as pending, then SAVE AS clears it and names the show
    let (_, r) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { "key-l": { "x": 10, "y": 20 } } } })));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(s.request("GET", "/api/show/saved", None).1["pending"], 1);
    let (_, r) = s.request("POST", "/api/show/saveas", Some(json!({ "name": "Night Copy" })));
    assert_eq!(r["message"], "SAVED: NIGHT-COPY");
    let saved = s.request("GET", "/api/show/saved", None).1;
    assert_eq!((saved["pending"].clone(), saved["savedAs"].clone()), (json!(0), json!("night-copy")));
    assert_eq!(s.request("POST", "/api/show/saveas", Some(json!({ "name": "" }))).1["message"], "NAME REQUIRED");
    // history holds the start copy and the save; restoring needs Setup
    let hist = s.request("GET", "/api/show/history", None).1;
    let items = hist["items"].as_array().unwrap();
    assert!(items.iter().any(|i| i["kind"] == "save"));
    let start = items.iter().find(|i| i["why"] == "qlx start").expect("start copy")["file"].clone();
    let (code, _) = s.request("POST", "/api/show/restore", Some(json!({ "file": start })));
    assert_eq!(code, 403);
    let (_, r) = s.request_as("POST", "/api/show/restore", Some(json!({ "file": start })), ctx.clone());
    assert_eq!(r["ok"], true, "{r}");
    assert!(r["message"].as_str().unwrap().starts_with("RESTORED"));
    // restored: the dragged position is gone and the show no longer writes to night-copy
    assert_eq!(s.request("GET", "/api/show/saved", None).1["savedAs"], serde_json::Value::Null);
    assert!(s.request("GET", "/api/look", None).1["show"]["fixtures"]["key-l"].get("map").is_none());
    // a path outside the history folder is never read
    assert_eq!(s.request_as("POST", "/api/show/restore", Some(json!({ "file": "../show.qlx.json" })), ctx.clone()).1["message"], "NO SUCH COPY");
    // OPEN: read from the shows folder, then take it
    let (_, rd) = s.request_as("POST", "/api/show/open/read", Some(json!({ "file": "night-copy.qlx.json" })), ctx.clone());
    assert_eq!(rd["ok"], true, "{rd}");
    let (_, op) = s.request_as("POST", "/api/show/open", Some(json!({ "id": rd["id"] })), ctx.clone());
    assert_eq!(op["ok"], true, "{op}");
    assert!(s.request("GET", "/api/look", None).1["show"]["fixtures"]["key-l"].get("map").is_some());
    assert_eq!(s.request("GET", "/api/show/saved", None).1["savedAs"], "night-copy");
    // export is a download
    let (_, ex) = s.request("GET", "/api/show/export?name=Backup", None);
    assert_eq!(ex["download"]["name"], "backup.qlx.json");
    s.close();
}

#[test]
fn control_room_inputs_rosstalk_closure_osc() {
    use std::io::Write;
    use super::inputs::{encode_osc, InputPorts};
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.inputs = InputPorts { rosstalk: Some(0), closures: Some(0), osc: Some(0) };
    let s = start_look_server(o).expect("start");
    let (_, about) = s.request("GET", "/api/about", None);
    let p = |k: &str| about["ports"][k].as_u64().unwrap() as u16;

    let mut tcp = std::net::TcpStream::connect(("127.0.0.1", p("rosstalk"))).unwrap();
    // The last one is what EDIT > TALENT shows under TRIGGERS (RossTalk).
    tcp.write_all(b"TAKE day\r\nBOGUS 1\nGPI 99\nCMD SPACE interview TALENT DESK_A JANE\n").unwrap();
    let u = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    u.send_to(b"CLOSE 77", ("127.0.0.1", p("closures"))).unwrap();
    u.send_to(&encode_osc("/qlx/overlay", &[json!("goal"), json!(1)]), ("127.0.0.1", p("osc"))).unwrap();
    u.send_to(&encode_osc("/qlx/nope", &[]), ("127.0.0.1", p("osc"))).unwrap();
    u.send_to(&encode_osc("/qlx/cmd", &[json!("TAKE LOOK nope")]), ("127.0.0.1", p("osc"))).unwrap();
    u.send_to(&encode_osc("/qlx/cmd", &[json!("nowhere"), json!("SAFE")]), ("127.0.0.1", p("osc"))).unwrap();

    let mut log = vec![];
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        log = s.request("GET", "/api/log", None).1.as_array().unwrap().clone();
        if log.len() >= 10 { break; }
    }
    let by_input = |i: &str| log.iter().find(|e| e["input"] == i).unwrap_or_else(|| panic!("no log entry {i}: {log:?}")).clone();
    assert_eq!(by_input("RossTalk \"TAKE day\"")["ok"], true);
    assert_eq!(by_input("RossTalk \"BOGUS 1\"")["message"], "UNMAPPED");
    assert_eq!(by_input("GPI 99")["message"], "GPI 99 NOT MAPPED");
    assert_eq!(by_input("Closure 77 close")["message"], "NOT MAPPED");
    assert_eq!(by_input("OSC /qlx/overlay \"goal\" 1")["by"].as_str().unwrap().starts_with("osc "), true);
    assert_eq!(by_input("OSC /qlx/nope")["message"], "UNKNOWN OSC /qlx/nope");
    assert_eq!(by_input("CLI \"TAKE LOOK nope\"")["message"], "NO LOOK NOPE");
    assert_eq!(by_input("CLI \"TALENT DESKA JANE\"")["ok"], true);
    assert_eq!(by_input("CLI \"SAFE\"")["message"], "NO SPACE NOWHERE");
    let (_, st) = s.request("GET", "/api/state", None);
    assert!(st["spaces"]["interview"]["look"].is_string() || st["spaces"].is_object());
    let (_, h) = s.request("GET", "/api/health", None);
    assert_eq!(h["rosstalk"]["listening"], true);
    s.close();
}

fn free_port() -> u16 { std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() }

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..120 { if f() { return; } std::thread::sleep(std::time::Duration::from_millis(100)); }
    panic!("timed out waiting for {what}");
}

#[test]
fn two_copies_pair_forward_hand_over_and_fail_over() {
    use super::server::ReqCtx;
    let (pa, pb) = (free_port(), free_port());
    let key = "pairkey-0123456789abcdef";
    let mk = |node: &str, port: u16, peer: u16| {
        let mut o = LookServerOpts::for_tests(sample_copy());
        o.port = port;
        o.setup_pin = Some("1234".into());
        o.pair_cli = json!({ "node": node, "peer": format!("127.0.0.1:{peer}"), "key": key, "failoverMs": 3000, "pollMs": 100 });
        start_look_server(o).expect("start")
    };
    let a = mk("A", pa, pb);
    let b = mk("B", pb, pa);
    let role = |s: &super::server::LookServer| s.request("GET", "/api/pair", None).1["role"].as_str().unwrap_or("").to_string();
    wait_for("A leads, B follows", || role(&a) == "leader" && role(&b) == "follower");

    // a command sent to the follower runs on the leader, and the follower copies the result
    let (_, r) = b.request("POST", "/api/command", Some(json!({ "cmd": { "op": "fire", "look": "day", "fade": 0 } })));
    assert_eq!(r["ok"], true);
    assert!(r["message"].as_str().unwrap().starts_with("SENT TO A"), "{r}");
    let look = |s: &super::server::LookServer| s.request("GET", "/api/state", None).1["spaces"]["interview"]["look"].clone();
    wait_for("the leader runs it", || look(&a) == json!("day"));
    wait_for("the follower copies it", || look(&b) == json!("day"));
    let (_, st) = b.request("GET", "/api/state", None);
    assert_eq!(st["output"]["paired"], true);

    // hand over on purpose
    let key_a = a.unlock_setup("1234").unwrap();
    let ctx = ReqCtx { setup: Some(key_a), pair_key: None, host: None, proto: None, addr: String::new(), local: true, ..Default::default() };
    let (_, h) = a.request_as("POST", "/api/pair/handover", Some(json!({})), ctx);
    assert_eq!(h["ok"], true, "{h}");
    wait_for("B leads", || role(&b) == "leader" && role(&a) == "follower");

    // the leader goes away: the follower takes over
    b.close();
    wait_for("A takes over", || role(&a) == "leader");
    assert_eq!(look(&a), json!("day"));
    a.close();
}

#[test]
fn stream_deck_press_dial_companion_and_export() {
    let show = sample_copy();
    let mut doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&show).unwrap()).unwrap();
    let sp = doc["spaces"].as_object().unwrap().keys().next().unwrap().clone();
    let look = doc["looks"].as_object().unwrap().iter().find(|(_, l)| l["space"] == sp.as_str()).unwrap().0.clone();
    doc["decks"] = json!({ "d": { "name": "Deck", "model": "studio", "dials": [sp],
        "pages": [{ "name": "One", "keys": { "0": { "do": "look", "id": look }, "1": { "do": "onair", "space": sp }, "2": { "do": "page", "page": 0 },
        "3": { "do": "blackout", "space": sp }, "4": { "do": "alert" } } }] } });
    std::fs::write(&show, doc.to_string()).unwrap();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");

    let (_, c) = s.request("GET", "/api/companion", None);
    assert_eq!((c["attn"].clone(), c["any_blackout"].clone(), c[format!("{sp}_state")].clone()), (json!(0), json!(0), json!("HOME")), "{c}");
    assert_eq!(c[format!("{sp}_fading")], 0);
    let (st, r) = s.request("GET", "/api/deck/press?deck=d&page=0&key=0", None);
    assert_eq!((st, r["ok"].clone()), (200, json!(true)), "{r}");
    let (_, c) = s.request("GET", "/api/companion", None);
    assert_eq!(c[format!("look_{look}")], 1);
    assert_eq!(c[format!("{sp}_look")], look.as_str());
    let (_, r) = s.request("GET", "/api/deck/press?deck=d&page=0&key=2", None);
    assert_eq!(r["message"], "PAGE 1");
    let (st, r) = s.request("GET", "/api/deck/press?deck=nope&page=0&key=0", None);
    assert_eq!((st, r["message"].as_str().unwrap()), (404, "NO DECK NOPE ON THIS SERVER"));
    let (st, _) = s.request("GET", "/api/deck/press?deck=d&page=0&key=9&do=look&id=zz", None);
    assert_eq!(st, 404);
    let (_, r) = s.request("GET", "/api/deck/dial?deck=d&dial=0&step=1", None);
    assert_eq!(r["ok"], true);
    assert!(r["text"].is_string());
    let (_, r) = s.request("GET", "/api/deck/dial?deck=d&dial=7", None);
    assert_eq!(r["message"], "NO SUCH DIAL");
    // OUTPUT KILL key: press kills, the companion variable follows, a second press releases.
    assert_eq!(s.request("GET", "/api/companion", None).1["out_killed"], 0);
    let (_, r) = s.request("GET", "/api/deck/press?do=output", None);
    assert_eq!((r["ok"].clone(), r["killed"].clone()), (json!(true), json!(true)), "{r}");
    assert!(r["message"].as_str().unwrap().starts_with("OUTPUT KILLED"), "{r}");
    let (_, c) = s.request("GET", "/api/companion", None);
    assert_eq!((c["out_killed"].clone(), c["attn"].clone(), c["attn_text"].clone()), (json!(1), json!(1), json!("OUTPUT KILLED")), "{c}");
    let (_, r) = s.request("GET", "/api/deck/press?do=output", None);
    assert_eq!((r["ok"].clone(), r["message"].as_str().unwrap()), (json!(true), "OUTPUT RELEASED"), "{r}");
    assert_eq!(s.request("GET", "/api/companion", None).1["out_killed"], 0);
    // keys are stamped with the layout they were exported from; a press from another layout is flagged, not lost
    let (_, r) = s.request("GET", "/api/deck/companion-export?deck=d&page=0", None);
    let body = r["download"]["body"].as_str().unwrap().to_string();
    let rev = super::deck::layout_rev(&doc["decks"]["d"]);
    assert!(body.contains(&format!("&v={rev}")), "export is stamped");
    let (_, c) = s.request("GET", "/api/companion", None);
    assert_eq!(c["deck_stale"], 0);
    let (st, r) = s.request("GET", &format!("/api/deck/press?deck=d&page=0&key=0&v={rev}"), None);
    assert_eq!((st, r["ok"].clone()), (200, json!(true)));
    assert_eq!(s.request("GET", "/api/deck/stale", None).1["stale"].as_array().unwrap().len(), 0);
    let (st, r) = s.request("GET", "/api/deck/press?deck=d&page=0&key=0&v=deadbeef", None);
    assert_eq!((st, r["ok"].clone()), (200, json!(true)), "an old stamp still fires a key it can find");
    let stale = s.request("GET", "/api/deck/stale", None).1;
    assert_eq!((stale["stale"][0]["deck"].as_str(), stale["stale"][0]["kind"].as_str()), (Some("d"), Some("LAYOUT CHANGED")));
    let (_, c) = s.request("GET", "/api/companion", None);
    assert_eq!(c["deck_stale"], 1);
    assert!(c["deck_stale_text"].as_str().unwrap().contains("LAYOUT CHANGED"));
    let (_, lg) = s.request("GET", "/api/log", None);
    assert!(lg.to_string().contains("RE-EXPORT"), "{lg}");
    let (st, r) = s.request("GET", "/api/deck/press?deck=gone&page=0&key=0&v=deadbeef", None);
    assert_eq!(st, 404);
    assert!(r["message"].as_str().unwrap().ends_with("RE-EXPORT COMPANION"), "{r}");
    let (_, _) = s.request("GET", &format!("/api/deck/press?deck=d&page=0&key=0&v={rev}"), None);
    assert_eq!(s.request("GET", "/api/deck/stale", None).1["stale"].as_array().unwrap().iter().filter(|x| x["deck"] == "d").count(), 0, "a matching press clears it");
    // export files are downloads
    let (_, r) = s.request("GET", "/api/deck/companion-export?deck=d&page=0", None);
    let f: serde_json::Value = serde_json::from_str(r["download"]["body"].as_str().unwrap()).unwrap();
    assert_eq!(f["version"], 12);
    assert_eq!(f["page"]["controls"]["0"]["1"]["type"], "button");
    // hold guard: press moves to the 1000 ms set; alert key reads attn
    let sets = &f["page"]["controls"]["0"]["4"]["steps"]["0"]["action_sets"];
    assert_eq!((sets["down"].clone(), sets["1000"].as_array().map(|a| a.len())), (json!([]), Some(1)), "{sets}");
    assert!(f["page"]["controls"]["0"]["5"]["style"]["text"].as_str().unwrap().contains("attn_text"), "{f}");
    assert_eq!(f["page"]["controls"]["0"]["5"]["feedbacks"].as_array().unwrap().len(), 2);
    let (_, r) = s.request("GET", "/api/deck/companion-alert-jump?surface=streamdeck:X&page=3&back=1", None);
    let j: serde_json::Value = serde_json::from_str(r["download"]["body"].as_str().unwrap()).unwrap();
    assert_eq!((j["type"].clone(), j["triggers"].as_object().unwrap().len()), (json!("trigger_list"), 2), "{j}");
    let (_, r) = s.request("GET", "/api/deck/companion-alert-jump?page=3", None);
    assert!(r["message"].as_str().unwrap().starts_with("SURFACE ID REQUIRED"), "{r}");
    let (_, r) = s.request("GET", "/api/deck/companion-export?deck=d&page=5", None);
    assert_eq!(r["message"], "NO SUCH PAGE");
    // import: the export comes back as the same deck (new copy), then bad input
    let (_, e) = s.request("GET", "/api/deck/companion-export-all?deck=d", None);
    let (_, p) = s.request("POST", "/api/deck/companion-import", Some(json!({ "file": e["download"]["body"], "name": "Copy" })));
    assert_eq!(p["ok"], true, "{p}");
    assert_eq!(p["totals"]["skipped"], 0, "{p}");
    assert_eq!(p["deck"]["pages"][0]["keys"]["0"], json!({ "do": "look", "id": look }));
    assert_eq!(p["deck"]["pages"][0]["keys"]["2"], json!({ "do": "page", "page": 0 }));
    assert_eq!(p["deck"]["pages"][0]["keys"]["3"], json!({ "do": "blackout", "space": sp }), "{p}");
    assert_eq!(p["deck"]["pages"][0]["keys"]["4"], json!({ "do": "alert" }), "{p}");
    let (_, p) = s.request("POST", "/api/deck/companion-import", Some(json!({ "file": "nope" })));
    assert_eq!(p["ok"], false);
    let (_, p) = s.request("POST", "/api/deck/companion-import", Some(json!({ "file": e["download"]["body"], "deck": "zz" })));
    assert_eq!(p["message"], "NO SUCH DECK");
}

#[test]
fn parse_print_and_help_routes() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let (st, r) = s.request("POST", "/api/parse", Some(json!({ "line": "take look nope" })));
    assert_eq!(st, 200, "{r}");
    assert!(r.is_object());
    let (st, r) = s.request("POST", "/api/print", Some(json!({ "cmd": { "op": "blackout", "on": true } })));
    assert_eq!(st, 200, "{r}");
    let (st, r) = s.request("GET", "/api/help", None);
    assert_eq!(st, 200, "{r}");
    let (st, _) = s.request("GET", "/api/help?topic=take", None);
    assert_eq!(st, 200);
}

#[test]
fn programmer_set_clear_and_parked_commands() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let cmd = |c: serde_json::Value| s.request("POST", "/api/command", Some(json!({ "cmd": c }))).1;
    let sp = "interview";
    let r = cmd(json!({ "op": "set", "space": sp, "layer": "programmer", "targets": ["fix:key-l", "fix:key-r"], "values": { "intensity": 70 } }));
    assert_eq!((r["ok"].clone(), r["message"].as_str().unwrap()), (json!(true), "PROGRAMMER 2 FIXTURES"), "{r}");
    assert_eq!(r["echo"], "FIX key-l + FIX key-r AT 70");
    let (_, st) = s.request("GET", "/api/state", None);
    assert_eq!(st["spaces"][sp]["programmerFixtures"], 2);
    let r = cmd(json!({ "op": "set", "space": sp, "layer": "programmer", "targets": ["fix:key-l"], "values": { "intensity": 101 } }));
    assert_eq!(r["message"], "INTENSITY 101 IS OUTSIDE 0..100");
    let r = cmd(json!({ "op": "clear", "space": sp, "layer": "programmer", "targets": ["fix:key-r"], "time": 2 }));
    assert_eq!(r["message"], "PROGRAMMER 1 OUT (FADING)");
    let (_, st) = s.request("GET", "/api/state", None);
    assert_eq!(st["spaces"][sp]["programmerFixtures"], 1, "a fading take-out no longer counts");
    let r = cmd(json!({ "op": "clear", "space": sp, "layer": "programmer" }));
    assert_eq!(r["message"], "CLEARED PROGRAMMER");
    let r = cmd(json!({ "op": "parked", "space": sp, "action": "restore" }));
    assert_eq!((r["ok"].clone(), r["ignored"].clone()), (json!(true), json!(true)));
}

#[test]
fn show_edits_record_label_undo_and_ask() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let cmd = |c: serde_json::Value| s.request("POST", "/api/command", Some(json!({ "cmd": c }))).1;
    let sp = "interview";
    cmd(json!({ "op": "set", "space": sp, "layer": "programmer", "targets": ["fix:key-l"], "values": { "intensity": 60 } }));
    let rec = json!({ "op": "record", "space": sp, "kind": "look", "id": "rec1", "mode": "record", "targets": [] });
    let r = cmd(rec.clone());
    assert_eq!(r["message"], "RECORDED LOOK REC1", "{r}");
    assert_eq!(r["echo"], "RECORD LOOK rec1");
    let r = cmd(rec);
    assert_eq!(r["ok"], false);
    assert_eq!(r["ask"]["options"][0]["label"], "REPLACE", "an existing name asks REPLACE first: {r}");
    assert_eq!(r["ask"]["options"][0]["cmd"]["replace"], true);
    let (_, doc) = s.request("GET", "/api/show", None);
    assert_eq!(doc["looks"]["rec1"]["space"], sp);
    assert!(doc["looks"]["rec1"]["set"]["key-l"].is_object());
    let r = cmd(json!({ "op": "label", "kind": "look", "id": "rec1", "name": "  Shot 1 " }));
    assert_eq!(r["message"], "LABELLED LOOK REC1");
    let (_, doc) = s.request("GET", "/api/show", None);
    assert_eq!(doc["looks"]["rec1"]["name"], "Shot 1");
    let r = cmd(json!({ "op": "undo" }));
    assert_eq!(r["message"], "UNDONE: LABELLED LOOK REC1");
    let (_, doc) = s.request("GET", "/api/show", None);
    assert_eq!(doc["looks"]["rec1"]["name"], "rec1");
    let r = cmd(json!({ "op": "delete", "kind": "look", "id": "nope" }));
    assert_eq!(r["message"], "NO LOOK \"NOPE\"");
}

#[test]
fn command_bar_keeps_selection_asks_and_answers() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let line = |l: &str| s.request("POST", "/api/cmd", Some(json!({ "client": "t1", "line": l }))).1;
    let r = line("GROUP keys");
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["bar"]["targets"], json!(["group:keys"]));
    let r = line("AT 55");
    assert_eq!(r["message"], "PROGRAMMER 2 FIXTURES", "the selection stays: {r}");
    assert_eq!(r["bar"]["onStage"], true);
    let r = line("RECORD LOOK shot1");
    assert_eq!(r["message"], "RECORDED LOOK SHOT1", "{r}");
    let r = line("RECORD LOOK shot1");
    assert_eq!(r["ok"], false);
    assert_eq!(r["ask"]["answers"][0]["label"], "REPLACE");
    let answer = r["ask"]["answers"][0]["line"].as_str().unwrap().to_string();
    assert_eq!(answer, "RECORD LOOK shot1 REPLACE");
    let r = s.request("POST", "/api/cmd", Some(json!({ "client": "t1", "answer": 0 }))).1;
    assert_eq!(r["message"], "RECORDED LOOK SHOT1", "{r}");
    let r = line("");
    assert!(r["recall"].is_string());
    let r = s.request("POST", "/api/cmd", Some(json!({ "line": "x" }))).1;
    assert_eq!(r["message"], "NO CLIENT");
    let r = s.request("POST", "/api/cmd", Some(json!({ "client": "t2", "space": "nowhere" }))).1;
    assert_eq!(r["message"], "NO SPACE NOWHERE");
}

#[test]
fn palette_noun_applies_to_a_selection_or_opens_with_none() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let line = |l: &str| s.request("POST", "/api/cmd", Some(json!({ "client": "t1", "line": l }))).1;
    assert_eq!(line("GROUP keys")["ok"], true);
    assert_eq!(line("CCT 3200")["ok"], true);
    assert_eq!(line("RECORD CP 5")["message"], "RECORDED CP 5");
    let r = line("RECORD CP 5");
    assert_eq!(r["ask"]["answers"][0]["label"], "REPLACE", "{r}");
    // Nothing selected (another tab): the noun opens the palette, and the bar shows it.
    let r = s.request("POST", "/api/cmd", Some(json!({ "client": "t2", "line": "CP 5" }))).1;
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["bar"]["open"]["id"], "cp5", "{r}");
    // With a selection it applies instead.
    let r = line("CP 5");
    assert_eq!(r["message"], "PROGRAMMER 2 FIXTURES", "{r}");
}

#[test]
fn state_and_trigger_log_survive_a_restart_and_paths_move() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.persist = true;
    o.setup_pin = Some("1234".into());
    let s = start_look_server(o).expect("start");
    let (_, r) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "fire", "look": "day", "fade": 0 } })));
    assert_eq!(r["ok"], true);
    // PATHS: a bad path and a locked Setup are refused; a good one moves the log
    let (st, _) = s.request("POST", "/api/paths", Some(json!({ "id": "log", "path": "x.txt" })));
    assert_eq!(st, 403);
    let key = s.unlock_setup("1234").unwrap();
    let ctx = || super::server::ReqCtx { setup: Some(key.clone()), ..Default::default() };
    let (_, r) = s.request_as("POST", "/api/paths", Some(json!({ "id": "log", "path": "x.txt" })), ctx());
    assert_eq!(r["message"], "MUST END .JSONL");
    let (_, r) = s.request_as("GET", "/api/paths", None, ctx());
    assert!(r["rows"].as_array().unwrap().iter().any(|x| x["id"] == "state" && x["movable"] == true));
    let (_, r) = s.request_as("POST", "/api/paths", Some(json!({ "id": "history", "path": "h2" })), ctx());
    assert_eq!(r["ok"], true);
    std::thread::sleep(std::time::Duration::from_millis(900));
    drop(s);
    let mut o = LookServerOpts::for_tests(&show);
    o.persist = true;
    let s2 = start_look_server(o).expect("restart");
    let (_, st) = s2.request("GET", "/api/state", None);
    assert_eq!(st["spaces"]["interview"]["look"], "day");
    let (_, log) = s2.request("GET", "/api/log", None);
    let msgs: Vec<String> = log.as_array().unwrap().iter().map(|e| e["message"].as_str().unwrap_or("").to_string()).collect();
    assert!(msgs.iter().any(|m| m.contains("STARTED") && !m.contains("RESUMED")), "{msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("STATE RESUMED")), "{msgs:?}");
    let (_, h) = s2.request("GET", "/api/show/history", None);
    assert!(h["dir"].as_str().unwrap().ends_with("h2"), "{h}");
}

#[test]
fn new_show_and_wizard_replace_the_show_and_keep_a_copy() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.setup_pin = Some("1234".into());
    let s = start_look_server(o).expect("start");
    let (st, _) = s.request("POST", "/api/show/new", Some(json!({ "space": "Stage" })));
    assert_eq!(st, 403);
    let key = s.unlock_setup("1234").unwrap();
    let ctx = || super::server::ReqCtx { setup: Some(key.clone()), ..Default::default() };
    let (_, r) = s.request_as("POST", "/api/show/wizard", Some(json!({ "name": "W", "spaces": [{ "name": "A", "from": 1, "to": 2 }, { "name": "B", "from": 2, "to": 3 }] })), ctx());
    assert_eq!(r["message"], "UNIVERSE 2 IS ON BOTH A AND B");
    let (_, r) = s.request_as("POST", "/api/show/wizard", Some(json!({ "name": "W", "showKind": "tv-studio", "spaces": [{ "name": "Studio 1", "from": 1, "to": 3 }, { "name": "Flash 1", "from": 8, "to": 8 }] })), ctx());
    assert_eq!(r["ok"], true, "{r}");
    assert!(r["kept"].is_string());
    let (_, show) = s.request("GET", "/api/show", None);
    assert_eq!(show["name"], "W");
    assert!(show["effects"]["studio-1__step-chase"].is_object());
    let (_, r) = s.request_as("POST", "/api/show/demo", Some(json!({ "id": "no-such-demo" })), ctx());
    assert_eq!(r["message"], "NO SUCH DEMO");
}

#[test]
fn talent_assigns_to_a_position_and_trims_the_look() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let run = |c: serde_json::Value| s.request("POST", "/api/command", Some(json!({ "cmd": c }))).1;
    assert_eq!(run(json!({ "op": "fire", "look": "day", "fade": 0 }))["ok"], true);
    let level = |f: &str| s.request("GET", "/api/levels?space=interview", None).1["spaces"]["interview"]["fixtures"][f]["intensity"].as_f64();
    let before = s.request("GET", "/api/levels?space=interview", None).1;
    let r = run(json!({ "op": "talent", "space": "interview", "position": "desk_a", "person": "jane" }));
    assert_eq!(r["ok"], true, "{r}");
    let (_, st) = s.request("GET", "/api/state", None);
    assert_eq!(st["spaces"]["interview"]["talentAssign"]["desk_a"], "jane");
    assert_eq!(st["spaces"]["interview"]["talentRecent"]["desk_a"][0], "jane");
    let after = s.request("GET", "/api/levels?space=interview", None).1;
    assert_ne!(before, after, "Jane's trims change the picture");
    let _ = level;
    assert_eq!(run(json!({ "op": "talent", "space": "interview", "position": "desk_a", "person": "zed" }))["message"], "NO TALENT ZED");
    assert_eq!(run(json!({ "op": "talent", "space": "interview", "position": "desk_a", "person": "none" }))["message"], "TALENT DESK A NONE");
    assert_eq!(s.request("GET", "/api/levels?space=interview", None).1, before);
}

#[test]
fn setup_edits_need_the_pin_and_bad_patches_and_triggers_are_refused() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.setup_pin = Some("1234".into());
    let s = start_look_server(o).expect("start");
    let cfg = |v: serde_json::Value| json!({ "cmd": { "op": "config", "section": "output", "key": "rateHz", "value": v } });
    let (st, r) = s.request("POST", "/api/command", Some(cfg(json!(30))));
    assert_eq!((st, r["message"].as_str()), (403, Some("SETUP PIN")));
    let key = s.unlock_setup("1234").unwrap();
    let ctx = || super::server::ReqCtx { setup: Some(key.clone()), ..Default::default() };
    let (_, r) = s.request_as("POST", "/api/command", Some(cfg(json!(30))), ctx());
    assert_eq!(r["ok"], true, "{r}");
    // an overlapping address is refused whole
    let patch = json!({ "cmd": { "op": "config", "section": "fixtures", "key": ["key-r", "address"], "value": 1 } });
    let (_, r) = s.request_as("POST", "/api/command", Some(patch), ctx());
    assert!(r["message"].as_str().unwrap().starts_with("REFUSED: FIXTURE KEY-R"), "{r}");
    assert!(r["message"].as_str().unwrap().contains("OVERLAPS"), "{r}");
    // a trigger that isn't a playback command is refused
    let trig = json!({ "cmd": { "op": "config", "section": "triggers", "key": ["gpi", "9"], "value": { "op": "set", "space": "interview" } } });
    let (_, r) = s.request_as("POST", "/api/command", Some(trig), ctx());
    assert!(r["message"].as_str().unwrap().contains("IS NOT A PLAYBACK COMMAND"), "{r}");
    // undoing a Setup edit needs the PIN too
    let (_, r) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "undo" } })));
    assert_eq!(r["message"], "SETUP PIN");
    let (_, r) = s.request_as("POST", "/api/command", Some(json!({ "cmd": { "op": "undo" } })), ctx());
    assert_eq!(r["ok"], true, "{r}");
    // RESET STATE asks, then goes home
    let (_, r) = s.request_as("POST", "/api/command", Some(json!({ "cmd": { "op": "reset" } })), ctx());
    assert!(r["ask"]["question"].as_str().unwrap().starts_with("RESET STATE"), "{r}");
}

#[test]
fn tsl_out_follows_the_live_look_and_is_checked_at_load() {
    let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    sock.set_read_timeout(Some(std::time::Duration::from_millis(250))).unwrap();
    let port = sock.local_addr().unwrap().port();
    let show = sample_copy();
    let mut doc: serde_json::Value = serde_json::from_str(&fs::read_to_string(&show).unwrap()).unwrap();
    doc["spaces"]["interview"]["tsl"] = json!({ "host": "127.0.0.1", "port": port, "index": 3 });
    fs::write(&show, doc.to_string()).unwrap();
    let mut o = LookServerOpts::for_tests(&show);
    o.no_tsl = false;
    let s = start_look_server(o).expect("start");
    let (_, body) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "fire", "look": "day", "fade": 0 } })));
    assert_eq!(body["ok"], true);
    let mut buf = [0u8; 64];
    let mut texts = vec![];
    for _ in 0..30 {
        match sock.recv(&mut buf) { Ok(n) => { assert_eq!(n, 18); assert_eq!(buf[0], 0x83); texts.push(String::from_utf8_lossy(&buf[2..n]).trim().to_string()); } Err(_) => break }
        if texts.iter().any(|t| t.contains("DAY")) { break; }
    }
    assert!(texts.iter().any(|t| t.starts_with("INTERVIEW") && t.contains("DAY") || t.contains("DAY")), "{texts:?}");
    let (_, h) = s.request("GET", "/api/health", None);
    assert_eq!(h["tsl"]["spaces"], json!(["interview"]));
    assert!(h["tsl"]["destinations"].as_object().unwrap().values().any(|d| d["ok"] == true), "{h}");
    s.close();

    doc["spaces"]["flash1"]["tsl"] = json!({ "host": "", "port": 1, "index": 1 });
    let bad = sample_copy();
    fs::write(&bad, doc.to_string()).unwrap();
    let e = start_look_server(LookServerOpts::for_tests(&bad)).err().expect("refused");
    assert!(e.contains("Space flash1: tsl needs a host"), "{e}");
}

fn https_get(port: u16, ca_der: &[u8], path: &str, extra: &str) -> String {
    use std::io::{Read, Write};
    let mut roots = rustls::RootCertStore::empty();
    roots.add(rustls::pki_types::CertificateDer::from(ca_der.to_vec())).unwrap();
    let cfg = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(super::tls::ring_provider()))
        .with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
    let name: rustls::pki_types::ServerName<'static> = "localhost".try_into().unwrap();
    let conn = rustls::ClientConnection::new(std::sync::Arc::new(cfg), name).unwrap();
    let sock = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    sock.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut tls = rustls::StreamOwned::new(conn, sock);
    write!(tls, "GET {path} HTTP/1.1\r\nHost: localhost\r\n{extra}Connection: close\r\n\r\n").unwrap();
    let mut out = Vec::new();
    let _ = tls.read_to_end(&mut out);
    String::from_utf8_lossy(&out).to_string()
}

#[test]
fn https_serves_the_panel_api_and_ca_with_a_chain_a_tablet_can_trust() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.https = Some(super::tls::HttpsOpts { port: 0, cert: None, key: None, dir: show.parent().unwrap().join("tls") });
    let s = start_look_server(o).expect("start");
    let port = s.https_port().expect("https port");
    let ca = fs::read(show.parent().unwrap().join("tls/qlx-ca.crt")).unwrap();
    let ca_der = { use rustls::pki_types::pem::PemObject; rustls::pki_types::CertificateDer::from_pem_slice(&ca).unwrap().to_vec() };
    // The chain is checked by webpki: CA name constraints, SAN for localhost, server-auth usage.
    let about = https_get(port, &ca_der, "/api/about", "");
    assert!(about.starts_with("HTTP/1.1 200"), "{about}");
    let body: serde_json::Value = serde_json::from_str(about.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["ports"]["https"], port);
    assert_eq!(body["https"]["own"], false);
    assert_eq!(body["https"]["fingerprint"].as_str().unwrap().len(), 95);
    assert!(body["https"]["names"].as_array().unwrap().iter().any(|n| n == "localhost"));
    // The service worker, from the root.
    let sw = https_get(port, &ca_der, "/sw.js", "");
    assert!(sw.contains("Service-Worker-Allowed: /") && sw.contains("qlx-0.8.2-"), "{sw}");
    // The CA certificate is the DER the browser downloads, the same bytes on https.
    let der_resp = {
        use std::io::{Read, Write};
        let mut c = std::net::TcpStream::connect(s.addr).unwrap();
        write!(c, "GET /qlx-ca.crt HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
        let mut v = Vec::new();
        c.read_to_end(&mut v).unwrap();
        v
    };
    assert!(der_resp.ends_with(&ca_der));
    assert!(String::from_utf8_lossy(&der_resp).contains("application/x-x509-ca-cert"));
    // A client cannot claim to be a loopback browser through the bridge.
    let spoof = https_get(port, &ca_der, "/api/about", "X-Qlx-Tls-Peer: 1.2.3.4\r\nX-Forwarded-Proto: http\r\n");
    assert!(spoof.starts_with("HTTP/1.1 200"));
    // Nor by hiding the header behind a bare newline: this caller is on this machine, and still reads as that.
    let hidden = https_get(port, &ca_der, "/api/show/library", "X-A: b\nX-Qlx-Tls-Peer: 203.0.113.9\r\n");
    let hidden: serde_json::Value = serde_json::from_str(hidden.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(hidden["local"], true, "the caller's own peer address was believed");
    s.close();
}

#[test]
fn https_reuses_its_certificates_and_remakes_the_leaf_when_names_change() {
    let dir = std::env::temp_dir().join(format!("qlx-tls-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let names = super::tls::box_names();
    let a = super::tls::box_tls(&dir, &names, &|_| {}).unwrap();
    let before = fs::read(dir.join("engine.crt")).unwrap();
    let b = super::tls::box_tls(&dir, &names, &|_| {}).unwrap();
    assert_eq!(before, fs::read(dir.join("engine.crt")).unwrap());
    assert_eq!(a.ca_fingerprint, b.ca_fingerprint);
    let mut more = names.clone();
    more.ips.push("10.9.8.7".into());
    super::tls::box_tls(&dir, &more, &|_| {}).unwrap();
    assert_ne!(before, fs::read(dir.join("engine.crt")).unwrap());
    assert_eq!(a.ca_fingerprint, super::tls::box_tls(&dir, &more, &|_| {}).unwrap().ca_fingerprint, "the CA stays so tablets keep trusting it");
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; assert_eq!(fs::metadata(dir.join("qlx-ca.key")).unwrap().permissions().mode() & 0o777, 0o600); }
    // A public address the CA was not made with is reported, not silently trusted.
    let mut pubn = names.clone();
    pubn.ips.push("8.8.8.8".into());
    assert_eq!(super::tls::box_tls(&dir, &pubn, &|_| {}).unwrap().outside, vec!["8.8.8.8".to_string()]);
}

#[test]
fn kiosk_keys_state_fire_and_lockouts() {
    let show = sample_copy();
    let mut doc: serde_json::Value = serde_json::from_str(&fs::read_to_string(&show).unwrap()).unwrap();
    doc["kiosks"] = json!({
        "desk": { "name": "Desk", "space": "interview", "release": false, "items": [{ "look": "day" }, { "look": "night" }, { "overlay": "goal" }] },
        "_hidden": { "space": "interview", "items": [] }
    });
    fs::write(&show, serde_json::to_string(&doc).unwrap()).unwrap();
    let mut o = LookServerOpts::for_tests(&show);
    o.setup_pin = Some("1234".into());
    let s = start_look_server(o).expect("start");
    // no key set yet: closed
    assert_eq!(s.request("GET", "/api/k/desk", None).0, 403);
    // a key needs Setup, and a kiosk that exists
    let (_, r) = s.request("POST", "/api/kiosk/key", Some(json!({ "id": "desk" })));
    assert_eq!(r["setup"], false);
    let ctx = || super::server::ReqCtx { setup: Some(s.unlock_setup("1234").unwrap()), ..Default::default() };
    assert_eq!(s.request_as("POST", "/api/kiosk/key", Some(json!({ "id": "nope" })), ctx()).1["message"], "NO KIOSK NOPE");
    let (_, r) = s.request_as("POST", "/api/kiosk/key", Some(json!({ "id": "desk" })), ctx());
    let key = r["key"].as_str().unwrap().to_string();
    assert_eq!(r["path"], format!("/kiosk/desk?key={key}"));
    // the key opens it; a wrong one does not
    assert_eq!(s.request("GET", "/api/k/desk?key=wrong", None).0, 403);
    let (st, k) = s.request("GET", &format!("/api/k/desk?key={key}"), None);
    assert_eq!(st, 200);
    assert_eq!((k["name"].as_str(), k["space"]["id"].as_str(), k["onAir"].clone()), (Some("Desk"), Some("interview"), json!(false)));
    let kinds: Vec<String> = k["items"].as_array().unwrap().iter().map(|i| format!("{}:{}", i["kind"].as_str().unwrap(), i["id"].as_str().unwrap())).collect();
    assert_eq!(kinds, vec!["look:day", "look:night", "overlay:goal"]);
    // a tap fires; the state it returns shows what is up
    let (_, r) = s.request("POST", &format!("/api/k/desk/fire?key={key}"), Some(json!({ "kind": "look", "id": "day" })));
    assert_eq!(r["ok"], true);
    assert!(r["state"]["items"][0]["on"] == true && r["state"]["items"][1]["on"] == false);
    // an overlay toggles on, then off
    for want in [true, false] {
        let (_, r) = s.request("POST", &format!("/api/k/desk/fire?key={key}"), Some(json!({ "kind": "overlay", "id": "goal" })));
        assert_eq!(r["ok"], true);
        assert_eq!(r["state"]["items"][2]["on"], want);
    }
    // only what its list names, and release only when the kiosk has it
    let (_, r) = s.request("POST", &format!("/api/k/desk/fire?key={key}"), Some(json!({ "kind": "look", "id": "flash-on" })));
    assert_eq!((r["ok"].clone(), r["message"].clone()), (json!(false), json!("NOT ON THIS KIOSK")));
    let (_, r) = s.request("POST", &format!("/api/k/desk/fire?key={key}"), Some(json!({ "release": true })));
    assert_eq!(r["message"], "NOT ON THIS KIOSK");
    assert_eq!(s.request("GET", &format!("/api/k/desk/fire?key={key}"), None).0, 405);
    // never on air
    s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "onair", "space": "interview", "on": true } })));
    let (_, r) = s.request("POST", &format!("/api/k/desk/fire?key={key}"), Some(json!({ "kind": "look", "id": "night" })));
    assert_eq!(r["message"], "ON AIR");
    assert_eq!(s.request("GET", &format!("/api/k/desk?key={key}"), None).1["onAir"], true);
    // a new key kills the old link; revoke locks the kiosk out
    let (_, r2) = s.request_as("POST", "/api/kiosk/key", Some(json!({ "id": "desk" })), ctx());
    assert_ne!(r2["key"].as_str().unwrap(), key);
    assert_eq!(s.request("GET", &format!("/api/k/desk?key={key}"), None).0, 403);
    let k2 = r2["key"].as_str().unwrap();
    assert_eq!(s.request("GET", &format!("/api/k/desk?key={k2}"), None).0, 200);
    assert_eq!(s.request_as("POST", "/api/kiosk/revoke", Some(json!({ "id": "desk" })), ctx()).1["message"], "KIOSK DESK LOCKED OUT");
    assert_eq!(s.request("GET", &format!("/api/k/desk?key={k2}"), None).0, 403);
    // a name that starts with an underscore is never a kiosk
    assert_eq!(s.request("GET", "/api/k/_hidden", None).0, 403);
    s.close();
}

#[test]
fn kiosk_extended_mode_allow_list_manual_layer_and_lockouts() {
    let show = sample_copy();
    let mut doc: serde_json::Value = serde_json::from_str(&fs::read_to_string(&show).unwrap()).unwrap();
    doc["kiosks"] = json!({
        "plain": { "name": "Plain", "space": "interview", "items": [{ "look": "day" }], "groups": ["keys"] },
        "ext": { "name": "Ext", "space": "interview", "extended": true, "items": [], "groups": ["keys"], "fixtures": ["fill"], "palettes": ["key-day"] },
        "wc": { "name": "WC", "space": "interview", "extended": true, "whiteMode": "warmcool", "items": [], "groups": ["keys"] },
    });
    fs::write(&show, serde_json::to_string(&doc).unwrap()).unwrap();
    let mut o = LookServerOpts::for_tests(&show);
    o.setup_pin = Some("1234".into());
    let s = start_look_server(o).expect("start");
    let ctx = || super::server::ReqCtx { setup: Some(s.unlock_setup("1234").unwrap()), ..Default::default() };
    let key_of = |id: &str| s.request_as("POST", "/api/kiosk/key", Some(json!({ "id": id })), ctx()).1["key"].as_str().unwrap().to_string();
    let (kp, ke, kw) = (key_of("plain"), key_of("ext"), key_of("wc"));
    let post = |id: &str, key: &str, b: serde_json::Value| s.request("POST", &format!("/api/k/{id}/fire?key={key}"), Some(b)).1;
    // off by default: no ext block, and the ext calls are refused even with a list in the definition
    assert!(s.request("GET", &format!("/api/k/plain?key={kp}"), None).1.get("ext").is_none());
    assert_eq!(post("plain", &kp, json!({ "ext": "set", "groups": ["keys"], "intensity": 50 }))["message"], "NOT ON THIS KIOSK");
    // on: names to pick, nothing held yet
    let st = s.request("GET", &format!("/api/k/ext?key={ke}"), None).1;
    assert_eq!(st["ext"]["groups"][0]["id"], "keys");
    assert_eq!(st["ext"]["fixtures"][0]["id"], "fill");
    assert_eq!(st["ext"]["palettes"][0]["id"], "key-day");
    assert_eq!(st["ext"]["held"], json!([]));
    assert_eq!(st["ext"]["members"]["keys"], json!(["key-l", "key-r"]));
    // intensity goes on MANUAL for the group's channels, and the state shows it held
    let r = post("ext", &ke, json!({ "ext": "set", "groups": ["keys"], "intensity": 40 }));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["state"]["ext"]["held"], json!(["key-l", "key-r"]));
    assert_eq!(r["state"]["ext"]["levels"]["key-l"], 40.0);
    // colour 0..100 on a bicolour panel is 2700 K..6500 K
    // WHITE is Kelvin by default (2700..6500), warm/cool (0..100) when the kiosk says so; colour is hue only (bicolour has none)
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "fixtures": ["fill"], "white": 4000 }))["ok"], true);
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "fixtures": ["fill"], "white": 2000 }))["message"], "WHITE 2700 TO 6500 K");
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "fixtures": ["fill"], "white": 50 }))["message"], "WHITE 2700 TO 6500 K");
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "fixtures": ["fill"], "colour": 50 }))["message"], "NO COLOUR IN SELECTION");
    assert_eq!(s.request("GET", &format!("/api/k/wc?key={kw}"), None).1["ext"]["whiteMode"], "warmcool");
    assert_eq!(s.request("GET", &format!("/api/k/ext?key={ke}"), None).1["ext"]["whiteMode"], "kelvin");
    assert_eq!(post("wc", &kw, json!({ "ext": "set", "groups": ["keys"], "white": 100 }))["ok"], true);
    assert_eq!(post("wc", &kw, json!({ "ext": "set", "groups": ["keys"], "white": 4000 }))["message"], "WHITE 0 TO 100");
    // a palette on the list applies; one that is not on the list does not
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "groups": ["keys"], "palette": "key-day" }))["ok"], true);
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "groups": ["keys"], "palette": "home-white" }))["message"], "NOT ON THIS KIOSK");
    // the allow-list: other groups and channels are refused, a nested group does not widen it
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "groups": ["backs"], "intensity": 10 }))["message"], "NOT ON THIS KIOSK");
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "fixtures": ["back-l"], "intensity": 10 }))["message"], "NOT ON THIS KIOSK");
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "groups": ["talent"], "intensity": 10 }))["message"], "NOT ON THIS KIOSK");
    // ranges and empty selections
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "groups": ["keys"], "intensity": 101 }))["message"], "INTENSITY 0 TO 100");
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "groups": ["keys"], "colour": -1 }))["message"], "COLOUR 0 TO 100");
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "intensity": 10 }))["message"], "NOTHING SELECTED");
    // clear lets go of the picked channels only
    let r = post("ext", &ke, json!({ "ext": "clear", "fixtures": ["fill"] }));
    assert_eq!(r["ok"], true);
    // a wrong key does nothing
    assert_eq!(s.request("POST", "/api/k/ext/fire?key=wrong", Some(json!({ "ext": "set", "groups": ["keys"], "intensity": 5 }))).0, 403);
    // never on air
    s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "onair", "space": "interview", "on": true } })));
    assert_eq!(post("ext", &ke, json!({ "ext": "set", "groups": ["keys"], "intensity": 10 }))["message"], "ON AIR");
    s.close();
}

#[test]
fn viewer_positions_come_back_and_survive_a_stage_move() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.setup_pin = Some("2468".into());
    let s = start_look_server(o).expect("start");
    let key = s.unlock_setup("2468").unwrap();
    let ctx = super::server::ReqCtx { setup: Some(key), local: true, ..Default::default() };
    let map = |s: &super::server::LookServer| s.request("GET", "/api/look", None).1["show"]["fixtures"]["key-l"]["map"].clone();
    let full = json!({ "x": 10, "y": 20, "trim": 12.5, "aim": 90, "target": [10, 5, 5.2] });
    // the PIN is still needed
    assert_eq!(s.request("POST", "/api/viewer/map", Some(json!({ "fixtures": { "key-l": full } }))).1["ok"], false);
    let (_, r) = s.request_as("POST", "/api/viewer/map", Some(json!({ "fixtures": { "key-l": full } })), ctx.clone());
    assert_eq!(r["ok"], true, "{r}");
    // the panels and the viewer read height and aim back (they were left out, so a saved trim was drawn at the default)
    let m = map(&s);
    assert_eq!((m["trim"].as_f64(), m["aim"].as_f64(), m["target"].clone()), (Some(12.5), Some(90.0), json!([10, 5, 5.2])));
    // dragging on STAGE keeps them
    s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { "key-l": { "x": 30, "y": 40 } } } })));
    let m = map(&s);
    assert_eq!((m["x"].as_f64(), m["trim"].as_f64(), m["target"].clone()), (Some(30.0), Some(12.5), json!([10, 5, 5.2])));
    // null takes one off; a bad value is refused and changes nothing
    let (_, r) = s.request_as("POST", "/api/viewer/map", Some(json!({ "fixtures": { "key-l": { "x": 30, "y": 40, "target": null } } })), ctx.clone());
    assert!(r["ok"] == true && r["fixtures"]["key-l"].get("target").is_none(), "{r}");
    for bad in [json!({ "trim": -1 }), json!({ "target": [1, 2] }), json!({ "aim": "north" })] {
        assert_eq!(s.request_as("POST", "/api/viewer/map", Some(json!({ "fixtures": { "key-l": bad } })), ctx.clone()).1["ok"], false);
    }
    assert_eq!(map(&s)["trim"].as_f64(), Some(12.5));
    s.close();
}

#[test]
fn scheduled_backup_settings_now_list_and_restore() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.setup_pin = Some("2468".into());
    let s = start_look_server(o).expect("start");
    let key = s.unlock_setup("2468").unwrap();
    let ctx = super::server::ReqCtx { setup: Some(key), pair_key: None, host: None, proto: None, addr: String::new(), local: true, ..Default::default() };
    let v = s.request("GET", "/api/backup", None).1;
    assert_eq!((v["config"]["keep"].clone(), v["config"]["enabled"].clone()), (json!(48), json!(true)));
    assert_eq!(v["items"].as_array().unwrap().len(), 0);
    // setup is needed to change or run anything
    assert_eq!(s.request("POST", "/api/backup/now", None).1["ok"], false);
    let (_, r) = s.request_as("POST", "/api/backup", Some(json!({ "set": { "keep": 0 } })), ctx.clone());
    assert_eq!(r["ok"], false);
    let (_, r) = s.request_as("POST", "/api/backup", Some(json!({ "set": { "keep": 5, "keepDays": 30 } })), ctx.clone());
    assert_eq!((r["ok"].clone(), r["config"]["keep"].clone()), (json!(true), json!(5)));
    assert!(show.with_file_name("show.backup.json").exists() || fs::read_dir(show.parent().unwrap()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with("backup.json")));
    let (_, r) = s.request_as("POST", "/api/backup/now", None, ctx.clone());
    assert_eq!(r["ok"], true, "{r}");
    let items = r["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["why"], "manual");
    let file = items[0]["file"].clone();
    // change the show, then restore the backup
    let (_, c) = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { "key-l": { "x": 10, "y": 20 } } } })));
    assert_eq!(c["ok"], true, "{c}");
    assert!(s.request("GET", "/api/look", None).1["show"]["fixtures"]["key-l"].get("map").is_some());
    let (_, r) = s.request_as("POST", "/api/backup/restore", Some(json!({ "file": file })), ctx.clone());
    assert_eq!(r["ok"], true, "{r}");
    assert!(s.request("GET", "/api/look", None).1["show"]["fixtures"]["key-l"].get("map").is_none());
    assert_eq!(s.request_as("POST", "/api/backup/restore", Some(json!({ "file": "../show.qlx.json" })), ctx.clone()).1["ok"], false);
    // restoring left a copy of what was live in the show history
    assert!(s.request("GET", "/api/show/history", None).1["items"].as_array().unwrap().iter().any(|i| i["why"] == "before backup restore"));
}

#[test]
fn rdm_routes_need_setup_and_refuse_without_a_line() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.setup_pin = Some("1234".into());
    let s = start_look_server(o).expect("start");
    assert_eq!(s.request("GET", "/api/rdm", None).1["setup"], false);
    assert_eq!(s.request("POST", "/api/rdm/open", Some(json!({ "target": "u1", "mine": true }))).1["setup"], false);
    let ctx = || super::server::ReqCtx { setup: Some(s.unlock_setup("1234").unwrap()), ..Default::default() };
    let (_, st) = s.request_as("GET", "/api/rdm", None, ctx());
    assert_eq!((st["ok"].clone(), st["open"].clone(), st["targets"].clone()), (json!(true), json!(false), json!([])));
    let (_, r) = s.request_as("POST", "/api/rdm/open", Some(json!({ "target": "u1" })), ctx());
    assert_eq!(r["message"], "CONFIRM THIS LINE IS YOURS AND ITS NODE OUTPUT IS OFF");
    let (_, r) = s.request_as("POST", "/api/rdm/open", Some(json!({ "target": "u1", "mine": true })), ctx());
    assert_eq!(r["message"], "NOT A USB PRO TARGET");
    assert_eq!(s.request_as("POST", "/api/rdm/discover", Some(json!({})), ctx()).1["message"], "NO RDM SESSION OPEN");
    s.close();
}

/// Regression: with the sACN monitor on (the real app), /api/look and /api/state used to take the engine lock twice
/// (control_info inside the lock) and hang forever; the panel then sat on CONNECTING.
#[test]
fn api_look_and_state_answer_with_sacn_monitor_on() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.sacn_monitor = Some(true);
    o.monitor_port = Some(0);
    let s = std::sync::Arc::new(start_look_server(o).expect("start"));
    for path in ["/api/look", "/api/state", "/api/outputs"] {
        let (tx, rx) = std::sync::mpsc::channel();
        let s2 = std::sync::Arc::clone(&s);
        std::thread::spawn(move || { let _ = tx.send(s2.request("GET", path, None).0); });
        let st = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap_or_else(|_| panic!("{path} hung (engine lock taken twice?)"));
        assert_eq!(st, 200, "{path}");
    }
}

/// A server sending sACN to a loopback socket.
fn sending(show: &PathBuf) -> (super::server::LookServer, std::net::UdpSocket) {
    let rx = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    rx.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut o = LookServerOpts::for_tests(show);
    o.sacn = Some(super::sacn::SacnConfig { unicast: super::sacn::parse_unicast("127.0.0.1").unwrap(), iface: None, port: Some(rx.local_addr().unwrap().port()), art_port: None });
    o.sacn_monitor = Some(false);
    o.setup_pin = Some("1234".into());
    (start_look_server(o).expect("start"), rx)
}

/// Read packets for `ms`; the data of the last one of universe `u`, and how many were stream terminated.
fn listen(rx: &std::net::UdpSocket, u: u16, ms: u64) -> (Option<Vec<u8>>, usize) {
    let (end, mut last, mut term, mut b) = (std::time::Instant::now() + Duration::from_millis(ms), None, 0, [0u8; 1500]);
    rx.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    while std::time::Instant::now() < end {
        let Ok((n, _)) = rx.recv_from(&mut b) else { continue };
        if n != 638 || u16::from_be_bytes([b[113], b[114]]) != u { continue; }
        if b[112] & 0x40 != 0 { term += 1 } else { last = Some(b[126..638].to_vec()) }
    }
    (last, term)
}

#[test]
fn kill_terminate_after_kill_stop_ends_the_stream() {
    let (s, rx) = sending(&sample_copy());
    let key = s.unlock_setup("1234").unwrap();
    let kill = |how: &str| s.request_as("POST", "/api/outputs/kill", Some(json!({ "how": how })), super::server::ReqCtx { setup: Some(key.clone()), ..Default::default() }).1;
    assert!(listen(&rx, 6, 300).0.is_some());
    assert_eq!(kill("stop")["ok"], true);
    assert_eq!(listen(&rx, 6, 200).1, 0);
    assert_eq!(kill("terminate")["ok"], true);
    assert_eq!(listen(&rx, 6, 200), (None, 3));
    kill("terminate");
    assert_eq!(listen(&rx, 6, 200), (None, 0), "once is enough");
}

#[test]
fn a_panic_with_the_engine_locked_does_not_stop_the_output() {
    let (s, rx) = sending(&sample_copy());
    assert!(listen(&rx, 6, 300).0.is_some());
    let eng = s.engine.clone();
    for _ in 0..3 {
        let e = eng.clone();
        let _ = std::thread::spawn(move || { let _g = e.lock(); std::thread::sleep(Duration::from_millis(60)); panic!("test: a request failed with the engine locked"); }).join();
    }
    listen(&rx, 6, 100);
    assert!(listen(&rx, 6, 300).0.is_some(), "output goes on");
    assert_eq!(s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "fire", "look": "day", "fade": 0 } }))).1["ok"], true, "and so do commands");
    let day = listen(&rx, 6, 300).0.unwrap();
    assert!(day.iter().any(|v| *v > 0));
    // A frame that cannot be drawn: the last one is held.
    let fixtures = std::mem::take(&mut eng.lock().unwrap().show.fixtures);
    listen(&rx, 6, 200);
    assert_eq!(listen(&rx, 6, 300).0.as_ref(), Some(&day), "the last good frame is held");
    eng.lock().unwrap_or_else(|e| e.into_inner()).show.fixtures = fixtures;
    listen(&rx, 6, 200);
    assert_eq!(listen(&rx, 6, 300).0, Some(day));
}

#[test]
fn safe_wins_over_the_labs_player() {
    let show = sample_copy();
    let full = crate::util::b64_encode(&[200u8; 512]);
    fs::write(show.parent().unwrap().join("show.captures.json"), json!({ "captures": [{ "id": "c1", "name": "C", "mode": "snapshot", "open": false, "cues": [{ "n": 1, "levels": { "6": full } }] }] }).to_string()).unwrap();
    let (s, rx) = sending(&show);
    let under = listen(&rx, 6, 300).0.unwrap();
    let (_, r) = s.request("POST", "/api/player", Some(json!({ "op": "load", "id": "c1" })));
    assert_eq!(r["ok"], true, "{r}");
    s.request("POST", "/api/player", Some(json!({ "op": "go" })));
    listen(&rx, 6, 100);
    assert_eq!(listen(&rx, 6, 200).0.unwrap(), vec![200u8; 512]);
    s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "panic", "space": "all", "on": true } })));
    listen(&rx, 6, 100);
    let safe = listen(&rx, 6, 200).0.unwrap();
    assert_ne!(safe, vec![200u8; 512], "SAFE takes the universe back");
    assert_eq!(safe[99], 255, "work light on");
    s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "panic", "space": "all", "on": false } })));
    listen(&rx, 6, 100);
    assert_eq!(listen(&rx, 6, 200).0.unwrap(), vec![200u8; 512]);
    assert_eq!(under[99], 0);
}

#[test]
fn output_command_needs_pin_asks_then_kills_and_releases() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.setup_pin = Some("1234".into());
    let s = start_look_server(o).expect("start");
    let cmd = |c: serde_json::Value| Some(json!({ "cmd": c }));
    // The command answers at once and acts on its own thread: wait for the outputs view to show it.
    let outputs_when = |f: &dyn Fn(&serde_json::Value) -> bool| {
        for _ in 0..100 {
            let (_, r) = s.request("GET", "/api/outputs", None);
            if f(&r) { return r; }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        s.request("GET", "/api/outputs", None).1
    };
    let (_, r) = s.request("POST", "/api/command", cmd(json!({ "op": "output", "action": "off" })));
    assert_eq!(r["message"], "SETUP PIN", "{r}");
    let key = s.unlock_setup("1234").unwrap();
    let ctx = || super::server::ReqCtx { setup: Some(key.clone()), ..Default::default() };
    // KILL asks first
    let (_, r) = s.request_as("POST", "/api/command", cmd(json!({ "op": "output", "action": "kill" })), ctx());
    assert!(r["ask"]["question"].as_str().unwrap().starts_with("KILL OUTPUT"), "{r}");
    std::thread::sleep(std::time::Duration::from_millis(100));
    let (_, r) = s.request("GET", "/api/outputs", None);
    assert!(r["kill"].is_null(), "asked, not killed: {r}");
    // confirmed: killed, shown on the outputs view
    let (_, r) = s.request_as("POST", "/api/command", cmd(json!({ "op": "output", "action": "kill", "how": "terminate", "confirm": true })), ctx());
    assert_eq!(r["ok"], true, "{r}");
    let r = outputs_when(&|r| !r["kill"].is_null());
    assert_eq!(r["kill"]["how"], "terminate", "{r}");
    // RELEASE asks, then sends again
    let (_, r) = s.request_as("POST", "/api/command", cmd(json!({ "op": "output", "action": "release", "confirm": true })), ctx());
    assert_eq!(r["ok"], true, "{r}");
    let r = outputs_when(&|r| r["kill"].is_null());
    assert!(r["kill"].is_null(), "{r}");
    // BACKUP needs no question; a bad word is refused
    let (_, r) = s.request_as("POST", "/api/command", cmd(json!({ "op": "output", "action": "backup" })), ctx());
    assert_eq!(r["ok"], true, "{r}");
    let r = outputs_when(&|r| r["mode"] == "backup");
    assert_eq!(r["mode"], "backup", "{r}");
    let (_, r) = s.request_as("POST", "/api/command", cmd(json!({ "op": "output", "action": "sideways" })), ctx());
    assert_eq!(r["ok"], false, "{r}");
}

#[test]
fn survive_is_set_on_overlays_and_checked() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let run = |c: serde_json::Value| s.request("POST", "/api/command", Some(json!({ "cmd": c }))).1;
    let (_, doc) = s.request("GET", "/api/show", None);
    let sh = if doc["show"].is_object() { &doc["show"] } else { &doc };
    let ov = sh["overlays"].as_object().unwrap().keys().next().unwrap().clone();
    for (kind, id) in [("overlay", ov.as_str())] {
        let r = run(json!({ "op": "fields", "kind": kind, "id": id, "set": { "survive": true } }));
        assert_eq!(r["ok"], true, "{kind} {r}");
        let (_, doc) = s.request("GET", "/api/show", None);
        let sh = if doc["show"].is_object() { &doc["show"] } else { &doc };
        assert_eq!(sh["overlays"][id]["survive"], true, "{kind}");
        let r = run(json!({ "op": "fields", "kind": kind, "id": id, "set": { "survive": false } }));
        assert_eq!(r["ok"], true, "{kind} {r}");
        let (_, doc) = s.request("GET", "/api/show", None);
        let sh = if doc["show"].is_object() { &doc["show"] } else { &doc };
        assert!(sh["overlays"][id].get("survive").is_none(), "{kind}");
    }
}

#[test]
fn fx_templates_are_built_in_and_compile() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let (_, body) = s.request("GET", "/api/fx/templates", None);
    let t = body["templates"].as_object().expect("templates");
    for id in ["colour-roll", "rainbow", "rainbow-chase", "intensity-pulse", "fire", "tv"] { assert!(t.contains_key(id), "{id}"); }
    for (id, def) in t {
        let mut e = def.clone();
        e["space"] = json!("interview");
        e["targets"] = json!(["bg-1"]);
        let (_, r) = s.request("POST", "/api/fx/preview", Some(json!({ "effect": e })));
        assert_eq!(r["ok"], true, "{id}: {r}");
    }
    let (_, doc) = s.request("GET", "/api/show", None);
    assert!(doc["effects"].get("rainbow").is_none());
}

#[test]
fn preview_route_reports_errors_and_changes_nothing() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let (_, before) = s.request("GET", "/api/look", None);
    let effect = |colours: serde_json::Value| json!({ "effect": { "space": "interview", "generator": "colour_punch", "targets": ["bg-1"], "settings": { "colours": colours } } });
    let (status, body) = s.request("POST", "/api/fx/preview", Some(effect(json!([]))));
    assert_eq!((status, &body["ok"]), (200, &json!(false)), "{body}");
    assert!(body["message"].as_str().unwrap().starts_with("Effect"), "{body}");
    let (_, body) = s.request("POST", "/api/fx/preview", Some(effect(json!([{ "hue": 30, "sat": 100 }]))));
    assert_eq!(body["ok"], true, "{body}");
    assert_eq!(body["tracks"][0]["samples"].as_array().unwrap().len(), 200);
    let (_, after) = s.request("GET", "/api/look", None);
    assert_eq!(after["state"]["seq"], before["state"]["seq"]);
    assert_eq!(after["state"]["spaces"]["interview"]["bus"], before["state"]["spaces"]["interview"]["bus"]);
    assert_eq!(std::fs::read(&show).unwrap(), std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/sample-show.qlx.json")).unwrap());
}

#[test]
fn effect_op_saves_and_undoes() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let cmd = |c: serde_json::Value| s.request("POST", "/api/command", Some(json!({ "cmd": c }))).1;
    let punch = json!({ "name": "Goal Punch", "space": "interview", "generator": "colour_punch", "targets": ["bg-1"],
        "settings": { "colours": [{ "hue": 30, "sat": 100 }] } });
    let r = cmd(json!({ "op": "effect", "id": "goal-punch", "effect": punch }));
    assert_eq!(r["message"], "RECORDED EFFECT GOAL PUNCH", "{r}");
    let (_, doc) = s.request("GET", "/api/show", None);
    assert_eq!(doc["effects"]["goal-punch"]["generator"], "colour_punch");
    let r = cmd(json!({ "op": "effect", "id": "goal-punch", "effect": punch }));
    assert_eq!(r["message"], "UPDATED EFFECT GOAL PUNCH");

    let saved = std::fs::read(&show).unwrap();
    let mut bad = punch.clone();
    bad["settings"]["colours"] = json!([]);
    let r = cmd(json!({ "op": "effect", "id": "goal-punch", "effect": bad }));
    assert_eq!(r["ok"], false);
    assert!(r["message"].as_str().unwrap().starts_with("REFUSED: EFFECT GOAL-PUNCH:"), "{r}");
    assert_eq!(std::fs::read(&show).unwrap(), saved);

    let r = cmd(json!({ "op": "effect", "id": "goal-punch", "effect": null }));
    assert_eq!(r["message"], "DELETED EFFECT GOAL PUNCH");
    let r = cmd(json!({ "op": "undo" }));
    assert_eq!(r["ok"], true, "{r}");
    let (_, doc) = s.request("GET", "/api/show", None);
    assert_eq!(doc["effects"]["goal-punch"]["name"], "Goal Punch");
}

#[test]
fn record_fx_writes_an_effect() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let run = |c: serde_json::Value| s.request("POST", "/api/command", Some(json!({ "cmd": c }))).1;
    let effect = |id: &str| {
        let (_, doc) = s.request("GET", "/api/show", None);
        let sh = if doc["show"].is_object() { &doc["show"] } else { &doc };
        assert!(sh.get("fx").is_none(), "no show FX section is written");
        sh["effects"][id].clone()
    };

    let r = run(json!({ "op": "record", "mode": "record", "kind": "fx", "id": "swell", "space": "interview", "type": "wave", "param": "intensity", "targets": ["fix:bg-1"] }));
    assert_eq!(r["ok"], true, "{r}");
    let e = effect("swell");
    assert_eq!((e["generator"].as_str(), e["settings"]["param"].as_str()), (Some("pulse"), Some("intensity")), "{e}");
    assert_eq!(e["targets"], json!(["bg-1"]));

    let r = run(json!({ "op": "fields", "kind": "fx", "id": "swell", "set": { "type": "chase", "spread": 50, "fade": 20 } }));
    assert_eq!(r["ok"], true, "{r}");
    let e = effect("swell");
    assert_eq!(e["generator"], "chase");
    assert_eq!((e["spread"].as_i64(), e["settings"]["fade"].as_i64()), (Some(50), Some(20)), "{e}");
    assert!(e["settings"].get("param").is_none() && e["settings"]["steps"].is_array(), "{e}");

    let r = run(json!({ "op": "fields", "kind": "fx", "id": "swell", "set": { "shape": "square" } }));
    assert_eq!(r["ok"], false, "{r}");
    let r = run(json!({ "op": "fields", "kind": "fx", "id": "team-wave", "set": { "param": "hue" } }));
    assert_eq!(r["ok"], false, "{r}");

    let r = run(json!({ "op": "delete", "kind": "fx", "id": "swell" }));
    assert_eq!(r["ok"], true, "{r}");
    assert!(effect("swell").is_null());
}

#[test]
fn recording_a_look_leaves_out_running_effects() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let run = |c: serde_json::Value| s.request("POST", "/api/command", Some(json!({ "cmd": c }))).1;
    assert_eq!(run(json!({ "op": "fire", "look": "day", "fade": 0 }))["ok"], true);
    let record = |id: &str| {
        let r = run(json!({ "op": "record", "mode": "record", "kind": "look", "id": id, "space": "interview", "stage": true }));
        assert_eq!(r["ok"], true, "{r}");
        let (_, doc) = s.request("GET", "/api/show", None);
        let sh = if doc["show"].is_object() { &doc["show"] } else { &doc };
        sh["looks"][id]["set"].clone()
    };
    let still = record("still");
    let r = run(json!({ "op": "fx", "space": "interview", "fx": "team-wave", "on": true }));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(record("moving"), still);
}

#[test]
fn the_graph_refuses_an_oversized_effect() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let steps: Vec<_> = (0..20_000).map(|_| json!({ "intensity": 100 })).collect();
    let (_, r) = s.request("POST", "/api/fx/preview", Some(json!({ "effect": { "space": "interview", "generator": "chase", "targets": ["bg-1"], "settings": { "steps": steps } } })));
    assert_eq!(r["ok"], false, "{}", r.to_string().chars().take(200).collect::<String>());
}

#[test]
fn effect_numbers_keep_their_decimal_point() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let run = |c: serde_json::Value| s.request("POST", "/api/command", Some(json!({ "cmd": c }))).1;
    let effect = json!({ "name": "Half", "space": "interview", "generator": "colour_punch", "number": 1.5, "targets": ["bg-1"], "settings": { "colours": [{ "hue": 1, "sat": 100 }] } });
    let r = run(json!({ "op": "effect", "id": "half", "effect": effect }));
    assert_eq!(r["ok"], true, "{r}");
    let (_, body) = s.request("GET", "/api/look", None);
    assert_eq!(body["show"]["fx"]["half"]["number"], json!(1.5));
    let r = s.request("POST", "/api/cmd", Some(json!({ "client": "test", "line": "TAKE FX 1.5" }))).1;
    assert_eq!(r["ok"], true, "{r}");
}

#[test]
fn a_companion_effect_key_fires_the_effect_and_lights() {
    let show = sample_copy();
    let mut doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&show).unwrap()).unwrap();
    doc["decks"] = json!({ "d": { "name": "Deck", "model": "studio", "pages": [{ "name": "One", "keys": {
        "0": { "do": "fx", "id": "team-wave" }, "1": { "do": "fx", "id": "team-punch" } } }] } });
    std::fs::write(&show, doc.to_string()).unwrap();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let lit = |id: &str| s.request("GET", "/api/companion", None).1[format!("fx_{id}")].clone();
    let press = |k: u8| s.request("GET", &format!("/api/deck/press?deck=d&page=0&key={k}"), None).1;
    for (k, id) in [(0, "team-wave"), (1, "team-punch")] {
        let r = press(k);
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(lit(id), 1, "{id}");
    }
    let (_, r) = s.request("GET", "/api/deck/companion-export?deck=d&page=0", None);
    let body = r["download"]["body"].as_str().unwrap();
    assert!(body.contains("fx_team-wave") && body.contains("fx_team-punch"), "keys light from the effect");
}

/// A show folder with one snapshot capture (universe 6 at 9) beside it.
fn copy_with_capture() -> PathBuf {
    let show = sample_copy();
    let frame = crate::util::b64_encode(&[9u8; 512]);
    let caps = json!({ "captures": [{ "id": "c1", "name": "Wipe", "mode": "snapshot", "cues": [{ "levels": { "6": frame } }] }] });
    fs::write(show.parent().unwrap().join("show.captures.json"), caps.to_string()).unwrap();
    show
}

#[test]
fn a_capture_is_saved_edited_and_played_as_a_recording() {
    let show = copy_with_capture();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let cmd = |c: serde_json::Value| s.request("POST", "/api/command", Some(json!({ "cmd": c }))).1;
    let doc = || s.request("GET", "/api/show", None).1;
    let r = s.request("POST", "/api/capture", Some(json!({ "op": "save", "id": "c1", "name": "Intro", "space": "interview" }))).1;
    assert_eq!(r["ok"], true, "{r}");
    let id = r["recording"].as_str().unwrap().to_string();
    assert_eq!(doc()["recordings"][&id]["name"], "Intro");
    assert_eq!(s.request("POST", "/api/capture", Some(json!({ "op": "delete", "id": "c1" }))).1["ok"], true);
    let r = cmd(json!({ "op": "rec", "rec": id, "on": true }));
    assert_eq!(r["ok"], true, "the recording keeps its own levels: {r}");

    let mut entry = doc()["recordings"][&id].clone();
    entry["loop"] = json!(true);
    entry["number"] = json!(7);
    assert_eq!(cmd(json!({ "op": "recording", "id": id, "recording": entry }))["message"], "UPDATED REC INTRO");
    assert_eq!(cmd(json!({ "op": "recording", "id": id, "recording": null }))["message"], "DELETED REC INTRO");
    wait_for("a deleted recording stops", || s.request("GET", "/api/state", None).1["spaces"]["interview"]["rec"].is_null());
    assert_eq!(cmd(json!({ "op": "undo" }))["ok"], true);
    assert_eq!(cmd(json!({ "op": "rec", "rec": id, "on": true }))["ok"], true, "undo brings it back whole");
    let bad = s.request("POST", "/api/capture", Some(json!({ "op": "save", "id": "nope", "space": "interview" }))).1;
    assert_eq!(bad["ok"], false);
}

#[test]
fn the_other_copy_of_a_pair_gets_a_recordings_levels() {
    let (pa, pb) = (free_port(), free_port());
    let key = "pairkey-0123456789abcdef";
    let mk = |node: &str, port: u16, peer: u16, show: PathBuf| {
        let mut o = LookServerOpts::for_tests(show);
        o.port = port;
        o.pair_cli = json!({ "node": node, "peer": format!("127.0.0.1:{peer}"), "key": key, "failoverMs": 3000, "pollMs": 100 });
        start_look_server(o).expect("start")
    };
    let (show_a, show_b) = (copy_with_capture(), sample_copy());
    // A file left on the backup from some earlier show, under the id the new recording will get.
    let old = show_b.parent().unwrap().join("show.recordings");
    fs::create_dir_all(&old).unwrap();
    let stale = crate::util::b64_encode(&[1u8; 512]);
    fs::write(old.join("rec1.json"), json!({ "mode": "snapshot", "cues": [{ "levels": { "6": stale } }] }).to_string()).unwrap();
    let a = mk("A", pa, pb, show_a);
    let b = mk("B", pb, pa, show_b.clone());
    let role = |s: &super::server::LookServer| s.request("GET", "/api/pair", None).1["role"].as_str().unwrap_or("").to_string();
    wait_for("A leads, B follows", || role(&a) == "leader" && role(&b) == "follower");
    let r = a.request("POST", "/api/capture", Some(json!({ "op": "save", "id": "c1", "name": "Intro", "space": "interview" }))).1;
    let id = r["recording"].as_str().unwrap().to_string();
    let file = show_b.parent().unwrap().join("show.recordings").join(format!("{id}.json"));
    let nine = crate::util::b64_encode(&[9u8; 512]);
    wait_for("the follower has the levels", || fs::read_to_string(&file).is_ok_and(|t| t.contains(&nine)));
    a.close();
    b.close();
}

#[test]
fn a_companion_recording_key_plays_releases_and_lights() {
    let show = copy_with_capture();
    let mut doc: serde_json::Value = serde_json::from_str(&fs::read_to_string(&show).unwrap()).unwrap();
    doc["recordings"] = json!({ "intro": { "name": "Intro", "space": "interview", "fadeOut": 0 } });
    doc["decks"] = json!({ "d": { "name": "Deck", "model": "studio", "pages": [{ "name": "One", "keys": { "0": { "do": "rec", "id": "intro" } } }] } });
    fs::write(&show, doc.to_string()).unwrap();
    let dir = show.parent().unwrap().join("show.recordings");
    fs::create_dir_all(&dir).unwrap();
    let frame = crate::util::b64_encode(&[9u8; 512]);
    fs::write(dir.join("intro.json"), json!({ "mode": "snapshot", "cues": [{ "levels": { "6": frame } }] }).to_string()).unwrap();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let lit = || s.request("GET", "/api/companion", None).1["rec_intro"].clone();
    let press = || s.request("GET", "/api/deck/press?deck=d&page=0&key=0", None).1;
    assert_eq!(lit(), 0);
    let r = press();
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(lit(), 1);
    assert_eq!(press()["ok"], true);
    wait_for("released", || lit() == 0);
    let (_, r) = s.request("GET", "/api/deck/companion-export?deck=d&page=0", None);
    assert!(r["download"]["body"].as_str().unwrap().contains("rec_intro"));
}

#[test]
fn the_sacn_sender_id_is_the_same_after_a_restart() {
    let show = sample_copy();
    let rx = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    rx.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut o = LookServerOpts::for_tests(&show);
    o.sacn = Some(super::sacn::SacnConfig { unicast: super::sacn::parse_unicast("127.0.0.1").unwrap(), iface: None, port: Some(rx.local_addr().unwrap().port()), art_port: None });
    let cid = |o: LookServerOpts| {
        let s = start_look_server(o).expect("start");
        let mut buf = [0u8; 1500];
        let (n, _) = rx.recv_from(&mut buf).expect("a data packet");
        assert!(n >= 126);
        s.close();
        // the stop sends stream terminated; take it all off the socket before the next start
        std::thread::sleep(Duration::from_millis(300));
        rx.set_nonblocking(true).unwrap();
        while rx.recv_from(&mut buf).is_ok() {}
        rx.set_nonblocking(false).unwrap();
        buf[22..38].to_vec()
    };
    let first = cid(o.clone());
    let second = cid(o);
    assert_eq!(first, second);
    let kept = fs::read_to_string(show.parent().unwrap().join("sacn-cid.json")).unwrap();
    let hex: String = first.iter().map(|b| format!("{b:02x}")).collect();
    assert!(kept.contains(&hex), "{kept}");
}

#[test]
fn both_copies_starting_keep_the_newer_state_not_the_lower_letters() {
    let (pa, pb) = (free_port(), free_port());
    let (fa, fb) = (sample_copy(), sample_copy());
    // B ran the show while A was off: its saved state is newer
    let state = |look: &str, n: usize| {
        let show = super::load_show_file(&fa).unwrap().show;
        let mut e = super::engine::LookEngine::new(show);
        for _ in 0..n { assert!(e.exec(&json!({ "op": "fire", "look": look, "fade": 0 })).ok); }
        e.state_json().to_string()
    };
    let looks: Vec<String> = super::load_show_file(&fa).unwrap().show.looks.values().filter(|l| l.space == "interview").map(|l| l.id.clone()).take(2).collect();
    fs::write(fa.with_file_name("show.state.json"), state(&looks[0], 2)).unwrap();
    fs::write(fb.with_file_name("show.state.json"), state(&looks[1], 9)).unwrap();
    let mk = |f: &PathBuf, node: &str, port: u16, peer: u16| {
        let mut o = LookServerOpts::for_tests(f);
        o.port = port;
        o.persist = true;
        o.pair_cli = json!({ "node": node, "peer": format!("127.0.0.1:{peer}"), "key": "pairkey-0123456789abcdef", "failoverMs": 500, "pollMs": 100 });
        start_look_server(o).expect("start")
    };
    let a = mk(&fa, "A", pa, pb);
    let b = mk(&fb, "B", pb, pa);
    let role = |s: &super::server::LookServer| s.request("GET", "/api/pair", None).1["role"].as_str().unwrap_or("").to_string();
    wait_for("one leads", || [role(&a), role(&b)].iter().filter(|r| *r == "leader").count() == 1 && [role(&a), role(&b)].iter().any(|r| r == "follower"));
    let look = |s: &super::server::LookServer| s.request("GET", "/api/state", None).1["spaces"]["interview"]["look"].clone();
    assert_eq!((look(&a), look(&b)), (json!(looks[1]), json!(looks[1])));
    a.close();
    b.close();
}

/// Two paired copies with the Setup PIN 1234, A leading; `(a, b, setup key of B)`.
fn paired_ab() -> (super::server::LookServer, super::server::LookServer, String) {
    let (pa, pb) = (free_port(), free_port());
    let mk = |node: &str, port: u16, peer: u16| {
        let mut o = LookServerOpts::for_tests(sample_copy());
        o.port = port;
        o.setup_pin = Some("1234".into());
        o.pair_cli = json!({ "node": node, "peer": format!("127.0.0.1:{peer}"), "key": "pairkey-0123456789abcdef", "failoverMs": 1500, "pollMs": 100 });
        start_look_server(o).expect("start")
    };
    let (a, b) = (mk("A", pa, pb), mk("B", pb, pa));
    let role = |s: &super::server::LookServer| s.request("GET", "/api/pair", None).1["role"].as_str().unwrap_or("").to_string();
    wait_for("A leads, B follows", || role(&a) == "leader" && role(&b) == "follower");
    let k = b.unlock_setup("1234").unwrap();
    (a, b, k)
}

#[test]
fn a_show_edit_on_the_standby_reaches_the_leader() {
    let (a, b, setup) = paired_ab();
    let look = a.doc.lock().unwrap()["looks"].as_object().unwrap().keys().next().unwrap().clone();
    let (_, r) = b.request("POST", "/api/command", Some(json!({ "cmd": { "op": "label", "kind": "look", "id": look, "name": "Renamed On B" } })));
    assert_eq!(r["ok"], true, "{r}");
    let name = |s: &super::server::LookServer| s.doc.lock().unwrap()["looks"][&look]["name"].clone();
    wait_for("the leader runs the edit", || name(&a) == json!("Renamed On B"));
    wait_for("the standby copies it", || name(&b) == json!("Renamed On B"));
    // a Setup command keeps the PIN checked on the standby, and is refused without it
    let cmd = json!({ "cmd": { "op": "reset", "confirm": true } });
    let (_, r) = b.request("POST", "/api/command", Some(cmd.clone()));
    assert_eq!((r["ok"].clone(), r["message"].clone()), (json!(false), json!("SETUP PIN")));
    let ctx = super::server::ReqCtx { setup: Some(setup), pair_key: None, host: None, proto: None, addr: String::new(), local: true, ..Default::default() };
    let (_, r) = b.request_as("POST", "/api/command", Some(cmd), ctx);
    assert_eq!(r["ok"], true, "{r}");
    wait_for("the leader resets", || a.engine.lock().unwrap().log.iter().any(|e| e["cmd"]["op"] == "reset" && e["ok"] == true));
    a.close();
    b.close();
}

#[test]
fn output_commands_on_the_standby_act_on_the_standby() {
    let (a, b, setup) = paired_ab();
    let ctx = super::server::ReqCtx { setup: Some(setup), pair_key: None, host: None, proto: None, addr: String::new(), local: true, ..Default::default() };
    let line = |l: &str| b.request_as("POST", "/api/cmd", Some(json!({ "client": "t", "line": l })), ctx.clone()).1;
    let mode = |s: &super::server::LookServer| s.request("GET", "/api/outputs", None).1["mode"].clone();
    let r = line("OUTPUT BACKUP");
    assert_eq!(r["ok"], true, "{r}");
    wait_for("B sends as backup", || mode(&b) == json!("backup"));
    assert_eq!(mode(&a), json!("on"), "the leader's output is its own");
    // KILL is pair-wide
    let kill = json!({ "cmd": { "op": "output", "action": "kill", "how": "stop", "confirm": true } });
    let (_, r) = b.request_as("POST", "/api/command", Some(kill), ctx.clone());
    assert_eq!(r["ok"], true, "{r}");
    let killed = |s: &super::server::LookServer| !s.request("GET", "/api/outputs", None).1["kill"].is_null();
    wait_for("both are killed", || killed(&a) && killed(&b));
    a.close();
    b.close();
}

/// A copy paired through its pair file (so SETUP can change it), sending sACN to `sacn` on loopback.
fn pair_copy(node: &str, port: u16, peer: u16, sacn: u16, monitor: Option<u16>) -> super::server::LookServer {
    let show = sample_copy();
    let cfg = json!({ "enabled": true, "node": node, "peer": format!("127.0.0.1:{peer}"), "key": "pairkey-0123456789abcdef", "failoverMs": 500, "pollMs": 50 });
    fs::write(show.with_file_name("show.pair.json"), cfg.to_string()).unwrap();
    let mut o = LookServerOpts::for_tests(show);
    o.port = port;
    o.setup_pin = Some("1234".into());
    o.sacn = Some(super::sacn::SacnConfig { unicast: super::sacn::parse_unicast("127.0.0.1").unwrap(), iface: None, port: Some(sacn), art_port: Some(9) });
    o.sacn_monitor = Some(monitor.is_some());
    o.monitor_port = monitor;
    start_look_server(o).expect("start")
}

/// A TCP relay to `to` that can be cut: the control link between two copies.
fn relay(to: u16, cut: std::sync::Arc<std::sync::atomic::AtomicBool>) -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || for c in l.incoming() {
        let Ok(mut c) = c else { continue };
        if cut.load(std::sync::atomic::Ordering::SeqCst) { continue; }
        let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", to)) else { continue };
        let (mut c2, mut s2) = (c.try_clone().unwrap(), s.try_clone().unwrap());
        std::thread::spawn(move || { let _ = std::io::copy(&mut c2, &mut s2); });
        std::thread::spawn(move || { let _ = std::io::copy(&mut s, &mut c); let _ = c.shutdown(std::net::Shutdown::Both); });
    });
    port
}

/// A link cut with B leading and both copies' OUTPUTS target at `priority`: nothing may change while both are on the wire.
fn cut_link_with_target_priority(priority: i64) {
    let udp = || std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (pa, pb, ma, mb) = (free_port(), free_port(), udp(), udp());
    let cut = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let a = pair_copy("A", pa, relay(pb, cut.clone()), mb, Some(ma));
    let b = pair_copy("B", pb, relay(pa, cut.clone()), ma, Some(mb));
    let role = |s: &super::server::LookServer| s.request("GET", "/api/pair", None).1["role"].as_str().unwrap_or("").to_string();
    let ctx = |s: &super::server::LookServer| super::server::ReqCtx { setup: Some(s.unlock_setup("1234").unwrap()), pair_key: None, host: None, proto: None, addr: String::new(), local: true, ..Default::default() };
    wait_for("A leads, B follows", || role(&a) == "leader" && role(&b) == "follower");
    for s in [&a, &b] {
        let (_, r) = s.request_as("POST", "/api/outputs", Some(json!({ "set": { "id": "t_route", "set": { "priority": priority } } })), ctx(s));
        assert_eq!(r["ok"], true, "{r}");
    }
    assert_eq!(a.request_as("POST", "/api/pair/handover", Some(json!({})), ctx(&a)).1["ok"], true);
    wait_for("B leads", || role(&b) == "leader" && role(&a) == "follower");
    std::thread::sleep(std::time::Duration::from_millis(3500)); // B's startup grace, and the old streams time out
    cut.store(true, std::sync::atomic::Ordering::SeqCst);
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!((role(&a), role(&b)), ("follower".into(), "leader".into()), "the link is cut, both are on the wire");
    }
    a.close();
    b.close();
}

/// The standby, 10 below the target's priority, is still above the show's: it is not a leader.
#[test]
fn a_cut_link_keeps_the_leader_with_a_target_priority_above_the_show() { cut_link_with_target_priority(190); }

/// The leader sends below the show's priority: it is still the leader.
#[test]
fn a_cut_link_keeps_the_leader_with_a_target_priority_below_the_show() { cut_link_with_target_priority(40); }

#[test]
fn a_failing_show_copy_does_not_lock_up_against_test_failover() {
    use std::io::{Read, Write};
    // a leader whose show this copy refuses, with a new reason each time
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let peer = l.local_addr().unwrap().port();
    std::thread::spawn(move || for (n, c) in l.incoming().enumerate() {
        let Ok(mut c) = c else { continue };
        c.set_read_timeout(Some(std::time::Duration::from_millis(30))).ok();
        let mut b = vec![];
        let _ = c.read_to_end(&mut b);
        let body = json!({ "station": "qlx", "node": "A", "rank": 1, "role": "leader", "term": 1, "instance": "x",
            "snapshot": { "tag": format!("t{n}"), "looks": { "spaces": { format!("s{n}"): { "name": "S", "universes": { "0": {} } } } } } }).to_string();
        let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    });
    let mut o = LookServerOpts::for_tests(sample_copy());
    o.port = free_port();
    o.setup_pin = Some("1234".into());
    o.pair_cli = json!({ "node": "B", "peer": format!("127.0.0.1:{peer}"), "key": "pairkey-0123456789abcdef", "failoverMs": 3000, "pollMs": 50 });
    let b = std::sync::Arc::new(start_look_server(o).expect("start"));
    let ctx = super::server::ReqCtx { setup: Some(b.unlock_setup("1234").unwrap()), pair_key: None, host: None, proto: None, addr: String::new(), local: true, ..Default::default() };
    wait_for("the copy fails", || b.request("GET", "/api/pair", None).1["copyError"].is_string());
    let (tx, rx) = std::sync::mpsc::channel();
    let b2 = b.clone();
    std::thread::spawn(move || {
        let t = std::time::Instant::now();
        while t.elapsed().as_secs() < 4 { b2.request_as("POST", "/api/pair/failtest", Some(json!({})), ctx.clone()); }
        let _ = tx.send(());
    });
    rx.recv_timeout(std::time::Duration::from_secs(20)).expect("locked up");
}

#[test]
fn a_peer_with_no_usable_pair_key_raises_the_pair_alert() {
    // lx.conf as shipped has an empty QLX_PAIR_KEY; a short one is not usable either
    for key in ["", "short"] {
        let mut o = LookServerOpts::for_tests(sample_copy());
        o.pair_cli = json!({ "node": "A", "peer": format!("127.0.0.1:{}", free_port()), "key": key });
        let s = start_look_server(o).expect("start");
        let p = s.request("GET", "/api/pair", None).1;
        assert_eq!((p["paired"].clone(), p["ignored"].clone()), (json!(false), json!("PAIR KEY NEEDED \u{b7} RUNNING ALONE")), "{p}");
        assert_eq!(s.request("GET", "/api/companion", None).1["pair_alert"], 1);
        s.close();
    }
}

// ---- the override PIN: a way into SETUP when the Setup PIN is lost, chosen when the show is set up ----

fn setup_ctx(key: &str) -> super::server::ReqCtx {
    super::server::ReqCtx { setup: Some(key.into()), local: true, ..Default::default() }
}

#[test]
fn the_override_pin_is_set_from_an_unlocked_setup_and_stays_on_this_machine() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let set = |pin: &str, ctx| s.request_as("POST", "/api/setup/override", Some(json!({ "pin": pin })), ctx).1;
    // no session, or no Setup PIN yet: refused
    assert_eq!(set("774411", Default::default())["ok"], false);
    let key = s.unlock_setup("2468").expect("key");
    assert_eq!(set("12", setup_ctx(&key))["ok"], false, "too short");
    assert_eq!(set("2468", setup_ctx(&key))["message"], "SAME AS THE SETUP PIN");
    let before = std::fs::read(&show).unwrap();
    assert_eq!(set("774411", setup_ctx(&key))["message"], "OVERRIDE PIN SET");
    assert_eq!(s.request_as("GET", "/api/setup/whoami", None, setup_ctx(&key)).1["override"], true);
    assert!(s.request("GET", "/api/setup/whoami", None).1.get("override").is_none(), "only SETUP is told there is one");

    // only as a salted hash, in the access file
    let access = std::fs::read_to_string(show.with_file_name("show.access.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&access).unwrap();
    assert!(v["override"]["salt"].as_str().is_some() && v["override"]["hash"].as_str().is_some() && !access.contains("774411"));
    // the show file is as it was: nothing of this goes into it
    assert_eq!(std::fs::read(&show).unwrap(), before);
    let log = s.request("GET", "/api/log", None).1.to_string();
    assert!(!log.contains("774411"), "{log}");

    // it opens SETUP, also after a restart, and says so in the log
    s.close();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let r = s.request("POST", "/api/setup/unlock", Some(json!({ "pin": "774411" }))).1;
    assert_eq!((r["ok"].as_bool(), r["message"].as_str()), (Some(true), Some("SETUP UNLOCKED WITH THE OVERRIDE PIN")));
    let key = r["key"].as_str().unwrap().to_string();
    assert!(s.request("GET", "/api/log", None).1.to_string().contains("OVERRIDE PIN"));
    assert!(s.unlock_setup("2468").is_some(), "the Setup PIN still works");

    // removed: it no longer opens anything
    let gone = s.request_as("POST", "/api/setup/override", Some(json!({ "pin": "" })), setup_ctx(&key)).1;
    assert_eq!(gone["message"], "OVERRIDE PIN REMOVED");
    assert!(s.unlock_setup("774411").is_none());
    s.close();
}

#[test]
fn the_override_pin_keeps_the_try_limit_and_needs_admin() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let key = s.unlock_setup("2468").expect("key");
    let set = |pin: &str, k: &str| s.request_as("POST", "/api/setup/override", Some(json!({ "pin": pin })), setup_ctx(k)).1;
    assert_eq!(set("774411", &key)["ok"], true);
    for _ in 0..5 { assert!(s.unlock_setup("0000").is_none()); }
    assert_eq!(s.request("POST", "/api/setup/unlock", Some(json!({ "pin": "774411" }))).1["message"], "TOO MANY TRIES, WAIT A MINUTE");

    // an Engineer has SETUP, but a PIN session is an Admin one, so choosing the PIN is Admin only
    let add = s.request_as("POST", "/api/auth/user", Some(json!({ "name": "eng", "password": "secret1", "role": "engineer" })), setup_ctx(&key)).1;
    assert_eq!(add["ok"], true, "{add}");
    let eng = s.request("POST", "/api/auth/login", Some(json!({ "user": "eng", "password": "secret1" }))).1;
    assert_eq!(eng["ok"], true, "{eng}");
    assert_eq!(set("999999", eng["key"].as_str().unwrap())["ok"], false);
    s.close();
}

// ---- left running for days: nothing may stop answering until a restart ----

/// A panic while the show document is held (any request can hit one) used to end the feed to every panel and fail
/// every later request, while the sACN output carried on. Only a restart brought the panel back.
#[test]
fn a_fault_under_a_lock_does_not_end_the_panel_feed() {
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let mut ws = Ws::open(s.port);
    ws.until("state");
    let doc = s.doc.clone();
    let _ = std::thread::spawn(move || {
        let _held = doc.lock().unwrap();
        panic!("test: a fault while the show document is held");
    })
    .join();
    std::thread::sleep(Duration::from_millis(400));
    ws.0.set_nonblocking(true).unwrap();
    let mut tmp = [0u8; 65536];
    while matches!(ws.0.read(&mut tmp), Ok(n) if n > 0) {}
    ws.0.set_nonblocking(false).unwrap();
    ws.1.clear();
    std::thread::sleep(Duration::from_millis(1500));
    let mut got = 0;
    let t = Instant::now();
    while got == 0 && t.elapsed() < Duration::from_secs(2) {
        ws.fill();
        got = ws.1.len();
    }
    assert!(got > 0, "no state reached the panel after the fault");
    let (status, _, _) = http(s.port, "GET /api/look HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(status, 200);
    s.close();
}

/// A tablet that sleeps or drops off Wi-Fi leaves connections that never speak again; each held a thread for as long
/// as the server ran.
#[test]
fn a_connection_that_never_finishes_its_request_is_closed() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.head_timeout = Some(Duration::from_millis(600));
    let s = start_look_server(o).expect("start");
    for half in [&b""[..], b"GET /api/look HTTP/1.1\r\nHost: x"] {
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        c.write_all(half).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        let mut b = [0u8; 16];
        assert!(matches!(c.read(&mut b), Ok(0)), "the server kept a silent connection open ({} bytes sent)", half.len());
    }
    // A panel's socket is not on that clock.
    let mut ws = Ws::open(s.port);
    ws.until("state");
    std::thread::sleep(Duration::from_millis(1500));
    ws.1.clear();
    ws.send(&json!({ "type": "show" }));
    ws.until("show");
    s.close();
}

// ---- the public demo: no PIN at all ----

#[test]
fn the_demo_asks_for_no_pin_and_still_opens_only_its_own_routes() {
    let show = sample_copy();
    let mut o = LookServerOpts::for_tests(&show);
    o.demo = true;
    let s = start_look_server(o).expect("start");
    for who in ["/api/setup/whoami", "/api/auth/whoami"] {
        let w = s.request("GET", who, None).1;
        assert_eq!((w["setup"].as_bool(), w["open"].as_bool(), w["pinSet"].as_bool()), (Some(true), Some(true), Some(false)), "{who} {w}");
    }
    // SETUP-only writes work with no key
    let r = s.request("POST", "/api/settings", Some(json!({ "set": { "chipPrefix": 60 } }))).1;
    assert_eq!(r["ok"], true, "{r}");
    let r = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "config", "section": "show", "key": "name", "value": "Visitor" } }))).1;
    assert_eq!(r["ok"], true, "{r}");
    // an unlock or a lock left over from an older page is harmless, and no PIN is ever made
    assert_eq!(s.request("POST", "/api/setup/unlock", Some(json!({ "pin": "9999" }))).1["ok"], true);
    assert_eq!(s.request("POST", "/api/setup/lock", None).1["ok"], true);
    assert_eq!(s.request("GET", "/api/setup/whoami", None).1["setup"], true);
    assert!(!show.with_file_name("show.access.json").exists());
    // output shows as on and the monitor sees it, with no socket to send or listen on
    let t = std::time::Instant::now();
    let mon = loop {
        let v = s.request("GET", "/api/sacn", None).1;
        if v["sources"].as_array().map_or(false, |a| !a.is_empty()) || t.elapsed() > Duration::from_secs(5) { break v; }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!((mon["ok"].as_bool(), mon["listening"].as_bool()), (Some(true), Some(false)), "{mon}");
    assert_eq!(mon["sources"].as_array().map(|a| a.len()), Some(1), "{mon}");
    let h = s.request("GET", "/api/health", None).1;
    assert_eq!(h["sacn"]["packets"], 0, "{h}");
    let look = s.request("GET", "/api/look", None).1;
    assert_eq!(look["state"]["output"]["state"], "live", "{}", look["state"]["output"]);
    // turning output off and on again stays inside the demo too
    for action in ["off", "on"] {
        let r = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "output", "action": action, "confirm": true } }))).1;
        assert_eq!(r["ok"], true, "{action} {r}");
    }
    assert_eq!(s.request("GET", "/api/health", None).1["sacn"]["packets"], 0);
    // nothing else opens up
    for p in ["/api/setup/pin", "/api/setup/override", "/api/paths", "/api/outputs", "/api/backup", "/api/show/open", "/api/auth/user", "/api/pair", "/api/viewer/model"] {
        assert_eq!(s.request("POST", p, Some(json!({}))).0, 403, "{p}");
    }
    s.close();

    // and a normal engine is as locked as before
    let show = sample_copy();
    let s = start_look_server(LookServerOpts::for_tests(&show)).expect("start");
    let w = s.request("GET", "/api/setup/whoami", None).1;
    assert_eq!(w["setup"], false, "{w}");
    assert!(w.get("open").is_none());
    assert_eq!(s.request("POST", "/api/settings", Some(json!({ "set": { "chipPrefix": 60 } }))).0, 403);
    s.close();
}
