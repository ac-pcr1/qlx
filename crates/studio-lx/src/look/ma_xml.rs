//! grandMA2 / grandMA3 XML export reader for QLX IMPORT (port of `src/look/ma-xml.js`): patch/layer, fixture types,
//! groups, presets and sequences become a QLX show fragment. Binary show files are refused with what to do instead.

use std::collections::HashSet;

use indexmap::IndexMap;
use serde_json::{json, Map, Value};

use super::eos_ascii::js_order;
use super::import::{slug, target_space, utf8, Imported};
use super::zipxml::{parse_xml, Node, MAX_FILE};
use crate::util::{js_round, num, to_num};
use qlx_cli::util::js_num;

fn local(n: &str) -> &str { n.rsplit(':').next().unwrap_or(n) }
fn text_of(n: Option<&Node>) -> String { n.map_or(String::new(), |n| n.text.trim().to_string()) }
fn nf(s: &str) -> f64 { to_num(&Value::String(s.to_string())) }
/// `num(v, d)`: Number(v) when finite, else d. A missing attribute is `undefined` (NaN).
fn numd(v: Option<&String>, d: f64) -> f64 { let x = v.map_or(f64::NAN, |s| nf(s)); if x.is_finite() { x } else { d } }
fn round1(x: f64) -> f64 { js_round(x * 10.0) / 10.0 }
fn at<'a>(n: &'a Node, k: &str) -> Option<&'a String> { n.attrs.get(k) }
/// `a || b || ...` over optional attributes: the first non-empty one, else the last operand.
fn or<'a>(vals: &[Option<&'a String>]) -> Option<&'a String> {
    vals.iter().find_map(|v| v.filter(|s| !s.is_empty())).or_else(|| vals.last().copied().flatten())
}
fn ors(vals: &[Option<&String>]) -> String { or(vals).cloned().unwrap_or_default() }
fn kid<'a>(n: Option<&'a Node>, name: &str) -> Option<&'a Node> { n.and_then(|n| n.kid(name)) }
fn strip_lead_digits(s: &str) -> String {
    let d = s.bytes().take_while(|c| c.is_ascii_digit()).count();
    if d > 0 && s[d..].starts_with(|c: char| c.is_whitespace()) { s[d..].trim_start().to_string() } else { s.to_string() }
}
fn first_word(s: &str) -> &str { match s.find(|c: char| c.is_whitespace()) { Some(i) => &s[..i], None => s } }

pub fn ma_param(attr: &str) -> Option<&'static str> {
    let mut key = String::new();
    let mut gap = false;
    for c in attr.to_lowercase().chars() { if c.is_whitespace() || c == '-' { gap = true; } else { if gap { key.push('_'); gap = false; } key.push(c); } }
    if gap { key.push('_'); }
    Some(match key.as_str() {
        "dim" | "dimmer" | "dim1" => "intensity",
        "colorrgb1" | "coloradd_r" | "colorrgb_r" | "colorrgb_red" => "red",
        "colorrgb2" | "coloradd_g" | "colorrgb_g" | "colorrgb_green" => "green",
        "colorrgb3" | "coloradd_b" | "colorrgb_b" | "colorrgb_blue" => "blue",
        "colorrgb4" | "coloradd_w" | "coloradd_ww" | "coloradd_cw" | "colorrgb_white" => "white",
        "colorrgb5" | "coloradd_a" | "coloradd_ry" => "amber",
        "colorrgb6" | "coloradd_l" | "coloradd_gy" => "lime",
        "cto" | "ctc" | "colortemperature" => "cct",
        "tint" => "tint",
        "hsb_hue" | "hue" => "hue",
        "hsb_saturation" | "saturation" => "sat",
        "shutter1strobe" | "strobefrequency" | "shutter" => "strobe",
        _ => return None,
    })
}

// ---------------------------------------------------------------- detect / unwrap
fn gunzip(b: &[u8]) -> Result<Vec<u8>, String> {
    if b.len() < 18 || b[0] != 0x1f || b[1] != 0x8b { return Err("not gzip".into()); }
    let flags = b[3];
    let mut p = 10;
    if flags & 4 != 0 { if b.len() < p + 2 { return Err("bad gzip".into()); } p += 2 + b[p] as usize + ((b[p + 1] as usize) << 8); }
    for bit in [8u8, 16] { if flags & bit != 0 { while p < b.len() && b[p] != 0 { p += 1; } p += 1; } }
    if flags & 2 != 0 { p += 2; }
    if p > b.len() { return Err("bad gzip".into()); }
    miniz_oxide::inflate::decompress_to_vec_with_limit(&b[p..], MAX_FILE).map_err(|_| "bad gzip".to_string())
}
fn strip_bom(b: &[u8]) -> &[u8] { if b.len() >= 3 && b[0] == 0xef && b[1] == 0xbb && b[2] == 0xbf { &b[3..] } else { b } }

pub fn unwrap_ma_buffer(buf: &[u8]) -> Result<Vec<u8>, String> {
    let mut b: Vec<u8> = strip_bom(buf).to_vec();
    if b.len() > 19 && &b[..7] == b"MA DATA" {
        let rest = &b[19..];
        let inner = gunzip(rest).or_else(|_| miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(rest, MAX_FILE).map_err(|_| ()))
            .map_err(|_| "a packed grandMA XMLP (.xmlp): export plain XML on the console (Export …) and import that".to_string())?;
        b = strip_bom(&inner).to_vec();
    }
    if b.len() > 2 && b[0] == 0x1f && b[1] == 0x8b { if let Ok(x) = gunzip(&b) { b = x; } }
    Ok(b)
}

fn looks_like_xml(head: &str) -> bool {
    let t = head.strip_prefix('\u{feff}').unwrap_or(head).trim_start();
    ["<?xml", "<MA", "<GMA3", "<ma", "<gma3"].iter().any(|p| t.starts_with(p))
}
/// `<TAG[\s>]` (case-insensitive) or `</TAG>` anywhere in `head`.
fn has_tag(lower: &str, tag: &str) -> bool {
    let open = format!("<{tag}");
    let mut from = 0;
    while let Some(i) = lower[from..].find(&open) {
        let j = from + i + open.len();
        if lower[j..].starts_with(|c: char| c.is_whitespace() || c == '>') { return true; }
        from = j;
    }
    lower.contains(&format!("</{tag}>"))
}

pub fn detect_ma(name: &str, buf: &[u8]) -> Result<Option<String>, String> {
    let lname = name.to_lowercase();
    let ext = lname.rsplit('.').next().unwrap_or("").to_string();
    if ext == "show" || ext == "gz" || lname.ends_with(".show.gz") || lname.ends_with(".backup") {
        let head: String = buf.iter().take(8).map(|&c| c as char).collect();
        if head.starts_with("GMA3") || head.starts_with("MA") || ext == "show" || lname.ends_with(".show.gz") {
            return Err("a grandMA binary show file: export XML on the console (Export Layer / Sequence / Preset / Patch) and import that; MVR stays available for fixtures and positions".into());
        }
    }
    if ext == "ma" && !looks_like_xml(&utf8(&buf[..buf.len().min(256)])) {
        return Err("a proprietary .ma binary: export grandMA2/3 XML (or MVR for patch/positions) and import that".into());
    }
    let body = match unwrap_ma_buffer(buf) { Ok(b) => b, Err(e) => return if e.contains("packed grandMA") { Err(e) } else { Ok(None) } };
    let head = utf8(&body[..body.len().min(4096)]);
    if !looks_like_xml(&head) && ext != "xml" && ext != "gma" { return Ok(None); }
    let lower = head.to_lowercase();
    if has_tag(&lower, "gma3") { return Ok(Some("ma3".into())); }
    if has_tag(&lower, "ma") || lower.contains("schemas.malighting.de/grandma2") { return Ok(Some("ma2".into())); }
    if (ext == "xml" || ext == "gma") && looks_like_xml(&head) {
        let root = parse_xml(&utf8(&body));
        if let Some(top) = root.children.iter().find(|c| !c.name.starts_with('#')) {
            match local(&top.name) { "GMA3" => return Ok(Some("ma3".into())), "MA" => return Ok(Some("ma2".into())), _ => {} }
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------- helpers
fn absolute_address(abs: &str) -> Option<(f64, f64)> {
    let a = nf(abs).trunc();
    if !a.is_finite() || a < 1.0 { return None; }
    Some((((a - 1.0) / 512.0).floor() + 1.0, ((a - 1.0) % 512.0) + 1.0))
}
fn parse_ma3_patch(patch: &str) -> Option<(f64, f64)> {
    let s = patch.trim();
    if s.is_empty() { return None; }
    let dig = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
    for sep in ['.', '/', ':'] {
        if let Some((a, b)) = s.split_once(sep) { if dig(a) && dig(b) { return Some((nf(a), nf(b))); } }
    }
    let n = nf(s);
    if n.is_finite() && n >= 1.0 { return absolute_address(s); }
    None
}
fn value_to_physical(param: &str, raw: Option<&str>) -> Option<f64> {
    let s = raw?.trim();
    let l = s.to_lowercase();
    if s.is_empty() || l == "release" || l == "remove" || l == "default" { return None; }
    let n = nf(s.strip_suffix('%').unwrap_or(s));
    if !n.is_finite() { return None; }
    Some(match param {
        "cct" => { if (1000.0..=20000.0).contains(&n) { return Some(js_round(n)); } return None; }
        "tint" => round1((if n > 100.0 { (n / 255.0) * 200.0 - 100.0 } else { n }).min(100.0).max(-100.0)),
        "hue" => round1(((n % 360.0) + 360.0) % 360.0),
        _ => round1((if n > 100.0 && n <= 255.0 { n / 2.55 } else { n }).min(100.0).max(0.0)),
    })
}
fn palette_of(flat: &IndexMap<String, f64>) -> &'static str {
    if flat.is_empty() { return "all"; }
    if flat.keys().all(|k| k == "intensity") { return "intensity"; }
    if flat.keys().all(|k| ["red", "green", "blue", "white", "amber", "lime", "cct", "tint", "hue", "sat"].contains(&k.as_str())) { return "color"; }
    "all"
}

fn js_parse_hex(s: &str) -> f64 {
    let t = s.trim_start();
    let (neg, t) = match t.strip_prefix('-') { Some(r) => (true, r), None => (false, t.strip_prefix('+').unwrap_or(t)) };
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    let d: String = t.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    if d.is_empty() { return f64::NAN; }
    let v = d.chars().fold(0f64, |a, c| a * 16.0 + c.to_digit(16).unwrap() as f64);
    if neg { -v } else { v }
}

type Slots = (f64, Vec<Value>);
fn slot_for(attr: &str, coarse: f64, fine: f64, slots: &mut Vec<Value>, fixed: f64) {
    let p = ma_param(attr);
    let wide = fine.is_finite() && fine > 0.0;
    if let Some(p) = p.filter(|p| !slots.iter().any(|s| s["param"] == *p)) {
        let mut s = json!({ "param": p, "ch": num(coarse) });
        if wide { s["bits"] = json!(16); s["fine"] = num(fine); }
        if p == "cct" { s["min"] = json!(2700); s["max"] = json!(6500); }
        slots.push(s);
    } else {
        let a = if attr.is_empty() { "ch" } else { attr };
        slots.push(json!({ "param": format!("x_{}_{}", slug(a), js_num(coarse)), "ch": num(coarse), "fixed": num(fixed) }));
        if wide { slots.push(json!({ "param": format!("x_{}_{}", slug(a), js_num(fine)), "ch": num(fine), "fixed": 0 })); }
    }
}
fn finish_slots(footprint: f64, slots: Vec<Value>) -> Slots {
    let f = if footprint != 0.0 { footprint } else { slots.iter().fold(0.0, |m: f64, s| m.max(to_num(&s["ch"])).max(if s["fine"].is_null() { 0.0 } else { to_num(&s["fine"]) })) };
    (f, slots)
}
fn slots_from_ma2_module(m: &Node) -> Slots {
    let (mut slots, mut footprint) = (vec![], 0.0f64);
    for ct in m.kids("ChannelType") {
        let (coarse, fine) = (numd(at(ct, "coarse"), f64::NAN), numd(at(ct, "fine"), f64::NAN));
        if !coarse.is_finite() || coarse < 1.0 { continue; }
        footprint = footprint.max(coarse).max(if fine.is_finite() { fine } else { 0.0 });
        let def = numd(at(ct, "default"), 0.0);
        let fixed = (if def > 255.0 { js_round(def / 256.0) } else { js_round(def) }).min(255.0).max(0.0);
        slot_for(&ors(&[at(ct, "attribute")]), coarse, fine, &mut slots, fixed);
    }
    finish_slots(footprint, slots)
}
fn slots_from_ma3_mode(mode: &Node) -> Slots {
    let (mut slots, mut footprint) = (vec![], 0.0f64);
    for ch in mode.find_all("DMXChannel") {
        let nullish = |a: &str, b: &str| at(ch, a).or_else(|| at(ch, b));
        let (coarse, fine) = (numd(nullish("Coarse", "coarse"), f64::NAN), numd(nullish("Fine", "fine"), f64::NAN));
        if !coarse.is_finite() || coarse < 1.0 { continue; }
        footprint = footprint.max(coarse).max(if fine.is_finite() { fine } else { 0.0 });
        let lc = ch.kid("LogicalChannel").or_else(|| ch.find("LogicalChannel"));
        let attr = ors(&[lc.and_then(|l| at(l, "Attribute")), lc.and_then(|l| at(l, "attribute")), kid(Some(lc.unwrap_or(ch)), "ChannelFunction").and_then(|c| at(c, "Attribute"))]);
        let def_hex = { let s = ors(&[at(ch, "Default"), at(ch, "default")]); if s.is_empty() { "0".to_string() } else { s } };
        let stripped = def_hex.strip_prefix("0x").or_else(|| def_hex.strip_prefix("0X")).unwrap_or(&def_hex);
        let def = js_parse_hex(stripped);
        let fixed = if def.is_finite() { (if def > 255.0 { ((def as i64 as i32 >> 16) & 255) as f64 } else { def }).min(255.0).max(0.0) } else { 0.0 };
        slot_for(&attr, coarse, fine, &mut slots, fixed);
    }
    finish_slots(footprint, slots)
}

// ---------------------------------------------------------------- model
#[derive(Clone)]
struct FType { name: String, modes: IndexMap<String, Value>, stub: bool }
struct MFix { label: String, type_id: Option<String>, mode: String, universe: f64, address: f64, map: Option<(f64, f64)> }
struct MGroup { name: String, number: f64, members: Vec<String> }
struct MPreset { name: String, number: f64, palette: &'static str, values: IndexMap<String, IndexMap<String, f64>> }
#[derive(Clone, Default)]
struct CueVals { params: IndexMap<String, f64>, release: Option<Vec<String>> }
struct MCue { num: String, label: String, fade: Option<f64>, values: IndexMap<String, CueVals> }
struct MSeq { name: String, cues: Vec<MCue> }
struct MaModel {
    kind: &'static str, title: String, version: String,
    fixture_types: IndexMap<String, FType>, fixtures: IndexMap<String, MFix>, groups: IndexMap<String, MGroup>,
    sequences: IndexMap<String, MSeq>, presets: IndexMap<String, MPreset>, notes: Vec<String>,
}
impl MaModel {
    fn new(kind: &'static str) -> Self {
        MaModel { kind, title: String::new(), version: String::new(), fixture_types: IndexMap::new(), fixtures: IndexMap::new(), groups: IndexMap::new(), sequences: IndexMap::new(), presets: IndexMap::new(), notes: vec![] }
    }
}
fn std_mode(footprint: f64, slots: Vec<Value>) -> IndexMap<String, Value> {
    let mut m = IndexMap::new();
    m.insert("std".to_string(), json!({ "footprint": num(footprint), "slots": slots, "label": "std" }));
    m
}
fn join_notes(set: &[String], n: usize) -> String { set.iter().take(n).cloned().collect::<Vec<_>>().join(", ") }
fn add_unique(v: &mut Vec<String>, s: String) { if !v.contains(&s) { v.push(s); } }

fn parse_ma2(root: &Node) -> Result<MaModel, String> {
    let ma = root.children.iter().find(|c| local(&c.name) == "MA").or_else(|| root.find("MA")).ok_or("no <MA> root in grandMA2 XML")?;
    let mut model = MaModel::new("ma2");
    let info = ma.kid("Info");
    model.title = info.and_then(|i| at(i, "showfile")).cloned().unwrap_or_default();
    model.version = ["major_vers", "minor_vers", "stream_vers"].iter().filter_map(|k| at(ma, k)).filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(".");
    let mut notes: Vec<String> = vec![];

    for ft in ma.find_all("FixtureType") {
        if ft.kid("Modules").is_none() && ft.find("Module").is_none() {
            if let Some(n) = at(ft, "name").filter(|s| !s.is_empty()) {
                let key = format!("ref.{}", slug(n));
                if !model.fixture_types.contains_key(&key) { model.fixture_types.insert(key, FType { name: strip_lead_digits(n), modes: IndexMap::new(), stub: true }); }
            }
            continue;
        }
        let manuf = { let m = text_of(ft.kid("manufacturer")); if !m.is_empty() { m } else { ors(&[at(ft, "manufacturer")]) } };
        let manuf = if manuf.is_empty() { "MA".to_string() } else { manuf };
        let name = { let n = ors(&[at(ft, "name")]); if !n.is_empty() { n } else { let s = text_of(ft.kid("short_name")); if s.is_empty() { "Fixture".into() } else { s } } };
        let mode_name = slug(&{ let m = ors(&[at(ft, "mode")]); if m.is_empty() { "std".to_string() } else { m } });
        let id = format!("ma2.{}.{}.{}", slug(&manuf), slug(&name), mode_name);
        let mut modes: IndexMap<String, Value> = IndexMap::new();
        for md in ft.find_all("Module") {
            let (footprint, slots) = slots_from_ma2_module(md);
            if !slots.is_empty() {
                let label = { let a = ors(&[at(ft, "mode"), at(md, "name")]); if a.is_empty() { "std".to_string() } else { a } };
                modes.insert(mode_name.clone(), json!({ "footprint": num(footprint), "slots": slots, "label": label }));
            }
        }
        if modes.is_empty() {
            modes = std_mode(1.0, vec![json!({ "param": "intensity", "ch": 1 })]);
            notes.push(format!("Fixture type \"{name}\": no ChannelType layout; treated as 1ch dimmer"));
        }
        model.fixture_types.insert(id, FType { name: format!("{manuf} {name}").trim().to_string(), modes, stub: false });
    }

    for layer in ma.find_all("Layer") {
        for fix in layer.kids("Fixture") {
            let fid = ors(&[at(fix, "fixture_id"), at(fix, "channel_id")]);
            let id = if !fid.is_empty() { fid.clone() } else { format!("{}_{}", slug(&{ let n = ors(&[at(fix, "name")]); if n.is_empty() { "fixture".to_string() } else { n } }), ors(&[at(fix, "index")])) };
            let type_name = fix.kid("FixtureType").and_then(|t| at(t, "name")).cloned().unwrap_or_default();
            let clean = strip_lead_digits(&type_name);
            let type_key = slug(&clean);
            let ct = clean.to_lowercase();
            let fw = first_word(&ct).to_string();
            let mut type_id: Option<String> = model.fixture_types.iter().find(|(k, t)| {
                if t.stub { return false; }
                let tn = t.name.to_lowercase();
                tn == ct || tn.ends_with(&format!(" {ct}")) || tn.contains(&fw) || k.contains(&type_key) || k.contains(&slug(&fw))
            }).map(|(k, _)| k.clone());
            let subs = fix.kids("SubFixture");
            let first = subs.first().copied();
            let addr_text = { let a = text_of(kid(kid(first, "Patch"), "Address")); if a.is_empty() { text_of(fix.find("Address")) } else { a } };
            let Some(patch) = absolute_address(&addr_text) else {
                notes.push(format!("Fixture {id} \"{}\": no DMX address; left out", ors(&[at(fix, "name")])));
                continue;
            };
            let ch_count = first.map_or(0, |f| f.kids("Channel").len());
            if type_id.as_ref().map_or(true, |t| model.fixture_types[t].stub) {
                let foot = (ch_count as f64).max(1.0);
                let tid = format!("ma2.{}", slug(&if clean.is_empty() { "fixture".to_string() } else { clean.clone() }));
                if model.fixture_types.get(&tid).map_or(true, |t| t.stub) {
                    let mut slots = vec![json!({ "param": "intensity", "ch": 1 })];
                    for i in 0..(foot as usize - 1) { slots.push(json!({ "param": format!("x_ch_{}", i + 2), "ch": i + 2, "fixed": 0 })); }
                    model.fixture_types.insert(tid.clone(), FType { name: if clean.is_empty() { "Fixture".into() } else { clean.clone() }, modes: std_mode(foot, slots), stub: false });
                    if foot > 1.0 { notes.push(format!("Type \"{}\": no ChannelType in this file; {}ch stub (intensity + held channels)", if clean.is_empty() { id.clone() } else { clean.clone() }, js_num(foot))); }
                }
                type_id = Some(tid);
            }
            let tid = type_id.unwrap();
            let mode = js_order(&model.fixture_types[&tid].modes).first().map(|x| x.0.clone()).unwrap_or_default();
            let loc = kid(kid(first, "AbsolutePosition").or_else(|| fix.find("AbsolutePosition")), "Location");
            let mut map = None;
            if let Some(l) = loc { let (x, y) = (numd(at(l, "x"), f64::NAN), numd(at(l, "y"), f64::NAN)); if x.is_finite() && y.is_finite() { map = Some((x, y)); } }
            if model.fixtures.contains_key(&id) { notes.push(format!("Fixture id {id} appears twice; the first is kept")); continue; }
            let label = { let n = ors(&[at(fix, "name")]); if n.is_empty() { id.clone() } else { n } };
            model.fixtures.insert(id, MFix { label, type_id: Some(tid), mode, universe: patch.0, address: patch.1, map });
        }
    }

    for g in ma.find_all("Group") {
        if g.find("LayoutData").is_some() { continue; }
        let mut members: Vec<String> = vec![];
        for tag in ["Subfixture", "SubFixture"] {
            for sf in g.find_all(tag) { let id = ors(&[at(sf, "fix_id"), at(sf, "fixId")]); if !id.is_empty() { members.push(id); } }
        }
        let gid = at(g, "index").cloned().unwrap_or_else(|| slug(&{ let n = ors(&[at(g, "name")]); if n.is_empty() { "group".into() } else { n } }));
        let gname = ors(&[at(g, "name")]);
        if members.is_empty() && gname.is_empty() { continue; }
        let mut uniq: Vec<String> = vec![];
        for m in members { add_unique(&mut uniq, m); }
        model.groups.insert(gid.clone(), MGroup { name: if gname.is_empty() { format!("Group {gid}") } else { gname }, number: numd(at(g, "index"), f64::NAN), members: uniq });
    }

    for pr in ma.find_all("Preset") {
        let mut values: IndexMap<String, IndexMap<String, f64>> = IndexMap::new();
        let mut unknown: Vec<String> = vec![];
        for pv in pr.find_all("PresetValue") {
            let Some(ch) = pv.kid("Channel").or_else(|| pv.find("Channel")) else { continue };
            let fid = ors(&[at(ch, "fixture_id")]);
            if fid.is_empty() { continue; }
            let attr = ors(&[at(ch, "attribute_name")]);
            let Some(p) = ma_param(&attr) else { add_unique(&mut unknown, attr); continue };
            let raw = at(pv, "Value").cloned().unwrap_or_else(|| text_of(Some(pv)));
            let Some(v) = value_to_physical(p, Some(&raw)) else { continue };
            values.entry(fid).or_default().insert(p.to_string(), v);
        }
        let pname = ors(&[at(pr, "name"), at(pr, "index")]);
        if !unknown.is_empty() { notes.push(format!("Preset \"{pname}\": attributes not mapped ({})", join_notes(&unknown, 8))); }
        if values.is_empty() {
            if pr.find("Fades").is_some() { notes.push(format!("Preset \"{pname}\": timing-only; left out")); }
            continue;
        }
        let mut flat: IndexMap<String, f64> = IndexMap::new();
        for o in values.values() { for (k, v) in o { flat.insert(k.clone(), *v); } }
        let id = at(pr, "index").cloned().unwrap_or_else(|| slug(&{ let n = ors(&[at(pr, "name")]); if n.is_empty() { "preset".into() } else { n } }));
        let nm = ors(&[at(pr, "name")]);
        model.presets.insert(id.clone(), MPreset { name: if nm.is_empty() { format!("Preset {id}") } else { nm }, number: numd(at(pr, "index"), f64::NAN), palette: palette_of(&flat), values });
    }

    let mut seq_nodes = ma.find_all("Sequ");
    seq_nodes.extend(ma.find_all("Sequence"));
    for seq in seq_nodes {
        let sname = ors(&[at(seq, "name")]);
        let sid = at(seq, "index").cloned().unwrap_or_else(|| slug(&if sname.is_empty() { "seq".into() } else { sname.clone() }));
        let mut cues: Vec<MCue> = vec![];
        for cue in seq.kids("Cue") {
            if at(cue, "xsi:nil").map_or(false, |v| v == "true") || at(cue, "nil").map_or(false, |v| v == "true") { continue; }
            let n = match cue.kid("Number") {
                Some(nn) => {
                    let base = { let v = ors(&[at(nn, "number")]); if v.is_empty() { "0".to_string() } else { v } };
                    let sub = numd(at(nn, "sub_number"), f64::NAN);
                    if sub > 0.0 { let t = format!("{:0>3}", js_num(sub)); let t = t.trim_end_matches('0'); format!("{base}.{}", if t.is_empty() { "0" } else { t }) } else { base }
                }
                None => { let i = ors(&[at(cue, "index")]); if i.is_empty() { (cues.len() + 1).to_string() } else { i } }
            };
            let parts = cue.kids("CuePart");
            let part0 = parts.iter().find(|p| { let i = ors(&[at(p, "index")]); (if i.is_empty() { "0".to_string() } else { i }) == "0" }).or(parts.first()).copied();
            let label = { let a = part0.map_or(String::new(), |p| ors(&[at(p, "name")])); if a.is_empty() { ors(&[at(cue, "name")]) } else { a } };
            let fade = numd(part0.and_then(|p| at(p, "basic_fade")), numd(part0.and_then(|p| at(p, "fade")), f64::NAN));
            let mut values: IndexMap<String, CueVals> = IndexMap::new();
            let mut unknown: Vec<String> = vec![];
            for cd in cue.find_all("CueData") {
                let ch = cd.kid("Channel").or_else(|| cd.find("Channel"));
                let val_node = cd.kid("Value").or_else(|| cd.find("Value"));
                let Some(ch) = ch else { continue };
                let fid = ors(&[at(ch, "fixture_id")]);
                let attr = ors(&[at(ch, "attribute_name")]);
                let raw = { let t = text_of(val_node); if !t.is_empty() { Some(t) } else { at(cd, "Value").cloned() } };
                if raw.as_deref().map_or(false, |r| r.eq_ignore_ascii_case("release")) {
                    values.entry(fid).or_default().release.get_or_insert_with(Vec::new).push(attr);
                    continue;
                }
                let Some(p) = ma_param(&attr) else { add_unique(&mut unknown, attr); continue };
                let Some(v) = value_to_physical(p, raw.as_deref()) else { continue };
                values.entry(fid).or_default().params.insert(p.to_string(), v);
            }
            if !unknown.is_empty() { notes.push(format!("Sequence {sid} cue {n}: attributes not mapped ({})", join_notes(&unknown, 6))); }
            cues.push(MCue { num: n, label, fade: if fade.is_finite() { Some(fade) } else { None }, values });
        }
        model.sequences.insert(sid.clone(), MSeq { name: if sname.is_empty() { format!("Sequence {sid}") } else { sname }, cues });
    }
    model.notes = notes;
    Ok(model)
}

fn parse_ma3(root: &Node) -> Result<MaModel, String> {
    let gma = root.children.iter().find(|c| local(&c.name) == "GMA3").or_else(|| root.find("GMA3")).ok_or("no <GMA3> root in grandMA3 XML")?;
    let mut model = MaModel::new("ma3");
    model.version = ors(&[at(gma, "DataVersion"), at(gma, "dataversion")]);
    let mut notes: Vec<String> = vec![];
    let mut type_index: IndexMap<String, String> = IndexMap::new();

    for ft in gma.find_all("FixtureType") {
        let manuf = { let m = ors(&[at(ft, "Manufacturer"), at(ft, "manufacturer")]); if m.is_empty() { "MA".to_string() } else { m } };
        let name = { let n = ors(&[at(ft, "Name"), at(ft, "name"), at(ft, "ShortName")]); if n.is_empty() { "Fixture".to_string() } else { n } };
        let short = ors(&[at(ft, "ShortName")]);
        let id = format!("ma3.{}.{}", slug(&manuf), slug(&if short.is_empty() { name.clone() } else { short.clone() }));
        let mut modes: IndexMap<String, Value> = IndexMap::new();
        for m in ft.find_all("DMXMode") {
            let (footprint, slots) = slots_from_ma3_mode(m);
            if slots.is_empty() { continue; }
            let mn = ors(&[at(m, "Name"), at(m, "name")]);
            modes.insert(slug(&if mn.is_empty() { "std".into() } else { mn.clone() }), json!({ "footprint": num(footprint), "slots": slots, "label": if mn.is_empty() { "std".to_string() } else { mn } }));
        }
        if modes.is_empty() {
            modes = std_mode(1.0, vec![json!({ "param": "intensity", "ch": 1 })]);
            notes.push(format!("Fixture type \"{name}\": no DMX channels; treated as 1ch dimmer"));
        }
        model.fixture_types.insert(id.clone(), FType { name: format!("{manuf} {name}").trim().to_string(), modes, stub: false });
        type_index.insert(name.clone(), id.clone());
        type_index.insert(format!("{manuf}@{name}"), id.clone());
        type_index.insert(short, id);
    }

    let resolve_type = |model: &mut MaModel, notes: &mut Vec<String>, r: &str| -> Option<String> {
        let s = r.trim();
        if s.is_empty() { return None; }
        if let Some(i) = type_index.get(s) { return Some(i.clone()); }
        let stripped = strip_lead_digits(s);
        if let Some(i) = type_index.get(&stripped) { return Some(i.clone()); }
        for (k, id) in &type_index { if !k.is_empty() && (s.ends_with(k.as_str()) || s.contains(k.as_str())) { return Some(id.clone()); } }
        let id = format!("ma3.{}", slug(if stripped.is_empty() { s } else { &stripped }));
        if !model.fixture_types.contains_key(&id) {
            model.fixture_types.insert(id.clone(), FType { name: if stripped.is_empty() { s.to_string() } else { stripped }, modes: std_mode(1.0, vec![json!({ "param": "intensity", "ch": 1 })]), stub: true });
            notes.push(format!("Fixture type \"{s}\" not defined in this file; patched as dimmer stub"));
        }
        Some(id)
    };

    for fix in gma.find_all("Fixture") {
        let fid: Option<&String> = or(&[at(fix, "FID"), at(fix, "CID"), at(fix, "fid"), at(fix, "cid")]);
        let patch_attr = at(fix, "Patch");
        if fid.is_none() && patch_attr.map_or(true, |p| p.is_empty()) && patch_attr != Some(&String::new()) { continue; }
        if at(fix, "Name").map_or(true, |s| s.is_empty()) && patch_attr.map_or(true, |s| s.is_empty()) && fid.is_none() { continue; }
        if local(&fix.name) != "Fixture" { continue; }
        let fid_s = fid.cloned().unwrap_or_default();
        let name = ors(&[at(fix, "Name")]);
        let id = if !fid_s.is_empty() { fid_s.clone() } else { slug(&if name.is_empty() { "fixture".into() } else { name.clone() }) };
        let Some(patch) = parse_ma3_patch(patch_attr.map_or("", |s| s.as_str())) else { notes.push(format!("Fixture {id} \"{name}\": no DMX address; left out")); continue };
        let type_id = resolve_type(&mut model, &mut notes, at(fix, "FixtureType").map_or("", |s| s.as_str()));
        let mode_want = slug(&{ let m = ors(&[at(fix, "Mode")]); if m.is_empty() { "std".into() } else { m } });
        let modes: Vec<String> = type_id.as_ref().and_then(|t| model.fixture_types.get(t)).map_or(vec!["std".into()], |t| js_order(&t.modes).into_iter().map(|x| x.0.clone()).collect());
        let mode = modes.iter().find(|m| **m == mode_want).or(modes.first()).cloned().unwrap_or_default();
        let (x, y) = (numd(at(fix, "PosX"), f64::NAN), numd(at(fix, "PosY"), f64::NAN));
        if model.fixtures.contains_key(&id) { notes.push(format!("Fixture id {id} appears twice; the first is kept")); continue; }
        model.fixtures.insert(id.clone(), MFix { label: if name.is_empty() { id } else { name }, type_id, mode, universe: patch.0, address: patch.1, map: if x.is_finite() && y.is_finite() { Some((x, y)) } else { None } });
        if model.title.is_empty() { model.title = "grandMA3 patch".into(); }
    }

    for g in gma.find_all("Group") {
        let mut members: Vec<String> = vec![];
        for item in g.find_all("Item") { if let Some(i) = at(item, "ID") { add_unique(&mut members, i.clone()); } }
        let name = { let n = ors(&[at(g, "Name"), at(g, "name")]); if n.is_empty() { "Group".to_string() } else { n } };
        model.groups.insert(slug(&name), MGroup { name, number: numd(at(g, "No"), f64::NAN), members });
    }

    let read_phasers = |parent: &Node, into: &mut IndexMap<String, CueVals>, unknown: &mut Vec<String>, notes: &mut Vec<String>| {
        let direct = parent.kids("Phaser");
        let list = if !direct.is_empty() { direct } else { parent.find_all("Phaser") };
        for ph in list {
            let attr = ors(&[at(ph, "Attribute"), at(ph, "attribute")]);
            if attr.is_empty() { continue; }
            let id_type = at(ph, "IDType").cloned().unwrap_or_else(|| "0".into());
            let id = at(ph, "ID").cloned().unwrap_or_default();
            if id.is_empty() { continue; }
            if id_type == "2" { notes.push(format!("Universal preset/cue value on {attr} (IDType 2): apply after patch is in the show")); continue; }
            let Some(step) = ph.kid("Step").or_else(|| ph.kids("Step").first().copied()) else { continue };
            if at(step, "Relative").is_some() && at(step, "Absolute").is_none() && at(step, "AbsolutePhys").is_none() {
                notes.push(format!("Relative {attr} on fixture {id}: left out"));
                continue;
            }
            let Some(p) = ma_param(&attr) else { add_unique(unknown, attr); continue };
            let raw = at(step, "Absolute").or_else(|| at(step, "AbsolutePhys")).cloned().unwrap_or_else(|| text_of(Some(step)));
            let Some(v) = value_to_physical(p, Some(&raw)) else { continue };
            into.entry(id).or_default().params.insert(p.to_string(), v);
        }
    };

    for pr in gma.find_all("Preset") {
        if ors(&[at(pr, "Name")]).is_empty() && ors(&[at(pr, "No")]).is_empty() { continue; }
        let mut values: IndexMap<String, CueVals> = IndexMap::new();
        let mut unknown: Vec<String> = vec![];
        let data = pr.kid("PresetData").unwrap_or(pr);
        read_phasers(data, &mut values, &mut unknown, &mut notes);
        let pname = ors(&[at(pr, "Name"), at(pr, "No")]);
        if !unknown.is_empty() { notes.push(format!("Preset \"{pname}\": attributes not mapped ({})", join_notes(&unknown, 8))); }
        if values.is_empty() { continue; }
        let mut flat: IndexMap<String, f64> = IndexMap::new();
        for o in values.values() { for (k, v) in &o.params { flat.insert(k.clone(), *v); } }
        let no = at(pr, "No").map_or(String::new(), |s| s.trim().to_string());
        let id = if !no.is_empty() { no.split_whitespace().collect::<String>() } else { slug(&{ let n = ors(&[at(pr, "Name")]); if n.is_empty() { "preset".into() } else { n } }) };
        let nm = ors(&[at(pr, "Name")]);
        model.presets.insert(id.clone(), MPreset { name: if nm.is_empty() { format!("Preset {id}") } else { nm }, number: nf(&no), palette: palette_of(&flat), values: values.into_iter().map(|(k, v)| (k, v.params)).collect() });
    }

    for seq in gma.find_all("Sequence") {
        let name = { let n = ors(&[at(seq, "Name"), at(seq, "name")]); if n.is_empty() { "Sequence".to_string() } else { n } };
        let sid = slug(&name);
        let mut cues: Vec<MCue> = vec![];
        for cue in seq.kids("Cue") {
            let raw_no = at(cue, "No").map_or(String::new(), |s| s.trim().to_string());
            let cue_name = ors(&[at(cue, "Name"), at(cue, "name")]);
            if cue_name.eq_ignore_ascii_case("OffCue") || cue_name.eq_ignore_ascii_case("CueZero") || raw_no == "0" { continue; }
            let n = if raw_no.is_empty() { (cues.len() + 1).to_string() } else { raw_no };
            let parts = cue.kids("Part");
            let part0 = parts.iter().find(|p| { let v = ors(&[at(p, "Part")]); (if v.is_empty() { "0".to_string() } else { v }) == "0" }).or(parts.first()).copied();
            let fade = numd(part0.and_then(|p| at(p, "CueInFade").or_else(|| at(p, "CueFade"))), f64::NAN);
            let mut values: IndexMap<String, CueVals> = IndexMap::new();
            let mut unknown: Vec<String> = vec![];
            for part in &parts { read_phasers(part, &mut values, &mut unknown, &mut notes); }
            if !unknown.is_empty() { notes.push(format!("Sequence \"{name}\" cue {n}: attributes not mapped ({})", join_notes(&unknown, 6))); }
            cues.push(MCue { num: n, label: if !cue_name.is_empty() && !cue_name.eq_ignore_ascii_case("CueZero") { cue_name } else { String::new() }, fade: if fade.is_finite() { Some(fade) } else { None }, values });
        }
        if model.title.is_empty() { model.title = name.clone(); }
        model.sequences.insert(sid, MSeq { name, cues });
    }
    model.notes = notes;
    Ok(model)
}

fn parse_ma_xml(buf: &[u8], format: &str) -> Result<MaModel, String> {
    let body = unwrap_ma_buffer(buf)?;
    let root = parse_xml(&utf8(&body));
    let fmt = if format.is_empty() { detect_ma("file.xml", &body)?.unwrap_or_default() } else { format.to_string() };
    match fmt.as_str() { "ma3" => parse_ma3(&root), "ma2" => parse_ma2(&root), _ => Err("can't tell whether this is grandMA2 or grandMA3 XML".into()) }
}

// ---------------------------------------------------------------- model -> QLX show
fn track_sequence(cues: &[MCue]) -> Vec<IndexMap<String, IndexMap<String, f64>>> {
    let mut out = vec![];
    let mut state: IndexMap<String, IndexMap<String, f64>> = IndexMap::new();
    for c in cues {
        for (fid, vals) in &c.values {
            let mut next = state.get(fid).cloned().unwrap_or_default();
            for attr in vals.release.iter().flatten() { match ma_param(attr) { Some(p) => { next.shift_remove(p); } None => { next.shift_remove(attr.as_str()); } } }
            for (k, v) in &vals.params { next.insert(k.clone(), *v); }
            state.insert(fid.clone(), next);
        }
        out.push(state.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.clone(), v.clone())).collect());
    }
    out
}

fn ensure_dimmer(show: &mut Value, current: &Value) {
    if show["profiles"].get("dimmer").is_none() && current["profiles"].get("dimmer").map_or(true, |v| v.is_null()) {
        show["profiles"]["dimmer"] = json!({ "name": "Dimmer", "modes": { "std": { "footprint": 1, "slots": [{ "param": "intensity", "ch": 1 }] } } });
    }
}
fn valid_id(id: &str) -> bool {
    let mut ch = id.chars();
    ch.next().map_or(false, |c| c.is_ascii_alphanumeric()) && ch.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
}

fn ma_to_show(model: &MaModel, options: &Value, current: &Value) -> Imported {
    let sid = target_space(options, current);
    let mut show = json!({ "spaces": {}, "profiles": {}, "fixtures": {}, "groups": {}, "presets": {}, "looks": {} });
    let mut report: Vec<String> = model.notes.clone();
    let mut space = if crate::util::truthy(&current["spaces"][&sid]) { current["spaces"][&sid].clone() } else { json!({ "name": if crate::util::truthy(&options["spaceName"]) { options["spaceName"].clone() } else { json!(sid) } }) };
    space["universes"] = current["spaces"][&sid]["universes"].as_object().cloned().map_or(json!({}), Value::Object);
    ensure_dimmer(&mut show, current);

    for (id, t) in js_order(&model.fixture_types) {
        if t.stub && t.modes.is_empty() { continue; }
        if t.stub && model.fixtures.values().all(|f| f.type_id.as_deref() != Some(id.as_str())) { continue; }
        show["profiles"][id.as_str()] = json!({ "name": t.name, "modes": Value::Object(t.modes.iter().map(|(k, v)| (k.clone(), v.clone())).collect()) });
    }

    let mut pos: Vec<(String, f64, f64)> = vec![];
    for (id, f) in js_order(&model.fixtures) {
        if !valid_id(id) { report.push(format!("Fixture id \"{id}\" can't be used (letters, digits, . _ -); left out")); continue; }
        let uk = js_num(f.universe);
        if !crate::util::truthy(&space["universes"][&uk]) { space["universes"][&uk] = json!({ "priority": 150 }); }
        let has_dimmer = crate::util::truthy(&show["profiles"]["dimmer"]) || crate::util::truthy(&current["profiles"]["dimmer"]);
        let pid = match &f.type_id { Some(t) if crate::util::truthy(&show["profiles"][t.as_str()]) => t.clone(), t => if has_dimmer { "dimmer".to_string() } else { t.clone().unwrap_or_else(|| "null".into()) } };
        if pid == "dimmer" { ensure_dimmer(&mut show, current); }
        let prof = if crate::util::truthy(&show["profiles"][pid.as_str()]) { &show["profiles"][pid.as_str()] } else { &current["profiles"][pid.as_str()] };
        let modes: Vec<String> = match prof["modes"].as_object() { Some(m) => { let mm: IndexMap<String, Value> = m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(); js_order(&mm).into_iter().map(|x| x.0.clone()).collect() } None => vec!["std".into()] };
        let mode = modes.iter().find(|m| **m == f.mode).or(modes.first()).cloned().unwrap_or_default();
        show["fixtures"][id.as_str()] = json!({ "label": if f.label.is_empty() { id.clone() } else { f.label.clone() }, "profile": pid, "mode": mode, "space": sid, "universe": num(f.universe), "address": num(f.address) });
        if let Some((x, y)) = f.map { pos.push((id.clone(), x, y)); }
    }
    if !pos.is_empty() {
        let xs: Vec<f64> = pos.iter().map(|p| p.1).collect();
        let ys: Vec<f64> = pos.iter().map(|p| p.2).collect();
        let (x0, x1) = (xs.iter().cloned().fold(f64::INFINITY, f64::min), xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
        let (y0, y1) = (ys.iter().cloned().fold(f64::INFINITY, f64::min), ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
        let span = (x1 - x0).max(y1 - y0).max(1e-6);
        for (id, x, y) in pos { show["fixtures"][id.as_str()]["map"] = json!({ "x": num(js_round((4.0 + 92.0 * (x - x0) / span) * 10.0) / 10.0), "y": num(js_round((4.0 + 92.0 * (y1 - y) / span) * 10.0) / 10.0) }); }
    }
    let has_fix = |show: &Value, m: &str| crate::util::truthy(&show["fixtures"][m]) || crate::util::truthy(&current["fixtures"][m]);

    for (gid, g) in js_order(&model.groups) {
        let members: Vec<&String> = g.members.iter().filter(|m| has_fix(&show, m)).collect();
        if members.is_empty() { if !g.members.is_empty() { report.push(format!("Group \"{}\": members not in this patch; left out", g.name)); } continue; }
        let id = format!("{sid}.{}", slug(&if g.name.is_empty() { gid.clone() } else { g.name.clone() }));
        let mut gv = json!({ "name": if g.name.is_empty() { gid.clone() } else { g.name.clone() } });
        if g.number.is_finite() { gv["number"] = num(g.number); }
        gv["members"] = json!(members);
        show["groups"][&id] = gv;
    }

    for (pid, p) in js_order(&model.presets) {
        let mut values = Map::new();
        for (fid, vals) in &p.values { if has_fix(&show, fid) { values.insert(fid.clone(), Value::Object(vals.iter().map(|(k, v)| (k.clone(), num(*v))).collect())); } }
        if values.is_empty() { report.push(format!("Preset \"{}\": no fixtures from this patch; left out", p.name)); continue; }
        let id = format!("{sid}.{}", slug(&if p.name.is_empty() { pid.clone() } else { p.name.clone() }));
        let mut pv = json!({ "name": p.name, "palette": p.palette });
        if p.number.is_finite() && p.number > 0.0 && p.number.fract() == 0.0 { pv["number"] = num(p.number); }
        pv["values"] = Value::Object(values);
        show["presets"][&id] = pv;
    }

    let seqs = js_order(&model.sequences);
    let lists: Vec<Value> = seqs.iter().map(|(id, s)| json!({ "id": id, "label": s.name, "cues": s.cues.len(), "labelled": s.cues.iter().filter(|c| !c.label.is_empty()).count() })).collect();
    let mut pick: Vec<String> = vec![];
    for x in options["lists"].as_array().into_iter().flatten() { let s = qlx_cli::util::js_str(x); if !pick.contains(&s) { pick.push(s); } }
    let mut taken: HashSet<String> = HashSet::new();
    let mut look_count = 0;
    for (seq_id, seq) in &seqs {
        if !pick.contains(seq_id) { continue; }
        let tracked = track_sequence(&seq.cues);
        for (c, tr) in seq.cues.iter().zip(tracked) {
            if c.label.is_empty() { continue; }
            let mut lid = slug(&c.label);
            if taken.contains(&lid) { lid = format!("{lid}_{}", slug(&format!("{seq_id}_{}", c.num))); }
            taken.insert(lid.clone());
            let mut set = Map::new();
            for (fid, vals) in &tr {
                if !has_fix(&show, fid) { continue; }
                if !vals.is_empty() { set.insert(fid.clone(), Value::Object(vals.iter().map(|(k, v)| (k.clone(), num(*v))).collect())); }
            }
            if set.is_empty() { report.push(format!("Look \"{}\": no values for fixtures in the show; left out", c.label)); continue; }
            let fade = c.fade.unwrap_or(3.0);
            let mut lk = json!({ "name": c.label, "space": sid, "timing": { "intensity": num(fade), "color": num(fade), "other": num(fade) }, "set": Value::Object(set) });
            if model.kind == "ma2" { lk["ma2"] = json!(format!("{seq_id}/{}", c.num)); } else { lk["ma3"] = json!(format!("{}/{}", seq.name, c.num)); }
            show["looks"][&format!("{sid}.{lid}")] = lk;
            look_count += 1;
        }
    }

    show["spaces"][&sid] = space;
    let label = if model.kind == "ma3" { "grandMA3" } else { "grandMA2" };
    let title = if model.title.is_empty() { format!("{label} import") } else { model.title.clone() };
    let n = |k: &str| show[k].as_object().map_or(0, |o| o.len());
    report.insert(0, format!("{label} XML{}: {} fixtures, {} fixture types, {} groups, {} presets, {look_count} looks from {} sequence{} into space {}",
        if model.version.is_empty() { String::new() } else { format!(" ({})", model.version) }, n("fixtures"), n("profiles"), n("groups"), n("presets"), pick.len(), if pick.len() == 1 { "" } else { "s" }, sid.to_uppercase()));
    if !lists.is_empty() && pick.is_empty() { report.push("No sequences picked as looks yet; tick cue lists and READ AGAIN (labelled cues only)".into()); }
    report.push("Macros, effects/phasers, timecode, layouts, worlds, executors and binary .show files are not imported".into());
    report.push("MVR remains the path for fixture positions with embedded GDTF from Vectorworks/grandMA3".into());
    let spaces = if n("fixtures") + n("looks") + n("groups") + n("presets") > 0 { vec![sid.clone()] } else if n("profiles") > 0 { vec![] } else { vec![sid.clone()] };
    let mut out = Imported::new(show, report);
    out.spaces = spaces;
    out.title = title;
    out.options = json!({ "space": sid, "lists": lists, "picked": pick });
    out
}

pub fn read_ma(buf: &[u8], options: &Value, current: &Value, format: &str) -> Result<Imported, String> {
    let model = parse_ma_xml(buf, format)?;
    let mut out = ma_to_show(&model, options, current);
    if crate::util::truthy(&current["name"]) { out.show["name"] = current["name"].clone(); }
    Ok(out)
}
