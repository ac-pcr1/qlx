//! Read-only panel routes that look into the engine: `/api/preview`, `/api/layers`, `/api/preset`.
use serde_json::{json, Map, Value};
use std::collections::HashMap;

use super::engine::LookEngine;
use super::params::{class_of, ParamClass, PARAMS};
use super::profile::mode_params_ordered;
use super::program::{locale_cmp, program_view, raw_values};
use super::resolve::{layer_value, resolve_space, BaseRec, ResolveOpts};
use super::show::EntryVal;
use super::swatch::space_swatches;

/// A space with `look` (or nothing) taken at once, as the stage would show it, next to what the program shows now.
pub fn api_preview(eng: &LookEngine, space: &str, look: Option<&str>) -> Value {
    let (Some(sp_), Some(rt0)) = (eng.show.spaces.get(space), eng.runtime.spaces.get(space)) else { return json!({ "ok": false, "message": "NO SUCH SPACE OR LOOK" }) };
    if let Some(l) = look { if eng.show.looks.get(l).map(|x| x.space.as_str()) != Some(space) { return json!({ "ok": false, "message": "NO SUCH SPACE OR LOOK" }); } }
    let now = eng.now();
    let mut next = rt0.clone();
    next.base = Some(BaseRec { look: look.map(String::from), at: now - 864e5, from: None, fade: None, via: "take".into() });
    if look.is_none() {
        next.overlays.clear(); next.bus.clear(); next.manual.clear(); next.programmer.clear();
    } else {
        if sp_.manual_on_take != "keep" { next.manual.clear(); }
        next.bus.clear();
    }
    let r = resolve_space(&eng.show, sp_, &next, now, &ResolveOpts { preview: true, ..ResolveOpts::default() });
    let cur = resolve_space(&eng.show, sp_, rt0, now, &ResolveOpts::default());
    let mut o = json!({ "ok": true, "space": space, "look": look });
    for (k, v) in space_swatches(&sp_.fixtures, Some(&r)).as_object().unwrap() { o[k] = v.clone(); }
    o["program"] = space_swatches(&sp_.fixtures, Some(&cur));
    o
}

/// What a person's trims do at a position, fixture by fixture: the level the program would show with nobody there
/// (`from`) and with this person there (`to`), whoever is there now.
pub fn api_talent_preview(eng: &LookEngine, space: &str, position: &str, person: &str) -> Value {
    let miss = || json!({ "ok": false, "message": "NO SUCH SPACE, POSITION OR TALENT" });
    let (Some(sp_), Some(rt0)) = (eng.show.spaces.get(space), eng.runtime.spaces.get(space)) else { return miss() };
    let (Some(pos), Some((pid, who))) = (super::talent::find_position(sp_, position), super::talent::find_talent(&eng.show, person)) else { return miss() };
    let now = eng.now();
    let mut rt = rt0.clone();
    rt.talent_assign.shift_remove(&pos.id);
    let without = resolve_space(&eng.show, sp_, &rt, now, &ResolveOpts::default());
    rt.talent_assign.insert(pos.id.clone(), pid.to_string());
    let with = resolve_space(&eng.show, sp_, &rt, now, &ResolveOpts::default());
    let level = |st: &super::resolve::SpaceState, f: &str| st.get(f).and_then(|o| o.get("intensity")).map_or(Value::Null, |v| crate::util::num(crate::util::round1(*v)));
    let fixtures: Vec<Value> = super::talent::position_fixtures(&eng.show, sp_, pos).into_iter()
        .map(|(role, f)| json!({ "role": role, "trim": super::talent::trim_of(who, role, &pos.id), "from": level(&without, &f), "to": level(&with, &f), "fixture": f }))
        .collect();
    json!({ "ok": true, "space": space, "position": pos.id, "person": pid, "fixtures": fixtures })
}

/// A space's PROGRAMMER and MANUAL, entry by entry, with the value each shows now.
pub fn api_layers(eng: &LookEngine, space: &str) -> Value {
    let Some(rt) = eng.runtime.spaces.get(space).filter(|_| eng.show.spaces.contains_key(space)) else { return json!({ "ok": false, "message": "NO SUCH SPACE" }) };
    let now = eng.now();
    let row = |e: &super::resolve::LayerEntry| {
        let mut o = Map::new();
        o.insert("f".into(), json!(e.f));
        o.insert("p".into(), json!(e.p));
        o.insert("v".into(), layer_value(&eng.show, e, now).filter(|v| v.is_finite()).map_or(Value::Null, |v| crate::util::num(crate::util::round1(v))));
        if let EntryVal::Preset(p) = &e.v { o.insert("preset".into(), json!(p)); }
        Value::Object(o)
    };
    json!({ "ok": true, "space": space,
        "programmer": rt.programmer.iter().filter(|e| !e.out).map(row).collect::<Vec<_>>(),
        "manual": rt.manual.iter().filter(|e| !e.out).map(row).collect::<Vec<_>>() })
}

fn mentions(node: &Value, pid: &str) -> bool {
    match node {
        Value::Object(m) => m.get("preset").and_then(|p| p.as_str()) == Some(pid) || m.values().any(|v| mentions(v, pid)),
        Value::Array(a) => a.iter().any(|v| mentions(v, pid)),
        _ => false,
    }
}

fn named(bag: &Value, only: Option<&str>, id: &str) -> Vec<Value> {
    bag.as_object().map(|m| m.values().filter(|v| mentions(match only { Some(k) => &v[k], None => v }, id))
        .filter_map(|v| v.get("name").filter(|n| crate::util::truthy(n)).cloned()).collect()).unwrap_or_default()
}

fn class_name(p: &str) -> &'static str { match class_of(p) { ParamClass::Intensity => "intensity", ParamClass::Color => "color", ParamClass::Other => "other" } }

/// What a palette holds, fixture by fixture (PALETTES > preset detail).
pub fn api_preset(eng: &LookEngine, doc: &Value, id: &str) -> Value {
    let pre_ = &doc["presets"][id];
    if !pre_.is_object() || !eng.show.presets.contains_key(id) { return json!({ "ok": false, "message": "NO SUCH PRESET" }); }
    let view = program_view(eng, doc);
    let mut per: indexmap::IndexMap<String, Map<String, Value>> = Default::default();
    for (k, v) in raw_values(&view, &pre_["values"]) {
        let (f, p) = k.split_once('\u{0}').unwrap_or((&k, ""));
        per.entry(f.to_string()).or_default().insert(p.to_string(), v);
    }
    let by_type_of = |f: &str| -> Map<String, Value> {
        let Some(fix_) = eng.show.fixtures.get(f) else { return Map::new() };
        pre_["profiles"][&fix_.profile].as_object().map(|tv| tv.iter().filter(|(p, _)| fix_.params.contains(p.as_str())).map(|(p, v)| (p.clone(), v.clone())).collect()).unwrap_or_default()
    };
    for fix_ in eng.show.fixtures.values() {
        if pre_["profiles"][&fix_.profile].is_object() && !by_type_of(&fix_.id).is_empty() { per.entry(fix_.id.clone()).or_default(); }
    }
    let order: HashMap<&str, usize> = eng.show.spaces.values().flat_map(|sp_| sp_.fixtures.iter()).enumerate().map(|(i, f)| (f.as_str(), i)).collect();
    let mut fixtures: Vec<String> = per.keys().filter(|f| eng.show.fixtures.contains_key(*f)).cloned().collect();
    fixtures.sort_by_key(|f| order.get(f.as_str()).copied().unwrap_or(1_000_000_000));
    let mut used: Vec<String> = vec![];
    for f in &fixtures {
        for p in per[f].keys().cloned().chain(by_type_of(f).keys().cloned()) { if !used.contains(&p) { used.push(p); } }
    }
    let cls = |p: &str| match class_of(p) { ParamClass::Intensity => 0, ParamClass::Color => 1, ParamClass::Other => 2 };
    let pidx = |p: &str| PARAMS.iter().position(|x| *x == p).map_or(99, |i| i + 1);
    let mut params = used.clone();
    params.sort_by(|a, b| cls(a).cmp(&cls(b)).then(pidx(a).cmp(&pidx(b))).then_with(|| locale_cmp(a, b)));
    let classes: Map<String, Value> = used.iter().map(|p| (p.clone(), json!(class_name(p)))).collect();
    let rows: Vec<Value> = fixtures.iter().map(|f| {
        let fix_ = &eng.show.fixtures[f];
        json!({ "f": f, "label": fix_.label, "space": fix_.space, "profile": fix_.profile, "params": mode_params_ordered(&fix_.mode),
            "values": per[f], "type": by_type_of(f) })
    }).collect();
    let by_type: Vec<Value> = pre_["profiles"].as_object().map(|m| m.iter().map(|(profile, values)| {
        let name = doc["profiles"][profile]["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(profile);
        json!({ "profile": profile, "name": name, "values": values })
    }).collect()).unwrap_or_default();
    let groups: Vec<Value> = pre_["values"].as_object().map(|m| m.keys().filter_map(|t| eng.show.groups.get(t).map(|g| match g.number {
        Some(n) => json!(format!("GROUP {}", crate::util::num(n))),
        None => json!(format!("GROUP {}", g.name)),
    })).collect()).unwrap_or_default();
    let or = |v: &Value, d: Value| if v.is_null() { d } else { v.clone() };
    json!({ "ok": true, "id": id, "name": or(&pre_["name"], json!(id)), "number": or(&pre_["number"], Value::Null), "palette": or(&pre_["palette"], json!("all")), "gel": or(&pre_["gel"], Value::Null),
        "usedBy": { "looks": named(&doc["looks"], Some("set"), id), "overlays": named(&doc["overlays"], Some("set"), id), "fx": named(&doc["fx"], None, id) },
        "params": params, "classes": classes, "rows": rows, "byType": by_type, "groups": groups })
}
