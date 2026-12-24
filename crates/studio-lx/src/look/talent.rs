//! Talent people library and position assignments. Trims are signed intensity points relative to the current look
//! (KEY -15 turns a look at 85 into 70). Assignments live in the runtime; people live in the show file.
//! Port of `talent.js`.
use indexmap::IndexMap;
use serde_json::Value;
use std::collections::HashSet;

use super::resolve::SpaceState;
use super::show::{Show, Space};

pub const ROLES: [&str; 4] = ["key", "fill", "back", "side"];

#[derive(Debug, Clone, Default)]
pub struct Talent {
    pub name: String,
    pub cct: Option<f64>,
    pub trims: IndexMap<String, f64>,
    pub overrides: IndexMap<String, IndexMap<String, f64>>,
    pub short: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TalentPos {
    pub id: String,
    pub name: String,
    /// key, fill, back, side
    pub roles: [Option<String>; 4],
}

fn up(s: &str) -> String { s.to_uppercase() }

fn num_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
        Value::Bool(b) => Some(*b as u8 as f64),
        Value::Null => Some(0.0),
        _ => None,
    }
}

fn blank(v: Option<&Value>) -> bool { v.map_or(true, |v| v.is_null() || *v == "") }

pub fn compile_talent(raw: &Value, errors: &mut Vec<String>) -> IndexMap<String, Talent> {
    let mut out = IndexMap::new();
    let sect = match raw.get("talent") { None | Some(Value::Null) => return out, Some(s) => s };
    let Some(sect) = sect.as_object() else { errors.push("\"talent\" must be an object keyed by id".into()); return out };
    for (id, p) in sect {
        if id.starts_with('_') { continue; }
        let ok = id.as_bytes().first().map_or(false, |b| b.is_ascii_alphanumeric()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
        if !ok { errors.push(format!("talent id \"{id}\" is invalid")); continue; }
        let Some(p) = p.as_object().filter(|_| crate::util::truthy(&sect[id])) else { errors.push(format!("talent \"{id}\" must be an object")); continue };
        let mut trims = IndexMap::new();
        for role in ROLES {
            let v = p.get("trims").and_then(|t| t.get(role));
            if blank(v) { continue; }
            match v.and_then(num_of) { Some(n) => { trims.insert(role.to_string(), n); } None => errors.push(format!("talent \"{id}\" trim {role} must be a number")) }
        }
        let mut overrides = IndexMap::new();
        for (pos, ov) in p.get("overrides").and_then(|o| o.as_object()).into_iter().flatten() {
            let Some(ov) = ov.as_object().filter(|_| crate::util::truthy(&p["overrides"][pos])) else { continue };
            let mut row = IndexMap::new();
            for role in ROLES {
                let v = ov.get(role);
                if blank(v) { continue; }
                if let Some(n) = v.and_then(num_of) { row.insert(role.to_string(), n); }
            }
            if !row.is_empty() { overrides.insert(pos.clone(), row); }
        }
        let name = p.get("name").filter(|n| crate::util::truthy(n)).map(|n| n.as_str().map(String::from).unwrap_or_else(|| n.to_string())).unwrap_or_else(|| id.clone());
        out.insert(id.clone(), Talent {
            name,
            short: p.get("short").filter(|n| crate::util::truthy(n)).map(|n| n.as_str().map(String::from).unwrap_or_else(|| n.to_string())),
            cct: if blank(p.get("cct")) { None } else { p.get("cct").and_then(num_of) },
            trims, overrides,
        });
    }
    out
}

pub fn compile_positions(raw_space: &Value, errors: &mut Vec<String>, space_id: &str) -> Vec<TalentPos> {
    let raw = match raw_space.get("talentPositions") { None | Some(Value::Null) => return vec![], Some(r) => r };
    let Some(m) = raw.as_object() else { errors.push(format!("Space {space_id}: talentPositions must be an object")); return vec![] };
    let mut out = vec![];
    for (id, p) in m {
        if id.starts_with('_') { continue; }
        let Some(po) = p.as_object().filter(|_| crate::util::truthy(p)) else { errors.push(format!("Space {space_id}: talentPositions.{id} must be an object")); continue };
        let role = |r: &str| po.get(r).filter(|v| crate::util::truthy(v)).or_else(|| po.get("roles").and_then(|x| x.get(r)).filter(|v| crate::util::truthy(v))).and_then(|v| v.as_str()).map(String::from);
        out.push(TalentPos {
            id: id.clone(),
            name: po.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).unwrap_or(id).to_string(),
            roles: [role("key"), role("fill"), role("back"), role("side")],
        });
    }
    out
}

pub fn find_talent<'a>(show: &'a Show, r: &str) -> Option<(&'a str, &'a Talent)> {
    if r.is_empty() { return None; }
    let want = up(r);
    show.talent.iter().find(|(id, p)| up(id) == want || up(&p.name) == want || p.short.as_deref().map_or(false, |s| up(s) == want)).map(|(id, p)| (id.as_str(), p))
}

pub fn find_position<'a>(space: &'a Space, r: &str) -> Option<&'a TalentPos> {
    let want = up(r).split_whitespace().collect::<Vec<_>>().join("_");
    let norm = |s: &str| up(s).split_whitespace().collect::<Vec<_>>().join("_");
    space.talent_positions.iter().find(|p| up(&p.id) == want || norm(&p.name) == want)
}

fn members_of(show: &Show, r: &str) -> Vec<String> {
    if show.fixtures.contains_key(r) { return vec![r.to_string()]; }
    let Some(g) = show.groups.get(r) else { return vec![] };
    let mut out: Vec<String> = vec![];
    let mut seen = HashSet::new();
    for m in &g.members { for f in members_of(show, m) { if seen.insert(f.clone()) { out.push(f); } } }
    out
}

pub fn trim_of(person: &Talent, role: &str, pos: &str) -> f64 {
    person.overrides.get(pos).and_then(|o| o.get(role)).copied().unwrap_or_else(|| person.trims.get(role).copied().unwrap_or(0.0))
}

fn in_space(show: &Show, space: &Space, f: &str) -> bool {
    space.fixtures.iter().any(|x| x == f) || show.fixtures.get(f).map_or(false, |x| x.space == space.id)
}

/// A position's fixtures in this space, role by role.
pub fn position_fixtures(show: &Show, space: &Space, pos: &TalentPos) -> Vec<(&'static str, String)> {
    ROLES.iter().enumerate().filter_map(|(i, role)| Some((*role, pos.roles[i].as_ref()?)))
        .flat_map(|(role, group)| members_of(show, group).into_iter().filter(|f| in_space(show, space, f)).map(move |f| (role, f))).collect()
}

/// Absolute intensities (and CCT) for an assignment, given the state under talent.
fn entries(show: &Show, space: &Space, pos: &TalentPos, person: &Talent, under: &SpaceState) -> Vec<(String, &'static str, f64)> {
    let mut out = vec![];
    for (i, role) in ROLES.iter().enumerate() {
        let Some(group) = &pos.roles[i] else { continue };
        let trim = trim_of(person, role, &pos.id);
        for f in members_of(show, group) {
            if !in_space(show, space, &f) { continue; }
            let Some(base) = under.get(&f).and_then(|o| o.get("intensity")) else { continue };
            out.push((f, "intensity", (base + trim).clamp(0.0, 100.0)));
        }
    }
    if let Some(d) = person.cct {
        for (i, _) in ROLES.iter().enumerate() {
            let Some(group) = &pos.roles[i] else { continue };
            for f in members_of(show, group) {
                if !in_space(show, space, &f) { continue; }
                let Some(base) = under.get(&f).and_then(|o| o.get("cct")) else { continue };
                out.push((f, "cct", (base + d).clamp(1000.0, 20000.0)));
            }
        }
    }
    out
}

pub fn apply_talent(show: &Show, space: &Space, st: &mut SpaceState, assign: &IndexMap<String, String>) {
    if space.talent_positions.is_empty() { return; }
    for pos in &space.talent_positions {
        let Some(pid) = assign.get(&pos.id) else { continue };
        let Some(person) = show.talent.get(pid) else { continue };
        for (f, p, v) in entries(show, space, pos, person, st) {
            st.entry(f).or_default().insert(p.to_string(), v);
        }
    }
}
