//! Show file compile (port of the core of `src/look/show.js` for sample-show parity).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use indexmap::IndexMap;
use serde_json::{Map, Value};

use super::bus::{compile_recipe, BusRecipe};
use super::effects::EffectDef;
use super::fx::{compile_fx, FxDef};
use super::params::{range_of, Timing, TimingVal, PARAMS};
use super::profile::{mode_params, norm_mode, Mode};

#[derive(Debug, Clone)]
pub struct Entry {
    pub f: String,
    pub p: String,
    pub v: EntryVal,
}

#[derive(Debug, Clone)]
pub enum EntryVal {
    Num(f64),
    Preset(String),
}

#[derive(Debug, Clone)]
pub struct UniverseMeta {
    pub priority: i64,
}

#[derive(Debug, Clone)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub universes: IndexMap<u16, UniverseMeta>,
    pub sync: Option<u16>,
    pub fade: Timing,
    pub back_fade: f64,
    pub manual_on_take: String,
    pub fixtures: Vec<String>,
    pub home: Vec<Entry>,
    pub safe: Vec<Entry>,
    pub home_palette: Option<String>,
    pub talent_positions: Vec<super::talent::TalentPos>,
}

#[derive(Debug, Clone)]
pub struct Fixture {
    pub id: String,
    pub label: String,
    pub profile: String,
    pub space: String,
    pub universe: u16,
    pub address: u16,
    pub also: Vec<(u16, u16)>,
    pub mode: Mode,
    pub params: HashSet<String>,
    pub trim: HashMap<String, f64>,
    pub curve: Curve,
    /// Where it sits on the STAGE plan: (x, y) in % of the plan.
    pub map: Option<(f64, f64)>,
}

#[derive(Debug, Clone)]
pub enum Curve {
    Linear,
    S,
    Square,
    Log,
    Points(Vec<(f64, f64)>),
}

#[derive(Debug, Clone)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
    pub number: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Preset {
    pub id: String,
    pub name: String,
    /// fixture id → param → value
    pub values: IndexMap<String, IndexMap<String, f64>>,
}

#[derive(Debug, Clone)]
pub struct Look {
    pub id: String,
    pub name: String,
    pub space: String,
    pub timing: Option<Timing>,
    pub tags: Vec<String>,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone)]
pub struct OverlayHit {
    pub hold: f64,
    pub retrigger: String,
}

#[derive(Debug, Clone)]
pub struct Overlay {
    pub id: String,
    pub name: String,
    pub space: String,
    pub priority: i64,
    pub merge: String,
    pub inn: f64,
    pub out: f64,
    pub exclusive: Option<String>,
    pub hit: Option<OverlayHit>,
    /// Stays up through a look change.
    pub survive: bool,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone)]
pub struct OutputCfg {
    pub rate_hz: f64,
    pub source_name: String,
    pub priority: i64,
    pub strobe: String,
}

#[derive(Debug, Clone, Default)]
pub struct EffectsBus {
    pub recipes: IndexMap<String, BusRecipe>,
}

#[derive(Debug, Clone)]
pub struct Show {
    pub name: String,
    pub output: OutputCfg,
    pub spaces: IndexMap<String, Space>,
    pub fixtures: IndexMap<String, Fixture>,
    pub groups: IndexMap<String, Group>,
    pub presets: IndexMap<String, Preset>,
    pub looks: IndexMap<String, Look>,
    pub overlays: IndexMap<String, Overlay>,
    pub fx: IndexMap<String, FxDef>,
    pub effects_bus: EffectsBus,
    pub effects: IndexMap<String, EffectDef>,
    pub talent: IndexMap<String, super::talent::Talent>,
}

pub struct ShowLoad {
    pub show: Show,
    pub doc: Value,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}


fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

fn parse_timing(v: Option<&Value>) -> Timing {
    let mut t = Timing {
        intensity: TimingVal::Sec(3.0),
        color: TimingVal::Sec(3.0),
        other: TimingVal::Sec(3.0),
        delay: Some(0.0),
    };
    let Some(obj) = v.and_then(|x| x.as_object()) else {
        return t;
    };
    let parse_val = |key: &str| -> TimingVal {
        match obj.get(key) {
            None => TimingVal::Missing,
            Some(Value::Number(n)) => TimingVal::Sec(n.as_f64().unwrap_or(0.0)),
            Some(Value::Object(o)) => TimingVal::Split {
                up: o.get("up").and_then(|x| x.as_f64()),
                down: o.get("down").and_then(|x| x.as_f64()),
            },
            _ => TimingVal::Missing,
        }
    };
    let inten = parse_val("intensity");
    if !matches!(inten, TimingVal::Missing) {
        t.intensity = inten;
    }
    let color = parse_val("color");
    if !matches!(color, TimingVal::Missing) {
        t.color = color;
    }
    let other = parse_val("other");
    if !matches!(other, TimingVal::Missing) {
        t.other = other;
    }
    if let Some(d) = obj.get("delay").and_then(|x| x.as_f64()) {
        t.delay = Some(d);
    }
    t
}

fn parse_timing_opt(v: Option<&Value>) -> Option<Timing> {
    v.filter(|x| x.is_object()).map(|x| {
        let mut t = Timing::default();
        let obj = x.as_object().unwrap();
        let parse_val = |key: &str| -> TimingVal {
            match obj.get(key) {
                None => TimingVal::Missing,
                Some(Value::Number(n)) => TimingVal::Sec(n.as_f64().unwrap_or(0.0)),
                Some(Value::Object(o)) => TimingVal::Split {
                    up: o.get("up").and_then(|x| x.as_f64()),
                    down: o.get("down").and_then(|x| x.as_f64()),
                },
                _ => TimingVal::Missing,
            }
        };
        t.intensity = parse_val("intensity");
        t.color = parse_val("color");
        t.other = parse_val("other");
        t.delay = obj.get("delay").and_then(|x| x.as_f64());
        t
    })
}

fn section_items<'a>(
    raw: &'a Value,
    key: &str,
    errors: &mut Vec<String>,
) -> Vec<(&'a str, &'a Map<String, Value>)> {
    let Some(sect) = raw.get(key) else {
        return vec![];
    };
    let Some(obj) = sect.as_object() else {
        errors.push(format!("\"{key}\" must be an object keyed by id"));
        return vec![];
    };
    let mut out = Vec::new();
    for (id, v) in obj {
        if id.starts_with('_') {
            continue;
        }
        let Some(o) = v.as_object() else {
            errors.push(format!("{key} \"{id}\" must be an object"));
            continue;
        };
        out.push((id.as_str(), o));
    }
    out
}

/// Compile a raw show JSON value.
pub fn load_show(mut raw: Value) -> ShowLoad {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    super::library_numbers::fill_library_numbers(&mut raw);
    let doc = raw.clone();

    let out_raw = raw.get("output").cloned().unwrap_or(Value::Object(Map::new()));
    let mut output = OutputCfg {
        rate_hz: 40.0,
        source_name: "QLX".into(),
        priority: 150,
        strobe: "lock".into(),
    };
    if let Some(o) = out_raw.as_object() {
        if let Some(v) = o.get("rateHz").and_then(|v| v.as_f64()) {
            output.rate_hz = v;
        }
        if let Some(v) = o.get("sourceName").and_then(|v| v.as_str()) {
            output.source_name = v.into();
        }
        if let Some(v) = o.get("priority").and_then(|v| v.as_i64()) {
            output.priority = v;
        }
        if let Some(v) = o.get("strobe").and_then(|v| v.as_str()) {
            output.strobe = v.into();
        }
    }
    if output.strobe != "lock" && output.strobe != "allow" {
        errors.push(format!("output.strobe must be \"lock\" or \"allow\""));
    }

    let mut show = Show {
        name: raw
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled")
            .into(),
        output,
        spaces: IndexMap::new(),
        fixtures: IndexMap::new(),
        groups: IndexMap::new(),
        presets: IndexMap::new(),
        looks: IndexMap::new(),
        overlays: IndexMap::new(),
        fx: IndexMap::new(),
        effects_bus: EffectsBus::default(),
        effects: IndexMap::new(),
        talent: IndexMap::new(),
    };

    let mut uni_owner: HashMap<u16, String> = HashMap::new();
    let mut raw_home: HashMap<String, Value> = HashMap::new();
    let mut raw_safe: HashMap<String, Value> = HashMap::new();
    let mut raw_palette: HashMap<String, Option<String>> = HashMap::new();
    let home_palette_global = raw
        .get("homePalette")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    for (id, s) in section_items(&raw, "spaces", &mut errors) {
        let mut unis = IndexMap::new();
        let list: IndexMap<String, Value> = if let Some(arr) = s.get("universes").and_then(|v| v.as_array()) {
            arr.iter()
                .filter_map(|u| {
                    let n = u.as_u64().or_else(|| u.as_i64().map(|i| i as u64))?;
                    Some((n.to_string(), Value::Object(Map::new())))
                })
                .collect()
        } else if let Some(obj) = s.get("universes").and_then(|v| v.as_object()) {
            obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        } else {
            IndexMap::new()
        };
        for (u, o) in &list {
            let n: u16 = match u.parse() {
                Ok(n) if (1..=63999).contains(&n) => n,
                _ => {
                    errors.push(format!("Space {id}: universe \"{u}\" must be 1..63999"));
                    continue;
                }
            };
            if let Some(prev) = uni_owner.insert(n, id.to_string()) {
                errors.push(format!("Universe {n} is owned by both {prev} and {id}"));
                continue;
            }
            let pr = o
                .get("priority")
                .and_then(|v| v.as_i64())
                .or_else(|| s.get("priority").and_then(|v| v.as_i64()))
                .unwrap_or(show.output.priority);
            unis.insert(n, UniverseMeta { priority: pr });
        }
        if unis.is_empty() {
            errors.push(format!("Space {id}: no universes"));
        }
        if let Some(p) = super::tsl::tsl_problem(s.get("tsl")) {
            errors.push(format!("Space {id}: tsl {p}"));
        }
        let fade = parse_timing(s.get("fade"));
        let back_fade = s
            .get("backFade")
            .and_then(num)
            .filter(|n| *n >= 0.0)
            .unwrap_or(2.0);
        let manual_on_take = s
            .get("manualOnTake")
            .and_then(|v| v.as_str())
            .unwrap_or("clear")
            .to_string();
        let sync = s.get("sync").and_then(|v| v.as_u64()).map(|n| n as u16);
        raw_home.insert(id.into(), s.get("home").cloned().unwrap_or(Value::Object(Map::new())));
        raw_safe.insert(id.into(), s.get("safe").cloned().unwrap_or(Value::Object(Map::new())));
        raw_palette.insert(
            id.into(),
            s.get("homePalette")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or_else(|| home_palette_global.clone()),
        );
        show.spaces.insert(
            id.into(),
            Space {
                id: id.into(),
                name: s
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(id)
                    .into(),
                universes: unis,
                sync,
                fade,
                back_fade,
                manual_on_take,
                fixtures: vec![],
                home: vec![],
                safe: vec![],
                home_palette: None,
                talent_positions: super::talent::compile_positions(&Value::Object(s.clone()), &mut errors, id),
            },
        );
    }
    if show.spaces.is_empty() {
        errors.push("No spaces".into());
    }
    show.talent = super::talent::compile_talent(&raw, &mut errors);

    let mut modes: HashMap<String, Mode> = HashMap::new();
    for (id, p) in section_items(&raw, "profiles", &mut errors) {
        let Some(ms) = p.get("modes").and_then(|v| v.as_object()) else {
            errors.push(format!("Profile {id}: no modes"));
            continue;
        };
        if ms.is_empty() {
            errors.push(format!("Profile {id}: no modes"));
            continue;
        }
        for (mid, m) in ms {
            let (mode, errs) = norm_mode(m, &format!("Profile {id} mode {mid}"));
            errors.extend(errs);
            if let Some(mode) = mode {
                modes.insert(format!("{id}\0{mid}"), mode);
            }
        }
    }

    let mut slot_owner: HashMap<(u16, u16), String> = HashMap::new();
    for (id, f) in section_items(&raw, "fixtures", &mut errors) {
        let profile = f.get("profile").and_then(|v| v.as_str()).unwrap_or("");
        let mode_id = f.get("mode").and_then(|v| v.as_str()).unwrap_or("");
        let Some(mode) = modes.get(&format!("{profile}\0{mode_id}")) else {
            errors.push(format!("Fixture {id}: no profile \"{profile}\" mode \"{mode_id}\""));
            continue;
        };
        let space = f.get("space").and_then(|v| v.as_str()).unwrap_or("");
        let Some(sp_) = show.spaces.get_mut(space) else {
            errors.push(format!("Fixture {id}: no space \"{space}\""));
            continue;
        };
        let js_num = |v: Option<&Value>| -> f64 {
            match v {
                Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
                Some(Value::String(t)) => { let t = t.trim(); if t.is_empty() { 0.0 } else { t.parse::<f64>().unwrap_or(f64::NAN) } }
                Some(Value::Null) | None => if v.is_none() { f64::NAN } else { 0.0 },
                Some(Value::Bool(b)) => *b as u8 as f64,
                _ => f64::NAN,
            }
        };
        let (uf, af) = (js_num(f.get("universe")), js_num(f.get("address")));
        let shown = |v: Option<&Value>| match v { None | Some(Value::Null) => "undefined".to_string(), Some(Value::String(t)) => t.clone(), Some(o) => o.to_string() };
        // "also": more addresses the same fixture is patched to (an Eos multi-patch), each "u/a" or { universe, address }.
        struct Patch { u: f64, a: f64, primary: bool, raw: String }
        let mut patches = vec![Patch { u: uf, a: af, primary: true, raw: String::new() }];
        match f.get("also") {
            None | Some(Value::Null) => {}
            Some(Value::Array(list)) => for x in list {
                let parsed = x.as_str().and_then(|t| {
                    let (l, r) = t.split_once('/')?;
                    if l.is_empty() || r.is_empty() || !l.bytes().all(|b| b.is_ascii_digit()) || !r.bytes().all(|b| b.is_ascii_digit()) { return None; }
                    Some((l.parse::<f64>().ok()?, r.parse::<f64>().ok()?))
                });
                let (pu, pa) = match (&parsed, x.as_str()) { (Some(p), _) => *p, (None, Some(_)) => (js_num(x.get("universe")), js_num(x.get("address"))), (None, None) => (js_num(x.get("universe")), js_num(x.get("address"))) };
                let raw_s = match x { Value::String(t) => t.clone(), _ => format!("{}/{}", shown(x.get("universe")), shown(x.get("address"))) };
                patches.push(Patch { u: pu, a: pa, primary: false, raw: raw_s });
            },
            Some(_) => { errors.push(format!("Fixture {id}: also must be a list of addresses")); continue; }
        }
        let mut bad = false;
        for pre_ in &patches {
            let where_ = if pre_.primary { format!("universe {}", shown(f.get("universe"))) } else { format!("also {}: universe {}", pre_.raw, pre_.u) };
            let known = pre_.u.fract() == 0.0 && pre_.u >= 0.0 && pre_.u <= 65535.0 && sp_.universes.contains_key(&(pre_.u as u16));
            if !known {
                let mut keys: Vec<u16> = sp_.universes.keys().copied().collect();
                keys.sort();
                let list = if keys.is_empty() { "none".to_string() } else { keys.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(", ") };
                errors.push(format!("Fixture {id}: {where_} is not one of space {space}'s universes ({list})"));
                bad = true;
                break;
            }
            if !(pre_.a.fract() == 0.0 && pre_.a >= 1.0) || pre_.a + mode.footprint as f64 - 1.0 > 512.0 {
                errors.push(format!("Fixture {id}: address {} with footprint {} does not fit 1..512", if pre_.primary { shown(f.get("address")) } else { pre_.raw.clone() }, mode.footprint));
                bad = true;
                break;
            }
            let (pu, pa) = (pre_.u as u16, pre_.a as u16);
            for i in pa..pa + mode.footprint as u16 {
                let k = (pu, i);
                if let Some(o) = slot_owner.get(&k) {
                    errors.push(format!("Fixture {id} ({pu}/{pa}) overlaps {} at {pu}/{i}: a fixture can have several addresses, but each address belongs to one fixture", if o == id { "its own other address" } else { o.as_str() }));
                    bad = true;
                    break;
                }
                slot_owner.insert(k, id.to_string());
            }
            if bad { break; }
        }
        if bad { continue; }
        let (u, a) = (uf as u16, af as u16);
        let also: Vec<(u16, u16)> = patches.iter().filter(|p| !p.primary).map(|p| (p.u as u16, p.a as u16)).collect();
        let mut trim = HashMap::new();
        if let Some(t) = f.get("trim").and_then(|v| v.as_object()) {
            for (p, v) in t {
                if let Some(n) = num(v) {
                    trim.insert(p.clone(), n);
                } else {
                    errors.push(format!("Fixture {id}: trim {p} must be a number"));
                }
            }
        }
        let curve = match f.get("curve") {
            None => Curve::Linear,
            Some(Value::String(s)) => match s.as_str() {
                "linear" | "" => Curve::Linear,
                "s" => Curve::S,
                "square" => Curve::Square,
                "log" => Curve::Log,
                _ => Curve::Linear,
            },
            Some(Value::Array(arr)) => Curve::Points(
                arr.iter()
                    .filter_map(|pt| {
                        let a = pt.as_array()?;
                        Some((a[0].as_f64()?, a[1].as_f64()?))
                    })
                    .collect(),
            ),
            _ => Curve::Linear,
        };
        let map = match f.get("map") {
            None | Some(Value::Null) => None,
            Some(m) => match (m.is_object(), m.get("x").and_then(num), m.get("y").and_then(num)) {
                (true, Some(x), Some(y)) => Some((x, y)),
                _ => {
                    errors.push(format!("Fixture {id}: map must be {{ x, y }} in % of the plan"));
                    None
                }
            },
        };
        let params = mode_params(mode);
        sp_.fixtures.push(id.into());
        show.fixtures.insert(
            id.into(),
            Fixture {
                id: id.into(),
                label: f
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or(id)
                    .into(),
                profile: profile.into(),
                space: space.into(),
                universe: u,
                address: a,
                also,
                mode: mode.clone(),
                params,
                trim,
                curve,
                map,
            },
        );
    }

    // Groups with nested expansion
    let mut raw_groups: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut group_names: HashMap<String, String> = HashMap::new();
    for (id, g) in section_items(&raw, "groups", &mut errors) {
        if show.fixtures.contains_key(id) {
            errors.push(format!("Group {id}: id is also a fixture id; targets share one name space"));
            continue;
        }
        let members = g
            .get("members")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|m| m.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        group_names.insert(
            id.into(),
            g.get("name").and_then(|v| v.as_str()).unwrap_or(id).into(),
        );
        raw_groups.insert(id.into(), members);
    }

    fn expand_group(
        id: &str,
        raw_groups: &IndexMap<String, Vec<String>>,
        fixtures: &IndexMap<String, Fixture>,
        raw_fixtures: &Value,
        seen: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) -> Vec<String> {
        if seen.contains(&id.to_string()) {
            errors.push(format!("Group loop: {} > {id}", seen.join(" > ")));
            return vec![];
        }
        seen.push(id.into());
        let mut out = Vec::new();
        if let Some(members) = raw_groups.get(id) {
            for m in members {
                if fixtures.contains_key(m) {
                    out.push(m.clone());
                } else if raw_groups.contains_key(m) {
                    out.extend(expand_group(m, raw_groups, fixtures, raw_fixtures, seen, errors));
                } else if raw_fixtures.get(m.as_str()).map_or(true, |f| f.is_null()) {
                    errors.push(format!("Group {id}: no fixture or group \"{m}\""));
                }
            }
        }
        seen.pop();
        let mut uniq = Vec::new();
        for f in out {
            if !uniq.contains(&f) {
                uniq.push(f);
            }
        }
        uniq
    }

    for id in raw_groups.keys().cloned().collect::<Vec<_>>() {
        let members = expand_group(id.as_str(), &raw_groups, &show.fixtures, raw.get("fixtures").unwrap_or(&Value::Null), &mut vec![], &mut errors);
        // Group numbers may be decimal (60.1 slots in after 60), as on Eos.
        let number = match raw.get("groups").and_then(|g| g.get(id.as_str())).and_then(|g| g.get("number")) {
            None | Some(Value::Null) => None,
            Some(n) => match n.as_f64().filter(|n| n.is_finite() && *n > 0.0) {
                Some(n) => Some(n),
                None => {
                    errors.push(format!("Group {id}: number must be a number above 0"));
                    None
                }
            },
        };
        show.groups.insert(
            id.clone(),
            Group {
                id: id.clone(),
                name: group_names.get(&id).cloned().unwrap_or(id.clone()),
                members,
                number,
            },
        );
    }

    let target_fixtures = |t: &str, where_: &str, errors: &mut Vec<String>| -> Option<Vec<String>> {
        if show.fixtures.contains_key(t) {
            return Some(vec![t.into()]);
        }
        if let Some(g) = show.groups.get(t) {
            return Some(g.members.clone());
        }
        if raw.get("fixtures").and_then(|f| f.get(&*t)).map_or(true, |f| !crate::util::truthy(f)) && !raw_groups.contains_key(&*t) { errors.push(format!("{where_}: no fixture or group \"{t}\"")); }
        None
    };

    // Presets
    for (id, p) in section_items(&raw, "presets", &mut errors) {
        let mut by_fix: IndexMap<String, IndexMap<String, f64>> = IndexMap::new();
        if let Some(profiles) = p.get("profiles").and_then(|v| v.as_object()) {
            for (pid, ps) in profiles {
                let Some(ps) = ps.as_object() else { continue };
                let fx: Vec<_> = show
                    .fixtures
                    .values()
                    .filter(|fix_| fix_.profile == *pid)
                    .map(|fix_| fix_.id.clone())
                    .collect();
                for (param, v) in ps {
                    let Some(n) = num(v) else {
                        errors.push(format!("Preset {id}, profile {pid}.{param}: preset values must be numbers"));
                        continue;
                    };
                    for fid in &fx {
                        let fix_ = &show.fixtures[fid];
                        if fix_.params.contains(param) {
                            by_fix.entry(fid.clone()).or_default().insert(param.clone(), n);
                        }
                    }
                }
            }
        }
        if let Some(values) = p.get("values").and_then(|v| v.as_object()) {
            for (t, ps) in values {
                let Some(fx) = target_fixtures(t, &format!("Preset {id}"), &mut errors) else {
                    continue;
                };
                let Some(ps) = ps.as_object() else { continue };
                let specific = show.fixtures.contains_key(t);
                for (param, v) in ps {
                    let Some(n) = num(v) else {
                        errors.push(format!("Preset {id}, {t}.{param}: preset values must be numbers"));
                        continue;
                    };
                    for f in &fx {
                        let cur = by_fix.entry(f.clone()).or_default();
                        let marker = format!("\0{param}");
                        if specific || !cur.contains_key(&marker) {
                            cur.insert(param.clone(), n);
                            if specific {
                                cur.insert(marker, 1.0);
                            }
                        }
                    }
                }
            }
        }
        for o in by_fix.values_mut() {
            o.retain(|k, _| !k.starts_with('\0'));
        }
        show.presets.insert(
            id.into(),
            Preset {
                id: id.into(),
                name: p.get("name").and_then(|v| v.as_str()).unwrap_or(id).into(),
                values: by_fix,
            },
        );
    }

    if let Some(hp) = &home_palette_global {
        if !show.presets.contains_key(hp) {
            errors.push(format!("homePalette: no preset \"{hp}\""));
        }
    }

    let compile_set = |set: &Value,
                       space_id: &str,
                       where_: &str,
                       excluded: Option<&HashSet<String>>,
                       show: &Show,
                       errors: &mut Vec<String>,
                       warnings: &mut Vec<String>|
     -> Vec<Entry> {
        let mut group_e = Vec::new();
        let mut fix_e = Vec::new();
        let Some(obj) = set.as_object() else {
            if !set.is_null() {
                errors.push(format!("{where_}: set must be {{ target: {{ param: value }} }}"));
            }
            return vec![];
        };
        for (t, ps) in obj {
            let Some(fx) = (if show.fixtures.contains_key(t) {
                Some(vec![t.clone()])
            } else if let Some(g) = show.groups.get(t) {
                Some(g.members.clone())
            } else {
                if raw.get("fixtures").and_then(|f| f.get(&*t)).map_or(true, |f| !crate::util::truthy(f)) && !raw_groups.contains_key(&*t) { errors.push(format!("{where_}: no fixture or group \"{t}\"")); }
                None
            }) else {
                continue;
            };
            let out = if show.fixtures.contains_key(t) {
                &mut fix_e
            } else {
                &mut group_e
            };
            let wrong: Vec<_> = fx
                .iter()
                .filter(|f| show.fixtures[*f].space != space_id)
                .cloned()
                .collect();
            if !wrong.is_empty() {
                errors.push(format!(
                    "{where_}: {t} includes {}, which is not in space {space_id}",
                    wrong.join(", ")
                ));
            }
            let in_space: Vec<_> = fx
                .into_iter()
                .filter(|f| {
                    show.fixtures[f].space == space_id
                        && (show.fixtures.contains_key(t)
                            || excluded.map(|e| !e.contains(f)).unwrap_or(true))
                })
                .collect();

            if let Some(preset_id) = ps
                .as_object()
                .filter(|o| o.len() == 1 && o.contains_key("preset"))
                .and_then(|o| o.get("preset"))
                .and_then(|v| v.as_str())
            {
                let Some(pre_) = show.presets.get(preset_id) else {
                    errors.push(format!("{where_}, {t}: no preset \"{preset_id}\""));
                    continue;
                };
                for f in &in_space {
                    if let Some(vals) = pre_.values.get(f) {
                        for p in vals.keys() {
                            out.push(Entry {
                                f: f.clone(),
                                p: p.clone(),
                                v: EntryVal::Preset(preset_id.into()),
                            });
                        }
                    }
                }
                continue;
            }
            let Some(ps) = ps.as_object() else {
                errors.push(format!("{where_}, {t}: expected {{ param: value }}"));
                continue;
            };
            for (p, v) in ps {
                if let Some(preset_id) = v.get("preset").and_then(|x| x.as_str()) {
                    if !show.presets.contains_key(preset_id) {
                        errors.push(format!("{where_}, {t}.{p}: no preset \"{preset_id}\""));
                        continue;
                    }
                    for f in &in_space {
                        out.push(Entry {
                            f: f.clone(),
                            p: p.clone(),
                            v: EntryVal::Preset(preset_id.into()),
                        });
                    }
                } else if let Some(n) = num(v) {
                    let (lo, hi) = range_of(p);
                    if n < lo || n > hi {
                        warnings.push(format!(
                            "{where_}, {t}.{p}: {n} is outside {lo}..{hi} and will be clamped"
                        ));
                    }
                    for f in &in_space {
                        out.push(Entry {
                            f: f.clone(),
                            p: p.clone(),
                            v: EntryVal::Num(n),
                        });
                    }
                } else {
                    errors.push(format!("{where_}, {t}.{p}: value must be a number or {{ \"preset\": id }}"));
                }
            }
        }
        group_e.extend(fix_e);
        group_e
    };

    // Home / safe / palette on spaces
    for (sid, sp_) in show.spaces.iter_mut() {
        if let Some(Some(hp)) = raw_palette.get(sid) {
            if show.presets.contains_key(hp) {
                sp_.home_palette = Some(hp.clone());
            }
        }
    }
    // Need immutable show borrow for compile — collect home/safe after
    let space_ids: Vec<String> = show.spaces.keys().cloned().collect();
    for sid in space_ids {
        let home_raw = raw_home.get(&sid).cloned().unwrap_or(Value::Object(Map::new()));
        let safe_raw = raw_safe.get(&sid).cloned().unwrap_or(Value::Object(Map::new()));
        let home = compile_set(
            &home_raw,
            &sid,
            &format!("Space {sid} home"),
            None,
            &show,
            &mut errors,
            &mut warnings,
        );
        let safe = compile_set(
            &safe_raw,
            &sid,
            &format!("Space {sid} safe"),
            None,
            &show,
            &mut errors,
            &mut warnings,
        );
        // Variable-CCT white sources with no setpoint rest at 5600 K: say so.
        {
            let sp_ = &show.spaces[&sid];
            let homed: HashSet<&str> = home.iter().filter(|e| e.p == "cct").map(|e| e.f.as_str()).collect();
            let pal = sp_.home_palette.as_ref().and_then(|h| show.presets.get(h));
            let var_cct = |fix_: &Fixture| fix_.mode.bicolour.is_some() || fix_.mode.slots.iter().any(|x| x.param == "cct");
            let no_set: Vec<&String> = sp_.fixtures.iter().filter(|f| {
                let Some(fix_) = show.fixtures.get(*f) else { return false };
                var_cct(fix_) && pal.map_or(true, |p| p.values.get(*f).map_or(true, |v| !v.contains_key("cct"))) && !homed.contains(f.as_str())
                    && !fix_.mode.slots.iter().any(|x| x.param == "cct" && x.home.is_some())
            }).collect();
            if !no_set.is_empty() {
                let mut types: Vec<String> = vec![];
                for f in &no_set { let t = show.fixtures[*f].profile.clone(); if !types.contains(&t) { types.push(t); } }
                warnings.push(format!("Space {sid}: no home CCT setpoint for {} ({} fixture{}); resting at 5600 K. Set it in the home palette.", types.join(", "), no_set.len(), if no_set.len() > 1 { "s" } else { "" }));
            }
        }
        if let Some(sp_) = show.spaces.get_mut(&sid) {
            sp_.home = home;
            sp_.safe = safe;
        }
    }

    for (id, lk_) in section_items(&raw, "looks", &mut errors) {
        let space = lk_.get("space").and_then(|v| v.as_str()).unwrap_or("");
        if !show.spaces.contains_key(space) {
            errors.push(format!("Look {id}: no space \"{space}\""));
            continue;
        }
        let set = lk_.get("set").cloned().unwrap_or(Value::Object(Map::new()));
        let excl = lk_
            .get("excludedChannels")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect::<HashSet<_>>()
            });
        let entries = compile_set(
            &set,
            space,
            &format!("Look {id}"),
            excl.as_ref(),
            &show,
            &mut errors,
            &mut warnings,
        );
        let tags = lk_
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        show.looks.insert(
            id.into(),
            Look {
                id: id.into(),
                name: lk_.get("name").and_then(|v| v.as_str()).unwrap_or(id).into(),
                space: space.into(),
                timing: parse_timing_opt(lk_.get("timing")),
                tags,
                entries,
            },
        );
    }

    for (id, ov_) in section_items(&raw, "overlays", &mut errors) {
        let space = ov_.get("space").and_then(|v| v.as_str()).unwrap_or("");
        if !show.spaces.contains_key(space) {
            errors.push(format!("Overlay {id}: no space \"{space}\""));
            continue;
        }
        let merge = ov_
            .get("merge")
            .and_then(|v| v.as_str())
            .unwrap_or("ltp")
            .to_string();
        let set = ov_.get("set").cloned().unwrap_or(Value::Object(Map::new()));
        let excl = ov_
            .get("excludedChannels")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect::<HashSet<_>>()
            });
        let entries = compile_set(
            &set,
            space,
            &format!("Overlay {id}"),
            excl.as_ref(),
            &show,
            &mut errors,
            &mut warnings,
        );
        let hit = ov_.get("hit").and_then(|h| {
            Some(OverlayHit {
                hold: h.get("hold").and_then(|v| v.as_f64()).unwrap_or(0.0),
                retrigger: h
                    .get("retrigger")
                    .and_then(|v| v.as_str())
                    .unwrap_or("restart")
                    .into(),
            })
        });
        show.overlays.insert(
            id.into(),
            Overlay {
                id: id.into(),
                name: ov_.get("name").and_then(|v| v.as_str()).unwrap_or(id).into(),
                space: space.into(),
                priority: ov_.get("priority").and_then(|v| v.as_i64()).unwrap_or(0),
                merge,
                inn: ov_.get("in").and_then(|v| v.as_f64()).unwrap_or(0.5),
                out: ov_.get("out").and_then(|v| v.as_f64()).unwrap_or(1.0),
                exclusive: ov_
                    .get("exclusive")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                hit,
                survive: ov_.get("survive").and_then(|v| v.as_bool()).unwrap_or(false),
                entries,
            },
        );
    }

    // FX section
    let fx_items: Vec<(String, Value)> = section_items(&raw, "fx", &mut errors)
        .into_iter()
        .map(|(id, v)| (id.to_string(), Value::Object(v.clone())))
        .collect();
    for (id, fx_def) in &fx_items {
        let tf = |t: &str, where_: &str, errors: &mut Vec<String>| -> Option<Vec<String>> {
            if show.fixtures.contains_key(t) {
                return Some(vec![t.to_string()]);
            }
            if let Some(g) = show.groups.get(t) {
                return Some(g.members.clone());
            }
            if raw.get("fixtures").and_then(|f| f.get(&*t)).map_or(true, |f| !crate::util::truthy(f)) && !raw_groups.contains_key(&*t) { errors.push(format!("{where_}: no fixture or group \"{t}\"")); }
            None
        };
        let cs = |set: &Value,
                  space_id: &str,
                  where_: &str,
                  errors: &mut Vec<String>,
                  warnings: &mut Vec<String>|
         -> Vec<Entry> {
            compile_set(set, space_id, where_, None, &show, errors, warnings)
        };
        let cv = |where_: &str, param: &str, v: f64, errors: &mut Vec<String>| {
            let ok_name = PARAMS.contains(&param)
                || (param.starts_with(|c: char| c.is_ascii_lowercase())
                    && param
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
            if !ok_name {
                errors.push(format!("{where_}: \"{param}\" is not a parameter name"));
            }
            let (lo, hi) = range_of(param);
            let _ = (v, lo, hi); // out-of-range is a warning in Node; omitted here (non-fatal)
        };
        let mut fx = compile_fx(
            id,
            fx_def,
            &show,
            &tf,
            &cs,
            &cv,
            &mut errors,
            &mut warnings,
            false,
        );
        if let Some(ref mut fx) = fx {
            fx.number = fx_def.get("number").and_then(|v| v.as_f64()).or_else(|| {
                Some((show.fx.len() + 1) as f64)
            });
            show.fx.insert(id.clone(), fx.clone());
        }
    }

    // Live effects bus recipes (SPEC 2026-12-10 / Node effectsBus.recipes).
    if let Some(bus_raw) = raw.get("effectsBus") {
        if !bus_raw.is_object() {
            errors.push("\"effectsBus\" must be an object".into());
        } else if let Some(recipes) = bus_raw.get("recipes") {
            if !recipes.is_object() {
                errors.push("\"effectsBus.recipes\" must be an object".into());
            } else {
                let id_re = regex_id();
                for (id, rec_) in recipes.as_object().unwrap() {
                    if id.starts_with('_') {
                        continue;
                    }
                    if !id_re(id) {
                        errors.push(format!("Bus recipe id \"{id}\" is not a plain name"));
                        continue;
                    }
                    let tf = |t: &str, where_: &str, errors: &mut Vec<String>| -> Option<Vec<String>> {
                        if show.fixtures.contains_key(t) {
                            return Some(vec![t.to_string()]);
                        }
                        if let Some(g) = show.groups.get(t) {
                            return Some(g.members.clone());
                        }
                        if raw.get("fixtures").and_then(|f| f.get(&*t)).map_or(true, |f| !crate::util::truthy(f)) && !raw_groups.contains_key(&*t) { errors.push(format!("{where_}: no fixture or group \"{t}\"")); }
                        None
                    };
                    let cs = |set: &Value,
                              space_id: &str,
                              where_: &str,
                              errors: &mut Vec<String>,
                              warnings: &mut Vec<String>|
                     -> Vec<Entry> {
                        compile_set(set, space_id, where_, None, &show, errors, warnings)
                    };
                    let cv = |where_: &str, param: &str, v: f64, errors: &mut Vec<String>| {
                        let ok_name = PARAMS.contains(&param)
                            || (param.starts_with(|c: char| c.is_ascii_lowercase())
                                && param.chars().all(|c| {
                                    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'
                                }));
                        if !ok_name {
                            errors.push(format!("{where_}: \"{param}\" is not a parameter name"));
                        }
                        let _ = v;
                    };
                    if let Some(recipe) = compile_recipe(
                        id,
                        rec_,
                        &show,
                        &tf,
                        &cs,
                        &cv,
                        &mut errors,
                        &mut warnings,
                    ) {
                        show.effects_bus.recipes.insert(id.clone(), recipe);
                    }
                }
            }
        }
    }

    let legacy: Vec<EffectDef> = show
        .effects_bus
        .recipes
        .iter()
        .map(|(id, r)| super::effects::from_recipe(id, r, &show))
        .collect();
    show.effects.extend(legacy.into_iter().map(|e| (e.id.clone(), e)));
    match raw.get("effects") {
        None | Some(Value::Null) => {}
        Some(Value::Object(all)) => {
            let id_re = regex_id();
            for (id, def) in all {
                if id.starts_with('_') {
                    continue;
                }
                if !id_re(id) {
                    errors.push(format!("Effect id \"{id}\" is not a plain name"));
                    continue;
                }
                if let Some(mut e) = super::effects::compile(id, def, &show, &mut errors, &mut warnings) {
                    if e.number.is_none() {
                        let used: Vec<f64> = show.fx.values().filter(|x| x.space == e.space).filter_map(|x| x.number)
                            .chain(show.effects.values().filter(|x| x.space == e.space).filter_map(|x| x.number))
                            .collect();
                        e.number = Some((1..).map(f64::from).find(|n| !used.contains(n)).unwrap_or(1.0));
                    }
                    show.effects.insert(id.clone(), e);
                }
            }
        }
        Some(_) => errors.push("\"effects\" must be an object".into()),
    }

    // Triggers: RossTalk text, GPI and closure inputs, each one playback command or a list run in order.
    match raw.get("triggers") {
        None | Some(Value::Null) => {}
        Some(Value::Object(t)) => {
            for sect in ["gpi", "rosstalk", "closures"] {
                for (k, cmd) in t.get(sect).and_then(|s| s.as_object()).into_iter().flatten() {
                    if k.starts_with('_') { continue; }
                    let one = |x: &Value| super::engine::check_trigger(&show, x);
                    let check = |c: &Value| -> Option<String> {
                        match c { Value::Array(a) => if a.is_empty() { Some("empty command list".into()) } else { a.iter().find_map(|x| one(x)) }, _ => one(c) }
                    };
                    let open = cmd.as_object().and_then(|o| o.get("onOpen")).filter(|o| !o.is_null());
                    let e = check(cmd).or_else(|| open.and_then(|o| check(o)).map(|m| format!("onOpen: {m}")));
                    if let Some(e) = e { errors.push(format!("Trigger {sect} \"{k}\": {e}")); }
                }
            }
        }
        Some(_) => errors.push("\"triggers\" must be an object".to_string()),
    }

    // Kiosks: a locked-down playback page for one space, firing only what it lists.
    match doc.get("kiosks") {
        None | Some(Value::Null) => {}
        Some(Value::Object(ks)) => {
            for (id, k) in ks {
                if id.starts_with('_') { continue; }
                if !(id.as_bytes().first().map_or(false, |b| b.is_ascii_alphanumeric()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')) {
                    errors.push(format!("Kiosk \"{id}\": id must be letters, digits, _ or -"));
                    continue;
                }
                let Some(k) = k.as_object() else { errors.push(format!("Kiosk {id}: must be an object")); continue };
                let space = match k.get("space") { Some(Value::String(s)) => s.clone(), Some(Value::Null) | None => "undefined".into(), Some(o) => o.to_string() };
                if !show.spaces.contains_key(&space) { errors.push(format!("Kiosk {id}: no space \"{space}\"")); continue; }
                let mut n = 0;
                for it in k.get("items").and_then(|i| i.as_array()).into_iter().flatten() {
                    let Some(kind) = ["look", "overlay", "fx"].into_iter().find(|x| it.get(x).map_or(false, |v| !v.is_null())) else { errors.push(format!("Kiosk {id}: an item needs look, overlay or fx")); continue };
                    let r = match &it[kind] { Value::String(s) => s.clone(), o => o.to_string() };
                    let sp = match kind { "look" => show.looks.get(&r).map(|o| o.space.clone()), "overlay" => show.overlays.get(&r).map(|o| o.space.clone()), _ => show.fx.get(&r).map(|o| o.space.clone()) };
                    match sp {
                        None => errors.push(format!("Kiosk {id}: no {kind} \"{r}\"")),
                        Some(sp) if sp != space => errors.push(format!("Kiosk {id}: {kind} {r} is in {sp}, not {space}")),
                        _ => n += 1,
                    }
                }
                let ext = k.get("extended") == Some(&Value::Bool(true));
                if k.get("extended").map_or(false, |v| !v.is_null() && !v.is_boolean()) { errors.push(format!("Kiosk {id}: extended must be true or false")); }
                if let Some(m) = k.get("whiteMode").filter(|v| !v.is_null()) { if !matches!(m.as_str(), Some("kelvin" | "warmcool")) { errors.push(format!("Kiosk {id}: whiteMode must be kelvin or warmcool")); } }
                let mut e = 0;
                for (field, what) in [("groups", "group"), ("fixtures", "channel"), ("palettes", "palette")] {
                    let Some(v) = k.get(field).filter(|v| !v.is_null()) else { continue };
                    let Some(a) = v.as_array() else { errors.push(format!("Kiosk {id}: {field} must be a list")); continue };
                    for x in a {
                        let r = x.as_str().unwrap_or("");
                        match field {
                            "groups" if !show.groups.contains_key(r) => errors.push(format!("Kiosk {id}: no {what} \"{r}\"")),
                            "palettes" if !show.presets.contains_key(r) => errors.push(format!("Kiosk {id}: no {what} \"{r}\"")),
                            "fixtures" => match show.fixtures.get(r) { None => errors.push(format!("Kiosk {id}: no {what} \"{r}\"")), Some(f) if f.space != space => errors.push(format!("Kiosk {id}: {what} {r} is in {}, not {space}", f.space)), _ => e += 1 },
                            _ => e += 1,
                        }
                    }
                }
                if ext && e == 0 { warnings.push(format!("Kiosk {id}: extended but no groups or channels listed")); }
                if n == 0 && !ext { warnings.push(format!("Kiosk {id}: nothing to fire yet")); }
                if let Some(st) = k.get("style").and_then(|s| s.as_object()) {
                    for f in ["title", "subtitle"] {
                        if let Some(v) = st.get(f).filter(|v| !v.is_null()) { if !v.as_str().map_or(false, |s| s.chars().count() <= 120) { errors.push(format!("Kiosk {id}: {f} must be text (120 characters at most)")); } }
                    }
                    if let Some(l) = st.get("logo").filter(|l| !l.is_null() && *l != "") {
                        let ok = l.as_str().map_or(false, |l| l.len() <= 350_000 && ["png", "jpeg", "svg+xml", "webp"].iter().any(|t| l.strip_prefix(&format!("data:image/{t};base64,")).map_or(false, |r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'='))));
                        if !ok { errors.push(format!("Kiosk {id}: logo must be a PNG, JPEG, SVG or WebP image, about 250 KB at most")); }
                    }
                    for f in ["accent", "bg"] {
                        if let Some(v) = st.get(f).filter(|v| !v.is_null() && **v != "") {
                            if !v.as_str().map_or(false, |c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())) { errors.push(format!("Kiosk {id}: {f} must be a colour like #2fd17c")); }
                        }
                    }
                    if let Some(t) = st.get("tile").filter(|v| !v.is_null()) { if !matches!(t.as_str(), Some("S" | "M" | "L")) { errors.push(format!("Kiosk {id}: tile must be sp_, M or lk_")); } }
                    if let Some(c) = st.get("columns").filter(|v| !v.is_null()) { if !c.as_i64().map_or(false, |c| (0..=8).contains(&c)) || c.as_f64().map_or(false, |f| f.fract() != 0.0) { errors.push(format!("Kiosk {id}: columns must be 0 (fit) to 8")); } }
                }
            }
        }
        Some(_) => errors.push("\"kiosks\" must be an object".to_string()),
    }

    ShowLoad {
        show,
        doc,
        errors,
        warnings,
    }
}

fn regex_id() -> impl Fn(&str) -> bool {
    |id: &str| {
        let mut chars = id.chars();
        match chars.next() {
            Some(c) if c.is_ascii_alphanumeric() => chars.all(|c| {
                c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-'
            }),
            _ => false,
        }
    }
}

pub fn load_show_file(path: impl AsRef<Path>) -> Result<ShowLoad, String> {
    let text = fs::read_to_string(path.as_ref()).map_err(|e| format!("cannot read show file {}: {e}", path.as_ref().display()))?;
    let raw: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(load_show(raw))
}
