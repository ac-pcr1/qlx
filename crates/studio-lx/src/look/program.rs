//! Programming: pure edits of the show document, worked out from the compiled show and a space's programmer
//! (port of `src/look/program.js`, with the checks from `commands.js`). Works on JSON: the "show" is the compiled show
//! as `program_view` builds it, the "doc" is the show file's own JSON. Every function returns the whole edited doc;
//! the caller reloads it (a bad edit is refused like a bad file) and swaps it in.
//!
//! What record stores: RECORD LOOK x = the programmer (and the open look it was typed over, as `base`); STAGE = what the
//! space shows now that differs from home; UPDATE LOOK x = the look plus the programmer; RECORD CP/IP/PR/PALETTE = the
//! selection's programmer values, as numbers, after which those programmer values point at the new palette; RECORD GROUP
//! = the selection, in order; RECORD FX = a new FX on the selection with its type's defaults.

use serde_json::{json, Map, Value};
use std::cmp::Ordering;

use super::cli_view::{js_order, parse_view};
use super::engine::LookEngine;
use super::params::{class_of, range_of, ParamClass, PARAMS};
use qlx_cli::util::{js_num, js_str, num as jnum};

pub struct Done {
    pub doc: Value,
    pub message: String,
    /// The programmer afterwards (RECORD of a palette points it at the palette).
    pub programmer: Option<Vec<Value>>,
}
pub struct Stop {
    pub message: String,
    pub ask: Option<Value>,
}
pub type Out = Result<Done, Stop>;

fn fail<T>(m: impl Into<String>) -> Result<T, Stop> { Err(Stop { message: m.into(), ask: None }) }
fn ask<T>(question: String, options: Vec<Value>) -> Result<T, Stop> {
    Err(Stop { message: question.clone(), ask: Some(json!({ "question": question, "options": options })) })
}
fn done(doc: Value, message: impl Into<String>) -> Out { Ok(Done { doc, message: message.into(), programmer: None }) }

pub fn up(s: &str) -> String { s.to_uppercase() }
fn js_trim(s: &str) -> String { s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}').to_string() }

/// Setup edits (patch, universes, triggers, output ...) and RESET STATE need the Setup PIN. Talent edits don't.
pub fn needs_setup(cmd: &Value) -> bool {
    let op = cmd["op"].as_str().unwrap_or("");
    (op == "config" && cmd["section"] != "talent") || op == "reset" || op == "pairtest" || op == "output"
}
fn ust(v: &Value) -> String { up(&js_str(v)) }
fn s_of(v: &Value) -> &str { v.as_str().unwrap_or("") }
fn num_of(v: &Value) -> Option<f64> { v.as_f64().filter(|n| n.is_finite()) }
fn is_obj(v: &Value) -> bool { v.is_object() }
fn truthy(v: &Value) -> bool {
    match v { Value::Null => false, Value::Bool(b) => *b, Value::Number(n) => n.as_f64().map_or(false, |n| n != 0.0 && !n.is_nan()), Value::String(s) => !s.is_empty(), _ => true }
}
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) { (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(), _ => a == b }
}
/// JavaScript `Math.round`: halves go up.
fn js_round(x: f64) -> f64 { (x + 0.5).floor() }
/// An entry value rounded as the show file keeps it; xy keeps 5 places.
pub fn round(v: f64) -> f64 { if v.abs() < 1.0 { js_round(v * 1e5) / 1e5 } else { js_round(v * 1000.0) / 1000.0 } }

pub fn section_of(kind: &str) -> &'static str {
    match kind { "look" => "looks", "overlay" => "overlays", "preset" => "presets", "group" => "groups", "fx" => "effects", _ => "" }
}
pub const CONFIG_SECTIONS: [&str; 9] = ["spaces", "fixtures", "profiles", "triggers", "output", "kiosks", "decks", "show", "talent"];
const KINDS: [&str; 5] = ["look", "overlay", "preset", "group", "fx"];
const FIELD_KINDS: [&str; 3] = ["look", "overlay", "fx"];
const NUMBERED: [&str; 5] = ["preset", "group", "look", "overlay", "fx"];
const LIBRARY: [&str; 3] = ["looks", "overlays", "effects"];

fn key(f: &str, p: &str) -> String { format!("{f}\u{0}{p}") }
fn unkey(k: &str) -> (&str, &str) { k.split_once('\u{0}').unwrap_or((k, "")) }

/// `Object.entries(v)` of an object, or nothing.
fn entries(v: &Value) -> Vec<(&String, &Value)> { v.as_object().map(|o| o.iter().collect()).unwrap_or_default() }
/// `delete o[k]`, keeping the order of the rest.
fn del(v: &mut Value, k: &str) { if let Some(o) = v.as_object_mut() { o.shift_remove(k); } }

// ---------------------------------------------------------------------------------------------------------------
// The compiled show, as the editing functions read it.

fn entry_json(f: &str, p: &str, v: &super::show::EntryVal) -> Value {
    match v {
        super::show::EntryVal::Num(n) => json!({ "f": f, "p": p, "v": jnum(*n) }),
        super::show::EntryVal::Preset(id) => json!({ "f": f, "p": p, "v": { "preset": id } }),
    }
}
fn entries_json(es: &[super::show::Entry]) -> Value { Value::Array(es.iter().map(|e| entry_json(&e.f, &e.p, &e.v)).collect()) }
fn timing_val(t: &super::params::TimingVal) -> Value {
    match t {
        super::params::TimingVal::Sec(n) => jnum(*n),
        super::params::TimingVal::Split { up, down } => { let mut o = Map::new(); if let Some(u) = up { o.insert("up".into(), jnum(*u)); } if let Some(d) = down { o.insert("down".into(), jnum(*d)); } Value::Object(o) }
        super::params::TimingVal::Missing => Value::Null,
    }
}

/// The parser's view of the show plus what editing reads: palette values, look and overlay entries, a space's SAFE entries
/// and fade.
pub fn program_view(eng: &LookEngine, doc: &Value) -> Value {
    let mut v = parse_view(eng, doc);
    let s = &eng.show;
    for (id, pre_) in &s.presets {
        let vals: Vec<(String, Value)> = pre_.values.iter().map(|(f, m)| (f.clone(), Value::Object(m.iter().map(|(p, n)| (p.clone(), jnum(*n))).collect()))).collect();
        v["presets"][id]["values"] = Value::Object(vals.into_iter().collect());
    }
    // Effects as the file has them, under the section the edits write, with the numbers they play by.
    for (id, e) in &s.effects {
        v["effects"][id] = doc["effects"][id].clone();
        if let Some(n) = e.number { v["effects"][id]["number"] = jnum(n); }
    }
    for (id, lk_) in &s.looks { v["looks"][id]["entries"] = entries_json(&lk_.entries); }
    for (id, ov_) in &s.overlays { v["overlays"][id]["entries"] = entries_json(&ov_.entries); v["overlays"][id]["merge"] = json!(ov_.merge); }
    for (id, sp_) in &s.spaces {
        v["spaces"][id]["safe"] = entries_json(&sp_.safe);
        v["spaces"][id]["fade"] = json!({ "intensity": timing_val(&sp_.fade.intensity) });
    }
    v
}

// ---------------------------------------------------------------------------------------------------------------
// Numbers and labels

fn first_free(used: &[f64]) -> f64 { let mut n = 1.0; while used.contains(&n) { n += 1.0; } n }
/// The next free number in a library section for a space (`nextLibraryNumber`).
pub fn next_library_number(section: &Value, space: &str) -> f64 {
    let used: Vec<f64> = entries(section).iter().filter(|(_, o)| o["space"] == space).filter_map(|(_, o)| o["number"].as_f64()).collect();
    first_free(&used)
}
fn number_ok(cmd: &Value) -> bool {
    let n = &cmd["number"];
    if LIBRARY.contains(&section_of(s_of(&cmd["kind"]))) { return num_of(n).map_or(false, |n| n > 0.0 && n <= 9_007_199_254_740_991.0); }
    num_of(n).map_or(false, |x| x > 0.0 && (s_of(&cmd["kind"]) == "group" || x.fract() == 0.0))
}
fn palette_word(p: &Value) -> &'static str { match p.as_str() { Some("color") => "CP", Some("intensity") => "IP", _ => "PR" } }

/// How an object is named in a message: GROUP 7, CP 5, LOOK DAY.
pub fn label(kind: &str, id: &str, show: &Value) -> String {
    let o = &show[section_of(kind)][id];
    if kind == "group" && !o["number"].is_null() { return format!("GROUP {}", js_str(&o["number"])); }
    if kind == "preset" && !o["number"].is_null() { return format!("{} {}", palette_word(&o["palette"]), js_str(&o["number"])); }
    format!("{} {}", if kind == "preset" { "PALETTE".to_string() } else { up(kind) }, up(id))
}

// ---------------------------------------------------------------------------------------------------------------
// Checks (commands.js `checkCommand` for the edit ops)

fn id_ok(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b[0].is_ascii_alphanumeric() && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
}
fn js_text(v: Option<&Value>) -> String { match v { None => "undefined".into(), Some(x) => js_str(x) } }
fn show_has(show: &Value, kind: &str, id: &str) -> bool { !show[section_of(kind)][id].is_null() }
fn space_known(show: &Value, sp: Option<&Value>, allow_all: bool) -> Option<String> {
    let s = sp.and_then(|v| v.as_str());
    if allow_all && s == Some("all") { return None; }
    if s.map_or(false, |s| !show["spaces"][s].is_null()) { None } else { Some(format!("no space \"{}\"", js_text(sp))) }
}
fn check_targets(cmd: &Value, required: bool) -> Option<String> {
    let t = cmd.get("targets").filter(|v| !v.is_null());
    let Some(t) = t else { return if required { Some("targets required".into()) } else { None } };
    let Some(a) = t.as_array() else { return Some("targets must be a list".into()) };
    if required && a.is_empty() { return Some("nothing selected".into()); }
    for x in a { if x.as_str().and_then(qlx_cli::targets::parse_target).is_none() { return Some(format!("bad target \"{}\"", js_str(x))); } }
    None
}
fn within(p: &str, v: f64) -> Option<String> {
    let (lo, hi) = range_of(p);
    (v < lo || v > hi).then(|| format!("{p} {} is outside {}..{}", js_num(v), js_num(lo), js_num(hi)))
}

/// What is wrong with an edit command (lowercase), or `None`.
pub fn check_edit(show: &Value, cmd: &Value) -> Option<String> {
    let op = s_of(&cmd["op"]);
    let sp = cmd.get("space");
    let kind = s_of(&cmd["kind"]);
    let id = s_of(&cmd["id"]);
    match op {
        "record" => {
            if let Some(e) = space_known(show, sp, false) { return Some(e); }
            let mode = s_of(&cmd["mode"]);
            if kind == "safe" {
                return if ["record", "update"].contains(&mode) { check_targets(cmd, false) } else { Some("mode must be record or update".into()) };
            }
            if !KINDS.contains(&kind) { return Some(format!("can't record a \"{}\"", js_text(cmd.get("kind")))); }
            if !["record", "update"].contains(&mode) { return Some("mode must be record or update".into()); }
            if !cmd["id"].as_str().map_or(false, id_ok) { return Some(format!("bad {kind} id \"{}\"", js_text(cmd.get("id")))); }
            if mode == "update" && !show_has(show, kind, id) { return Some(format!("no {kind} \"{id}\"")); }
            if kind == "preset" && !cmd["palette"].is_null() && !["intensity", "color", "all"].contains(&s_of(&cmd["palette"])) { return Some("palette must be intensity, color or all".into()); }
            if !cmd["number"].is_null() && !number_ok(cmd) { return Some("invalid number: use a positive number (whole for palettes)".into()); }
            if !cmd["name"].is_null() && !cmd["name"].as_str().map_or(false, |n| !n.trim().is_empty()) { return Some("a label must be text".into()); }
            if let Some(b) = cmd["base"].as_str() { if show["looks"][b].is_null() && show["overlays"][b].is_null() { return Some(format!("no look or overlay \"{b}\"")); } }
            else if !cmd["base"].is_null() { return Some(format!("no look or overlay \"{}\"", js_str(&cmd["base"]))); }
            if !cmd["presets"].is_null() && !["preset", "look"].contains(&s_of(&cmd["presets"])) { return Some("presets must be \"preset\" or \"look\"".into()); }
            if !cmd["type"].is_null() && (kind != "fx" || !["wave", "chase", "random"].contains(&s_of(&cmd["type"]))) { return Some("type must be wave, chase or random (FX only)".into()); }
            if !cmd["param"].is_null() && (kind != "fx" || !PARAMS.contains(&s_of(&cmd["param"]))) { return Some(format!("no parameter \"{}\"", js_str(&cmd["param"]))); }
            check_targets(cmd, kind == "group")
        }
        "delete" | "copy" | "label" | "fields" => {
            if !KINDS.contains(&kind) || (op == "fields" && !FIELD_KINDS.contains(&kind)) { return Some(format!("can't {op} a \"{}\"", js_text(cmd.get("kind")))); }
            if !show_has(show, kind, id) { return Some(format!("no {kind} \"{}\"", js_text(cmd.get("id")))); }
            if op == "copy" && !cmd["to"].as_str().map_or(false, id_ok) { return Some(format!("bad {kind} id \"{}\"", js_text(cmd.get("to")))); }
            if op == "copy" && !cmd["number"].is_null() && !NUMBERED.contains(&kind) { return Some(format!("a {kind} has no number")); }
            if op == "copy" && !cmd["number"].is_null() && !number_ok(cmd) { return Some("number must be above 0".into()); }
            if op == "label" && !cmd["name"].as_str().map_or(false, |n| !n.trim().is_empty()) { return Some("label needs a name".into()); }
            if op == "fields" && !is_obj(&cmd["set"]) { return Some("fields needs set: { ... }".into()); }
            if op == "fields" && !cmd["set"]["archived"].is_null() && (kind != "look" || !cmd["set"]["archived"].is_boolean()) { return Some("archived is a look field: true or false".into()); }
            None
        }
        "convert" => {
            let to = s_of(&cmd["to"]);
            if !["look", "overlay"].contains(&kind) || !["look", "overlay"].contains(&to) { return Some("convert is look <-> overlay".into()); }
            if !show_has(show, kind, id) { return Some(format!("no {kind} \"{}\"", js_text(cmd.get("id")))); }
            None
        }
        "move" => {
            if !NUMBERED.contains(&kind) { return Some(format!("can't move a \"{}\": MOVE changes a number", js_text(cmd.get("kind")))); }
            if !show_has(show, kind, id) { return Some(format!("no {kind} \"{}\"", js_text(cmd.get("id")))); }
            if number_ok(cmd) { None } else { Some("number must be above 0".into()) }
        }
        "home" => {
            let sp_id = sp.and_then(|v| v.as_str()).unwrap_or("");
            let sp_ = &show["spaces"][sp_id];
            if sp_.is_null() { return Some(format!("no space \"{}\"", js_text(sp))); }
            if cmd["profile"].is_null() == cmd["fixture"].is_null() { return Some("home needs a profile or a fixture".into()); }
            let fixtures = &show["fixtures"];
            let fx: Vec<&Value> = if !cmd["fixture"].is_null() {
                [&fixtures[s_of(&cmd["fixture"])]].into_iter().filter(|fix_| !fix_.is_null() && fix_["space"] == sp_id).collect()
            } else {
                sp_["fixtures"].as_array().map(|a| a.iter().filter_map(|f| f.as_str()).map(|f| &fixtures[f]).filter(|fix_| fix_["profile"] == cmd["profile"]).collect()).unwrap_or_default()
            };
            if fx.is_empty() {
                return Some(if !cmd["fixture"].is_null() { format!("no fixture \"{}\" in {sp_id}", js_str(&cmd["fixture"])) } else { format!("no {} fixtures in {sp_id}", js_str(&cmd["profile"])) });
            }
            let param = cmd["param"].as_str();
            if !param.map_or(false, |p| fx.iter().any(|fix_| fix_["params"].as_array().map_or(false, |a| a.iter().any(|x| x == p)))) { return Some(format!("no {} parameter there", js_str(&cmd["param"]))); }
            if !cmd["value"].is_null() {
                let Some(v) = num_of(&cmd["value"]) else { return Some("home value must be a number, or null to clear it".into()) };
                return within(param.unwrap(), v);
            }
            None
        }
        "lookchannel" | "lookchannels" => check_look_channel(show, cmd),
        "palvalue" => check_palvalue(show, cmd),
        "config" => {
            let section = s_of(&cmd["section"]);
            if !CONFIG_SECTIONS.contains(&section) { return Some(format!("can't configure \"{}\"", js_text(cmd.get("section")))); }
            let key: Vec<&Value> = match cmd.get("key") { None | Some(Value::Null) => vec![], Some(Value::Array(a)) => a.iter().collect(), Some(k) => vec![k] };
            if key.len() > 2 || key.iter().any(|k| !k.as_str().map_or(false, |k| !k.is_empty() && !k.starts_with('_'))) { return Some("key must be a name, or [name, name]".into()); }
            if key.is_empty() && !is_obj(&cmd["value"]) { return Some(format!("{section} must be an object")); }
            if cmd.get("value").is_none() { return Some("config needs a value (null deletes)".into()); }
            None
        }
        _ => None,
    }
}

fn params_has(fix_: &Value, p: &str) -> bool { fix_["params"].as_array().map_or(false, |a| a.iter().any(|x| x == p)) }

fn check_look_channel(show: &Value, cmd: &Value) -> Option<String> {
    let kind = s_of(&cmd["kind"]);
    let sp = s_of(&cmd["space"]);
    if kind != "look" && kind != "overlay" { return Some("channel edits need a look or overlay".into()); }
    let objects = &show[section_of(kind)];
    let id = s_of(&cmd["id"]);
    if objects.get(id).is_none() || objects[id]["space"] != sp { return Some(format!("no {kind} \"{}\" in {sp}", js_text(cmd.get("id")))); }
    if s_of(&cmd["op"]) == "lookchannels" {
        let Some(fixtures) = cmd["fixtures"].as_array().filter(|a| !a.is_empty()) else { return Some("select at least one programmed channel".into()) };
        let Some(level) = num_of(&cmd["level"]).filter(|l| (0.0..=100.0).contains(l)) else { return Some("intensity must be 0..100".into()) };
        let _ = level;
        let mut programmed: Vec<&str> = vec![];
        for e in objects[id]["entries"].as_array().into_iter().flatten() { let f = s_of(&e["f"]); if !programmed.contains(&f) { programmed.push(f); } }
        let mut seen: Vec<&Value> = vec![];
        for f in fixtures { if !seen.contains(&f) { seen.push(f); } }
        if fixtures.len() > programmed.len() || seen.len() != fixtures.len() { return Some("invalid programmed channel list".into()); }
        for f in fixtures {
            let Some(fid) = f.as_str().filter(|f| programmed.contains(f)) else { return Some("all selected channels must be programmed in this item".into()) };
            let fix_ = &show["fixtures"][fid];
            if fix_.is_null() || fix_["space"] != sp { return Some(format!("no fixture \"{fid}\" in {sp}")); }
            if !params_has(fix_, "intensity") { return Some(format!("fixture \"{fid}\" has no intensity")); }
        }
        return None;
    }
    let single = [cmd.clone()];
    let changes: &[Value] = match cmd.get("changes") { None => &single, Some(c) => match c.as_array() { Some(a) => a, None => return Some("invalid channel change count".into()) } };
    let nfix = show["spaces"][sp]["fixtures"].as_array().map_or(0, |a| a.len());
    if changes.is_empty() || changes.len() > nfix { return Some("invalid channel change count".into()); }
    let mut seen: Vec<&str> = vec![];
    for c in changes {
        let Some(fixture) = c["fixture"].as_str().filter(|_| is_obj(c)) else { return Some("channel edits need a fixture".into()) };
        let fix_ = &show["fixtures"][fixture];
        if fix_.is_null() || fix_["space"] != sp { return Some(format!("no fixture \"{fixture}\" in {sp}")); }
        if seen.contains(&fixture) { return Some(format!("duplicate fixture \"{fixture}\"")); }
        seen.push(fixture);
        if c["level"].is_null() && c.get("level").is_some() { continue; }
        if !params_has(fix_, "intensity") { return Some(format!("fixture \"{fixture}\" has no intensity")); }
        if !num_of(&c["level"]).map_or(false, |l| (0.0..=100.0).contains(&l)) { return Some("intensity must be 0..100".into()); }
    }
    None
}

fn check_palvalue(show: &Value, cmd: &Value) -> Option<String> {
    let id = s_of(&cmd["id"]);
    if show["presets"][id].is_null() { return Some(format!("no preset \"{}\"", js_text(cmd.get("id")))); }
    if let Some(g) = cmd.get("gel").filter(|g| !g.is_null()) { if !g.as_str().map_or(false, |s| s.chars().count() <= 40) { return Some("gel must be a short label, or null".into()); } }
    if let Some(set) = cmd.get("set") {
        let Some(o) = set.as_object() else { return Some("set must be { fixture: { param: value } }".into()) };
        if o.is_empty() || o.len() > 5000 { return Some("set needs fixtures".into()); }
        for (f, vals) in o {
            if show["fixtures"][f].is_null() { return Some(format!("no fixture \"{f}\"")); }
            for (p, v) in entries(vals) {
                if !PARAMS.contains(&p.as_str()) { return Some(format!("no parameter \"{p}\"")); }
                if v.is_null() { continue; }
                let Some(n) = num_of(v) else { return Some("value must be a number, or null to take it out".into()) };
                if let Some(e) = within(p, n) { return Some(e); }
            }
        }
        return None;
    }
    let Some(fixtures) = cmd["fixtures"].as_array().filter(|a| !a.is_empty() && a.len() <= 5000) else { return Some("palvalue needs fixtures: [ids]".into()) };
    if let Some(bad) = fixtures.iter().find(|f| f.as_str().map_or(true, |f| show["fixtures"][f].is_null())) { return Some(format!("no fixture \"{}\"", js_str(bad))); }
    let p = &cmd["param"];
    if p == "*" { return if cmd["value"].is_null() && cmd.get("value").is_some() { None } else { Some("param '*' only takes value null (take the fixtures out)".into()) }; }
    let Some(pn) = p.as_str().filter(|p| PARAMS.contains(p)) else { return Some(format!("no parameter \"{}\"", js_text(cmd.get("param")))) };
    if !fixtures.iter().any(|f| params_has(&show["fixtures"][s_of(f)], pn)) { return Some(format!("none of those fixtures has {pn}")); }
    if !(cmd["value"].is_null() && cmd.get("value").is_some()) {
        let Some(v) = num_of(&cmd["value"]) else { return Some("value must be a number, or null to take it out".into()) };
        return within(pn, v);
    }
    None
}

// ---------------------------------------------------------------------------------------------------------------
// compactSet and the palette helpers

/// `a.localeCompare(b)` for the ids that show files use: case-insensitive first, lower case before upper on a tie.
pub(super) fn locale_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| b.cmp(a))
}

type VMap = indexmap::IndexMap<String, Value>;

/// Turn per-fixture values back into a readable `set` block: where every member of a group (two or more fixtures, all in
/// this space) has the same value for a parameter, write it once against the group. Bigger groups first.
pub fn compact_set(show: &Value, space: Option<&str>, map: &VMap, excluded: &[String]) -> Value {
    let mut left: VMap = map.clone();
    let mut groups: Vec<(&String, &Value)> = entries(&show["groups"]).into_iter().filter(|(_, g)| {
        let m = g["members"].as_array().cloned().unwrap_or_default();
        m.len() >= 2 && m.iter().all(|f| {
            let f = s_of(f);
            !excluded.iter().any(|x| x == f) && !show["fixtures"][f].is_null() && space.map_or(true, |s| show["fixtures"][f]["space"] == s)
        })
    }).collect();
    groups.sort_by(|a, b| {
        let (la, lb) = (a.1["members"].as_array().map_or(0, |m| m.len()), b.1["members"].as_array().map_or(0, |m| m.len()));
        lb.cmp(&la).then_with(|| locale_cmp(a.0, b.0))
    });
    let mut set: Vec<(String, Vec<(String, Value)>)> = vec![];
    fn put(set: &mut Vec<(String, Vec<(String, Value)>)>, t: &str, p: &str, v: Value) {
        match set.iter_mut().find(|(k, _)| k == t) {
            Some((_, b)) => match b.iter_mut().find(|(k, _)| k == p) { Some(x) => x.1 = v, None => b.push((p.to_string(), v)) },
            None => set.push((t.to_string(), vec![(p.to_string(), v)])),
        }
    }
    for (gid, g) in groups {
        let members: Vec<&str> = g["members"].as_array().unwrap().iter().filter_map(|f| f.as_str()).collect();
        let mut params: Vec<String> = vec![];
        for k in left.keys() { let (f, p) = unkey(k); if members.contains(&f) && !params.iter().any(|x| x == p) { params.push(p.to_string()); } }
        for p in params {
            let vals: Vec<Option<&Value>> = members.iter().map(|f| left.get(&key(f, &p))).collect();
            if vals.iter().any(|v| v.is_none()) { continue; }
            let first = vals[0].unwrap();
            if !vals.iter().all(|v| same(v.unwrap(), first)) { continue; }
            let first = first.clone();
            put(&mut set, gid, &p, first);
            for f in &members { left.shift_remove(&key(f, &p)); }
        }
    }
    for (k, v) in left.iter() { let (f, p) = unkey(k); put(&mut set, f, p, v.clone()); }
    let mut out: Vec<(String, Value)> = vec![];
    for (t, block) in set {
        let vals: Vec<&Value> = block.iter().map(|(_, v)| v).collect();
        let r = vals.first().map(|v| v["preset"].clone()).unwrap_or(Value::Null);
        let mut whole = false;
        if truthy(&r) && vals.iter().all(|v| v["preset"] == r) && !show["presets"][s_of(&r)].is_null() {
            let members: Vec<String> = show["groups"][&t]["members"].as_array().map(|a| a.iter().map(|x| s_of(x).to_string()).collect()).unwrap_or_else(|| vec![t.clone()]);
            let mut ps: Vec<&str> = block.iter().map(|(p, _)| p.as_str()).collect();
            ps.sort();
            let want = ps.join(",");
            whole = members.iter().all(|f| {
                let mut have: Vec<&str> = show["presets"][s_of(&r)]["values"][f].as_object().map(|o| o.keys().map(|k| k.as_str()).collect()).unwrap_or_default();
                have.sort();
                have.join(",") == want
            });
        }
        out.push((t, if whole { json!({ "preset": r }) } else { Value::Object(block.into_iter().collect()) }));
    }
    js_order(out)
}

/// A palette's own `values` (not its by-type `profiles`) as one value per fixture and parameter: a fixture's own block
/// wins over a group's, and the first group to name a fixture wins.
pub fn raw_values(show: &Value, values: &Value) -> VMap {
    let mut map = VMap::new();
    for (t, ps) in entries(values) {
        let own = !show["fixtures"][t].is_null();
        let members: Vec<String> = match show["groups"][t]["members"].as_array() { Some(a) => a.iter().map(|x| s_of(x).to_string()).collect(), None => vec![t.clone()] };
        for f in members {
            for (p, v) in entries(ps) {
                let k = key(&f, p);
                if own || !map.contains_key(&k) { map.insert(k, v.clone()); }
            }
        }
    }
    map
}

fn entry_value(show: &Value, e: &Value) -> Option<f64> {
    if let Some(n) = e["v"].as_f64() { return Some(n); }
    show["presets"][s_of(&e["v"]["preset"])]["values"][s_of(&e["f"])][s_of(&e["p"])].as_f64()
}

fn programmer_for(show: &Value, space: &str, programmer: &[Value], targets: &Value) -> Result<Vec<Value>, String> {
    let mut list: Vec<Value> = programmer.iter().filter(|e| e["out"] != true).cloned().collect();
    if let Some(t) = targets.as_array().filter(|a| !a.is_empty()) {
        let ts: Vec<String> = t.iter().map(|x| s_of(x).to_string()).collect();
        let (fixtures, errors) = qlx_cli::targets::expand_targets(show, Some(space), &ts);
        if let Some(e) = errors.into_iter().next() { return Err(e); }
        list.retain(|e| fixtures.iter().any(|f| f == s_of(&e["f"])));
    }
    Ok(list)
}

// ---------------------------------------------------------------------------------------------------------------
// RECORD / UPDATE

/// What the engine works out for a RECORD ... STAGE: the picture the space shows, and its home.
pub struct Stage {
    pub shown: Vec<(String, String, f64)>,
    pub home: Vec<(String, String, f64)>,
}

pub struct RecordCtx<'a> {
    pub show: &'a Value,
    pub doc: &'a Value,
    pub programmer: &'a [Value],
    pub stage: Option<&'a dyn Fn() -> Stage>,
}

pub fn record(c: &RecordCtx, cmd: &Value) -> Out {
    if s_of(&cmd["kind"]) == "safe" { return record_safe(c, cmd); }
    let mut r = record_object(c, cmd)?;
    if let Some(name) = cmd["name"].as_str().filter(|n| truthy(&Value::String(n.to_string()))) {
        let sect = section_of(s_of(&cmd["kind"]));
        if let Some(o) = r.doc[sect].get_mut(s_of(&cmd["id"])).filter(|o| o.is_object()) {
            o["name"] = json!(name);
            r.message = format!("{} · {}", r.message, up(name));
        }
    }
    Ok(r)
}

fn record_safe(c: &RecordCtx, cmd: &Value) -> Out {
    let show = c.show;
    let sp = s_of(&cmd["space"]);
    let sp_ = &show["spaces"][sp];
    let sname = if truthy(&sp_["name"]) { s_of(&sp_["name"]).to_string() } else { sp.to_string() };
    let name = format!("SAFE {}", up(&sname));
    let entries_ = programmer_for(show, sp, c.programmer, &cmd["targets"]).or_else(|e| fail(e))?;
    let mut vals = VMap::new();
    for e in &entries_ { if let Some(v) = entry_value(show, e) { vals.insert(key(s_of(&e["f"]), s_of(&e["p"])), jnum(round(v))); } }
    if vals.is_empty() { return fail("NOTHING SELECTED"); }
    let had = sp_["safe"].as_array().map_or(false, |a| !a.is_empty());
    let mode = s_of(&cmd["mode"]);
    if mode == "update" && !had { return fail(format!("NO {name} YET: RECORD SAFE")); }
    if had && mode == "record" && !truthy(&cmd["replace"]) {
        let mut c2 = cmd.clone();
        c2["replace"] = json!(true);
        return ask(format!("REPLACE {name}?"), vec![json!({ "label": "REPLACE", "cmd": c2 })]);
    }
    let mut map = VMap::new();
    if mode == "update" { for e in sp_["safe"].as_array().into_iter().flatten() { if let Some(v) = entry_value(show, e) { map.insert(key(s_of(&e["f"]), s_of(&e["p"])), jnum(round(v))); } } }
    for (k, v) in vals { map.insert(k, v); }
    let mut next = c.doc.clone();
    next["spaces"][sp]["safe"] = compact_set(show, Some(sp), &map, &[]);
    let count = { let mut f: Vec<&str> = map.keys().map(|k| unkey(k).0).collect(); f.sort(); f.dedup(); f.len() };
    done(next, format!("{} {name} ({count} FIXTURE{})", if mode == "update" { "UPDATED" } else { "RECORDED" }, if count == 1 { "" } else { "S" }))
}

fn ask_replace(cmd: &Value, name: &str) -> Out {
    let mut c2 = cmd.clone();
    c2["replace"] = json!(true);
    ask(format!("REPLACE {name}?"), vec![json!({ "label": "REPLACE", "cmd": c2 })])
}

fn record_object(c: &RecordCtx, cmd: &Value) -> Out {
    let show = c.show;
    let doc = c.doc;
    let sp = s_of(&cmd["space"]);
    let kind = s_of(&cmd["kind"]);
    let sect = section_of(kind);
    let id = s_of(&cmd["id"]);
    let mode = s_of(&cmd["mode"]);
    let existing = &show[sect][id];
    let raw_existing = &doc[sect][id];
    let word = if mode == "update" { "UPDATED" } else { "RECORDED" };
    let name = if !existing.is_null() { label(kind, id, show) }
        else if kind == "group" && !cmd["number"].is_null() { format!("GROUP {}", js_str(&cmd["number"])) }
        else if kind == "preset" && !cmd["number"].is_null() { format!("{} {}", palette_word(&cmd["palette"]), js_str(&cmd["number"])) }
        else { format!("{} {}", if kind == "preset" { "PALETTE".to_string() } else { up(kind) }, up(id)) };
    if FIELD_KINDS.contains(&kind) && !existing.is_null() && existing["space"] != sp { return fail(format!("{name} IS IN {}", ust(&existing["space"]))); }
    let mut next = c.doc.clone();
    if !next[sect].is_object() { next[sect] = json!({}); }
    let replace = truthy(&cmd["replace"]);

    if kind == "group" {
        let ts: Vec<String> = cmd["targets"].as_array().map(|a| a.iter().map(|x| s_of(x).to_string()).collect()).unwrap_or_default();
        let (fixtures, errors) = qlx_cli::targets::expand_targets(show, Some(sp), &ts);
        if let Some(e) = errors.into_iter().next() { return fail(e); }
        if fixtures.is_empty() { return fail("NOTHING SELECTED"); }
        let editing_itself = ts.iter().any(|t| t == &format!("group:{id}"));
        if !existing.is_null() && mode == "record" && !replace && !editing_itself { return ask_replace(cmd, &name); }
        let members: Vec<String> = if mode == "update" {
            let mut m: Vec<String> = existing["members"].as_array().map(|a| a.iter().map(|x| s_of(x).to_string()).collect()).unwrap_or_default();
            for f in fixtures { if !m.contains(&f) { m.push(f); } }
            m
        } else { fixtures };
        let mut g = if is_obj(raw_existing) { raw_existing.clone() } else { json!({}) };
        let nm = if truthy(&raw_existing["name"]) { raw_existing["name"].clone() } else if !cmd["number"].is_null() { json!(format!("Group {}", js_str(&cmd["number"]))) } else { json!(id) };
        g["name"] = nm;
        if !cmd["number"].is_null() { g["number"] = cmd["number"].clone(); }
        g["members"] = json!(members);
        let n = members.len();
        next["groups"][id] = g;
        return done(next, format!("{word} {name} ({n})"));
    }

    if kind == "preset" {
        let list = programmer_for(show, sp, c.programmer, &cmd["targets"]).or_else(|e| fail(e))?;
        let pk = if !cmd["palette"].is_null() { s_of(&cmd["palette"]).to_string() } else if !existing.is_null() && !existing["palette"].is_null() { s_of(&existing["palette"]).to_string() } else { "all".into() };
        let want = |p: &str| match pk.as_str() { "intensity" => p == "intensity", "color" => class_of(p) == ParamClass::Color, _ => true };
        let mut vals = VMap::new();
        for e in &list {
            if !want(s_of(&e["p"])) { continue; }
            if let Some(v) = entry_value(show, e) { vals.insert(key(s_of(&e["f"]), s_of(&e["p"])), jnum(round(v))); }
        }
        if vals.is_empty() { return fail("NOTHING SELECTED"); }
        if !existing.is_null() && mode == "record" && !replace { return ask_replace(cmd, &name); }
        let mut base = if is_obj(raw_existing) { raw_existing.clone() } else { json!({}) };
        base["name"] = if truthy(&raw_existing["name"]) { raw_existing["name"].clone() } else if !cmd["number"].is_null() { json!(name) } else { json!(id) };
        if !cmd["number"].is_null() { base["number"] = cmd["number"].clone(); }
        if pk != "all" || truthy(&raw_existing["palette"]) { base["palette"] = json!(pk); }
        if mode == "update" {
            let mut all = raw_values(show, &raw_existing["values"]);
            for (k, v) in &vals { all.insert(k.clone(), v.clone()); }
            base["values"] = compact_set(show, None, &all, &[]);
        } else {
            base["values"] = compact_set(show, Some(sp), &vals, &[]);
            del(&mut base, "profiles");
        }
        next["presets"][id] = base;
        let programmer: Vec<Value> = c.programmer.iter().map(|e| {
            if vals.contains_key(&key(s_of(&e["f"]), s_of(&e["p"]))) { json!({ "f": e["f"], "p": e["p"], "v": { "preset": id } }) } else { e.clone() }
        }).collect();
        return Ok(Done { doc: next, message: format!("{word} {name}"), programmer: Some(programmer) });
    }

    if kind == "fx" {
        let mut targets: Option<Vec<String>> = None;
        if let Some(t) = cmd["targets"].as_array().filter(|a| !a.is_empty()) {
            let ts: Vec<String> = t.iter().map(|x| s_of(x).to_string()).collect();
            targets = Some(fx_targets(show, sp, &ts).or_else(|e| fail(e))?);
        }
        if targets.is_none() && (existing.is_null() || mode == "record") { return fail("NOTHING SELECTED"); }
        if !existing.is_null() && mode == "record" && !replace { return ask_replace(cmd, &name); }
        // Recorded and edited flat (type, param, low...), written as a generator and its settings.
        let mut def: Value;
        if mode == "record" {
            def = json!({ "name": if truthy(&raw_existing["name"]) { raw_existing["name"].clone() } else { json!(id) }, "space": sp });
            let d = fx_defaults(if cmd["type"].is_null() { "wave" } else { s_of(&cmd["type"]) }, if cmd["param"].is_null() { "intensity" } else { s_of(&cmd["param"]) });
            for (k, v) in d.as_object().unwrap() { def[k] = v.clone(); }
        } else {
            let Some(flat) = flat_effect(raw_existing) else { return fail(format!("{name} IS A {}: EDIT IT IN THE EFFECT EDITOR", up(&s_of(&raw_existing["generator"]).replace('_', " ")))) };
            def = retype(flat, cmd["type"].as_str(), cmd["param"].as_str());
            if truthy(&cmd["param"]) && s_of(&def["type"]) != "chase" { def["param"] = cmd["param"].clone(); }
        }
        def["number"] = if !cmd["number"].is_null() { cmd["number"].clone() } else if !existing["number"].is_null() { existing["number"].clone() } else { jnum(next_library_number(&show["effects"], sp)) };
        if let Some(t) = targets { def["targets"] = json!(t); }
        next["effects"][id] = effect_of(def);
        return done(next, format!("{word} {name}"));
    }

    // Looks and overlays.
    let mut map = VMap::new();
    if truthy(&cmd["stage"]) {
        let st = (c.stage.expect("stage reader"))();
        for (f, p, v) in &st.shown {
            let h = st.home.iter().find(|(hf, hp, _)| hf == f && hp == p).map(|x| x.2);
            if h.map_or(true, |h| (v - h).abs() > 1e-6) { map.insert(key(f, p), jnum(round(*v))); }
        }
        if map.is_empty() { return fail("STAGE IS AT HOME"); }
    } else {
        let from_id = if mode == "update" { cmd["id"].clone() } else { cmd["base"].clone() };
        let from = if truthy(&from_id) { let f = &show["looks"][s_of(&from_id)]; if f.is_null() { &show["overlays"][s_of(&from_id)] } else { f } } else { &Value::Null };
        if truthy(&from_id) && from["space"] != sp { return fail(format!("{} IS IN {}", ust(&from_id), ust(&from["space"]))); }
        for e in from["entries"].as_array().into_iter().flatten() { map.insert(key(s_of(&e["f"]), s_of(&e["p"])), e["v"].clone()); }
        let list = programmer_for(show, sp, c.programmer, &cmd["targets"]).or_else(|e| fail(e))?;
        if list.is_empty() && (mode == "update" || from.is_null()) { return fail("NOTHING SELECTED"); }
        // Programmer values over palette references: ask once which one changes.
        let clash: Vec<&Value> = list.iter().filter(|e| e["v"].is_number() && !map.get(&key(s_of(&e["f"]), s_of(&e["p"]))).map_or(Value::Null, |v| v["preset"].clone()).is_null()).collect();
        let mut pals: Vec<String> = vec![];
        for e in &clash { let p = s_of(&map[&key(s_of(&e["f"]), s_of(&e["p"]))]["preset"]).to_string(); if !pals.contains(&p) { pals.push(p); } }
        if !pals.is_empty() && mode == "update" && cmd["presets"].is_null() {
            let q = format!("UPDATE {} / THIS {} ONLY?", pals.iter().map(|p| label("preset", p, show)).collect::<Vec<_>>().join(" + "), up(kind));
            let (mut a, mut b) = (cmd.clone(), cmd.clone());
            a["presets"] = json!("preset");
            b["presets"] = json!("look");
            return ask(q, vec![json!({ "label": if pals.len() > 1 { "PALETTES" } else { "PALETTE" }, "cmd": a }), json!({ "label": format!("THIS {} ONLY", up(kind)), "cmd": b })]);
        }
        let mut pal_edits: Vec<(String, VMap)> = vec![];
        for e in &list {
            let k = key(s_of(&e["f"]), s_of(&e["p"]));
            let r = map.get(&k).map(|v| v["preset"].clone()).unwrap_or(Value::Null);
            if truthy(&r) && e["v"].is_number() && mode == "update" && s_of(&cmd["presets"]) == "preset" {
                let rid = s_of(&r).to_string();
                if !pal_edits.iter().any(|(i, _)| *i == rid) { pal_edits.push((rid.clone(), raw_values(show, &next["presets"][&rid]["values"]))); }
                let m = &mut pal_edits.iter_mut().find(|(i, _)| *i == rid).unwrap().1;
                m.insert(k, jnum(round(e["v"].as_f64().unwrap())));
            } else {
                map.insert(k, if e["v"].is_number() { jnum(round(e["v"].as_f64().unwrap())) } else { e["v"].clone() });
            }
        }
        for (rid, vals) in pal_edits { next["presets"][&rid]["values"] = compact_set(show, None, &vals, &[]); }
    }
    if !existing.is_null() && mode == "record" && !replace { return ask_replace(cmd, &name); }
    let mut o = if is_obj(raw_existing) { raw_existing.clone() } else { json!({}) };
    o["name"] = if truthy(&raw_existing["name"]) { raw_existing["name"].clone() } else { json!(id) };
    o["space"] = json!(sp);
    o["number"] = if !cmd["number"].is_null() { cmd["number"].clone() } else if !existing["number"].is_null() { existing["number"].clone() } else { jnum(next_library_number(&show[sect], sp)) };
    let excl: Vec<String> = raw_existing["excludedChannels"].as_array().map(|a| a.iter().map(|x| s_of(x).to_string()).collect()).unwrap_or_default();
    o["set"] = compact_set(show, Some(sp), &map, &excl);
    next[sect][id] = o;
    done(next, format!("{word} {name}"))
}

/// An FX's targets in the show file: groups and fixtures by id, as selected.
fn fx_targets(show: &Value, space: &str, targets: &[String]) -> Result<Vec<String>, String> {
    let (fixtures, errors) = qlx_cli::targets::expand_targets(show, Some(space), targets);
    if let Some(e) = errors.into_iter().next() { return Err(e); }
    if fixtures.is_empty() { return Err("NOTHING SELECTED".into()); }
    let ts: Vec<Option<qlx_cli::targets::Target>> = targets.iter().map(|t| qlx_cli::targets::parse_target(t)).collect();
    if ts.iter().all(|t| t.as_ref().map_or(false, |t| !t.neg && (t.typ == "group" || t.typ == "fix"))) {
        let mut out: Vec<String> = vec![];
        for t in ts.into_iter().flatten() { if !out.contains(&t.r) { out.push(t.r); } }
        return Ok(out);
    }
    Ok(fixtures)
}

// ---------------------------------------------------------------------------------------------------------------
// FX defaults and type changes

pub fn fx_defaults(kind: &str, param: &str) -> Value {
    let (lo, hi) = range_of(param);
    match kind {
        "chase" => json!({ "type": "chase", "steps": [{ "intensity": 100 }, { "intensity": 0 }], "period": 1, "spread": 100 }),
        "random" => json!({ "type": "random", "param": param, "low": jnum(lo), "high": jnum(hi), "rate": 4, "smooth": 50, "seed": 1 }),
        _ => json!({ "type": "wave", "param": param, "shape": "sine", "low": jnum(lo), "high": jnum(hi), "period": 2, "spread": 100 }),
    }
}
fn type_fields(t: &str) -> &'static [&'static str] {
    match t { "wave" => &["param", "shape", "low", "high", "size"], "random" => &["param", "low", "high", "size", "smooth", "seed"], "chase" => &["steps", "fade", "direction"], _ => &[] }
}

/// Change an FX's type: what belongs to the old type goes, the new type's defaults fill in what isn't there.
fn retype(mut o: Value, ty: Option<&str>, param: Option<&str>) -> Value {
    let from = o["type"].as_str().unwrap_or("wave").to_string();
    let Some(ty) = ty.filter(|t| !t.is_empty() && *t != from) else { return o };
    for k in type_fields(&from) { if !type_fields(ty).contains(k) { del(&mut o, k); } }
    let p = param.map(String::from).or_else(|| o["param"].as_str().map(String::from)).unwrap_or_else(|| "intensity".into());
    let d = fx_defaults(ty, &p);
    o["type"] = json!(ty);
    for k in type_fields(ty) {
        if !o[*k].is_null() || d[*k].is_null() { continue; }
        if (*k == "low" || *k == "high") && !o["size"].is_null() { continue; }
        o[*k] = d[*k].clone();
    }
    o
}

// ---------------------------------------------------------------------------------------------------------------
// Channels of a stored look or overlay

fn set_channel_intensity(show: &Value, set: &mut Value, fixture: &str, level: &Value) {
    let raw = set.get(fixture).cloned().unwrap_or(json!({}));
    let block = if truthy(&raw["preset"]) {
        let pid = s_of(&raw["preset"]);
        let ps: Vec<String> = show["presets"][pid]["values"][fixture].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
        Value::Object(ps.into_iter().map(|p| (p, json!({ "preset": pid }))).collect())
    } else { raw };
    let mut b = block;
    b["intensity"] = level.clone();
    set[fixture] = b;
}

pub fn look_channel(show: &Value, doc: &Value, cmd: &Value) -> Out {
    let kind = s_of(&cmd["kind"]);
    let sect = section_of(kind);
    let id = s_of(&cmd["id"]);
    let mut next = doc.clone();
    let name = label(kind, id, show);
    if !is_obj(&next[sect][id]["set"]) { next[sect][id]["set"] = json!({}); }
    if s_of(&cmd["op"]) == "lookchannels" {
        let fixtures: Vec<String> = cmd["fixtures"].as_array().map(|a| a.iter().map(|x| s_of(x).to_string()).collect()).unwrap_or_default();
        let mut set = next[sect][id]["set"].take();
        for f in &fixtures { set_channel_intensity(show, &mut set, f, &cmd["level"]); }
        next[sect][id]["set"] = set;
        if s_of(&show[sect][id]["merge"]) == "htp" {
            let mut ov: Vec<Value> = next[sect][id]["intensityOverrides"].as_array().cloned().unwrap_or_default();
            for f in &fixtures { if !ov.iter().any(|x| x == f.as_str()) { ov.push(json!(f)); } }
            next[sect][id]["intensityOverrides"] = json!(ov);
        }
        return done(next, format!("{name} · {} CH AT {}%", fixtures.len(), js_str(&cmd["level"])));
    }
    let single = [cmd.clone()];
    let changes: Vec<Value> = match cmd.get("changes") { Some(c) => c.as_array().cloned().unwrap_or_default(), None => single.to_vec() };
    let any_null = changes.iter().any(|c| c["level"].is_null());
    let programmed: Vec<String> = if any_null { show[sect][id]["entries"].as_array().map(|a| a.iter().map(|e| s_of(&e["f"]).to_string()).collect()).unwrap_or_default() } else { vec![] };
    let mut excluded: Vec<String> = next[sect][id]["excludedChannels"].as_array().map(|a| a.iter().map(|x| s_of(x).to_string()).collect()).unwrap_or_default();
    for c in &changes {
        let fixture = s_of(&c["fixture"]);
        if c["level"].is_null() {
            if !programmed.iter().any(|f| f == fixture) { return fail(format!("{name}: CHANNEL {} IS NOT PROGRAMMED", up(fixture))); }
            del(&mut next[sect][id]["set"], fixture);
            if let Some(ov) = next[sect][id]["intensityOverrides"].as_array().cloned() {
                next[sect][id]["intensityOverrides"] = json!(ov.into_iter().filter(|x| x != fixture).collect::<Vec<_>>());
            }
            let in_group = entries(&next[sect][id]["set"]).iter().any(|(t, _)| show["groups"][t.as_str()]["members"].as_array().map_or(false, |m| m.iter().any(|x| x == fixture)));
            if in_group {
                if !excluded.iter().any(|x| x == fixture) { excluded.push(fixture.to_string()); }
                next[sect][id]["excludedChannels"] = json!(excluded);
            }
        } else {
            let mut set = next[sect][id]["set"].take();
            set_channel_intensity(show, &mut set, fixture, &c["level"]);
            next[sect][id]["set"] = set;
        }
    }
    if cmd.get("changes").is_some() { return done(next, format!("RE-RECORDED {name} · {} CH", changes.len())); }
    let level = &cmd["level"];
    done(next, format!("{name} · CH {} {}", ust(&cmd["fixture"]), if level.is_null() { "REMOVED".to_string() } else { format!("AT {}%", js_str(level)) }))
}

// ---------------------------------------------------------------------------------------------------------------
// A palette's values edited in place

pub fn palette_value(show: &Value, doc: &Value, cmd: &Value) -> Out {
    let id = s_of(&cmd["id"]);
    let mut next = doc.clone();
    let name = label("preset", id, show);
    let mut all = raw_values(show, &next["presets"][id]["values"]);
    let mut n = 0;
    if cmd.get("gel").is_some() {
        if truthy(&cmd["gel"]) { next["presets"][id]["gel"] = cmd["gel"].clone(); } else { del(&mut next["presets"][id], "gel"); }
        n += 1;
    }
    let fixture_params = |f: &str, p: &str| params_has(&show["fixtures"][f], p);
    if let Some(set) = cmd.get("set") {
        for (f, vals) in entries(set) {
            for (p, v) in entries(vals) {
                if !fixture_params(f, p) { continue; }
                let k = key(f, p);
                if v.is_null() { if all.shift_remove(&k).is_some() { n += 1; } } else { all.insert(k, jnum(round(v.as_f64().unwrap_or(0.0)))); n += 1; }
            }
        }
        if n == 0 { return fail(format!("{name}: NOTHING TO CHANGE")); }
        next["presets"][id]["values"] = compact_set(show, None, &all, &[]);
        let fs: Vec<&String> = set.as_object().unwrap().keys().collect();
        let c = fs.len();
        let who = if c == 1 { format!("FIX {}", up(s_of(&show["fixtures"][fs[0].as_str()]["label"]))) } else { format!("{c} FIXTURES") };
        return done(next, format!("{name} {who} {}", if truthy(&cmd["gel"]) { format!("GEL {}", ust(&cmd["gel"])) } else { "COLOUR".into() }));
    }
    let fixtures: Vec<String> = cmd["fixtures"].as_array().map(|a| a.iter().map(|x| s_of(x).to_string()).collect()).unwrap_or_default();
    let param = s_of(&cmd["param"]);
    for f in &fixtures {
        if param == "*" {
            let ks: Vec<String> = all.keys().filter(|k| unkey(k).0 == f).cloned().collect();
            for k in ks { all.shift_remove(&k); n += 1; }
            continue;
        }
        if !fixture_params(f, param) { continue; }
        let k = key(f, param);
        if cmd["value"].is_null() { if all.shift_remove(&k).is_some() { n += 1; } } else { all.insert(k, jnum(round(cmd["value"].as_f64().unwrap_or(0.0)))); n += 1; }
    }
    if n == 0 { return fail(format!("{name}: NOTHING TO CHANGE")); }
    next["presets"][id]["values"] = compact_set(show, None, &all, &[]);
    let who = if fixtures.len() == 1 {
        let l = &show["fixtures"][&fixtures[0]]["label"];
        format!("FIX {}", if l.is_null() { up(&fixtures[0]) } else { ust(l) })
    } else { format!("{} FIXTURES", fixtures.len()) };
    done(next, if param == "*" { format!("{name}: {who} REMOVED") } else { format!("{name} {who} {} {}", up(param), if cmd["value"].is_null() { "TAKEN OUT".to_string() } else { js_str(&cmd["value"]) }) })
}

// ---------------------------------------------------------------------------------------------------------------
// DELETE, COPY, MOVE, LABEL

pub fn housekeeping(show: &Value, doc: &Value, cmd: &Value) -> Out {
    let kind = s_of(&cmd["kind"]);
    let sect = section_of(kind);
    let id = s_of(&cmd["id"]);
    let op = s_of(&cmd["op"]);
    let name = label(kind, id, show);
    let mut next = doc.clone();
    if op == "delete" {
        del(&mut next[sect], id);
        if kind == "preset" {
            for (_, sp_) in entries(&next["spaces"]) { if sp_["homePalette"] == id { return fail(format!("{name} IS THE HOME PALETTE")); } }
            if next["homePalette"] == id { return fail(format!("{name} IS THE HOME PALETTE")); }
        }
        return done(next, format!("DELETED {name}"));
    }
    let me = &doc[sect][id];
    let holder = |n: &Value| -> Option<String> {
        entries(&doc[sect]).into_iter().find(|(oid, o)| {
            oid.as_str() != id && o.get("number").map_or(false, |x| same(x, n))
                && (kind != "preset" || (if o["palette"].is_null() { "all" } else { s_of(&o["palette"]) }) == (if me["palette"].is_null() { "all" } else { s_of(&me["palette"]) }))
                && (!LIBRARY.contains(&sect) || o["space"] == me["space"])
        }).map(|(i, _)| i.clone())
    };
    let num_text = |n: &Value| if kind == "preset" { format!("{} {}", palette_word(&me["palette"]), js_str(n)) } else { format!("{} {}", up(kind), js_str(n)) };
    if op == "copy" && !cmd["number"].is_null() {
        let h = holder(&cmd["number"]);
        if h.is_some() && !truthy(&cmd["replace"]) { return fail(format!("{} EXISTS: ADD REPLACE", num_text(&cmd["number"]))); }
        let mut c = me.clone();
        c["number"] = cmd["number"].clone();
        let to = s_of(&cmd["to"]);
        let (mut cid, mut suffix) = (to.to_string(), 2);
        while doc[sect].get(&cid).is_some() { cid = format!("{to}-{suffix}"); suffix += 1; }
        let target = h.clone().unwrap_or(cid);
        next[sect][&target] = c;
        return done(next, format!("COPIED {name} TO {}{}", num_text(&cmd["number"]), if h.is_some() { " (REPLACED)" } else { "" }));
    }
    if op == "copy" {
        let to = s_of(&cmd["to"]);
        if !doc[sect][to].is_null() { return fail(format!("{} {} EXISTS", up(kind), up(to))); }
        let mut c = me.clone();
        if LIBRARY.contains(&sect) { c["number"] = jnum(next_library_number(&show[sect], s_of(&c["space"]))); } else { del(&mut c, "number"); }
        c["name"] = json!(to);
        next[sect][to] = c;
        return done(next, format!("COPIED {name} TO {}", up(to)));
    }
    if op == "move" {
        if me.get("number").map_or(false, |x| same(x, &cmd["number"])) { return fail(format!("{name} IS ALREADY {}", num_text(&cmd["number"]))); }
        let h = holder(&cmd["number"]);
        if h.is_some() && !truthy(&cmd["replace"]) { return fail(format!("{} EXISTS: ADD REPLACE", num_text(&cmd["number"]))); }
        if let Some(h) = &h { del(&mut next[sect], h); }
        next[sect][id]["number"] = cmd["number"].clone();
        return done(next, format!("MOVED {name} TO {}{}", num_text(&cmd["number"]), if h.is_some() { " (REPLACED)" } else { "" }));
    }
    if op == "label" {
        next[sect][id]["name"] = json!(s_of(&cmd["name"]).trim());
        return done(next, format!("LABELLED {name}"));
    }
    fields(show, doc, cmd)
}

// ---------------------------------------------------------------------------------------------------------------
// Object fields

pub fn fields(show: &Value, doc: &Value, cmd: &Value) -> Out {
    let kind = s_of(&cmd["kind"]);
    let sect = section_of(kind);
    let id = s_of(&cmd["id"]);
    let mut next = doc.clone();
    let s = &cmd["set"];
    if !s["name"].is_null() { next[sect][id]["name"] = json!(js_str(&s["name"]).trim()); }
    if kind == "fx" { return fx_fields(show, next, cmd); }
    let o = &mut next[sect][id];
    if kind == "look" {
        if s.get("timing").map_or(false, |t| t.is_null()) { del(o, "timing"); }
        else if truthy(&s["timing"]) {
            let mut t = if is_obj(&o["timing"]) { o["timing"].clone() } else { json!({}) };
            for (k, v) in entries(&s["timing"]) { t[k.as_str()] = v.clone(); }
            o["timing"] = t;
        }
        if let Some(tags) = s["tags"].as_array() { o["tags"] = json!(tags.iter().map(|t| js_str(t)).collect::<Vec<_>>()); }
        if s["archived"] == true { o["archived"] = json!(true); } else if s["archived"] == false { del(o, "archived"); }
    } else {
        for k in ["priority", "merge", "in", "out"] { if !s[k].is_null() { o[k] = s[k].clone(); } }
        if s["survive"] == true { o["survive"] = json!(true); } else if s["survive"] == false { del(o, "survive"); }
        if let Some(x) = s.get("exclusive") { if x.is_null() { del(o, "exclusive"); } else { o["exclusive"] = x.clone(); } }
        if s.get("hit").map_or(false, |h| h.is_null()) { del(o, "hit"); }
        else if truthy(&s["hit"]) {
            let mut h = if is_obj(&o["hit"]) { o["hit"].clone() } else { json!({}) };
            for (k, v) in entries(&s["hit"]) { h[k.as_str()] = v.clone(); }
            o["hit"] = h;
        }
        if truthy(&s["retrigger"]) {
            if !truthy(&o["hit"]) { return fail(format!("{} IS NOT A HIT", label(kind, id, show))); }
            o["hit"]["retrigger"] = s["retrigger"].clone();
        }
    }
    done(next, format!("{} SET", label(kind, id, show)))
}

/// Speed, length and exclusive group, as every effect keeps them.
fn common_fields(o: &mut Value, s: &Value) {
    if truthy(&s["rate"]) {
        del(o, "rate"); del(o, "bpm"); del(o, "period");
        if let Some((k, v)) = entries(&s["rate"]).into_iter().next() { o[if k == "hz" { "rate" } else { k.as_str() }] = v.clone(); }
    }
    if let Some(d) = s.get("duration") { if d.is_null() { del(o, "duration"); } else { o["duration"] = d.clone(); } }
    if let Some(x) = s.get("exclusive") { if x.is_null() { del(o, "exclusive"); } else { o["exclusive"] = x.clone(); } }
    if o["stopOnTake"] == false { del(o, "stopOnTake"); }
}

/// A pulse, chase or random effect with its settings beside the common fields and `type` naming it; None for other
/// generators, which have no flat form.
fn flat_effect(e: &Value) -> Option<Value> {
    let ty = match e["generator"].as_str()? { "pulse" => "wave", "chase" => "chase", "random" => "random", _ => return None };
    let mut o = e.clone();
    del(&mut o, "generator");
    for (k, v) in entries(&e["settings"]) { o[k.as_str()] = v.clone(); }
    del(&mut o, "settings");
    o["type"] = json!(ty);
    Some(o)
}

/// The reverse of `flat_effect`.
fn effect_of(mut o: Value) -> Value {
    let ty = o["type"].as_str().unwrap_or("wave").to_string();
    del(&mut o, "type");
    let mut settings = json!({});
    for k in ["param", "shape", "low", "high", "size", "smooth", "steps", "fade", "direction", "satLow", "satHigh"] {
        if o.get(k).is_some() {
            settings[k] = o[k].clone();
            del(&mut o, k);
        }
    }
    o["generator"] = json!(if ty == "wave" { "pulse" } else { &ty });
    o["settings"] = settings;
    o
}

fn fx_fields(show: &Value, mut next: Value, cmd: &Value) -> Out {
    let s = &cmd["set"];
    let id = s_of(&cmd["id"]);
    let Some(mut o) = flat_effect(&next["effects"][id]) else {
        // Colour effects take the fields every effect has, and a colour wave its SHAPE by the names an intensity wave uses.
        let wave = next["effects"][id]["generator"] == "colour_wave";
        let colour = up(&s_of(&next["effects"][id]["generator"]).replace('_', " "));
        const COMMON: [&str; 11] = ["name", "spread", "order", "seed", "in", "out", "priority", "stopOnTake", "rate", "duration", "exclusive"];
        if let Some(bad) = entries(s).into_iter().map(|(k, _)| k).find(|k| !COMMON.contains(&k.as_str()) && !(wave && k.as_str() == "shape")) {
            return fail(format!("{} IS A {colour}: NO {}", label("fx", id, show), up(bad)));
        }
        let o = &mut next["effects"][id];
        if !s["name"].is_null() { o["name"] = json!(js_str(&s["name"]).trim()); }
        for k in ["spread", "order", "seed", "in", "out", "priority", "stopOnTake"] { if let Some(v) = s.get(k) { o[k] = v.clone(); } }
        if let Some(shape) = s["shape"].as_str() { o["settings"]["shape"] = json!(match shape { "sine" => "smooth", "triangle" => "linear", "square" => "step", x => x }); }
        common_fields(o, s);
        return done(next, format!("{} SET", label("fx", id, show)));
    };
    if truthy(&s["type"]) { o = retype(o, s["type"].as_str(), s["param"].as_str()); }
    let ty = o["type"].as_str().unwrap_or("wave").to_string();
    let only: [(&str, &[&str]); 9] = [("param", &["wave", "random"]), ("low", &["wave", "random"]), ("high", &["wave", "random"]), ("size", &["wave", "random"]), ("shape", &["wave"]),
        ("smooth", &["random"]), ("steps", &["chase"]), ("fade", &["chase"]), ("direction", &["chase"])];
    if let Some((bad, _)) = only.iter().find(|(k, types)| s.get(*k).is_some() && !types.contains(&ty.as_str())) {
        return fail(format!("{} IS A {}: NO {}", label("fx", id, show), up(&ty), up(bad)));
    }
    if !s["name"].is_null() { o["name"] = json!(js_str(&s["name"]).trim()); }
    for k in ["param", "shape", "spread", "order", "direction", "fade", "smooth", "seed", "in", "out", "priority", "stopOnTake", "steps"] { if let Some(v) = s.get(k) { o[k] = v.clone(); } }
    if truthy(&s["param"]) && o["size"].is_null() && s.get("low").is_none() && s.get("high").is_none() {
        let (lo, hi) = range_of(s_of(&s["param"]));
        o["low"] = jnum(lo);
        o["high"] = jnum(hi);
    }
    if let Some(sz) = s.get("size") { o["size"] = sz.clone(); del(&mut o, "low"); del(&mut o, "high"); }
    for k in ["low", "high"] {
        if let Some(v) = s.get(k) {
            o[k] = v.clone();
            if !o["size"].is_null() {
                del(&mut o, "size");
                let (lo, hi) = range_of(if o["param"].is_null() { "intensity" } else { s_of(&o["param"]) });
                if o["low"].is_null() { o["low"] = jnum(lo); }
                if o["high"].is_null() { o["high"] = jnum(hi); }
            }
        }
    }
    common_fields(&mut o, s);
    next["effects"][id] = effect_of(o);
    done(next, format!("{} SET", label("fx", id, show)))
}

// ---------------------------------------------------------------------------------------------------------------
// HOME (config.js homeEdit)

pub fn home_edit(doc: &Value, cmd: &Value) -> Out {
    let mut next = doc.clone();
    let sp = s_of(&cmd["space"]);
    if !is_obj(&next["spaces"][sp]) { return fail(format!("NO SPACE {}", up(sp))); }
    let mut id: Option<String> = if !next["spaces"][sp]["homePalette"].is_null() { Some(s_of(&next["spaces"][sp]["homePalette"]).to_string()) } else if !next["homePalette"].is_null() { Some(s_of(&next["homePalette"]).to_string()) } else { None };
    if !is_obj(&next["presets"]) { next["presets"] = json!({}); }
    if id.as_ref().map_or(true, |i| i.is_empty() || !is_obj(&next["presets"][i.as_str()])) {
        if cmd["value"].is_null() { return fail("NO HOME PALETTE"); }
        let nid = format!("{sp}.home");
        let sname = if truthy(&next["spaces"][sp]["name"]) { s_of(&next["spaces"][sp]["name"]).to_string() } else { sp.to_string() };
        next["presets"][&nid] = json!({ "name": format!("Home: {sname}"), "profiles": {} });
        next["spaces"][sp]["homePalette"] = json!(nid);
        id = Some(nid);
    }
    let id = id.unwrap();
    let (sect, k) = if !cmd["fixture"].is_null() { ("values", s_of(&cmd["fixture"])) } else { ("profiles", s_of(&cmd["profile"])) };
    let param = s_of(&cmd["param"]);
    let what = format!("HOME {} {} {}", if !cmd["fixture"].is_null() { "FIX" } else { "PROFILE" }, up(k), up(param));
    let pre_ = &mut next["presets"][&id];
    if cmd["value"].is_null() {
        if pre_[sect][k][param].is_null() { return fail(format!("{what} IS NOT SET")); }
        del(&mut pre_[sect][k], param);
        if pre_[sect][k].as_object().map_or(true, |o| o.is_empty()) { del(&mut pre_[sect], k); }
        if pre_["profiles"].is_null() && pre_["values"].is_null() { pre_["profiles"] = json!({}); }
        return done(next, format!("{what} CLEARED"));
    }
    if pre_[sect].is_null() { pre_[sect] = json!({}); }
    let mut block = if is_obj(&pre_[sect][k]) { pre_[sect][k].clone() } else { json!({}) };
    block[param] = cmd["value"].clone();
    pre_[sect][k] = block;
    done(next, format!("{what} {}", js_str(&cmd["value"])))
}

// ---------------------------------------------------------------------------------------------------------------
// CONFIG (config.js configEdit): Setup edits of one show-file section

fn show_meta_edit(doc: &Value, cmd: &Value) -> Out {
    let mut next = doc.clone();
    let key: Vec<&Value> = match cmd.get("key") { None | Some(Value::Null) => vec![], Some(Value::Array(a)) => a.iter().collect(), Some(k) => vec![k] };
    let dest_of = |f: &str| match f { "name" => Some("name"), "showKind" => Some("showKind"), "location" => Some("location"), "about" => Some("_about"), "homePalette" => Some("homePalette"), _ => None };
    let field = key.first().map(|k| js_str(k)).unwrap_or_default();
    if key.len() != 1 || dest_of(&field).is_none() { return fail("SHOW NEEDS name, showKind, location, about OR homePalette"); }
    let dest = dest_of(&field).unwrap();
    let what = format!("SHOW {}", up(&field));
    let v = &cmd["value"];
    if v.is_null() {
        if next.get(dest).is_none() { return fail(format!("NO {what}")); }
        del(&mut next, dest);
        return done(next, format!("CLEARED {what}"));
    }
    if field == "name" || field == "showKind" || field == "about" {
        let Some(t) = v.as_str() else { return fail(format!("{what} MUST BE TEXT")) };
        let text: String = js_trim(t).chars().take(if field == "about" { 500 } else { 80 }).collect();
        if field == "name" && text.is_empty() { return fail("SHOW NAME REQUIRED"); }
        if field == "showKind" && text.is_empty() { del(&mut next, "showKind"); return done(next, format!("CLEARED {what}")); }
        next[dest] = json!(text);
        return done(next, format!("SET {what}"));
    }
    if field == "homePalette" {
        let Some(t) = v.as_str().map(js_trim).filter(|t| !t.is_empty()) else { return fail("HOME PALETTE MUST BE A PRESET ID") };
        next["homePalette"] = json!(t);
        return done(next, format!("SET {what}"));
    }
    if let Some(t) = v.as_str() {
        let text: String = js_trim(t).chars().take(120).collect();
        if text.is_empty() { del(&mut next, "location"); return done(next, format!("CLEARED {what}")); }
        next["location"] = json!(text);
        return done(next, format!("SET {what}"));
    }
    let Some(m) = v.as_object() else { return fail("LOCATION MUST BE TEXT OR { VENUE, SITE, VERSION }") };
    let mut loc = serde_json::Map::new();
    for k in ["venue", "site", "version", "note"] {
        let x = m.get(k);
        if x.map_or(true, |x| x.is_null() || *x == "") { continue; }
        let Some(t) = x.and_then(|x| x.as_str()) else { return fail(format!("LOCATION {} MUST BE TEXT", up(k))) };
        loc.insert(k.into(), json!(js_trim(t).chars().take(match k { "note" => 200, "version" => 40, _ => 80 }).collect::<String>()));
    }
    if loc.is_empty() { del(&mut next, "location"); return done(next, format!("CLEARED {what}")); }
    next["location"] = Value::Object(loc);
    done(next, format!("SET {what}"))
}

pub fn config_edit(doc: &Value, cmd: &Value) -> Out {
    let section = s_of(&cmd["section"]);
    if section == "show" { return show_meta_edit(doc, cmd); }
    let mut next = doc.clone();
    let key: Vec<String> = match cmd.get("key") { None | Some(Value::Null) => vec![], Some(Value::Array(a)) => a.iter().map(|k| js_str(k)).collect(), Some(k) => vec![js_str(k)] };
    let what = std::iter::once(section.to_string()).chain(key.iter().cloned()).collect::<Vec<_>>().join(" ");
    if key.is_empty() {
        next[section] = cmd["value"].clone();
        return done(next, format!("SET {}", up(&what)));
    }
    if !is_obj(&next[section]) { next[section] = json!({}); }
    let mut o = &mut next[section];
    for k in &key[..key.len() - 1] {
        if !is_obj(&o[k.as_str()]) { o[k.as_str()] = json!({}); }
        o = &mut o[k.as_str()];
    }
    let last = key.last().unwrap();
    if cmd["value"].is_null() {
        if o.get(last.as_str()).is_none() { return fail(format!("NO {}", up(&what))); }
        del(o, last);
        return done(next, format!("DELETED {}", up(&what)));
    }
    o[last.as_str()] = cmd["value"].clone();
    done(next, format!("SET {}", up(&what)))
}

// ---------------------------------------------------------------------------------------------------------------
// CONVERT: LOOK n AS OVERLAY / OVERLAY n AS LOOK

const LOOK_ONLY: [&str; 2] = ["timing", "archived"];
const OVERLAY_ONLY: [&str; 7] = ["priority", "merge", "in", "out", "exclusive", "hit", "survive"];

pub fn convert(show: &Value, doc: &Value, cmd: &Value) -> Out {
    let kind = s_of(&cmd["kind"]);
    let to_kind = s_of(&cmd["to"]);
    let id = s_of(&cmd["id"]);
    let to_look = to_kind == "look";
    let (from, to) = (section_of(kind), section_of(to_kind));
    let name = label(kind, id, show);
    if kind == to_kind { return fail(format!("{name} IS ALREADY {}", if to_look { "A LOOK" } else { "AN OVERLAY" })); }
    if !doc[to][id].is_null() { return fail(format!("{} {} EXISTS", up(to_kind), up(id))); }
    let mut next = doc.clone();
    let mut o = next[from][id].clone();
    let (park_out, park_in) = if to_look { ("asOverlay", "asLook") } else { ("asLook", "asOverlay") };
    let (out_fields, in_fields): (&[&str], &[&str]) = if to_look { (&OVERLAY_ONLY, &LOOK_ONLY) } else { (&LOOK_ONLY, &OVERLAY_ONLY) };
    let mut parked = Map::new();
    for k in out_fields { if !o[*k].is_null() { parked.insert(k.to_string(), o[*k].clone()); del(&mut o, k); } }
    let back = if is_obj(&o[park_in]) { Some(o[park_in].clone()) } else { None };
    del(&mut o, park_in);
    let had_parked = !parked.is_empty();
    let parked_timing_intensity = parked.get("timing").map(|t| t["intensity"].clone()).filter(|v| !v.is_null());
    if had_parked { o[park_out] = Value::Object(parked); }
    if let Some(b) = &back {
        for k in in_fields { if !b[*k].is_null() { o[*k] = b[*k].clone(); } }
    } else if !to_look {
        let t = parked_timing_intensity.or_else(|| { let f = &show["spaces"][s_of(&o["space"])]["fade"]["intensity"]; if f.is_null() { None } else { Some(f.clone()) } });
        if let Some(t) = t {
            let (up_t, down_t) = if t.is_number() { (t.as_f64(), t.as_f64()) } else { (t["up"].as_f64(), if !t["down"].is_null() { t["down"].as_f64() } else { t["up"].as_f64() }) };
            if let Some(u) = up_t.filter(|u| *u > 0.0) { o["in"] = jnum(u); }
            if let Some(d) = down_t.filter(|d| *d > 0.0) { o["out"] = jnum(d); }
        }
    }
    let space = o["space"].clone();
    let taken = |next: &Value, n: &Value| entries(&next[to]).iter().any(|(_, x)| is_obj(x) && x["space"] == space && x.get("number").map_or(false, |m| same(m, n)));
    let was = o["number"].clone();
    if let Some(bn) = back.as_ref().map(|b| b["number"].clone()).filter(|n| !n.is_null() && !taken(&next, n)) { o["number"] = bn; }
    else if o["number"].is_null() || taken(&next, &o["number"]) { o["number"] = jnum(next_library_number(&next[to], s_of(&space))); }
    if !was.is_null() && !same(&was, &o["number"]) {
        let mut p = if is_obj(&o[park_out]) { o[park_out].clone() } else { json!({}) };
        p["number"] = was;
        o[park_out] = p;
    }
    del(&mut next[from], id);
    if !is_obj(&next[to]) { next[to] = json!({}); }
    next[to][id] = o.clone();

    // What points at it.
    let mut moved = 0usize;
    let mut blocked: Option<String> = None;
    let swap = |c: &Value, wh: &str, moved: &mut usize, blocked: &mut Option<String>| -> Value {
        if !is_obj(c) { return c.clone(); }
        if !to_look && c["op"] == "fire" && c["look"] == id {
            *moved += 1;
            let mut r = Map::new();
            for (k, v) in entries(c) { if !["fade", "look", "op"].contains(&k.as_str()) { r.insert(k.clone(), v.clone()); } }
            r.insert("op".into(), json!("overlay")); r.insert("overlay".into(), json!(id)); r.insert("on".into(), json!(true));
            return Value::Object(r);
        }
        if to_look && c["op"] == "overlay" && c["overlay"] == id {
            if c["on"] == false { if blocked.is_none() { *blocked = Some(format!("{wh} TAKES {} OUT", up(id))); } return c.clone(); }
            *moved += 1;
            let mut r = Map::new();
            for (k, v) in entries(c) { if !["overlay", "on", "op"].contains(&k.as_str()) { r.insert(k.clone(), v.clone()); } }
            r.insert("op".into(), json!("fire")); r.insert("look".into(), json!(id));
            return Value::Object(r);
        }
        c.clone()
    };
    let swap_all = |c: &Value, wh: &str, moved: &mut usize, blocked: &mut Option<String>| -> Value {
        match c.as_array() { Some(a) => Value::Array(a.iter().map(|x| swap(x, wh, moved, blocked)).collect()), None => swap(c, wh, moved, blocked) }
    };
    for (sect, word) in [("gpi", "GPI"), ("rosstalk", "ROSSTALK"), ("closures", "CLOSURE")] {
        let ks: Vec<(String, Value)> = entries(&next["triggers"][sect]).into_iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (k, c) in ks {
            if k.starts_with('_') { continue; }
            let wh = format!("{word} {}", up(&k));
            let mut n = swap_all(&c, &wh, &mut moved, &mut blocked);
            if is_obj(&n) && !n["onOpen"].is_null() { let oo = swap_all(&n["onOpen"].clone(), &format!("{wh} OPEN"), &mut moved, &mut blocked); n["onOpen"] = oo; }
            next["triggers"][sect][&k] = n;
        }
    }
    if let Some(b) = blocked { return fail(format!("{b} · CHANGE IT FIRST")); }
    let (from_key, to_key) = (kind, to_kind);
    let ks: Vec<String> = entries(&next["kiosks"]).iter().filter(|(_, k)| is_obj(k)).map(|(k, _)| (*k).clone()).collect();
    for kid in ks {
        let kiosk = &mut next["kiosks"][&kid];
        if let Some(items) = kiosk["items"].as_array_mut() {
            for it in items.iter_mut() { if is_obj(it) && it[from_key] == id { del(it, from_key); it[to_key] = json!(id); moved += 1; } }
        }
        let lk = format!("{from_key}:{id}");
        if let Some(l) = kiosk["style"]["labels"].as_object_mut() {
            if let Some(v) = l.get(&lk).filter(|v| !v.is_null()).cloned() { l.insert(format!("{to_key}:{id}"), v); l.shift_remove(&lk); }
        }
    }
    let mut lines = 0usize;
    let dk: Vec<String> = entries(&next["decks"]).iter().map(|(k, _)| (*k).clone()).collect();
    for d in dk {
        let np = next["decks"][&d]["pages"].as_array().map_or(0, |p| p.len());
        for pi in 0..np {
            let kk: Vec<String> = entries(&next["decks"][&d]["pages"][pi]["keys"]).iter().map(|(k, _)| (*k).clone()).collect();
            for kn in kk {
                let kiosk = &mut next["decks"][&d]["pages"][pi]["keys"][&kn];
                if !is_obj(kiosk) { continue; }
                if kiosk["do"] == from_key && kiosk["id"] == id { kiosk["do"] = json!(to_key); moved += 1; }
                else if kiosk["do"] == "line" && kiosk["line"].as_str().map_or(false, |l| names_word(l, from_key, id)) { lines += 1; }
            }
        }
    }
    let mut extra: Vec<String> = vec![];
    if moved > 0 { extra.push(format!("{moved} REF{} MOVED", if moved == 1 { "" } else { "S" })); }
    if lines > 0 { extra.push(format!("{lines} COMMAND KEY{} NAME IT: CHECK", if lines == 1 { "" } else { "S" })); }
    let tail = if extra.is_empty() { String::new() } else { format!(" · {}", extra.join(" · ")) };
    done(next, format!("{name} AS {} {}{tail}", up(to_kind), js_str(&o["number"])))
}

/// `/\b<kind>\s+<id>\b/i` on a line of text.
fn names_word(line: &str, kind: &str, id: &str) -> bool {
    let l = line.to_lowercase();
    let (k, i) = (kind.to_lowercase(), id.to_lowercase());
    let is_w = |c: char| c.is_alphanumeric() || c == '_';
    let chars: Vec<(usize, char)> = l.char_indices().collect();
    let mut start = 0;
    while let Some(p) = l[start..].find(&k) {
        let at = start + p;
        let before_ok = l[..at].chars().next_back().map_or(true, |c| !is_w(c));
        let after = &l[at + k.len()..];
        let trimmed = after.trim_start();
        if before_ok && trimmed.len() < after.len() && trimmed.starts_with(&i) {
            let rest = &trimmed[i.len()..];
            let ends = rest.chars().next().map_or(true, |c| !is_w(c));
            let id_last_w = i.chars().next_back().map_or(false, is_w);
            let id_first_w = i.chars().next().map_or(false, is_w);
            if (ends || !id_last_w) && id_first_w { return true; }
        }
        start = at + k.len();
        let _ = &chars;
    }
    false
}
