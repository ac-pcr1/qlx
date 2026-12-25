//! Viewer pack (port of `src/look/viewer-pack.js`): a folder with `model.glb` (the room, optional) and `rig.json`
//! (where each fixture hangs). Local to the box. The room builder (tools/room in qlx-dev) is not part of this build.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

pub const PACK_FILES: [(&str, &str); 2] = [("model.glb", "model/gltf-binary"), ("rig.json", "application/json; charset=utf-8")];

/// A string or a list of strings; None when present but the wrong type.
fn as_list(v: &Value) -> Option<Vec<String>> {
    match v {
        Value::Null => Some(vec![]),
        Value::String(s) if s.is_empty() => Some(vec![]),
        Value::String(s) => { let t = s.trim(); Some(if t.is_empty() { vec![] } else { vec![t.to_string()] }) }
        Value::Array(a) => Some(a.iter().map(|x| qlx_cli::util::js_str(x).trim().to_string()).filter(|s| !s.is_empty()).collect()),
        _ => None,
    }
}
fn same_name(a: &str, b: &str) -> bool { a.trim().to_lowercase() == b.trim().to_lowercase() }

/// Whether this pack may apply for the show. Unbound packs apply everywhere (no station here, so a station-bound pack
/// matches only by show name).
pub fn pack_matches(rig: &Value, show_name: &str) -> bool {
    if !rig.is_object() { return false; }
    let stations = as_list(&rig["station"]).unwrap_or_default();
    let names = as_list(&rig["showName"]).unwrap_or_default();
    if stations.is_empty() && names.is_empty() { return true; }
    !names.is_empty() && names.iter().any(|n| same_name(n, show_name))
}

/// `viewer_pack`: Some(dir) from --viewer-pack / QLX_VIEWER_PACK (Some("") = forced off), then `<show>.viewer`, then ~/QLX/viewer.
pub fn pack_dir(viewer_pack: Option<&str>, show_pack: &Path, show_name: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(|h| PathBuf::from(h).join("QLX").join("viewer"));
    let mut tries: Vec<PathBuf> = vec![];
    if let Some(p) = viewer_pack.filter(|p| !p.is_empty()) { tries.push(p.into()); }
    tries.push(show_pack.to_path_buf());
    if viewer_pack.is_none() { if let Some(h) = home { tries.push(h); } }
    for d in tries {
        let f = d.join("rig.json");
        if !f.exists() { continue; }
        let abs = std::fs::canonicalize(&d).unwrap_or(d);
        let Ok(text) = std::fs::read_to_string(&f) else { return Some(abs) };
        let Ok(rig) = serde_json::from_str::<Value>(&text) else { return Some(abs) }; // broken pack: shown as a problem
        if !pack_matches(&rig, show_name) { continue; }
        return Some(abs);
    }
    None
}

fn vec3(v: &Value) -> bool { v.as_array().map_or(false, |a| a.len() == 3 && a.iter().all(|n| n.is_number())) }
fn strs(v: &Value) -> bool { v.as_array().map_or(false, |a| a.iter().all(|n| n.is_string())) }

/// Problems with a rig.json document ([] = fine).
pub fn rig_problems(rig: &Value) -> Vec<String> {
    let mut p = vec![];
    if !rig.is_object() { return vec!["rig.json: not an object".into()]; }
    if rig["qlxViewerPack"] != json!(1) { p.push("rig.json: qlxViewerPack must be 1".into()); }
    if !rig["units"].is_null() && !matches!(rig["units"].as_str(), Some("ft") | Some("m")) { p.push("rig.json: units ft or m".into()); }
    if !rig["station"].is_null() && as_list(&rig["station"]).is_none() { p.push("rig.json: station is a station id or a list of them".into()); }
    if !rig["showName"].is_null() && as_list(&rig["showName"]).is_none() { p.push("rig.json: showName is a show name or a list of them".into()); }
    match rig["fixtures"].as_object() {
        None => p.push("rig.json: no fixtures".into()),
        Some(m) => for (id, f) in m {
            if !vec3(&f["pos"]) { p.push(format!("fixture {id}: pos [x, y, z]")); }
            if !f["target"].is_null() && !vec3(&f["target"]) { p.push(format!("fixture {id}: target [x, y, z]")); }
            if !f["kind"].is_null() && !matches!(f["kind"].as_str(), Some("spot") | Some("fresnel") | Some("panel")) { p.push(format!("fixture {id}: kind spot, fresnel or panel")); }
        },
    }
    if !rig["plan"].is_null() {
        let r = |v: &Value| v.as_array().map_or(false, |a| a.len() == 2 && a.iter().all(|n| n.is_number()));
        let ok = r(&rig["plan"]["min"]) && r(&rig["plan"]["max"]) && (0..2).all(|i| rig["plan"]["min"][i].as_f64() < rig["plan"]["max"][i].as_f64())
            && (rig["plan"]["trim"].is_null() || rig["plan"]["trim"].as_f64().map_or(false, |t| t > 0.0 && t < 200.0));
        if !ok { p.push("rig.json: plan min and max [x, z], min below max, optional trim in feet".into()); }
    }
    if !rig["camera"].is_null() && !(vec3(&rig["camera"]["pos"]) && vec3(&rig["camera"]["target"])) { p.push("rig.json: camera pos and target [x, y, z]".into()); }
    if !rig["layers"].is_null() {
        let ok = rig["layers"].as_object().map_or(false, |m| m.values().all(strs));
        if !ok { p.push("rig.json: layers is { NAME: [node name prefixes] }".into()); }
    }
    for k in ["show", "hide", "xray"] {
        if !rig[k].is_null() && !strs(&rig[k]) { p.push(format!("rig.json: {k} is a list of node names")); }
    }
    if !rig["clip"].is_null() {
        let c = &rig["clip"];
        let ok = vec3(&c["min"]) && vec3(&c["max"]) && (0..3).all(|i| c["min"][i].as_f64() < c["max"][i].as_f64());
        if !ok { p.push("rig.json: clip min and max [x, y, z], min below max".into()); }
    }
    p
}

/// A studio model dropped in as the room: `glb` (binary glTF 2, checked) and a rig that places fixtures from the show's plan
/// map over the model's floor rectangle (`plan`). Files it replaces go to `.prev/`. Any room spec is kept there too, since
/// it no longer matches the model.
pub const MODEL_MAX: usize = 50 << 20;
pub fn write_model(dir: &Path, glb: &[u8], rig: &Value) -> Result<(), String> {
    if glb.len() < 20 || &glb[..4] != b"glTF" || u32::from_le_bytes([glb[4], glb[5], glb[6], glb[7]]) != 2 { return Err("NOT A GLB FILE (GLTF 2 BINARY)".into()); }
    if u32::from_le_bytes([glb[8], glb[9], glb[10], glb[11]]) as usize != glb.len() { return Err("GLB FILE IS CUT SHORT".into()); }
    if glb.len() > MODEL_MAX { return Err("MODEL OVER 50 MB".into()); }
    let p = rig_problems(rig);
    if !p.is_empty() { return Err(p[0].to_uppercase()); }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let old: Vec<&str> = ["room.json", "rig.json", "model.glb"].into_iter().filter(|f| dir.join(f).exists()).collect();
    if !old.is_empty() {
        let prev = dir.join(".prev");
        let _ = std::fs::remove_dir_all(&prev);
        std::fs::create_dir_all(&prev).map_err(|e| e.to_string())?;
        for f in &old { std::fs::copy(dir.join(f), prev.join(f)).map_err(|e| e.to_string())?; }
    }
    let _ = std::fs::remove_file(dir.join("room.json"));
    super::files::write_json_atomic(&dir.join("rig.json"), rig)?;
    let tmp = dir.join(format!("model.glb.{}.tmp", std::process::id()));
    std::fs::write(&tmp, glb).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join("model.glb")).map_err(|e| e.to_string())
}

/// What the page needs before it loads the files. The folder path stays on the box.
pub fn pack_info(dir: &Path) -> Value {
    let (rig, problems) = match std::fs::read_to_string(dir.join("rig.json")).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())) {
        Ok(r) => { let p = rig_problems(&r); (Some(r), p) }
        Err(e) => (None, vec![format!("rig.json: {e}")]),
    };
    let rv = rig.clone().unwrap_or(Value::Null);
    let stations = as_list(&rv["station"]).unwrap_or_default();
    let names = as_list(&rv["showName"]).unwrap_or_default();
    let mut o = json!({
        "name": rv["name"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
        "model": dir.join("model.glb").exists(),
        "fixtures": rv["fixtures"].as_object().map_or(0, |m| m.len()),
        "problems": problems,
    });
    if !stations.is_empty() { o["station"] = if stations.len() == 1 { json!(stations[0]) } else { json!(stations) }; }
    if !names.is_empty() { o["showName"] = if names.len() == 1 { json!(names[0]) } else { json!(names) }; }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_drop_in() {
        let dir = std::env::temp_dir().join(format!("qlx-model-{}", std::process::id()));
        let mut glb = b"glTF".to_vec(); glb.extend_from_slice(&2u32.to_le_bytes()); glb.extend_from_slice(&20u32.to_le_bytes()); glb.extend_from_slice(&[0u8; 8]);
        let rig = json!({ "qlxViewerPack": 1, "units": "m", "name": "x", "plan": { "min": [-5, -4], "max": [5, 4] }, "fixtures": {} });
        write_model(&dir, &glb, &rig).unwrap();
        assert!(dir.join("model.glb").exists() && !dir.join("room.json").exists());
        assert!(write_model(&dir, b"nope nope nope nope nope", &rig).is_err());
        let bad = json!({ "qlxViewerPack": 1, "plan": { "min": [5, 0], "max": [1, 1] }, "fixtures": {} });
        assert!(write_model(&dir, &glb, &bad).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn problems() {
        assert!(rig_problems(&json!({ "qlxViewerPack": 1, "fixtures": { "a": { "pos": [0, 1, 2] } } })).is_empty());
        let p = rig_problems(&json!({ "qlxViewerPack": 2, "fixtures": { "a": { "pos": [0, 1] } } }));
        assert_eq!(p.len(), 2);
    }
}
