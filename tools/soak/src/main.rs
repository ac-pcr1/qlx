//! qlx-soak: run Q-LX for hours and say whether it held up.
//!
//! What CI cannot test: timing and the network. This starts (or attaches to) an A/B pair, sends RossTalk, closure,
//! OSC and Stream Deck input at intervals, records sACN with a receiver of its own (frame rate, sequence loss,
//! priority, sync packets, coverage, who is on top), kills the leader and restarts it on a schedule, and writes a
//! pass/fail report. Exit code 0 = every check passed. See docs/SOAK.md.

mod http;
mod sacn;

use serde_json::{json, Value};
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::io::Write;

// ------------------------------------------------------------------ options

struct Opts {
    bin: String, show: String, workdir: String, duration: f64, failover_every: f64, input_every: f64, warmup: f64,
    unicast: Option<String>, iface: Option<String>, hz: f64, rate_lo: f64, rate_hi: f64, max_loss_pct: f64,
    takeover_ms: f64, rejoin_s: f64, base_port: u16, report: String,
    attach: Option<(String, String)>, kill_cmd: [Option<String>; 2], start_cmd: [Option<String>; 2],
    inputs: bool, rosstalk: [String; 2], closure: u32, space: String, looks: [String; 2], rt_port: u16, cl_port: u16, osc_port: u16, sacn_port: u16,
    universes: Vec<u16>, show_priority: u8, keep_monitor: bool,
}

fn parse_dur(s: &str) -> Result<f64, String> {
    let s = s.trim();
    let (n, unit) = s.split_at(s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len()));
    let n: f64 = n.parse().map_err(|_| format!("bad duration {s:?} (use 30s, 20m, 8h)"))?;
    Ok(n * match unit { "" | "s" => 1.0, "m" => 60.0, "h" => 3600.0, _ => return Err(format!("bad duration {s:?} (use 30s, 20m, 8h)")) })
}

const USAGE: &str = "qlx-soak: soak test for a Q-LX A/B pair

  qlx-soak --bin=PATH/studio-lx --show=FILE.qlx.json [--duration=8h] [--failover-every=30m] [--input-every=10s]
           [--workdir=DIR] [--unicast=IP | --iface=IP] [--report=soak-report]
  qlx-soak --attach=http://hostA:8080,http://hostB:8080 --show=FILE [--kill-cmd-A='...' --start-cmd-A='...' (and -B)]

 spawn mode   starts two copies of --bin on this machine (ports from --base-port, default 18080), paired.
 attach mode  tests copies that already run (other machines). Failover cycles need --kill-cmd-X / --start-cmd-X:
              shell commands that stop and start copy X (ssh, sc stop, systemctl). Without them, no failover.
 --show       the show the copies run (read for universes and sACN priority).
 --duration   total run time (default 1h). --warmup=60s before checks count.
 --failover-every  0 = never. Alternates hard kill and graceful stop. --failover-ms=1500 must match the pair setting.
 --unicast / --iface  passed to spawned copies (default: --unicast=127.0.0.1). The receiver joins multicast on --iface.
 --inputs=off   no simulated input. --space/--look-a/--look-b/--rosstalk-a/--rosstalk-b/--closure  match the show
                (defaults fit test/fixtures/sample-show.qlx.json: interview, day/night, GPI 1/GPI 2, closure 1).
 --expect-hz=40 --rate-lo=0.9 --rate-hi=1.1 --max-loss-pct=0.1 --takeover-ms=3000 --rejoin-s=15
 --sacn-port=5568 --rosstalk-port=7788 --closure-port=7789 --osc-port=8000 (attach mode)
Report: <report>.md and <report>.json. Exit 0 = all checks passed.";

fn opts() -> Result<Opts, String> {
    let mut m = std::collections::HashMap::<String, String>::new();
    for a in std::env::args().skip(1) {
        let a = a.strip_prefix("--").ok_or_else(|| format!("unexpected {a:?}\n{USAGE}"))?;
        let (k, v) = a.split_once('=').unwrap_or((a, "1"));
        m.insert(k.to_string(), v.to_string());
    }
    if m.contains_key("help") { println!("{USAGE}"); std::process::exit(0); }
    let g = |k: &str| m.get(k).cloned();
    let num = |k: &str, d: f64| -> Result<f64, String> { g(k).map_or(Ok(d), |v| v.parse().map_err(|_| format!("bad --{k}"))) };
    let dur = |k: &str, d: &str| parse_dur(&g(k).unwrap_or(d.into()));
    let attach = match g("attach") { Some(v) => { let p: Vec<&str> = v.split(',').collect(); if p.len() != 2 { return Err("--attach=URL_A,URL_B".into()); } Some((p[0].to_string(), p[1].to_string())) } None => None };
    let show = g("show").ok_or_else(|| format!("--show is required\n{USAGE}"))?;
    if attach.is_none() && g("bin").is_none() { return Err(format!("--bin or --attach is required\n{USAGE}")); }
    // the show: universes and sACN priority
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&show).map_err(|e| format!("{show}: {e}"))?).map_err(|e| format!("{show}: {e}"))?;
    let out_pri = doc["output"]["priority"].as_u64().unwrap_or(100) as u8;
    let (mut us, mut top) = (vec![], 0u8);
    if let Some(sp) = doc["spaces"].as_object() {
        for (_, s) in sp {
            match &s["universes"] {
                Value::Object(o) => for (k, v) in o { if let Ok(u) = k.parse() { us.push(u); top = top.max(v["priority"].as_u64().unwrap_or(out_pri as u64) as u8); } },
                Value::Array(a) => for v in a { if let Some(u) = v.as_u64() { us.push(u as u16); top = top.max(out_pri); } },
                _ => {}
            }
        }
    }
    us.sort(); us.dedup();
    if us.is_empty() { return Err(format!("{show}: no universes found")); }
    let workdir = g("workdir").unwrap_or_else(|| "qlx-soak-run".into());
    let sh = |k: &str| g(k);
    Ok(Opts {
        bin: g("bin").unwrap_or_default(), show, workdir, duration: dur("duration", "1h")?, failover_every: dur("failover-every", "30m")?, input_every: dur("input-every", "10s")?, warmup: dur("warmup", "60s")?,
        unicast: g("unicast").or_else(|| if attach.is_none() && g("iface").is_none() { Some("127.0.0.1".into()) } else { None }), iface: g("iface"),
        hz: num("expect-hz", doc["output"]["rateHz"].as_f64().unwrap_or(40.0))?, rate_lo: num("rate-lo", 0.9)?, rate_hi: num("rate-hi", 1.1)?, max_loss_pct: num("max-loss-pct", 0.1)?,
        takeover_ms: num("takeover-ms", 3000.0)?, rejoin_s: num("rejoin-s", 15.0)?, base_port: num("base-port", 18080.0)? as u16, report: g("report").unwrap_or_else(|| "soak-report".into()),
        attach, kill_cmd: [sh("kill-cmd-A"), sh("kill-cmd-B")], start_cmd: [sh("start-cmd-A"), sh("start-cmd-B")],
        inputs: g("inputs").map_or(true, |v| v != "off"), rosstalk: [g("rosstalk-a").unwrap_or("GPI 1".into()), g("rosstalk-b").unwrap_or("GPI 2".into())],
        closure: num("closure", 1.0)? as u32, space: g("space").unwrap_or("interview".into()), looks: [g("look-a").unwrap_or("day".into()), g("look-b").unwrap_or("night".into())],
        rt_port: num("rosstalk-port", 7788.0)? as u16, cl_port: num("closure-port", 7789.0)? as u16, osc_port: num("osc-port", 8000.0)? as u16, sacn_port: num("sacn-port", 5568.0)? as u16,
        universes: us, show_priority: top, keep_monitor: g("keep-monitor").is_some(),
    })
}

// ------------------------------------------------------------------ the copies

struct Copy {
    name: &'static str, idx: usize, url: String, host: String, rt: u16, cl: u16, osc: u16,
    child: Option<Child>, alive: bool,
}

struct World {
    start: Instant, rec: sacn::Recorder, copies: Vec<Copy>, checks: Vec<Check>, notes: Vec<String>,
    windows: Vec<(f64, f64)>, failovers: Vec<Value>, input_sent: u64, input_missed: Vec<String>, effect_bad: Vec<String>,
    latency_max_ms: f64, rss: Vec<(f64, usize, u64)>, unexpected_exits: Vec<String>, api_errors: u64, epoch: [u32; 2],
}
struct Check { name: &'static str, pass: bool, detail: String }

impl World { fn now(&self) -> f64 { self.start.elapsed().as_secs_f64() } }
type W = Arc<Mutex<World>>;

fn spawn_copy(o: &Opts, c: &Copy) -> Result<Option<Child>, String> {
    if let Some(cmd) = &o.start_cmd[c.idx] { shell(cmd)?; return Ok(None); }
    if o.attach.is_some() { return Err(format!("copy {}: no --start-cmd-{}", c.name, c.name)); }
    let dir = format!("{}/{}", o.workdir, c.name);
    let port = c.url.rsplit(':').next().unwrap_or("0");
    let other = if c.idx == 0 { 1 } else { 0 };
    let peer = format!("127.0.0.1:{}", o.base_port + other as u16);
    let log = std::fs::OpenOptions::new().create(true).append(true).open(format!("{dir}/log.txt")).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&o.bin);
    cmd.args([&format!("--show={dir}/show.qlx.json"), &format!("--port={port}"), "--no-https", &format!("--rosstalk={}", c.rt), &format!("--closures={}", c.cl), &format!("--osc={}", c.osc),
        &format!("--node={}", c.name), &format!("--peer={peer}"), "--pair-key=soak-pair-key-0123456789", "--setup-pin=1234"]);
    // Unicast to this machine's own port 5568 would be taken by the copies' own sACN monitors (one socket gets each
    // datagram), so the monitors go off in that case. Multicast (--iface) keeps them, and the wire check with them.
    if let Some(u) = &o.unicast { cmd.arg(format!("--unicast={u}")); if !o.keep_monitor { cmd.arg("--no-sacn-monitor"); } }
    if let Some(i) = &o.iface { cmd.arg(format!("--iface={i}")); }
    let child = cmd.stdout(Stdio::from(log.try_clone().unwrap())).stderr(Stdio::from(log)).spawn().map_err(|e| format!("{}: {e}", o.bin))?;
    Ok(Some(child))
}

fn shell(cmd: &str) -> Result<(), String> {
    let st = if cfg!(windows) { Command::new("cmd").args(["/C", cmd]).status() } else { Command::new("sh").args(["-c", cmd]).status() }.map_err(|e| e.to_string())?;
    if st.success() { Ok(()) } else { Err(format!("`{cmd}` exited {st}")) }
}

fn stop_copy(o: &Opts, idx: usize, name: &str, child: Option<Child>, hard: bool) -> Result<(), String> {
    if let Some(cmd) = &o.kill_cmd[idx] { return shell(cmd); }
    let Some(mut ch) = child else { return Err(format!("copy {name}: no --kill-cmd-{name}")) };
    if !hard && cfg!(unix) {
        let _ = Command::new("kill").args(["-TERM", &ch.id().to_string()]).status();
        for _ in 0..60 { if ch.try_wait().ok().flatten().is_some() { return Ok(()); } std::thread::sleep(Duration::from_millis(100)); }
    }
    let _ = ch.kill();
    let _ = ch.wait();
    Ok(())
}

fn pair(url: &str) -> Option<Value> { http::get(url, "/api/pair").ok().filter(|r| r.status == 200).map(|r| r.json()) }
fn role(url: &str) -> String { pair(url).and_then(|p| p["role"].as_str().map(String::from)).unwrap_or_default() }
/// (index, name, url, alive) of each copy. HTTP is never done with the world locked: the receiver thread needs it.
fn snap(w: &W) -> Vec<(usize, &'static str, String, bool)> { w.lock().unwrap().copies.iter().map(|c| (c.idx, c.name, c.url.clone(), c.alive)).collect() }

// ------------------------------------------------------------------ receiver

fn receiver(o: &Opts, w: W, stop: Arc<AtomicBool>) -> Result<(), String> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).map_err(|e| e.to_string())?;
    s.set_reuse_address(true).ok();
    #[cfg(unix)] s.set_reuse_port(true).ok();
    s.bind(&SocketAddr::from(([0, 0, 0, 0], o.sacn_port)).into()).map_err(|e| format!("sACN receiver on UDP {}: {e}", o.sacn_port))?;
    let sock: UdpSocket = s.into();
    sock.set_read_timeout(Some(Duration::from_millis(100))).ok();
    let iface: Ipv4Addr = o.iface.as_deref().and_then(|i| i.parse().ok()).unwrap_or(Ipv4Addr::UNSPECIFIED);
    for u in &o.universes { let _ = sock.join_multicast_v4(&Ipv4Addr::new(239, 255, (*u >> 8) as u8, (*u & 255) as u8), &iface); }
    let start = w.lock().unwrap().start;
    std::thread::spawn(move || {
        let mut buf = [0u8; 1500];
        while !stop.load(SeqCst) {
            match sock.recv_from(&mut buf) {
                Ok((n, _)) => { let t = start.elapsed().as_secs_f64(); let mut g = w.lock().unwrap(); match sacn::parse(&buf[..n]) { Some(p) => g.rec.ingest(t, &p), None => g.rec.bad_packets += 1 } }
                Err(_) => {}
            }
        }
    });
    Ok(())
}

// ------------------------------------------------------------------ inputs

fn osc_msg(addr: &str, space: &str, level: f32) -> Vec<u8> {
    let pad = |mut v: Vec<u8>| { v.push(0); while v.len() % 4 != 0 { v.push(0); } v };
    let mut b = pad(addr.as_bytes().to_vec());
    b.extend(pad(b",sf".to_vec()));
    b.extend(pad(space.as_bytes().to_vec()));
    b.extend(level.to_be_bytes());
    b
}

fn lasts(url: &str) -> [f64; 3] { let h = http::get(url, "/api/health").ok().map(|r| r.json()).unwrap_or(Value::Null); ["rosstalk", "closures", "osc"].map(|k| h[k]["last"].as_f64().unwrap_or(0.0)) }

fn inputs(o: Arc<Opts>, w: W, stop: Arc<AtomicBool>, quiet_until: Arc<AtomicU64>) {
    let mut tcp: [Option<TcpStream>; 2] = [None, None];
    let mut seen_epoch = [0u32; 2];
    let udp = UdpSocket::bind("0.0.0.0:0").unwrap();
    let mut k = 0usize;
    while !stop.load(SeqCst) {
        for _ in 0..(o.input_every * 10.0) as u32 { if stop.load(SeqCst) { return; } std::thread::sleep(Duration::from_millis(100)); }
        let (now_ms, t) = { let g = w.lock().unwrap(); ((g.now() * 1000.0) as u64, g.now()) };
        if now_ms < quiet_until.load(SeqCst) || t < o.warmup / 2.0 { continue; }
        k += 1;
        let ab = k % 2;
        let targets: Vec<(usize, String, String, u16, u16, u16)> = { let g = w.lock().unwrap(); g.copies.iter().filter(|c| c.alive).map(|c| (c.idx, c.url.clone(), c.host.clone(), c.rt, c.cl, c.osc)).collect() };
        if targets.len() < 2 { continue; }
        let before: Vec<(usize, [f64; 3])> = targets.iter().map(|t| (t.0, lasts(&t.1))).collect();
        let epoch = w.lock().unwrap().epoch;
        for (i, url, host, rt, cl, osc) in &targets {
            // a restarted copy has no connection to us any more: a sender that knows its peer was restarted reconnects
            if seen_epoch[*i] != epoch[*i] { tcp[*i] = None; seen_epoch[*i] = epoch[*i]; }
            // RossTalk (TCP, kept open; reopened after a restart)
            let line = format!("{}\r\n", o.rosstalk[ab]);
            let ok = tcp[*i].as_mut().map_or(false, |s| s.write_all(line.as_bytes()).is_ok());
            if !ok {
                tcp[*i] = std::net::ToSocketAddrs::to_socket_addrs(&format!("{host}:{rt}")).ok().and_then(|mut a| a.next()).and_then(|sa| TcpStream::connect_timeout(&sa, Duration::from_secs(1)).ok());
                if let Some(s) = tcp[*i].as_mut() { let _ = s.write_all(line.as_bytes()); }
            }
            let dest = |p: u16| format!("{host}:{p}");
            let _ = udp.send_to(format!("{} {}\r\n", if ab == 0 { "CLOSE" } else { "OPEN" }, o.closure).as_bytes(), dest(*cl));
            let _ = udp.send_to(&osc_msg("/qlx/gm", &o.space, if ab == 0 { 100.0 } else { 95.0 }), dest(*osc));
            let _ = url;
        }
        // Stream Deck press at whichever copy leads
        let leader = snap(&w).into_iter().filter(|c| c.3).find(|c| role(&c.2) == "leader").map(|c| (c.2, c.1));
        let mut effect = None;
        if let Some((url, name)) = &leader {
            let look = &o.looks[ab];
            let r = http::get(url, &format!("/api/deck/press?do=look&id={look}&kspace={}", o.space));
            std::thread::sleep(Duration::from_millis(300));
            let st = http::get(url, "/api/look").ok().map(|r| r.json());
            let now_look = st.as_ref().and_then(|s| s["state"]["spaces"][&o.space]["look"].as_str().map(String::from));
            effect = Some((name.to_string(), look.clone(), now_look.clone(), r.as_ref().map(|r| r.json()["ok"] == true).unwrap_or(false)));
        }
        std::thread::sleep(Duration::from_millis(1200));
        let after: Vec<(usize, [f64; 3])> = targets.iter().map(|t| (t.0, lasts(&t.1))).collect();
        let mut g = w.lock().unwrap();
        g.input_sent += 4;
        let t = g.now();
        let still_alive: Vec<usize> = g.copies.iter().filter(|c| c.alive).map(|c| c.idx).collect();
        for (i, b) in &before {
            if !still_alive.contains(i) { continue; }
            let a = after.iter().find(|x| x.0 == *i).map(|x| x.1).unwrap_or([0.0; 3]);
            for (n, kind) in ["RossTalk", "closure", "OSC"].iter().enumerate() {
                if a[n] <= b[n] { let m = format!("t={:.0}s copy {}: {kind} not seen", t, if *i == 0 { "A" } else { "B" }); g.input_missed.push(m); }
            }
        }
        if let Some((name, want, got, ok)) = effect {
            if !ok || got.as_deref() != Some(want.as_str()) { g.effect_bad.push(format!("t={:.0}s copy {name}: deck press look {want}: ok={ok} look is {:?}", t, got)); }
        }
    }
}

// ------------------------------------------------------------------ monitor

fn rss_kb(pid: u32) -> Option<u64> {
    std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?.lines().find(|l| l.starts_with("VmRSS:"))?.split_whitespace().nth(1)?.parse().ok()
}

fn monitor(w: W, stop: Arc<AtomicBool>) {
    let mut n = 0u32;
    while !stop.load(SeqCst) {
        for _ in 0..50 { if stop.load(SeqCst) { return; } std::thread::sleep(Duration::from_millis(100)); }
        n += 1;
        let list: Vec<(usize, String, bool, Option<u32>)> = { let g = w.lock().unwrap(); g.copies.iter().map(|c| (c.idx, c.url.clone(), c.alive, c.child.as_ref().map(|ch| ch.id()))).collect() };
        for (i, url, alive, pid) in list {
            if !alive { continue; }
            let r = http::get(&url, "/api/health");
            let mut g = w.lock().unwrap();
            let t = g.now();
            match r {
                Ok(r) => { g.latency_max_ms = g.latency_max_ms.max(r.took.as_secs_f64() * 1000.0); }
                Err(e) => { g.api_errors += 1; if g.notes.len() < 50 { g.notes.push(format!("t={t:.0}s {url}: {e}")); } }
            }
            if let Some(kb) = pid.and_then(rss_kb) { g.rss.push((t, i, kb)); }
            if let Some(c) = g.copies.get_mut(i) { if let Some(ch) = c.child.as_mut() { if let Ok(Some(st)) = ch.try_wait() { c.alive = false; c.child = None; let m = format!("t={t:.0}s copy {} exited by itself ({st})", c.name); g.unexpected_exits.push(m); } } }
        }
        let _ = n;
    }
}

// ------------------------------------------------------------------ failover cycle

fn cid_on_top(w: &W, u: u16) -> Option<(String, u8)> {
    let g = w.lock().unwrap();
    let now = g.now();
    g.rec.live(u, now).into_iter().max_by_key(|(_, p)| *p).map(|(c, p)| (c.to_string(), p))
}

fn failover_cycle(o: &Opts, w: &W, quiet_until: &AtomicU64, n: u32) {
    let u = o.universes[0];
    let hard = n % 2 == 1;
    let t0 = w.lock().unwrap().now();
    let leaders: Vec<usize> = snap(w).into_iter().filter(|c| c.3 && role(&c.2) == "leader").map(|c| c.0).collect();
    let leader_idx = if leaders.len() == 1 { Some(leaders[0]) } else { None };
    quiet_until.store(((t0 + 600.0) * 1000.0) as u64, SeqCst);
    std::thread::sleep(Duration::from_secs(3)); // inputs settle, levels static
    let mut rec = json!({ "n": n, "at_s": t0.round(), "kind": if hard { "hard kill" } else { "graceful stop" }, "ok": true, "problems": [] });
    let bad = |rec: &mut Value, m: String| { rec["ok"] = json!(false); rec["problems"].as_array_mut().unwrap().push(json!(m)); };
    let Some(li) = leader_idx else { bad(&mut rec, "no single leader before the kill".into()); w.lock().unwrap().failovers.push(rec); quiet_until.store(0, SeqCst); return };
    let (lead_cid, lead_pri) = cid_on_top(w, u).unwrap_or_default();
    let pre = { let g = w.lock().unwrap(); g.rec.merged(u, g.now()) };
    let (tk, child, name) = { let mut g = w.lock().unwrap(); let t = g.now(); let c = &mut g.copies[li]; c.alive = false; (t, c.child.take(), c.name) };
    if let Err(e) = stop_copy(o, li, name, child, hard) { bad(&mut rec, e); }
    rec["killed"] = json!(name);
    let sv = 1 - li;
    // wait for the survivor to lead (API) and for it to be on top on the wire
    let (mut t_api, mut t_wire) = (None, None);
    while w.lock().unwrap().now() - tk < 20.0 && (t_api.is_none() || t_wire.is_none()) {
        if t_api.is_none() { let url = snap(w)[sv].2.clone(); if role(&url) == "leader" { t_api = Some(w.lock().unwrap().now() - tk); } }
        if t_wire.is_none() {
            let g = w.lock().unwrap();
            let now = g.now();
            // a live source that is not the old leader, at or above the show priority
            if g.rec.live(u, now).iter().any(|(c, p)| *c != lead_cid && *p >= o.show_priority) { t_wire = Some(now - tk); }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    rec["takeover_api_ms"] = json!(t_api.map(|t| (t * 1000.0).round()));
    rec["takeover_wire_ms"] = json!(t_wire.map(|t| (t * 1000.0).round()));
    for (what, t) in [("API", t_api), ("wire", t_wire)] {
        match t { None => bad(&mut rec, format!("survivor never led on the {what} within 20 s")), Some(t) if t * 1000.0 > o.takeover_ms => bad(&mut rec, format!("takeover on the {what} took {:.0} ms (limit {:.0})", t * 1000.0, o.takeover_ms)), _ => {} }
    }
    std::thread::sleep(Duration::from_secs(2));
    let post = { let g = w.lock().unwrap(); g.rec.merged(u, g.now()) };
    let jumps = pre.iter().zip(post.iter()).filter(|(a, b)| a != b).count();
    rec["slots_changed"] = json!(jumps);
    if jumps > 0 { bad(&mut rec, format!("{jumps} slots on U{u} changed value across the takeover (inputs were paused)")); }
    // restart the killed copy
    let t_re = w.lock().unwrap().now();
    let spec = { let g = w.lock().unwrap(); let c = &g.copies[li]; Copy { name: c.name, idx: c.idx, url: c.url.clone(), host: c.host.clone(), rt: c.rt, cl: c.cl, osc: c.osc, child: None, alive: false } };
    match spawn_copy(o, &spec) {
        Ok(ch) => { let mut g = w.lock().unwrap(); g.copies[li].child = ch; g.copies[li].alive = true; g.epoch[li] += 1; }
        Err(e) => bad(&mut rec, e),
    }
    let mut rejoined = None;
    let url = snap(w)[li].2.clone();
    while w.lock().unwrap().now() - t_re < o.rejoin_s {
        if let Some(p) = pair(&url) { if p["role"] == "follower" && p["peer"]["ok"] == true { rejoined = Some(w.lock().unwrap().now() - t_re); break; } }
        std::thread::sleep(Duration::from_millis(200));
    }
    rec["rejoin_s"] = json!(rejoined.map(|t| (t * 10.0).round() / 10.0));
    if rejoined.is_none() { bad(&mut rec, format!("copy {name} did not come back as follower within {:.0} s", o.rejoin_s)); }
    std::thread::sleep(Duration::from_secs(3));
    // after the restart nobody but the survivor may be at the show priority
    let (top_cid, top_pri) = cid_on_top(w, u).unwrap_or_default();
    rec["leader_cid_before"] = json!(&lead_cid[..lead_cid.len().min(8)]);
    rec["top_after"] = json!(format!("{} @ {}", &top_cid[..top_cid.len().min(8)], top_pri));
    if top_pri < lead_pri { bad(&mut rec, format!("top priority fell to {top_pri} after the restart")); }
    let t_end = w.lock().unwrap().now();
    {
        let mut g = w.lock().unwrap();
        g.windows.push((tk - 4.0, t_end + 3.0));
        g.failovers.push(rec);
    }
    quiet_until.store(((t_end + 3.0) * 1000.0) as u64, SeqCst);
}

// ------------------------------------------------------------------ report

fn finish(o: &Opts, w: &W, secs: f64) -> bool {
    let mut g = w.lock().unwrap();
    let (rate_lo, rate_hi) = (o.rate_lo, o.rate_hi);
    let mut checks: Vec<Check> = vec![];
    let from = o.warmup;
    let windows = g.windows.clone();
    // 1 frame rate, 2 loss, 3 sync, 4 priority
    let mut rate_notes = vec![];
    let (mut bad_rate, mut streams_n) = (0, 0);
    let mut lost = (0u64, 0u64);
    let mut sync_data = std::collections::HashMap::<u16, u64>::new();
    let mut prio_rows = vec![];
    let start = 0.0;
    let mut keys: Vec<_> = g.rec.streams.keys().cloned().collect();
    keys.sort();
    for k in &keys {
        let s = &g.rec.streams[k];
        if s.count < 50 { continue; }
        streams_n += 1;
        let (n, below, above, mn, mean, mx) = sacn::rate_stats(s, start, from, secs - 1.0, &windows, o.hz, rate_lo, rate_hi);
        if n > 0 && (below > 0 || above > 0) { bad_rate += 1; }
        rate_notes.push(format!("{}…/U{} {}: {:.1} fps mean, {:.0}-{:.0} min-max over {n} s; {below} s low, {above} s high; max gap {:.0} ms", &k.0[..6], k.1, s.name, mean, mn, mx, s.max_gap * 1000.0));
        lost.0 += s.lost + s.out_of_order; lost.1 += s.count;
        if s.sync_addr != 0 { *sync_data.entry(s.sync_addr).or_default() += s.count; }
        prio_rows.push(format!("{}…/U{} {}: priorities {:?}", &k.0[..6], k.1, s.name, s.prios));
    }
    checks.push(Check { name: "sACN frame rate", pass: streams_n >= 2 && bad_rate == 0, detail: if streams_n < 2 { format!("only {streams_n} sources seen (need both copies)") } else { format!("{streams_n} streams, {bad_rate} outside {:.0}-{:.0}% of {} Hz; failover windows excluded\n{}", rate_lo * 100.0, rate_hi * 100.0, o.hz, rate_notes.join("\n")) } });
    let pct = if lost.1 == 0 { 100.0 } else { lost.0 as f64 * 100.0 / lost.1 as f64 };
    checks.push(Check { name: "sACN sequence loss", pass: pct <= o.max_loss_pct && lost.1 > 0, detail: format!("{} lost or out of order of {} packets = {:.3}% (limit {}%)", lost.0, lost.1, pct, o.max_loss_pct) });
    let mut sync_ok = true; let mut sync_detail = vec![];
    for (addr, data) in &sync_data {
        let sy = g.rec.syncs.get(addr).copied().unwrap_or((0, 0.0, 0.0));
        if sy.0 == 0 { sync_ok = false; sync_detail.push(format!("sync address {addr}: data advertises it, no sync packets arrived")); }
        else { sync_detail.push(format!("sync address {addr}: {} sync packets, {data} data packets", sy.0)); }
    }
    checks.push(Check { name: "sACN sync", pass: sync_ok, detail: if sync_data.is_empty() { "no source uses a sync address (nothing to check)".into() } else { sync_detail.join("\n") } });
    let dual_total: f64 = g.rec.dual.values().map(|d| d.0).sum();
    let dual_eps: Vec<String> = g.rec.dual.iter().flat_map(|(u, d)| d.1.iter().map(move |e| format!("U{u} t={:.1}s for {:.1}s", e.0, if e.1 < 0.0 { 0.0 } else { e.1 - e.0 }))).take(10).collect();
    checks.push(Check { name: "no two senders at top priority", pass: dual_total < 0.1, detail: format!("{dual_total:.2} s with two live sources sharing the top priority (>= {}) in total{}\n{}", o.show_priority, if dual_eps.is_empty() { "".into() } else { format!("; {}", dual_eps.join("; ")) }, prio_rows.join("\n")) });
    let (unc_total, unc_max) = g.rec.uncovered.values().fold((0.0, 0.0f64), |a, d| (a.0 + d.0, a.1.max(d.1)));
    checks.push(Check { name: "every universe always has a live source", pass: unc_max < 1.0, detail: format!("{unc_total:.1} s uncovered in total, longest {unc_max:.1} s (limit 1.0 s; a receiver holds its last look for 2.5 s)") });
    // failovers
    let fo = g.failovers.clone();
    if o.failover_every > 0.0 {
        let n_bad = fo.iter().filter(|f| f["ok"] != true).count();
        let lines: Vec<String> = fo.iter().map(|f| format!("#{} t={}s {} {}: takeover API {} ms, wire {} ms, rejoin {} s, slots changed {}{}", f["n"], f["at_s"], f["kind"].as_str().unwrap_or(""), f["killed"].as_str().unwrap_or("?"), f["takeover_api_ms"], f["takeover_wire_ms"], f["rejoin_s"], f["slots_changed"], if f["ok"] == true { "".to_string() } else { format!("  FAIL: {}", f["problems"]) })).collect();
        checks.push(Check { name: "failover: takeover, rejoin, no level jump", pass: !fo.is_empty() && n_bad == 0, detail: if fo.is_empty() { "no failover cycle ran (run was too short for --failover-every)".into() } else { format!("{} cycles, {n_bad} failed\n{}", fo.len(), lines.join("\n")) } });
    }
    // inputs
    if o.inputs {
        let miss = g.input_missed.len();
        checks.push(Check { name: "inputs seen by both copies", pass: g.input_sent > 0 && miss == 0, detail: format!("{} simulated RossTalk/closure/OSC/deck sets sent to both copies; {} not seen\n{}", g.input_sent / 4, miss, g.input_missed.iter().take(10).cloned().collect::<Vec<_>>().join("\n")) });
        checks.push(Check { name: "deck press changes the look on the leader", pass: g.effect_bad.is_empty(), detail: if g.effect_bad.is_empty() { "every press landed".into() } else { g.effect_bad.iter().take(10).cloned().collect::<Vec<_>>().join("\n") } });
    }
    // processes
    let rss_detail = { let mut v = vec![]; let mut grow = false; for i in 0..2 { let s: Vec<&(f64, usize, u64)> = g.rss.iter().filter(|r| r.1 == i).collect(); if s.len() > 20 { let early = s[s.len() / 10].2 as f64; let late = s[s.len() - 1].2 as f64; v.push(format!("copy {}: {:.0} MB at 10% of run, {:.0} MB at end", if i == 0 { "A" } else { "B" }, early / 1024.0, late / 1024.0)); if late > early * 1.5 && late - early > 51200.0 { grow = true; } } } (v, grow) };
    checks.push(Check { name: "processes: no unexpected exit, API answers, memory flat", pass: g.unexpected_exits.is_empty() && g.api_errors < 3 && g.latency_max_ms < 2000.0 && !rss_detail.1,
        detail: format!("{} unexpected exits; {} failed API polls; slowest /api/health {:.0} ms (limit 2000)\n{}\n{}{}", g.unexpected_exits.len(), g.api_errors, g.latency_max_ms, g.unexpected_exits.join("\n"), if rss_detail.0.is_empty() { "memory: not sampled (Linux spawn mode only)".to_string() } else { rss_detail.0.join("\n") }, if g.notes.is_empty() { "".into() } else { format!("\n{}", g.notes.iter().take(10).cloned().collect::<Vec<_>>().join("\n")) }) });
    let bp = g.rec.bad_packets;
    if bp > 0 { g.notes.push(format!("{bp} UDP packets on the sACN port were not E1.31")); }
    let all = checks.iter().all(|c| c.pass);
    let mut md = format!("# Q-LX soak report\n\n**{}** · {:.0} min · show {} · universes {:?} · show priority {} · {} Hz expected\n\n| Check | Result |\n| --- | --- |\n", if all { "PASS" } else { "FAIL" }, secs / 60.0, o.show, o.universes, o.show_priority, o.hz);
    for c in &checks { md += &format!("| {} | {} |\n", c.name, if c.pass { "PASS" } else { "FAIL" }); }
    md += "\n";
    for c in &checks { md += &format!("## {} · {}\n\n```\n{}\n```\n\n", c.name, if c.pass { "PASS" } else { "FAIL" }, c.detail); }
    md += "## Wire events\n\n```\n";
    for (t, e) in g.rec.events.iter().take(200) { md += &format!("{t:8.1}s {e}\n"); }
    md += "```\n";
    let js = json!({ "pass": all, "seconds": secs, "checks": checks.iter().map(|c| json!({ "name": c.name, "pass": c.pass, "detail": c.detail })).collect::<Vec<_>>(), "failovers": fo,
        "events": g.rec.events.iter().take(500).map(|(t, e)| json!([t, e])).collect::<Vec<_>>() });
    let _ = std::fs::write(format!("{}.md", o.report), &md);
    let _ = std::fs::write(format!("{}.json", o.report), serde_json::to_string_pretty(&js).unwrap_or_default());
    println!("\n{}", md.split("\n## ").next().unwrap_or(""));
    for c in &checks { if !c.pass { println!("FAIL {}\n{}\n", c.name, c.detail); } }
    println!("Report: {}.md and {}.json", o.report, o.report);
    g.checks = checks;
    all
}

fn main() {
    let o = match opts() { Ok(o) => Arc::new(o), Err(e) => { eprintln!("{e}"); std::process::exit(2) } };
    let start = Instant::now();
    let mk = |idx: usize, name: &'static str, url: String| {
        let host = url.trim_start_matches("http://").split(':').next().unwrap_or("127.0.0.1").to_string();
        let off = idx as u16 * 2;
        let spawned = o.attach.is_none();
        Copy { name, idx, host, url, rt: if spawned { 17788 + off } else { o.rt_port }, cl: if spawned { 17789 + off } else { o.cl_port }, osc: if spawned { 18000 + idx as u16 } else { o.osc_port }, child: None, alive: false }
    };
    let (ua, ub) = match &o.attach { Some((a, b)) => (a.clone(), b.clone()), None => (format!("127.0.0.1:{}", o.base_port), format!("127.0.0.1:{}", o.base_port + 1)) };
    let mut copies = vec![mk(0, "A", ua), mk(1, "B", ub)];
    if o.attach.is_none() {
        for c in &copies { let d = format!("{}/{}", o.workdir, c.name); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).expect("workdir"); std::fs::copy(&o.show, format!("{d}/show.qlx.json")).expect("copy show"); }
        for c in copies.iter_mut() { match spawn_copy(&o, c) { Ok(ch) => { c.child = ch; c.alive = true; } Err(e) => { eprintln!("{e}"); std::process::exit(2); } } }
    } else { for c in copies.iter_mut() { c.alive = true; } }
    let w: W = Arc::new(Mutex::new(World { start, rec: sacn::Recorder::new(&o.universes, o.show_priority, 0.0), copies, checks: vec![], notes: vec![], windows: vec![], failovers: vec![], input_sent: 0,
        input_missed: vec![], effect_bad: vec![], latency_max_ms: 0.0, rss: vec![], unexpected_exits: vec![], api_errors: 0, epoch: [0; 2] }));
    let stop = Arc::new(AtomicBool::new(false));
    if let Err(e) = receiver(&o, w.clone(), stop.clone()) { eprintln!("{e}"); std::process::exit(2); }
    // the pair must form before the clock counts
    let t = Instant::now();
    loop {
        let r: Vec<String> = snap(&w).iter().map(|c| role(&c.2)).collect();
        let ok = r.contains(&"leader".to_string()) && r.contains(&"follower".to_string());
        if ok { break; }
        if t.elapsed().as_secs() > 60 { eprintln!("The pair did not form in 60 s (look in {}/A/log.txt)", o.workdir); stop.store(true, SeqCst); std::process::exit(2); }
        std::thread::sleep(Duration::from_millis(500));
    }
    println!("pair is up: {}", snap(&w).iter().map(|c| format!("{} {} {}", c.1, c.2, role(&c.2))).collect::<Vec<_>>().join(", "));
    { let mut g = w.lock().unwrap(); g.start = Instant::now(); g.rec = sacn::Recorder::new(&o.universes, o.show_priority, 0.0); }
    let quiet = Arc::new(AtomicU64::new(0));
    { let (w, s) = (w.clone(), stop.clone()); std::thread::spawn(move || { while !s.load(SeqCst) { { let mut g = w.lock().unwrap(); let t = g.now(); g.rec.tick(t); } std::thread::sleep(Duration::from_millis(50)); } }); }
    if o.inputs { let (o2, w2, s2, q2) = (o.clone(), w.clone(), stop.clone(), quiet.clone()); std::thread::spawn(move || inputs(o2, w2, s2, q2)); }
    { let (w2, s2) = (w.clone(), stop.clone()); std::thread::spawn(move || monitor(w2, s2)); }
    let can_fail = o.failover_every > 0.0 && (o.attach.is_none() || (o.kill_cmd.iter().all(|c| c.is_some()) && o.start_cmd.iter().all(|c| c.is_some())));
    if o.failover_every > 0.0 && !can_fail { eprintln!("failover cycles off: attach mode needs --kill-cmd-A/-B and --start-cmd-A/-B"); }
    let mut next_fo = o.warmup + o.failover_every.min(o.duration / 2.0).max(o.warmup / 2.0);
    let mut n = 0;
    loop {
        let t = w.lock().unwrap().now();
        if t >= o.duration { break; }
        if can_fail && t >= next_fo && t + 30.0 < o.duration { n += 1; println!("t={t:.0}s failover cycle {n}"); failover_cycle(&o, &w, &quiet, n); next_fo = w.lock().unwrap().now() + o.failover_every; }
        if (t as u64) % 60 == 0 { let g = w.lock().unwrap(); println!("t={:.0}s streams {} failovers {} input misses {} unexpected exits {}", t, g.rec.streams.len(), g.failovers.len(), g.input_missed.len(), g.unexpected_exits.len()); }
        std::thread::sleep(Duration::from_secs(1));
    }
    stop.store(true, SeqCst);
    std::thread::sleep(Duration::from_millis(300));
    let secs = w.lock().unwrap().now();
    let pass = finish(&o, &w, secs);
    if o.attach.is_none() { let mut g = w.lock().unwrap(); for c in g.copies.iter_mut() { if let Some(mut ch) = c.child.take() { let _ = ch.kill(); let _ = ch.wait(); } } }
    std::process::exit(if pass { 0 } else { 1 });
}
