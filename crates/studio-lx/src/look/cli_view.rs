//! The compiled show as the command parser reads it (`qlx-cli`): the same JSON the panel's `compileShow` gives,
//! including JavaScript's object order (whole-number keys first, ascending), which decides what a name finds first.

use super::engine::LookEngine;
use serde_json::{json, Map, Value};

fn array_index(k: &str) -> Option<u64> {
    if k == "0" || (!k.is_empty() && !k.starts_with('0') && k.bytes().all(|c| c.is_ascii_digit())) { k.parse().ok().filter(|n| *n < 4_294_967_295) } else { None }
}

/// Whole-number keys first, ascending; the rest in the order given.
pub(super) fn js_order(items: Vec<(String, Value)>) -> Value {
    let (mut nums, rest): (Vec<_>, Vec<_>) = items.into_iter().partition(|(k, _)| array_index(k).is_some());
    nums.sort_by_key(|(k, _)| array_index(k).unwrap());
    Value::Object(nums.into_iter().chain(rest).collect::<Map<_, _>>())
}

fn raw<'a>(doc: &'a Value, sect: &str, id: &str) -> &'a Value { &doc[sect][id] }

pub fn parse_view(eng: &LookEngine, doc: &Value) -> Value {
    let s = &eng.show;
    let spaces = js_order(s.spaces.values().map(|sp_| {
        let mut o = json!({ "id": sp_.id, "name": sp_.name, "fixtures": sp_.fixtures });
        if let Some(tp) = super::summary::talent_positions(doc["spaces"][&sp_.id].get("talentPositions")) { o["talentPositions"] = tp; }
        (sp_.id.clone(), o)
    }).collect());
    let fixtures = js_order(s.fixtures.iter().map(|(id, fixture)| {
        let mut params: Vec<&String> = fixture.params.iter().collect();
        params.sort();
        (id.clone(), json!({ "id": id, "label": fixture.label, "space": fixture.space, "universe": fixture.universe, "address": fixture.address,
            "also": fixture.also.iter().map(|(u, a)| json!({ "universe": u, "address": a })).collect::<Vec<_>>(),
            "mode": { "footprint": fixture.mode.footprint }, "profile": fixture.profile, "params": params }))
    }).collect());
    let groups = js_order(s.groups.iter().map(|(id, g)| (id.clone(), json!({ "id": id, "name": g.name, "number": g.number, "members": g.members }))).collect());
    let presets = js_order(s.presets.iter().map(|(id, p)| {
        let r = raw(doc, "presets", id);
        (id.clone(), json!({ "id": id, "name": p.name, "number": r.get("number").cloned().unwrap_or(Value::Null), "palette": r.get("palette").cloned().unwrap_or(Value::Null) }))
    }).collect());
    let looks = js_order(s.looks.iter().map(|(id, l)| {
        let r = raw(doc, "looks", id);
        (id.clone(), json!({ "id": id, "name": l.name, "space": l.space, "number": r.get("number").cloned().unwrap_or(Value::Null), "archived": r["archived"] == true }))
    }).collect());
    let overlays = js_order(s.overlays.iter().map(|(id, o)| (id.clone(), json!({ "id": id, "name": o.name, "space": o.space, "number": raw(doc, "overlays", id).get("number").cloned().unwrap_or(Value::Null) }))).collect());
    let effects = || s.effects.iter().filter(|(_, e)| !e.is_legacy()).map(|(id, e)| (id.clone(), json!({ "id": id, "name": e.name, "space": e.space, "number": e.number.map(|n| n as i64) })));
    let fx = js_order(s.fx.iter().map(|(id, x)| (id.clone(), json!({ "id": id, "name": x.name, "space": x.space, "number": raw(doc, "fx", id).get("number").cloned().unwrap_or(Value::Null) }))).chain(effects()).collect());
    let recipes = js_order(s.effects_bus.recipes.iter().map(|(id, r)| (id.clone(), json!({ "id": id, "name": r.fx.name, "space": r.fx.space }))).chain(effects()).collect());
    json!({ "name": s.name, "spaces": spaces, "fixtures": fixtures, "groups": groups, "presets": presets, "looks": looks, "overlays": overlays, "fx": fx,
        "effectsBus": { "recipes": recipes }, "talent": super::summary::compile_talent(doc) })
}

/// Just what target expansion reads: fixtures (space, address, footprint) and groups.
pub fn targets_view(s: &super::show::Show) -> Value {
    let fixtures = js_order(s.fixtures.iter().map(|(id, fixture)| {
        (id.clone(), json!({ "id": id, "space": fixture.space, "universe": fixture.universe, "address": fixture.address,
            "also": fixture.also.iter().map(|(u, a)| json!({ "universe": u, "address": a })).collect::<Vec<_>>(),
            "mode": { "footprint": fixture.mode.footprint } }))
    }).collect());
    let groups = js_order(s.groups.iter().map(|(id, g)| (id.clone(), json!({ "id": id, "name": g.name, "number": g.number, "members": g.members }))).collect());
    json!({ "fixtures": fixtures, "groups": groups })
}
