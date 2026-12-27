//! Demo shows (`examples/`), the empty show and the show wizard. Port of `demos.js`, with starter effects.
//! The starter shows are built into the program. A folder of them on disk replaces the built-in set: there the list is
//! `demos.json` if present, otherwise every `*.qlx.json`.
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// The starter shows, so every install has them: the installers and zips carry the program and no `examples/` folder.
/// A new file in `examples/demos.json` needs its line here (the tests check).
macro_rules! built_in {
    ($($f:literal),+) => { &[$(($f, include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/", $f)))),+] };
}
const BUILT_IN: &[(&str, &str)] = built_in!("demos.json", "remote-show.qlx.json", "film-set.qlx.json", "corporate-install.qlx.json", "tv-studio.qlx.json", "tv-station.qlx.json");
/// Stands for the built-in set where a folder is expected.
const BUILT_IN_DIR: &str = "<built-in>";

/// Where the demos are: `QLX_EXAMPLES`, else `examples/` beside the program or `./examples` (with a `demos.json`),
/// else the built-in set.
pub fn examples_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("QLX_EXAMPLES") { return PathBuf::from(d); }
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("examples")));
    beside.into_iter().chain([PathBuf::from("examples")]).find(|p| p.join("demos.json").is_file()).unwrap_or_else(|| BUILT_IN_DIR.into())
}

fn read_json(p: &Path) -> Option<Value> {
    if p.parent() == Some(Path::new(BUILT_IN_DIR)) {
        return BUILT_IN.iter().find(|(f, _)| p.file_name().is_some_and(|n| n == *f)).and_then(|(_, text)| serde_json::from_str(text).ok());
    }
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

fn strip_json(name: &str) -> String {
    let n = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let l = n.to_lowercase();
    if l.ends_with(".qlx.json") { n[..n.len() - 9].to_string() } else if l.ends_with(".json") { n[..n.len() - 5].to_string() } else { n.to_string() }
}

fn count(o: Option<&Value>) -> usize { o.and_then(|v| v.as_object()).map_or(0, |m| m.keys().filter(|k| !k.starts_with('_')).count()) }

/// "Demo show: film set. Made-up rig, ... dimmer." to "Made-up rig, ... dimmer."
pub fn describe(doc: &Value) -> String {
    let about = doc.get("_about").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).or_else(|| doc.get("description").and_then(|v| v.as_str())).unwrap_or("");
    let mut a = about.trim_start();
    if a.get(..10).map_or(false, |h| h.eq_ignore_ascii_case("demo show:")) {
        if let Some(i) = a.find('.') { a = a[i + 1..].trim_start(); } else { a = &a[a.len()..]; }
    }
    // first sentence: up to a '.' followed by whitespace or the end
    let b = a.as_bytes();
    for i in 0..b.len() { if b[i] == b'.' && (i + 1 == b.len() || b[i + 1].is_ascii_whitespace()) { return a[..=i].trim().to_string(); } }
    a.trim().to_string()
}

pub fn list_demos(dir: &Path) -> Vec<Value> {
    let manifest = read_json(&dir.join("demos.json"));
    let entries: Option<Vec<Value>> = match &manifest {
        Some(Value::Array(a)) => Some(a.clone()),
        Some(m) => m.get("demos").and_then(|d| d.as_array()).cloned(),
        None => None,
    };
    let files: Vec<(Value, PathBuf)> = match entries {
        Some(es) => es.into_iter().filter(|e| e.get("file").map_or(false, |f| f.is_string())).map(|e| { let f = dir.join(e["file"].as_str().unwrap().rsplit(['/', '\\']).next().unwrap()); (e, f) }).collect(),
        None => {
            let mut fs: Vec<String> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|f| f.to_lowercase().ends_with(".qlx.json")).collect()).unwrap_or_default();
            fs.sort();
            fs.into_iter().map(|f| (json!({}), dir.join(f))).collect()
        }
    };
    let mut out = vec![];
    for (e, file) in files {
        let Some(doc) = read_json(&file).filter(|d| d.is_object()) else { continue };
        let id0 = strip_json(&file.to_string_lossy());
        let space_list: Vec<Value> = doc.get("spaces").and_then(|s| s.as_object()).map(|m| m.iter().filter(|(k, _)| !k.starts_with('_')).map(|(id, s)| {
            let mut unis: Vec<i64> = match s.get("universes") {
                Some(Value::Array(a)) => a.iter().filter_map(|u| u.as_i64().or_else(|| u.as_str().and_then(|x| x.parse().ok()))).collect(),
                Some(Value::Object(o)) => o.keys().filter_map(|k| k.parse().ok()).collect(),
                _ => vec![],
            };
            unis.sort();
            json!({ "id": id, "name": s.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).unwrap_or(id), "universes": unis })
        }).collect()).unwrap_or_default();
        let preset_list: Vec<Value> = doc.get("presets").and_then(|s| s.as_object()).map(|m| m.iter().filter(|(k, _)| !k.starts_with('_')).take(16).map(|(id, p)| {
            json!({ "id": id, "name": p.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).unwrap_or(id), "palette": p.get("palette").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).unwrap_or("all"), "number": p.get("number").cloned().unwrap_or(Value::Null) })
        }).collect()).unwrap_or_default();
        let manifest_id = e.get("id").map(|v| match v { Value::String(s) => s.trim().to_string(), o => o.to_string() }).filter(|s| !s.is_empty());
        let name = e.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).map(String::from).or_else(|| doc.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).map(String::from)).unwrap_or_else(|| id0.clone());
        let name = if name.get(..5).map_or(false, |h| h.eq_ignore_ascii_case("demo:")) { name[5..].trim_start().to_string() } else { name };
        out.push(json!({
            "id": strip_json(&manifest_id.unwrap_or(id0)), "file": file.display().to_string(), "name": name,
            "description": e.get("description").and_then(|d| d.as_str()).map(String::from).unwrap_or_else(|| describe(&doc)),
            "showKind": e.get("showKind").and_then(|d| d.as_str()).filter(|s| !s.is_empty()).or_else(|| doc.get("showKind").and_then(|d| d.as_str())).unwrap_or(""),
            "spaces": count(doc.get("spaces")), "fixtures": count(doc.get("fixtures")), "looks": count(doc.get("looks")), "presets": count(doc.get("presets")),
            "spaceList": space_list, "presetList": preset_list,
        }));
    }
    out
}

/// The demo's show, fresh from its file: (demo summary, doc).
pub fn read_demo(id: &str, dir: &Path) -> Option<(Value, Value)> {
    let want = strip_json(&id.to_lowercase());
    let d = list_demos(dir).into_iter().find(|d| d["id"] == want.as_str())?;
    let doc = read_json(Path::new(d["file"].as_str()?))?;
    Some((d, doc))
}

pub fn is_empty_show(doc: &Value) -> bool { count(doc.get("fixtures")) == 0 && count(doc.get("looks")) == 0 }

pub fn show_kinds() -> Value {
    json!([
        { "id": "tv-studio", "label": "TV studio", "blurb": "Broadcast studio: dayparts, hits, talent looks.", "demoId": "studio",
          "spaces": [{ "name": "Studio 1", "from": 1, "to": 3 }, { "name": "Flash 1", "from": 8, "to": 8 }] },
        { "id": "film", "label": "Film set", "blurb": "One stage, day / golden hour / night looks and FX.", "demoId": "film", "spaces": [{ "name": "Stage", "from": 1, "to": 1 }] },
        { "id": "remote", "label": "Small remote", "blurb": "Kit show: panels, fresnels, tubes on one universe.", "demoId": "remote", "spaces": [{ "name": "Remote", "from": 1, "to": 1 }] },
        { "id": "corporate", "label": "Corporate install", "blurb": "Lobby / boardroom: downlights, table, brand wall.", "demoId": "corporate", "spaces": [{ "name": "Floor", "from": 1, "to": 1 }] },
        { "id": "other", "label": "Other", "blurb": "Blank shape: name the format yourself in ABOUT.", "demoId": null, "spaces": [{ "name": "Space 1", "from": 1, "to": 1 }] },
    ])
}

pub fn space_id_from_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() { out.push(c); } else if !out.ends_with('-') { out.push('-'); }
    }
    let t = out.trim_matches('-');
    if t.is_empty() { "space".into() } else { t.into() }
}

fn universes_from_range(from: &Value, to: &Value, priority: i64) -> Option<Map<String, Value>> {
    let (a, b) = (from.as_f64()?, to.as_f64()?);
    if a.fract() != 0.0 || b.fract() != 0.0 || a < 1.0 || b < 1.0 || a > 63999.0 || b > 63999.0 || b < a || b - a > 64.0 { return None; }
    let mut m = Map::new();
    for u in a as i64..=b as i64 { m.insert(u.to_string(), json!({ "priority": priority })); }
    Some(m)
}

pub fn wizard_spaces_problem(rows: Option<&Vec<Value>>) -> Option<String> {
    let Some(rows) = rows.filter(|r| !r.is_empty()) else { return Some("NAME AT LEAST ONE SPACE AND ITS UNIVERSES".into()) };
    let mut owner: std::collections::HashMap<String, String> = Default::default();
    for row in rows {
        let name = row["name"].as_str().unwrap_or("").trim().to_string();
        if name.is_empty() { return Some("EVERY SPACE NEEDS A NAME".into()); }
        let Some(unis) = universes_from_range(&row["from"], &row["to"], 100) else {
            return Some(format!("BAD UNIVERSE RANGE FOR {} (USE 1..63999, TO \u{2265} FROM, \u{2264} 64 UNIVERSES)", name.to_uppercase()));
        };
        for u in unis.keys() {
            if let Some(o) = owner.get(u) { return Some(format!("UNIVERSE {u} IS ON BOTH {o} AND {}", name.to_uppercase())); }
            owner.insert(u.clone(), name.to_uppercase());
        }
    }
    None
}

pub struct EmptyShow<'a> { pub show_name: &'a str, pub space_name: &'a str, pub first_start: bool, pub show_kind: &'a str, pub location: Option<Value>, pub spaces: Option<&'a Vec<Value>> }

pub fn empty_show(o: EmptyShow) -> Value {
    let name = o.show_name.trim();
    let mut doc = Map::new();
    doc.insert("qlx".into(), json!(1));
    doc.insert("name".into(), json!(if name.is_empty() { "New show" } else { name }));
    doc.insert("output".into(), json!({ "rateHz": 40, "sourceName": "QLX", "priority": 100 }));
    for k in ["spaces", "profiles", "fixtures", "groups", "presets", "looks", "overlays", "effects"] { doc.insert(k.into(), json!({})); }
    doc.insert("triggers".into(), json!({ "gpi": {}, "rosstalk": {}, "closures": {} }));
    let kind = o.show_kind.trim();
    if !kind.is_empty() { doc.insert("showKind".into(), json!(kind)); }
    if let Some(l) = o.location.filter(|l| !l.is_null() && l != "") { doc.insert("location".into(), l); }
    if o.first_start {
        doc.insert("_firstStart".into(), json!(true));
        doc.insert("_about".into(), json!("First start. TOOLS > SHOW FILE."));
    }
    let mut spaces = Map::new();
    match o.spaces.filter(|s| !s.is_empty()) {
        Some(rows) => for row in rows {
            let n = row["name"].as_str().unwrap_or("").trim();
            let Some(unis) = universes_from_range(&row["from"], &row["to"], 100) else { continue };
            if n.is_empty() { continue; }
            let id = space_id_from_name(n);
            let (mut sid, mut k) = (id.clone(), 2);
            while spaces.contains_key(&sid) { sid = format!("{id}-{k}"); k += 1; }
            spaces.insert(sid, json!({ "name": n, "universes": unis }));
        },
        None => {
            let n = o.space_name.trim();
            let n = if n.is_empty() && o.first_start { "Space 1" } else { n };
            if !n.is_empty() { spaces.insert(space_id_from_name(n), json!({ "name": n, "universes": { "1": { "priority": 100 } } })); }
        }
    }
    doc.insert("spaces".into(), Value::Object(spaces));
    Value::Object(doc)
}

pub fn starter_effects(space: &str) -> Value {
    json!({
        "colour-wave": { "name": "Colour wave", "space": space, "generator": "colour_wave", "period": 6, "spread": 100, "in": 1, "out": 1.5,
            "settings": { "colours": [{ "hue": 220, "sat": 100 }, { "hue": 30, "sat": 100 }] } },
        "colour-punch": { "name": "Colour punch", "space": space, "generator": "colour_punch",
            "settings": { "colours": [{ "hue": 30, "sat": 100 }], "hits": 3 } },
        "intensity-pulse": { "name": "Intensity pulse", "space": space, "generator": "pulse", "period": 1.5, "spread": 0, "in": 0.5, "out": 1,
            "settings": { "param": "intensity", "shape": "sine", "low": 0, "high": 100 } },
        "strobe-pulse": { "name": "Strobe pulse", "space": space, "generator": "pulse", "period": 0.35, "spread": 0, "in": 0, "out": 0.25,
            "settings": { "param": "intensity", "shape": "square", "low": 0, "high": 100 } },
        "color-wash": { "name": "Color wash", "space": space, "generator": "pulse", "period": 18, "spread": 0, "in": 1, "out": 1.5, "exclusive": "color-wash",
            "settings": { "param": "hue", "shape": "sine", "low": 200, "high": 240 } },
        "step-chase": { "name": "Step chase", "space": space, "generator": "chase", "period": 1.25, "spread": 100, "in": 0.35, "out": 0.75,
            "settings": { "steps": [{ "intensity": 100 }, { "intensity": 0 }, { "intensity": 100, "hue": 220, "sat": 80 }, { "intensity": 0, "weight": 0.5 }], "fade": 15, "direction": "forward" } },
        "rainbow-chase": { "name": "Rainbow chase", "space": space, "generator": "chase", "period": 2, "spread": 100, "in": 0.5, "out": 1,
            "settings": { "steps": [{ "intensity": 100, "hue": 0, "sat": 100 }, { "intensity": 100, "hue": 120, "sat": 100 }, { "intensity": 100, "hue": 240, "sat": 100 }], "fade": 25, "direction": "forward" } },
        "bounce-chase": { "name": "Bounce chase", "space": space, "generator": "chase", "period": 1.5, "spread": 80, "in": 0.5, "out": 1,
            "settings": { "steps": [{ "intensity": 100, "hue": 220, "sat": 85 }, { "intensity": 50, "hue": 220, "sat": 50 }], "fade": 30, "direction": "bounce" } },
    })
}

/// Built-in effect templates: read only, the same in every show, never stored in the show file.
/// The FX page copies one into the current space as an unsaved effect.
pub fn fx_templates() -> Value {
    let mut all = starter_effects("");
    let more = json!({
        "colour-roll": { "name": "Colour roll", "generator": "colour_wave", "period": 12, "spread": 100, "in": 1, "out": 1.5,
            "settings": { "colours": [{ "hue": 0, "sat": 100 }, { "hue": 60, "sat": 100 }, { "hue": 120, "sat": 100 }, { "hue": 180, "sat": 100 }, { "hue": 240, "sat": 100 }, { "hue": 300, "sat": 100 }], "blend": "wheel", "shape": "smooth", "direction": "forward" } },
        "rainbow": { "name": "Rainbow", "generator": "colour_wave", "period": 8, "spread": 100, "in": 1, "out": 1.5,
            "settings": { "colours": [{ "hue": 0, "sat": 100 }, { "hue": 360, "sat": 100 }], "blend": "wheel", "shape": "linear", "direction": "forward" } },
        "fire": { "name": "Fire", "generator": "fire", "period": 1, "in": 1, "out": 1.5, "settings": { "amount": 60, "shift": 0 } },
        "flicker": { "name": "Flicker", "generator": "flicker", "period": 0.15, "in": 0.5, "out": 1, "settings": { "amount": 40, "dips": 20 } },
        "lightning": { "name": "Lightning", "generator": "lightning", "period": 6, "settings": { "flashes": 3, "decay": 0.12, "peak": 100 } },
        "tv": { "name": "TV", "generator": "tv", "in": 1, "out": 1.5, "settings": { "amount": 50, "scene": 2.5, "colour": 0 } },
    });
    let all_obj = all.as_object_mut().unwrap();
    for (k, v) in more.as_object().unwrap() { all_obj.entry(k.clone()).or_insert_with(|| v.clone()); }
    for v in all_obj.values_mut() { if let Some(o) = v.as_object_mut() { o.remove("space"); o.remove("exclusive"); } }
    all
}

pub fn attach_starter_effects(doc: &mut Value) {
    let ids: Vec<String> = doc.get("spaces").and_then(|s| s.as_object()).map(|m| m.keys().filter(|k| !k.starts_with('_')).cloned().collect()).unwrap_or_default();
    if ids.is_empty() { return; }
    let mut effects = Map::new();
    for sid in &ids {
        let mine: Vec<Value> = doc["fixtures"].as_object().into_iter().flatten()
            .filter(|(f, v)| !f.starts_with('_') && v["space"] == sid.as_str()).map(|(f, _)| json!(f)).collect();
        for (id, r) in starter_effects(sid).as_object().unwrap() {
            let mut r = r.clone();
            // The colour ones start on the whole space (fixtures without colour are left alone), ready to TEST.
            if r["generator"].as_str().is_some_and(|g| g.starts_with("colour_")) { r["targets"] = json!(mine); }
            effects.insert(if ids.len() > 1 { format!("{sid}__{id}") } else { id.clone() }, r);
        }
    }
    doc["effects"] = Value::Object(effects);
}

fn clip(v: &Value, n: usize) -> String { v.as_str().unwrap_or("").trim().chars().take(n).collect() }

/// The show wizard: a show document from guided choices. Err is the refusal message.
pub fn wizard_show(name: &str, show_kind: &str, location: Option<Value>, from_demo: Option<&str>, spaces: Option<&Vec<Value>>, dir: &Path) -> Result<(Value, Option<Value>), String> {
    let show_name = if name.trim().is_empty() { "New show" } else { name.trim() };
    let kind = show_kind.trim();
    let loc = location.filter(|l| l.as_object().map_or(false, |o| !o.is_empty()));
    if let Some(fd) = from_demo {
        let Some((demo, mut doc)) = read_demo(fd, dir) else { return Err("NO SUCH DEMO".into()) };
        if let Some(o) = doc.as_object_mut() {
            o.shift_remove("_firstStart");
            o.insert("name".into(), json!(show_name));
            if !kind.is_empty() { o.insert("showKind".into(), json!(kind)); }
            else if o.get("showKind").map_or(true, |k| !crate::util::truthy(k)) && demo["showKind"].as_str().map_or(false, |k| !k.is_empty()) { o.insert("showKind".into(), demo["showKind"].clone()); }
            if let Some(l) = loc { o.insert("location".into(), l); }
            if !o.get("_about").map_or(false, crate::util::truthy) { o.insert("_about".into(), json!(format!("From demo {} (show wizard).", demo["name"].as_str().unwrap_or("")))); }
        }
        return Ok((doc, Some(demo)));
    }
    if let Some(p) = wizard_spaces_problem(spaces) { return Err(p); }
    let mut doc = empty_show(EmptyShow { show_name, space_name: "", first_start: false, show_kind: kind, location: loc, spaces });
    doc["_about"] = json!(format!("Show wizard{}.", if kind.is_empty() { String::new() } else { format!(" ({kind})") }));
    attach_starter_effects(&mut doc);
    Ok((doc, None))
}

/// Request-body helper: a trimmed, clipped string.
pub fn text(v: &Value, n: usize) -> String { clip(v, n) }

#[cfg(test)]
mod tests {
    use super::*;

    /// The starter shows: listed, on disk, built in, and each one loads with nothing to report.
    #[test]
    fn starter_shows_are_complete() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let manifest = read_json(&dir.join("demos.json")).expect("examples/demos.json");
        let entries = manifest["demos"].as_array().expect("demos list");
        let built_in = list_demos(Path::new(BUILT_IN_DIR));
        let ids = |v: &[Value]| v.iter().map(|d| d["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(ids(&built_in), ids(entries), "every listed demo opens from the built-in set, in order");
        let mut last = 0;
        for e in entries {
            let file = e["file"].as_str().unwrap();
            let disk = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|_| panic!("examples/{file} is missing"));
            assert!(BUILT_IN.iter().any(|(f, text)| *f == file && *text == disk), "{file} is not in BUILT_IN");
            let (_, doc) = read_demo(e["id"].as_str().unwrap(), Path::new(BUILT_IN_DIR)).unwrap();
            let load = crate::look::show::load_show(doc.clone());
            assert!(load.errors.is_empty() && load.warnings.is_empty(), "{file}: {:?} {:?}", load.errors, load.warnings);
            // What the list says about it is true, and each one is bigger than the one before.
            let fixtures = count(doc.get("fixtures"));
            assert_eq!(e["fixtures"], fixtures, "{file}: fixtures in demos.json");
            let mut unis: Vec<i64> = doc["spaces"].as_object().unwrap().values().flat_map(|s| s["universes"].as_object().unwrap().keys().map(|k| k.parse().unwrap())).collect();
            unis.sort();
            assert_eq!(e["universes"], json!(unis), "{file}: universes in demos.json");
            assert!(fixtures > last, "{file}: demos go from simple to complex");
            last = fixtures;
        }
        for f in std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.file_name().to_string_lossy().to_string()).filter(|f| f.ends_with(".qlx.json")) {
            assert!(entries.iter().any(|e| e["file"] == f.as_str()), "examples/{f} is not in demos.json");
        }
    }

    /// Every effect in every starter show does something you can see: over at least one of its space's looks,
    /// a lit fixture changes. A colour change on a dark fixture does not count.
    #[test]
    fn starter_show_effects_are_all_visible() {
        use crate::look::engine::LookEngine;
        use std::sync::{Arc, Mutex};
        let lit = |v: &std::collections::HashMap<String, f64>| ["intensity", "warm", "cool"].iter().any(|p| v.get(*p).is_some_and(|n| *n > 0.5));
        let mut hidden = vec![];
        for entry in &list_demos(Path::new(BUILT_IN_DIR)) {
            let file = entry["file"].as_str().unwrap();
            let (_, doc) = read_demo(entry["id"].as_str().unwrap(), Path::new(BUILT_IN_DIR)).unwrap();
            let effects = doc["effects"].as_object().unwrap();
            assert!(effects.len() >= 9, "{file}: too few effects to show the program off");
            for (id, fx) in effects {
                let space = fx["space"].as_str().unwrap();
                let shows_over = |look: &str| {
                    let t = Arc::new(Mutex::new(1_000_000.0));
                    let clock = Arc::clone(&t);
                    let load = crate::look::show::load_show(doc.clone());
                    let mut eng = LookEngine::with_now(load.show, Box::new(move || *clock.lock().unwrap()));
                    assert!(eng.exec(&json!({ "op": "fire", "space": space, "look": look })).ok, "{file}: {id}: fire {look}");
                    *t.lock().unwrap() += 20_000.0;
                    eng.tick(None);
                    let before = eng.space(space);
                    let r = eng.exec(&json!({ "op": "fx", "space": space, "fx": id, "on": true }));
                    assert!(r.ok, "{file}: {id}: {}", r.message);
                    // 20 s in 25 ms steps: long enough for a slow wave, fine enough to catch a lightning flash.
                    (0..800).any(|_| {
                        *t.lock().unwrap() += 25.0;
                        eng.tick(None);
                        eng.space(space).iter().any(|(f, now)| {
                            before.get(f).is_some_and(|was| {
                                (lit(was) || lit(now)) && now.iter().any(|(p, v)| !p.starts_with('_') && (v - was.get(p).copied().unwrap_or(0.0)).abs() > 0.5)
                            })
                        })
                    })
                };
                // Fire and flicker dim what is there, so they need a look that lights their fixtures.
                if !doc["looks"].as_object().unwrap().iter().any(|(k, l)| l["space"] == space && shows_over(k)) {
                    hidden.push(format!("{file} {id}"));
                }
            }
        }
        assert!(hidden.is_empty(), "effects with nothing to see over any look: {hidden:#?}");
    }

    #[test]
    fn describes_and_builds() {
        assert_eq!(describe(&json!({ "_about": "Demo show: film set. Made-up rig, one space. More." })), "Made-up rig, one space.");
        assert_eq!(space_id_from_name("Studio 1"), "studio-1");
        let d = empty_show(EmptyShow { show_name: " ", space_name: "Studio", first_start: false, show_kind: "", location: None, spaces: None });
        assert_eq!(d["name"], "New show");
        assert!(d["spaces"]["studio"]["universes"]["1"].is_object());
        let rows = vec![json!({ "name": "A", "from": 1, "to": 2 }), json!({ "name": "B", "from": 2, "to": 3 })];
        assert!(wizard_spaces_problem(Some(&rows)).unwrap().contains("UNIVERSE 2 IS ON BOTH A AND B"));
    }
}
