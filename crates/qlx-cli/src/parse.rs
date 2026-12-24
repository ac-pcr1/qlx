//! One line of text to commands (port of `src/look/cli/parse.js`; the comment block at the top of that file is the
//! grammar). `parse(line, ctx, show)` gives `{ ok, message?, echo, commands, selection?, open?, space?, force, help?,
//! go?, incomplete?, at? }`, the same JSON as the Node parser.
use crate::aliases::alias;
use crate::help::{find_topic, help_for};
use crate::pages::{is_page_verb, resolve_page, Hit};
use crate::print::{object_text, print_command, print_targets, PCtx};
use crate::targets::expand_targets;
use crate::token::{tokenize, Tokens};
use crate::util::{addr, is_id, is_int, is_num, is_signed, is_signed_percent, js_num, js_str, name_key, norm, num, parse_num, parse_signed, range};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::sync::OnceLock;

/// What the bar knows: its space and mode, the sticky selection, the open object, the panel's mode.
#[derive(Clone, Debug, Default)]
pub struct Ctx { pub space: String, pub mode: String, pub selection: Vec<String>, pub open: Option<(String, String)>, pub ui: Option<String> }

struct Fail(String);
type R<T> = Result<T, Fail>;
fn fail<T>(m: impl Into<String>) -> R<T> { Err(Fail(m.into())) }

const PARAMS: [&str; 14] = ["intensity", "cct", "tint", "hue", "sat", "x", "y", "red", "green", "blue", "white", "amber", "lime", "strobe"];
fn param_words() -> &'static HashSet<String> {
    static P: OnceLock<HashSet<String>> = OnceLock::new();
    P.get_or_init(|| PARAMS.iter().filter(|p| !["intensity", "x", "y"].contains(p)).map(|p| p.to_uppercase()).collect())
}
fn range_of(p: &str) -> (f64, f64) {
    match p { "intensity" => (0.0, 100.0), "cct" => (1000.0, 20000.0), "tint" => (-100.0, 100.0), "hue" => (0.0, 360.0), "sat" => (0.0, 100.0), "x" => (0.0, 0.8), "y" => (0.0, 0.9), _ => (0.0, 100.0) }
}
const KEYWORDS: &[&str] = &["CH", "GROUP", "FIX", "THRU", "AT", "FULL", "OUT", "TIME", "XY", "CP", "IP", "PR", "PALETTE", "RECORD", "UPDATE", "REPLACE", "STAGE", "ONLY",
    "LOOK", "OVERLAY", "FX", "TAKE", "BACK", "RELEASE", "ALL", "SAFE", "GM", "FXGM", "BUS", "KILL", "BLACKOUT", "ONAIR", "OFF", "CLEAR", "DELETE", "COPY", "MOVE", "UNDO", "REDO", "TO", "LABEL",
    "RATE", "BPM", "PERIOD", "RESET", "SPACE", "PROGRAMMER", "MANUAL", "HELP", "DELAY", "TAG", "ARCHIVE", "UNARCHIVE", "AS", "PRIORITY", "LTP", "HTP", "IN", "EXCLUSIVE", "HIT",
    "RETRIGGER", "RESTART", "IGNORE", "STACK", "WAVE", "CHASE", "RANDOM", "PARAM", "SHAPE", "SINE", "TRIANGLE", "SQUARE", "RAMP", "SAW", "LOW", "HIGH",
    "SIZE", "SPREAD", "ORDER", "FORWARD", "REVERSE", "DIRECTION", "BOUNCE", "FADE", "SMOOTH", "SEED", "DURATION", "LOOP", "ONTAKE", "STOP", "KEEP",
    "STEPS", "INTENSITY", "HOME", "PROFILE", "DEFAULT", "TALENT", "NONE", "PLACE", "RESTORE", "DISCARD", "STATE", "POSITION", "IMPORT"];
fn known() -> &'static HashSet<String> {
    static K: OnceLock<HashSet<String>> = OnceLock::new();
    K.get_or_init(|| {
        let mut s: HashSet<String> = KEYWORDS.iter().map(|x| x.to_string()).collect();
        s.extend(alias().keys().map(|k| k.to_uppercase()));
        s.extend(param_words().iter().cloned());
        s.insert("INTENSITY".into());
        for w in ["WAVE", "CHASE", "RANDOM"] { s.insert(w.into()); }
        s
    })
}
const ROLE_WORDS: [&str; 4] = ["KEY", "FILL", "BACK", "SIDE"];
/// A talent position of this space, by id or name.
fn position_id(space: &Value, r: &str) -> Option<String> {
    let all = space["talentPositions"].as_object()?;
    let list: Vec<(&String, &Value)> = all.iter().filter(|(k, _)| !k.starts_with('_')).collect();
    by_name(&list, r, |(id, p)| [Some(id.as_str()), p["name"].as_str()]).map(|(id, _)| id.clone())
}
const FX_TYPE_WORDS: [&str; 3] = ["WAVE", "CHASE", "RANDOM"];
fn pal_kind(k: &str) -> Option<&'static str> { match k { "CP" => Some("color"), "IP" => Some("intensity"), "PR" => Some("all"), _ => None } }
fn sect(kind: &str) -> &'static str { match kind { "look" => "looks", "overlay" => "overlays", _ => "fx" } }

fn word_of(tok: &str) -> String { let u = tok.to_uppercase(); alias().get(&u).cloned().unwrap_or(u) }

// ---- finding things by what was typed ----
fn find_in(section: &Value, r: &str, by_number: bool, extra: Option<&str>) -> Option<String> {
    let list: Vec<&Value> = section.as_object().map(|o| o.values().collect()).unwrap_or_default();
    if by_number && is_num(r) {
        let n = parse_num(r);
        if let Some(h) = list.iter().find(|o| o["number"].as_f64() == Some(n)) { return h["id"].as_str().map(String::from); }
    }
    if section.get(r).is_some() { return Some(r.to_string()); }
    let lo = r.to_lowercase();
    if let Some(h) = list.iter().find(|o| o["id"].as_str().map_or(false, |i| i.to_lowercase() == lo)) { return h["id"].as_str().map(String::from); }
    by_name(&list, r, |o| [o["name"].as_str(), extra.and_then(|x| o[x].as_str())]).and_then(|o| o["id"].as_str().map(String::from))
}
/// The item a typed name means: the name as typed (any case), else the same letters and digits (`name_key`), else the
/// one name that is the same with every gap closed (Cam12 for "Cam 1-2").
fn by_name<'a, T: Copy, const N: usize>(list: &[T], r: &str, names: impl Fn(T) -> [Option<&'a str>; N]) -> Option<T> {
    let typed = r.trim_matches('"').trim().to_lowercase();
    let key = name_key(r);
    let find = |f: &dyn Fn(&str) -> bool| list.iter().copied().find(|x| names(*x).iter().flatten().any(|n| f(n)));
    let closed = !key.is_empty() && norm(r) == key;
    find(&|n| !typed.is_empty() && n.trim().to_lowercase() == typed).or_else(|| find(&|n| !key.is_empty() && name_key(n) == key)).or_else(|| {
        let mut hits = list.iter().copied().filter(|x| closed && names(*x).iter().flatten().any(|n| norm(n) == key));
        hits.next().filter(|_| hits.next().is_none())
    })
}
fn free_id(section: &Value, base: &str) -> String {
    if section.get(base).is_none() { return base.to_string(); }
    let mut n = 2; while section.get(format!("{base}-{n}")).is_some() { n += 1; }
    format!("{base}-{n}")
}
fn find_library(section: &Value, r: &str, space: &str) -> Option<String> {
    if is_num(r) {
        let n = parse_num(r);
        return section.as_object().and_then(|o| o.values().find(|x| x["space"].as_str() == Some(space) && x["number"].as_f64() == Some(n))).and_then(|x| x["id"].as_str().map(String::from));
    }
    // An id is one item in the whole show. A name may be used in every space: this space's comes first.
    let has_id = section.as_object().map_or(false, |o| o.keys().any(|k| k.to_lowercase() == r.to_lowercase()));
    if !has_id {
        let here: Vec<&Value> = section.as_object().map(|o| o.values().filter(|x| x["space"].as_str() == Some(space)).collect()).unwrap_or_default();
        if let Some(x) = by_name(&here, r, |o| [o["name"].as_str()]) { return x["id"].as_str().map(String::from); }
    }
    find_in(section, r, false, None)
}
fn find_palette(show: &Value, kind: &str, n: f64) -> Option<String> {
    show["presets"].as_object().and_then(|o| o.values().find(|p| p["number"].as_f64() == Some(n) && p["palette"].as_str().unwrap_or("all") == kind)).and_then(|p| p["id"].as_str().map(String::from))
}
fn max_channel(show: &Value) -> f64 {
    show["fixtures"].as_object().map_or(0.0, |o| o.keys().fold(0.0, |m, id| if is_int(id) && id.parse::<f64>().unwrap_or(0.0) > m { id.parse().unwrap_or(0.0) } else { m }))
}
fn addressed<'a>(show: &'a Value, space: &str, keep: &dyn Fn(f64) -> bool) -> Vec<&'a Value> {
    let all: Vec<&Value> = show["fixtures"].as_object().map(|o| o.values().filter(|f| !is_int(f["id"].as_str().unwrap_or("")) && f["address"].as_f64().map_or(false, |a| a.is_finite() && keep(a))).collect()).unwrap_or_default();
    let local: Vec<&Value> = all.iter().copied().filter(|f| f["space"].as_str() == Some(space)).collect();
    if local.is_empty() { all } else { local }
}
fn max_address(show: &Value, space: &str) -> f64 { addressed(show, space, &|_| true).iter().fold(0.0, |m, f| m.max(f["address"].as_f64().unwrap_or(0.0))) }
fn s(v: &Value) -> &str { v.as_str().unwrap_or("") }

struct Obj { kind: String, id: String, number: Option<Value>, palette: Option<String>, is_new: bool }

struct P<'a> {
    show: &'a Value, ctx: &'a Ctx,
    tokens: Vec<String>, spans: Vec<(usize, Option<usize>)>, text: String,
    i: usize, past_end: bool, force: bool, bangs: usize,
    space: String, layer: String,
    /// Display name of a look or overlay being created from a multi-word or punctuated name (RECORD LOOK Night Wash).
    new_name: Option<String>,
}

impl<'a> P<'a> {
    fn peek(&self, k: usize) -> Option<&str> { self.tokens.get(self.i + k).map(|x| x.as_str()) }
    fn pw(&self) -> Option<String> { self.peek(0).map(word_of) }
    fn pw_is(&self, w: &str) -> bool { self.pw().as_deref() == Some(w) }
    fn next(&mut self) -> Option<String> { if self.i >= self.tokens.len() { self.past_end = true; } let t = self.tokens.get(self.i).cloned(); self.i += 1; t }
    fn end(&self) -> bool { self.i >= self.tokens.len() }
    /// The words up to the next of `stops` (or the end), joined: a name with spaces in it. The first word is always
    /// taken, so a group called Fill or Back can be named; quote a name with such a word later in it.
    fn words_until(&mut self, stops: &[&str]) -> Option<String> {
        let mut words = vec![];
        while let Some(t) = self.peek(0) {
            if !words.is_empty() && stops.contains(&t.to_uppercase().as_str()) { break; }
            words.push(t.trim_matches('"').to_string());
            self.i += 1;
        }
        if words.is_empty() { self.past_end |= self.end(); return None; }
        Some(words.join(" "))
    }
    fn rest(&self) -> String { self.tokens.get(self.i..).map(|t| t.join(" ")).unwrap_or_default() }
    fn peek1_is(&self, w: &str) -> bool { self.peek(1).map_or(false, |t| t.to_uppercase() == w) }

    fn glued_label(&mut self) -> bool {
        let Some(t) = self.peek(0).map(String::from) else { return false };
        let mut ch = t.chars();
        if !(matches!(ch.next(), Some('l') | Some('L')) && ch.next().map_or(false, |c| !c.is_whitespace())) { return false; }
        let Some(sp) = self.spans.get(self.i).copied() else { return false };
        let u = t.to_uppercase();
        if known().contains(&u) || known().iter().any(|k| k.starts_with(&u)) { return false; }
        let at = sp.0 + 1;
        let utf16: Vec<u16> = self.text.encode_utf16().collect();
        let tail = String::from_utf16_lossy(&utf16[at.min(utf16.len())..]);
        let raw: Vec<String> = tail.split_whitespace().map(String::from).collect();
        let tlen = utf16.len();
        self.tokens.truncate(self.i); self.spans.truncate(self.i);
        self.tokens.push("LABEL".into()); self.spans.push((at - 1, Some(at)));
        for r in raw { self.tokens.push(r); self.spans.push((at, Some(tlen))); }
        true
    }

    fn out(&self, mut c: Vec<Value>) -> Value {
        // A look change ends effects over the look's fade; `!!` cuts them.
        if self.bangs >= 2 {
            for cmd in c.iter_mut().filter(|x| matches!(x["op"].as_str(), Some("fire" | "back" | "release"))) {
                cmd["cutFx"] = json!(true);
            }
        }
        let commands: Vec<Value> = if self.force {
            c.into_iter().map(|mut cmd| {
                if cmd["op"] != "fx" || cmd["on"] != false { return cmd; }
                cmd["cut"] = json!(true);
                if self.bangs >= 2 && cmd["fx"] == "all" { cmd["space"] = json!("all"); cmd["stopAll"] = json!(true); }
                cmd
            }).collect()
        } else { c };
        let pc = PCtx { space: Some(&self.ctx.space), mode: &self.ctx.mode };
        let echo = commands.iter().map(|x| print_command(self.show, x, &pc)).collect::<Vec<_>>().join("; ");
        json!({ "ok": true, "force": self.force, "commands": commands, "echo": echo })
    }

    // ---- numbers ----
    fn level_tok(&self, tok: Option<&str>, allow_rel: bool) -> R<Value> {
        let u = tok.map(word_of);
        if u.as_deref() == Some("FULL") { return Ok(json!(100)); }
        if u.as_deref() == Some("OUT") { return Ok(json!(0)); }
        if let Some(t) = tok {
            if let Some(body) = t.strip_suffix('%') {
                if is_num(body) { let v = parse_num(body); if v > 100.0 { return fail(format!("BAD LEVEL {t}")); } return Ok(num(v)); }
            }
            if is_num(t) { let v = parse_num(t); if v > 100.0 { return fail(format!("BAD LEVEL {t}")); } return Ok(num(v)); }
            if allow_rel && is_signed(t) { return Ok(json!({ "rel": num(parse_signed(t)) })); }
            if allow_rel && is_signed_percent(t) {
                let p = parse_signed(&t[..t.len() - 1]);
                if p.is_finite() { return Ok(json!({ "relPercent": num(if p == 0.0 { 0.0 } else { p }) })); }
            }
        }
        fail(format!("BAD LEVEL {}", tok.map(|t| t.to_uppercase()).unwrap_or_default()).trim().to_string())
    }
    fn scale_of_current(&self, tok: Option<&str>) -> R<Value> {
        match tok { Some(t) if is_num(t) => Ok(json!({ "relPercent": num(parse_num(t) - 100.0), "scaleOf": true })), _ => fail("AT / NEEDS A MULTIPLIER") }
    }
    fn swallow_percent(&mut self, v: Value) -> Value {
        if (v.is_number() || v["relPercent"].is_number()) && self.pw_is("%") { self.next(); }
        v
    }
    fn level_after_at(&mut self) -> R<Value> {
        let glued = self.peek(0).map(String::from);
        if let Some(g) = &glued {
            if let Some(rest) = g.strip_prefix('/') {
                if is_num(rest) {
                    self.next();
                    let v = self.scale_of_current(Some(rest))?;
                    return Ok(self.swallow_percent(v));
                }
            }
        }
        let v = if self.pw_is("/") { self.next(); let t = self.next(); self.scale_of_current(t.as_deref())? } else { let t = self.next(); self.level_tok(t.as_deref(), true)? };
        Ok(self.swallow_percent(v))
    }
    fn time(&self, tok: Option<&str>) -> R<Value> {
        let Some(t) = tok else { return fail("TIME NEEDS SECONDS") };
        if is_num(t) { return Ok(num(parse_num(t))); }
        let bad = || fail(format!("BAD TIME {}", t.to_uppercase()));
        let Some((a, b)) = t.split_once('/') else { return bad() };
        let ok = |x: &str| x.is_empty() || is_num(x);
        if !ok(a) || !ok(b) || (a.is_empty() && b.is_empty()) { return bad(); }
        let mut m = Map::new();
        if !a.is_empty() { m.insert("up".into(), num(parse_num(a))); }
        if !b.is_empty() { m.insert("down".into(), num(parse_num(b))); }
        Ok(Value::Object(m))
    }
    fn seconds(&self, tok: Option<&str>) -> R<f64> {
        let t = self.time(tok)?;
        match t.as_f64() { Some(n) => Ok(n), None => fail(format!("BAD TIME {}", tok.unwrap_or("").to_uppercase())) }
    }
    /// REC is also short for RECORD, so after TAKE or RELEASE either word means a recording.
    fn pw_is_rec(&self) -> bool { matches!(self.pw().as_deref(), Some("REC") | Some("RECORD") | Some("RECORDING") | Some("RECORDINGS")) }
    /// `TAKE REC 5`, `RELEASE REC [name]`.
    fn recording(&mut self, show: &Value, space: &str, on: bool) -> R<Value> {
        self.next();
        if !on && self.end() { return Ok(self.out(vec![json!({ "op": "rec", "space": space, "rec": "all", "on": false })])); }
        let Some(r) = self.next() else { return fail("REC NEEDS A NUMBER OR NAME") };
        let Some(id) = find_library(&show["recordings"], &r, space) else { return fail(format!("NO REC {}", r.to_uppercase())) };
        self.done()?;
        let cut = !on && self.force;
        let mut c = json!({ "op": "rec", "space": s(&show["recordings"][&id]["space"]), "rec": id, "on": on });
        if cut { c["cut"] = json!(true); }
        Ok(self.out(vec![c]))
    }
    fn all_or(&mut self) -> String { if self.pw_is("ALL") { self.next(); "all".into() } else { self.space.clone() } }
    fn on_off(&mut self) -> bool { if self.pw_is("OFF") { self.next(); return false; } if self.pw_is("ON") { self.next(); } true }
    fn done(&self) -> R<()> { if !self.end() { return fail(format!("UNRECOGNIZED {}", self.peek(0).unwrap_or("").to_uppercase())); } Ok(()) }

    fn channel_in(&self, sp: &str, r: Option<String>, scoped_delete: bool) -> R<String> {
        let Some(r) = r else { return fail("CHANNEL NEEDS A NUMBER OR NAME") };
        let fixtures: Vec<String> = self.show["spaces"][sp]["fixtures"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        if self.show["fixtures"].get(&r).is_some() && self.show["fixtures"][&r]["space"].as_str() != Some(sp) { return fail(format!("NO CHANNEL {r} IN {}", sp.to_uppercase())); }
        if let Some(h) = fixtures.iter().find(|id| id.to_lowercase() == r.to_lowercase()) { return Ok(h.clone()); }
        let named: Vec<&String> = fixtures.iter().filter(|id| !name_key(&r).is_empty() && name_key(s(&self.show["fixtures"][id.as_str()]["label"])) == name_key(&r)).collect();
        if !scoped_delete && !named.is_empty() { return Ok(named[0].clone()); }
        let by_address: Vec<&String> = if is_num(&r) { fixtures.iter().filter(|id| !is_num(id) && self.show["fixtures"][id.as_str()]["address"].as_f64() == Some(parse_num(&r))).collect() } else { vec![] };
        let matches = if !by_address.is_empty() { by_address } else { named };
        if matches.len() > 1 { return fail(format!("AMBIGUOUS CHANNEL {r} \u{b7} USE FIXTURE ID")); }
        if let Some(m) = matches.first() { return Ok((*m).clone()); }
        fail(format!("NO CHANNEL {r} IN {}", sp.to_uppercase()))
    }

    /// An object: LOOK x, OVERLAY x, CP n, IP n, PR n, PALETTE x, GROUP n|x. `create` lets a new one through.
    fn object(&mut self, create: bool) -> R<Option<Obj>> {
        let Some(k) = self.pw() else { return Ok(None) };
        let show = self.show;
        if k == "LOOK" || k == "OVERLAY" || k == "FX" {
            self.next();
            let Some(r) = self.next() else { return fail(format!("{k} NEEDS A NUMBER OR NAME")) };
            let kind = k.to_lowercase();
            let section = &show[sect(&kind)];
            // A name may run on over several words (plain words, up to STAGE, REPLACE, LABEL, PALETTE or ONLY) when recording.
            let mut r = r;
            if create && k != "FX" && !is_num(&r) {
                while self.pw().map_or(false, |w| !matches!(w.as_str(), "STAGE" | "REPLACE" | "LABEL" | "PALETTE" | "ONLY") && w.chars().next().map_or(false, |c| c.is_alphanumeric())) { r = format!("{r} {}", self.next().unwrap_or_default()); }
                if find_library(section, &r, &self.space).is_none() && !is_id(&r) {
                    let slug = r.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect::<String>();
                    let slug = slug.split('-').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-");
                    if slug.is_empty() { return fail(format!("BAD NAME {}", r.to_uppercase())); }
                    self.new_name = Some(r.trim().to_string());
                    return Ok(Some(Obj { id: free_id(section, &slug), kind, number: None, palette: None, is_new: true }));
                }
            }
            if let Some(id) = find_library(section, &r, &self.space) { return Ok(Some(Obj { kind, id, number: None, palette: None, is_new: false })); }
            if !create { return fail(format!("NO {k} {}", r.to_uppercase())); }
            if is_num(&r) {
                let n = parse_num(&r);
                if !(n.is_finite() && n > 0.0 && n <= 9_007_199_254_740_991.0) { return fail(format!("BAD {k} NUMBER {r}")); }
                return Ok(Some(Obj { id: free_id(section, &format!("{kind}{}", crate::print::library_number_text(&num(n)))), kind, number: Some(num(n)), palette: None, is_new: true }));
            }
            if !is_id(&r) { return fail(format!("BAD NAME {}", r.to_uppercase())); }
            return Ok(Some(Obj { kind, id: r, number: None, palette: None, is_new: true }));
        }
        if let Some(pk) = pal_kind(&k) {
            self.next();
            let n = self.next();
            // CP/IP/PR by name or id: a palette recorded without a number, or typed from the library.
            if let Some(w) = n.as_deref().filter(|w| !is_num(w) && !w.is_empty()) {
                let of_kind: Vec<&Value> = show["presets"].as_object().map(|o| o.values().filter(|p| p["palette"].as_str().map_or(true, |x| x == pk)).collect()).unwrap_or_default();
                let hit = of_kind.iter().copied().find(|p| s(&p["id"]).eq_ignore_ascii_case(w)).or_else(|| by_name(&of_kind, w, |p| [p["name"].as_str()])).and_then(|p| p["id"].as_str().map(String::from));
                return match hit {
                    Some(id) => Ok(Some(Obj { kind: "preset".into(), id, number: None, palette: None, is_new: false })),
                    None => fail(format!("BAD {k} {}", w.to_uppercase())),
                };
            }
            let Some(n) = n.filter(|n| is_int(n) && n.parse::<f64>().map_or(false, |v| v >= 1.0)) else { return fail(format!("BAD {k} {}", self.tokens.get(self.i.wrapping_sub(1)).map(|t| t.to_uppercase()).unwrap_or_default()).trim().to_string()) };
            let nv: f64 = n.parse().unwrap_or(0.0);
            if let Some(id) = find_palette(show, pk, nv) { return Ok(Some(Obj { kind: "preset".into(), id, number: None, palette: None, is_new: false })); }
            if !create {
                let other = ["CP", "IP", "PR"].iter().find(|o| **o != k && pal_kind(o).map_or(false, |ok| find_palette(show, ok, nv).is_some()));
                return fail(match other { Some(o) => format!("NO {k} {n} · {o} {n} EXISTS"), None => format!("NO {k} {n}") });
            }
            return Ok(Some(Obj { kind: "preset".into(), id: free_id(&show["presets"], &format!("{}{}", k.to_lowercase(), js_num(nv))), number: Some(num(nv)), palette: Some(pk.into()), is_new: true }));
        }
        if k == "PALETTE" {
            self.next();
            let Some(r) = self.next() else { return fail("PALETTE NEEDS A NAME") };
            if is_int(&r) {
                let n: f64 = r.parse().unwrap_or(0.0);
                if n < 1.0 { return fail(format!("BAD PRESET {r}")); }
                if let Some(pid) = find_palette(show, "all", n) { return Ok(Some(Obj { kind: "preset".into(), id: pid, number: None, palette: None, is_new: false })); }
                // PALETTE n when only one palette of any kind carries that number.
                let any: Vec<String> = ["color", "intensity"].iter().filter_map(|k| find_palette(show, k, n)).collect();
                if any.len() == 1 { return Ok(Some(Obj { kind: "preset".into(), id: any[0].clone(), number: None, palette: None, is_new: false })); }
                if !create { return fail(format!("NO PRESET {}", js_num(n))); }
                return Ok(Some(Obj { kind: "preset".into(), id: free_id(&show["presets"], &format!("pr{}", js_num(n))), number: Some(num(n)), palette: Some("all".into()), is_new: true }));
            }
            if let Some(id) = find_in(&show["presets"], &r, false, None) { return Ok(Some(Obj { kind: "preset".into(), id, number: None, palette: None, is_new: false })); }
            if !create { return fail(format!("NO PALETTE {}", r.to_uppercase())); }
            if !is_id(&r) { return fail(format!("BAD NAME {}", r.to_uppercase())); }
            return Ok(Some(Obj { kind: "preset".into(), id: r, number: None, palette: None, is_new: true }));
        }
        if k == "GROUP" {
            self.next();
            let Some(r) = self.next() else { return fail("GROUP NEEDS A NUMBER OR NAME") };
            if let Some(id) = find_in(&show["groups"], &r, true, None) { return Ok(Some(Obj { kind: "group".into(), id, number: None, palette: None, is_new: false })); }
            if !create { return fail(format!("NO GROUP {}", r.to_uppercase())); }
            let dec = { let (a, b) = r.split_once('.').map_or((r.as_str(), None), |(a, b)| (a, Some(b))); is_int(a) && b.map_or(true, is_int) };
            if dec {
                let n = parse_num(&r);
                if !(n > 0.0) { return fail(format!("BAD GROUP NUMBER {r}")); }
                return Ok(Some(Obj { kind: "group".into(), id: free_id(&show["groups"], &format!("g{}", js_num(n))), number: Some(num(n)), palette: None, is_new: true }));
            }
            if !is_id(&r) { return fail(format!("BAD NAME {}", r.to_uppercase())); }
            return Ok(Some(Obj { kind: "group".into(), id: r, number: None, palette: None, is_new: true }));
        }
        Ok(None)
    }
}

impl<'a> P<'a> {
    fn run(&mut self) -> R<Value> {
        let show = self.show;
        let ctx = self.ctx;
        if self.tokens.is_empty() { return Ok(json!({ "ok": true, "force": self.force, "commands": [], "echo": "" })); }
        if self.pw_is("HELP") || self.pw_is("?") {
            self.next();
            let topic = self.rest();
            let Some(text) = help_for(&topic) else { return fail(format!("NO HELP FOR {}", topic.to_uppercase())) };
            return Ok(json!({ "ok": true, "force": self.force, "commands": [], "echo": if topic.is_empty() { "HELP".to_string() } else { format!("HELP {}", topic.to_uppercase()) }, "help": text, "topic": topic }));
        }
        if self.tokens.len() > 1 {
            let lw = word_of(self.tokens.last().unwrap());
            if lw == "?" || lw == "HELP" {
                let words: Vec<String> = self.tokens[..self.tokens.len() - 1].iter().map(|t| word_of(t)).filter(|w| !w.is_empty()).collect();
                let topic = words.iter().find(|w| find_topic(w).is_some()).or(words.first()).cloned().unwrap_or_default();
                let Some(text) = help_for(&topic) else { return fail(format!("NO HELP FOR {}", topic.to_uppercase())) };
                return Ok(json!({ "ok": true, "force": self.force, "commands": [], "echo": format!("HELP {}", topic.to_uppercase()), "help": text, "topic": topic }));
            }
        }
        // Page jump
        {
            let words: Vec<String> = self.tokens.iter().map(|t| word_of(t)).collect();
            let verb = is_page_verb(&words[0]);
            let hit = resolve_page(if verb { &words[1..] } else { &words[..] }, ctx.ui.as_deref(), !verb);
            match hit {
                Some(Hit::Fail(m)) => return fail(m),
                Some(Hit::Back) => return Ok(json!({ "ok": true, "force": self.force, "commands": [], "echo": "PAGE BACK", "go": { "back": true } })),
                Some(Hit::Go(go)) => {
                    let echo = if !go["num"].is_null() { format!("TAB {}", js_str(&go["num"])) } else { format!("PAGE {}", s(&go["text"])) };
                    return Ok(json!({ "ok": true, "force": self.force, "commands": [], "echo": echo, "go": go }));
                }
                None => if verb { return fail(format!("NO PAGE {}", words[1..].join(" "))); },
            }
        }
        if self.pw_is("SPACE") {
            self.next();
            let r = self.next();
            let sp = r.as_deref().and_then(|r| find_in(&show["spaces"], r, false, None));
            let Some(sp) = sp else { return fail(format!("NO SPACE {}", self.tokens.get(self.i.wrapping_sub(1)).map(|t| t.to_uppercase()).unwrap_or_default())) };
            if self.end() { return Ok(json!({ "ok": true, "force": self.force, "commands": [], "echo": format!("SPACE {sp}"), "space": sp })); }
            self.space = sp;
        }
        if self.pw_is("PROGRAMMER") || self.pw_is("MANUAL") { self.layer = self.pw().unwrap().to_lowercase(); self.next(); }
        let space = self.space.clone();
        let sp_obj = &show["spaces"][&space];
        if sp_obj.is_null() { return fail(format!("NO SPACE {}", space.to_uppercase())); }

        // ---- run and housekeeping words ----
        self.glued_label();
        let w = self.pw().unwrap_or_default();
        let w = w.as_str();
        let is_fx_word = |t: Option<&str>| matches!(t.map(|x| x.to_uppercase()).as_deref(), Some("FX") | Some("EFFECT") | Some("EFFECTS"));

        if w == "TAKE" {
            self.next();
            if self.pw_is("OVERLAY") { let o = self.object(false)?.unwrap(); self.done()?; let sp = s(&show["overlays"][&o.id]["space"]).to_string(); return Ok(self.out(vec![json!({ "op": "overlay", "space": sp, "overlay": o.id, "on": true })])); }
            if self.pw_is("FX") { let o = self.object(false)?.unwrap(); self.done()?; let sp = s(&show["fx"][&o.id]["space"]).to_string(); return Ok(self.out(vec![json!({ "op": "fx", "space": sp, "fx": o.id, "on": true })])); }
            if self.pw_is_rec() { return self.recording(show, &space, true); }
            if self.pw_is("LOOK") { self.next(); }
            let Some(r) = self.next() else { return fail("TAKE WHAT") };
            let Some(id) = find_library(&show["looks"], &r, &space) else { return fail(format!("NO LOOK {}", r.to_uppercase())) };
            let mut fade = None;
            if self.pw_is("TIME") { self.next(); let t = self.next(); fade = Some(self.seconds(t.as_deref())?); }
            self.done()?;
            let mut c = json!({ "op": "fire", "space": show["looks"][&id]["space"], "look": id });
            if let Some(f) = fade { c["fade"] = num(f); }
            return Ok(self.out(vec![c]));
        }
        if w == "RELEASE" {
            self.next();
            if self.pw_is("OVERLAY") { let o = self.object(false)?.unwrap(); self.done()?; let sp = s(&show["overlays"][&o.id]["space"]).to_string(); return Ok(self.out(vec![json!({ "op": "overlay", "space": sp, "overlay": o.id, "on": false })])); }
            if is_fx_word(self.peek(0)) {
                if self.peek(1).is_none() { self.next(); return Ok(self.out(vec![json!({ "op": "fx", "space": space, "fx": "all", "on": false })])); }
                self.tokens[self.i] = "FX".into();
                let o = self.object(false)?.unwrap(); self.done()?;
                let sp = s(&show["fx"][&o.id]["space"]).to_string();
                return Ok(self.out(vec![json!({ "op": "fx", "space": sp, "fx": o.id, "on": false })]));
            }
            if self.pw_is_rec() { return self.recording(show, &space, false); }
            let sp = self.all_or(); self.done()?;
            return Ok(self.out(vec![json!({ "op": "release", "space": sp })]));
        }
        if w == "STOP" {
            self.next();
            if self.pw_is("ALL") && is_fx_word(self.peek(1)) { self.next(); self.next(); self.done()?; return Ok(self.out(vec![json!({ "op": "fx", "space": space, "fx": "all", "on": false, "stopAll": true })])); }
            if is_fx_word(self.peek(0)) {
                if self.peek(1).is_none() { self.next(); return Ok(self.out(vec![json!({ "op": "fx", "space": space, "fx": "all", "on": false })])); }
                self.tokens[self.i] = "FX".into();
                let o = self.object(false)?.unwrap(); self.done()?;
                let sp = s(&show["fx"][&o.id]["space"]).to_string();
                return Ok(self.out(vec![json!({ "op": "fx", "space": sp, "fx": o.id, "on": false })]));
            }
            return fail("SAY RELEASE FX \u{2014} OR STOP ALL FX");
        }
        if w == "BACK" {
            self.next(); let sp = self.all_or();
            let mut fade = None;
            if self.pw_is("TIME") { self.next(); let t = self.next(); fade = Some(self.seconds(t.as_deref())?); }
            self.done()?;
            let mut c = json!({ "op": "back", "space": sp });
            if let Some(f) = fade { c["fade"] = num(f); }
            return Ok(self.out(vec![c]));
        }
        if w == "SAFE" || w == "BLACKOUT" || w == "ONAIR" {
            self.next(); let sp = self.all_or(); let on = self.on_off(); self.done()?;
            let op = match w { "SAFE" => "panic", "BLACKOUT" => "blackout", _ => "onair" };
            return Ok(self.out(vec![json!({ "op": op, "space": sp, "on": on })]));
        }
        if w == "GM" || w == "FXGM" {
            self.next(); let sp = self.all_or();
            let t0 = self.next();
            let lv = self.level_tok(t0.as_deref(), false)?;
            let mut t = None;
            if self.pw_is("TIME") { self.next(); let x = self.next(); t = Some(self.seconds(x.as_deref())?); }
            self.done()?;
            let mut c = json!({ "op": w.to_lowercase(), "space": sp, "level": lv });
            if let Some(t) = t { c["time"] = num(t); }
            return Ok(self.out(vec![c]));
        }
        if w == "BUS" {
            self.next();
            if self.pw_is("OFF") || (self.pw_is("ALL") && self.peek1_is("OFF")) {
                if self.pw_is("ALL") { self.next(); }
                self.next(); self.done()?;
                return Ok(self.out(vec![json!({ "op": "bus", "space": space, "recipe": "all", "on": false })]));
            }
            let Some(r) = self.next() else { return fail("BUS WHAT") };
            let recipes = &show["effectsBus"]["recipes"];
            let hit = |here: bool| recipes.as_object().and_then(|o| o.iter().find(|(k, v)| (!here || s(&v["space"]) == space) && (k.to_lowercase() == r.to_lowercase() || s(&v["name"]).to_lowercase() == r.to_lowercase())).map(|(k, _)| k.clone()));
            let id = hit(true).or_else(|| hit(false));
            let Some(id) = id else { return fail(format!("NO BUS RECIPE {}", r.to_uppercase())) };
            if s(&recipes[&id]["space"]) != space { return fail(format!("BUS {} IS IN {}", r.to_uppercase(), s(&recipes[&id]["space"]).to_uppercase())); }
            let on = self.on_off();
            self.done()?;
            return Ok(self.out(vec![json!({ "op": "bus", "space": recipes[&id]["space"], "recipe": id, "on": on })]));
        }
        if w == "KILL" && self.peek1_is("BUS") {
            self.next(); self.next();
            let Some(id) = self.next() else { return fail("KILL BUS WHAT") };
            self.done()?;
            return Ok(self.out(vec![json!({ "op": "buskill", "space": space, "id": id })]));
        }
        if w == "TALENT" {
            self.next();
            let Some(pos_ref) = self.next() else { return fail("TALENT NEEDS A POSITION") };
            let position = sp_obj["talentPositions"].as_object().and_then(|o| by_name(&o.iter().collect::<Vec<_>>(), &pos_ref, |(id, p)| [Some(id.as_str()), p["name"].as_str()]).map(|(id, _)| id.clone()));
            let Some(position) = position else { return fail(format!("NO POSITION {}", pos_ref.to_uppercase())) };
            let Some(who) = self.next() else { return fail("TALENT NEEDS A PERSON OR NONE") };
            let person = if who.to_uppercase() == "NONE" { Some("NONE".to_string()) } else {
                show["talent"].as_object().and_then(|o| by_name(&o.iter().collect::<Vec<_>>(), &who, |(id, p)| [Some(id.as_str()), p["name"].as_str(), p["short"].as_str()]).map(|(id, _)| id.clone()))
            };
            let Some(person) = person else { return fail(format!("NO TALENT {}", who.to_uppercase())) };
            self.done()?;
            return Ok(self.out(vec![json!({ "op": "talent", "space": space, "position": position, "person": person })]));
        }
        if w == "POSITION" {
            self.next();
            let Some(name) = self.words_until(&ROLE_WORDS) else { return fail("POSITION NEEDS A NAME") };
            let mut cmd = json!({ "op": "position", "space": space });
            let id = position_id(sp_obj, &name);
            match &id { Some(id) => cmd["position"] = json!(id), None => cmd["name"] = json!(name.trim_matches('"')) }
            if id.is_some() && self.end() { self.past_end = true; return fail(format!("POSITION {} EXISTS · SAY KEY, FILL, BACK OR SIDE", name.to_uppercase())); }
            while !self.end() {
                let role = self.next().unwrap_or_default().to_uppercase();
                if !ROLE_WORDS.contains(&role.as_str()) { self.i -= 1; return fail(format!("UNRECOGNIZED {role}")); }
                if self.pw_is("GROUP") { self.next(); }
                let Some(r) = self.words_until(&ROLE_WORDS) else { return fail(format!("{role} NEEDS A GROUP OR NONE")) };
                cmd[role.to_lowercase()] = if r.eq_ignore_ascii_case("NONE") { Value::Null } else {
                    match find_in(&show["groups"], &r, true, None).or_else(|| find_in(&show["fixtures"], &r, false, Some("label"))) {
                        Some(g) => json!(g),
                        None => return fail(format!("NO GROUP {}", r.to_uppercase())),
                    }
                };
            }
            return Ok(self.out(vec![cmd]));
        }
        if w == "IMPORT" {
            self.next();
            if !self.pw_is("POSITIONS") { self.past_end |= self.end(); return fail("IMPORT POSITIONS FROM A SHOW"); }
            self.next();
            if !self.pw_is("FROM") { self.past_end |= self.end(); return fail("IMPORT POSITIONS FROM A SHOW"); }
            self.next();
            let Some(name) = self.words_until(&["SPACE", "REPLACE"]) else { return fail("IMPORT POSITIONS FROM WHICH SHOW") };
            let mut cmd = json!({ "op": "positionimport", "space": space, "from": name.trim_matches('"') });
            while !self.end() {
                if self.pw_is("REPLACE") { self.next(); cmd["replace"] = json!(true); continue; }
                if self.pw_is("SPACE") {
                    self.next();
                    let Some(other) = self.words_until(&["REPLACE"]) else { return fail("SPACE NEEDS A NAME") };
                    cmd["fromSpace"] = json!(other);
                    continue;
                }
                return fail(format!("UNRECOGNIZED {}", self.peek(0).unwrap_or("").to_uppercase()));
            }
            // `!` answers the REPLACE question.
            if self.force { cmd["replace"] = json!(true); }
            return Ok(self.out(vec![cmd]));
        }
        if w == "HOME" {
            self.next();
            let k = self.pw().unwrap_or_default();
            if k != "PROFILE" && k != "FIX" { return fail("HOME PROFILE OR HOME FIX"); }
            self.next();
            let Some(r) = self.next() else { return fail(format!("HOME {k} WHAT")) };
            let mut cmd = json!({ "op": "home", "space": space });
            if k == "FIX" {
                let id = find_in(&show["fixtures"], &r, false, Some("label"));
                match id { Some(id) if s(&show["fixtures"][&id]["space"]) == space => { cmd["fixture"] = json!(id); } _ => return fail(format!("NO FIX {}", r.to_uppercase())) }
            } else {
                let lo = r.to_lowercase();
                let pid = sp_obj["fixtures"].as_array().and_then(|a| a.iter().filter_map(|f| f.as_str()).map(|f| s(&show["fixtures"][f]["profile"]).to_string()).find(|p| p.to_lowercase() == lo));
                let Some(pid) = pid else { return fail(format!("NO PROFILE {}", r.to_uppercase())) };
                cmd["profile"] = json!(pid);
            }
            let Some(pk) = self.next().map(|t| word_of(&t)) else { return fail("HOME NEEDS A PARAMETER") };
            if pk != "INTENSITY" && !param_words().contains(&pk) { return fail(format!("BAD PARAM {pk}")); }
            cmd["param"] = json!(pk.to_lowercase());
            let Some(v) = self.next() else { return fail(format!("{pk} NEEDS A VALUE")) };
            let vw = word_of(&v);
            if vw == "DEFAULT" || vw == "OFF" { cmd["value"] = Value::Null; }
            else if is_num(&v) { let (lo, hi) = range_of(&pk.to_lowercase()); let n = parse_num(&v); if n < lo || n > hi { return fail(format!("BAD {pk} {v}")); } cmd["value"] = num(n); }
            else { return fail(format!("BAD {pk} {}", v.to_uppercase())); }
            self.done()?;
            return Ok(self.out(vec![cmd]));
        }
        if w == "CLEAR" {
            self.next();
            let mut l = self.layer.clone();
            if self.pw_is("MANUAL") || self.pw_is("PROGRAMMER") { l = self.next().unwrap().to_lowercase(); }
            let all = if self.pw_is("ALL") { self.next(); true } else { false };
            self.done()?;
            return Ok(self.out(vec![json!({ "op": "clear", "space": if all { "all".to_string() } else { space.clone() }, "layer": l })]));
        }
        if (w == "RESTORE" || w == "DISCARD") && self.peek1_is("PROGRAMMER") {
            self.next(); self.next();
            let all = if self.pw_is("ALL") { self.next(); true } else { false };
            self.done()?;
            return Ok(self.out(vec![json!({ "op": "parked", "space": if all { "all".to_string() } else { space.clone() }, "action": w.to_lowercase() })]));
        }
        if w == "TEST" && self.peek1_is("FAILOVER") {
            self.next(); self.next();
            let mut hold = None;
            if let Some(p) = self.peek(0).filter(|p| is_num(p)).map(String::from) { self.next(); hold = Some((parse_num(&p) * 1000.0).round()); }
            self.done()?;
            let mut c = json!({ "op": "pairtest" });
            if let Some(h) = hold { c["holdMs"] = num(h); }
            return Ok(self.out(vec![c]));
        }
        // NOTE text: dev notes (feature dev-tools). The text is the rest of the line as typed.
        if w == "NOTE" {
            self.next();
            let Some(at) = self.spans.get(self.i).map(|s| s.0) else { return fail("NOTE NEEDS TEXT") };
            let utf16: Vec<u16> = self.text.encode_utf16().collect();
            let text: String = String::from_utf16_lossy(&utf16[at.min(utf16.len())..]).trim().chars().take(2000).collect();
            self.i = self.tokens.len();
            if text.is_empty() { return fail("NOTE NEEDS TEXT"); }
            return Ok(self.out(vec![json!({ "op": "devnote", "text": text })]));
        }
        if w == "OUTPUT" {
            self.next();
            let Some(a) = self.pw() else { return fail("OUTPUT ON, BACKUP, OFF, KILL OR RELEASE") };
            let mut c = match a.as_str() {
                "ON" | "BACKUP" | "OFF" => json!({ "op": "output", "action": a.to_lowercase() }),
                "RELEASE" => json!({ "op": "output", "action": "release" }),
                "KILL" => json!({ "op": "output", "action": "kill", "how": "stop" }),
                _ => return fail("OUTPUT ON, BACKUP, OFF, KILL OR RELEASE"),
            };
            self.next();
            if a == "KILL" {
                if self.pw_is("TERMINATE") { self.next(); c["how"] = json!("terminate"); }
                else if self.pw_is("STOP") { self.next(); }
            }
            self.done()?;
            return Ok(self.out(vec![c]));
        }
        if w == "RESET" && self.peek1_is("STATE") { self.next(); self.next(); self.done()?; return Ok(self.out(vec![json!({ "op": "reset" })])); }
        if w == "DELETE" {
            self.next();
            if self.pw_is("POSITION") {
                self.next();
                let Some(name) = self.words_until(&[]) else { return fail("DELETE WHICH POSITION") };
                let Some(id) = position_id(sp_obj, &name) else { return fail(format!("NO POSITION {}", name.to_uppercase())) };
                return Ok(self.out(vec![json!({ "op": "position", "space": space, "position": id, "remove": true })]));
            }
            if self.pw_is("CH") {
                self.next();
                let open = ctx.open.as_ref();
                let item = open.filter(|(k, _)| k == "look" || k == "overlay").map(|(k, id)| &show[sect(k)][id.as_str()]).filter(|x| !x.is_null());
                let ok = ctx.mode == "edit" && item.map_or(false, |it| s(&it["space"]) == space && space == ctx.space);
                if !ok { return fail("OPEN A LOOK OR OVERLAY IN THIS SPACE FIRST"); }
                let (kind, id) = open.unwrap();
                let t = self.next();
                let fixture = self.channel_in(&space, t, true)?;
                self.done()?;
                let mut r = self.out(vec![json!({ "op": "lookchannel", "kind": kind, "id": id, "space": space, "fixture": fixture, "level": null })]);
                r["contextualDelete"] = json!(true);
                return Ok(r);
            }
            let Some(o) = self.object(false)? else { return fail("DELETE WHAT") };
            self.done()?;
            return Ok(self.out(vec![json!({ "op": "delete", "kind": o.kind, "id": o.id })]));
        }
        if w == "COPY" || w == "MOVE" {
            self.next();
            let Some(o) = self.object(false)? else { return fail(format!("{w} WHAT")) };
            if !self.pw_is("TO") { return fail(format!("{w} NEEDS TO")); }
            self.next();
            let to = self.next();
            let numbered = ["preset", "group", "look", "overlay", "fx"].contains(&o.kind.as_str());
            let is_n = to.as_deref().map_or(false, is_num);
            let mut replace = false;
            while !self.end() { if self.pw_is("REPLACE") { self.next(); replace = true; } else { return fail(format!("UNRECOGNIZED {}", self.peek(0).unwrap_or("").to_uppercase())); } }
            if w == "MOVE" {
                if !numbered { return fail("MOVE CHANGES A NUMBER (LABEL RENAMES)"); }
                let n = to.as_deref().map(parse_num).unwrap_or(0.0);
                if !is_n || !(n > 0.0) { return fail(format!("MOVE {} TO WHAT NUMBER", object_text(show, &o.kind, &o.id, None, None).to_uppercase())); }
                let mut c = json!({ "op": "move", "kind": o.kind, "id": o.id, "number": num(n) });
                if replace { c["replace"] = json!(true); }
                return Ok(self.out(vec![c]));
            }
            if is_n && numbered {
                let n = parse_num(to.as_deref().unwrap());
                let p = &show["presets"][&o.id];
                let prefix = if o.kind == "preset" { match p["palette"].as_str() { Some("color") => "cp", Some("intensity") => "ip", _ => "pr" }.to_string() } else if o.kind == "group" { "g".to_string() } else { o.kind.clone() };
                let mut c = json!({ "op": "copy", "kind": o.kind, "id": o.id, "to": format!("{prefix}{}", crate::print::library_number_text(&num(n))), "number": num(n) });
                if replace { c["replace"] = json!(true); }
                return Ok(self.out(vec![c]));
            }
            let Some(t) = to.clone().filter(|t| is_id(t)) else { return fail(format!("BAD NAME {}", to.unwrap_or_default().to_uppercase()).trim().to_string()) };
            return Ok(self.out(vec![json!({ "op": "copy", "kind": o.kind, "id": o.id, "to": t })]));
        }
        if w == "UNDO" || w == "REDO" { self.next(); self.done()?; return Ok(self.out(vec![json!({ "op": w.to_lowercase() })])); }
        if w == "LABEL" {
            self.next();
            if self.pw_is("POSITION") {
                self.next();
                // The longest run of words that names a position; the rest is its new name.
                let left = self.tokens.len() - self.i.min(self.tokens.len());
                let hit = (1..=left).rev().find_map(|n| position_id(sp_obj, &self.tokens[self.i..self.i + n].join(" ")).map(|id| (id, n)));
                let Some((id, n)) = hit else { self.past_end |= self.end(); return fail(format!("NO POSITION {}", self.rest().to_uppercase()).trim().to_string()) };
                self.i += n;
                let name = self.rest();
                self.i = self.tokens.len();
                if name.is_empty() { self.past_end = true; return fail("LABEL NEEDS TEXT"); }
                return Ok(self.out(vec![json!({ "op": "position", "space": space, "position": id, "name": name.trim_matches('"') })]));
            }
            let mut o = self.object(false)?.map(|o| (o.kind, o.id));
            if o.is_none() {
                let grp = if ctx.selection.len() == 1 && ctx.selection[0].starts_with("group:") { Some(("group".to_string(), ctx.selection[0][6..].to_string())) } else { None };
                let opn = ctx.open.clone();
                if let (Some(g), Some(p)) = (&grp, &opn) {
                    return fail(format!("LABEL WHAT: LABEL {} TEXT, OR LABEL {} TEXT", object_text(show, &g.0, &g.1, None, None).to_uppercase(), object_text(show, &p.0, &p.1, None, None).to_uppercase()));
                }
                if grp.is_some() || opn.is_some() { o = grp.or(opn); }
                else { return fail(if !ctx.selection.is_empty() { "LABEL WHAT: SELECT ONE GROUP, OR SAY LABEL GROUP n TEXT" } else { "LABEL WHAT: SELECT A GROUP OR OPEN A LOOK" }); }
            }
            let name = self.rest();
            if name.is_empty() { return fail("LABEL NEEDS TEXT"); }
            let (kind, id) = o.unwrap();
            return Ok(self.out(vec![json!({ "op": "label", "kind": kind, "id": id, "name": name })]));
        }
        if w == "RATE" {
            self.next();
            if !self.pw_is("FX") { return fail("RATE FX WHAT"); }
            let o = self.object(false)?.unwrap();
            let k = self.pw().unwrap_or_default();
            let rate;
            if k == "RESET" { self.next(); rate = Value::Null; }
            else if k == "BPM" || k == "PERIOD" {
                self.next(); let v = self.next();
                let Some(v) = v.filter(|v| is_num(v) && parse_num(v) > 0.0) else { return fail(format!("BAD {k} {}", self.tokens.get(self.i.wrapping_sub(1)).map(|t| t.to_uppercase()).unwrap_or_default()).trim().to_string()) };
                rate = json!({ k.to_lowercase(): num(parse_num(&v)) });
            } else {
                let v = self.next();
                let Some(v) = v.filter(|v| is_num(v) && parse_num(v) > 0.0) else { return fail(format!("BAD RATE {}", self.tokens.get(self.i.wrapping_sub(1)).map(|t| t.to_uppercase()).unwrap_or_default()).trim().to_string()) };
                rate = json!({ "hz": num(parse_num(&v)) });
            }
            self.done()?;
            let sp = s(&show["fx"][&o.id]["space"]).to_string();
            return Ok(self.out(vec![json!({ "op": "fxrate", "space": sp, "fx": o.id, "rate": rate })]));
        }
        if w == "LOOK" || w == "OVERLAY" || w == "FX" {
            let o = self.object(false)?.unwrap();
            let sp = s(&show[sect(&o.kind)][&o.id]["space"]).to_string();
            if self.end() {
                let mut r = json!({ "ok": true, "force": self.force, "commands": [], "echo": object_text(show, &o.kind, &o.id, None, None), "open": { "kind": o.kind, "id": o.id } });
                if sp != ctx.space { r["space"] = json!(sp); }
                return Ok(r);
            }
            if w != "FX" && self.peek(0).map_or(false, |t| t.to_uppercase() == "CHANNEL") {
                self.next();
                let t = self.next();
                let fixture = self.channel_in(&sp, t, false)?;
                let action = self.pw().unwrap_or_default();
                if action != "AT" && action != "REMOVE" { return fail("CHANNEL NEEDS AT OR REMOVE"); }
                self.next();
                let value = if action == "REMOVE" { Value::Null } else { let t = self.next(); self.level_tok(t.as_deref(), false)? };
                self.done()?;
                return Ok(self.out(vec![json!({ "op": "lookchannel", "kind": o.kind, "id": o.id, "space": sp, "fixture": fixture, "level": value })]));
            }
            if w != "FX" && self.pw_is("AS") {
                self.next();
                let to = self.pw().unwrap_or_default();
                if to != "LOOK" && to != "OVERLAY" { return fail("AS LOOK OR AS OVERLAY"); }
                self.next(); self.done()?;
                if to.to_lowercase() == o.kind { return fail(if to == "LOOK" { "ALREADY A LOOK" } else { "ALREADY AN OVERLAY" }); }
                return Ok(self.out(vec![json!({ "op": "convert", "kind": o.kind, "id": o.id, "to": to.to_lowercase() })]));
            }
            let set = self.fields(&o.kind)?;
            return Ok(self.out(vec![json!({ "op": "fields", "kind": o.kind, "id": o.id, "set": set })]));
        }

        self.selection_and_rest(space)
    }
}

impl<'a> P<'a> {
    fn is_pal(&self) -> bool { self.pw().map_or(false, |k| pal_kind(&k).is_some() || k == "PALETTE") }
    fn pal(&mut self) -> R<String> { Ok(self.object(false)?.map(|o| o.id).unwrap_or_default()) }

    fn fields(&mut self, kind: &str) -> R<Value> {
        if kind == "fx" { return self.fx_fields(); }
        let mut set = Map::new();
        let l = kind == "look";
        let look_fields = ["TIME", "DELAY", "TAG", "ARCHIVE", "UNARCHIVE", "LABEL"];
        let ov_fields = ["PRIORITY", "LTP", "HTP", "IN", "OUT", "EXCLUSIVE", "HIT", "RETRIGGER", "LABEL"];
        let is_field = |k: &str| if l { look_fields.contains(&k) } else { ov_fields.contains(&k) };
        while !self.end() {
            let k = self.pw().unwrap_or_default();
            if !is_field(&k) { return fail(format!("UNRECOGNIZED {}", self.peek(0).unwrap_or("").to_uppercase())); }
            self.next();
            let opt = |p: &mut Self| -> Option<String> { if !p.end() && !is_field(&p.pw().unwrap_or_default()) { p.next() } else { None } };
            match k.as_str() {
                "LABEL" => { let n = self.rest(); self.i = self.tokens.len(); if n.is_empty() { return fail("LABEL NEEDS TEXT"); } set.insert("name".into(), json!(n)); break; }
                "TIME" => {
                    let Some(v) = opt(self) else { set.insert("timing".into(), Value::Null); continue };
                    let t = self.time(Some(&v))?;
                    let up_t = if t.is_number() { t.clone() } else if !t["up"].is_null() { t["up"].clone() } else { t["down"].clone() };
                    let mut tm = set.get("timing").and_then(|x| x.as_object()).cloned().unwrap_or_default();
                    tm.insert("intensity".into(), t); tm.insert("color".into(), up_t.clone()); tm.insert("other".into(), up_t);
                    set.insert("timing".into(), Value::Object(tm));
                }
                "DELAY" => {
                    let v = opt(self);
                    let d = match v { None => num(0.0), Some(v) => num(self.seconds(Some(&v))?) };
                    let mut tm = set.get("timing").and_then(|x| x.as_object()).cloned().unwrap_or_default();
                    tm.insert("delay".into(), d);
                    set.insert("timing".into(), Value::Object(tm));
                }
                "ARCHIVE" | "UNARCHIVE" => { set.insert("archived".into(), json!(k == "ARCHIVE")); }
                "TAG" => { let mut tags = vec![]; while !self.end() && !is_field(&self.pw().unwrap_or_default()) { tags.push(self.next().unwrap().to_lowercase()); } set.insert("tags".into(), json!(tags)); }
                "PRIORITY" => {
                    let v = self.next();
                    let ok = v.as_deref().map_or(false, |v| { let b = v.strip_prefix('-').unwrap_or(v); is_int(b) });
                    if !ok { return fail(format!("BAD PRIORITY {}", v.unwrap_or_default().to_uppercase()).trim().to_string()); }
                    set.insert("priority".into(), num(v.unwrap().parse::<f64>().unwrap_or(0.0)));
                }
                "LTP" | "HTP" => { set.insert("merge".into(), json!(k.to_lowercase())); }
                "IN" | "OUT" => { let t = self.next(); set.insert(k.to_lowercase(), num(self.seconds(t.as_deref())?)); }
                "EXCLUSIVE" => {
                    let v = opt(self);
                    if let Some(v) = &v { if !is_id(v) { return fail(format!("BAD NAME {}", v.to_uppercase())); } }
                    set.insert("exclusive".into(), v.map_or(Value::Null, |v| json!(v)));
                }
                "HIT" => { let v = opt(self); let h = match v { None => Value::Null, Some(v) => json!({ "hold": num(self.seconds(Some(&v))?) }) }; set.insert("hit".into(), h); }
                "RETRIGGER" => {
                    let v = self.next().map(|t| word_of(&t));
                    match v { Some(v) if ["RESTART", "IGNORE", "STACK"].contains(&v.as_str()) => { set.insert("retrigger".into(), json!(v.to_lowercase())); } other => return fail(format!("BAD RETRIGGER {}", other.unwrap_or_default()).trim().to_string()) }
                }
                _ => {}
            }
        }
        if set.is_empty() { return fail("NOTHING TO SET"); }
        Ok(Value::Object(set))
    }

    fn fx_fields(&mut self) -> R<Value> {
        let mut set = Map::new();
        const WORDS: [&str; 26] = ["WAVE", "CHASE", "RANDOM", "PARAM", "SHAPE", "LOW", "HIGH", "SIZE", "RATE", "BPM", "PERIOD", "SPREAD", "ORDER",
            "DIRECTION", "FADE", "SMOOTH", "SEED", "IN", "OUT", "PRIORITY", "DURATION", "LOOP", "ONTAKE", "EXCLUSIVE", "STEPS", "LABEL"];
        let val = |p: &mut Self, k: &str| -> R<f64> {
            let v = p.next();
            match v { Some(v) if is_num(&v) || is_signed(&v) => Ok(if is_signed(&v) { parse_signed(&v) } else { parse_num(&v) }), other => fail(format!("BAD {k} {}", other.unwrap_or_default().to_uppercase()).trim().to_string()) }
        };
        let pick = |p: &mut Self, k: &str, list: &[&str]| -> R<String> {
            let v = p.next().map(|t| word_of(&t));
            match v { Some(v) if list.contains(&v.as_str()) => Ok(v.to_lowercase()), other => fail(format!("BAD {k} {}", other.unwrap_or_default()).trim().to_string()) }
        };
        while !self.end() {
            let k = self.pw().unwrap_or_default();
            if !WORDS.contains(&k.as_str()) { return fail(format!("UNRECOGNIZED {}", self.peek(0).unwrap_or("").to_uppercase())); }
            self.next();
            match k.as_str() {
                "LABEL" => { let n = self.rest(); self.i = self.tokens.len(); if n.is_empty() { return fail("LABEL NEEDS TEXT"); } set.insert("name".into(), json!(n)); break; }
                "WAVE" | "CHASE" | "RANDOM" => { set.insert("type".into(), json!(k.to_lowercase())); }
                "PARAM" => {
                    let v = self.next().map(|t| word_of(&t));
                    match v { Some(v) if v == "INTENSITY" || param_words().contains(&v) => { set.insert("param".into(), json!(v.to_lowercase())); } other => return fail(format!("BAD PARAM {}", other.unwrap_or_default()).trim().to_string()) }
                }
                "SHAPE" => { let v = pick(self, &k, &["SINE", "TRIANGLE", "SQUARE", "RAMP", "SAW"])?; set.insert("shape".into(), json!(v)); }
                "LOW" | "HIGH" => { let v = val(self, &k)?; set.insert(k.to_lowercase(), num(v)); }
                "SIZE" => { let v = val(self, &k)?; if v < 0.0 { return fail(format!("BAD SIZE {}", js_num(v))); } set.insert("size".into(), num(v)); }
                "RATE" | "BPM" | "PERIOD" => {
                    let v = val(self, &k)?;
                    if !(v > 0.0) { return fail(format!("BAD {k} {}", js_num(v))); }
                    let key = match k.as_str() { "RATE" => "hz", "BPM" => "bpm", _ => "period" };
                    set.insert("rate".into(), json!({ key: num(v) }));
                }
                "SPREAD" | "FADE" | "SMOOTH" => { let v = val(self, &k)?; if v < 0.0 || v > 100.0 { return fail(format!("BAD {k} {}", js_num(v))); } set.insert(k.to_lowercase(), num(v)); }
                "ORDER" => { let v = pick(self, &k, &["FORWARD", "REVERSE", "OUT", "IN"])?; set.insert("order".into(), json!(v)); }
                "DIRECTION" => { let v = pick(self, &k, &["FORWARD", "REVERSE", "BOUNCE", "RANDOM"])?; set.insert("direction".into(), json!(v)); }
                "SEED" => {
                    let v = self.next();
                    match v { Some(v) if is_int(&v) => { set.insert("seed".into(), num(v.parse().unwrap_or(0.0))); } other => return fail(format!("BAD SEED {}", other.unwrap_or_default().to_uppercase()).trim().to_string()) }
                }
                "IN" | "OUT" => { let t = self.next(); set.insert(k.to_lowercase(), num(self.seconds(t.as_deref())?)); }
                "PRIORITY" => {
                    let v = self.next();
                    let ok = v.as_deref().map_or(false, |v| is_int(v.strip_prefix('-').unwrap_or(v)));
                    if !ok { return fail(format!("BAD PRIORITY {}", v.unwrap_or_default().to_uppercase()).trim().to_string()); }
                    set.insert("priority".into(), num(v.unwrap().parse::<f64>().unwrap_or(0.0)));
                }
                "DURATION" => { let t = self.next(); let t = self.seconds(t.as_deref())?; if !(t > 0.0) { return fail("BAD DURATION"); } set.insert("duration".into(), num(t)); }
                "LOOP" => { set.insert("duration".into(), Value::Null); }
                "ONTAKE" => { let v = pick(self, &k, &["STOP", "KEEP"])?; set.insert("stopOnTake".into(), json!(v == "stop")); }
                "EXCLUSIVE" => {
                    let v = if !self.end() && !WORDS.contains(&self.pw().unwrap_or_default().as_str()) { self.next() } else { None };
                    if let Some(v) = &v { if !is_id(v) { return fail(format!("BAD NAME {}", v.to_uppercase())); } }
                    set.insert("exclusive".into(), v.map_or(Value::Null, |v| json!(v)));
                }
                "STEPS" => {
                    let mut steps: Vec<Value> = vec![];
                    loop {
                        let pw = self.pw().unwrap_or_default();
                        let nxt_num = self.peek(1).map_or(false, is_num);
                        let step_end = self.end() || (WORDS.contains(&pw.as_str()) && !(pw == "OUT" && !nxt_num));
                        if step_end { break; }
                        let s2 = pw;
                        if s2 == "FULL" || s2 == "OUT" { self.next(); steps.push(json!({ "intensity": if s2 == "FULL" { 100 } else { 0 } })); }
                        else if pal_kind(&s2).is_some() || s2 == "PALETTE" { let id = self.object(false)?.map(|o| o.id).unwrap_or_default(); steps.push(json!({ "preset": id })); }
                        else { return fail(format!("BAD STEP {}", self.peek(0).unwrap_or("").to_uppercase())); }
                    }
                    if steps.is_empty() { return fail("STEPS NEEDS PALETTES"); }
                    set.insert("steps".into(), json!(steps));
                }
                _ => {}
            }
        }
        if set.is_empty() { return fail("NOTHING TO SET"); }
        Ok(Value::Object(set))
    }

    fn selection_and_rest(&mut self, space: String) -> R<Value> {
        let show = self.show;
        let ctx = self.ctx;
        let mut items: Vec<String> = vec![];
        let mut edits = false;
        let mut last_group = false;
        let mut sign = String::new();
        let item_start = |p: &Self| {
            let k = p.pw().unwrap_or_default();
            let t = p.peek(0).unwrap_or("");
            k == "CH" || k == "FIX" || k == "GROUP" || is_num(t) || range(t).is_some() || addr(t).is_some() || is_signed(t) || k == "+" || k == "-"
        };
        let ch_item = |p: &Self, a: &str, b: Option<&str>| -> R<Vec<String>> {
            if !is_int(a) { return fail(format!("BAD CH {}", a.to_uppercase())); }
            if let Some(b) = b {
                if !is_int(b) { return fail(format!("BAD CH {}", b.to_uppercase())); }
                let (x, y): (f64, f64) = (a.parse().unwrap_or(0.0), b.parse().unwrap_or(0.0));
                let (lo, hi) = (x.min(y), x.max(y));
                let numbered = show["fixtures"].as_object().map_or(false, |o| o.keys().any(|id| is_int(id) && id.parse::<f64>().map_or(false, |n| n >= lo && n <= hi)));
                let mut by_addr = if numbered { vec![] } else { addressed(show, &space, &|n| n >= lo && n <= hi) };
                if !by_addr.is_empty() {
                    by_addr.sort_by(|p, q| p["address"].as_f64().partial_cmp(&q["address"].as_f64()).unwrap());
                    return Ok(by_addr.iter().map(|f| format!("fix:{}", s(&f["id"]))).collect());
                }
                return Ok(vec![format!("range:{}-{}", js_num(x), js_num(y))]);
            }
            let n: f64 = a.parse().unwrap_or(0.0);
            if show["fixtures"].get(js_num(n)).is_none() {
                let by_addr = addressed(show, &space, &|v| v == n);
                if by_addr.len() > 1 { return fail(format!("AMBIGUOUS CH {} \u{b7} USE FIX NAME OR U/A", js_num(n))); }
                if let Some(f) = by_addr.first() { return Ok(vec![format!("fix:{}", s(&f["id"]))]); }
            }
            let _ = p;
            Ok(vec![format!("fix:{}", js_num(n))])
        };
        let find_group = |r: &str| find_in(&show["groups"], r, true, None);
        macro_rules! number_item {
            ($self:ident, $n:expr) => {{
                let n: String = $n;
                if last_group {
                    let Some(id) = find_group(&n) else { return fail(format!("NO GROUP {n}")); };
                    vec![format!("group:{id}")]
                } else if $self.pw_is("THRU") {
                    $self.next();
                    if $self.pw_is("THRU") {
                        $self.next();
                        let mc = max_channel(show);
                        let hi = if mc != 0.0 { mc } else { max_address(show, &space) };
                        if hi == 0.0 { return fail("NO CHANNELS"); }
                        ch_item($self, &n, Some(&js_num(hi)))?
                    } else { let b = $self.next(); ch_item($self, &n, b.as_deref())? }
                } else { ch_item($self, &n, None)? }
            }};
        }
        if self.pw_is("+") || self.pw_is("-") || self.peek(0).map_or(false, is_signed) { edits = true; }
        while !self.end() && item_start(self) {
            let k = self.pw().unwrap_or_default();
            let t = self.peek(0).unwrap_or("").to_string();
            if k == "+" || k == "-" {
                self.next(); sign = if k == "-" { "-".into() } else { String::new() };
                if self.end() || !item_start(self) { return fail(format!("{k} WHAT")); }
                continue;
            }
            let item: Vec<String>;
            if is_signed(&t) { self.next(); sign = if t.starts_with('-') { "-".into() } else { String::new() }; item = number_item!(self, t[1..].to_string()); }
            else if k == "CH" {
                self.next(); last_group = false;
                let Some(a) = self.next() else { return fail("CH WHAT") };
                item = if let Some((x, y)) = range(&a) { ch_item(self, x, Some(y))? } else { number_item!(self, a) };
            } else if k == "FIX" {
                self.next(); last_group = false;
                let Some(a) = self.next() else { return fail("FIX WHAT") };
                if is_int(&a) { item = if !self.pw_is("THRU") && show["fixtures"].get(&a).is_some() { vec![format!("fix:{a}")] } else { number_item!(self, a) }; }
                else { let Some(id) = find_in(&show["fixtures"], &a, false, Some("label")) else { return fail(format!("NO FIX {}", a.to_uppercase())) }; item = vec![format!("fix:{id}")]; }
            } else if k == "GROUP" {
                self.next(); last_group = true;
                let Some(a) = self.next() else { return fail("GROUP WHAT") };
                let Some(id) = find_group(&a) else { return fail(format!("NO GROUP {}", a.to_uppercase())) };
                item = vec![format!("group:{id}")];
            } else if let Some((x, y)) = range(&t) { self.next(); item = ch_item(self, x, Some(y))?; }
            else if let Some((x, y)) = addr(&t) { self.next(); item = vec![format!("addr:{}/{}", js_num(x.parse().unwrap_or(0.0)), js_num(y.parse().unwrap_or(0.0)))]; }
            else { self.next(); item = number_item!(self, t.clone()); }
            for one in item { items.push(format!("{sign}{one}")); }
            sign = String::new();
        }
        let mut selection: Option<Vec<String>> = None;
        if !items.is_empty() {
            let sel = if edits { let mut v = ctx.selection.clone(); v.extend(items.iter().cloned()); v } else { items.clone() };
            if edits && ctx.selection.is_empty() && items[0].starts_with('-') { return fail("NOTHING SELECTED"); }
            let stripped: Vec<String> = items.iter().map(|x| x.strip_prefix('-').unwrap_or(x).to_string()).collect();
            let (_, errors) = expand_targets(show, None, &stripped);
            if let Some(e) = errors.into_iter().next() { return fail(e); }
            selection = Some(sel);
        }
        let line_targets = selection.clone();
        let targets: Vec<String> = selection.clone().unwrap_or_else(|| ctx.selection.clone());
        let with_sel = |mut r: Value| -> Value { if let Some(s) = &selection { r["selection"] = json!(s); } r };
        if self.end() {
            let Some(sel) = &selection else { return fail(format!("UNRECOGNIZED {}", self.tokens[0].to_uppercase())) };
            return Ok(json!({ "ok": true, "force": self.force, "commands": [], "echo": print_targets(show, sel), "selection": sel }));
        }
        if line_targets.is_some() { self.glued_label(); }
        if self.pw_is("LABEL") && line_targets.is_some() {
            self.next();
            let lt = line_targets.as_ref().unwrap();
            if !(lt.len() == 1 && lt[0].starts_with("group:")) { return fail("LABEL NAMES ONE GROUP: GROUP n LABEL TEXT"); }
            let name = self.rest(); self.i = self.tokens.len();
            if name.is_empty() { return fail("LABEL NEEDS TEXT"); }
            return Ok(with_sel(self.out(vec![json!({ "op": "label", "kind": "group", "id": lt[0][6..], "name": name })])));
        }
        // ---- place ----
        if self.pw_is("PLACE") {
            self.next();
            if ctx.mode != "edit" { return fail("PLACE IS EDIT ONLY"); }
            if targets.is_empty() { return fail("NOTHING SELECTED"); }
            let (fixtures, errors) = expand_targets(show, Some(&space), &targets);
            if let Some(e) = errors.into_iter().next() { return fail(e); }
            if fixtures.is_empty() { return fail("NOTHING SELECTED"); }
            let mut pos = Value::Null;
            if self.pw_is("OFF") { self.next(); }
            else {
                let xs = self.next(); let ys = self.next();
                let (Some(xs), Some(ys)) = (xs, ys) else { return fail("PLACE NEEDS X Y OR OFF") };
                for v in [&xs, &ys] { if !is_num(v) || parse_num(v) > 100.0 { return fail(format!("BAD PLACE {} \u{b7} 0 TO 100", v.to_uppercase())); } }
                if fixtures.len() > 1 { return fail("PLACE X Y TAKES ONE FIXTURE"); }
                pos = json!({ "x": num(parse_num(&xs)), "y": num(parse_num(&ys)) });
            }
            self.done()?;
            let mut m = Map::new();
            for f in fixtures { m.insert(f, pos.clone()); }
            return Ok(with_sel(self.out(vec![json!({ "op": "place", "positions": Value::Object(m) })])));
        }
        // ---- record / update ----
        if self.pw_is("RECORD") || self.pw_is("UPDATE") {
            let mode = if self.next().map(|t| word_of(&t)).as_deref() == Some("UPDATE") { "update" } else { "record" };
            if self.pw_is("SAFE") {
                self.next();
                let mut cmd = json!({ "op": "record", "space": space, "kind": "safe", "mode": mode });
                while !self.end() { let k = self.next().map(|t| word_of(&t)).unwrap_or_default(); if k == "REPLACE" && mode == "record" { cmd["replace"] = json!(true); } else { return fail(format!("UNRECOGNIZED {k}")); } }
                if let Some(lt) = &line_targets { if !lt.is_empty() { cmd["targets"] = json!(lt); } }
                return Ok(with_sel(self.out(vec![cmd])));
            }
            let mut o = self.object(true)?;
            if o.is_none() {
                let Some((k, id)) = ctx.open.clone() else { return fail(format!("{} WHAT", if mode == "update" { "UPDATE" } else { "RECORD" })) };
                o = Some(Obj { kind: k, id, number: None, palette: None, is_new: false });
            }
            let o = o.unwrap();
            if mode == "update" && o.is_new { return fail(format!("NO {}", object_text(show, &o.kind, &o.id, o.number.as_ref(), o.palette.as_deref()).to_uppercase())); }
            let mut cmd = json!({ "op": "record", "space": space, "kind": o.kind, "id": o.id, "mode": mode });
            if let Some(n) = &o.number { cmd["number"] = n.clone(); }
            if let Some(p) = &o.palette { cmd["palette"] = json!(p); }
            if let Some(n) = self.new_name.take() { cmd["name"] = json!(n); }
            while !self.end() {
                self.glued_label();
                let k = self.next().map(|t| word_of(&t)).unwrap_or_default();
                if k == "REPLACE" { cmd["replace"] = json!(true); }
                else if k == "LABEL" { let t = self.rest(); self.i = self.tokens.len(); if t.is_empty() { return fail("LABEL NEEDS TEXT"); } cmd["name"] = json!(t); }
                else if k == "STAGE" { cmd["stage"] = json!(true); }
                else if k == "PALETTE" && mode == "update" { cmd["presets"] = json!("preset"); }
                else if k == "ONLY" && mode == "update" { cmd["presets"] = json!("look"); }
                else if o.kind == "fx" && FX_TYPE_WORDS.contains(&k.as_str()) { cmd["type"] = json!(k.to_lowercase()); }
                else if o.kind == "fx" && (k == "INTENSITY" || param_words().contains(&k)) { cmd["param"] = json!(k.to_lowercase()); }
                else if o.kind == "fx" && k == "PARAM" {
                    let v = self.next().map(|t| word_of(&t));
                    match v { Some(v) if v == "INTENSITY" || param_words().contains(&v) => { cmd["param"] = json!(v.to_lowercase()); } other => return fail(format!("BAD PARAM {}", other.unwrap_or_default()).trim().to_string()) }
                }
                else { return fail(format!("UNRECOGNIZED {k}")); }
            }
            let t_sel: Vec<String> = if o.kind == "preset" || o.kind == "group" || (o.kind == "fx" && mode == "record") { targets.clone() } else { line_targets.clone().unwrap_or_default() };
            if !t_sel.is_empty() { cmd["targets"] = json!(t_sel); }
            if (o.kind == "group" || (o.kind == "fx" && mode == "record")) && t_sel.is_empty() { return fail("NOTHING SELECTED"); }
            if ["look", "overlay", "fx"].contains(&o.kind.as_str()) && !o.is_new && s(&show[sect(&o.kind)][&o.id]["space"]) != space {
                return fail(format!("{} IS IN {}", object_text(show, &o.kind, &o.id, None, None).to_uppercase(), s(&show[sect(&o.kind)][&o.id]["space"]).to_uppercase()));
            }
            return Ok(with_sel(self.out(vec![cmd])));
        }
        // ---- set ----
        let other_param = |k: &str| {
            let p = k.to_lowercase();
            let ident = p.chars().next().map_or(false, |c| c.is_ascii_lowercase()) && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            ident && !known().contains(k) && show["spaces"][&space]["fixtures"].as_array().map_or(false, |a| a.iter().filter_map(|f| f.as_str()).any(|f| match &show["fixtures"][f]["params"] {
                Value::Array(ps) => ps.iter().any(|x| x.as_str() == Some(&p)), Value::Object(o) => o.contains_key(&p), _ => false }))
        };
        let mut values = Map::new();
        let mut presets: Vec<String> = vec![];
        let mut t: Option<Value> = None;
        let mut out_of = false;
        let mut any = false;
        while !self.end() {
            let k = self.pw().unwrap_or_default();
            if k == "AT" {
                self.next();
                if self.end() { out_of = true; break; }
                if self.is_pal() { let id = self.pal()?; presets.push(id); any = true; continue; }
                if self.pw_is("TIME") { out_of = true; continue; }
                let v = self.level_after_at()?;
                values.insert("intensity".into(), v); any = true;
            } else if k == "FULL" || k == "OUT" { self.next(); values.insert("intensity".into(), json!(if k == "FULL" { 100 } else { 0 })); any = true; }
            else if k == "XY" {
                self.next();
                let (a, b) = (self.next(), self.next());
                let (Some(a), Some(b)) = (a, b) else { return fail("XY NEEDS x AND y") };
                if !is_num(&a) || parse_num(&a) > 0.8 { return fail(format!("BAD XY {a}")); }
                if !is_num(&b) || parse_num(&b) > 0.9 { return fail(format!("BAD XY {b}")); }
                values.insert("x".into(), num(parse_num(&a))); values.insert("y".into(), num(parse_num(&b))); any = true;
            } else if k == "INTENSITY" || param_words().contains(&k) || other_param(&k) {
                self.next();
                let p = k.to_lowercase();
                if self.is_pal() { let id = self.pal()?; values.insert(p, json!({ "preset": id })); any = true; continue; }
                let Some(v) = self.next() else { return fail(format!("{k} NEEDS A VALUE")) };
                if p == "intensity" { let lv = self.level_tok(Some(&v), true)?; let lv = self.swallow_percent(lv); values.insert(p, lv); }
                else if is_signed(&v) && range_of(&p).0 >= 0.0 { values.insert(p, json!({ "rel": num(parse_signed(&v)) })); }
                else if is_num(&v) || is_signed(&v) {
                    let (lo, hi) = range_of(&p);
                    let n = if is_signed(&v) { parse_signed(&v) } else { parse_num(&v) };
                    if n < lo || n > hi { return fail(format!("BAD {k} {v}")); }
                    values.insert(p, num(n));
                } else { return fail(format!("BAD {k} {}", v.to_uppercase())); }
                any = true;
            } else if self.is_pal() { let id = self.pal()?; presets.push(id); any = true; }
            else if k == "TIME" { self.next(); let x = self.next(); t = Some(self.time(x.as_deref())?); }
            else { return fail(format!("UNRECOGNIZED {}", self.peek(0).unwrap_or("").to_uppercase())); }
        }
        if targets.is_empty() {
            // A palette named alone with nothing selected opens it, like LOOK name: bare UPDATE and LABEL then act on it.
            if presets.len() == 1 && values.is_empty() && t.is_none() && !out_of {
                let id = presets[0].clone();
                return Ok(json!({ "ok": true, "force": self.force, "commands": [], "echo": object_text(show, "preset", &id, None, None), "open": { "kind": "preset", "id": id } }));
            }
            return fail("NOTHING SELECTED");
        }
        if out_of {
            if any { return fail("AT NEEDS A LEVEL"); }
            let mut c = json!({ "op": "clear", "space": space, "layer": self.layer, "targets": targets });
            if let Some(t) = t { c["time"] = t; }
            return Ok(with_sel(self.out(vec![c])));
        }
        if !any { return fail("NOTHING TO SET"); }
        let mut cmd = json!({ "op": "set", "space": space, "layer": self.layer, "targets": targets });
        if !values.is_empty() { cmd["values"] = Value::Object(values); }
        if !presets.is_empty() { cmd["presets"] = json!(presets); }
        if let Some(t) = t { cmd["time"] = t; }
        Ok(with_sel(self.out(vec![cmd])))
    }
}

fn starts_known(tok: &str, show: &Value) -> bool {
    let t = tok.to_uppercase();
    if t.is_empty() { return false; }
    if KEYWORDS.iter().any(|w| w.starts_with(&t) && *w != t) || param_words().iter().any(|w| w.starts_with(&t) && *w != t) { return true; }
    for sec in ["looks", "overlays", "fx", "groups", "fixtures", "presets", "spaces"] {
        if let Some(o) = show[sec].as_object() {
            if o.values().any(|x| { let id = js_str(&x["id"]).to_uppercase(); id.starts_with(&t) && id != t }) { return true; }
        }
    }
    false
}

/// `parse(line, ctx, show)`: see the top of this file.
pub fn parse(line: &str, ctx: &Ctx, show: &Value) -> Value {
    let Tokens { tokens, force, bangs, spans, text } = tokenize(line);
    let mut p = P { show, ctx, tokens, spans, text, i: 0, past_end: false, force, bangs, space: ctx.space.clone(), layer: if ctx.mode == "run" { "manual".into() } else { "programmer".into() }, new_name: None };
    match p.run() {
        Ok(v) => v,
        Err(Fail(message)) => {
            let echo = p.tokens.join(" ").to_uppercase();
            let (incomplete, at) = blame(line, &p, &message);
            json!({ "ok": false, "force": p.force, "commands": [], "message": message, "echo": echo, "incomplete": incomplete, "at": at })
        }
    }
}

fn blame(line: &str, p: &P, message: &str) -> (bool, Value) {
    let words: HashSet<String> = message.to_uppercase().split_whitespace().map(String::from).collect();
    let n = p.tokens.len() as i64;
    let mut k: i64 = -1;
    let mut j = (p.i as i64).min(n - 1);
    while j >= 0 { if words.contains(&p.tokens[j as usize].to_uppercase()) { k = j; break; } j -= 1; }
    let last = n - 1;
    let typing_last = k == last && !line.ends_with(char::is_whitespace) && k >= 0 && starts_known(&p.tokens[k as usize], p.show);
    let incomplete = p.past_end || typing_last || (p.i as i64 >= n && k != last);
    if k < 0 && !incomplete { k = (p.i as i64).min(last); }
    let at = if k >= 0 { p.spans.get(k as usize).map_or(Value::Null, |(a, b)| json!([a, b])) } else { Value::Null };
    (incomplete, at)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn show() -> Value {
        json!({ "spaces": { "main": { "name": "Main", "fixtures": ["101", "102"] } },
            "fixtures": { "101": { "id": "101", "space": "main", "label": "A", "address": 1, "params": [] }, "102": { "id": "102", "space": "main", "label": "B", "address": 4, "params": [] } },
            "looks": { "day": { "id": "day", "name": "Day", "space": "main", "number": 1 } }, "overlays": {}, "fx": {}, "groups": {}, "presets": {}, "effectsBus": { "recipes": {} } })
    }
    fn ctx() -> Ctx { Ctx { space: "main".into(), mode: "edit".into(), ..Default::default() } }
    #[test]
    fn record_takes_a_name_of_several_words() {
        for (line, id, name, stage) in [("RECORD LOOK Night Wash", "night-wash", "Night Wash", false), ("RECORD OVERLAY Warm Wash", "warm-wash", "Warm Wash", false),
            ("RECORD LOOK Night's Wash STAGE", "night-s-wash", "Night's Wash", true), ("RECORD LOOK Day Look", "day-look", "Day Look", false)] {
            let r = parse(line, &ctx(), &show());
            assert_eq!(r["ok"], true, "{line}: {r}");
            let c = &r["commands"][0];
            assert_eq!((c["id"].as_str(), c["name"].as_str(), c["stage"] == true), (Some(id), Some(name), stage), "{line}: {r}");
        }
        assert_eq!(parse("RECORD LOOK Night", &ctx(), &show())["commands"][0]["id"], "Night");
        // An existing look found by its full name is re-recorded, not duplicated.
        let mut sh = show();
        sh["looks"]["night-wash"] = json!({ "id": "night-wash", "name": "Night Wash", "space": "main", "number": 2 });
        assert_eq!(parse("RECORD LOOK Night Wash", &ctx(), &sh)["commands"][0]["id"], "night-wash");
    }
    #[test]
    fn a_double_bang_on_a_look_change_cuts_effects() {
        for (line, echo) in [("TAKE day !!", "TAKE LOOK day!!"), ("BACK!!", "BACK!!"), ("RELEASE !!", "RELEASE!!")] {
            let r = parse(line, &ctx(), &show());
            assert_eq!(r["commands"][0]["cutFx"], json!(true), "{line}: {r}");
            assert_eq!(r["echo"], echo, "{line}");
        }
        assert!(parse("TAKE day !", &ctx(), &show())["commands"][0].get("cutFx").is_none());
    }
    #[test]
    fn recordings_are_taken_and_released_like_looks() {
        let mut show = show();
        show["recordings"] = json!({ "intro": { "id": "intro", "name": "Intro", "number": 5, "space": "main" } });
        for (line, on, cut) in [("TAKE REC 5", true, false), ("take rec intro", true, false), ("RELEASE REC", false, false), ("RELEASE REC intro!!", false, true)] {
            let r = parse(line, &ctx(), &show);
            let c = &r["commands"][0];
            assert_eq!((c["op"].as_str(), c["on"].as_bool(), c["cut"] == true), (Some("rec"), Some(on), cut), "{line}: {r}");
            assert_eq!(parse(r["echo"].as_str().unwrap(), &ctx(), &show)["commands"][0], *c, "{line} echoes back: {r}");
        }
        assert_eq!(parse("TAKE REC 5", &ctx(), &show)["commands"][0]["rec"], "intro");
        assert_eq!(parse("RELEASE REC", &ctx(), &show)["commands"][0]["rec"], "all");
        assert_eq!(parse("TAKE REC 9", &ctx(), &show)["ok"], false);
    }
    #[test]
    fn take_and_set() {
        let r = parse("take day time 3", &ctx(), &show());
        assert_eq!(r["commands"][0], json!({ "op": "fire", "space": "main", "look": "day", "fade": 3 }));
        assert_eq!(r["echo"], "TAKE LOOK day TIME 3");
        let r = parse("101T102A50", &ctx(), &show());
        assert_eq!(r["echo"], "CH 101 THRU 102 AT 50");
        assert_eq!(r["commands"][0]["targets"], json!(["range:101-102"]));
    }
    #[test]
    fn errors_point_at_the_word() {
        let r = parse("TAKE LOOK nope", &ctx(), &show());
        assert_eq!((r["ok"].clone(), r["message"].as_str().unwrap()), (json!(false), "NO LOOK NOPE"));
        assert_eq!(r["at"], json!([10, 14]));
        assert_eq!(parse("TAKE LOOK", &ctx(), &show())["incomplete"], true);
    }
    #[test]
    fn output_verbs() {
        let c = |l: &str| parse(l, &ctx(), &show());
        assert_eq!(c("note Stage label  overlaps")["commands"][0], json!({ "op": "devnote", "text": "Stage label  overlaps" }));
        assert_eq!(c("note")["ok"], false);
        assert_eq!(c("output off")["commands"][0], json!({ "op": "output", "action": "off" }));
        assert_eq!(c("OUTPUT BACKUP")["echo"], "OUTPUT BACKUP");
        assert_eq!(c("output release")["commands"][0]["action"], "release");
        assert_eq!(c("output kill")["commands"][0], json!({ "op": "output", "action": "kill", "how": "stop" }));
        let r = c("output kill terminate");
        assert_eq!((r["commands"][0]["how"].clone(), r["echo"].clone()), (json!("terminate"), json!("OUTPUT KILL TERMINATE")));
        assert_eq!(c("output")["ok"], false);
        assert_eq!(c("output sideways")["ok"], false);
        assert_eq!(c("output off now")["ok"], false);
    }
}
#[cfg(test)]
mod palette_tests {
    use super::*;
    fn show() -> Value {
        json!({ "spaces": { "main": { "name": "Main", "fixtures": ["101", "102"] } },
            "fixtures": { "101": { "id": "101", "space": "main", "label": "A", "address": 1, "params": [] }, "102": { "id": "102", "space": "main", "label": "B", "address": 4, "params": [] } },
            "looks": {}, "overlays": {}, "fx": {}, "groups": { "keys": { "id": "keys", "name": "Keys", "number": 1, "members": ["101", "102"] } },
            "presets": { "cp5": { "id": "cp5", "name": "Warm", "number": 5, "palette": "color", "values": {} }, "ip3": { "id": "ip3", "number": 3, "palette": "intensity", "values": {} },
                "pr2": { "id": "pr2", "number": 2, "palette": "all", "values": {} }, "ip5": { "id": "ip5", "number": 5, "palette": "intensity", "values": {} }, "day": { "id": "day", "name": "Key day", "values": {} } },
            "effectsBus": { "recipes": {} } })
    }
    fn run(l: &str) -> Value { parse(l, &Ctx { space: "main".into(), mode: "edit".into(), ..Default::default() }, &show()) }

    #[test]
    fn position_lines() {
        let mut sh = show();
        sh["spaces"]["main"]["talentPositions"] = json!({ "desk_a": { "name": "Desk A", "key": "keys" } });
        let ctx = Ctx { space: "main".into(), mode: "edit".into(), ..Default::default() };
        let cmd = |l: &str| { let r = parse(l, &ctx, &sh); assert_eq!(r["ok"], true, "{l:?} -> {}", r["message"]); r["commands"][0].clone() };
        let m = |l: &str| parse(l, &ctx, &sh)["message"].as_str().unwrap_or("").to_string();
        assert_eq!(cmd("POSITION Desk A FILL keys BACK NONE"), json!({ "op": "position", "space": "main", "position": "desk_a", "fill": "keys", "back": null }));
        // A group or a position may be called by a role word; the words right after a role are its group.
        assert_eq!(cmd("POSITION Desk A KEY keys FILL keys")["fill"], "keys");
        assert_eq!(cmd("POSITION Back Wall KEY keys")["name"], "Back Wall");
        assert_eq!(cmd("POSITION \"Riser Side\" KEY keys")["name"], "Riser Side");
        assert_eq!(cmd("POSITION Weather Wall KEY GROUP 1"), json!({ "op": "position", "space": "main", "name": "Weather Wall", "key": "keys" }));
        assert_eq!(cmd("POSITION Couch")["name"], "Couch");
        assert_eq!(cmd("LABEL POSITION Desk A Couch")["name"], "Couch");
        assert_eq!(cmd("DELETE POSITION desk a")["remove"], true);
        assert_eq!(cmd("IMPORT POSITIONS FROM studio-b SPACE News!"), json!({ "op": "positionimport", "space": "main", "from": "studio-b", "fromSpace": "News", "replace": true }));
        assert_eq!(m("POSITION Desk A"), "POSITION DESK A EXISTS · SAY KEY, FILL, BACK OR SIDE");
        assert_eq!(m("POSITION Desk A KEY nope"), "NO GROUP NOPE");
        assert_eq!(m("DELETE POSITION Sofa"), "NO POSITION SOFA");
        assert_eq!(parse("POSITIONS", &ctx, &sh)["go"]["id"], "positions");
    }

    #[test]
    fn palette_lines_parse() {
        for l in ["GROUP keys CP 5", "GROUP keys CP5", "group 1 cp 5", "101 CP 5", "101 THRU 102 CP5", "GROUP keys CP 5 TIME 2", "GROUP keys CP 5 AT 50", "GROUP keys IP 3", "GROUP keys PR 2",
            "GROUP keys PRESET 2", "GROUP keys PR2", "GROUP keys PALETTE Warm", "GROUP keys PALETTE 2", "GROUP keys CP 5 IP 3", "GROUP keys IP 3 CP 5", "GROUP keys CP 05", "101 HUE CP 5",
            "GROUP keys CP warm", "GROUP keys CP Warm", "GROUP keys PALETTE day", "GROUP keys PR day", "RECORD CP 7", "RECORD CP5", "RECORD CP 7 LABEL Warm", "RECORD CP 5!", "RECORD CP 5 REPLACE",
            "UPDATE CP 5", "DELETE CP5", "COPY CP 5 TO 6", "C CP5 TO 6", "MOVE CP 5 TO 9", "MV CP5 TO 9", "LABEL CP 5 Warm"] {
            let r = run(l);
            assert_eq!(r["ok"], true, "{l:?} -> {}", r["message"]);
        }
    }
    #[test]
    fn palette_by_number_or_name_resolves_to_the_same_palette() {
        assert_eq!(run("GROUP keys CP warm")["commands"], run("GROUP keys CP 5")["commands"]);
        assert_eq!(run("GROUP keys PALETTE 3")["commands"], run("GROUP keys IP 3")["commands"]);
        // The panel fills in a name with its spaces taken out (Q.cliName).
        assert_eq!(run("GROUP keys PR KeyDay")["commands"][0]["presets"], json!(["day"]));
    }
    #[test]
    fn palette_errors_say_what_is_missing() {
        let m = |l: &str| run(l)["message"].as_str().unwrap_or("").to_string();
        assert_eq!(m("GROUP keys CP 99"), "NO CP 99");
        assert_eq!(m("GROUP keys CP 3"), "NO CP 3 · IP 3 EXISTS");
        assert_eq!(m("GROUP keys CP nope"), "BAD CP NOPE");
        assert_eq!(m("GROUP keys PALETTE 5"), "NO PRESET 5");
        assert_eq!(run("CP 5")["open"]["kind"], "preset"); // alone with nothing selected: opens it (#19)
        assert_eq!(m("CP 5 TIME 2"), "NOTHING SELECTED");
        assert_eq!(m("GROUP keys CP"), "BAD CP");
    }
    /// Typos around valid lines: never a panic, a failure always carries a message, an `at` span stays inside the line.
    #[test]
    fn near_miss_lines_never_panic() {
        let seeds = ["GROUP keys CP 5 TIME 2", "101 THRU 102 IP 3 AT 50", "RECORD CP 7 LABEL Warm", "COPY CP 5 TO 6", "HUE CP 5", "GROUP keys PALETTE Warm"];
        let mut n = 0;
        for seed in seeds {
            let cs: Vec<char> = seed.chars().collect();
            let mut variants = vec![seed.to_lowercase(), seed.replace(' ', "  "), seed.replace(' ', ""), format!("  {seed}  "), format!("{seed}!"), format!("{seed} ?")];
            for i in 0..cs.len() {
                let mut d = cs.clone(); d.remove(i); variants.push(d.iter().collect());
                let mut t = cs.clone(); t.insert(i, '~'); variants.push(t.iter().collect());
                if i + 1 < cs.len() { let mut w = cs.clone(); w.swap(i, i + 1); variants.push(w.iter().collect()); }
                variants.push(cs[..i].iter().collect());
            }
            for v in variants {
                n += 1;
                let r = run(&v);
                if r["ok"] != true {
                    assert!(r["message"].as_str().map_or(false, |m| !m.is_empty()), "no message for {v:?}");
                    if let Some(a) = r["at"].as_array() { assert!(a[1].as_u64().unwrap() as usize <= v.encode_utf16().count(), "span outside {v:?}"); }
                }
            }
        }
        assert!(n > 300);
    }
    /// Every documented example either parses or fails only for show state (missing object, empty selection, unfinished line).
    #[test]
    fn help_examples_fail_only_for_context() {
        let d: Value = serde_json::from_str(include_str!("../data/cli.json")).unwrap();
        let (mut bad, mut n) = (vec![], 0);
        for t in d["topics"].as_array().unwrap() {
            for e in t["examples"].as_array().unwrap() {
                let l = e[0].as_str().unwrap();
                n += 1;
                let r = run(l);
                if r["ok"] == true { continue; }
                let m = r["message"].as_str().unwrap_or("");
                let ctx_only = m.starts_with("NO ") || m == "NOTHING SELECTED" || m.ends_with(" WHAT") || m.contains("NEEDS");
                if !ctx_only { bad.push(format!("{l:?} -> {m}")); }
            }
        }
        assert!(n > 80);
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
}
#[cfg(test)]
mod name_tests {
    use super::*;
    fn show() -> Value {
        let look = |id: &str, name: &str, space: &str| json!({ "id": id, "name": name, "space": space });
        json!({ "spaces": { "main": { "name": "Main", "fixtures": [], "talentPositions": { "desk": { "name": "Desk" } } }, "news": { "name": "News", "fixtures": [] } }, "fixtures": {},
            "looks": { "a": look("a", "Cam 1-2", "main"), "b": look("b", "Cam 12", "main"), "c": look("c", "\u{591c}", "main"), "d": look("d", "Warm!", "main"), "e": look("e", "Warm", "main"),
                "s1": look("s1", "Standard", "main"), "s2": look("s2", "Standard", "news") },
            "overlays": {}, "fx": {}, "presets": {}, "groups": { "x": { "id": "x", "name": "15", "members": [] } },
            "effectsBus": { "recipes": { "f1": look("f1", "Fire", "main"), "f2": look("f2", "Fire", "news") } },
            "talent": { "p1": { "name": "\u{674e}" }, "p2": { "name": "Ann" } } })
    }
    fn run(l: &str, space: &str) -> Value { parse(l, &Ctx { space: space.into(), mode: "edit".into(), ..Default::default() }, &show()) }
    #[test]
    fn a_typed_name_finds_that_item_not_one_that_only_looks_alike() {
        for (line, id) in [("DELETE LOOK \"Cam 12\"", "b"), ("DELETE LOOK \"Cam 1-2\"", "a"), ("DELETE LOOK cam12", "b"), ("DELETE LOOK Warm", "e"), ("DELETE LOOK \u{591c}", "c"), ("DELETE GROUP 15", "x")] {
            assert_eq!(run(line, "main")["commands"][0]["id"], id, "{line}");
        }
        for line in ["DELETE LOOK \"Cam 1.3\"", "DELETE LOOK \u{663c}", "DELETE LOOK ~", "DELETE GROUP 1.5", "DELETE GROUP 1-5", "TALENT desk \u{738b}"] {
            let r = run(line, "main");
            assert_eq!(r["ok"], false, "{line}: {r}");
        }
        // Cam12 with no "Cam 12" in the show is the one name that reads so with its gaps closed.
        let mut sh = show();
        sh["looks"].as_object_mut().unwrap().remove("b");
        assert_eq!(parse("DELETE LOOK Cam12", &Ctx { space: "main".into(), mode: "edit".into(), ..Default::default() }, &sh)["commands"][0]["id"], "a");
        assert_eq!(run("TALENT desk \u{674e}", "main")["commands"][0]["person"], "p1");
    }
    #[test]
    fn a_name_used_in_two_spaces_means_the_one_in_this_space() {
        for (space, look, fx) in [("main", "s1", "f1"), ("news", "s2", "f2")] {
            let r = run("TAKE LOOK standard", space);
            assert_eq!((r["commands"][0]["look"].as_str(), r["commands"][0]["space"].as_str()), (Some(look), Some(space)), "{r}");
            assert_eq!(run("BUS fire", space)["commands"][0]["recipe"], fx);
        }
        // An id still finds its look from any space.
        assert_eq!(run("TAKE LOOK s1", "news")["commands"][0]["space"], "main");
    }
}
