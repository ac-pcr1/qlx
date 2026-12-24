//! Restore by part (`docs/design/part-restore.md`): chosen sections of another show merged into the live one. Pure: the
//! live document, the source document and the picks go in; the next document and a report of what needs a look come out.
//! The server checks the result, decides and applies.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::{json, Map, Value};

use super::import::{js_normalize, SECTIONS};

/// The name an operator types and reads for each section, in apply order.
pub fn word(sect: &str) -> &'static str {
    match sect {
        "spaces" => "SPACES", "profiles" => "PROFILES", "fixtures" => "PATCH", "groups" => "GROUPS", "presets" => "PALETTES",
        "looks" => "LOOKS", "overlays" => "OVERLAYS", "effects" => "FX", "triggers" => "TRIGGERS", "kiosks" => "KIOSKS",
        "decks" => "DECKS", _ => "",
    }
}

/// A space owns its universes and a trigger is a wire input: neither can be brought in under another name.
pub fn can_rename(sect: &str) -> bool { !matches!(sect, "spaces" | "triggers") }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Choice { Source, Live, Rename }
impl Choice {
    fn parse(s: &str) -> Option<Choice> { match s { "source" => Some(Choice::Source), "live" => Some(Choice::Live), "rename" => Some(Choice::Rename), _ => None } }
    pub fn name(self) -> &'static str { match self { Choice::Source => "source", Choice::Live => "live", Choice::Rename => "rename" } }
}

#[derive(Clone, Copy)]
struct Pick { replace: bool, conflict: Choice }

pub struct Opts {
    picks: HashMap<&'static str, Pick>,
    items: HashMap<(&'static str, String), Choice>,
    /// Bring along what a restored item needs and the live show does not have.
    deps: bool,
}

impl Opts {
    /// Is this section picked with REPLACE?
    pub fn replaces(&self, sect: &str) -> bool { self.picks.get(sect).is_some_and(|p| p.replace) }
}

fn section(s: &str) -> Option<&'static str> { SECTIONS.iter().copied().find(|x| *x == s) }

/// `{ sections: { looks: { mode, conflict } }, items: { looks: { day: "rename" } }, deps: true }`. Anything not understood
/// is refused, so a typo never widens what gets written.
pub fn parse_opts(v: &Value) -> Result<Opts, String> {
    let mut picks = HashMap::new();
    for (k, p) in v["sections"].as_object().ok_or("PICK SECTIONS")? {
        let sect = section(k).ok_or_else(|| format!("NO SECTION {}", k.to_uppercase()))?;
        let replace = match p["mode"].as_str() { None | Some("merge") => false, Some("replace") => true, Some(_) => return Err("MODE: MERGE OR REPLACE".into()) };
        let conflict = match p["conflict"].as_str() { None => Choice::Source, Some(c) => Choice::parse(c).ok_or("CONFLICT: SOURCE, LIVE OR RENAME")? };
        picks.insert(sect, Pick { replace, conflict });
    }
    if picks.is_empty() { return Err("PICK SECTIONS".into()); }
    let mut items = HashMap::new();
    for (k, m) in v["items"].as_object().into_iter().flatten() {
        let sect = section(k).ok_or_else(|| format!("NO SECTION {}", k.to_uppercase()))?;
        for (id, c) in m.as_object().into_iter().flatten() {
            let c = c.as_str().and_then(Choice::parse).ok_or("ITEM CHOICE: SOURCE, LIVE OR RENAME")?;
            if c == Choice::Rename && !can_rename(sect) { return Err(format!("{} CAN'T BE RENAMED", word(sect))); }
            items.insert((sect, id.clone()), c);
        }
    }
    Ok(Opts { picks, items, deps: v["deps"] != json!(false) })
}

// ---------------------------------------------------------------- items

/// Every item of a section by id (`_` keys are notes, not items). Triggers are two deep: "gpi 1", "rosstalk CUT 1".
pub fn items(doc: &Value, sect: &str) -> Vec<(String, Value)> {
    let Some(m) = doc[sect].as_object() else { return vec![] };
    if sect == "triggers" {
        m.iter().filter(|(k, _)| !k.starts_with('_'))
            .flat_map(|(k, t)| t.as_object().into_iter().flatten().filter(|(n, _)| !n.starts_with('_')).map(move |(n, v)| (format!("{k} {n}"), v.clone()))).collect()
    } else {
        m.iter().filter(|(k, _)| !k.starts_with('_')).map(|(k, v)| (k.clone(), v.clone())).collect()
    }
}

fn item<'a>(doc: &'a Value, sect: &str, id: &str) -> Option<&'a Value> {
    if sect == "triggers" {
        let (k, n) = id.split_once(' ')?;
        doc.get(sect)?.get(k)?.get(n)
    } else { doc.get(sect)?.get(id) }
}

fn put(doc: &mut Value, sect: &str, id: &str, v: Value) {
    if !doc[sect].is_object() { doc[sect] = json!({}); }
    if sect == "triggers" {
        let Some((k, n)) = id.split_once(' ') else { return };
        if !doc[sect][k].is_object() { doc[sect][k] = json!({}); }
        doc[sect][k][n] = v;
    } else { doc[sect][id] = v; }
}

fn take_out(doc: &mut Value, sect: &str, id: &str) {
    if sect == "triggers" {
        let Some((k, n)) = id.split_once(' ') else { return };
        if let Some(m) = doc[sect][k].as_object_mut() { m.shift_remove(n); }
    } else if let Some(m) = doc[sect].as_object_mut() { m.shift_remove(id); }
}

fn same(a: &Value, b: &Value) -> bool { js_normalize(a.clone()) == js_normalize(b.clone()) }

/// Whole-number keys first and ascending, as the show file has them.
fn numbers_first(m: &mut Map<String, Value>) {
    let (mut nums, rest): (Vec<_>, Vec<_>) = std::mem::take(m).into_iter().partition(|(k, _)| all_digits(k));
    nums.sort_by_key(|(k, _)| k.parse::<u64>().unwrap_or(u64::MAX));
    m.extend(nums);
    m.extend(rest);
}

// ---------------------------------------------------------------- references
/// What a reference points at: a section, or a "target" (a fixture id or a group id, one name space).
type Visit<'a> = dyn FnMut(&'static str, &str) -> Option<String> + 'a;

fn on_str(v: &mut Value, kind: &'static str, f: &mut Visit) {
    if let Some(s) = v.as_str() {
        if !s.is_empty() { if let Some(n) = f(kind, s) { *v = json!(n); } }
    }
}

fn on_list(v: &mut Value, kind: &'static str, f: &mut Visit) {
    match v.as_array_mut() {
        Some(a) => for x in a { on_str(x, kind, f) },
        None => on_str(v, kind, f),
    }
}

/// An object keyed by target (a `set`, a home or SAFE block, palette values).
fn on_keys(v: &mut Value, kind: &'static str, f: &mut Visit) {
    let Some(m) = v.as_object_mut() else { return };
    let mut changed = false;
    let out: Map<String, Value> = m.iter().map(|(k, x)| {
        let n = if k.starts_with('_') { None } else { f(kind, k) };
        changed |= n.is_some();
        (n.unwrap_or_else(|| k.clone()), x.clone())
    }).collect();
    if changed { *m = out; }
}

/// Every `{ "preset": id }` at any depth, and the targets of every `set` block.
fn on_nested(v: &mut Value, f: &mut Visit) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if k == "preset" { on_str(x, "presets", f); continue; }
                if k == "set" { on_keys(x, "target", f); }
                on_nested(x, f);
            }
        }
        Value::Array(a) => for x in a { on_nested(x, f) },
        _ => {}
    }
}

/// A trigger's command, or a list of them, with its `onOpen`.
fn on_command(v: &mut Value, f: &mut Visit) {
    match v {
        Value::Array(a) => for x in a { on_command(x, f) },
        Value::Object(m) => {
            for (k, kind) in [("look", "looks"), ("overlay", "overlays"), ("fx", "effects"), ("recipe", "effects"), ("space", "spaces")] {
                if let Some(x) = m.get_mut(k) { if *x != "all" { on_str(x, kind, f); } }
            }
            if let Some(x) = m.get_mut("onOpen") { on_command(x, f); }
        }
        _ => {}
    }
}

/// Every reference an item holds. `f` sees (kind, id) and may answer with the id to write instead.
fn refs(sect: &str, v: &mut Value, f: &mut Visit) {
    if !v.is_object() && !v.is_array() { return; }
    if sect == "triggers" { return on_command(v, f); }
    let Some(m) = v.as_object_mut() else { return };
    if let Some(x) = m.get_mut("space") { on_str(x, "spaces", f); }
    match sect {
        "fixtures" => if let Some(x) = m.get_mut("profile") { on_str(x, "profiles", f) },
        "groups" => if let Some(x) = m.get_mut("members") { on_list(x, "target", f) },
        "presets" => {
            if let Some(x) = m.get_mut("values") { on_keys(x, "target", f); }
            if let Some(x) = m.get_mut("profiles") { on_keys(x, "profiles", f); }
        }
        "looks" | "overlays" | "effects" => {
            if let Some(x) = m.get_mut("targets") { on_list(x, "target", f); }
            if let Some(x) = m.get_mut("excludedChannels") { on_list(x, "fixtures", f); }
            on_nested(v, f);
        }
        "spaces" => {
            if let Some(x) = m.get_mut("homePalette") { on_str(x, "presets", f); }
            for k in ["home", "safe"] {
                if let Some(x) = m.get_mut(k) { on_keys(x, "target", f); on_nested(x, f); }
            }
            for p in m.get_mut("talentPositions").and_then(|x| x.as_object_mut()).into_iter().flatten().map(|x| x.1) {
                for role in ["key", "fill", "back", "side"] {
                    if let Some(x) = p.get_mut(role) { on_str(x, "target", f); }
                    if let Some(x) = p.get_mut("roles").and_then(|r| r.get_mut(role)) { on_str(x, "target", f); }
                }
            }
        }
        "kiosks" => {
            for it in m.get_mut("items").and_then(|x| x.as_array_mut()).into_iter().flatten() {
                for (k, kind) in [("look", "looks"), ("overlay", "overlays"), ("fx", "effects")] {
                    if let Some(x) = it.get_mut(k) { on_str(x, kind, f); }
                }
            }
            for (k, kind) in [("groups", "groups"), ("fixtures", "fixtures"), ("palettes", "presets")] {
                if let Some(x) = m.get_mut(k) { on_list(x, kind, f); }
            }
            // custom tile names are keyed "look:day"
            if let Some(l) = m.get_mut("style").and_then(|s| s.get_mut("labels")).and_then(|l| l.as_object_mut()) {
                let out: Map<String, Value> = l.iter().map(|(k, x)| {
                    let n = k.split_once(':').and_then(|(w, id)| {
                        let kind = match w { "look" => "looks", "overlay" => "overlays", "fx" => "effects", _ => return None };
                        f(kind, id).map(|n| format!("{w}:{n}"))
                    });
                    (n.unwrap_or_else(|| k.clone()), x.clone())
                }).collect();
                *l = out;
            }
        }
        "decks" => {
            for page in m.get_mut("pages").and_then(|x| x.as_array_mut()).into_iter().flatten() {
                for key in page.get_mut("keys").and_then(|x| x.as_object_mut()).into_iter().flatten().map(|x| x.1) {
                    let kind = match key.get("do").and_then(|d| d.as_str()) { Some("look") => Some("looks"), Some("overlay") => Some("overlays"), Some("fx") => Some("effects"), _ => None };
                    if let (Some(kind), Some(x)) = (kind, key.get_mut("id")) { on_str(x, kind, f); }
                    if let Some(x) = key.get_mut("space") { if *x != "all" { on_str(x, "spaces", f); } }
                }
            }
            if let Some(x) = m.get_mut("dials") { on_list(x, "spaces", f); }
        }
        _ => {}
    }
}

fn refs_of(sect: &str, v: &Value) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = vec![];
    let mut v = v.clone();
    refs(sect, &mut v, &mut |k, id| { if !out.iter().any(|(a, b)| *a == k && b == id) { out.push((k, id.to_string())); } None });
    out
}

/// The section a "target" reference means in `doc`: a fixture of that id, else a group.
fn resolve_kind(doc: &Value, kind: &'static str, id: &str) -> &'static str {
    match kind { "target" => if item(doc, "fixtures", id).is_some() { "fixtures" } else { "groups" }, k => k }
}

fn exists(doc: &Value, kind: &'static str, id: &str) -> bool { item(doc, resolve_kind(doc, kind, id), id).is_some() }

/// An effect from the old sections (`fx`, `effectsBus.recipes`): it does nothing, but a trigger or kiosk may still name it.
fn retired<'a>(doc: &'a Value, id: &str) -> Option<&'a Value> {
    doc["fx"].get(id).or_else(|| doc["effectsBus"]["recipes"].get(id))
}

/// Carry the old effects `v` names from `from` into `to`, so the name stays a warning there and not an error.
fn carry_retired(to: &mut Value, from: &Value, sect: &str, v: &Value) {
    for (kind, id) in refs_of(sect, v) {
        if kind != "effects" || item(to, kind, &id).is_some() || retired(to, &id).is_some() { continue; }
        let Some(def) = retired(from, &id) else { continue };
        if !to["fx"].is_object() { to["fx"] = json!({}); }
        to["fx"][id.as_str()] = def.clone();
    }
}

/// References to things `doc` does not hold.
fn dangling(doc: &Value) -> Vec<(&'static str, String, &'static str, String)> {
    let mut out = vec![];
    for sect in SECTIONS {
        for (id, v) in items(doc, sect) {
            for (kind, to) in refs_of(sect, &v) {
                if !exists(doc, kind, &to) && !(kind == "effects" && retired(doc, &to).is_some()) { out.push((sect, id.clone(), kind, to)); }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- names and numbers
fn all_digits(s: &str) -> bool { !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) }

/// A free id for a renamed item: the next free number for a numbered id, else `id-2`, `id-3` … Fixtures and groups share
/// one name space.
fn free_id(cur: &Value, src: &Value, taken: &HashSet<(&'static str, String)>, sect: &'static str, id: &str) -> String {
    let spaces: &[&str] = if matches!(sect, "fixtures" | "groups") { &["fixtures", "groups"] } else { std::slice::from_ref(&sect) };
    let used = |n: &str| spaces.iter().any(|s| item(cur, s, n).is_some() || item(src, s, n).is_some() || taken.iter().any(|(a, b)| a == s && b == n));
    match id.parse::<u64>() {
        Ok(n) if all_digits(id) => (n.saturating_add(1)..).map(|n| n.to_string()).find(|n| !used(n)).unwrap_or_default(),
        _ => (2u32..).map(|n| format!("{id}-{n}")).find(|n| !used(n)).unwrap_or_default(),
    }
}

fn name_key(sect: &str) -> &'static str { if sect == "fixtures" { "label" } else { "name" } }

/// The pool an item's number is unique in: looks, overlays and FX per space, palettes per kind, groups across the show.
fn pool(sect: &str, v: &Value) -> Option<String> {
    match sect {
        "looks" | "overlays" | "effects" => Some(v["space"].as_str().unwrap_or("").to_string()),
        "presets" => Some(v["palette"].as_str().unwrap_or("all").to_string()),
        "groups" => Some(String::new()),
        _ => None,
    }
}

fn number_json(n: f64) -> Value { if n.fract() == 0.0 { json!(n as i64) } else { json!(n) } }

// ---------------------------------------------------------------- patch
fn footprint(doc: &Value, f: &Value) -> Option<u16> {
    let m = &doc["profiles"][f["profile"].as_str()?]["modes"][f["mode"].as_str()?];
    super::profile::norm_mode(m, "mode").0.map(|m| m.footprint)
}

/// Primary and "also" addresses as (universe, address).
fn placements(f: &Value) -> Vec<(u16, u16)> {
    let num = |v: &Value| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).and_then(|n| u16::try_from(n).ok());
    let mut out: Vec<(u16, u16)> = num(&f["universe"]).zip(num(&f["address"])).into_iter().collect();
    for x in f["also"].as_array().into_iter().flatten() {
        let p = match x.as_str() {
            Some(s) => s.split_once('/').and_then(|(u, a)| u.parse().ok().zip(a.parse().ok())),
            None => num(&x["universe"]).zip(num(&x["address"])),
        };
        out.extend(p);
    }
    out
}

fn universes(doc: &Value, space: &str) -> Vec<u16> {
    let u = &doc["spaces"][space]["universes"];
    let mut out: Vec<u16> = match (u.as_object(), u.as_array()) {
        (Some(m), _) => m.keys().filter_map(|k| k.parse().ok()).collect(),
        (_, Some(a)) => a.iter().filter_map(|x| x.as_u64().and_then(|n| u16::try_from(n).ok())).collect(),
        _ => vec![],
    };
    out.sort_unstable();
    out
}

fn place(u: u16, a: u16) -> String { format!("{u}/{a:03}") }

/// The first gap of `w` slots: from the address wanted to the end of its universe, then the start of it, then the space's others.
fn next_free(occ: &HashMap<(u16, u16), String>, unis: &[u16], w: u16, from: (u16, u16)) -> Option<(u16, u16)> {
    if w == 0 || w > 512 { return None; }
    let free = |u: u16, a: u16| (a..a + w).all(|i| !occ.contains_key(&(u, i)));
    let start = unis.iter().position(|u| *u == from.0).unwrap_or(0);
    for n in 0..unis.len() {
        let u = unis[(start + n) % unis.len()];
        let first = if n == 0 { from.1.clamp(1, 512) } else { 1 };
        if let Some(a) = (first..=513 - w).chain(1..first.min(513 - w)).find(|a| free(u, *a)) { return Some((u, a)); }
    }
    None
}

/// Restored channels that land on channels the result already has, each with the first gap that would hold it.
fn overlaps(next: &Value, incoming: &HashSet<String>) -> Vec<Value> {
    let mut occ: HashMap<(u16, u16), String> = HashMap::new();
    let claim = |occ: &mut HashMap<(u16, u16), String>, id: &str, at: (u16, u16), w: u16| {
        for a in at.1..at.1.saturating_add(w) { occ.entry((at.0, a)).or_insert_with(|| id.to_string()); }
    };
    let all = items(next, "fixtures");
    for (id, f) in all.iter().filter(|(id, _)| !incoming.contains(id)) {
        let Some(w) = footprint(next, f) else { continue };
        for p in placements(f) { claim(&mut occ, id, p, w); }
    }
    let mut out = vec![];
    for (id, f) in all.iter().filter(|(id, _)| incoming.contains(id)) {
        let Some(w) = footprint(next, f) else { continue };
        for p in placements(f) {
            if let Some(other) = (p.1..p.1.saturating_add(w)).find_map(|a| occ.get(&(p.0, a)).cloned()) {
                let free = next_free(&occ, &universes(next, f["space"].as_str().unwrap_or("")), w, p).map(|(u, a)| place(u, a));
                out.push(json!({ "id": id, "with": other, "at": place(p.0, p.1), "free": free }));
            }
            claim(&mut occ, id, p, w);
        }
    }
    out
}

// ---------------------------------------------------------------- export
/// The sections a part file was written for (`_part`). The rest of such a file holds only what those need.
pub fn part_of(doc: &Value) -> Option<Vec<&'static str>> {
    doc["_part"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().and_then(section)).collect())
}

/// The picked sections of `cur` as a show file of their own, with what they point at so that it loads by itself.
pub fn export(cur: &Value, picked: &[&str]) -> Result<Value, String> {
    let mut chosen: Vec<&'static str> = vec![];
    for p in picked {
        let sect = section(p).ok_or_else(|| format!("NO SECTION {}", p.to_uppercase()))?;
        if items(cur, sect).is_empty() { return Err(format!("NOTHING IN {}", word(sect))); }
        if !chosen.contains(&sect) { chosen.push(sect); }
    }
    if chosen.is_empty() { return Err("PICK SECTIONS".into()); }
    chosen.sort_by_key(|s| SECTIONS.iter().position(|x| x == s));

    let mut keep: HashSet<(&'static str, String)> = HashSet::new();
    let mut queue: Vec<(&'static str, String)> = chosen.iter().flat_map(|s| items(cur, s).into_iter().map(move |(id, _)| (*s, id))).collect();
    let mut recordings = Map::new();
    let home = cur["homePalette"].as_str();
    loop {
        while let Some((sect, id)) = queue.pop() {
            let Some(v) = item(cur, sect, &id) else { continue };
            if !keep.insert((sect, id.clone())) { continue; }
            for (kind, to) in refs_of(sect, v) { queue.push((resolve_kind(cur, kind, &to), to)); }
            // a space without a home palette of its own rests on the show's
            if sect == "spaces" { if let Some(h) = home { queue.push(("presets", h.to_string())); } }
            // a trigger or deck key that plays a recording needs its settings, and the space they name
            for rec in recording_ids(sect, v) {
                let def = &cur["recordings"][rec.as_str()];
                if def.is_object() {
                    if let Some(sp) = def["space"].as_str() { queue.push(("spaces", sp.to_string())); }
                    recordings.insert(rec, def.clone());
                }
            }
        }
        // a show file needs a space, and nothing picked may point at one (fixture types alone)
        if keep.iter().any(|(s, _)| *s == "spaces") { break; }
        queue = items(cur, "spaces").into_iter().map(|(id, _)| ("spaces", id)).collect();
        if queue.is_empty() { break; }
    }

    let names = chosen.iter().map(|s| word(s)).collect::<Vec<_>>().join(", ");
    let name = cur["name"].as_str().unwrap_or("Untitled");
    let mut out = json!({ "qlx": 1, "name": format!("{name} (PART: {names})"), "_part": chosen, "output": cur["output"],
        "spaces": {}, "profiles": {}, "fixtures": {}, "groups": {}, "presets": {}, "looks": {}, "overlays": {}, "effects": {},
        "triggers": { "gpi": {}, "rosstalk": {}, "closures": {} } });
    if out["output"].is_null() { out.as_object_mut().unwrap().shift_remove("output"); }
    for sect in SECTIONS {
        for (id, v) in items(cur, sect) {
            if keep.contains(&(sect, id.clone())) {
                carry_retired(&mut out, cur, sect, &v);
                put(&mut out, sect, &id, v);
            }
        }
    }
    if let Some(h) = home { if keep.contains(&("presets", h.to_string())) { out["homePalette"] = json!(h); } }
    if !recordings.is_empty() { out["recordings"] = Value::Object(recordings); }
    Ok(out)
}

fn recording_ids(sect: &str, v: &Value) -> Vec<String> {
    fn commands(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| commands(x, out)),
            Value::Object(m) => {
                if let Some(r) = m.get("rec").and_then(Value::as_str) { out.push(r.to_string()); }
                if let Some(x) = m.get("onOpen") { commands(x, out); }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    if sect == "triggers" { commands(v, &mut out); }
    if sect == "decks" {
        for page in v["pages"].as_array().into_iter().flatten() {
            for key in page["keys"].as_object().into_iter().flatten().map(|x| x.1) {
                if key["do"] == "rec" { out.extend(key["id"].as_str().map(String::from)); }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- plan
pub struct Plan { pub next: Value, pub report: Value }

struct Incoming { sect: &'static str, id: String, new_id: String, v: Value }

/// The live show with the picked parts of `src` brought in. Never writes anything; the report says what was decided.
pub fn plan(cur: &Value, src: &Value, o: &Opts) -> Plan {
    let mut next = cur.clone();
    let order: Vec<(&'static str, Pick)> = SECTIONS.iter().filter_map(|s| o.picks.get(s).map(|p| (*s, *p))).collect();
    let choice = |sect: &'static str, id: &str, p: Pick| o.items.get(&(sect, id.to_string())).copied().unwrap_or(p.conflict);

    // 1. Renames. A rename rewrites references, which can change an item that was identical to the live one, so look
    //    again until nothing new needs a name.
    let mut renamed: IndexMap<(&'static str, String), String> = IndexMap::new();
    let mut taken: HashSet<(&'static str, String)> = HashSet::new();
    let mut kept_names: Vec<Value> = vec![];
    let rewrite = |sect: &str, v: &Value, renamed: &IndexMap<(&'static str, String), String>| -> Value {
        let mut v = v.clone();
        if !renamed.is_empty() { refs(sect, &mut v, &mut |kind, id| renamed.get(&(resolve_kind(src, kind, id), id.to_string())).cloned()); }
        v
    };
    loop {
        let mut more = false;
        for (sect, p) in &order {
            for (id, v) in items(src, sect) {
                let Some(live) = item(cur, sect, &id) else { continue };
                if renamed.contains_key(&(*sect, id.clone())) || choice(sect, &id, *p) != Choice::Rename || !can_rename(sect) || same(live, &rewrite(sect, &v, &renamed)) { continue; }
                let new_id = free_id(cur, src, &taken, sect, &id);
                taken.insert((sect, new_id.clone()));
                renamed.insert((sect, id), new_id);
                more = true;
            }
        }
        if !more { break; }
    }

    // 2. What comes over from the picked sections.
    let mut incoming: Vec<Incoming> = vec![];
    let mut collisions: Vec<Value> = vec![];
    for (sect, p) in &order {
        for (id, v) in items(src, sect) {
            let new_id = renamed.get(&(*sect, id.clone())).cloned();
            let written = rewrite(sect, &v, &renamed);
            if let Some(live) = item(cur, sect, &id) {
                if new_id.is_none() && same(live, &written) { continue; }
                let mut c = choice(sect, &id, *p);
                // A space or a trigger can't be renamed: the live one stays, and the report says so.
                if c == Choice::Rename && !can_rename(sect) { c = Choice::Live; kept_names.push(json!({ "section": sect, "id": id })); }
                collisions.push(json!({ "section": sect, "id": id, "name": v[name_key(sect)].as_str(), "choice": c.name(), "newId": new_id, "canRename": can_rename(sect) }));
                if c == Choice::Live { continue; }
            }
            incoming.push(Incoming { sect, new_id: new_id.unwrap_or_else(|| id.clone()), id, v });
        }
    }

    // 3. What those need that the live show will not have.
    let replaced = |sect: &str| o.replaces(sect);
    let stays = |sect: &'static str, id: &str| item(cur, sect, id).is_some() && (!replaced(sect) || item(src, sect, id).is_some());
    let mut included: Vec<Value> = vec![];
    let mut live_used: Vec<Value> = vec![];
    let mut coming: HashSet<(&'static str, String)> = incoming.iter().map(|i| (i.sect, i.id.clone())).collect();
    let mut noted: HashSet<(&'static str, String)> = HashSet::new();
    let mut k = 0;
    while k < incoming.len() {
        let (from_sect, from_id) = (incoming[k].sect, incoming[k].id.clone());
        let needs = refs_of(from_sect, &incoming[k].v);
        k += 1;
        let by = format!("{} {from_id}", word(from_sect));
        for (kind, id) in needs {
            let sect = resolve_kind(src, kind, &id);
            if coming.contains(&(sect, id.clone())) { continue; }
            let there = item(src, sect, &id);
            if stays(sect, &id) {
                let differs = there.is_some_and(|v| !same(v, item(cur, sect, &id).unwrap_or(&Value::Null)));
                if differs && noted.insert((sect, id.clone())) { live_used.push(json!({ "section": sect, "id": id, "neededBy": by })); }
            } else if let (Some(v), true) = (there, o.deps) {
                included.push(json!({ "section": sect, "id": id, "neededBy": by }));
                coming.insert((sect, id.clone()));
                incoming.push(Incoming { sect, id: id.clone(), new_id: id, v: v.clone() });
            }
        }
    }

    // 4. The next document.
    let mut absent: Vec<&str> = vec![];
    for (sect, p) in &order {
        if !p.replace { continue; }
        if !src[*sect].is_object() { absent.push(sect); }
        for (id, _) in items(cur, sect) { if item(src, sect, &id).is_none() { take_out(&mut next, sect, &id); } }
    }
    // Numbers: what stays keeps its number; a restored item that would share one takes the next free.
    let mut used: HashMap<(&str, String), Vec<f64>> = HashMap::new();
    let written: HashSet<(&str, &str)> = incoming.iter().map(|i| (i.sect, i.new_id.as_str())).collect();
    for sect in SECTIONS {
        for (id, v) in items(&next, sect) {
            if written.contains(&(sect, id.as_str())) { continue; }
            if let (Some(pl), Some(n)) = (pool(sect, &v), v["number"].as_f64()) { used.entry((sect, pl)).or_default().push(n); }
        }
    }
    let mut renumbered: Vec<Value> = vec![];
    // the live names per section, read once: a section can hold hundreds of large items
    let mut names: HashMap<&str, HashSet<String>> = HashMap::new();
    for i in &incoming {
        let mut v = rewrite(i.sect, &i.v, &renamed);
        if i.new_id != i.id {
            // two things with one name can't be told apart on a button or in a command
            if let Some(name) = v[name_key(i.sect)].as_str().map(String::from) {
                let held = names.entry(i.sect).or_insert_with(|| items(cur, i.sect).iter().filter_map(|(_, x)| x[name_key(i.sect)].as_str().map(str::to_lowercase)).collect());
                if held.contains(&name.to_lowercase()) {
                    if let Some(n) = (2u32..).map(|n| format!("{name} {n}")).find(|n| !held.contains(&n.to_lowercase())) { v[name_key(i.sect)] = json!(n); }
                }
            }
        }
        if let (Some(pl), Some(n)) = (pool(i.sect, &v), v["number"].as_f64()) {
            let taken = used.entry((i.sect, pl)).or_default();
            if taken.contains(&n) {
                let free = (1..).map(f64::from).find(|n| !taken.contains(n)).unwrap_or(1.0);
                renumbered.push(json!({ "section": i.sect, "id": i.new_id, "from": number_json(n), "to": number_json(free) }));
                v["number"] = number_json(free);
                taken.push(free);
            } else { taken.push(n); }
        }
        if o.deps { carry_retired(&mut next, src, i.sect, &v); }
        put(&mut next, i.sect, &i.new_id, v);
    }
    // Channel numbers stay in order. Values are left exactly as they were, so nothing reads as changed that was not.
    for (sect, _) in incoming.iter().map(|i| (i.sect, ())).collect::<HashMap<_, _>>() {
        if let Some(m) = next[sect].as_object_mut() { numbers_first(m); }
    }

    // 5. What to tell the operator before anything is written.
    let before: HashSet<_> = dangling(cur).into_iter().collect();
    let missing: Vec<Value> = dangling(&next).into_iter().filter(|d| !before.contains(d)).map(|(sect, id, kind, to)| {
        let needs = resolve_kind(src, kind, &to);
        json!({ "section": sect, "id": id, "needs": needs, "ref": to, "inSource": item(src, needs, &to).is_some() })
    }).collect();
    let patched: HashSet<String> = incoming.iter().filter(|i| i.sect == "fixtures").map(|i| i.new_id.clone()).collect();
    let report = json!({
        "collisions": collisions,
        "renamed": renamed.iter().map(|((s, a), b)| json!({ "section": s, "from": a, "to": b })).collect::<Vec<_>>(),
        "renumbered": renumbered, "included": included, "liveUsed": live_used, "keptNames": kept_names, "absent": absent,
        "missing": missing, "overlaps": overlaps(&next, &patched),
    });
    Plan { next, report }
}

#[cfg(test)]
#[path = "part_tests.rs"]
mod tests;
