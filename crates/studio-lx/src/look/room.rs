//! The room builder: a viewer pack (`rig.json` + `model.glb`) for any space from numbers, with no 3D model of it, and a
//! room spec read from an Eos ASCII export's Augment3d positions. Port of Node's `tools/room/room.js`,
//! `room-pack.js` and the server half of `eos.js`. The plan editor itself is a browser page (public/viewer/room/).
//!
//! A room spec (`qlxRoom 1`) gives each space's size, walls, cyc, set pieces and hanging positions; fixtures hang on a
//! position. Space coordinates: origin at the centre of the floor, y up, -z upstage, +z toward the cameras.
use super::import::js_normalize;
use crate::util::{js_round, to_num, truthy};
use serde_json::{json, Map, Value};
use std::collections::HashSet;

const POSITION_TYPES: [&str; 7] = ["pipe", "grid", "boom", "stand", "truss", "catwalk", "floor"];
const SET_TYPES: [&str; 8] = ["box", "desk", "riser", "flat", "wall", "screen", "column", "green"];
const SIDES: [&str; 4] = ["back", "front", "left", "right"];
const KINDS: [&str; 3] = ["spot", "fresnel", "panel"];
const HANG: f64 = 1.0;
const HANG_PANEL: f64 = 1.1;
const HANG_TRUSS: f64 = 1.6;
const RAIL: f64 = 3.0;
const TALENT: f64 = 5.2;
const GAP: f64 = 15.0;
const M_TO_FT: f64 = 1.0 / 0.3048;

fn mat_color(m: &str) -> Option<[f64; 3]> {
    Some(match m {
        "floor" => [0.18, 0.18, 0.2], "wall" => [0.32, 0.32, 0.35], "cyc" => [0.92, 0.92, 0.92], "pipe" => [0.4, 0.4, 0.42], "truss" => [0.55, 0.56, 0.6],
        "catwalk" => [0.3, 0.3, 0.32], "set" => [0.55, 0.55, 0.58], "desk" => [0.8, 0.85, 0.9], "riser" => [0.3, 0.3, 0.32], "flat" => [0.45, 0.47, 0.52],
        "screen" => [0.05, 0.15, 0.35], "led" => [0.05, 0.15, 0.35], "column" => [0.6, 0.58, 0.55], "green" => [0.1, 0.6, 0.2],
        _ => return None,
    })
}

/// `N(v)`: a finite number from a number or numeric text; null for '' and null.
fn nn(v: &Value) -> Option<f64> {
    match v {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::Array(_) | Value::Object(_) => None,
        o => { let x = to_num(o); if x.is_finite() { Some(x) } else { None } }
    }
}
fn r2(v: f64) -> f64 { js_round(v * 100.0) / 100.0 }
fn s_of(v: &Value) -> String { match v { Value::String(s) => s.clone(), Value::Null => String::new(), o => qlx_cli::util::js_str(o) } }
fn is_num(v: &Value) -> bool { v.as_f64().map_or(false, |x| x.is_finite()) }
fn vec3(v: &Value) -> bool { v.as_array().map_or(false, |a| a.len() == 3 && a.iter().all(is_num)) }
fn present(v: &Value) -> bool { !v.is_null() && v != "" }
fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in s.to_lowercase().chars() {
        let c = match c { 'à'..='å' => 'a', 'ç' => 'c', 'è'..='ë' => 'e', 'ì'..='ï' => 'i', 'ñ' => 'n', 'ò'..='ö' | 'ø' => 'o', 'ù'..='ü' => 'u', 'ý' | 'ÿ' => 'y', o => o };
        if c.is_ascii_lowercase() || c.is_ascii_digit() { if gap && !out.is_empty() { out.push('-'); } gap = false; out.push(c); } else { gap = true; }
    }
    out
}

// ---------------------------------------------------------------- spec
fn merge_pipes(sp: &Value) -> Value {
    let mut m = sp.as_object().cloned().unwrap_or_default();
    let pipes = m.shift_remove("pipes");
    let mut pos: Vec<Value> = m.get("positions").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    if let Some(Value::Array(ps)) = pipes {
        for p in ps {
            let mut o = Map::new();
            o.insert("type".into(), json!("pipe"));
            if let Some(po) = p.as_object() { for (k, v) in po { o.insert(k.clone(), v.clone()); } }
            pos.push(Value::Object(o));
        }
    }
    m.insert("positions".into(), Value::Array(pos));
    Value::Object(m)
}

/// A qlxRoom or qlxSurvey document as a room spec.
pub fn room_spec(doc: &Value) -> Option<Value> {
    if doc["qlxRoom"] == 1 {
        let mut m = doc.as_object().cloned().unwrap_or_default();
        m.insert("spaces".into(), Value::Array(doc["spaces"].as_array().map(|a| a.iter().map(merge_pipes).collect()).unwrap_or_default()));
        return Some(Value::Object(m));
    }
    if doc["qlxSurvey"] == 1 {
        let types = &doc["types"];
        let type_of = |id: &Value| -> Value {
            match types { Value::Array(a) => a.iter().find(|t| &t["id"] == id).cloned().unwrap_or(Value::Null), Value::Object(o) => o.get(&s_of(id)).cloned().unwrap_or(Value::Null), _ => Value::Null }
        };
        let fixtures: Vec<Value> = doc["fixtures"].as_array().map(|a| a.iter().filter(|f| f.is_object() && !truthy(&f["deleted"])).map(|f| {
            let t = type_of(&f["type"]);
            let pos = f["pos"].as_array().map(|a| a.iter().map(|v| nn(v).map_or(Value::Null, crate::util::num)).collect::<Vec<_>>());
            let pos = pos.filter(|p| p.iter().any(|v| !v.is_null()));
            let kind_src = { let k = s_of(&t["kind"]); if truthy(&t["kind"]) { k } else { s_of(&t["model"]) } };
            let ty = if truthy(&t["label"]) { s_of(&t["label"]) } else {
                let mm = [s_of(&t["make"]), s_of(&t["model"])].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
                if !mm.is_empty() { mm } else if let Value::String(s) = &f["type"] { s.clone() } else { String::new() }
            };
            let position = if !f["position"].is_null() { f["position"].clone() } else if f["pipe"] != "" && !f["pipe"].is_null() { f["pipe"].clone() } else { Value::Null };
            json!({ "id": f["id"], "space": f["space"], "position": position, "at": nn(&f["at"]).map_or(Value::Null, crate::util::num),
                "pos": pos.map_or(Value::Null, Value::Array),
                "aim": if truthy(&f["aim"]["area"]) { json!({ "area": f["aim"]["area"] }) } else if let Some(a) = f["aim"]["pos"].as_array() { Value::Array(a.iter().map(|v| nn(v).map_or(Value::Null, crate::util::num)).collect()) } else { Value::Null },
                "kind": kind_of(&kind_src), "type": ty, "label": if truthy(&f["label"]) { f["label"].clone() } else { json!("") } })
        }).collect()).unwrap_or_default();
        return Some(json!({ "qlxRoom": 1, "name": if truthy(&doc["site"]) { doc["site"].clone() } else if truthy(&doc["title"]) { doc["title"].clone() } else { json!("Site") },
            "units": if doc["units"] == "m" { "m" } else { "ft" }, "fromSurvey": true,
            "spaces": doc["spaces"].as_array().map(|a| a.iter().map(merge_pipes).collect::<Vec<_>>()).unwrap_or_default(), "fixtures": fixtures }));
    }
    None
}

/// Fixture kind from a profile name, survey kind or type text.
pub fn kind_of(s: &str) -> String {
    let t = s.to_lowercase();
    if KINDS.contains(&t.as_str()) { return t; }
    if ["panel", "soft", "strip", "cyc", "batten", "tube", "practical", "matrix", "skypanel", "brightline", "cineo"].iter().any(|w| t.contains(w)) { return "panel".into(); }
    let par = t.match_indices("par").any(|(i, _)| match t[i + 3..].chars().next() { None => true, Some(c) => !(c.is_ascii_alphanumeric() || c == '_') || c == '_' });
    if par || ["fresnel", "wash", "dimmer", "ecl"].iter().any(|w| t.contains(w)) { return "fresnel".into(); }
    "spot".into()
}

/// Problems with a room spec (`[]` = fine).
pub fn room_problems(doc: &Value) -> Vec<String> {
    let spec = if doc["qlxRoom"] == 1 || doc["qlxSurvey"] == 1 { room_spec(doc) } else { None };
    let Some(spec) = spec else { return vec!["room: not a qlxRoom 1 or qlxSurvey 1 document".into()] };
    let mut p: Vec<String> = vec![];
    if !spec["units"].is_null() && spec["units"] != "ft" && spec["units"] != "m" { p.push("room: units ft or m".into()); }
    let spaces = spec["spaces"].as_array().cloned().unwrap_or_default();
    if spaces.is_empty() { p.push("room: no spaces".into()); }
    let mut ids: HashSet<String> = HashSet::new();
    for sp in &spaces {
        let w = format!("space {}", if present(&sp["id"]) && truthy(&sp["id"]) { s_of(&sp["id"]) } else if sp["id"].is_null() { "(no id)".into() } else { s_of(&sp["id"]) });
        if !truthy(&sp["id"]) { p.push("space: no id".into()); continue; }
        if !ids.insert(s_of(&sp["id"])) { p.push(format!("{w}: id used twice")); }
        if !(nn(&sp["width"]).map_or(false, |x| x > 0.0) && nn(&sp["depth"]).map_or(false, |x| x > 0.0)) { p.push(format!("{w}: width and depth above 0")); }
        if !sp["offset"].is_null() && !(sp["offset"].as_array().map_or(false, |a| a.len() == 2 && a.iter().all(|v| nn(v).is_some()))) { p.push(format!("{w}: offset [x, z]")); }
        let walls = &sp["walls"];
        if !walls.is_null() && *walls != true && *walls != false {
            if !walls.is_object() { p.push(format!("{w}: walls true or {{ height, sides, thickness }}")); }
            else if let Some(a) = walls["sides"].as_array() { for s in a { if !SIDES.contains(&s.as_str().unwrap_or("\u{0}")) { p.push(format!("{w}: wall side {} (back, front, left, right)", s_of(s))); } } }
        }
        if truthy(&sp["cyc"]) { let side = if truthy(&sp["cyc"]["side"]) { s_of(&sp["cyc"]["side"]) } else { "back".into() }; if !SIDES.contains(&side.as_str()) { p.push(format!("{w}: cyc side back, front, left or right")); } }
        let mut pids: HashSet<String> = HashSet::new();
        for q in sp["positions"].as_array().cloned().unwrap_or_default() {
            let qid = if q["id"].is_null() { "(no id)".to_string() } else { s_of(&q["id"]) };
            let pw = format!("{w} position {qid}");
            if q["id"].is_null() || q["id"] == "" { p.push(format!("{w}: position with no id")); continue; }
            if !pids.insert(s_of(&q["id"])) { p.push(format!("{pw}: id used twice")); }
            let t = if truthy(&q["type"]) { s_of(&q["type"]) } else { "pipe".into() };
            if !POSITION_TYPES.contains(&t.as_str()) { p.push(format!("{pw}: type {}", POSITION_TYPES.join(", "))); continue; }
            if ["pipe", "truss", "catwalk"].contains(&t.as_str()) {
                let ax = if truthy(&q["axis"]) { s_of(&q["axis"]) } else { "x".into() };
                if !["x", "z", "y"].contains(&ax.as_str()) || (ax == "y" && t != "pipe") { p.push(format!("{pw}: axis x or z{}", if t == "pipe" { " (y for a vertical pipe)" } else { "" })); }
                if ax == "y" { if nn(&q["x"]).is_none() || nn(&q["z"]).is_none() { p.push(format!("{pw}: x and z")); } }
                else if nn(&q["at"]).is_none() { p.push(format!("{pw}: at (the {} it runs at)", if ax == "x" { "z" } else { "x" })); }
                let hh = if q["height"].is_null() { &sp["gridHeight"] } else { &q["height"] };
                if ax != "y" && nn(hh).is_none() { p.push(format!("{pw}: height")); }
            }
            if (t == "boom" || t == "stand") && (nn(&q["x"]).is_none() || nn(&q["z"]).is_none()) { p.push(format!("{pw}: x and z")); }
            if t == "grid" { let hh = if q["height"].is_null() { &sp["gridHeight"] } else { &q["height"] }; if nn(hh).is_none() { p.push(format!("{pw}: height")); } }
        }
        for s in sp["set"].as_array().cloned().unwrap_or_default() {
            let t = if truthy(&s["type"]) { s_of(&s["type"]) } else { "box".into() };
            let nm = if s["name"].is_null() { String::new() } else { s_of(&s["name"]) };
            if !SET_TYPES.contains(&t.as_str()) { p.push(format!("{w} set {nm}: type {}", SET_TYPES.join(", "))); }
            else if t != "column" && !(nn(&s["w"]).map_or(false, |x| x > 0.0) && nn(&s["d"]).map_or(false, |x| x > 0.0) && nn(&s["h"]).map_or(false, |x| x > 0.0)) { p.push(format!("{w} set {nm}: w, d and h above 0")); }
        }
        for a in sp["areas"].as_array().cloned().unwrap_or_default() {
            if a["id"].is_null() || nn(&a["x"]).is_none() || nn(&a["z"]).is_none() { p.push(format!("{w}: area {} needs id, x and z", if a["id"].is_null() { "(no id)".into() } else { s_of(&a["id"]) })); }
        }
    }
    let mut fids: HashSet<String> = HashSet::new();
    for f in spec["fixtures"].as_array().cloned().unwrap_or_default() {
        let fw = format!("fixture {}", if f["id"].is_null() { "(no id)".into() } else { s_of(&f["id"]) });
        if f["id"].is_null() || f["id"] == "" { p.push("fixture: no id".into()); continue; }
        if !fids.insert(s_of(&f["id"])) { p.push(format!("{fw}: id used twice")); }
        if present(&f["kind"]) && !KINDS.contains(&f["kind"].as_str().unwrap_or("\u{0}")) { p.push(format!("{fw}: kind spot, fresnel or panel")); }
        if !f["aim"].is_null() && !(!f["aim"]["area"].is_null() || f["aim"].as_array().map_or(false, |a| a.len() == 3)) { p.push(format!("{fw}: aim {{ area }} or [x, y, z]")); }
    }
    p
}

// ---------------------------------------------------------------- build
struct Sp { id: String, name: String, src: Value, w: f64, d: f64, h: f64, grid: Option<f64>, off: [f64; 2], walls: Option<Value>, cyc: Option<Value>, positions: Vec<(String, Value)>, areas: Vec<(String, String, [f64; 3])> }

#[derive(Clone)]
struct Bx { name: Option<String>, mat: String, c: [f64; 3], s: [f64; 3], rot: Option<[f64; 3]>, side: Option<f64> }
fn bx(mat: &str, c: [f64; 3], s: [f64; 3]) -> Bx { Bx { name: None, mat: mat.into(), c, s, rot: None, side: None } }

/// Integer-like keys first and ascending, the rest as given: the order JavaScript gives an object's own keys.
fn js_key_order<T>(v: Vec<(String, T)>) -> Vec<(String, T)> {
    let idx = |k: &str| -> Option<u64> { if k == "0" || (!k.is_empty() && !k.starts_with('0') && k.bytes().all(|c| c.is_ascii_digit())) { k.parse().ok().filter(|n| *n < 4_294_967_295) } else { None } };
    let (mut a, b): (Vec<_>, Vec<_>) = v.into_iter().partition(|(k, _)| idx(k).is_some());
    a.sort_by_key(|(k, _)| idx(k).unwrap());
    a.into_iter().chain(b).collect()
}

fn layout(spec: &Value, u: f64) -> Vec<Sp> {
    let (mut next_x, mut prev_half): (f64, Option<f64>) = (0.0, None);
    let mut out = vec![];
    for sp in spec["spaces"].as_array().cloned().unwrap_or_default() {
        let (w, d) = (nn(&sp["width"]).unwrap_or(0.0), nn(&sp["depth"]).unwrap_or(0.0));
        let mut off: Option<[f64; 2]> = sp["offset"].as_array().filter(|a| a.len() == 2 && a.iter().all(|v| nn(v).is_some())).map(|a| [nn(&a[0]).unwrap(), nn(&a[1]).unwrap()]);
        match off { None => { if let Some(ph) = prev_half { next_x += ph + GAP * u + w / 2.0; } off = Some([next_x, 0.0]); } Some(o) => next_x = o[0] }
        prev_half = Some(w / 2.0);
        let walls: Option<Value> = if sp["walls"] == true { Some(json!({})) } else if sp["walls"].is_object() { Some(sp["walls"].clone()) } else { None };
        let h = nn(&sp["height"]).or_else(|| walls.as_ref().and_then(|w| nn(&w["height"]))).unwrap_or_else(|| nn(&sp["gridHeight"]).map_or(16.0 * u, |g| g + 3.0 * u));
        let mut pos: Vec<(String, Value)> = vec![];
        for q in sp["positions"].as_array().cloned().unwrap_or_default() {
            if q["id"].is_null() || q["id"] == "" { continue; }
            let mut o = Map::new();
            o.insert("type".into(), json!("pipe"));
            if let Some(qo) = q.as_object() { for (k, v) in qo { o.insert(k.clone(), v.clone()); } }
            let k = s_of(&q["id"]);
            match pos.iter_mut().find(|(x, _)| *x == k) { Some(e) => e.1 = Value::Object(o), None => pos.push((k, Value::Object(o))) }
        }
        let areas = sp["areas"].as_array().cloned().unwrap_or_default().iter().filter(|a| !a["id"].is_null() && nn(&a["x"]).is_some() && nn(&a["z"]).is_some())
            .map(|a| (s_of(&a["id"]), if truthy(&a["name"]) { s_of(&a["name"]) } else { s_of(&a["id"]) }, [nn(&a["x"]).unwrap(), nn(&a["y"]).unwrap_or(TALENT * u), nn(&a["z"]).unwrap()])).collect();
        out.push(Sp { id: s_of(&sp["id"]), name: if truthy(&sp["name"]) { s_of(&sp["name"]) } else { s_of(&sp["id"]) }, src: sp.clone(), w, d, h, grid: nn(&sp["gridHeight"]), off: off.unwrap(), walls,
            cyc: if truthy(&sp["cyc"]) { Some(sp["cyc"].clone()) } else { None }, positions: js_key_order(pos), areas });
    }
    out
}

fn span(sp: &Sp, q: &Value, u: f64) -> [f64; 2] {
    let ax = if truthy(&q["axis"]) { s_of(&q["axis"]) } else { "x".into() };
    let half = if ax == "x" { sp.w / 2.0 } else { sp.d / 2.0 };
    [nn(&q["from"]).unwrap_or(-half + u), nn(&q["to"]).unwrap_or(half - u)]
}

/// Where a grid's pipes run, `from` to `to`: the size of the spacing counts, not its sign, and at most 500 pipes.
fn grid_lines(from: f64, to: f64, step: f64) -> Vec<f64> {
    let mut v = vec![];
    let mut at = from;
    while at <= to + 1e-6 && v.len() < 500 { v.push(at); at += step.abs(); }
    v
}

fn position_boxes(sp: &Sp, q: &Value, u: f64) -> Vec<Bx> {
    let t = if truthy(&q["type"]) { s_of(&q["type"]) } else { "pipe".into() };
    let ax = if truthy(&q["axis"]) { s_of(&q["axis"]) } else { "x".into() };
    let mut out: Vec<Bx> = vec![];
    let h = nn(&q["height"]).or(sp.grid).unwrap_or(14.0 * u);
    let vertical = t == "boom" || t == "stand";
    let x = nn(&q["x"]).unwrap_or(0.0);
    let z = nn(&q["z"]).unwrap_or(0.0);
    let run = |out: &mut Vec<Bx>, mat: &str, y: f64, thick: f64, tall: f64, side: Option<f64>| {
        let [lo, hi] = span(sp, q, u);
        let at = nn(&q["at"]).unwrap_or(0.0);
        let (len, mid) = ((hi - lo).abs(), (lo + hi) / 2.0);
        let mut b = if ax == "x" { bx(mat, [mid, y, at], [len, tall, thick]) } else { bx(mat, [at, y, mid], [thick, tall, len]) };
        b.side = side;
        out.push(b);
    };
    if t == "pipe" && ax == "y" {
        let lo = nn(&q["from"]).unwrap_or(0.0);
        let hi = nn(&q["to"]).or_else(|| nn(&q["height"])).or(sp.grid).unwrap_or(12.0 * u);
        out.push(bx("pipe", [x, (lo + hi) / 2.0, z], [0.15 * u, hi - lo, 0.15 * u]));
    } else if t == "pipe" { run(&mut out, "pipe", h, 0.15 * u, 0.15 * u, None); }
    else if t == "truss" {
        run(&mut out, "truss", h, 1.0 * u, 1.0 * u, None);
        if truthy(&q["legs"]) {
            for e in span(sp, q, u) {
                let at = nn(&q["at"]).unwrap_or(0.0);
                out.push(bx("truss", if ax == "x" { [e, h / 2.0, at] } else { [at, h / 2.0, e] }, [1.0 * u, h, 1.0 * u]));
            }
        }
    } else if t == "catwalk" {
        let wd = nn(&q["width"]).unwrap_or(3.0 * u);
        run(&mut out, "catwalk", h, wd, 0.25 * u, None);
        run(&mut out, "pipe", h + RAIL * u, 0.15 * u, 0.15 * u, Some(wd / 2.0));
    } else if vertical {
        let top = nn(&q["height"]).unwrap_or(10.0 * u);
        let base = nn(&q["base"]).unwrap_or(0.0);
        out.push(bx("pipe", [x, (base + top) / 2.0, z], [0.15 * u, top - base, 0.15 * u]));
        if base == 0.0 { out.push(bx("pipe", [x, 0.05 * u, z], if t == "stand" { [3.0 * u, 0.1 * u, 3.0 * u] } else { [1.5 * u, 0.1 * u, 1.5 * u] })); }
    } else if t == "grid" {
        let sx = nn(&q["spacing"][0]).filter(|v| *v != 0.0).unwrap_or(5.0 * u);
        let sz = nn(&q["spacing"][1]).filter(|v| *v != 0.0).unwrap_or(5.0 * u);
        let (x0, z0) = (nn(&q["from"][0]).unwrap_or(-sp.w / 2.0 + u), nn(&q["from"][1]).unwrap_or(-sp.d / 2.0 + u));
        let (x1, z1) = (nn(&q["to"][0]).unwrap_or(sp.w / 2.0 - u), nn(&q["to"][1]).unwrap_or(sp.d / 2.0 - u));
        for zz in grid_lines(z0, z1, sz) { out.push(bx("pipe", [(x0 + x1) / 2.0, h, zz], [x1 - x0, 0.15 * u, 0.15 * u])); }
        for xx in grid_lines(x0, x1, sx) { out.push(bx("pipe", [xx, h - 0.15 * u, (z0 + z1) / 2.0], [0.15 * u, 0.15 * u, z1 - z0])); }
    }
    for b in out.iter_mut() {
        if let Some(side) = b.side.take() {
            let k = if ax == "x" { 2 } else { 0 };
            let sgn = if b.c[k] == 0.0 { 1.0 } else { b.c[k].signum() };
            b.c[k] -= sgn * side;
        }
    }
    out
}

fn set_boxes(sp: &Sp, s: &Value, u: f64) -> Vec<Bx> {
    let t = if truthy(&s["type"]) { s_of(&s["type"]) } else { "box".into() };
    let rot = nn(&s["rot"]).filter(|r| *r != 0.0).map(|r| [0.0, r, 0.0]);
    if t == "column" {
        let w = nn(&s["w"]).unwrap_or(1.5 * u);
        let d = nn(&s["d"]).unwrap_or(w);
        let h = nn(&s["h"]).unwrap_or(sp.h);
        let y = nn(&s["y"]).unwrap_or(0.0);
        let mut b = bx(&if truthy(&s["mat"]) { s_of(&s["mat"]) } else { "column".into() }, [nn(&s["x"]).unwrap_or(0.0), y + h / 2.0, nn(&s["z"]).unwrap_or(0.0)], [w, h, d]);
        b.rot = rot;
        return vec![b];
    }
    let (w, d, h, y) = (nn(&s["w"]).unwrap_or(0.0), nn(&s["d"]).unwrap_or(0.0), nn(&s["h"]).unwrap_or(0.0), nn(&s["y"]).unwrap_or(0.0));
    let mat = if truthy(&s["mat"]) && mat_color(&s_of(&s["mat"])).is_some() { s_of(&s["mat"]) } else {
        match t.as_str() { "box" => "set".to_string(), "wall" => "flat".to_string(), "screen" => "screen".to_string(), "green" => "green".to_string(), o => o.to_string() }
    };
    let mut b = bx(&mat, [nn(&s["x"]).unwrap_or(0.0), y + h / 2.0, nn(&s["z"]).unwrap_or(0.0)], [w, h, d]);
    b.rot = rot;
    vec![b]
}

fn wall_boxes(sp: &Sp, u: f64) -> Vec<Bx> {
    let mut out = vec![];
    if let Some(walls) = &sp.walls {
        let th = nn(&walls["thickness"]).unwrap_or(0.5 * u);
        let h = nn(&walls["height"]).unwrap_or(sp.h);
        let sides: Vec<String> = match walls["sides"].as_array() { Some(a) if truthy(&walls["sides"]) => a.iter().map(s_of).collect(), _ => vec!["back".into(), "left".into(), "right".into()] };
        for side in sides {
            let b = match side.as_str() {
                "back" => ([0.0, h / 2.0, -sp.d / 2.0 - th / 2.0], [sp.w + 2.0 * th, h, th]),
                "front" => ([0.0, h / 2.0, sp.d / 2.0 + th / 2.0], [sp.w + 2.0 * th, h, th]),
                "left" => ([-sp.w / 2.0 - th / 2.0, h / 2.0, 0.0], [th, h, sp.d]),
                _ => ([sp.w / 2.0 + th / 2.0, h / 2.0, 0.0], [th, h, sp.d]),
            };
            let mut x = bx("wall", b.0, b.1);
            x.name = Some(format!("ROOM_wall_{}_{side}", sp.id));
            out.push(x);
        }
    }
    if let Some(cyc) = &sp.cyc {
        let side = if truthy(&cyc["side"]) { s_of(&cyc["side"]) } else { "back".into() };
        let along = side == "back" || side == "front";
        let len = nn(&cyc["width"]).unwrap_or((if along { sp.w } else { sp.d }) - 2.0 * u);
        let h = nn(&cyc["height"]).unwrap_or(sp.h.min(14.0 * u));
        let at = nn(&cyc["at"]).unwrap_or(0.0);
        let cove = nn(&cyc["cove"]).unwrap_or(0.0);
        let th = 0.4 * u;
        let inset = 0.5 * u + cove;
        let sgn = if side == "back" || side == "left" { -1.0 } else { 1.0 };
        let edge = (if along { sp.d } else { sp.w }) / 2.0 - inset;
        let pos = |n: f64, y: f64| if along { [at, y, sgn * n] } else { [sgn * n, y, at] };
        let size = |a: f64, b: f64| if along { [len, a, b] } else { [b, a, len] };
        let mut c = bx("cyc", pos(edge + inset - 0.5 * u + th / 2.0, cove + (h - cove) / 2.0), size(h - cove, th));
        c.name = Some(format!("ROOM_cyc_{}", sp.id));
        out.push(c);
        if cove > 0.0 {
            let k = cove * std::f64::consts::SQRT_2;
            let ang = 45.0 * if along { -sgn } else { sgn };
            let mut c = bx("cyc", pos(edge + cove / 2.0, cove / 2.0), size(th, k));
            c.name = Some(format!("ROOM_cyc_{}_cove", sp.id));
            c.rot = Some(if along { [ang, 0.0, 0.0] } else { [0.0, 0.0, ang] });
            out.push(c);
        }
    }
    out
}

fn default_aim(sp: &Sp, q: Option<&Value>, pos: [f64; 3], u: f64) -> [f64; 3] {
    if !sp.areas.is_empty() {
        let mut best = sp.areas[0].2;
        for a in &sp.areas[1..] { if (a.2[0] - pos[0]).hypot(a.2[2] - pos[2]) < (best[0] - pos[0]).hypot(best[2] - pos[2]) { best = a.2; } }
        return best;
    }
    let tt = (TALENT * u).min(pos[1] - u);
    let t = q.map_or("pipe".to_string(), |q| if truthy(&q["type"]) { s_of(&q["type"]) } else { "pipe".into() });
    let ax = q.map_or("x".to_string(), |q| if truthy(&q["axis"]) { s_of(&q["axis"]) } else { "x".into() });
    if t == "boom" || t == "stand" || (t == "pipe" && ax == "y") { return [0.0, tt, 0.0]; }
    if t == "pipe" || t == "truss" || t == "catwalk" {
        if ax == "x" { return if pos[2].abs() < 2.0 * u { [pos[0], 0.0, pos[2] + 0.01] } else { [pos[0], tt, 0.0] }; }
        return if pos[0].abs() < 2.0 * u { [pos[0] + 0.01, 0.0, pos[2]] } else { [0.0, tt, pos[2]] };
    }
    [pos[0], 0.0, pos[2] + 0.01]
}

struct Placed { pos: [f64; 3], target: [f64; 3], note: Option<String> }
fn place_fixture(sp: &Sp, f: &Value, u: f64) -> Result<Placed, String> {
    let has_pos = present(&f["position"]);
    let q = if has_pos { sp.positions.iter().find(|(k, _)| *k == s_of(&f["position"])).map(|(_, v)| v) } else { None };
    if has_pos && q.is_none() { return Err(format!("position {} not in space {}", s_of(&f["position"]), sp.id)); }
    let p: [Option<f64>; 3] = match f["pos"].as_array() { Some(a) => [a.get(0).and_then(nn), a.get(1).and_then(nn), a.get(2).and_then(nn)], None => [None, None, None] };
    let at = nn(&f["at"]);
    let kind = f["kind"].as_str().filter(|k| KINDS.contains(k)).unwrap_or("spot");
    let qt = q.map(|q| if truthy(&q["type"]) { s_of(&q["type"]) } else { "pipe".into() });
    let drop = (if qt.as_deref() == Some("truss") { HANG_TRUSS } else if kind == "panel" { HANG_PANEL } else { HANG }) * u;
    let (mut x, mut y, mut z) = (p[0], p[1], p[2]);
    let mut note: Option<String> = None;
    if let Some(q) = q {
        let t = qt.clone().unwrap();
        let ax = if truthy(&q["axis"]) { s_of(&q["axis"]) } else { "x".into() };
        let h = nn(&q["height"]).or(sp.grid).unwrap_or(14.0 * u);
        let vertical = t == "boom" || t == "stand";
        if (t == "pipe" && ax == "y") || vertical {
            x = x.or(nn(&q["x"])); z = z.or(nn(&q["z"]));
            let (lo, hi) = if vertical { (nn(&q["base"]).unwrap_or(0.0), nn(&q["height"]).unwrap_or(10.0 * u)) }
                else { (nn(&q["from"]).unwrap_or(0.0), nn(&q["to"]).or_else(|| nn(&q["height"])).or(sp.grid).unwrap_or(12.0 * u)) };
            y = y.or(at).or(Some(hi));
            let yy = y.unwrap();
            if yy < lo - 0.01 || yy > hi + 0.01 { note = Some(format!("at {} is off the {t} ({} to {})", js_n(r2(yy)), js_n(r2(lo)), js_n(r2(hi)))); }
        } else if t == "grid" { y = y.or(Some(h - drop)); }
        else if t == "floor" { y = y.or(Some(nn(&q["height"]).unwrap_or(1.0 * u))); }
        else {
            let [lo, hi] = span(sp, q, u);
            let along = at;
            let qat = nn(&q["at"]);
            let line = if t == "catwalk" { qat.map(|a| a - (if a == 0.0 { 1.0 } else { a.signum() }) * nn(&q["width"]).unwrap_or(3.0 * u) / 2.0) } else { qat };
            if ax == "x" { x = x.or(Some(along.unwrap_or(0.0))); z = z.or(line); } else { z = z.or(Some(along.unwrap_or(0.0))); x = x.or(line); }
            y = y.or(Some(if t == "catwalk" { h + RAIL * u } else { h - drop }));
            if let (Some(xv), Some(zv)) = (x, z) {
                let a = if ax == "x" { xv } else { zv };
                if a < lo.min(hi) - 0.01 || a > lo.max(hi) + 0.01 { note = Some(format!("at {} is off the {t} ({} to {})", js_n(r2(a)), js_n(r2(lo)), js_n(r2(hi)))); }
            }
        }
    } else if y.is_none() { if let Some(g) = sp.grid { y = Some(g - drop); } }
    let (Some(x), Some(y), Some(z)) = (x, y, z) else {
        return Err(match q {
            Some(q) => format!("no {} on {} {}", if x.is_none() { "x" } else if y.is_none() { "y" } else { "z" }, if truthy(&q["type"]) { s_of(&q["type"]) } else { "pipe".into() }, s_of(&q["id"])),
            None => "no position and no pos [x, y, z]".into(),
        });
    };
    let pos = [x, y, z];
    let target = if !f["aim"]["area"].is_null() {
        match sp.areas.iter().find(|a| a.0 == s_of(&f["aim"]["area"])) { Some(a) => a.2, None => return Err(format!("aim area {} not in space {}", s_of(&f["aim"]["area"]), sp.id)) }
    } else if let Some(a) = f["aim"].as_array().filter(|a| a.iter().all(|v| nn(v).is_some())) {
        [nn(a.get(0).unwrap_or(&Value::Null)).unwrap_or(0.0), nn(a.get(1).unwrap_or(&Value::Null)).unwrap_or(0.0), nn(a.get(2).unwrap_or(&Value::Null)).unwrap_or(0.0)]
    } else { default_aim(sp, q, pos, u) };
    Ok(Placed { pos, target, note })
}
fn js_n(v: f64) -> String { crate::util::num(v).to_string() }

/// Fixtures from a QLX show (a patch import or a hand-made show): each with a map position (percent of the space) lands
/// on its space's nearest horizontal run within 3 units, else at grid height. Returns (fixtures, skipped ids).
pub fn fixtures_from_show(show: &Value, spec: &Value) -> (Vec<Value>, Vec<String>) {
    let (mut out, mut skipped) = (vec![], vec![]);
    let spaces = spec["spaces"].as_array().cloned().unwrap_or_default();
    let only = if spaces.len() == 1 { Some(spaces[0].clone()) } else { None };
    for (id, f) in show["fixtures"].as_object().cloned().unwrap_or_default() {
        let sp = spaces.iter().find(|s| s_of(&s["id"]) == s_of(&f["space"])).cloned().or_else(|| only.clone());
        let (Some(sp), true) = (sp, truthy(&f["map"]) && nn(&f["map"]["x"]).is_some() && nn(&f["map"]["y"]).is_some()) else { skipped.push(id); continue };
        let x = (nn(&f["map"]["x"]).unwrap() / 100.0 - 0.5) * nn(&sp["width"]).unwrap_or(0.0);
        let z = (nn(&f["map"]["y"]).unwrap() / 100.0 - 0.5) * nn(&sp["depth"]).unwrap_or(0.0);
        let prof = &show["profiles"][s_of(&f["profile"])];
        let kind = kind_of(&if truthy(&prof["kind"]) { s_of(&prof["kind"]) } else { format!("{} {}", s_of(&f["profile"]), if truthy(&prof["name"]) { s_of(&prof["name"]) } else { String::new() }) });
        let mut best: Option<Value> = None;
        let mut d = 3.0 * if spec["units"] == "m" { 0.3048 } else { 1.0 };
        let mut qs: Vec<Value> = sp["positions"].as_array().cloned().unwrap_or_default();
        for p in sp["pipes"].as_array().cloned().unwrap_or_default() { let mut o = Map::new(); o.insert("type".into(), json!("pipe")); if let Some(po) = p.as_object() { for (k, v) in po { o.insert(k.clone(), v.clone()); } } qs.push(Value::Object(o)); }
        for q in qs {
            let t = if truthy(&q["type"]) { s_of(&q["type"]) } else { "pipe".into() };
            let ax = if truthy(&q["axis"]) { s_of(&q["axis"]) } else { "x".into() };
            if !["pipe", "truss", "catwalk"].contains(&t.as_str()) || ax == "y" || nn(&q["at"]).is_none() { continue; }
            let e = ((if ax == "x" { z } else { x }) - nn(&q["at"]).unwrap()).abs();
            if e <= d { d = e; best = Some(q); }
        }
        let tname = if truthy(&prof["name"]) { s_of(&prof["name"]) } else { s_of(&f["profile"]) };
        let label = if truthy(&f["label"]) { f["label"].clone() } else { json!(id) };
        out.push(match best {
            Some(b) => { let ax = if truthy(&b["axis"]) { s_of(&b["axis"]) } else { "x".into() };
                json!({ "id": id, "space": sp["id"], "position": b["id"], "at": crate::util::num(r2(if ax == "x" { x } else { z })), "kind": kind, "type": tname, "label": label, "fromShow": true }) }
            None => json!({ "id": id, "space": sp["id"], "pos": [crate::util::num(r2(x)), null, crate::util::num(r2(z))], "kind": kind, "type": tname, "label": label, "fromShow": true }),
        });
    }
    (out, skipped)
}

pub struct Built { pub rig: Value, pub boxes: Vec<Value>, pub notes: Vec<String> }

/// Room spec -> rig (a viewer pack's rig.json) and boxes.
pub fn build_room(doc: &Value, extra: &[Value]) -> Result<Built, Vec<String>> {
    let spec = room_spec(doc).ok_or_else(|| room_problems(doc))?;
    let problems = room_problems(&spec);
    if !problems.is_empty() { return Err(problems); }
    let mut notes: Vec<String> = vec![];
    let units = if spec["units"] == "m" { "m" } else { "ft" };
    let u = if units == "m" { 0.3048 } else { 1.0 };
    let spaces = layout(&spec, u);
    let mut boxes: Vec<(String, Bx)> = vec![];
    let add = |boxes: &mut Vec<(String, Bx)>, sp: &Sp, b: Bx, name: String| {
        let mut b = b;
        b.c = [r2(b.c[0] + sp.off[0]), r2(b.c[1]), r2(b.c[2] + sp.off[1])];
        b.s = [r2(b.s[0]), r2(b.s[1]), r2(b.s[2])];
        let n = b.name.clone().unwrap_or(name);
        boxes.push((n, b));
    };
    for sp in &spaces {
        add(&mut boxes, sp, bx("floor", [0.0, -0.05 * u, 0.0], [sp.w, 0.1 * u, sp.d]), format!("ROOM_floor_{}", sp.id));
        for b in wall_boxes(sp, u) { add(&mut boxes, sp, b, String::new()); }
        for (_, q) in &sp.positions {
            let list = position_boxes(sp, q, u);
            let n = list.len();
            for (i, b) in list.into_iter().enumerate() { add(&mut boxes, sp, b, format!("POS_{}_{}{}", sp.id, s_of(&q["id"]), if n > 1 { format!("_{}", i + 1) } else { String::new() })); }
        }
        for (i, s) in sp.src["set"].as_array().cloned().unwrap_or_default().iter().enumerate() {
            let sl = slug(&if s["name"].is_null() { String::new() } else { s_of(&s["name"]) });
            for b in set_boxes(sp, s, u) { add(&mut boxes, sp, b, format!("SET_{}_{}_{}", if truthy(&s["type"]) { s_of(&s["type"]) } else { "box".into() }, sp.id, if sl.is_empty() { (i + 1).to_string() } else { sl.clone() })); }
        }
    }
    let mut fixtures: Vec<(String, Value)> = vec![];
    let spec_fx = spec["fixtures"].as_array().cloned().unwrap_or_default();
    let mut list = spec_fx.clone();
    for f in extra { if !spec_fx.iter().any(|g| s_of(&g["id"]) == s_of(&f["id"])) { list.push(f.clone()); } }
    let only = if spaces.len() == 1 { Some(&spaces[0]) } else { None };
    for f in &list {
        let sp = spaces.iter().find(|s| s.id == s_of(&f["space"])).or(if f["space"].is_null() { only } else { None });
        let Some(sp) = sp else { notes.push(format!("fixture {}: space {} not in the room; not placed", s_of(&f["id"]), if f["space"].is_null() { "(none)".into() } else { s_of(&f["space"]) })); continue };
        let kind = if f["kind"].as_str().map_or(false, |k| KINDS.contains(&k)) { s_of(&f["kind"]) } else { kind_of(&s_of(&f["type"])) };
        let mut ff = f.clone();
        ff["kind"] = json!(kind);
        let r = match place_fixture(sp, &ff, u) { Ok(r) => r, Err(p) => { notes.push(format!("fixture {}: {p}; not placed", s_of(&f["id"]))); continue } };
        if let Some(n) = &r.note { notes.push(format!("fixture {}: {n}", s_of(&f["id"]))); }
        let at = |p: [f64; 3]| json!([crate::util::num(r2(p[0] + sp.off[0])), crate::util::num(r2(p[1])), crate::util::num(r2(p[2] + sp.off[1]))]);
        let mut o = Map::new();
        o.insert("pos".into(), at(r.pos));
        o.insert("target".into(), at(r.target));
        o.insert("kind".into(), json!(kind));
        if truthy(&f["type"]) { o.insert("type".into(), f["type"].clone()); }
        if truthy(&f["label"]) { o.insert("label".into(), f["label"].clone()); }
        o.insert("space".into(), json!(sp.id));
        if present(&f["position"]) { o.insert("position".into(), json!(s_of(&f["position"]))); }
        let k = s_of(&f["id"]);
        match fixtures.iter_mut().find(|(x, _)| *x == k) { Some(e) => e.1 = Value::Object(o), None => fixtures.push((k, Value::Object(o))) }
    }
    let s0 = &spaces[0];
    let front = s0.walls.as_ref().map_or(false, |w| match w["sides"].as_array() { Some(a) if truthy(&w["sides"]) => a.iter().any(|s| s == "front"), _ => false });
    let camera = if vec3(&spec["camera"]["pos"]) && vec3(&spec["camera"]["target"]) { spec["camera"].clone() }
        else if front { json!({ "pos": [r2(s0.off[0]), r2((s0.h * 0.6).min((9.0 * u).max(s0.d * 0.2))), r2(s0.off[1] + s0.d / 2.0 - 2.0 * u)], "target": [r2(s0.off[0]), r2(4.0 * u), r2(s0.off[1] - s0.d / 4.0)] }) }
        else { json!({ "pos": [r2(s0.off[0]), r2((9.0 * u).max(s0.d * 0.2)), r2(s0.off[1] + s0.d / 2.0 + (16.0 * u).max(s0.d * 0.35))], "target": [r2(s0.off[0]), r2(4.0 * u), r2(s0.off[1] - 4.0 * u)] }) };
    let mut sp_map = Map::new();
    for sp in &spaces {
        sp_map.insert(sp.id.clone(), json!({ "name": sp.name, "width": sp.w, "depth": sp.d, "height": sp.h, "gridHeight": sp.grid, "offset": sp.off,
            "positions": sp.positions.iter().map(|(_, q)| { let mut o = json!({ "id": s_of(&q["id"]), "type": if truthy(&q["type"]) { q["type"].clone() } else { json!("pipe") } }); if truthy(&q["axis"]) { o["axis"] = q["axis"].clone(); } o }).collect::<Vec<_>>(),
            "areas": sp.areas.iter().map(|a| json!({ "id": a.0, "name": a.1, "pos": [r2(a.2[0] + sp.off[0]), r2(a.2[1]), r2(a.2[2] + sp.off[1])] })).collect::<Vec<_>>() }));
    }
    let rig = json!({
        "qlxViewerPack": 1, "name": if truthy(&spec["name"]) { spec["name"].clone() } else { json!(s0.name) }, "units": units, "camera": camera,
        "layers": { "WALLS": ["ROOM_wall", "ROOM_cyc"], "GRID": ["POS_"] },
        "xray": ["ROOM_wall", "ROOM_cyc", "POS_", "SET_flat", "SET_wall", "SET_screen", "SET_column", "SET_green"],
        "spaces": Value::Object(sp_map), "fixtures": Value::Object(fixtures.into_iter().collect()),
    });
    let boxes = boxes.into_iter().map(|(n, b)| { let mut o = json!({ "name": n, "mat": b.mat, "c": b.c, "s": b.s }); if let Some(r) = b.rot { if r.iter().any(|v| *v != 0.0) { o["rot"] = json!(r); } } o }).collect();
    Ok(Built { rig: js_normalize(rig), boxes, notes })
}

// ---------------------------------------------------------------- GLB
fn quat_from_euler(deg: [f64; 3]) -> [f64; 4] {
    let [x, y, z] = deg.map(|d| d * std::f64::consts::PI / 360.0);
    let (cx, cy, cz, sx, sy, sz) = (x.cos(), y.cos(), z.cos(), x.sin(), y.sin(), z.sin());
    [sx * cy * cz + cx * sy * sz, cx * sy * cz - sx * cy * sz, cx * cy * sz + sx * sy * cz, cx * cy * cz - sx * sy * sz].map(|v| js_round(v * 1e6) / 1e6)
}

/// Named boxes as a binary glTF: one unit cube per material, one node per box (translation, rotation, scale).
pub fn boxes_to_glb(boxes: &[Value]) -> Vec<u8> {
    let mut mat_names: Vec<String> = vec![];
    for b in boxes {
        let m = b["mat"].as_str().unwrap_or("set");
        let m = if mat_color(m).is_some() { m } else { "set" };
        if !mat_names.iter().any(|x| x == m) { mat_names.push(m.to_string()); }
    }
    let (mut pos, mut nrm, mut idx): (Vec<f32>, Vec<f32>, Vec<u16>) = (vec![], vec![], vec![]);
    for n in [[0.0f64, 1.0, 0.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
        let (a, b) = if n[0] != 0.0 { ([0.0, n[0], 0.0], [0.0, 0.0, 1.0]) } else if n[1] != 0.0 { ([0.0, 0.0, n[1]], [1.0, 0.0, 0.0]) } else { ([n[2], 0.0, 0.0], [0.0, 1.0, 0.0]) };
        let base = (pos.len() / 3) as u16;
        for (sa, sb) in [(-1.0f64, -1.0f64), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            for k in 0..3 { pos.push(((n[k] + sa * a[k] + sb * b[k]) / 2.0) as f32); }
            nrm.extend(n.iter().map(|v| *v as f32));
        }
        idx.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let bytes_f = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let (p, nb) = (bytes_f(&pos), bytes_f(&nrm));
    let ib: Vec<u8> = idx.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut nodes = vec![];
    let mut scene_nodes = vec![];
    for (i, b) in boxes.iter().enumerate() {
        let m = b["mat"].as_str().unwrap_or("set");
        let m = if mat_color(m).is_some() { m } else { "set" };
        let s: Vec<Value> = b["s"].as_array().unwrap().iter().map(|v| json!(v.as_f64().unwrap_or(0.0).abs().max(1e-4))).collect();
        let mut node = json!({ "name": b["name"], "mesh": mat_names.iter().position(|x| x == m).unwrap(), "translation": b["c"], "scale": s });
        if let Some(r) = b["rot"].as_array() { let r: Vec<f64> = r.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect(); node["rotation"] = json!(quat_from_euler([r[0], r[1], r[2]])); }
        scene_nodes.push(json!(i));
        nodes.push(node);
    }
    let materials: Vec<Value> = mat_names.iter().map(|m| { let c = mat_color(m).unwrap(); json!({ "name": m, "pbrMetallicRoughness": { "baseColorFactor": [c[0], c[1], c[2], 1], "metallicFactor": 0, "roughnessFactor": 0.85 } }) }).collect();
    let meshes: Vec<Value> = mat_names.iter().enumerate().map(|(i, m)| json!({ "name": format!("cube_{m}"), "primitives": [{ "attributes": { "POSITION": 0, "NORMAL": 1 }, "indices": 2, "material": i }] })).collect();
    let bin_len = p.len() + nb.len() + ib.len();
    let gltf = js_normalize(json!({
        "asset": { "version": "2.0", "generator": "QLX room-pack" }, "scene": 0, "scenes": [{ "nodes": scene_nodes }], "nodes": nodes, "meshes": meshes,
        "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 24, "type": "VEC3", "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5] },
            { "bufferView": 1, "componentType": 5126, "count": 24, "type": "VEC3" }, { "bufferView": 2, "componentType": 5123, "count": 36, "type": "SCALAR" }],
        "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": p.len(), "target": 34962 }, { "buffer": 0, "byteOffset": p.len(), "byteLength": nb.len(), "target": 34962 },
            { "buffer": 0, "byteOffset": p.len() + nb.len(), "byteLength": ib.len(), "target": 34963 }],
        "buffers": [{ "byteLength": bin_len }], "materials": materials,
    }));
    let mut bin = p; bin.extend(nb); bin.extend(ib);
    pack_glb(&gltf, &bin)
}

fn pack_glb(gltf: &Value, bin: &[u8]) -> Vec<u8> {
    let pad = |mut b: Vec<u8>, c: u8| { while b.len() % 4 != 0 { b.push(c); } b };
    let j = pad(gltf.to_string().into_bytes(), 0x20);
    let b = pad(bin.to_vec(), 0);
    let head = |v: &[u32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let mut parts: Vec<u8> = head(&[j.len() as u32, 0x4e4f534a]);
    parts.extend(&j);
    parts.extend(head(&[b.len() as u32, 0x004e4942]));
    parts.extend(&b);
    let mut out = head(&[0x46546c67, 2, 12 + parts.len() as u32]);
    out.extend(parts);
    out
}

pub struct Pack { pub rig: Value, pub boxes: Vec<Value>, pub glb: Vec<u8>, pub notes: Vec<String>, pub problems: Vec<String> }

/// A pack from a room spec; show fixtures with plan positions are placed too.
pub fn room_pack(doc: &Value, show: Option<&Value>) -> Result<Pack, Vec<String>> {
    let spec = room_spec(doc).ok_or_else(|| room_problems(doc))?;
    let problems = room_problems(doc);
    if !problems.is_empty() { return Err(problems); }
    let (extra, skipped) = match show { Some(s) => fixtures_from_show(s, &spec), None => (vec![], vec![]) };
    let mut b = build_room(&spec, &extra)?;
    if !skipped.is_empty() {
        b.notes.push(format!("{} show fixtures with no map position or space: not placed ({}{})", skipped.len(), skipped.iter().take(12).cloned().collect::<Vec<_>>().join(", "), if skipped.len() > 12 { ", ..." } else { "" }));
    }
    let glb = boxes_to_glb(&b.boxes);
    let problems = super::viewer::rig_problems(&b.rig);
    Ok(Pack { rig: b.rig, boxes: b.boxes, glb, notes: b.notes, problems })
}

// ---------------------------------------------------------------- Eos ASCII: Augment3d positions -> a room
struct Chan { id: String, label: String, ty: String, pos: Option<Vec<f64>>, orient: Option<Vec<f64>>, beam: Option<f64> }
pub struct Eos { pub title: String, channels: Vec<Chan> }

fn numv(s: &str) -> f64 { to_num(&Value::String(s.to_string())) }

/// The title and the `$Patch` channels (label, personality, Augment3d position, orientation, beam angle).
pub fn read_eos(text: &str) -> Eos {
    let mut title = String::new();
    let mut channels: Vec<Chan> = vec![];
    let mut rec: Option<(String, String)> = None;
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if raw.trim().is_empty() || raw.trim_start().starts_with('!') { continue; }
        let top = !raw.starts_with(|c: char| c.is_whitespace());
        let line = raw.trim();
        let words: Vec<&str> = line.split_whitespace().collect();
        let key = words[0];
        if top && !key.starts_with("$$") {
            let id = words.get(1).copied().unwrap_or("").to_string();
            rec = Some((key.to_string(), id.clone()));
            if key == "$Patch" {
                let c = Chan { id: id.clone(), label: String::new(), ty: String::new(), pos: None, orient: None, beam: None };
                match channels.iter_mut().find(|x| x.id == id) { Some(e) => *e = c, None => channels.push(c) }
            }
            continue;
        }
        if top && key == "$$Title" { title = line.get(8..).unwrap_or("").trim().to_string(); continue; }
        let Some((rt, rid)) = &rec else { continue };
        if rt == "$Patch" {
            let Some(ch) = channels.iter_mut().find(|x| x.id == *rid) else { continue };
            let nums = |w: &[&str]| -> Vec<f64> { w.iter().skip(1).take(3).map(|x| numv(x)).collect() };
            if key == "Text" { ch.label = line.get(4..).unwrap_or("").trim().to_string(); }
            else if key == "$$Pers" { ch.ty = words[1..].join(" "); }
            else if key == "$$Position" { ch.pos = Some(nums(&words)); }
            else if key == "$$Orientation" { ch.orient = Some(nums(&words)); }
            else if key == "$$Data" && words.get(1) == Some(&"BeamAngle") { ch.beam = Some(words.get(2).map_or(f64::NAN, |x| numv(x))); }
        }
    }
    Eos { title, channels: js_key_order(channels.into_iter().map(|c| (c.id.clone(), c)).collect()).into_iter().map(|(_, c)| c).collect() }
}

type M3 = [[f64; 3]; 3];
fn rot_m(ax: char, deg: f64) -> M3 {
    let a = deg * std::f64::consts::PI / 180.0;
    let (c, s) = (a.cos(), a.sin());
    match ax { 'x' => [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]], 'y' => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]], _ => [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]] }
}
fn mul3(a: &M3, b: &M3) -> M3 { let mut o = [[0.0; 3]; 3]; for i in 0..3 { for j in 0..3 { o[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j]; } } o }
fn beam_dir(r: [f64; 3]) -> [f64; 3] {
    let m = mul3(&mul3(&rot_m('z', r[2]), &rot_m('y', r[1])), &rot_m('x', r[0]));
    let v = [0.0, 0.0, -1.0];
    [m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2], m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2], m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2]]
}

struct Fx { id: String, label: String, ty: String, pos: [f64; 3], dir: [f64; 3], beam: Option<f64>, aim: [f64; 3], position: Option<String>, at: f64, area: Option<String> }

pub struct RoomFromEos { pub spec: Value, pub notes: Vec<String> }

/// A room spec from the Augment3d positions. Fixtures that share a spot in plan become a vertical pipe; fixtures at one
/// height on a line become a pipe along it; the rest keep their own position. Each fixture aims where its focus meets
/// talent height; fixtures whose focus names match and land close together share a mark.
pub fn room_from_eos(eos: &Eos, space_id: &str, name: Option<&str>) -> RoomFromEos {
    let u = 1.0f64;
    let (t_h, margin, tol) = (5.2 * u, 6.0 * u, 0.25 * u);
    let k = M_TO_FT;
    let mut fx: Vec<Fx> = vec![];
    let mut missing: Vec<String> = vec![];
    for ch in &eos.channels {
        let Some(p) = ch.pos.as_ref().filter(|p| p.len() == 3 && p.iter().all(|v| v.is_finite())) else { missing.push(ch.id.clone()); continue };
        let d = match ch.orient.as_ref().filter(|o| o.len() == 3) { Some(o) => beam_dir([o[0], o[1], o[2]]), None => [0.0, 0.0, -1.0] };
        fx.push(Fx { id: ch.id.clone(), label: ch.label.clone(), ty: ch.ty.clone(), pos: [p[0] * k, p[2] * k, -p[1] * k], dir: [d[0], d[2], -d[1]], beam: ch.beam, aim: [0.0; 3], position: None, at: 0.0, area: None });
    }
    let mut notes: Vec<String> = vec![];
    for f in fx.iter_mut() {
        let (px, py, pz) = (f.pos[0], f.pos[1], f.pos[2]);
        let (dx, dy, dz) = (f.dir[0], f.dir[1], f.dir[2]);
        f.aim = if dy < -0.05 && py > t_h { let t = (t_h - py) / dy; [px + dx * t, t_h, pz + dz * t] } else { [px + dx * 20.0 * u, py + dy * 20.0 * u, pz + dz * 20.0 * u] };
    }
    let xs: Vec<f64> = fx.iter().flat_map(|f| [f.pos[0], f.aim[0]]).collect();
    let zs: Vec<f64> = fx.iter().flat_map(|f| [f.pos[2], f.aim[2]]).collect();
    let ext = |v: &Vec<f64>| -> (f64, f64) { (v.iter().cloned().fold(f64::INFINITY, f64::min), v.iter().cloned().fold(f64::NEG_INFINITY, f64::max)) };
    let (cx, cz) = if xs.is_empty() { (0.0, 0.0) } else { let (a, b) = ext(&xs); let (c, d) = ext(&zs); ((a + b) / 2.0, (c + d) / 2.0) };
    let w = if xs.is_empty() { 40.0 * u } else { let (a, b) = ext(&xs); b - a + 2.0 * margin };
    let d = if zs.is_empty() { 30.0 * u } else { let (a, b) = ext(&zs); b - a + 2.0 * margin };
    let h = fx.iter().map(|f| f.pos[1]).fold(10.0 * u, f64::max) + 3.0 * u;
    for f in fx.iter_mut() { f.pos = [r2(f.pos[0] - cx), r2(f.pos[1]), r2(f.pos[2] - cz)]; f.aim = [r2(f.aim[0] - cx), r2(f.aim[1]), r2(f.aim[2] - cz)]; }
    let mut positions: Vec<Value> = vec![];
    let mut used: Vec<bool> = vec![false; fx.len()];
    let near = |a: f64, b: f64| (a - b).abs() <= tol;
    let mut vert: Vec<Vec<usize>> = vec![];
    for i in 0..fx.len() {
        if used[i] { continue; }
        let g: Vec<usize> = (0..fx.len()).filter(|&o| !used[o] && near(fx[o].pos[0], fx[i].pos[0]) && near(fx[o].pos[2], fx[i].pos[2])).collect();
        if g.len() < 2 { continue; }
        for &o in &g { used[o] = true; }
        vert.push(g);
    }
    for s in ["L", "R"] {
        let mut gs: Vec<&Vec<usize>> = vert.iter().filter(|g| (if fx[g[0]].pos[0] < 0.0 { "L" } else { "R" }) == s).collect();
        gs.sort_by(|a, b| fx[b[0]].pos[2].partial_cmp(&fx[a[0]].pos[2]).unwrap_or(std::cmp::Ordering::Equal));
        for (i, g) in gs.iter().enumerate() {
            let id = format!("{s}{}", i + 1);
            let ys: Vec<f64> = g.iter().map(|&o| fx[o].pos[1]).collect();
            let (lo, hi) = (ys.iter().cloned().fold(f64::INFINITY, f64::min), ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
            positions.push(json!({ "id": id, "type": "pipe", "axis": "y", "x": crate::util::num(fx[g[0]].pos[0]), "z": crate::util::num(fx[g[0]].pos[2]), "from": crate::util::num(r2(lo - 1.5 * u)), "to": crate::util::num(r2(hi + 1.5 * u)) }));
            for &o in g.iter() { fx[o].position = Some(id.clone()); fx[o].at = fx[o].pos[1]; }
        }
    }
    for ax in ['x', 'z'] {
        let kk = if ax == 'x' { 2 } else { 0 };
        for i in 0..fx.len() {
            if used[i] { continue; }
            let g: Vec<usize> = (0..fx.len()).filter(|&o| !used[o] && near(fx[o].pos[1], fx[i].pos[1]) && near(fx[o].pos[kk], fx[i].pos[kk])).collect();
            if g.len() < 3 { continue; }
            for &o in &g { used[o] = true; }
            let ai = if ax == 'x' { 0 } else { 2 };
            let along: Vec<f64> = g.iter().map(|&o| fx[o].pos[ai]).collect();
            let id = format!("P{}", positions.iter().filter(|q| q["axis"] != "y").count() + 1);
            let (lo, hi) = (along.iter().cloned().fold(f64::INFINITY, f64::min), along.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
            positions.push(json!({ "id": id, "type": "pipe", "axis": ax.to_string(), "at": crate::util::num(fx[g[0]].pos[kk]), "height": crate::util::num(r2(fx[g[0]].pos[1] + 1.0 * u)), "from": crate::util::num(r2(lo - 1.5 * u)), "to": crate::util::num(r2(hi + 1.5 * u)) }));
            for &o in &g { fx[o].position = Some(id.clone()); fx[o].at = fx[o].pos[ai]; }
        }
    }
    // Marks: one per focus name, split where the same name lands far apart.
    let mut areas: Vec<Value> = vec![];
    let mut by_name: Vec<(String, Vec<usize>)> = vec![];
    for (i, f) in fx.iter().enumerate() {
        if !f.label.is_empty() && f.aim[1] == r2(t_h) {
            match by_name.iter_mut().find(|(n, _)| *n == f.label) { Some(e) => e.1.push(i), None => by_name.push((f.label.clone(), vec![i])) }
        }
    }
    let mslug = |s: &str| -> String { let mut o = String::new(); let mut gap = false; for c in s.to_lowercase().chars() { if c.is_ascii_lowercase() || c.is_ascii_digit() { if gap && !o.is_empty() { o.push('-'); } gap = false; o.push(c); } else { gap = true; } } if o.is_empty() { "mark".into() } else { o } };
    for (label, list) in &by_name {
        struct G { n: f64, x: f64, z: f64, f: Vec<usize> }
        let mut groups: Vec<G> = vec![];
        for &i in list {
            let f = &fx[i];
            match groups.iter_mut().find(|g| (g.x / g.n - f.aim[0]).hypot(g.z / g.n - f.aim[2]) <= 6.0 * u) {
                Some(g) => { g.n += 1.0; g.x += f.aim[0]; g.z += f.aim[2]; g.f.push(i); }
                None => groups.push(G { n: 1.0, x: f.aim[0], z: f.aim[2], f: vec![i] }),
            }
        }
        let many = groups.len() > 1;
        for (i, g) in groups.iter().enumerate() {
            let mut id = format!("{}{}", mslug(label), if many { format!("-{}", i + 1) } else { String::new() });
            let mut n = 2;
            while areas.iter().any(|a| a["id"] == id.as_str()) { id = format!("{}-{n}", mslug(label)); n += 1; }
            areas.push(json!({ "id": id, "name": label, "x": crate::util::num(r2(g.x / g.n)), "y": crate::util::num(r2(t_h)), "z": crate::util::num(r2(g.z / g.n)) }));
            for &fi in &g.f { fx[fi].area = Some(id.clone()); }
        }
    }
    let still: Vec<&String> = missing.iter().collect();
    if !still.is_empty() {
        notes.insert(0, format!("{} channels with no Augment3d position: not placed ({}{})", still.len(), still.iter().take(16).map(|s| s.as_str()).collect::<Vec<_>>().join(", "), if still.len() > 16 { ", ..." } else { "" }));
    }
    let mut order: Vec<usize> = (0..fx.len()).collect();
    order.sort_by(|&a, &b| {
        let diff = to_num(&Value::String(fx[a].id.clone())) - to_num(&Value::String(fx[b].id.clone()));
        if diff.is_nan() || diff == 0.0 { super::program::locale_cmp(&fx[a].id, &fx[b].id) } else if diff < 0.0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater }
    });
    let fixtures: Vec<Value> = order.into_iter().map(|i| {
        let f = &fx[i];
        let mut o = Map::new();
        o.insert("id".into(), json!(f.id));
        o.insert("space".into(), json!(space_id));
        match &f.position { Some(p) => { o.insert("position".into(), json!(p)); o.insert("at".into(), crate::util::num(r2(f.at))); } None => { o.insert("pos".into(), json!(f.pos.iter().map(|v| crate::util::num(*v)).collect::<Vec<_>>())); } }
        match &f.area { Some(a) => { o.insert("aim".into(), json!({ "area": a })); } None => { o.insert("aim".into(), json!(f.aim.iter().map(|v| crate::util::num(*v)).collect::<Vec<_>>())); } }
        o.insert("kind".into(), json!(if f.beam.map_or(false, |b| b >= 40.0) { "fresnel" } else { "spot" }));
        o.insert("type".into(), json!(f.ty));
        o.insert("label".into(), json!(if f.label.is_empty() { f.id.clone() } else { f.label.clone() }));
        Value::Object(o)
    }).collect();
    let title = name.map(String::from).filter(|s| !s.is_empty());
    let spec = json!({
        "qlxRoom": 1, "name": title.clone().or_else(|| Some(eos.title.clone()).filter(|s| !s.is_empty())).unwrap_or_else(|| "Eos show".into()), "units": "ft",
        "spaces": [{ "id": space_id, "name": title.clone().or_else(|| Some(eos.title.clone()).filter(|s| !s.is_empty())).unwrap_or_else(|| "Space".into()), "width": crate::util::num(r2(w)), "depth": crate::util::num(r2(d)), "height": crate::util::num(r2(h)),
            "positions": positions, "areas": areas, "set": [] }],
        "fixtures": fixtures,
    });
    RoomFromEos { spec, notes }
}

/// A room from an Eos ASCII export: positions from Augment3d. `spec` is None when no channel has a position.
pub fn room_from_asc(text: &str, space_id: &str, name: Option<&str>) -> (Option<Value>, usize, Vec<String>) {
    let eos = read_eos(text);
    let r = room_from_eos(&eos, space_id, name);
    let placed = r.spec["fixtures"].as_array().map_or(0, |a| a.len());
    (if placed > 0 { Some(r.spec) } else { None }, placed, r.notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio() -> Value {
        json!({ "qlxRoom": 1, "name": "T", "units": "ft", "spaces": [{ "id": "s", "name": "S", "width": 40, "depth": 30, "gridHeight": 14,
            "walls": { "sides": ["back", "left", "right"] }, "cyc": { "side": "back", "width": 30, "height": 12, "cove": 2 },
            "positions": [{ "id": "P1", "type": "pipe", "axis": "x", "at": -8 }, { "id": "B1", "type": "boom", "x": 10, "z": 4, "height": 9 }],
            "areas": [{ "id": "desk", "name": "Desk", "x": 0, "z": 4 }], "set": [{ "name": "Desk", "type": "desk", "x": 0, "z": 3, "w": 8, "d": 3, "h": 3 }] }],
            "fixtures": [{ "id": "101", "space": "s", "position": "P1", "at": 3 }, { "id": "2", "space": "s", "position": "B1", "kind": "panel" }, { "id": "9", "space": "s", "position": "nope" }] })
    }

    #[test]
    fn builds_a_pack_and_reports_what_it_could_not_place() {
        let p = room_pack(&studio(), None).unwrap();
        assert!(p.problems.is_empty(), "{:?}", p.problems);
        assert_eq!(p.rig["fixtures"].as_object().unwrap().keys().collect::<Vec<_>>(), vec!["2", "101"]);
        assert_eq!(p.rig["fixtures"]["101"]["pos"], json!([3, 13, -8]));
        assert_eq!(p.notes, vec!["fixture 9: position nope not in space s; not placed"]);
        assert_eq!(&p.glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(p.glb[8..12].try_into().unwrap()) as usize, p.glb.len());
    }

    #[test]
    fn problems_are_listed() {
        let bad = json!({ "qlxRoom": 1, "spaces": [{ "id": "a", "width": 0, "depth": 5 }], "fixtures": [{ "id": "1", "kind": "zz" }] });
        let p = room_problems(&bad);
        assert!(p.contains(&"space a: width and depth above 0".to_string()) && p.contains(&"fixture 1: kind spot, fresnel or panel".to_string()));
        assert_eq!(room_problems(&json!({})), vec!["room: not a qlxRoom 1 or qlxSurvey 1 document"]);
    }

    #[test]
    fn eos_positions_make_a_room() {
        let asc = "$Patch 1\n$$Position 0 0 6\n$$Orientation 0 -60 0\nText Anchor\n$Patch 2\n$$Position 1 0 6\n$$Orientation 0 -60 0\nText Anchor\n$Patch 3\n$$Position 2 0 6\nText Anchor\n$Patch 4\nText none\n";
        let (spec, placed, notes) = room_from_asc(asc, "studio", Some("T"));
        assert_eq!(placed, 3);
        let spec = spec.unwrap();
        assert_eq!(spec["spaces"][0]["positions"][0]["id"], "P1");
        assert!(notes[0].starts_with("1 channels with no Augment3d position"));
        assert!(room_problems(&spec).is_empty());
    }
}
