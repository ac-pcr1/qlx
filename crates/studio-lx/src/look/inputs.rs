//! Control-room inputs: RossTalk (TCP), contact closures (UDP) and OSC (UDP). Port of `src/look/triggers.js`,
//! `src/look/osc.js` and `src/inputs.js`. Every line, closure and OSC message lands as the same command in the same
//! trigger log. Lines that need the command parser (`CMD …`, `/qlx/cmd`) are logged as failures until it is ported.

use super::engine::LookEngine;
use serde_json::{json, Map, Value};
use std::io::Read;
use std::net::{TcpListener, UdpSocket};
use std::sync::{Arc, Mutex};
use std::thread;

type Engine = Arc<Mutex<LookEngine>>;

// ---------------------------------------------------------------- RossTalk

pub enum Rt {
    /// Nothing there (a blank line).
    Blank,
    Cmd { cmds: Value, input: String },
    Fail { error: String, input: String },
}

fn is_num(s: &str) -> bool {
    let (a, b) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
    digits(a) && b.map_or(true, digits)
}

/// A number the way JS would print it (50, not 50.0).
fn num(s: &str) -> Value {
    let f: f64 = s.parse().unwrap_or(0.0);
    if f.fract() == 0.0 && f.abs() < 9e15 { json!(f as i64) } else { json!(f) }
}

fn onoff(s: Option<&&str>, default: bool) -> Option<bool> {
    match s {
        None => Some(default),
        Some(x) if x.eq_ignore_ascii_case("on") => Some(true),
        Some(x) if x.eq_ignore_ascii_case("off") => Some(false),
        _ => None,
    }
}

fn space_arg(s: &str) -> String { s.to_lowercase().eq("all").then(|| "all".to_string()).unwrap_or_else(|| s.to_string()) }

/// One RossTalk line to commands. `triggers` is the show's `triggers` object (rosstalk text and GPI maps).
pub fn rosstalk_command(triggers: Option<&Value>, line: &str) -> Rt {
    let text = line.trim_end_matches(['\r', '\n']);
    if text.trim().is_empty() { return Rt::Blank; }
    let sect = |k: &str| triggers.and_then(|t| t.get(k)).and_then(|v| v.as_object());
    if let Some(c) = sect("rosstalk").and_then(|m| m.get(text)).filter(|_| !text.starts_with('_')) {
        return Rt::Cmd { cmds: c.clone(), input: format!("RossTalk \"{text}\"") };
    }
    let t: Vec<&str> = text.split_whitespace().collect();
    let verb = t.first().map(|v| v.to_lowercase()).unwrap_or_default();
    if verb == "gpi" && t.len() == 2 && t[1].bytes().all(|c| c.is_ascii_digit()) {
        let n = t[1].trim_start_matches('0');
        let n = if n.is_empty() { "0" } else { n };
        let input = format!("GPI {n}");
        let m = sect("gpi");
        return match m.and_then(|m| m.get(n).or_else(|| m.get(t[1]))) {
            Some(c) => Rt::Cmd { cmds: c.clone(), input },
            None => Rt::Fail { error: format!("GPI {n} NOT MAPPED"), input },
        };
    }
    let input = format!("RossTalk \"{}\"", text.chars().take(80).collect::<String>());
    let ok = |c: Value| Rt::Cmd { cmds: c, input: input.clone() };
    let bad = Rt::Fail { error: "UNMAPPED".into(), input: input.clone() };
    if text.starts_with(char::is_whitespace) { return bad; }
    let n = t.len();
    let ieq = |i: usize, w: &str| t.get(i).map_or(false, |x| x.eq_ignore_ascii_case(w));
    let time = |i: usize| -> Option<Option<Value>> {
        // optional "TIME t" at index i
        if n == i { Some(None) } else if n == i + 2 && ieq(i, "time") && is_num(t[i + 1]) { Some(Some(num(t[i + 1]))) } else { None }
    };
    match verb.as_str() {
        "look" if n == 3 => ok(json!({ "op": "fire", "space": t[1], "look": t[2] })),
        "take" if n == 2 => ok(json!({ "op": "fire", "look": t[1] })),
        "overlay" if n == 4 && (ieq(3, "on") || ieq(3, "off")) => ok(json!({ "op": "overlay", "space": t[1], "overlay": t[2], "on": ieq(3, "on") })),
        "hit" if n == 3 => ok(json!({ "op": "overlay", "space": t[1], "overlay": t[2], "on": true })),
        "fx" if n == 4 && ieq(2, "all") && ieq(3, "off") => ok(json!({ "op": "fx", "space": t[1], "fx": "all", "on": false })),
        "fx" if (n == 3 || n == 4) => match onoff(t.get(3), true) {
            Some(on) => ok(json!({ "op": "fx", "space": t[1], "fx": t[2], "on": on })),
            None => bad,
        },
        "fxrate" if n >= 4 => {
            let rate = if n == 4 && ieq(3, "reset") { Some(Value::Null) }
                else if n == 5 && (ieq(3, "bpm") || ieq(3, "period")) && is_num(t[4]) { Some(json!({ t[3].to_lowercase(): num(t[4]) })) }
                else if n == 4 && is_num(t[3]) { Some(json!({ "hz": num(t[3]) })) }
                else { None };
            match rate { Some(r) => ok(json!({ "op": "fxrate", "space": t[1], "fx": t[2], "rate": r })), None => bad }
        }
        "bus" if n == 4 && ieq(2, "all") && ieq(3, "off") => ok(json!({ "op": "bus", "space": t[1], "recipe": "all", "on": false })),
        "bus" if (n == 3 || n == 4) => match onoff(t.get(3), true) {
            Some(on) => ok(json!({ "op": "bus", "space": t[1], "recipe": t[2], "on": on })),
            None => bad,
        },
        "fxgm" | "gm" if n >= 3 && is_num(t[2]) => match time(3) {
            Some(tm) => {
                let mut c = json!({ "op": verb, "space": space_arg(t[1]), "level": num(t[2]) });
                if let Some(v) = tm { c["time"] = v; }
                ok(c)
            }
            None => bad,
        },
        "release" if n == 2 => ok(json!({ "op": "release", "space": space_arg(t[1]) })),
        "back" if n == 2 => ok(json!({ "op": "back", "space": space_arg(t[1]) })),
        "safe" | "panic" if n == 2 || n == 3 => match onoff(t.get(2), true) {
            Some(on) => ok(json!({ "op": "panic", "space": space_arg(t[1]), "on": on })),
            None => bad,
        },
        "blackout" | "onair" if n == 2 || n == 3 => match onoff(t.get(2), true) {
            Some(on) => ok(json!({ "op": verb, "space": space_arg(t[1]), "on": on })),
            None => bad,
        },
        _ => bad,
    }
}

/// Run one command or a list of them: the first failure, else the last result.
fn exec_all(e: &mut LookEngine, cmds: &Value, input: &str, by: &str) -> (bool, String, bool) {
    let list: Vec<&Value> = match cmds { Value::Array(a) => a.iter().collect(), c => vec![c] };
    let (mut ok, mut msg, mut ign) = (true, String::new(), false);
    for c in list {
        let r = e.exec_logged(c, input, by);
        (ok, msg, ign) = (r.ok, r.message, r.ignored);
        if !ok { break; }
    }
    (ok, msg, ign)
}

/// `CMD <line>`: the text after it, if the line is one.
fn cmd_text(line: &str) -> Option<&str> {
    let tl = line.trim_start();
    if tl.len() < 4 || !tl.is_char_boundary(3) || !tl[..3].eq_ignore_ascii_case("cmd") { return None; }
    let rest = &tl[3..];
    let t = rest.trim_start();
    (t.len() < rest.len() && !t.is_empty()).then_some(t)
}

pub fn handle_rosstalk(engine: &Engine, doc: &Mutex<Value>, hook: Option<CmdHook>, line: &str, by: &str) -> Option<Value> {
    if let (Some(h), Some(text)) = (&hook, cmd_text(line)) { return Some(h("rosstalk", text, None, "run", &format!("rosstalk|{line}"))); }
    let triggers = doc.lock().unwrap().get("triggers").cloned();
    let mut e = engine.lock().unwrap();
    e.wire = Some((format!("rosstalk|{line}"), 0));
    let r = rosstalk_inner(&mut e, triggers, line, by);
    e.wire = None;
    r
}

fn rosstalk_inner(e: &mut LookEngine, triggers: Option<Value>, line: &str, by: &str) -> Option<Value> {
    let tl = line.trim_start();
    if tl.len() >= 4 && tl.is_char_boundary(4) && tl[..4].eq_ignore_ascii_case("cmd ") {
        e.log_fail(&format!("RossTalk \"{}\"", line.chars().take(80).collect::<String>()), by, "CMD NEEDS THE COMMAND PARSER");
        return Some(json!({ "ok": false, "message": "CMD NEEDS THE COMMAND PARSER" }));
    }
    match rosstalk_command(triggers.as_ref(), line) {
        Rt::Blank => None,
        Rt::Fail { error, input } => { e.log_fail(&input, by, &error); Some(json!({ "ok": false, "message": error })) }
        Rt::Cmd { cmds, input } => { let (ok, m, _) = exec_all(e, &cmds, &input, by); Some(json!({ "ok": ok, "message": m })) }
    }
}

/// A contact closure: CLOSE n fires the mapped command; OPEN n fires its onOpen if it has one.
pub fn handle_closure(engine: &Engine, doc: &Mutex<Value>, n: u64, open: bool, by: &str) -> Value {
    let map = doc.lock().unwrap().get("triggers").and_then(|t| t.get("closures")).and_then(|c| c.get(n.to_string())).cloned();
    let input = format!("Closure {n} {}", if open { "open" } else { "close" });
    let mut e = engine.lock().unwrap();
    let Some(map) = map else { e.log_fail(&input, by, "NOT MAPPED"); return json!({ "ok": false, "message": "NOT MAPPED" }) };
    e.wire = Some((format!("closure|{n}|{}", if open { "open" } else { "close" }), 0));
    let out = if open {
        match map.get("onOpen") {
            Some(c) => { let (ok, m, _) = exec_all(&mut e, c, &input, by); json!({ "ok": ok, "message": m }) }
            None => json!({ "ok": true, "ignored": true }),
        }
    } else {
        let (ok, m, _) = exec_all(&mut e, &map, &input, by);
        json!({ "ok": ok, "message": m })
    };
    e.wire = None;
    out
}

// ---------------------------------------------------------------- OSC

fn pad4(n: usize) -> usize { (n + 3) & !3 }

fn read_string(buf: &[u8], at: usize) -> Result<(String, usize), String> {
    let end = buf[at.min(buf.len())..].iter().position(|&b| b == 0).map(|p| p + at).ok_or("OSC string not terminated")?;
    Ok((String::from_utf8_lossy(&buf[at..end]).into_owned(), pad4(end + 1)))
}

fn be4(buf: &[u8], at: usize) -> Result<[u8; 4], String> { buf.get(at..at + 4).and_then(|s| s.try_into().ok()).ok_or_else(|| "OSC packet too short".to_string()) }

fn float(f: f64) -> Value { if f.is_finite() && f.fract() == 0.0 && f.abs() < 9e15 { json!(f as i64) } else { json!(f) } }

/// Bundles inside bundles, at most this deep: one packet has room for thousands, more than the stack holds.
const MAX_BUNDLE_DEPTH: usize = 16;

/// A packet to `(address, args)` messages. A bundle is unpacked in order.
pub fn decode_osc(buf: &[u8]) -> Result<Vec<(String, Vec<Value>)>, String> { decode_osc_at(buf, 0) }

fn decode_osc_at(buf: &[u8], depth: usize) -> Result<Vec<(String, Vec<Value>)>, String> {
    if buf.is_empty() { return Ok(vec![]); }
    if buf.len() >= 8 && &buf[..8] == b"#bundle\0" {
        if depth >= MAX_BUNDLE_DEPTH { return Err("OSC bundles nested too deep".into()); }
        let mut out = vec![];
        let mut at = 16;
        while at + 4 <= buf.len() {
            let n = i32::from_be_bytes(be4(buf, at)?);
            at += 4;
            if n <= 0 || at + n as usize > buf.len() { return Err("bad OSC bundle element".into()); }
            out.extend(decode_osc_at(&buf[at..at + n as usize], depth + 1)?);
            at += n as usize;
        }
        return Ok(out);
    }
    let (address, mut at) = read_string(buf, 0)?;
    if !address.starts_with('/') { return Err("not an OSC message".into()); }
    let mut args = vec![];
    if at < buf.len() {
        let (tags, a) = read_string(buf, at)?;
        at = a;
        for t in tags.chars().skip(1) {
            match t {
                's' => { let (s, a) = read_string(buf, at)?; args.push(json!(s)); at = a; }
                'i' => { args.push(json!(i32::from_be_bytes(be4(buf, at)?))); at += 4; }
                'f' => { args.push(float(f32::from_be_bytes(be4(buf, at)?) as f64)); at += 4; }
                'd' => { let b: [u8; 8] = buf.get(at..at + 8).and_then(|s| s.try_into().ok()).ok_or("OSC packet too short")?; args.push(float(f64::from_be_bytes(b))); at += 8; }
                'T' => args.push(json!(true)),
                'F' => args.push(json!(false)),
                'N' => args.push(Value::Null),
                o => return Err(format!("OSC type \"{o}\" not supported")),
            }
        }
    }
    Ok(vec![(address, args)])
}

/// Encode one message: strings, integers, floats (tests, and a reply if ever wanted).
pub fn encode_osc(address: &str, args: &[Value]) -> Vec<u8> {
    fn s(out: &mut Vec<u8>, x: &str) { out.extend(x.as_bytes()); out.push(0); while out.len() % 4 != 0 { out.push(0); } }
    let mut out = vec![];
    s(&mut out, address);
    let tags: String = std::iter::once(',').chain(args.iter().map(|a| match a { Value::String(_) => 's', Value::Number(n) if n.is_i64() => 'i', _ => 'f' })).collect();
    s(&mut out, &tags);
    for a in args {
        match a {
            Value::String(x) => s(&mut out, x),
            Value::Number(n) if n.is_i64() => out.extend((n.as_i64().unwrap() as i32).to_be_bytes()),
            o => out.extend((o.as_f64().unwrap_or(0.0) as f32).to_be_bytes()),
        }
    }
    out
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => !matches!(s.to_lowercase().as_str(), "0" | "off" | "false" | "no"),
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        _ => true,
    }
}
fn s_of(v: &Value) -> String { v.as_str().map(String::from).unwrap_or_else(|| v.to_string()) }
fn n_of(v: &Value) -> Value { v.as_f64().or_else(|| v.as_str().and_then(|x| x.trim().parse().ok())).map_or(Value::Null, float) }

pub enum Osc {
    /// `/qlx/cmd[/edit] [space] <line>`: a typed line for the command bar.
    Line { line: String, space: Option<String>, mode: &'static str },
    Cmd(Value),
    Err(String),
}

/// One OSC message to a command, or why not.
pub fn osc_request(address: &str, a: &[Value]) -> Osc {
    let lower = address.to_lowercase();
    let parts: Vec<&str> = lower.split('/').filter(|p| !p.is_empty()).collect();
    if parts.first() != Some(&"qlx") { return Osc::Err(format!("NOT A QLX ADDRESS {address}")); }
    let verb = parts.get(1).copied().unwrap_or("");
    if verb == "cmd" {
        let mode = if parts.get(2) == Some(&"edit") { "edit" } else { "run" };
        let strs: Vec<String> = a.iter().map(qlx_cli::util::js_str).collect();
        return match strs.len() { 0 => Osc::Err("NO COMMAND LINE".into()), 1 => Osc::Line { line: strs[0].clone(), space: None, mode }, _ => Osc::Line { line: strs[1..].join(" "), space: Some(strs[0].clone()), mode } };
    }
    let s0 = a.first().filter(|v| !v.is_null()).map(s_of);
    let all = || s0.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "all".into());
    let on = || truthy(a.get(1));
    let need = |what: &str| Osc::Err(what.into());
    match verb {
        "fire" => match &s0 { Some(l) if !l.is_empty() => {
            let mut c = json!({ "op": "fire", "look": l });
            if let Some(f) = a.get(1).filter(|v| !v.is_null()) { c["fade"] = n_of(f); }
            Osc::Cmd(c)
        } _ => need("WHICH LOOK?") },
        "overlay" => match &s0 { Some(o) if !o.is_empty() => Osc::Cmd(json!({ "op": "overlay", "overlay": o, "on": on() })), _ => need("WHICH OVERLAY?") },
        "fx" => match &s0 { Some(o) if !o.is_empty() => Osc::Cmd(json!({ "op": "fx", "fx": o, "on": on() })), _ => need("WHICH FX?") },
        "bus" => match &s0 { Some(o) if !o.is_empty() => Osc::Cmd(json!({ "op": "bus", "recipe": o, "on": on() })), _ => need("WHICH BUS RECIPE?") },
        "busoff" => Osc::Cmd(json!({ "op": "bus", "space": all(), "recipe": "all", "on": false })),
        "fxgm" if a.len() >= 2 => Osc::Cmd(json!({ "op": "fxgm", "space": s0, "level": n_of(&a[1]) })),
        "fxgm" => need("FXGM NEEDS SPACE AND LEVEL"),
        "release" => Osc::Cmd(json!({ "op": "release", "space": all() })),
        "back" => Osc::Cmd(json!({ "op": "back", "space": all() })),
        "safe" => Osc::Cmd(json!({ "op": "panic", "space": all(), "on": on() })),
        "onair" => Osc::Cmd(json!({ "op": "onair", "space": all(), "on": on() })),
        "gm" if a.len() >= 2 => Osc::Cmd(json!({ "op": "gm", "space": s0, "level": n_of(&a[1]) })),
        "gm" => need("GM NEEDS SPACE AND LEVEL"),
        _ => Osc::Err(format!("UNKNOWN OSC {address}")),
    }
}

pub fn handle_osc(engine: &Engine, hook: Option<CmdHook>, buf: &[u8], by: &str) -> Vec<Value> {
    let msgs = match decode_osc(buf) {
        Ok(m) => m,
        Err(e) => {
            engine.lock().unwrap().log_fail("OSC (bad packet)", by, &e.to_uppercase());
            return vec![json!({ "ok": false, "message": e })];
        }
    };
    msgs.into_iter().map(|(address, args)| {
        let input: String = format!("OSC {address}{}", if args.is_empty() { String::new() } else { format!(" {}", args.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" ")) }).chars().take(120).collect();
        let req = osc_request(&address, &args);
        if let (Osc::Line { line, space, mode }, Some(h)) = (&req, &hook) { return h("osc", line, space.as_deref(), mode, &format!("osc|{}", crate::util::b64_encode(buf))); }
        let mut e = engine.lock().unwrap();
        match req {
            Osc::Err(m) => { e.log_fail(&input, by, &m); json!({ "ok": false, "message": m }) }
            Osc::Line { .. } => { e.log_fail(&input, by, "CMD NEEDS THE COMMAND PARSER"); json!({ "ok": false, "message": "CMD NEEDS THE COMMAND PARSER" }) }
            Osc::Cmd(c) => { e.wire = Some((format!("osc|{}", crate::util::b64_encode(buf)), 0)); let r = e.exec_logged(&c, &input, by); e.wire = None; json!({ "ok": r.ok, "message": r.message }) }
        }
    }).collect()
}

// ---------------------------------------------------------------- listeners

/// Ports to listen on: None = off, Some(0) = any free port (tests).
#[derive(Clone, Copy, Default, Debug)]
pub struct InputPorts {
    pub rosstalk: Option<u16>,
    pub closures: Option<u16>,
    pub osc: Option<u16>,
}

/// What the listeners report (Node `health.rosstalk` and friends), and the ports they ended up on.
/// Runs a typed line on a command bar: (sender, line, space, mode "run" | "edit", the wire key both copies of a pair share).
pub type CmdHook = Arc<dyn Fn(&str, &str, Option<&str>, &str, &str) -> Value + Send + Sync>;

pub struct Inputs {
    pub bound: InputPorts,
    pub health: Mutex<Map<String, Value>>,
    hook: Mutex<Option<CmdHook>>,
}

impl Inputs {
    pub fn off() -> Arc<Self> { Arc::new(Self { bound: InputPorts::default(), health: Mutex::new(Map::new()), hook: Mutex::new(None) }) }
    pub fn set_hook(&self, h: CmdHook) { *self.hook.lock().unwrap() = Some(h); }
    fn hook(&self) -> Option<CmdHook> { self.hook.lock().unwrap().clone() }
    fn set(&self, k: &str, f: impl FnOnce(&mut Value)) {
        let mut h = self.health.lock().unwrap();
        if let Some(v) = h.get_mut(k) { f(v) }
    }
}

fn now_ms() -> f64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0).floor() }

fn udp(port: u16) -> std::io::Result<UdpSocket> {
    let s = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, None)?;
    s.set_reuse_address(true)?;
    s.bind(&std::net::SocketAddr::from(([0, 0, 0, 0], port)).into())?;
    Ok(s.into())
}

/// Start the listeners. A port that will not bind is reported in health and logged, not fatal (Node does the same).
pub fn start(ports: InputPorts, engine: Engine, doc: Arc<Mutex<Value>>) -> Arc<Inputs> {
    let mut bound = InputPorts::default();
    let mut health = Map::new();
    let mut tcp: Option<TcpListener> = None;
    let (mut cc, mut os): (Option<UdpSocket>, Option<UdpSocket>) = (None, None);
    if let Some(p) = ports.rosstalk {
        let mut h = json!({ "port": p, "clients": 0, "last": null, "lastText": null, "listening": false });
        match TcpListener::bind(("0.0.0.0", p)) {
            Ok(l) => { bound.rosstalk = l.local_addr().ok().map(|a| a.port()); h["port"] = json!(bound.rosstalk); h["listening"] = json!(true); tcp = Some(l); }
            Err(e) => { h["error"] = json!(e.to_string()); eprintln!("RossTalk {p}: {e}"); }
        }
        health.insert("rosstalk".into(), h);
    }
    if let Some(p) = ports.closures {
        let mut h = json!({ "port": p, "last": null, "listening": false });
        match udp(p) {
            Ok(s) => { bound.closures = s.local_addr().ok().map(|a| a.port()); h["port"] = json!(bound.closures); h["listening"] = json!(true); cc = Some(s); }
            Err(e) => { h["error"] = json!(e.to_string()); eprintln!("closures {p}: {e}"); }
        }
        health.insert("closures".into(), h);
    }
    if let Some(p) = ports.osc {
        let mut h = json!({ "port": p, "last": null, "listening": false });
        match udp(p) {
            Ok(s) => { bound.osc = s.local_addr().ok().map(|a| a.port()); h["port"] = json!(bound.osc); h["listening"] = json!(true); os = Some(s); }
            Err(e) => { h["error"] = json!(e.to_string()); eprintln!("OSC {p}: {e}"); }
        }
        health.insert("osc".into(), h);
    }
    let me = Arc::new(Inputs { bound, health: Mutex::new(health), hook: Mutex::new(None) });

    if let Some(l) = tcp {
        let (me, engine, doc) = (me.clone(), engine.clone(), doc.clone());
        thread::spawn(move || {
            for s in l.incoming().flatten() {
                let (me, engine, doc) = (me.clone(), engine.clone(), doc.clone());
                thread::spawn(move || rosstalk_client(s, &me, &engine, &doc));
            }
        });
    }
    if let Some(s) = cc {
        let (me, engine, doc) = (me.clone(), engine.clone(), doc.clone());
        thread::spawn(move || {
            let mut buf = [0u8; 512];
            while let Ok((n, from)) = s.recv_from(&mut buf) {
                let text = String::from_utf8_lossy(&buf[..n]).trim().to_string();
                let t: Vec<&str> = text.split_whitespace().collect();
                if t.len() != 2 || !t[1].bytes().all(|c| c.is_ascii_digit()) || !(t[0].eq_ignore_ascii_case("close") || t[0].eq_ignore_ascii_case("open")) { continue; }
                let Ok(num) = t[1].parse::<u64>() else { continue };
                me.set("closures", |h| h["last"] = json!(now_ms()));
                handle_closure(&engine, &doc, num, t[0].eq_ignore_ascii_case("open"), &format!("closure {}", from.ip()));
            }
        });
    }
    if let Some(s) = os {
        let (me, engine) = (me.clone(), engine.clone());
        thread::spawn(move || {
            let mut buf = vec![0u8; 65536];
            while let Ok((n, from)) = s.recv_from(&mut buf) {
                me.set("osc", |h| h["last"] = json!(now_ms()));
                handle_osc(&engine, me.hook(), &buf[..n], &format!("osc {}", from.ip()));
            }
        });
    }
    me
}

/// `POST /x HTTP/1.1`: a browser's request line, never RossTalk.
fn is_http_request(line: &str) -> bool {
    let mut w = line.split_whitespace().rev();
    w.next().map_or(false, |v| v.starts_with("HTTP/1.")) && w.count() >= 2
}

fn rosstalk_client(mut s: std::net::TcpStream, me: &Inputs, engine: &Engine, doc: &Mutex<Value>) {
    let by = format!("rosstalk {}", s.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default());
    me.set("rosstalk", |h| h["clients"] = json!(h["clients"].as_i64().unwrap_or(0) + 1));
    let mut buf: Vec<u8> = vec![];
    let mut chunk = [0u8; 4096];
    'conn: while let Ok(n) = s.read(&mut chunk) {
        if n == 0 { break; }
        buf.extend(&chunk[..n]);
        if buf.len() > 65536 { break; }
        while let Some(i) = buf.iter().position(|&b| b == b'\n' || b == b'\r') {
            let crlf = buf[i] == b'\r' && buf.get(i + 1) == Some(&b'\n');
            let line = String::from_utf8_lossy(&buf[..i]).into_owned();
            buf.drain(..i + if crlf { 2 } else { 1 });
            if line.trim().is_empty() { continue; }
            // A web page can POST to any port, and the lines of its body would run as commands.
            if is_http_request(&line) {
                engine.lock().unwrap().log_fail("RossTalk (web request)", &by, "NOT ROSSTALK \u{b7} CLOSED");
                break 'conn;
            }
            me.set("rosstalk", |h| { h["last"] = json!(now_ms()); h["lastText"] = json!(line.chars().take(80).collect::<String>()); });
            handle_rosstalk(engine, doc, me.hook(), &line, &by);
            if buf.len() > 65536 { break 'conn; }
        }
    }
    me.set("rosstalk", |h| h["clients"] = json!(h["clients"].as_i64().unwrap_or(1) - 1));
}
