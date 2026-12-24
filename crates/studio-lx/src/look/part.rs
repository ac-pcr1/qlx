//! QLX RESTORE PART: bring chosen sections of another show (HISTORY copy, BACKUP, file) into the live one.
//! Pure document functions. The server wraps them in read / review / apply (snapshot first, one Setup undo step).
//! Design: docs/design/part-restore.md.

use serde_json::{json, Map, Value};

use super::import::{js_normalize, SECTIONS};

/// One section of a restore. `replace`: the section becomes the source's (live-only items go). Otherwise source items
/// are added or updated and live-only items stay. `live_wins`: an id in both keeps the live item. `skip`: ids left
/// exactly as live has them (a source item is not brought in, a live-only item is not removed). `rename` (MERGE of
/// looks, overlays, FX, palettes): an id in both with different content keeps the live item and the source item comes in
/// under a free id; items brought in that point at the old id are pointed at the new one.
#[derive(Clone, Debug, Default)]
pub struct Part { pub section: String, pub replace: bool, pub live_wins: bool, pub rename: bool, pub skip: Vec<String> }

/// Sections whose items can be renamed on a collision, and the key other items use to point at them.
const RENAMEABLE: [(&str, &str); 4] = [("looks", "look"), ("overlays", "overlay"), ("effects", "fx"), ("presets", "preset")];

pub fn parse_parts(v: &Value) -> Result<Vec<Part>, String> {
    let Some(a) = v.as_array() else { return Err("NO PARTS PICKED".into()) };
    let mut out: Vec<Part> = vec![];
    for p in a.iter().take(SECTIONS.len()) {
        let s = p["section"].as_str().unwrap_or("");
        if !SECTIONS.contains(&s) { return Err(format!("NO SUCH PART {}", s.to_uppercase())); }
        if out.iter().any(|x| x.section == s) { return Err(format!("PART {} TWICE", s.to_uppercase())); }
        out.push(Part {
            section: s.into(),
            replace: p["mode"].as_str() == Some("replace"),
            live_wins: p["conflict"].as_str() == Some("live"),
            rename: p["conflict"].as_str() == Some("rename"),
            skip: p["skip"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).take(5000).map(String::from).collect()).unwrap_or_default(),
        });
    }
    if out.is_empty() { return Err("NO PARTS PICKED".into()); }
    // Fixed order so what a section points at is in place first.
    out.sort_by_key(|p| SECTIONS.iter().position(|s| *s == p.section));
    Ok(out)
}

/// Items of a section as (id, value). Triggers are one level deeper: id is "kind name".
fn items(sect: &str, o: &Value) -> Vec<(String, Value)> {
    let Some(m) = o.as_object() else { return vec![] };
    if sect == "triggers" {
        m.iter().flat_map(|(k, t)| t.as_object().into_iter().flatten().map(move |(n, v)| (format!("{k} {n}"), v.clone()))).collect()
    } else { m.iter().map(|(k, v)| (k.clone(), v.clone())).collect() }
}

fn put(sect: &str, into: &mut Value, id: &str, v: Value) {
    if sect == "triggers" {
        let (k, n) = id.split_once(' ').unwrap_or((id, ""));
        if !into.is_object() { *into = json!({}); }
        if !into[k].is_object() { into[k] = json!({}); }
        into[k][n] = v;
    } else {
        if !into.is_object() { *into = json!({}); }
        into[id] = v;
    }
}

fn same_but_number(a: &Value, b: &Value) -> bool {
    let strip = |v: &Value| { let mut v = v.clone(); if let Some(m) = v.as_object_mut() { m.remove("number"); } v };
    strip(a) == strip(b)
}

/// In `v`, every `"<key>": "<old>"` becomes `"<new>"` (a pointer from one item to another by id).
fn repoint(v: &mut Value, key: &str, old: &str, new: &str) {
    match v {
        Value::Object(m) => for (k, x) in m.iter_mut() { if k == key && x.as_str() == Some(old) { *x = json!(new); } else { repoint(x, key, old, new); } },
        Value::Array(a) => for x in a { repoint(x, key, old, new); },
        _ => {}
    }
}

/// The document after the parts are applied. Sections not named are untouched; so is everything outside `SECTIONS`
/// (name, output, version).
pub fn apply_parts(cur: &Value, src: &Value, parts: &[Part]) -> Value {
    let mut next = cur.clone();
    let mut renames: Vec<(String, String, String)> = vec![]; // (pointer key, old id, new id)
    let mut incoming: Vec<(String, String)> = vec![]; // items brought in by MERGE
    for p in parts {
        let s = p.section.as_str();
        let live = items(s, &cur[s]);
        let from = items(s, &src[s]);
        if p.replace {
            let mut out = if s == "triggers" { json!({ "gpi": {}, "rosstalk": {}, "closures": {} }) } else { json!({}) };
            // Live items that stay: skipped ones, and (live wins) those the source also has.
            for (id, v) in &from {
                let live_has = live.iter().find(|(l, _)| l == id);
                let keep_live = p.skip.contains(id) || (p.live_wins && live_has.is_some());
                match (keep_live, live_has) { (true, Some((_, lv))) => put(s, &mut out, id, lv.clone()), (true, None) => {}, _ => put(s, &mut out, id, v.clone()) }
            }
            for (id, lv) in &live { if p.skip.contains(id) && !from.iter().any(|(f, _)| f == id) { put(s, &mut out, id, lv.clone()); } }
            for (id, _) in &from { if !p.skip.contains(id) { incoming.push((s.to_string(), id.clone())); } }
            next[s] = out;
        } else {
            if !next[s].is_object() { next[s] = if s == "triggers" { json!({ "gpi": {}, "rosstalk": {}, "closures": {} }) } else { json!({}) }; }
            for (id, v) in &from {
                if p.skip.contains(id) { continue; }
                if p.live_wins && live.iter().any(|(l, _)| l == id) { continue; }
                let old = live.iter().find(|(l, _)| l == id).map(|(_, v)| v);
                let mut v = v.clone();
                let mut id = id.clone();
                let mut renamed = false;
                if let (true, Some(o), Some((_, key))) = (p.rename, old, RENAMEABLE.iter().find(|(sec, _)| *sec == s)) {
                    if !same_but_number(o, &v) {
                        let free = |c: &String| !live.iter().any(|(l, _)| l == c) && !from.iter().any(|(f, _)| f == c) && !next[s].get(c.as_str()).is_some();
                        let new = (2..).map(|n| format!("{id}-{n}")).find(free).unwrap();
                        renames.push((key.to_string(), id.clone(), new.clone()));
                        if let Some(m) = v.as_object_mut() { m.remove("number"); if let Some(n) = m.get_mut("name") { if let Some(t) = n.as_str() { *n = json!(format!("{t} (2)")); } } }
                        id = new;
                        renamed = true;
                    }
                }
                let id = &id;
                // Same space and no number in the source: keep the live number, as import does.
                if !renamed && matches!(s, "looks" | "overlays" | "effects") && v.is_object() && v["number"].is_null() { if let Some(o) = old { if !o["number"].is_null() && o["space"] == v["space"] { v["number"] = o["number"].clone(); } } }
                incoming.push((s.to_string(), id.clone()));
                put(s, &mut next[s], id, v);
            }
        }
    }
    for (key, old, new) in &renames {
        for (sec, id) in &incoming {
            if let Some(v) = if sec == "triggers" { let (k, n) = id.split_once(' ').unwrap_or((id, "")); next[sec.as_str()].get_mut(k).and_then(|t| t.get_mut(n)) } else { next[sec.as_str()].get_mut(id.as_str()) } { repoint(v, key, old, new); }
        }
    }
    js_normalize(next)
}

/// Per section of the source vs live: ids new / changed / live-only and how many are the same.
pub fn overview(cur: &Value, src: &Value) -> Value {
    let mut out = Map::new();
    for s in SECTIONS {
        let (a, b) = (items(s, &cur[s]), items(s, &src[s]));
        if a.is_empty() && b.is_empty() { continue; }
        let (mut added, mut changed, mut only_live, mut same) = (vec![], vec![], vec![], 0usize);
        for (id, v) in &b {
            if id.starts_with('_') { continue; }
            match a.iter().find(|(l, _)| l == id) {
                None => added.push(id.clone()),
                Some((_, lv)) => {
                    // A source with no number keeps the live one on apply, so it is not a change.
                    let mut v = v.clone();
                    if matches!(s, "looks" | "overlays" | "effects") && v.is_object() && v["number"].is_null() && v["space"] == lv["space"] && !lv["number"].is_null() { v["number"] = lv["number"].clone(); }
                    if lv != &v { changed.push(id.clone()) } else { same += 1 }
                }
            }
        }
        for (id, _) in &a { if !id.starts_with('_') && !b.iter().any(|(f, _)| f == id) { only_live.push(id.clone()); } }
        let cut = |v: &Vec<String>| json!(v.iter().take(500).collect::<Vec<_>>());
        out.insert(s.into(), json!({ "source": b.len(), "live": a.len(), "added": cut(&added), "changed": cut(&changed), "liveOnly": cut(&only_live), "same": same }));
    }
    Value::Object(out)
}


/// What each section points at.
const DEPENDS: [(&str, &[&str]); 11] = [
    ("spaces", &[]), ("profiles", &[]), ("fixtures", &["spaces", "profiles"]), ("groups", &["fixtures"]),
    ("presets", &["fixtures", "groups"]), ("looks", &["fixtures", "groups", "presets"]), ("overlays", &["fixtures", "groups", "presets"]),
    ("effects", &["fixtures", "groups"]), ("triggers", &["looks", "overlays", "effects"]),
    ("kiosks", &["groups", "fixtures", "presets", "looks", "overlays", "effects"]), ("decks", &["looks", "triggers"]),
];

/// Sections the source has that the picked parts depend on (all the way down) and that are not picked.
pub fn needs(parts: &[Part], src: &Value) -> Vec<String> {
    let mut want: Vec<&str> = parts.iter().map(|p| p.section.as_str()).collect();
    let mut i = 0;
    while i < want.len() {
        if let Some((_, d)) = DEPENDS.iter().find(|(s, _)| *s == want[i]) { for x in *d { if !want.contains(x) { want.push(x); } } }
        i += 1;
    }
    SECTIONS.iter().filter(|s| want.contains(s) && !parts.iter().any(|p| p.section == **s) && src[**s].as_object().map_or(false, |m| !m.is_empty())).map(|s| s.to_string()).collect()
}

fn footprint_of(doc: &Value, profile: &str, mode: &str) -> u16 {
    let m = &doc["profiles"][profile]["modes"][mode];
    if let Some(n) = m["footprint"].as_u64() { return n as u16; }
    let ch = |v: &Value| v.as_u64().unwrap_or(1);
    if let Some(slots) = m["slots"].as_array().filter(|a| !a.is_empty()) {
        return slots.iter().map(|x| if x["bits"].as_u64() == Some(16) { x["fine"].as_u64().unwrap_or(ch(&x["ch"]) + 1) } else { ch(&x["ch"]) }).max().unwrap_or(1).max(1) as u16;
    }
    if let Some(ps) = m["params"].as_array() { return ps.iter().map(|p| ch(&p[1]) + if p[2].as_u64() == Some(2) { 1 } else { 0 }).max().unwrap_or(1).max(1) as u16; }
    1
}

/// For each fixture the show checker refuses for an address overlap: the first free address where it would fit,
/// same universe from its address, then the space's other universes (as `patchfit.js` `nextFree`).
pub fn hints(next: &Value) -> Vec<String> {
    let r = super::show::load_show(next.clone());
    let mut occ: std::collections::HashSet<(u16, u16)> = std::collections::HashSet::new();
    for f in r.show.fixtures.values() {
        let w = f.mode.footprint.max(1);
        for (u, a) in std::iter::once((f.universe, f.address)).chain(f.also.iter().copied()) { for i in a..a.saturating_add(w) { occ.insert((u, i)); } }
    }
    let mut out = vec![];
    for e in &r.errors {
        let Some(rest) = e.strip_prefix("Fixture ") else { continue };
        let Some((id, tail)) = rest.split_once(' ') else { continue };
        if !tail.contains("overlaps") { continue; }
        let f = &next["fixtures"][id];
        let w = footprint_of(next, f["profile"].as_str().unwrap_or(""), f["mode"].as_str().unwrap_or("")).max(1);
        let space = f["space"].as_str().unwrap_or("");
        let mut unis: Vec<u16> = r.show.spaces.get(space).map(|s| s.universes.keys().copied().collect()).unwrap_or_default();
        unis.sort();
        let from_u = f["universe"].as_u64().unwrap_or(0) as u16;
        let from_a = f["address"].as_u64().unwrap_or(1).max(1) as u16;
        let start = unis.iter().position(|u| *u == from_u).unwrap_or(0);
        unis.rotate_left(start);
        let fits = |u: u16, a: u16| (a..a + w).all(|i| !occ.contains(&(u, i)));
        let mut found = None;
        'outer: for (n, u) in unis.iter().enumerate() {
            let first = if n == 0 { from_a } else { 1 };
            for a in (first..=512u16.saturating_sub(w - 1)).chain(if n == 0 && first > 1 { 1..first } else { 1..1 }) { if a + w - 1 <= 512 && fits(*u, a) { found = Some((*u, a)); break 'outer; } }
        }
        out.push(match found { Some((u, a)) => format!("{} FIRST FREE U{u}/{a:03}{}", id.to_uppercase(), if w > 1 { format!("–{:03}", a + w - 1) } else { String::new() }), None => format!("{} NO FREE ADDRESS IN ITS SPACE", id.to_uppercase()) });
    }
    out
}

/// A part file: the live show's chosen sections alone, in a show file `check_source` and RESTORE PART read.
pub fn export(cur: &Value, sections: &[String]) -> Value {
    let mut d = json!({ "_about": format!("PART EXPORT OF {}: {}", qlx_cli::util::js_str(&cur["name"]).to_uppercase(), sections.join(", ").to_uppercase()), "qlx": 1, "name": cur["name"] });
    for s in SECTIONS { if sections.iter().any(|x| x == s) { d[s] = cur[s].clone(); } }
    d
}

/// Refuse a source this build cannot read: not an object, or a newer `qlx` version.
pub fn check_source(src: &Value) -> Result<(), String> {
    if !src.is_object() { return Err("NOT A QLX SHOW".into()); }
    match src.get("qlx") { Some(v) if v.as_i64() == Some(1) => Ok(()), Some(_) => Err("SHOW FILE VERSION NOT SUPPORTED BY THIS BUILD".into()), None => Err("NOT A QLX SHOW".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(looks: &[(&str, i64)], fixtures: &[&str]) -> Value {
        let mut d = json!({ "qlx": 1, "name": "T", "spaces": {}, "profiles": {}, "fixtures": {}, "groups": {}, "presets": {}, "looks": {}, "overlays": {}, "effects": {}, "triggers": { "gpi": {}, "rosstalk": {}, "closures": {} } });
        for (id, lvl) in looks { d["looks"][*id] = json!({ "space": "main", "number": 1, "level": lvl }); }
        for f in fixtures { d["fixtures"][*f] = json!({ "space": "main", "address": 1 }); }
        d
    }
    fn part(s: &str, replace: bool, live_wins: bool, skip: &[&str]) -> Part { Part { section: s.into(), replace, live_wins, rename: false, skip: skip.iter().map(|s| s.to_string()).collect() } }

    #[test]
    fn merge_keeps_live_only_and_updates_the_rest() {
        let (cur, src) = (doc(&[("a", 1), ("live", 5)], &[]), doc(&[("a", 2), ("new", 3)], &[]));
        let n = apply_parts(&cur, &src, &[part("looks", false, false, &[])]);
        assert_eq!(n["looks"]["a"]["level"], 2);
        assert!(n["looks"].get("live").is_some() && n["looks"].get("new").is_some());
    }

    #[test]
    fn replace_removes_live_only_and_other_sections_stay() {
        let (cur, src) = (doc(&[("live", 5)], &["f1"]), doc(&[("new", 3)], &[]));
        let n = apply_parts(&cur, &src, &[part("looks", true, false, &[])]);
        assert!(n["looks"].get("live").is_none() && n["looks"].get("new").is_some());
        assert!(n["fixtures"].get("f1").is_some(), "patch untouched");
    }

    #[test]
    fn live_wins_and_skip_leave_live_items_alone() {
        let (cur, src) = (doc(&[("a", 1), ("b", 1), ("live", 5)], &[]), doc(&[("a", 2), ("b", 2), ("c", 2)], &[]));
        let m = apply_parts(&cur, &src, &[part("looks", false, true, &["c"])]);
        assert_eq!((m["looks"]["a"]["level"].clone(), m["looks"]["b"]["level"].clone()), (json!(1), json!(1)));
        assert!(m["looks"].get("c").is_none());
        let r = apply_parts(&cur, &src, &[part("looks", true, false, &["live", "a"])]);
        assert!(r["looks"].get("live").is_some(), "skipped live-only item stays");
        assert_eq!(r["looks"]["a"]["level"], 1, "skipped id keeps live");
        assert_eq!(r["looks"]["b"]["level"], 2);
    }

    #[test]
    fn triggers_are_picked_by_kind_and_name() {
        let mut cur = doc(&[], &[]);
        let mut src = doc(&[], &[]);
        cur["triggers"]["gpi"]["1"] = json!({ "do": "x" });
        src["triggers"]["gpi"]["2"] = json!({ "do": "y" });
        let n = apply_parts(&cur, &src, &[part("triggers", false, false, &[])]);
        assert!(n["triggers"]["gpi"].get("1").is_some() && n["triggers"]["gpi"].get("2").is_some());
        let r = apply_parts(&cur, &src, &[part("triggers", true, false, &[])]);
        assert!(r["triggers"]["gpi"].get("1").is_none() && r["triggers"]["gpi"].get("2").is_some());
    }

    #[test]
    fn a_merged_look_keeps_its_live_number_when_the_source_has_none() {
        let cur = doc(&[("a", 1)], &[]);
        let mut src = doc(&[("a", 2)], &[]);
        src["looks"]["a"].as_object_mut().unwrap().remove("number");
        assert_eq!(apply_parts(&cur, &src, &[part("looks", false, false, &[])])["looks"]["a"]["number"], 1);
    }

    #[test]
    fn overview_counts_new_changed_and_live_only() {
        let o = overview(&doc(&[("a", 1), ("live", 1), ("same", 1)], &[]), &doc(&[("a", 2), ("new", 1), ("same", 1)], &[]));
        let l = &o["looks"];
        assert_eq!((l["added"].clone(), l["changed"].clone(), l["liveOnly"].clone(), l["same"].clone()), (json!(["new"]), json!(["a"]), json!(["live"]), json!(1)));
    }

    #[test]
    fn parts_parse_in_fixed_order_and_refuse_junk() {
        let p = parse_parts(&json!([{ "section": "looks" }, { "section": "fixtures", "mode": "replace" }])).unwrap();
        assert_eq!(p[0].section, "fixtures");
        assert!(p[0].replace);
        assert!(parse_parts(&json!([])).is_err());
        assert!(parse_parts(&json!([{ "section": "accounts" }])).is_err());
        assert!(parse_parts(&json!([{ "section": "looks" }, { "section": "looks" }])).is_err());
    }

    #[test]
    fn rename_keeps_both_and_points_the_brought_in_items_at_the_new_id() {
        let cur = doc(&[("a", 1)], &[]);
        let mut src = doc(&[("a", 2), ("b", 2)], &[]);
        src["triggers"]["gpi"]["1"] = json!({ "op": "fire", "look": "a" });
        src["triggers"]["gpi"]["2"] = json!({ "op": "fire", "look": "b" });
        let mut l = part("looks", false, false, &[]);
        l.rename = true;
        let n = apply_parts(&cur, &src, &[l, part("triggers", false, false, &[])]);
        assert_eq!(n["looks"]["a"]["level"], 1, "live kept");
        assert_eq!(n["looks"]["a-2"]["level"], 2, "source copy under a free id");
        assert!(n["looks"]["a-2"].get("number").is_none(), "number is given fresh");
        assert_eq!(n["triggers"]["gpi"]["1"]["look"], "a-2");
        assert_eq!(n["triggers"]["gpi"]["2"]["look"], "b", "not renamed, not touched");
        // identical content is no collision
        let same = apply_parts(&cur, &doc(&[("a", 1)], &[]), &[{ let mut p = part("looks", false, false, &[]); p.rename = true; p }]);
        assert!(same["looks"].get("a-2").is_none());
    }

    #[test]
    fn needs_lists_unpicked_sections_the_source_has() {
        let mut src = doc(&[("a", 1)], &["f1"]);
        src["groups"]["g"] = json!({ "members": ["f1"] });
        let n = needs(&[part("looks", false, false, &[])], &src);
        assert_eq!(n, vec!["fixtures", "groups"], "fixtures and groups are in the source; presets, spaces are empty there");
        assert!(needs(&[part("fixtures", false, false, &[]), part("groups", false, false, &[]), part("looks", false, false, &[])], &src).is_empty());
    }

    #[test]
    fn a_part_export_is_a_source_with_only_those_sections() {
        let d = doc(&[("a", 1)], &["f1"]);
        let e = export(&d, &["looks".to_string()]);
        assert!(check_source(&e).is_ok());
        assert!(e.get("fixtures").is_none() && e["looks"]["a"].is_object());
    }

    #[test]
    fn newer_or_foreign_sources_are_refused() {
        assert!(check_source(&json!({ "qlx": 1 })).is_ok());
        assert!(check_source(&json!({ "qlx": 2 })).is_err());
        assert!(check_source(&json!({ "name": "x" })).is_err());
        assert!(check_source(&json!([1])).is_err());
    }
}
