//! Eos CSV export (+ ASCII) importer: port of `eos/{csv,model,convert,ascii,macros}.js` and `readEosShow` in
//! `importers.js`. The CSV carries levels (palettes, presets, cues); the ASCII export adds each fixture type's DMX
//! layout and CCT range, and the macros. Map-file-only features of `eosToQlx` (hits, triggers, amendments, home/safe
//! overrides, work-light group, named cues and subs) are not part of QLX IMPORT and are not ported.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::{json, Map, Value};

use super::eos_ascii::{js_order, parse_show, EosShow};
use super::import::{latin1, slug as plain_slug, target_space, utf8, Imported};
use super::params::home_default;
use crate::util::{js_round, num, truthy};
use qlx_cli::util::{js_num, js_str};

fn nn(s: &str) -> Option<f64> { if s.is_empty() { None } else { Some(crate::util::to_num(&Value::String(s.to_string()))) } }
fn nf(s: &str) -> f64 { crate::util::to_num(&Value::String(s.to_string())) }
fn ck(x: f64) -> String { js_num(x) }
fn chk(x: Option<f64>) -> String { x.map_or("null".into(), ck) }
fn round(x: f64, d: i32) -> f64 { let k = 10f64.powi(d); js_round(x * k) / k }

// ---------------------------------------------------------------- csv.js
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let (mut rows, mut row, mut field, mut q) = (vec![], vec![], String::new(), false);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if q {
            if c == '"' { if chars.get(i + 1) == Some(&'"') { field.push('"'); i += 1; } else { q = false; } } else { field.push(c); }
        } else if c == '"' { q = true; }
        else if c == ',' { row.push(std::mem::take(&mut field)); }
        else if c == '\n' || c == '\r' {
            if c == '\r' && chars.get(i + 1) == Some(&'\n') { i += 1; }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else { field.push(c); }
        i += 1;
    }
    if !field.is_empty() || !row.is_empty() { row.push(field); rows.push(row); }
    rows
}

type Row = HashMap<String, String>;
fn read_sections(text: &str) -> HashMap<String, Vec<Row>> {
    let mut out: HashMap<String, Vec<Row>> = HashMap::new();
    let (mut cur, mut hdr): (Option<String>, Option<Vec<String>>) = (None, None);
    for r in parse_csv(text.strip_prefix('\u{feff}').unwrap_or(text)) {
        let k = r.first().map_or("", |s| s.trim());
        if r.len() == 1 && k.is_empty() { continue; }
        if let Some(name) = k.strip_prefix("START_") { cur = Some(name.to_string()); hdr = None; out.entry(name.to_string()).or_default(); continue; }
        if k.starts_with("END_") { cur = None; continue; }
        let Some(c) = &cur else { continue };
        let Some(h) = &hdr else { hdr = Some(r.iter().map(|x| x.trim().to_string()).collect()); continue };
        let mut o = Row::new();
        for (i, name) in h.iter().enumerate() { o.insert(name.clone(), r.get(i).map_or(String::new(), |x| x.trim().to_string())); }
        out.get_mut(c).unwrap().push(o);
    }
    out
}
fn g<'a>(r: &'a Row, k: &str) -> &'a str { r.get(k).map_or("", |s| s.as_str()) }

// ---------------------------------------------------------------- model.js
#[derive(Clone)]
pub struct Lv { pub level: Option<f64>, pub rf: Option<(String, String)>, pub effect: Option<String> }
pub type Per = IndexMap<String, Lv>;
pub type CLevels = IndexMap<String, Per>;
pub struct Addr { pub universe: f64, pub address: f64, pub footprint: f64 }
pub struct Chan { pub ch: f64, pub ty: String, pub label: String, pub addresses: Vec<Addr>, pub proportion: Option<f64>, pub curve: Option<String> }
pub struct EType { pub manuf: String, pub params: Vec<String> }
pub struct Cue {
    pub num: String, pub label: String, pub time: Option<f64>, pub up_delay: Option<f64>, pub down_time: Option<f64>, pub focus_time: Option<f64>,
    pub color_time: Option<f64>, pub beam_time: Option<f64>, pub all_fade: bool, pub levels: CLevels,
}
pub struct CList { pub id: String, pub label: String, pub cues: Vec<Cue> }
pub struct Target { pub id: String, pub label: String, pub levels: CLevels }
pub struct Sub { pub id: String, pub label: String, pub mode: String, pub levels: CLevels }
pub struct EGroup { pub id: String, pub label: String, pub chans: Vec<f64> }
pub struct Event { pub id: String, pub label: String, pub time: String, pub date: String, pub action: String }
#[derive(Default)]
pub struct Model {
    pub types: IndexMap<String, EType>,
    pub channels: IndexMap<String, Chan>,
    pub groups: IndexMap<String, EGroup>,
    pub palettes: HashMap<&'static str, IndexMap<String, Target>>,
    pub presets: IndexMap<String, Target>,
    pub subs: IndexMap<String, Sub>,
    pub lists: IndexMap<String, CList>,
    pub effects: usize,
    pub curves: IndexMap<String, String>,
    pub events: Vec<Event>,
    pub other: IndexMap<String, Vec<(String, String)>>,
    pub problems: Vec<String>,
}

fn dig(s: &str) -> bool { !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) }
/// Eos target numbers can be decimal ("1.5"), kept as strings so "1.10" and "1.1" stay different.
pub fn cue_sort(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |s: &str| { let mut it = s.splitn(2, '.'); (it.next().unwrap_or("").to_string(), it.next().unwrap_or("").to_string()) };
    let ((ai, af), (bi, bf)) = (split(a), split(b));
    let frac = |f: &str| nf(&format!("0.{}", if f.is_empty() { "0" } else { f }));
    let d1 = nf(&ai) - nf(&bi);
    if d1 != 0.0 && !d1.is_nan() { return if d1 < 0.0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater }; }
    let d2 = frac(&af) - frac(&bf);
    if d2 != 0.0 && !d2.is_nan() { return if d2 < 0.0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater }; }
    af.len().cmp(&bf.len())
}

enum PA { Ok(Addr), Bad(String) }
fn parse_addresses(s: &str) -> Vec<PA> {
    let mut out = vec![];
    let mut last_u: Option<f64> = None;
    for part in s.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()) {
        let (u, rest) = match part.split_once('/') { Some((u, r)) if dig(u) => (Some(u), r), _ => (None, part) };
        let (a, b) = match rest.split_once('<') { Some((a, b)) => (a, Some(b)), None => (rest, None) };
        if !dig(a) || b.map_or(false, |b| !dig(b)) { out.push(PA::Bad(part.to_string())); continue; }
        let mut a = nf(a);
        let mut b = b.map_or(a, nf);
        let mut u = u.map(nf);
        if u.is_none() { u = last_u; }
        let uu = match u {
            None => { let uu = ((a - 1.0) / 512.0).floor() + 1.0; b -= (uu - 1.0) * 512.0; a = ((a - 1.0) % 512.0) + 1.0; uu }
            Some(x) => x,
        };
        if b - a >= 512.0 || a > 1.0e8 { out.push(PA::Bad(part.to_string())); continue; } // longer than a universe, or past the last one
        out.push(PA::Ok(Addr { universe: uu, address: a, footprint: b - a + 1.0 }));
        if part.contains('/') && part.split('/').next().map_or(false, dig) { last_u = Some(uu); }
    }
    out
}

/// The highest channel number Eos has.
const MAX_CHANNEL: f64 = 99_999.0;

/// "101>105 141" and effect-ordered "(923>924) (922 925)". Order kept.
fn parse_chan_list(s: &str) -> Vec<f64> {
    let mut out: Vec<f64> = vec![];
    let mut seen: HashSet<u64> = HashSet::new();
    let t = s.replace(['(', ')'], " ");
    let num_pat = |x: &str| { let mut it = x.splitn(2, '.'); let a = it.next().unwrap_or(""); let b = it.next(); dig(a) && b.map_or(true, dig) };
    for tok in t.split_whitespace() {
        let (a, b) = match tok.split_once('>') { Some((a, b)) => (a, Some(b)), None => (tok, None) };
        if !num_pat(a) || b.map_or(false, |b| !num_pat(b)) { continue; }
        let a = nf(a);
        let b = b.map_or(a, nf);
        if a > MAX_CHANNEL || b > MAX_CHANNEL { continue; }
        let mut c = a;
        let mut add = |c: f64| if seen.insert(c.to_bits()) { out.push(c); };
        if b >= a { while c <= b { add(c); c += 1.0; } } else { while c >= b { add(c); c -= 1.0; } }
    }
    out
}

fn kind_code(k: &str) -> Option<&'static str> {
    match k { "Color_Palette" => Some("CP"), "Intensity_Palette" => Some("IP"), "Focus_Palette" => Some("FP"), "Beam_Palette" => Some("BP"), "Preset" => Some("PR"), _ => None }
}

pub fn read_eos_csv(text: &str) -> Model {
    let sec = read_sections(text);
    let mut m = Model::default();
    for k in ["CP", "IP", "FP", "BP"] { m.palettes.insert(k, IndexMap::new()); }
    let empty = vec![];
    for r in sec.get("FIXTURES").unwrap_or(&empty) {
        m.types.entry(g(r, "FIXTURE_TYPE_NAME").to_string()).or_insert_with(|| EType { manuf: g(r, "FIXTURE_TYPE_MANUFACTURER").to_string(), params: vec![] }).params.push(g(r, "PARAMETER_TYPE_TEXT_SHORT").to_string());
    }
    for r in sec.get("CHANNELS").unwrap_or(&empty) {
        let ch = nn(g(r, "CHANNEL"));
        let mut addresses = vec![];
        for a in parse_addresses(g(r, "ADDRESS")) { match a { PA::Bad(b) => m.problems.push(format!("Channel {}: address \"{b}\" not understood", chk(ch))), PA::Ok(a) => addresses.push(a) } }
        m.channels.insert(chk(ch), Chan {
            ch: ch.unwrap_or(f64::NAN), ty: g(r, "FIXTURE_TYPE").to_string(), label: g(r, "LABEL").to_string(), addresses,
            proportion: if g(r, "PROPORTION").is_empty() { None } else { Some(nf(g(r, "PROPORTION"))) },
            curve: Some(g(r, "CURVE").to_string()).filter(|c| !c.is_empty()),
        });
    }
    for r in sec.get("TARGETS").unwrap_or(&empty) {
        let kind = g(r, "TARGET_TYPE_AS_TEXT");
        let id = g(r, "TARGET_ID").to_string();
        let label = g(r, "LABEL").to_string();
        match kind {
            "Cue_List" => { m.lists.entry(id.clone()).or_insert_with(|| CList { id, label: String::new(), cues: vec![] }).label = label; }
            "Cue" => {
                let lid = g(r, "TARGET_LIST_NUMBER").to_string();
                let l = m.lists.entry(lid.clone()).or_insert_with(|| CList { id: lid, label: String::new(), cues: vec![] });
                l.cues.push(Cue {
                    num: id, label, time: nn(g(r, "TIME_DATA")), up_delay: nn(g(r, "UP_DELAY")), down_time: nn(g(r, "DOWN_TIME")), focus_time: nn(g(r, "FOCUS_TIME")),
                    color_time: nn(g(r, "COLOR_TIME")), beam_time: nn(g(r, "BEAM_TIME")), all_fade: !g(r, "ALL_FADE").is_empty(), levels: IndexMap::new(),
                });
            }
            "Group" => { let s = if g(r, "TIME_DATA").is_empty() { g(r, "EXTERNAL_LINKS") } else { g(r, "TIME_DATA") }; m.groups.insert(id.clone(), EGroup { id, label, chans: parse_chan_list(s) }); }
            "Preset" => { m.presets.insert(id.clone(), Target { id, label, levels: IndexMap::new() }); }
            "Sub" => { m.subs.insert(id.clone(), Sub { id, label, mode: g(r, "MODE").to_string(), levels: IndexMap::new() }); }
            "Effect" => m.effects += 1,
            "Macro" => {}
            "Curve" => { m.curves.insert(id, label); }
            k => {
                if let Some(c) = kind_code(k) { m.palettes.get_mut(c).unwrap().insert(id.clone(), Target { id, label, levels: IndexMap::new() }); }
                else { m.other.entry(k.to_string()).or_default().push((id, label)); }
            }
        }
    }
    for l in m.lists.values_mut() { l.cues.sort_by(|a, b| cue_sort(&a.num, &b.num)); }
    let mut cue_index: HashMap<String, (String, usize)> = HashMap::new();
    for l in m.lists.values() { for (i, c) in l.cues.iter().enumerate() { cue_index.insert(format!("{}/{}", l.id, c.num), (l.id.clone(), i)); } }
    for r in sec.get("LEVELS").unwrap_or(&empty) {
        let kind = g(r, "TARGET_TYPE_AS_TEXT");
        let id = g(r, "TARGET_ID");
        let list = g(r, "TARGET_LIST_NUMBER");
        let ch = nn(g(r, "CHANNEL"));
        let ref_t = g(r, "LEVEL_REFERENCE_TYPE_AS_TEXT");
        let mut v = Lv { level: nn(g(r, "LEVEL")), rf: None, effect: None };
        if !ref_t.is_empty() { v.rf = Some((kind_code(ref_t).map_or(ref_t.to_string(), String::from), g(r, "LEVEL_REFERENCE_ID").to_string())); }
        if !g(r, "EFFECT").is_empty() && nf(g(r, "EFFECT")) > 0.0 { v.effect = Some(ck(nf(g(r, "EFFECT")))); }
        let pname = g(r, "PARAMETER_TYPE_AS_TEXT").to_string();
        let levels: Option<&mut CLevels> = match kind {
            "Cue" => cue_index.get(&format!("{list}/{id}")).and_then(|(l, i)| m.lists.get_mut(l).map(|l| &mut l.cues[*i].levels)),
            "Preset" => m.presets.get_mut(id).map(|t| &mut t.levels),
            "Sub" => m.subs.get_mut(id).map(|t| &mut t.levels),
            k => kind_code(k).and_then(|c| m.palettes.get_mut(c).unwrap().get_mut(id)).map(|t| &mut t.levels),
        };
        match levels {
            Some(lv) => { lv.entry(chk(ch)).or_default().insert(pname, v); }
            None => m.problems.push(format!("Levels for {kind} {}{id} with no such target", if list.is_empty() { String::new() } else { format!("{list}/") })),
        }
    }
    for r in sec.get("SHOWCONTROL").unwrap_or(&empty) {
        m.events.push(Event { id: g(r, "TARGET_ID").to_string(), label: g(r, "LABEL").to_string(), time: g(r, "TIME_ADDRESS").to_string(), date: g(r, "DATE").trim().to_string(), action: g(r, "ACTION").trim().to_string() });
    }
    m
}

/// The state of every channel after each cue of a list. Returns cueNum -> channel -> params.
fn track_list(list: &CList) -> HashMap<String, CLevels> {
    let mut out = HashMap::new();
    let mut state: CLevels = IndexMap::new();
    for c in &list.cues {
        for (ch, ps) in &c.levels { let s = state.entry(ch.clone()).or_default(); for (p, v) in ps { s.insert(p.clone(), v.clone()); } }
        out.insert(c.num.clone(), state.clone());
    }
    out
}

// ---------------------------------------------------------------- ascii.js and macros.js
pub struct Layout { pub footprint: f64, pub params: Vec<(String, f64, f64)>, pub source: String, pub cct: Option<(f64, f64)> }

fn cct_range(ch: &super::eos_ascii::PChan) -> Option<(f64, f64)> {
    let s = ch.slots.iter().find(|x| x.max > 1000.0 && x.max > x.min && x.hi > x.lo)?;
    let full = if ch.size == 2.0 { 65535.0 } else { 255.0 };
    let per = (s.max - s.min) / (s.hi - s.lo);
    Some((js_round(s.min - s.lo * per), js_round(s.max + (full - s.hi) * per)))
}
pub fn ascii_layouts(show: &EosShow, source: &str) -> HashMap<String, Layout> {
    let mut out = HashMap::new();
    let used: HashSet<&String> = show.patch.values().map(|p| &p.pers).collect();
    for (_, p) in js_order(&show.personalities) {
        if !used.contains(&p.id) || p.model.is_empty() || p.multi_part { continue; }
        let pname = |c: &super::eos_ascii::PChan| show.params.get(&ck(c.param)).filter(|x| !x.name.is_empty()).map_or(format!("param_{}", ck(c.param)), |x| x.name.clone());
        let params = p.chans.iter().map(|c| (pname(c), c.off, c.size)).collect();
        let cct = p.chans.iter().find(|c| show.params.get(&ck(c.param)).map_or(false, |x| x.name == "Color_Temperature")).and_then(cct_range);
        out.insert(p.model.clone(), Layout { footprint: p.footprint, params, source: source.to_string(), cct });
    }
    out
}

struct Macro { id: String, label: String, text: String }
fn eos_macros(text: &str) -> Vec<Macro> {
    let mut out: Vec<Macro> = vec![];
    let mut cur = false;
    for raw in text.split('\n') {
        let line = raw.trim_end();
        if let Some(r) = line.strip_prefix('$') {
            let w: String = r.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if !w.is_empty() {
                cur = false;
                if w == "MacroDef" { out.push(Macro { id: r[w.len()..].trim().to_string(), label: String::new(), text: String::new() }); cur = true; }
                continue;
            }
        }
        if !cur { continue; }
        let Some(m) = out.last_mut() else { continue };
        if !line.starts_with(|c: char| c.is_whitespace()) { continue; }
        let t = line.trim_start();
        if let Some(r) = t.strip_prefix("Text").filter(|r| r.starts_with(|c: char| c.is_whitespace())) { m.label = r.trim().to_string(); continue; }
        if let Some(r) = t.strip_prefix("$$MacroContents").filter(|r| r.starts_with(|c: char| c.is_whitespace())) { m.text = format!("{} {}", m.text, r.trim()).trim().to_string(); }
    }
    out
}
struct MLook { name: String, palettes: Vec<String>, group: Option<String>, fade: Option<f64>, from: String }
fn macro_looks(macros: &[Macro], groups: bool) -> Vec<MLook> {
    const NOT: [&str; 12] = ["Go_To_Cue", "Cue", "Sub", "Macro", "Record", "Update", "Delete", "Copy_To", "Save_Show", "Effect", "Park", "Release"];
    let mut looks = vec![];
    for mc in macros {
        if mc.text.is_empty() { continue; }
        let mut runs: Vec<String> = vec![];
        let mut cur = String::new();
        for c in mc.text.chars() { if c.is_ascii_alphanumeric() || c == '_' { cur.push(c); } else if !cur.is_empty() { runs.push(std::mem::take(&mut cur)); } }
        if !cur.is_empty() { runs.push(cur); }
        if mc.text.contains('@') || runs.iter().any(|w| NOT.contains(&w.as_str()) || w == "Shutdown" || w == "Full" || w == "Out") { continue; }
        let replaced = mc.text.replace("<Enter>", " ");
        let tok: Vec<&str> = replaced.split_whitespace().collect();
        let numeric = |s: Option<&&str>| s.map_or(false, |s| { let mut it = s.splitn(2, '.'); dig(it.next().unwrap_or("")) && it.next().map_or(true, dig) });
        let (mut palettes, mut group, mut fade) = (vec![], None::<String>, None::<f64>);
        let mut i = 0;
        while i < tok.len() {
            let nx = tok.get(i + 1);
            let code = kind_code(tok[i]);
            if code.is_some() && numeric(nx) { palettes.push(format!("{} {}", code.unwrap(), nx.unwrap())); i += 1; }
            else if tok[i] == "Group" && numeric(nx) { if group.is_none() { group = Some(nx.unwrap().to_string()); } i += 1; }
            else if tok[i] == "Time" && numeric(nx) { fade = Some(nf(nx.unwrap())); i += 1; }
            i += 1;
        }
        if palettes.is_empty() { continue; }
        looks.push(MLook { name: if mc.label.is_empty() { format!("Macro {}", mc.id) } else { mc.label.clone() }, palettes, group: if groups { group } else { None }, fade, from: format!("macro {}", mc.id) });
    }
    looks
}

// ---------------------------------------------------------------- convert.js
fn slug_c(s: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in s.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() { if gap && !out.is_empty() { out.push('_'); } gap = false; out.push(c); } else { gap = true; }
    }
    out
}
fn param_name(n: &str) -> String {
    match n {
        "Intens" => "intensity", "Red" => "red", "Green" => "green", "Blue" => "blue", "White" => "white", "Amber" => "amber", "Lime" => "lime",
        "Color_Temperature" => "cct", "Tint" => "tint", "Hue" => "hue", "Saturation" => "sat", "Shutter_Strobe" => "strobe", "Warm_White" => "warm", "Cool_White" => "cool",
        _ => return slug_c(n),
    }.to_string()
}
const VIRTUAL: [&str; 8] = ["Intens", "Hue", "Saturation", "Brightness", "CIE_X", "CIE_Y", "_Gel", "Red_Shift"];
const IGNORE: [&str; 5] = ["Brightness", "CIE_X", "CIE_Y", "_Gel", "Red_Shift"];
const EMITTER_NAMES: [&str; 12] = ["Red", "Green", "Blue", "White", "Amber", "Lime", "Warm_White", "Cool_White", "Cyan", "Mint", "Indigo", "Deep_Red"];
const PLAIN: [&str; 14] = ["intensity", "cct", "tint", "hue", "sat", "red", "green", "blue", "white", "amber", "lime", "strobe", "warm", "cool"];

fn dmx_params(params: &[String]) -> Vec<String> {
    if !params.iter().any(|p| EMITTER_NAMES.contains(&p.as_str())) { return params.to_vec(); }
    let mut end = params.len();
    while end > 0 && VIRTUAL.contains(&params[end - 1].as_str()) { end -= 1; }
    params[..end].to_vec()
}

struct Info { pid: String, source: String, params: HashSet<String>, bicolour: bool, tint_centered: bool, raw: HashSet<String>, footprint: f64, alias: HashMap<String, String>, cct_pct: Option<(f64, f64)> }

pub struct LookOpt { pub name: String, pub palettes: Vec<String>, pub group: Option<String>, pub fade: f64 }
pub struct Opts<'a> { pub space: String, pub space_name: String, pub name: String, pub layouts: HashMap<String, Layout>, pub looks: IndexMap<String, LookOpt>, pub file_name: &'a str }
pub struct ConvReport { pub notes: Vec<String>, pub unmapped: Vec<String> }

enum RV { N(f64), P(String) }
struct Cx<'a> { m: &'a Model, doc: Value, info: IndexMap<String, Info>, dropped: IndexMap<String, usize>, specials: IndexMap<String, usize>, kept: usize, inlined: usize }

impl<'a> Cx<'a> {
    fn fixture_of(&self, ch: &str) -> Option<&Info> {
        if !truthy(&self.doc["fixtures"][ch]) { return None; }
        self.m.channels.get(ch).and_then(|c| self.info.get(&c.ty))
    }
    /// Eos values for one channel -> { param: number }.
    fn convert(&mut self, ch: &str, ps: &Per) -> Option<IndexMap<String, f64>> {
        let t = self.m.channels.get(ch)?.ty.clone();
        let (alias, params, bicolour, cct_pct, tint_c, raw, pid) = { let i = self.fixture_of(ch)?; (i.alias.clone(), i.params.clone(), i.bicolour, i.cct_pct, i.tint_centered, i.raw.clone(), i.pid.clone()) };
        let mut out: IndexMap<String, f64> = IndexMap::new();
        for (name, v) in ps {
            let Some(level) = v.level else { continue };
            if IGNORE.contains(&name.as_str()) { continue; }
            let q0 = param_name(name);
            let q = alias.get(&q0).cloned().unwrap_or(q0);
            if bicolour && (q == "warm" || q == "cool") { continue; }
            if q != "intensity" && !params.contains(&q) { *self.dropped.entry(format!("{t}|{name}")).or_insert(0) += 1; continue; }
            let mut x = level;
            if x < 0.0 { *self.specials.entry(format!("{t}|{name}")).or_insert(0) += 1; continue; }
            if q == "cct" && cct_pct.is_some() { let (a, b) = cct_pct.unwrap(); x = a + (x / 100.0) * (b - a); }
            else if q == "cct" && x <= 0.0 { continue; }
            if q == "tint" && tint_c { x = (x - 50.0) * 2.0; }
            if raw.contains(&q) { x = x * 100.0 / 255.0; }
            out.insert(q, round(x, 3));
        }
        if bicolour && (ps.contains_key("Warm_White") || ps.contains_key("Cool_White")) {
            let lv = |k: &str| ps.get(k).and_then(|v| v.level).unwrap_or(0.0).max(0.0);
            let (w_, c_) = (lv("Warm_White"), lv("Cool_White"));
            let mx = w_.max(c_);
            let bi = &self.doc["profiles"][&pid]["modes"]["eos"]["bicolour"];
            let (bw, bc) = (crate::util::to_num(&bi["warm"]), crate::util::to_num(&bi["cool"]));
            if mx > 0.0 {
                let w = w_ / (w_ + c_);
                let (mw, mc) = (1e6 / bw, 1e6 / bc);
                out.insert("cct".into(), round(1e6 / (mc + w * (mw - mc)), 1));
                if let Some(i) = out.get_mut("intensity") { *i = round(*i * mx / 100.0, 3); }
            } else if let Some(i) = out.get_mut("intensity") { *i = 0.0; }
        }
        Some(out)
    }
    fn preset_id(rf: &(String, String)) -> Option<String> { match rf.0.as_str() { "CP" => Some(format!("cp{}", rf.1)), "IP" => Some(format!("ip{}", rf.1)), "PR" => Some(format!("pr{}", rf.1)), _ => None } }
    /// The same, keeping references to imported palettes/presets where the preset holds that exact value.
    fn convert_refs(&mut self, ch: &str, ps: &Per) -> Option<IndexMap<String, RV>> {
        let vals = self.convert(ch, ps)?;
        let al = self.fixture_of(ch).map(|i| i.alias.clone()).unwrap_or_default();
        let mut out = IndexMap::new();
        for (q, x) in vals {
            let src = ps.iter().find(|(n, _)| { let p = param_name(n); al.get(&p).cloned().unwrap_or(p) == q }).map(|(_, v)| v);
            let pid = src.and_then(|s| s.rf.as_ref()).and_then(Self::preset_id);
            let pv = pid.as_ref().and_then(|p| self.doc["presets"][p.as_str()]["values"][ch].get(&q).and_then(|v| v.as_f64()));
            if let (Some(pid), Some(pv)) = (&pid, pv) { if (pv - x).abs() < 1e-6 { out.insert(q, RV::P(pid.clone())); self.kept += 1; continue; } }
            if src.map_or(false, |s| s.rf.is_some()) { self.inlined += 1; }
            out.insert(q, RV::N(x));
        }
        Some(out)
    }
    fn home_val(&self, id: &str, q: &str) -> f64 {
        let pal = &self.doc["presets"][format!("{}.home", self.space())];
        let t = &self.m.channels[id].ty;
        let pid = &self.info[t].pid;
        pal["values"][id][q].as_f64().or_else(|| pal["profiles"][pid.as_str()][q].as_f64()).or_else(|| home_default(q)).unwrap_or(0.0)
    }
    fn space(&self) -> String { self.doc["spaces"].as_object().and_then(|m| m.keys().next().cloned()).unwrap_or_default() }
    fn build_set(&mut self, st: &CLevels, base: bool) -> Map<String, Value> {
        let mut set = Map::new();
        let chs: Vec<String> = st.keys().filter(|ch| truthy(&self.doc["fixtures"][ch.as_str()])).cloned().collect();
        for ch in chs {
            let Some(mut v) = self.convert_refs(&ch, &st[&ch]) else { continue };
            if v.is_empty() { continue; }
            let i: Option<f64> = match v.get("intensity") {
                Some(RV::N(x)) => Some(*x),
                Some(RV::P(p)) => self.doc["presets"][p.as_str()]["values"][ch.as_str()]["intensity"].as_f64(),
                None => None,
            };
            if i == Some(0.0) || (i.is_none() && base) { if !base && i == Some(0.0) { set.insert(ch.clone(), json!({ "intensity": 0 })); } continue; }
            if base {
                let keys: Vec<String> = v.keys().cloned().collect();
                for q in keys { if q != "intensity" { if let Some(RV::N(x)) = v.get(&q) { if *x == self.home_val(&ch, &q) { v.shift_remove(&q); } } } }
            }
            set.insert(ch.clone(), Value::Object(v.into_iter().map(|(q, x)| (q, match x { RV::N(x) => num(x), RV::P(p) => json!({ "preset": p }) })).collect()));
        }
        set
    }
}

fn timing_of(c: &Cue) -> Option<Value> {
    let up = c.time;
    if up.is_none() && c.down_time.is_none() && c.up_delay.is_none() && c.color_time.is_none() { return None; }
    let mut t = Map::new();
    let down = c.down_time.or(up);
    if let Some(u) = up { t.insert("intensity".into(), if down.is_some() && down != Some(u) { json!({ "up": num(u), "down": num(down.unwrap()) }) } else { num(u) }); }
    let col = c.color_time.or(up);
    let oth = c.focus_time.or(up).unwrap_or(0.0).max(c.beam_time.or(up).unwrap_or(0.0));
    if let Some(cv) = col { t.insert("color".into(), num(cv)); }
    if up.is_some() || c.focus_time.is_some() || c.beam_time.is_some() { t.insert("other".into(), num(oth)); }
    if c.up_delay.map_or(false, |d| d != 0.0 && !d.is_nan()) { t.insert("delay".into(), num(c.up_delay.unwrap())); }
    Some(Value::Object(t))
}

fn is_int_id(s: &str) -> bool { dig(s) }

pub fn eos_to_qlx(m: &Model, o: &Opts) -> Result<(Value, ConvReport), String> {
    let space = o.space.clone();
    let (mut notes, mut unmapped): (Vec<String>, Vec<String>) = (vec![], vec![]);
    let universes = [1.0f64, 2.0, 3.0, 4.0];
    let mut unis = Map::new();
    for u in universes { unis.insert(ck(u), json!({ "priority": 150 })); }
    let mut doc = json!({
        "qlx": 1, "name": o.name, "output": { "rateHz": 40, "sourceName": "QLX", "priority": 150 },
        "source": { "from": "Eos CSV export", "file": o.file_name, "importer": "tools/eos-to-qlx.js" },
        "homePalette": format!("{space}.home"),
        "spaces": { space.clone(): { "name": o.space_name, "universes": unis, "sync": 1, "fade": { "intensity": 2, "color": 2, "other": 2 } } },
        "profiles": {}, "fixtures": {}, "groups": {}, "presets": {}, "looks": {}, "overlays": {}, "effects": {}, "triggers": { "gpi": {}, "rosstalk": {}, "closures": {} },
    });

    // ---- profiles
    let mut seen_max: HashMap<String, f64> = HashMap::new();
    {
        let mut look = |ch: &str, ps: &Per| {
            let Some(t) = m.channels.get(ch).map(|c| &c.ty) else { return };
            for (p, v) in ps { if let Some(l) = v.level { let e = seen_max.entry(format!("{t}|{p}")).or_insert(f64::NEG_INFINITY); if l > *e { *e = l; } } }
        };
        for l in m.lists.values() { for c in &l.cues { for (ch, ps) in &c.levels { look(ch, ps); } } }
        for p in m.presets.values() { for (ch, ps) in &p.levels { look(ch, ps); } }
        for p in m.subs.values() { for (ch, ps) in &p.levels { look(ch, ps); } }
        for k in m.palettes.values() { for p in k.values() { for (ch, ps) in &p.levels { look(ch, ps); } } }
    }
    let mut used_types: Vec<String> = vec![];
    for (_, c) in js_order(&m.channels) { if !c.addresses.is_empty() && !used_types.contains(&c.ty) { used_types.push(c.ty.clone()); } }
    let mut info: IndexMap<String, Info> = IndexMap::new();
    for tname in &used_types {
        let t_params: Vec<String> = m.types.get(tname).map_or(vec!["Intens".into()], |t| t.params.clone());
        let t_manuf = m.types.get(tname).map(|t| t.manuf.clone()).filter(|s| !s.is_empty());
        let pid = format!("eos.{}", slug_c(tname));
        let first = js_order(&m.channels).into_iter().map(|x| x.1).find(|c| &c.ty == tname && !c.addresses.is_empty()).unwrap();
        let pieces = &first.addresses;
        let mut used: Vec<f64> = vec![];
        for a in pieces { if a.universe == pieces[0].universe && a.address >= pieces[0].address { for i in 0..a.footprint.max(0.0) as i64 { used.push(a.address - pieces[0].address + 1.0 + i as f64); } } }
        struct S { eos: String, param: String, ch: f64, bits: u8, min: Option<f64>, max: Option<f64> }
        let (mut slots, source, footprint): (Vec<S>, String, f64);
        let known = o.layouts.get(tname);
        if let Some(k) = known {
            slots = k.params.iter().map(|(name, ch, size)| S { eos: name.clone(), param: param_name(name), ch: *ch, bits: if *size == 2.0 { 16 } else { 8 }, min: None, max: None }).collect();
            footprint = k.footprint; source = k.source.clone();
        } else {
            let dp = dmx_params(&t_params);
            let mx = used.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            if !dp.is_empty() && dp.len() == used.len() {
                slots = dp.iter().enumerate().map(|(i, name)| S { eos: name.clone(), param: param_name(name), ch: used[i], bits: 8, min: None, max: None }).collect();
                footprint = mx; source = "inferred: export parameter order on the patched slots, 8-bit".into();
            } else if dp.len() == 1 && !used.is_empty() && pieces.iter().all(|a| a.footprint == 1.0) {
                slots = vec![S { eos: dp[0].clone(), param: param_name(&dp[0]), ch: 1.0, bits: 8, min: None, max: None }]; footprint = 1.0; source = "inferred: one parameter".into();
            } else { slots = vec![]; footprint = mx; source = "unresolved".into(); }
        }
        slots.retain(|s| !IGNORE.contains(&s.eos.as_str()));
        let params0: HashSet<String> = slots.iter().map(|s| s.param.clone()).collect();
        let bicolour = params0.contains("warm") && params0.contains("cool") && !params0.contains("red");
        let (mut raw, mut alias, mut cct_pct) = (HashSet::new(), HashMap::new(), None);
        for s in slots.iter_mut() {
            if s.param == "cct" {
                let r = known.and_then(|k| k.cct).unwrap_or((2700.0, 6500.0));
                s.min = Some(r.0); s.max = Some(r.1);
                let hi = seen_max.get(&format!("{tname}|Color_Temperature"));
                if known.map_or(true, |k| k.cct.is_none()) && hi.map_or(false, |h| *h <= 100.0) { cct_pct = Some(r); }
            }
            if !PLAIN.contains(&s.param.as_str()) && seen_max.get(&format!("{tname}|{}", s.eos)).copied().unwrap_or(0.0) > 100.0 { raw.insert(s.param.clone()); }
            if !bicolour && (s.param == "warm" || s.param == "cool") { let a = format!("{}_white", s.param); alias.insert(s.param.clone(), a.clone()); s.param = a; }
        }
        let params: HashSet<String> = slots.iter().map(|s| s.param.clone()).collect();
        let slots_json: Vec<Value> = slots.iter().map(|s| { let mut o = json!({ "param": s.param, "ch": num(s.ch), "bits": s.bits }); if let Some(a) = s.min { o["min"] = num(a); } if let Some(b) = s.max { o["max"] = num(b); } o }).collect();
        let mut mode = json!({ "footprint": num(footprint), "slots": slots_json });
        if bicolour { mode["bicolour"] = json!({ "warm": 2700, "cool": 6500 }); }
        let tint_centered = tname.to_lowercase().contains("cineo_quantum");
        doc["profiles"][&pid] = json!({ "name": tname.replace('_', " ").trim(), "eos": { "type": tname, "manufacturer": t_manuf, "layout": source }, "modes": { "eos": mode } });
        super::quantum::add_modes(&mut doc["profiles"][&pid]);
        info.insert(tname.clone(), Info { pid, source, params, bicolour, tint_centered, raw, footprint, alias, cct_pct });
    }

    // ---- fixtures
    let mut slot_owner: HashMap<String, String> = HashMap::new();
    let (mut unpatched, mut outside): (Vec<f64>, Vec<String>) = (vec![], vec![]);
    let mut chans_sorted: Vec<(&String, &Chan)> = js_order(&m.channels);
    chans_sorted.sort_by(|a, b| a.1.ch.partial_cmp(&b.1.ch).unwrap_or(std::cmp::Ordering::Equal));
    let mut also_of: IndexMap<String, Vec<(f64, f64)>> = IndexMap::new();
    for (key, c) in chans_sorted {
        if c.addresses.is_empty() { unpatched.push(c.ch); continue; }
        let i = &info[&c.ty];
        let p0 = &c.addresses[0];
        let extra: Vec<(f64, f64)> = c.addresses[1..].iter().filter(|a| !(a.universe == p0.universe && a.address > p0.address && a.address + a.footprint - 1.0 <= p0.address + i.footprint - 1.0)).map(|a| (a.universe, a.address)).collect();
        if !universes.contains(&p0.universe) { outside.push(format!("{} ({}/{})", ck(c.ch), ck(p0.universe), ck(p0.address))); continue; }
        let id = key.clone();
        let label = if c.label.is_empty() { format!("{} {}", c.ty.replace('_', " "), ck(c.ch)) } else { c.label.clone() };
        let mut f = json!({ "label": label, "profile": i.pid, "mode": "eos", "space": space, "universe": num(p0.universe), "address": num(p0.address) });
        if let Some(p) = c.proportion { if p != 100.0 { f["trim"] = json!({ "intensity": num(p) }); } }
        // claim
        let fp = i.footprint;
        let mut owner: Option<String> = None;
        let mut k = p0.address;
        while k < p0.address + fp { if let Some(o) = slot_owner.get(&format!("{}/{}", ck(p0.universe), ck(k))) { if *o != id { owner = Some(o.clone()); break; } } k += 1.0; }
        if owner.is_none() { let mut k = p0.address; while k < p0.address + fp { slot_owner.insert(format!("{}/{}", ck(p0.universe), ck(k)), id.clone()); k += 1.0; } }
        if let Some(o) = owner { unmapped.push(format!("Channel {} at {}/{} overlaps channel {o}; left out", ck(c.ch), ck(p0.universe), ck(p0.address))); continue; }
        if !extra.is_empty() { f["also"] = Value::Array(extra.iter().map(|(u, a)| json!({ "universe": num(*u), "address": num(*a) })).collect()); }
        doc["fixtures"][&id] = f;
        if let Some(cv) = &c.curve { unmapped.push(format!("Channel {} ({}) uses Eos curve {cv}{}; QLX has no dimmer curves yet, so it fades linearly", ck(c.ch), label, m.curves.get(cv).map_or(String::new(), |l| format!(" \"{l}\"")))); }
        if c.proportion == Some(0.0) { notes.push(format!("Channel {} ({}) has proportion 0 % in Eos, so it never lights; kept as trim 0", ck(c.ch), label)); }
        also_of.insert(id, extra);
    }
    // Second addresses go last, so they never push a fixture's own address out.
    for (id, also) in &also_of {
        if also.is_empty() { continue; }
        let fp = info[&m.channels[id].ty].footprint;
        let mut keep: Vec<Value> = vec![];
        for (au, aa) in also {
            let mut o: Option<String> = None;
            let mut i = *aa;
            while i < aa + fp { if let Some(x) = slot_owner.get(&format!("{}/{}", ck(*au), ck(i))) { if x != id { o = Some(x.clone()); break; } } i += 1.0; }
            if let Some(o) = o { unmapped.push(format!("Channel {id}: second address {}/{} overlaps channel {o}; left out", ck(*au), ck(*aa))); continue; }
            if !universes.contains(au) { unmapped.push(format!("Channel {id}: second address {}/{} is outside the space's universes; left out", ck(*au), ck(*aa))); continue; }
            let mut i = *aa;
            while i < aa + fp { slot_owner.insert(format!("{}/{}", ck(*au), ck(i)), id.clone()); i += 1.0; }
            keep.push(json!({ "universe": num(*au), "address": num(*aa) }));
        }
        if keep.is_empty() { doc["fixtures"][id.as_str()].as_object_mut().unwrap().shift_remove("also"); } else { doc["fixtures"][id.as_str()]["also"] = Value::Array(keep); }
    }
    if !unpatched.is_empty() {
        unpatched.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        notes.push(format!("{} channel(s) in the patch have no address and were left out: {}", unpatched.len(), unpatched.iter().map(|c| ck(*c)).collect::<Vec<_>>().join(", ")));
    }
    if !outside.is_empty() { unmapped.push(format!("{} channel(s) patched outside universes 1, 2, 3, 4: {}", outside.len(), outside.join(", "))); }
    let mut by_type: HashMap<String, Vec<String>> = HashMap::new();
    for (id, _) in super::import_station::js_entries(&doc["fixtures"]) { by_type.entry(m.channels[&id].ty.clone()).or_default().push(id); }
    for (t, i) in &info {
        if i.source == "unresolved" {
            let n = dmx_params(&m.types.get(t).map_or(vec!["Intens".into()], |x| x.params.clone())).len();
            let ids = by_type.get(t).cloned().unwrap_or_default();
            unmapped.push(format!("Fixture type {t} ({} patched: {}): the export has no DMX layout for it and its {n} parameters don't fit its {} patched slots, so its footprint is reserved and nothing is sent", ids.len(), ids.join(", "), ck(i.footprint)));
        }
    }

    let mut cx = Cx { m, doc, info, dropped: IndexMap::new(), specials: IndexMap::new(), kept: 0, inlined: 0 };

    // ---- groups
    let mut gs: Vec<&EGroup> = js_order(&m.groups).into_iter().map(|x| x.1).collect();
    gs.sort_by(|a, b| cue_sort(&a.id, &b.id));
    for gr in gs {
        let members: Vec<String> = gr.chans.iter().map(|c| ck(*c)).filter(|c| truthy(&cx.doc["fixtures"][c.as_str()])).collect();
        let id = format!("g{}", gr.id);
        if members.is_empty() { unmapped.push(format!("Group {} \"{}\": none of its channels is patched; left out", gr.id, gr.label)); continue; }
        let mut gv = json!({ "name": if gr.label.is_empty() { format!("Group {}", gr.id) } else { gr.label.clone() } });
        if is_int_id(&gr.id) { gv["number"] = num(nf(&gr.id)); }
        gv["members"] = json!(members);
        cx.doc["groups"][&id] = gv;
        let gone = gr.chans.len() - members.len();
        if gone > 0 { notes.push(format!("Group {} \"{}\": {gone} of its {} channels are not patched and were left out", gr.id, gr.label, gr.chans.len())); }
    }

    // ---- palettes and presets
    let mut empty_pal: Vec<String> = vec![];
    for (kind, pal) in [("CP", Some("color")), ("IP", Some("intensity")), ("FP", None), ("BP", None)] {
        let mut ps: Vec<&Target> = js_order(&m.palettes[kind]).into_iter().map(|x| x.1).collect();
        ps.sort_by(|a, b| cue_sort(&a.id, &b.id));
        for p in ps {
            let mut values = Map::new();
            for (ch, per) in &p.levels { if let Some(v) = cx.convert(ch, per) { if !v.is_empty() { values.insert(ch.clone(), Value::Object(v.into_iter().map(|(k, x)| (k, num(x))).collect())); } } }
            if values.is_empty() { empty_pal.push(format!("{kind} {}{}", p.id, if p.label.is_empty() { String::new() } else { format!(" \"{}\"", p.label) })); continue; }
            let Some(pal) = pal else { unmapped.push(format!("{kind} {} \"{}\": focus and beam palettes are not carried yet", p.id, p.label)); continue };
            let mut pv = json!({ "name": if p.label.is_empty() { format!("{kind} {}", p.id) } else { p.label.clone() }, "palette": pal });
            if is_int_id(&p.id) { pv["number"] = num(nf(&p.id)); }
            pv["values"] = Value::Object(values);
            cx.doc["presets"][&format!("{}{}", kind.to_lowercase(), p.id)] = pv;
        }
    }
    let mut prs: Vec<&Target> = js_order(&m.presets).into_iter().map(|x| x.1).collect();
    prs.sort_by(|a, b| cue_sort(&a.id, &b.id));
    for p in prs {
        let mut values = Map::new();
        for (ch, per) in &p.levels { if let Some(v) = cx.convert(ch, per) { if !v.is_empty() { values.insert(ch.clone(), Value::Object(v.into_iter().map(|(k, x)| (k, num(x))).collect())); } } }
        if values.is_empty() { empty_pal.push(format!("Preset {}{}", p.id, if p.label.is_empty() { String::new() } else { format!(" \"{}\"", p.label) })); continue; }
        let mut pv = json!({ "name": if p.label.is_empty() { format!("Preset {}", p.id) } else { p.label.clone() } });
        if is_int_id(&p.id) { pv["number"] = num(nf(&p.id)); }
        pv["values"] = Value::Object(values);
        cx.doc["presets"][&format!("pr{}", p.id)] = pv;
    }
    if !empty_pal.is_empty() { notes.push(format!("{} palette(s)/preset(s) hold nothing for a patched fixture and were left out: {}", empty_pal.len(), empty_pal.join(", "))); }

    // ---- home palette
    {
        let (mut profiles, mut values) = (Map::new(), Map::new());
        let white_cp: Vec<&Target> = js_order(&m.palettes["CP"]).into_iter().map(|x| x.1).filter(|p| { let l = p.label.to_lowercase(); l.contains("5600") || l.contains("daylight") || l.contains("studio") }).collect();
        let infos: Vec<(String, String, bool, bool, Option<(f64, f64)>)> = cx.info.iter().map(|(t, i)| (t.clone(), i.pid.clone(), i.params.contains("cct"), i.bicolour, i.cct_pct)).collect();
        for (t, pid, has_cct, bicolour, cct_pct) in infos {
            if !(has_cct || bicolour) { continue; }
            let mut seen: Vec<(f64, Vec<String>)> = vec![];
            let k_of = |x: f64| match cct_pct { Some((a, b)) => round(a + (x / 100.0) * (b - a), 3), None => x };
            if let Some((a, b)) = cct_pct { notes.push(format!("{t}: colour temperature is a percentage in Eos (no kelvin calibration); mapped onto {}-{} K so the DMX matches. Set the real range in the profile.", ck(a), ck(b))); }
            for p in &white_cp {
                for (ch, per) in &p.levels {
                    if m.channels.get(ch).map_or(false, |c| c.ty == t) {
                        let lvl = per.get("Color_Temperature").and_then(|v| v.level);
                        if lvl.map_or(false, |l| l > 0.0) || (cct_pct.is_some() && lvl == Some(0.0)) {
                            let k = k_of(lvl.unwrap());
                            let tag = format!("CP {} \"{}\"", p.id, p.label);
                            match seen.iter_mut().find(|(x, _)| *x == k) { Some(e) => e.1.push(tag), None => seen.push((k, vec![tag])) }
                        }
                    }
                }
            }
            let mut best: Option<&(f64, Vec<String>)> = None;
            for e in &seen { if best.map_or(true, |b| e.1.len() > b.1.len()) { best = Some(e); } }
            profiles.insert(pid, json!({ "cct": num(best.map_or(5600.0, |b| b.0)) }));
        }
        let home_pr = js_order(&m.presets).into_iter().map(|x| x.1).find(|p| p.label.trim().eq_ignore_ascii_case("home"));
        if let Some(h) = home_pr {
            for (ch, per) in &h.levels {
                let Some(mut v) = cx.convert(ch, per) else { continue };
                v.shift_remove("intensity");
                if !v.is_empty() { values.insert(ch.clone(), Value::Object(v.into_iter().map(|(k, x)| (k, num(x))).collect())); }
            }
        }
        let mut p = json!({ "name": format!("{} home", o.space_name), "profiles": profiles });
        if !values.is_empty() { p["values"] = Value::Object(values); }
        cx.doc["presets"][&format!("{space}.home")] = p;
    }

    // ---- cues -> looks and overlays
    let patched = super::import_station::js_entries(&cx.doc["fixtures"]).len() as f64;
    let mut lists: Vec<&CList> = js_order(&m.lists).into_iter().map(|x| x.1).collect();
    lists.sort_by(|a, b| cue_sort(&a.id, &b.id));
    for l in lists {
        let mut tags = vec![format!("list:{}", l.id)];
        if !l.label.is_empty() { tags.push(l.label.clone()); }
        let tracked = track_list(l);
        for c in &l.cues {
            let st = &tracked[&c.num];
            let own = !c.levels.is_empty();
            let nfix = st.keys().filter(|ch| truthy(&cx.doc["fixtures"][ch.as_str()])).count() as f64;
            if nfix == 0.0 || (!own && c.label.is_empty()) { continue; }
            let base = c.all_fade || nfix / patched >= 0.8;
            let set = cx.build_set(st, base);
            let lid = format!("c{}-{}", l.id, c.num);
            let name = if !c.label.is_empty() { c.label.clone() } else { format!("{} {}", if l.label.is_empty() { format!("List {}", l.id) } else { l.label.clone() }, c.num) };
            let timing = timing_of(c);
            let src = format!("Eos cue {}/{}", l.id, c.num);
            if base {
                let mut lk = json!({ "name": name, "space": space });
                if let Some(t) = timing { lk["timing"] = t; }
                lk["tags"] = json!(tags); lk["source"] = json!(src); lk["set"] = Value::Object(set);
                cx.doc["looks"][&lid] = lk;
            } else {
                let up = c.time.unwrap_or(0.0);
                cx.doc["overlays"][&lid] = json!({ "name": name, "space": space, "merge": "ltp", "exclusive": format!("list{}", l.id), "in": num(up), "out": num(c.down_time.unwrap_or(up)), "tags": tags, "source": src, "set": Value::Object(set) });
            }
        }
    }

    // ---- named looks (macros and labelled presets chosen in the import)
    for (id, n) in &o.looks {
        let mut st: CLevels = IndexMap::new();
        let mut srcs: Vec<String> = vec![];
        for rf in &n.palettes {
            let t = rf.trim();
            let kind: String = t.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_uppercase();
            let pid = t[kind.len()..].trim();
            let p = if kind == "PR" { m.presets.get(pid) } else { m.palettes.get(kind.as_str()).and_then(|k| k.get(pid)) };
            let Some(p) = p else { unmapped.push(format!("Named look {id}: no {rf} in the export")); continue };
            for (ch, per) in &p.levels { let e = st.entry(ch.clone()).or_default(); for (k, v) in per { e.insert(k.clone(), v.clone()); } }
            srcs.push(t.to_string());
        }
        if let Some(gid) = &n.group {
            match m.groups.get(gid) {
                None => unmapped.push(format!("Named look {id}: no group {gid} in the export")),
                Some(gr) => { let keep: HashSet<String> = gr.chans.iter().map(|c| ck(*c)).collect(); st.retain(|ch, _| keep.contains(ch)); srcs.push(format!("group {gid}")); }
            }
        }
        if st.is_empty() { unmapped.push(format!("Named look {id}: nothing to build it from")); continue; }
        if truthy(&cx.doc["looks"][id.as_str()]) || truthy(&cx.doc["overlays"][id.as_str()]) { unmapped.push(format!("Named look {id}: id taken by an imported cue")); continue; }
        let set = cx.build_set(&st, true);
        cx.doc["looks"][id.as_str()] = json!({ "name": if n.name.is_empty() { id.clone() } else { n.name.clone() }, "space": space, "timing": { "intensity": num(n.fade), "color": num(n.fade), "other": num(n.fade) },
            "tags": ["operator"], "source": format!("Eos {}", if srcs.is_empty() { "blackout".to_string() } else { srcs.join(" + ") }), "set": Value::Object(set) });
    }

    // ---- subs
    let mut subs: Vec<&Sub> = js_order(&m.subs).into_iter().map(|x| x.1).collect();
    subs.sort_by(|a, b| cue_sort(&a.id, &b.id));
    for s in subs {
        if s.mode.to_lowercase().contains("inh") { unmapped.push(format!("Sub {} \"{}\" is inhibitive; QLX has no inhibitive layer, so it is not carried", s.id, s.label)); continue; }
        let mut set = Map::new();
        for (ch, per) in &s.levels {
            if let Some(v) = cx.convert_refs(ch, per) { if !v.is_empty() { set.insert(ch.clone(), Value::Object(v.into_iter().map(|(q, x)| (q, match x { RV::N(x) => num(x), RV::P(p) => json!({ "preset": p }) })).collect())); } }
        }
        if set.is_empty() { continue; }
        cx.doc["overlays"][&format!("sub{}", s.id)] = json!({ "name": format!("Sub {}{}", s.id, if s.label.is_empty() { String::new() } else { format!(": {}", s.label) }), "space": space, "merge": "htp", "in": 0, "out": 0, "tags": ["sub"], "source": format!("Eos sub {}", s.id), "set": Value::Object(set) });
    }
    notes.push("No work-light group named, so SAFE does nothing in this show".into());

    // ---- what does not carry
    for e in &m.events {
        unmapped.push(format!("Show control event {} \"{}\"{}{}: QLX has no clock triggers yet", e.id, e.label, if e.time.is_empty() { String::new() } else { format!(" at {} {}", e.time, e.date) }, if e.action.is_empty() { String::new() } else { format!(" runs {}", e.action) }));
    }
    for (k, n) in &cx.dropped { unmapped.push(format!("{n} value(s) of {} dropped: the profile has no such parameter", k.replacen('|', " ", 1))); }
    for (k, n) in &cx.specials { notes.push(format!("{n} value(s) of {} are Eos special values (below 0); left at home", k.replacen('|', " ", 1))); }
    if cx.inlined > 0 { notes.push(format!("{} palette references kept as references; {} written as plain values (the palette was not carried or holds another value there)", cx.kept, cx.inlined)); }
    for (k, v) in &m.other {
        let shown: Vec<String> = v.iter().take(8).map(|(id, l)| if l.is_empty() { id.clone() } else { l.clone() }).collect();
        notes.push(format!("{k}: {} in the show ({}{}), not carried", v.len(), shown.join(", "), if v.len() > 8 { ", ..." } else { "" }));
    }
    for p in &m.problems { unmapped.push(p.clone()); }
    Ok((cx.doc, ConvReport { notes, unmapped }))
}

// ---------------------------------------------------------------- readEosShow
fn skip_preset(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    if l == "home" || ["test", "delet", "copy", "scratch"].iter().any(|k| l.contains(k)) { return true; }
    let mut run = String::new();
    let mut words: Vec<String> = vec![];
    for c in l.chars() { if c.is_ascii_alphanumeric() || c == '_' { run.push(c); } else if !run.is_empty() { words.push(std::mem::take(&mut run)); } }
    if !run.is_empty() { words.push(run); }
    if words.iter().any(|w| w == "old") { return true; }
    let b = l.as_bytes();
    (1..b.len().saturating_sub(1)).any(|i| b[i] == b'/' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit())
}

struct Suggest { id: String, name: String, palettes: Vec<String>, group: Option<String>, fade: Option<f64>, from: String, pick: bool }

pub fn read_eos_show(buf: &[u8], options: &Value, current: &Value, name: &str, asc_file: Option<(&str, &[u8])>) -> Result<Imported, String> {
    let m = read_eos_csv(utf8(buf).strip_prefix('\u{feff}').unwrap_or(&utf8(buf)));
    if m.channels.is_empty() { return Err(format!("{name}: no patched channels in this Eos CSV export (export it with the patch)")); }
    let asc_text = asc_file.map(|(_, b)| latin1(b));
    let ascii = asc_text.as_deref().map(parse_show);
    let sid = target_space(options, current);
    let macro_groups = truthy(&options["macroGroups"]);
    let macros = asc_text.as_deref().map(eos_macros);
    let mut taken: HashSet<String> = HashSet::new();
    let mut suggest: Vec<Suggest> = vec![];
    let mut add = |l: MLook, pick: bool, suggest: &mut Vec<Suggest>| {
        let mut id = plain_slug(&l.name);
        if taken.contains(&id) { id = format!("{id}_{}", plain_slug(&l.from)); }
        taken.insert(id.clone());
        suggest.push(Suggest { id, name: l.name, palettes: l.palettes, group: l.group, fade: l.fade, from: l.from, pick });
    };
    if let Some(mc) = &macros { for l in macro_looks(mc, macro_groups) { add(l, true, &mut suggest); } }
    let named: HashSet<String> = suggest.iter().map(|l| l.name.trim().to_lowercase()).collect();
    for (_, p) in js_order(&m.presets) {
        if !p.label.is_empty() && !p.levels.is_empty() {
            let pick = !skip_preset(&p.label) && !p.id.contains('.') && !named.contains(&p.label.trim().to_lowercase());
            add(MLook { name: p.label.clone(), palettes: vec![format!("PR {}", p.id)], group: None, fade: None, from: format!("preset {}", p.id) }, pick, &mut suggest);
        }
    }
    let picked: Vec<String> = match options["looks"].as_array() {
        Some(a) => { let mut v: Vec<String> = vec![]; for x in a { let s = js_str(x); if !v.contains(&s) { v.push(s); } } v }
        None => suggest.iter().filter(|l| l.pick).map(|l| l.id.clone()).collect(),
    };
    let mut looks: IndexMap<String, LookOpt> = IndexMap::new();
    for l in &suggest { if picked.contains(&l.id) { looks.insert(l.id.clone(), LookOpt { name: l.name.clone(), palettes: l.palettes.clone(), group: l.group.clone(), fade: l.fade.unwrap_or(3.0) }); } }
    let cur_name = &current["spaces"][&sid]["name"];
    let space_name = if truthy(cur_name) { js_str(cur_name) } else if truthy(&options["spaceName"]) { js_str(&options["spaceName"]) } else { sid.clone() };
    let layouts = match (&ascii, asc_file) { (Some(a), Some((n, _))) => ascii_layouts(a, &format!("USITT ASCII export ({n})")), _ => HashMap::new() };
    let doc_name = match &ascii { Some(a) if !a.title.is_empty() => a.title.clone(), _ => match name.rfind('.') { Some(i) if i > 0 || name.starts_with('.') => name[..i].to_string(), _ => name.to_string() } };
    let (mut doc, report) = eos_to_qlx(&m, &Opts { space: sid.clone(), space_name, name: doc_name, layouts, looks, file_name: name })?;
    if truthy(&doc["homePalette"]) { let hp = doc["homePalette"].clone(); doc["spaces"][&sid]["homePalette"] = hp; doc.as_object_mut().unwrap().shift_remove("homePalette"); }
    let group_of = |gid: &str| match m.groups.get(gid) { Some(gr) => format!("group {gid} {} ({} ch)", gr.label.to_uppercase(), gr.chans.len()), None => format!("group {gid}") };
    let count = |k: &str| doc[k].as_object().map_or(0, |o| o.len());
    let title = ascii.as_ref().map(|a| a.title.clone()).unwrap_or_default();
    let mut lines = vec![
        format!("Eos show \"{}\": {} fixtures, {} groups, {} palettes and presets", if title.is_empty() { name.to_string() } else { title.clone() }, count("fixtures"), count("groups"), count("presets")),
        format!("Into space {}: {} looks, {} overlays (cues and the looks picked below)", sid.to_uppercase(), count("looks"), count("overlays")),
    ];
    if ascii.is_none() { lines.push("No ASCII export with it: DMX layouts inferred from the CSV, no macros. Choose the .asc with the .csv for both.".into()); }
    lines.extend(report.notes);
    lines.extend(report.unmapped.into_iter().filter(|u| !u.starts_with("Macros:") && !u.starts_with("Effects")));
    let mut group_list: Vec<String> = vec![];
    if let Some(mc) = &macros { for l in macro_looks(mc, true) { if let Some(gid) = l.group { if !group_list.contains(&gid) { group_list.push(gid); } } } }
    let macro_group_list: Vec<String> = group_list.iter().map(|g| group_of(g)).collect();
    let mut out = Imported::new(doc, lines);
    out.spaces = vec![sid.clone()];
    out.title = title;
    out.asc = asc_text;
    out.options = json!({
        "space": sid,
        "looks": suggest.iter().map(|l| { let mut o = json!({ "id": l.id, "name": l.name, "from": l.from, "palettes": l.palettes }); if let Some(g) = &l.group { o["group"] = json!(g); } o }).collect::<Vec<_>>(),
        "picked": picked.iter().filter(|id| suggest.iter().any(|l| &l.id == *id)).collect::<Vec<_>>(),
        "macroGroups": macro_groups, "macroGroupList": macro_group_list,
    });
    Ok(out)
}
