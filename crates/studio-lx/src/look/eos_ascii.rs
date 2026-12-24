//! Eos / USITT ASCII show reader (port of `src/eos-ascii.js` and `readEos` in `importers.js`): parses an Eos "USITT
//! ASCII" export, renders cues through each fixture's personality to DMX, and builds a station-format space (patch,
//! fixture types, groups with their Eos numbers, looks from cues, palettes) that `import_station` turns into a show.
//! Hits/effects, CCT maps, layered looks and work lights are tool-only (the map file) and are not part of QLX IMPORT.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::{json, Map, Value};

use super::import::{latin1, slug as plain_slug, target_space, Imported};
use super::import_station::show_from_station;
use crate::util::{js_round, num, to_num, truthy};
use qlx_cli::util::{js_num, js_str};

fn n(s: &str) -> f64 { to_num(&Value::String(s.to_string())) }
fn ck(x: f64) -> String { js_num(x) }
fn round1(x: f64) -> f64 { js_round(x * 10.0) / 10.0 }

fn array_index(k: &str) -> Option<u64> {
    if k == "0" || (!k.is_empty() && !k.starts_with('0') && k.bytes().all(|c| c.is_ascii_digit())) { k.parse().ok().filter(|n| *n < 4_294_967_295) } else { None }
}
/// Object key order in JavaScript: whole numbers ascending, then the rest as inserted.
pub fn js_order<T>(m: &IndexMap<String, T>) -> Vec<(&String, &T)> {
    let (mut nums, rest): (Vec<_>, Vec<_>) = m.iter().partition(|(k, _)| array_index(k).is_some());
    nums.sort_by_key(|(k, _)| array_index(k).unwrap());
    nums.into_iter().chain(rest).collect()
}

// ---------------------------------------------------------------- model
pub type Vals = IndexMap<String, IndexMap<String, String>>;
pub type Levels = IndexMap<String, f64>;

pub struct Param { pub cat: f64, pub name: String }
pub struct PSlot { pub lo: f64, pub hi: f64, pub min: f64, pub max: f64 }
pub struct PChan { pub param: f64, pub size: f64, pub off: f64, pub lsb: f64, pub home: f64, pub slots: Vec<PSlot> }
pub struct Pers { pub id: String, pub multi_part: bool, pub manuf: String, pub model: String, pub footprint: f64, pub chans: Vec<PChan>, pub virtual_int: bool }
pub struct Fix { pub chan: f64, pub pers: String, pub addr: f64, pub label: String, pub proportion: f64 }
pub struct Pal { pub label: String, pub values: Vals, pub type_chans: Vec<f64> }
pub struct Preset { pub label: String, pub levels: Levels, pub values: Vals }
pub struct EGroup { pub id: String, pub label: String, pub chans: Vec<f64> }
pub struct Cue { pub num: String, pub label: String, pub up: Option<f64>, pub levels: Levels, pub values: Vals }
pub struct List { pub id: String, pub label: String, pub cues: Vec<Cue> }
#[derive(Default)]
pub struct EosShow {
    pub title: String,
    pub software: String,
    pub params: IndexMap<String, Param>,
    pub personalities: IndexMap<String, Pers>,
    pub patch: IndexMap<String, Fix>,
    pub palettes: HashMap<&'static str, IndexMap<String, Pal>>,
    pub presets: IndexMap<String, Preset>,
    pub groups: IndexMap<String, EGroup>,
    pub lists: IndexMap<String, List>,
    pub effects: IndexMap<String, ()>,
}

// ---------------------------------------------------------------- parsing
struct Line { key: String, rest: String }
struct Rec { key: String, args: Vec<String>, lines: Vec<Line> }

fn records(text: &str) -> Vec<Rec> {
    let mut out: Vec<Rec> = vec![];
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if raw.trim().is_empty() || raw.starts_with('!') { continue; }
        if raw.chars().next().map_or(false, |c| !c.is_whitespace()) {
            let mut it = raw.split_whitespace();
            let key = it.next().unwrap_or("").to_string();
            out.push(Rec { key, args: it.map(String::from).collect(), lines: vec![] });
        } else if let Some(cur) = out.last_mut() {
            let t = raw.trim();
            match t.find(|c: char| c.is_whitespace()) {
                None => cur.lines.push(Line { key: t.to_string(), rest: String::new() }),
                Some(sp) => cur.lines.push(Line { key: t[..sp].to_string(), rest: t[sp..].trim().to_string() }),
            }
        }
    }
    out
}

fn text_of(r: &Rec) -> String { r.lines.iter().filter(|l| l.key == "Text").map(|l| l.rest.as_str()).collect::<Vec<_>>().join(" ").trim().to_string() }

fn tok(v: &[&str], i: usize) -> f64 { v.get(i).map_or(f64::NAN, |s| n(s)) }

/// "101 1@0 12@255 7@CP901" -> (101, {1:'0', 12:'255', 7:'CP901'})
fn param_line(rest: &str) -> (f64, IndexMap<String, String>) {
    let mut it = rest.split_whitespace();
    let chan = n(it.next().unwrap_or(""));
    let mut vals = IndexMap::new();
    for p in it { if let Some(at) = p.find('@').filter(|a| *a > 0) { vals.insert(p[..at].to_string(), p[at + 1..].to_string()); } }
    (chan, vals)
}
fn add_vals(into: &mut Vals, rest: &str) {
    let (c, v) = param_line(rest);
    let e = into.entry(ck(c)).or_default();
    for (k, x) in v { e.insert(k, x); }
}
/// "Chan 121@H66 4001@He6" -> {121: 102, 4001: 230}
fn chan_line(rest: &str, into: &mut Levels) {
    for p in rest.split_whitespace() {
        let Some((a, b)) = p.split_once('@') else { continue };
        if a.is_empty() || !a.bytes().all(|c| c.is_ascii_digit() || c == b'.') { continue; }
        let v = if let Some(h) = b.strip_prefix('H').filter(|h| h.len() == 2 && h.bytes().all(|c| c.is_ascii_hexdigit())) {
            i64::from_str_radix(h, 16).unwrap_or(0) as f64
        } else if !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()) {
            js_round(n(b) * 2.55)
        } else { continue };
        into.insert(ck(n(a)), v);
    }
}

pub fn parse_show(text: &str) -> EosShow {
    let mut show = EosShow::default();
    for k in ["CP", "IP", "FP", "BP"] { show.palettes.insert(k, IndexMap::new()); }
    for line in text.split('\n').take(40) {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(r) = line.strip_prefix("$$Title ") { show.title = r.trim().to_string(); }
        if let Some(r) = line.strip_prefix("$$Software Version ") { show.software = r.trim().to_string(); }
    }
    let mut cur_list: Option<String> = None;
    for r in records(text) {
        let a0 = r.args.first().cloned().unwrap_or_default();
        match r.key.as_str() {
            "$ParamType" => { show.params.insert(a0, Param { cat: n(r.args.get(1).map_or("", |s| s)), name: r.args.iter().skip(2).cloned().collect::<Vec<_>>().join(" ") }); }
            "$Personality" => {
                let mut p = Pers { id: a0.clone(), multi_part: false, manuf: String::new(), model: String::new(), footprint: 0.0, chans: vec![], virtual_int: false };
                for l in &r.lines {
                    match l.key.as_str() {
                        "$$Manuf" => p.manuf = l.rest.clone(),
                        "$$Model" => p.model = l.rest.clone(),
                        "$$Footprint" => p.footprint = n(&l.rest),
                        "$$VirtualInt" => p.virtual_int = true,
                        "$$PersPart" => p.multi_part = true,
                        "$$PersChan" => { let v: Vec<&str> = l.rest.split_whitespace().collect(); p.chans.push(PChan { param: tok(&v, 0), size: tok(&v, 1), off: tok(&v, 2), lsb: tok(&v, 3), home: tok(&v, 4), slots: vec![] }); }
                        "$$PersSlot" => if let Some(c) = p.chans.last_mut() { let v: Vec<&str> = l.rest.split_whitespace().collect(); c.slots.push(PSlot { lo: tok(&v, 0), hi: tok(&v, 1), min: tok(&v, 3), max: tok(&v, 4) }); },
                        _ => {}
                    }
                }
                show.personalities.insert(a0, p);
            }
            "$Patch" => {
                let v: Vec<f64> = r.args.iter().map(|s| n(s)).collect();
                let g = |i: usize| v.get(i).copied().unwrap_or(f64::NAN);
                let part = g(4);
                if part != 0.0 && !part.is_nan() && part != 1.0 { continue; }
                let prop = r.lines.iter().find(|l| l.key == "$$Proportion");
                show.patch.insert(ck(g(0)), Fix { chan: g(0), pers: ck(g(1)), addr: g(2), label: text_of(&r), proportion: prop.map_or(1.0, |l| n(&l.rest) / 100.0) });
            }
            "$ColorPalette" | "$IntensPalette" | "$FocusPalette" | "$BeamPalette" => {
                let kind = match r.key.as_str() { "$ColorPalette" => "CP", "$IntensPalette" => "IP", "$FocusPalette" => "FP", _ => "BP" };
                let mut pal = Pal { label: text_of(&r), values: IndexMap::new(), type_chans: vec![] };
                for l in &r.lines {
                    if l.key == "$$Param" { add_vals(&mut pal.values, &l.rest); }
                    if l.key == "$$TypeChanList" { pal.type_chans.extend(l.rest.split_whitespace().map(n)); }
                }
                show.palettes.get_mut(kind).unwrap().insert(a0, pal);
            }
            "Group" | "Sub" => {
                let mut pr = Preset { label: text_of(&r), levels: IndexMap::new(), values: IndexMap::new() };
                for l in &r.lines {
                    if l.key == "Chan" { chan_line(&l.rest, &mut pr.levels); }
                    if l.key == "$$Param" { add_vals(&mut pr.values, &l.rest); }
                }
                if r.key == "Group" { show.presets.insert(a0, pr); }
            }
            "$Group" => {
                let mut chans = vec![];
                for l in &r.lines { if l.key == "$$ChanList" { chans.extend(l.rest.split_whitespace().map(n)); } }
                show.groups.insert(a0.clone(), EGroup { id: a0, label: text_of(&r), chans });
            }
            "$CueList" => {
                show.lists.insert(a0.clone(), List { id: a0.clone(), label: text_of(&r), cues: vec![] });
                cur_list = Some(a0);
            }
            "Cue" => {
                let list_id = r.args.get(1).cloned().unwrap_or_default();
                let mut cue = Cue { num: a0, label: text_of(&r), up: None, levels: IndexMap::new(), values: IndexMap::new() };
                for l in &r.lines {
                    match l.key.as_str() {
                        "Up" => cue.up = Some(n(l.rest.split_whitespace().next().unwrap_or(""))),
                        "Chan" => chan_line(&l.rest, &mut cue.levels),
                        "$$Param" => add_vals(&mut cue.values, &l.rest),
                        _ => {}
                    }
                }
                show.lists.entry(list_id.clone()).or_insert_with(|| List { id: list_id, label: String::new(), cues: vec![] }).cues.push(cue);
            }
            "$Effect" => { show.effects.insert(a0, ()); }
            _ => {}
        }
    }
    let _ = cur_list;
    for l in show.lists.values_mut() { l.cues.sort_by(|a, b| n(&a.num).partial_cmp(&n(&b.num)).unwrap_or(std::cmp::Ordering::Equal)); }
    show
}

// ---------------------------------------------------------------- rendering
const EMITTERS: [f64; 14] = [12.0, 13.0, 14.0, 48.0, 50.0, 51.0, 52.0, 53.0, 384.0, 385.0, 386.0, 18241.0, 20675.0, 63255.0];
fn universe_of(addr: f64) -> f64 { ((addr - 1.0) / 512.0).floor() + 1.0 }
fn slot_of(addr: f64) -> f64 { ((addr - 1.0) % 512.0) + 1.0 }

fn is_num_pat(s: &str) -> bool {
    let mut it = s.splitn(2, '.');
    let a = it.next().unwrap_or("");
    let b = it.next();
    !a.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.map_or(true, |b| !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()))
}
/// `^[a-z]?(\d+(?:\.\d+)?)$`
fn num_ref(raw: &str) -> Option<f64> {
    let s = match raw.chars().next() { Some(c) if c.is_ascii_lowercase() => &raw[1..], _ => raw };
    if is_num_pat(s) { Some(n(s)) } else { None }
}

pub type Tracked = IndexMap<String, IndexMap<String, f64>>;

pub struct Renderer<'a> {
    pub show: &'a EosShow,
    warn: Vec<String>,
    cache: HashMap<String, Tracked>,
}
pub struct AddrInfo { pub chan: f64, pub param: f64, pub intensity_like: bool }

impl<'a> Renderer<'a> {
    pub fn new(show: &'a EosShow) -> Self { Renderer { show, warn: vec![], cache: HashMap::new() } }
    pub fn warnings(&self) -> Vec<String> { self.warn.clone() }
    fn warn_add(&mut self, w: String) { if !self.warn.contains(&w) { self.warn.push(w); } }

    pub fn resolve(&mut self, raw: Option<&str>, chan: f64, param: f64, depth: u32) -> Option<f64> {
        let raw = raw?;
        if let Some(v) = num_ref(raw) { return Some(v); }
        let kinds = ["CP", "IP", "FP", "BP", "PR"];
        let m = kinds.iter().find_map(|k| raw.strip_prefix(k).filter(|r| is_num_pat(r)).map(|r| (*k, r.to_string())));
        let Some((kind, nstr)) = m.filter(|_| depth <= 4) else { self.warn_add(format!("value {raw}")); return None };
        let (ckey, pkey) = (ck(chan), ck(param));
        if kind == "PR" {
            let Some(pr) = self.show.presets.get(&nstr) else { self.warn_add(format!("missing preset {nstr}")); return None };
            if param == 1.0 { if let Some(l) = pr.levels.get(&ckey) { return Some(*l); } }
            let v = pr.values.get(&ckey).and_then(|m| m.get(&pkey)).cloned();
            return self.resolve(v.as_deref(), chan, param, depth + 1);
        }
        let Some(pal) = self.show.palettes[kind].get(&nstr) else { self.warn_add(format!("missing palette {kind}{nstr}")); return None };
        let mut v = pal.values.get(&ckey).and_then(|m| m.get(&pkey)).cloned();
        if v.is_none() {
            let pers = self.show.patch.get(&ckey).map(|f| &f.pers);
            let twin = pal.type_chans.iter().find(|c| self.show.patch.get(&ck(**c)).map(|f| &f.pers) == pers && pal.values.get(&ck(**c)).and_then(|m| m.get(&pkey)).is_some());
            v = twin.and_then(|c| pal.values.get(&ck(*c)).and_then(|m| m.get(&pkey)).cloned());
        }
        self.resolve(v.as_deref(), chan, param, depth + 1)
    }

    /// Track parameter values through a list up to (and including) the cue.
    pub fn tracked_values(&mut self, list_id: &str, num_s: &str) -> Tracked {
        let key = format!("{list_id}/{num_s}");
        if let Some(c) = self.cache.get(&key) { return c.clone(); }
        let show = self.show;
        let mut state: Tracked = IndexMap::new();
        if let Some(list) = show.lists.get(list_id) {
            for cue in &list.cues {
                for (c, vals) in js_order(&cue.values) {
                    for (p, raw) in js_order(vals) {
                        if let Some(v) = self.resolve(Some(raw), n(c), n(p), 0) { state.entry(c.clone()).or_default().insert(p.clone(), v); }
                    }
                }
                self.cache.insert(format!("{list_id}/{}", cue.num), state.clone());
                if cue.num == num_s { break; }
            }
        }
        self.cache.get(&key).cloned().unwrap_or(state)
    }

    /// levels: chan -> 0-255 intensity. values: chan -> {param: value}. Returns "u/slot" -> dmx 0-255.
    pub fn to_dmx(&mut self, levels: &Levels, values: &Tracked) -> IndexMap<String, f64> {
        let show = self.show;
        let mut out: IndexMap<String, f64> = IndexMap::new();
        for (_, fix) in js_order(&show.patch) {
            if fix.addr == 0.0 || fix.addr.is_nan() { continue; }
            let Some(pers) = show.personalities.get(&fix.pers) else { self.warn_add(format!("personality {} missing for channel {}", fix.pers, ck(fix.chan))); continue };
            let level = levels.get(&ck(fix.chan)).copied().unwrap_or(0.0) * fix.proportion;
            let vals = values.get(&ck(fix.chan));
            for pc in &pers.chans {
                let mut v;
                if pc.param == 1.0 { v = level; } else {
                    v = vals.and_then(|m| m.get(&ck(pc.param))).copied().unwrap_or(pc.home);
                    if pers.virtual_int && (EMITTERS.contains(&pc.param) || show.params.get(&ck(pc.param)).map_or(false, |p| p.cat == 1.0)) { v = v * level / 255.0; }
                }
                let mut put = |addr: f64, x: f64| {
                    let x = if x.is_nan() { x } else { x.max(0.0).min(255.0) };
                    out.insert(format!("{}/{}", ck(universe_of(addr)), ck(slot_of(addr))), x);
                };
                if pc.size == 2.0 {
                    let full = if pc.param == 1.0 { js_round(v / 255.0 * 65535.0) } else { js_round(v) };
                    let fi = (full as i64) as i32;
                    put(fix.addr + pc.off - 1.0, (fi >> 8) as f64);
                    if pc.lsb != 0.0 && !pc.lsb.is_nan() { put(fix.addr + pc.lsb - 1.0, (fi & 255) as f64); }
                } else { put(fix.addr + pc.off - 1.0, js_round(v)); }
            }
        }
        out
    }

    /// One cue: its levels, its tracked values, and the DMX they render to.
    pub fn cue(&mut self, id: &str) -> Result<(&'a Cue, IndexMap<String, f64>), String> {
        let show = self.show;
        let mut it = id.split('/');
        let (l, nn) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
        let c = show.lists.get(l).and_then(|x| x.cues.iter().find(|c| c.num == nn)).ok_or_else(|| format!("No cue {nn} in list {l}"))?;
        let tv = self.tracked_values(l, nn);
        let dmx = self.to_dmx(&c.levels, &tv);
        Ok((c, dmx))
    }

    /// Every address that some patched fixture uses: "u/slot" -> {chan, param, intensityLike}
    pub fn address_map(&self) -> IndexMap<String, AddrInfo> {
        let show = self.show;
        let mut m = IndexMap::new();
        for (_, fix) in js_order(&show.patch) {
            let Some(pers) = show.personalities.get(&fix.pers) else { continue };
            if fix.addr == 0.0 || fix.addr.is_nan() { continue; }
            for pc in &pers.chans {
                let a = fix.addr + pc.off - 1.0;
                if !a.is_finite() { continue; }
                m.insert(format!("{}/{}", ck(universe_of(a)), ck(slot_of(a))), AddrInfo {
                    chan: fix.chan, param: pc.param,
                    intensity_like: pc.param == 1.0 || (pers.virtual_int && (EMITTERS.contains(&pc.param) || show.params.get(&ck(pc.param)).map_or(false, |p| p.cat == 1.0))),
                });
            }
        }
        m
    }
}

/// DMX map -> look "channels" (percent, one decimal, which round-trips to the same DMX value).
pub fn to_channels(dmx: &IndexMap<String, f64>) -> Value {
    let mut keys: Vec<&String> = dmx.keys().collect();
    let uc = |k: &str| { let mut it = k.split('/').map(n); (it.next().unwrap_or(0.0), it.next().unwrap_or(0.0)) };
    keys.sort_by(|a, b| { let (ua, ca) = uc(a); let (ub, cb) = uc(b); ua.partial_cmp(&ub).unwrap().then(ca.partial_cmp(&cb).unwrap()) });
    let mut out = Map::new();
    for k in keys { let v = dmx[k]; if v > 0.0 { out.insert(k.clone(), num(round1(v / 2.55))); } }
    Value::Object(out)
}

/// Compact a list of slot numbers into a channel spec: "1-24,30,33-47".
pub fn spec(slots: &[f64]) -> String {
    let mut s: Vec<i64> = slots.iter().map(|x| *x as i64).collect();
    s.sort();
    s.dedup();
    let mut parts = vec![];
    let mut i = 0;
    while i < s.len() {
        let mut j = i;
        while j + 1 < s.len() && s[j + 1] == s[j] + 1 { j += 1; }
        parts.push(if j > i { format!("{}-{}", s[i], s[j]) } else { format!("{}", s[i]) });
        i = j + 1;
    }
    parts.join(",")
}

fn slug(s: &str) -> String {
    let t = s.to_lowercase().replace('&', "and").replace(['\'', '\u{2019}'], "");
    let mut out = String::new();
    let mut gap = false;
    for c in t.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() { if gap && !out.is_empty() { out.push('_'); } gap = false; out.push(c); } else { gap = true; }
    }
    if out.is_empty() { "x".into() } else { out }
}

// ---------------------------------------------------------------- building the space
pub struct BuildReport { pub skipped: Vec<String>, pub notes: Vec<String>, pub warnings: Vec<String>, pub groups: usize, pub fixtures: usize, pub types: usize }

/// `buildSpace` for what QLX IMPORT uses: looks are `{cue, label}` entries, no CCT, hits or work-light settings.
pub fn build_space(show: &EosShow, looks_map: &IndexMap<String, (String, String)>, prev: &Value) -> Result<(Value, BuildReport), String> {
    let mut r = Renderer::new(show);
    let addr = r.address_map();
    let mut report = BuildReport { skipped: vec![], notes: vec![], warnings: vec![], groups: 0, fixtures: 0, types: 0 };

    let mut used: Vec<f64> = addr.keys().map(|k| n(k.split('/').next().unwrap_or(""))).collect();
    used.sort_by(|a, b| a.partial_cmp(b).unwrap());
    used.dedup();
    let mut universes = Map::new();
    for u in &used { universes.insert(ck(*u), json!(format!("Universe {}", ck(*u)))); }

    // Groups: one controller group per universe an Eos group touches
    let mut groups = Map::new();
    let mut by_chan: HashMap<String, Vec<(f64, f64)>> = HashMap::new();
    for (k, a) in &addr {
        if a.intensity_like { let mut it = k.split('/').map(n); by_chan.entry(ck(a.chan)).or_default().push((it.next().unwrap(), it.next().unwrap())); }
    }
    let mut eg: Vec<&EGroup> = js_order(&show.groups).into_iter().map(|x| x.1).collect();
    eg.sort_by(|a, b| n(&a.id).partial_cmp(&n(&b.id)).unwrap_or(std::cmp::Ordering::Equal));
    for g in eg {
        let mut per_u: IndexMap<String, Vec<f64>> = IndexMap::new();
        for ch in &g.chans { for (u, c) in by_chan.get(&ck(*ch)).into_iter().flatten() { per_u.entry(ck(*u)).or_default().push(*c); } }
        let us: Vec<String> = js_order(&per_u).into_iter().map(|x| x.0.clone()).collect();
        if us.is_empty() { report.skipped.push(format!("Group {} \"{}\": no patched channels", g.id, g.label)); continue; }
        let multi = us.len() > 1;
        let nm = |base: &str, u: &str| if multi { format!("{base}_u{u}") } else { base.to_string() };
        let mut base = slug(&g.label);
        if us.iter().any(|u| groups.contains_key(&nm(&base, u))) { base = format!("{base}_g{}", g.id.replacen('.', "_", 1)); }
        for u in &us {
            groups.insert(nm(&base, u), json!({ "u": num(n(u)), "ch": spec(&per_u[u]), "eos": num(n(&g.id)), "label": format!("{}{}", g.label, if multi { format!(" (universe {u})") } else { String::new() }) }));
        }
        report.groups += 1;
    }

    // Looks
    let mut looks = Map::new();
    let mut mapped_ids = HashSet::new();
    for (name, (cue_id, label)) in looks_map {
        let (cue, dmx) = r.cue(cue_id)?;
        let fade = cue.up.unwrap_or(3.0);
        let lab = if !label.is_empty() { label.clone() } else if !cue.label.is_empty() { cue.label.clone() } else { name.clone() };
        looks.insert(name.clone(), json!({ "label": lab, "fade": num(fade), "channels": to_channels(&dmx), "eos": cue_id }));
        mapped_ids.insert(cue_id.clone());
    }
    // Lists with cues that carry no label
    for (_, list) in js_order(&show.lists) {
        let unlabelled = list.cues.iter().filter(|c| c.label.is_empty()).count();
        if unlabelled > 0 { report.skipped.push(format!("List {} \"{}\": {} cue{} with no label (not imported)", list.id, list.label, unlabelled, if unlabelled > 1 { "s" } else { "" })); }
    }

    // Fixtures and their profiles
    let mut fixture_types = Map::new();
    let mut fixtures: Vec<Value> = vec![];
    let mut no_profile: Vec<f64> = vec![];
    let mut fixs: Vec<&Fix> = js_order(&show.patch).into_iter().map(|x| x.1).collect();
    fixs.sort_by(|a, b| a.chan.partial_cmp(&b.chan).unwrap_or(std::cmp::Ordering::Equal));
    for fix in fixs {
        if fix.addr == 0.0 || fix.addr.is_nan() { continue; }
        let Some(pers) = show.personalities.get(&fix.pers) else { no_profile.push(fix.chan); continue };
        if !fixture_types.contains_key(&fix.pers) {
            let params: Vec<Value> = pers.chans.iter().map(|pc| {
                let p = show.params.get(&ck(pc.param));
                let mut a = vec![json!(p.filter(|p| !p.name.is_empty()).map_or(format!("P{}", ck(pc.param)), |p| p.name.clone())), num(pc.off), num(pc.size), num(p.map_or(0.0, |p| p.cat))];
                if pc.lsb != 0.0 && !pc.lsb.is_nan() { a.push(num(pc.lsb)); }
                Value::Array(a)
            }).collect();
            let mut t = Map::new();
            t.insert("model".into(), json!(if pers.model.is_empty() { format!("Type {}", fix.pers) } else { pers.model.clone() }));
            if !pers.manuf.is_empty() { t.insert("manuf".into(), json!(pers.manuf)); }
            t.insert("footprint".into(), num(pers.footprint));
            t.insert("params".into(), Value::Array(params));
            fixture_types.insert(fix.pers.clone(), Value::Object(t));
        }
        let mut f = vec![num(fix.chan), json!(fix.pers), num(universe_of(fix.addr)), num(slot_of(fix.addr))];
        if !fix.label.is_empty() { f.push(json!(fix.label)); }
        fixtures.push(Value::Array(f));
    }
    if !no_profile.is_empty() {
        let shown: Vec<String> = no_profile.iter().take(30).map(|c| ck(*c)).collect();
        report.notes.push(format!("{} patched channels have no fixture profile in the export and were left out: {}{}", no_profile.len(), shown.join(", "), if no_profile.len() > 30 { " …" } else { "" }));
    }
    report.types = fixture_types.len();
    report.fixtures = fixtures.len();

    // Palettes: Eos intensity, colour and preset palettes
    let mut palettes = Map::new();
    let in_space: HashMap<String, (f64, String)> = fixtures.iter().map(|f| (js_str(&f[0]), (to_num(&f[0]), js_str(&f[1])))).collect();
    let pct = |raw: &str| -> Option<f64> { num_ref(raw).map(|v| round1(if v > 255.0 { v / 655.35 } else { v / 2.55 })) };
    let named = |vals: Option<&IndexMap<String, String>>, levels: Option<&Levels>, chan: &str, params: &IndexMap<String, Param>| -> Map<String, Value> {
        let mut o = Map::new();
        if let Some(l) = levels.and_then(|l| l.get(chan)) { o.insert("_level".into(), num(round1(l / 2.55))); }
        if let Some(vals) = vals {
            for (pid, raw) in js_order(vals) {
                let Some(v) = pct(raw) else { continue };
                if n(pid) == 1.0 { o.insert("_level".into(), num(v)); }
                else { o.insert(params.get(pid).filter(|p| !p.name.is_empty()).map_or(format!("P{pid}"), |p| p.name.clone()), num(v)); }
            }
        }
        o
    };
    let mut add_pal = |kind: &str, id: &str, label: &str, src: Option<&Vals>, levels: Option<&Levels>, type_chans: &[f64]| {
        let mut p = Map::new();
        p.insert("label".into(), json!(if label.is_empty() { format!("{} {id}", kind.to_uppercase()) } else { label.to_string() }));
        p.insert("eos".into(), json!(format!("{} {id}", kind.to_uppercase())));
        let by_type: HashSet<String> = type_chans.iter().map(|c| ck(*c)).collect();
        let mut chans: Vec<String> = src.map(|s| s.keys().cloned().collect()).unwrap_or_default();
        for k in levels.map(|l| l.keys()).into_iter().flatten() { if !chans.contains(k) { chans.push(k.clone()); } }
        let (mut by_t, mut by_f) = (Map::new(), Map::new());
        for chan in chans {
            let Some((fnum, ftype)) = in_space.get(&chan) else { continue };
            let o = named(src.and_then(|s| s.get(&chan)), levels, &chan, &show.params);
            if o.is_empty() { continue; }
            if by_type.contains(&chan) {
                let e = by_t.entry(ftype.clone()).or_insert_with(|| json!({}));
                for (k, v) in o { e[&k] = v; }
            } else { by_f.insert(ck(*fnum), Value::Object(o)); }
        }
        if !by_t.is_empty() { p.insert("byType".into(), Value::Object(by_t.clone())); }
        if !by_f.is_empty() { p.insert("byFixture".into(), Value::Object(by_f.clone())); }
        if !by_t.is_empty() || !by_f.is_empty() {
            let e = palettes.entry(kind.to_string()).or_insert_with(|| json!({}));
            e[id] = Value::Object(p);
        }
    };
    for (id, pal) in js_order(&show.palettes["IP"]) { add_pal("ip", id, &pal.label, Some(&pal.values), None, &pal.type_chans); }
    for (id, pal) in js_order(&show.palettes["CP"]) { add_pal("cp", id, &pal.label, Some(&pal.values), None, &pal.type_chans); }
    for (id, pr) in js_order(&show.presets) { add_pal("pr", id, &pr.label, Some(&pr.values), Some(&pr.levels), &[]); }

    let mut space = prev.as_object().cloned().unwrap_or_default();
    space.insert("fixtureTypes".into(), Value::Object(fixture_types));
    space.insert("fixtures".into(), Value::Array(fixtures));
    if !palettes.is_empty() { space.insert("palettes".into(), Value::Object(palettes)); }
    space.insert("universes".into(), Value::Object(universes));
    space.insert("groups".into(), Value::Object(groups));
    space.insert("dayparts".into(), json!([]));
    space.insert("specials".into(), json!([]));
    space.insert("hits".into(), json!([]));
    space.insert("looks".into(), Value::Object(looks));
    space.insert("chases".into(), json!({}));
    space.insert("eos".into(), json!({ "show": show.title, "title": show.title, "software": show.software, "importedWith": "QLX IMPORT", "map": "" }));
    space.remove("universe");
    report.warnings = r.warnings();
    Ok((Value::Object(space), report))
}

// ---------------------------------------------------------------- QLX IMPORT reader
pub fn read_eos(buf: &[u8], options: &Value, current: &Value) -> Result<Imported, String> {
    let eos = parse_show(&latin1(buf));
    let sid = target_space(options, current);
    let lists: Vec<Value> = js_order(&eos.lists).into_iter().map(|(_, l)| json!({ "id": l.id, "label": l.label, "cues": l.cues.len(), "labelled": l.cues.iter().filter(|c| !c.label.is_empty()).count(), "kind": super::eos_talent::list_kind(l) })).collect();
    let mut pick: Vec<String> = vec![];
    for x in options["lists"].as_array().into_iter().flatten() { let s = js_str(x); if !pick.contains(&s) { pick.push(s); } }
    // Looks: every labelled cue of the lists picked, named after its label (unique within the space).
    let mut looks_map: IndexMap<String, (String, String)> = IndexMap::new();
    let mut taken: HashSet<String> = HashSet::new();
    for (_, l) in js_order(&eos.lists) {
        if !pick.contains(&l.id) { continue; }
        for c in &l.cues {
            if c.label.is_empty() { continue; }
            let mut id = plain_slug(&c.label);
            if taken.contains(&id) { id = format!("{id}_{}", plain_slug(&format!("{}_{}", l.id, c.num))); }
            taken.insert(id.clone());
            looks_map.insert(id, (format!("{}/{}", l.id, c.num), c.label.clone()));
        }
    }
    let cur_name = &current["spaces"][&sid]["name"];
    let name = if truthy(cur_name) { cur_name.clone() } else if truthy(&options["spaceName"]) { options["spaceName"].clone() } else { json!(sid) };
    let (mut space, r) = build_space(&eos, &looks_map, &json!({ "id": sid, "name": name }))?;
    space["id"] = json!(sid);
    let title = if eos.title.is_empty() { "Eos import".to_string() } else { eos.title.clone() };
    let (mut show, report) = show_from_station(&json!({ "station": { "name": title }, "spaces": [space], "triggers": {} }), None, None)?;
    if truthy(&current["name"]) { show["name"] = current["name"].clone(); }
    let mut lines = vec![
        format!("Eos show \"{}\" ({}): {} channels, {} cue lists, {} effects", eos.title, if eos.software.is_empty() { "Eos" } else { &eos.software }, eos.patch.len(), lists.len(), eos.effects.len()),
        format!("Into space {}: {} fixtures of {} types, {} groups, {} looks from {} cue list{}", sid.to_uppercase(), r.fixtures, r.types, r.groups, looks_map.len(), pick.len(), if pick.len() == 1 { "" } else { "s" }),
    ];
    if !eos.effects.is_empty() { lines.push(format!("Effects are not imported as FX yet ({}); build them in EDIT > LIBRARY", eos.effects.len())); }
    lines.extend(r.skipped); lines.extend(r.notes); lines.extend(r.warnings); lines.extend(report);
    let mut out = Imported::new(show, lines);
    out.spaces = vec![sid.clone()];
    out.title = eos.title.clone();
    out.options = json!({ "space": sid, "lists": lists, "picked": pick });
    Ok(out)
}
