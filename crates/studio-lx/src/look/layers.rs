//! The programmer and MANUAL layers: `set`, `clear` and `parked` (port of `_set`, `_clear`, `_parked` in
//! `src/look/engine.js` and their checks in `src/look/commands.js`).

use serde_json::{json, Value};
use std::collections::HashSet;

use super::cli_view::targets_view;
use super::engine::{fail, ok_ignored, ok_msg, ExecResult, LookEngine};
use super::params::{clamp, range_of, PARAMS};
use super::resolve::{layer_value, resolve_space, LayerEntry, ResolveOpts, SpaceState, TimeSpec};
use super::runtime_json::time_of;
use super::show::{EntryVal, Show};

/// A set that touches more fixtures than this asks first.
pub const CONFIRM_OVER: usize = 50;

fn up(s: &str) -> String { s.to_uppercase() }
fn is_obj(v: &Value) -> bool { v.is_object() }
fn num(v: &Value) -> Option<f64> { v.as_f64().filter(|n| n.is_finite()) }
/// A JavaScript template literal's text for a value.
fn js_text(v: Option<&Value>) -> String {
    match v { None => "undefined".into(), Some(Value::Null) => "null".into(), Some(Value::String(s)) => s.clone(), Some(x) => x.to_string() }
}

fn check_space(show: &Show, cmd: &Value, allow_all: bool) -> Option<String> {
    let sp = cmd.get("space");
    if allow_all && sp.and_then(|s| s.as_str()) == Some("all") { return None; }
    match sp.and_then(|s| s.as_str()) { Some(s) if show.spaces.contains_key(s) => None, _ => Some(format!("no space \"{}\"", js_text(sp))) }
}

fn check_targets(cmd: &Value, required: bool) -> Option<String> {
    let t = cmd.get("targets").filter(|v| !v.is_null());
    let Some(t) = t else { return if required { Some("targets required".into()) } else { None } };
    let Some(a) = t.as_array() else { return Some("targets must be a list".into()) };
    if required && a.is_empty() { return Some("nothing selected".into()); }
    for x in a {
        if x.as_str().and_then(qlx_cli::targets::parse_target).is_none() { return Some(format!("bad target \"{}\"", js_text(Some(x)))); }
    }
    None
}

fn time_ok(t: &Value) -> bool {
    if let Some(n) = num(t) { return n >= 0.0; }
    let Some(o) = t.as_object() else { return false };
    ["up", "down"].iter().all(|k| o.get(*k).map_or(true, |v| v.is_null() || num(v).map_or(false, |n| n >= 0.0)))
}

fn layer_ok(cmd: &Value) -> bool { matches!(cmd.get("layer").and_then(|v| v.as_str()), Some("programmer" | "manual")) }

/// What is wrong with a `set`, `clear` or `parked` command (lowercase, as Node's `checkCommand`), or `None`.
pub fn check_layers(show: &Show, cmd: &Value) -> Option<String> {
    let op = cmd.get("op").and_then(|v| v.as_str()).unwrap_or("");
    let has_time = cmd.get("time").map_or(false, |t| !t.is_null());
    match op {
        "set" => {
            if let Some(e) = check_space(show, cmd, false) { return Some(e); }
            if !layer_ok(cmd) { return Some("layer must be programmer or manual".into()); }
            if let Some(e) = check_targets(cmd, true) { return Some(e); }
            let values = cmd.get("values").filter(|v| !v.is_null());
            if values.map_or(false, |v| !is_obj(v)) { return Some("values must be { param: value }".into()); }
            let presets = cmd.get("presets").filter(|v| !v.is_null());
            if presets.map_or(false, |v| !v.is_array()) { return Some("presets must be a list".into()); }
            let nvals = values.and_then(|v| v.as_object()).map_or(0, |o| o.len());
            let npre = presets.and_then(|v| v.as_array()).map_or(0, |a| a.len());
            if nvals == 0 && npre == 0 { return Some("nothing to set".into()); }
            let sp = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("");
            for (p, v) in values.and_then(|v| v.as_object()).into_iter().flatten() {
                if !PARAMS.contains(&p.as_str()) && !show.fixtures.values().any(|fixture| fixture.space == sp && fixture.params.contains(p)) { return Some(format!("no parameter \"{p}\"")); }
                if let Some(n) = num(v) {
                    let (lo, hi) = range_of(p);
                    if n < lo || n > hi { return Some(format!("{p} {} is outside {}..{}", qlx_cli::util::js_num(n), qlx_cli::util::js_num(lo), qlx_cli::util::js_num(hi))); }
                } else if is_obj(v) && v.get("relPercent").is_some() {
                    if p != "intensity" { return Some("proportional adjustment is only for intensity".into()); }
                    let extra = v.as_object().unwrap().keys().any(|k| k != "relPercent" && k != "scaleOf");
                    let scale = v.get("scaleOf").filter(|x| !x.is_null());
                    if v["relPercent"].as_f64().filter(|n| n.is_finite()).is_none() || extra || scale.map_or(false, |x| x != &json!(true)) {
                        return Some("intensity: relPercent must be a finite number; scaleOf may only be true".into());
                    }
                } else if is_obj(v) && v.get("rel").and_then(num).is_some() {
                } else if is_obj(v) && v.get("preset").map_or(false, |x| x.is_string()) {
                    let id = v["preset"].as_str().unwrap();
                    if !show.presets.contains_key(id) { return Some(format!("no preset \"{id}\"")); }
                } else {
                    return Some(format!("{p}: value must be a number, {{ rel }}, {{ preset }}{}", if p == "intensity" { " or { relPercent }" } else { "" }));
                }
            }
            for id in presets.and_then(|v| v.as_array()).into_iter().flatten() {
                let id = id.as_str().unwrap_or("");
                if !show.presets.contains_key(id) { return Some(format!("no preset \"{}\"", js_text(presets.and_then(|a| a.as_array()).and_then(|a| a.iter().find(|x| x.as_str().unwrap_or("") == id))))); }
            }
            if has_time && !time_ok(&cmd["time"]) { return Some("time must be seconds, or { up, down }".into()); }
            None
        }
        "clear" => {
            let has_targets = cmd.get("targets").and_then(|t| t.as_array()).map_or(false, |a| !a.is_empty());
            if has_time && !has_targets { return Some("time needs targets (a timed take-out)".into()); }
            if has_time && !time_ok(&cmd["time"]) { return Some("time must be seconds, or { up, down }".into()); }
            check_space(show, cmd, !has_targets).or_else(|| (!layer_ok(cmd)).then(|| "layer must be programmer or manual".to_string())).or_else(|| check_targets(cmd, false))
        }
        "parked" => check_space(show, cmd, true).or_else(|| (!matches!(cmd.get("action").and_then(|v| v.as_str()), Some("restore" | "discard"))).then(|| "action must be restore or discard".to_string())),
        _ => None,
    }
}

fn ask_big(question: String, label: String, cmd: &Value) -> ExecResult {
    let mut c = cmd.clone();
    c["confirmBig"] = json!(true);
    ExecResult { ok: false, message: question.clone(), ignored: false, ask: Some(json!({ "question": question, "options": [{ "label": label, "cmd": c }] })) }
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The fixtures a target list means, grouped by their own space (first seen first), or the first error.
fn fixtures_by_space(eng: &LookEngine, targets: &[String]) -> Result<Vec<(String, Vec<String>)>, String> {
    let view = targets_view(&eng.show);
    let (fixtures, errors) = qlx_cli::targets::expand_targets(&view, None, targets);
    if let Some(e) = errors.into_iter().next() { return Err(e); }
    let mut by: Vec<(String, Vec<String>)> = vec![];
    for f in fixtures {
        let sp = eng.show.fixtures[&f].space.clone();
        match by.iter_mut().find(|(s, _)| *s == sp) { Some((_, v)) => v.push(f), None => by.push((sp, vec![f])) }
    }
    Ok(by)
}

/// What the space shows with the layer's own entries in or out: the picture relative typing and timed take-outs work from.
fn picture(eng: &LookEngine, sp: &str, layer: &str, now: f64) -> SpaceState {
    let mut rt = eng.rt_ref(sp).cloned().unwrap_or_default();
    if layer != "programmer" { rt.programmer.clear(); }
    let opts = ResolveOpts { preview: true, masters: false, bus: false };
    resolve_space(&eng.show, &eng.show.spaces[sp], &rt, now, &opts)
}

fn layer_mut<'a>(rt: &'a mut super::resolve::SpaceRuntime, layer: &str) -> &'a mut Vec<LayerEntry> {
    if layer == "programmer" { &mut rt.programmer } else { &mut rt.manual }
}

impl LookEngine {
    /// Type values into a space's programmer or MANUAL. Only fixtures that have the parameter take it.
    pub(super) fn op_set(&mut self, cmd: &Value, now: f64) -> ExecResult {
        let layer = cmd["layer"].as_str().unwrap_or("programmer").to_string();
        let by = match fixtures_by_space(self, &strings(cmd.get("targets"))) { Ok(b) => b, Err(e) => return fail(e) };
        if by.is_empty() { return fail("NOTHING SELECTED"); }
        struct Work { sp: String, cur: SpaceState, adds: Vec<(String, String, EntryVal)> }
        let values = cmd.get("values").and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let presets = strings(cmd.get("presets"));
        let mut work: Vec<Work> = vec![];
        for (sp, fx) in &by {
            let cur = picture(self, sp, &layer, now);
            let mut adds = vec![];
            for f in fx {
                let fixture = &self.show.fixtures[f];
                for (p, v) in &values {
                    if !fixture.params.contains(p) { continue; }
                    let (lo, hi) = range_of(p);
                    let here = cur.get(f).and_then(|m| m.get(p)).copied().unwrap_or(0.0);
                    if let Some(n) = v.as_f64() { adds.push((f.clone(), p.clone(), EntryVal::Num(clamp(n, lo, hi)))); }
                    else if let Some(rp) = v.get("relPercent").and_then(|x| x.as_f64()) { adds.push((f.clone(), p.clone(), EntryVal::Num(clamp(here * (1.0 + rp / 100.0).max(0.0), lo, hi)))); }
                    else if let Some(r) = v.get("rel").and_then(|x| x.as_f64()) { adds.push((f.clone(), p.clone(), EntryVal::Num(clamp(here + r, lo, hi)))); }
                    else if let Some(id) = v.get("preset").and_then(|x| x.as_str()) {
                        if self.show.presets.get(id).and_then(|pre_| pre_.values.get(f)).and_then(|m| m.get(p)).is_some() { adds.push((f.clone(), p.clone(), EntryVal::Preset(id.to_string()))); }
                    }
                }
                for id in &presets {
                    if let Some(m) = self.show.presets.get(id).and_then(|pre_| pre_.values.get(f)) {
                        for p in m.keys() { if fixture.params.contains(p) { adds.push((f.clone(), p.clone(), EntryVal::Preset(id.clone()))); } }
                    }
                }
            }
            work.push(Work { sp: sp.clone(), cur, adds });
        }
        work.retain(|w| !w.adds.is_empty());
        let n: usize = work.iter().map(|w| w.adds.iter().map(|a| a.0.as_str()).collect::<HashSet<_>>().len()).sum();
        if n == 0 {
            let what: Vec<String> = values.keys().cloned().chain(presets.iter().cloned()).map(|s| up(&s)).collect();
            return fail(format!("NO {} IN SELECTION", what.join(" ")));
        }
        if n > CONFIRM_OVER && cmd.get("confirmBig") != Some(&json!(true)) {
            return ask_big(format!("{n} CH INTO {}?", up(&layer)), format!("SET {n} CH"), cmd);
        }
        let time = cmd.get("time").filter(|t| !t.is_null()).and_then(time_of);
        for w in work {
            let list = layer_mut(self.rt(&w.sp), &layer);
            for (f, p, v) in w.adds {
                let mut e = LayerEntry { f: f.clone(), p: p.clone(), v, at: Some(now), from: None, t: None, out: false };
                if let Some(t) = time { e.from = Some(w.cur.get(&f).and_then(|m| m.get(&p)).copied().unwrap_or(0.0)); e.t = Some(t); }
                list.retain(|x| !(x.f == f && x.p == p));
                list.push(e);
            }
        }
        ok_msg(format!("{} {n} FIXTURE{}", up(&layer), if n > 1 { "S" } else { "" }))
    }

    /// Empty a layer, or take some fixtures out of it; with a time each entry fades to what is underneath, then goes.
    pub(super) fn op_clear(&mut self, cmd: &Value, now: f64) -> ExecResult {
        let layer = cmd["layer"].as_str().unwrap_or("programmer").to_string();
        let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let targets = strings(cmd.get("targets"));
        if targets.is_empty() {
            for s in self.spaces_of(&space) { layer_mut(self.rt(&s), &layer).clear(); }
            if space == "all" { return ok_msg(format!("CLEARED {} ALL", up(&layer))); }
            let mut left: Vec<(String, usize)> = vec![];
            for s in self.spaces_of("all") {
                let n = layer_mut(self.rt(&s), &layer).iter().filter(|e| !e.out).map(|e| e.f.clone()).collect::<HashSet<_>>().len();
                if n > 0 { left.push((s, n)); }
            }
            let tail = if left.is_empty() { String::new() } else { format!(" · {} · CLEAR {} ALL", left.iter().map(|(s, n)| format!("{n} IN {}", up(s))).collect::<Vec<_>>().join(", "), up(&layer)) };
            return ok_msg(format!("CLEARED {}{tail}", up(&layer)));
        }
        let by = match fixtures_by_space(self, &targets) { Ok(b) => b, Err(e) => return fail(e) };
        let count: usize = by.iter().map(|(_, v)| v.len()).sum();
        let time = cmd.get("time").filter(|t| !t.is_null()).and_then(time_of);
        let timed = time.map_or(false, |t| !matches!(t, TimeSpec::Sec(n) if n <= 0.0));
        for (sp, fx) in by {
            if !timed { layer_mut(self.rt(&sp), &layer).retain(|e| !fx.contains(&e.f)); continue; }
            let cur = picture(self, &sp, &layer, now);
            let show = &self.show as *const Show;
            let rt = self.rt(&sp);
            // SAFETY: `show` is only read while `rt` borrows a different field of the engine.
            let show = unsafe { &*show };
            let list = layer_mut(rt, &layer);
            for e in list.iter_mut() {
                if fx.contains(&e.f) && !e.out {
                    let from = cur.get(&e.f).and_then(|m| m.get(&e.p)).copied().or_else(|| layer_value(show, e, now)).unwrap_or(0.0);
                    *e = LayerEntry { f: e.f.clone(), p: e.p.clone(), v: e.v.clone(), out: true, from: Some(from), at: Some(now), t: time };
                }
            }
        }
        ok_msg(format!("{} {count} OUT{}", up(&layer), if timed { " (FADING)" } else { "" }))
    }

    /// A programmer parked at start: back into the programmer, or dropped.
    pub(super) fn op_parked(&mut self, cmd: &Value) -> ExecResult {
        let space = cmd.get("space").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let spaces: Vec<String> = self.spaces_of(&space).into_iter().filter(|s| self.rt_ref(s).map_or(false, |r| !r.parked.is_empty())).collect();
        let word = if space == "all" { " ALL" } else { "" };
        if spaces.is_empty() {
            return ok_ignored(format!("NOTHING PARKED{}", if space == "all" { String::new() } else { format!(" IN {}", up(&space)) }));
        }
        let n: usize = spaces.iter().map(|s| self.rt_ref(s).unwrap().parked.iter().map(|e| e.f.as_str()).collect::<HashSet<_>>().len()).sum();
        if cmd["action"] == "discard" {
            for s in &spaces { self.rt(s).parked.clear(); }
            return ok_msg(format!("DISCARDED {n} PARKED{word}"));
        }
        if n > CONFIRM_OVER && cmd.get("confirmBig") != Some(&json!(true)) {
            return ask_big(format!("RESTORE {n} CH INTO PROGRAMMER?"), format!("RESTORE {n} CH"), cmd);
        }
        for s in &spaces {
            let rt = self.rt(s);
            let key = |e: &LayerEntry| (e.f.clone(), e.p.clone());
            let have: HashSet<(String, String)> = rt.programmer.iter().map(key).collect();
            let mut next: Vec<LayerEntry> = rt.parked.iter().filter(|e| !have.contains(&key(e))).cloned().collect();
            next.append(&mut rt.programmer);
            rt.programmer = next;
            rt.parked.clear();
        }
        ok_msg(format!("RESTORED {n} TO PROGRAMMER{word}"))
    }
}

