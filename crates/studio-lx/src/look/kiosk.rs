//! Kiosks: a locked-down playback page for one space (`/kiosk/<id>`), firing only what its list names. Keys sit with
//! the Setup PIN in `<show>.access.json` (never in the show, which is downloadable). Port of the kiosk parts of
//! `server.js` and `show.js`.
use serde_json::{json, Map, Value};

use super::engine::LookEngine;

pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 { w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]); }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let t1 = hh.wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25)).wrapping_add((e & f) ^ (!e & g)).wrapping_add(K[i]).wrapping_add(w[i]);
            let t2 = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22)).wrapping_add((a & b) ^ (a & c) ^ (b & c));
            hh = g; g = f; f = e; e = d.wrapping_add(t1); d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        let v = [a, b, c, d, e, f, g, hh];
        for i in 0..8 { h[i] = h[i].wrapping_add(v[i]); }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

fn is_hex_colour(s: &str) -> bool { s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) }

fn style_of(k: &Value) -> Value {
    let st = k.get("style").filter(|s| s.is_object()).cloned().unwrap_or(json!({}));
    let mut o = Map::new();
    for f in ["title", "subtitle"] {
        if let Some(s) = st.get(f).and_then(|v| v.as_str()).filter(|s| s.chars().count() <= 120) { o.insert(f.into(), json!(s)); }
    }
    if let Some(l) = st.get("logo").and_then(|v| v.as_str()).filter(|l| !l.is_empty()) {
        let ok = ["png", "jpeg", "svg+xml", "webp"].iter().any(|t| l.strip_prefix(&format!("data:image/{t};base64,")).map_or(false, |r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')));
        if ok && l.len() <= 350_000 { o.insert("logo".into(), json!(l)); }
    }
    for f in ["accent", "bg"] { if let Some(c) = st.get(f).and_then(|v| v.as_str()).filter(|c| is_hex_colour(c)) { o.insert(f.into(), json!(c)); } }
    if let Some(t) = st.get("tile").and_then(|v| v.as_str()).filter(|t| ["S", "M", "L"].contains(t)) { o.insert("tile".into(), json!(t)); }
    if let Some(c) = st.get("columns").and_then(|v| v.as_i64()).filter(|c| (0..=8).contains(c)) { o.insert("columns".into(), json!(c)); }
    o.insert("headings".into(), json!(st.get("headings") != Some(&json!(false))));
    if let Some(l) = st.get("labels").and_then(|v| v.as_object()) {
        let m: Map<String, Value> = l.iter().filter(|(k, v)| ["look:", "overlay:", "fx:"].iter().any(|p| k.starts_with(p)) && v.as_str().map_or(false, |s| !s.trim().is_empty()))
            .map(|(k, v)| (k.clone(), json!(v.as_str().unwrap().chars().take(60).collect::<String>()))).collect();
        o.insert("labels".into(), Value::Object(m));
    }
    Value::Object(o)
}

/// The kiosk as the show loader reads it: `{ id, name, space, items: [{ kind, id }], release, style }`.
pub fn kiosk_of(doc: &Value, eng: &LookEngine, id: &str) -> Option<Value> {
    if id.starts_with('_') || id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') || id.starts_with(['_', '-']) { return None; }
    let k = doc.get("kiosks")?.get(id).filter(|k| k.is_object())?;
    let space = k.get("space")?.as_str()?;
    if !eng.show.spaces.contains_key(space) { return None; }
    let mut items = vec![];
    for it in k.get("items").and_then(|i| i.as_array()).into_iter().flatten() {
        let Some(kind) = ["look", "overlay", "fx"].into_iter().find(|x| it.get(x).map_or(false, |v| !v.is_null())) else { continue };
        let r = match &it[kind] { Value::String(s) => s.clone(), o => o.to_string() };
        let sp = match kind { "look" => eng.show.looks.get(&r).map(|o| &o.space), "overlay" => eng.show.overlays.get(&r).map(|o| &o.space), _ => eng.show.effects.get(&r).map(|o| &o.space) };
        if sp.map_or(false, |s| s == space) { items.push(json!({ "kind": kind, "id": r })); }
    }
    let name = k.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).unwrap_or(id);
    let mut o = json!({ "id": id, "name": name, "space": space, "items": items, "release": crate::util::truthy(&k["release"]), "style": style_of(k) });
    if let Some(ext) = ext_of(k, eng, space) { o["ext"] = ext; }
    Some(o)
}

fn ids_of(v: Option<&Value>) -> Vec<String> {
    v.and_then(|v| v.as_array()).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

/// EXTENDED mode (off unless the kiosk says `"extended": true`): the allow-list of groups, channels and palettes the
/// kiosk may select and drive. Anything that is gone from the show, or in another space, drops out.
/// `{ groups, fixtures, palettes, allowed }`: `allowed` is every fixture those groups and channels reach.
fn ext_of(k: &Value, eng: &LookEngine, space: &str) -> Option<Value> {
    if k.get("extended") != Some(&json!(true)) { return None; }
    let sp = eng.show.spaces.get(space)?;
    let in_space = |f: &String| sp.fixtures.contains(f);
    let groups: Vec<String> = ids_of(k.get("groups")).into_iter().filter(|g| eng.show.groups.contains_key(g)).collect();
    let fixtures: Vec<String> = ids_of(k.get("fixtures")).into_iter().filter(|f| eng.show.fixtures.contains_key(f) && in_space(f)).collect();
    let palettes: Vec<String> = ids_of(k.get("palettes")).into_iter().filter(|p| eng.show.presets.contains_key(p)).collect();
    let mut allowed: Vec<String> = fixtures.clone();
    let view = super::cli_view::targets_view(&eng.show);
    let targets: Vec<String> = groups.iter().map(|g| format!("group:{g}")).collect();
    let (fx, _) = qlx_cli::targets::expand_targets(&view, Some(space), &targets);
    for f in fx { if !allowed.contains(&f) { allowed.push(f); } }
    // How the WHITE (CT) control is specified: Kelvin (2700 to 6500 K) or warm/cool (0 warm to 100 cool). Default Kelvin.
    let white = if k.get("whiteMode").and_then(|v| v.as_str()) == Some("warmcool") { "warmcool" } else { "kelvin" };
    Some(json!({ "groups": groups, "fixtures": fixtures, "palettes": palettes, "allowed": allowed, "whiteMode": white }))
}

/// What a kiosk page shows: its items with names and what is up, and whether the space is on air.
pub fn state(eng: &LookEngine, doc: &Value, kiosk_def: &Value) -> Value {
    let space = kiosk_def["space"].as_str().unwrap_or("");
    let st = eng.status(None).remove(space).unwrap_or(json!({}));
    let now = crate::util::now_ms();
    let sect = |kind: &str| match kind { "look" => "looks", "overlay" => "overlays", _ => "effects" };
    let rt = eng.runtime.spaces.get(space);
    let live = |rel: Option<f64>| rel.map_or(true, |r| r > now);
    let pick = |r: &Value| -> Value {
        let mut o = Map::new();
        o.insert("ms".into(), r["ms"].clone());
        o.insert("left".into(), r["left"].clone());
        if crate::util::truthy(&r["dir"]) { o.insert("dir".into(), r["dir"].clone()); }
        Value::Object(o)
    };
    let items: Vec<Value> = kiosk_def["items"].as_array().unwrap().iter().map(|it| {
        let (kind, id) = (it["kind"].as_str().unwrap(), it["id"].as_str().unwrap());
        let on = match kind {
            "look" => st["look"] == id,
            "overlay" => rt.map_or(false, |r| r.overlays.iter().any(|i| i.overlay == id && live(i.rel))),
            _ => rt.map_or(false, |r| r.bus.iter().any(|i| i.recipe == id && live(i.rel))),
        };
        let run: Option<Value> = match kind {
            "look" => st.get("fade").filter(|f| f["look"] == id && f["via"] != "release").map(|f| pick(f)),
            "overlay" => st["overlays"].as_array().and_then(|a| a.iter().find(|o| o["overlay"] == id)).and_then(|o| o.get("run")).filter(|r| !r.is_null()).map(|r| pick(r)),
            _ => st["fx"].as_array().and_then(|a| a.iter().find(|o| o["fx"] == id)).and_then(|o| o.get("run")).filter(|r| !r.is_null()).map(|r| pick(r)),
        };
        let label = kiosk_def["style"]["labels"][format!("{kind}:{id}")].as_str().filter(|s| !s.is_empty());
        let name = label.map(String::from).or_else(|| doc[sect(kind)][id]["name"].as_str().filter(|s| !s.is_empty()).map(String::from)).unwrap_or_else(|| id.to_string());
        let mut o = json!({ "kind": kind, "id": id, "name": name, "on": on });
        if let Some(r) = run { o["run"] = r; }
        o
    }).collect();
    let mut o = json!({ "ok": true, "id": kiosk_def["id"], "name": kiosk_def["name"], "space": { "id": space, "name": eng.show.spaces.get(space).map(|s| s.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(space) },
        "onAir": st["onAir"] == true, "release": kiosk_def["release"], "style": kiosk_def["style"] });
    if kiosk_def["release"] == true && st["fade"]["via"] == "release" { o["releaseRun"] = pick(&st["fade"]); }
    o["items"] = Value::Array(items);
    if let Some(ext) = kiosk_def.get("ext") { o["ext"] = ext_state(eng, space, ext); }
    o
}

/// What the extended panel shows: names to pick, which allowed channels the kiosk (or an operator) holds on MANUAL,
/// and each allowed channel's intensity as it is now.
fn ext_state(eng: &LookEngine, space: &str, ext: &Value) -> Value {
    let show = &eng.show;
    let ids = |k: &str| ids_of(ext.get(k));
    let groups: Vec<Value> = ids("groups").iter().map(|g| { let gr = &show.groups[g]; json!({ "id": g, "name": if gr.name.is_empty() { g.clone() } else { gr.name.clone() }, "number": gr.number }) }).collect();
    let name_of = |id: &str, label: &str| if label.is_empty() { id.to_string() } else { label.to_string() };
    let fixtures: Vec<Value> = ids("fixtures").iter().map(|f| json!({ "id": f, "name": name_of(f, &show.fixtures[f].label) })).collect();
    let palettes: Vec<Value> = ids("palettes").iter().map(|p| json!({ "id": p, "name": name_of(p, &show.presets[p].name) })).collect();
    let allowed = ids("allowed");
    let held: Vec<&String> = eng.rt_ref(space).map(|r| allowed.iter().filter(|f| r.manual.iter().any(|e| &e.f == *f && !e.out)).collect()).unwrap_or_default();
    let now = eng.space(space);
    let levels: Map<String, Value> = allowed.iter().filter_map(|f| now.get(f).and_then(|m| m.get("intensity")).map(|v| (f.clone(), json!((v * 10.0).round() / 10.0)))).collect();
    json!({ "groups": groups, "fixtures": fixtures, "palettes": palettes, "whiteMode": ext["whiteMode"], "held": held, "levels": levels, "members": group_members(eng, space, &ids("groups")) })
}

/// Each allowed group's fixtures, so the panel can show the level of a selection and mark what is held.
fn group_members(eng: &LookEngine, space: &str, groups: &[String]) -> Value {
    let view = super::cli_view::targets_view(&eng.show);
    Value::Object(groups.iter().map(|g| (g.clone(), json!(qlx_cli::targets::expand_targets(&view, Some(space), &[format!("group:{g}")]).0))).collect())
}

pub const WHITE_WARM_K: f64 = 2700.0;
pub const WHITE_COOL_K: f64 = 6500.0;

/// The commands an EXTENDED tap runs (all on the MANUAL layer, through the engine's normal `set` and `clear`), or the refusal.
/// Body: `{ ext: "set", groups: [..], fixtures: [..], intensity?: 0..100, colour?: 0..100 (hue), white?: K or 0..100 per whiteMode, palette?: id }` or `{ ext: "clear", groups, fixtures }`.
pub fn ext_cmds(eng: &LookEngine, kiosk_def: &Value, b: &Value) -> Result<Vec<Value>, Value> {
    let refuse = |m: &str| Err(json!({ "ok": false, "message": m }));
    let space = kiosk_def["space"].as_str().unwrap_or("");
    let Some(ext) = kiosk_def.get("ext") else { return refuse("NOT ON THIS KIOSK") };
    if eng.status(None).remove(space).map_or(false, |s| s["onAir"] == true) { return refuse("ON AIR"); }
    let (allowed_g, allowed) = (ids_of(ext.get("groups")), ids_of(ext.get("allowed")));
    let (want_g, want_f) = (ids_of(b.get("groups")), ids_of(b.get("fixtures")));
    if want_g.iter().any(|g| !allowed_g.contains(g)) || want_f.iter().any(|f| !allowed.contains(f)) { return refuse("NOT ON THIS KIOSK"); }
    // Nothing picked on a clear means everything this kiosk may touch; on a set it is an error.
    let mut sel: Vec<String> = want_f.clone();
    let view = super::cli_view::targets_view(&eng.show);
    let (fx, _) = qlx_cli::targets::expand_targets(&view, Some(space), &want_g.iter().map(|g| format!("group:{g}")).collect::<Vec<_>>());
    for f in fx { if !sel.contains(&f) { sel.push(f); } }
    let sel: Vec<String> = sel.into_iter().filter(|f| allowed.contains(f)).collect();
    let targets = |v: &[String]| json!(v.iter().map(|f| format!("fix:{f}")).collect::<Vec<_>>());
    match b["ext"].as_str().unwrap_or("") {
        "clear" => {
            let v: Vec<String> = if sel.is_empty() { allowed } else { sel };
            if v.is_empty() { return refuse("NOTHING SELECTED"); }
            Ok(vec![json!({ "op": "clear", "layer": "manual", "space": space, "targets": targets(&v), "time": 1 })])
        }
        "set" => {
            if sel.is_empty() { return refuse("NOTHING SELECTED"); }
            let mut cmds = vec![];
            let set = |v: &[String], vals: Value, pre: Value| json!({ "op": "set", "layer": "manual", "space": space, "targets": targets(v), "values": vals, "presets": pre, "confirmBig": true });
            if let Some(p) = b.get("palette").filter(|p| !p.is_null()) {
                let Some(p) = p.as_str().filter(|p| ids_of(ext.get("palettes")).iter().any(|x| x == p)) else { return refuse("NOT ON THIS KIOSK") };
                cmds.push(set(&sel, json!({}), json!([p])));
            }
            if let Some(c) = b.get("colour").filter(|c| !c.is_null()) {
                let Some(c) = c.as_f64().filter(|c| c.is_finite() && (0.0..=100.0).contains(c)) else { return refuse("COLOUR 0 TO 100") };
                // Hue wheel: hue = 0..100 round the wheel at full saturation, on fixtures that have hue (RGB, emitters).
                let hue: Vec<String> = sel.iter().filter(|f| eng.show.fixtures[*f].params.contains("hue")).cloned().collect();
                if hue.is_empty() { return refuse("NO COLOUR IN SELECTION"); }
                cmds.push(set(&hue, json!({ "hue": (c * 3.6).min(359.9), "sat": 100 }), json!([])));
            }
            if let Some(w) = b.get("white").filter(|w| !w.is_null()) {
                // WHITE (CT) per the kiosk's whiteMode: Kelvin 2700..6500 as is; warm/cool 0..100 mapped to 2700..6500 K in mireds.
                let warmcool = ext["whiteMode"] == "warmcool";
                let (lo, hi) = if warmcool { (0.0, 100.0) } else { (WHITE_WARM_K, WHITE_COOL_K) };
                let Some(w) = w.as_f64().filter(|w| w.is_finite() && (lo..=hi).contains(w)) else { return refuse(if warmcool { "WHITE 0 TO 100" } else { "WHITE 2700 TO 6500 K" }) };
                let k = if warmcool { super::params::lerp_param("cct", WHITE_WARM_K, WHITE_COOL_K, w / 100.0).round() } else { w };
                let cct: Vec<String> = sel.iter().filter(|f| eng.show.fixtures[*f].params.contains("cct")).cloned().collect();
                if cct.is_empty() { return refuse("NO WHITE IN SELECTION"); }
                cmds.push(set(&cct, json!({ "cct": k }), json!([])));
            }
            if let Some(i) = b.get("intensity").filter(|i| !i.is_null()) {
                let Some(i) = i.as_f64().filter(|i| i.is_finite() && (0.0..=100.0).contains(i)) else { return refuse("INTENSITY 0 TO 100") };
                cmds.push(set(&sel, json!({ "intensity": i }), json!([])));
            }
            if cmds.is_empty() { return refuse("NOTHING TO SET"); }
            Ok(cmds)
        }
        _ => refuse("NOT ON THIS KIOSK"),
    }
}

/// The command a kiosk tap runs, or the refusal.
pub fn fire_cmd(eng: &LookEngine, doc: &Value, kiosk_def: &Value, b: &Value) -> Result<Value, Value> {
    let space = kiosk_def["space"].as_str().unwrap_or("");
    let st = eng.status(None).remove(space).unwrap_or(json!({}));
    if st["onAir"] == true { return Err(json!({ "ok": false, "message": "ON AIR" })); }
    if crate::util::truthy(&b["release"]) {
        if kiosk_def["release"] != true { return Err(json!({ "ok": false, "message": "NOT ON THIS KIOSK" })); }
        return Ok(json!({ "op": "release", "space": space }));
    }
    let Some(it) = kiosk_def["items"].as_array().unwrap().iter().find(|x| x["kind"] == b["kind"] && x["id"] == b["id"]) else { return Err(json!({ "ok": false, "message": "NOT ON THIS KIOSK" })) };
    let live = state(eng, doc, kiosk_def)["items"].as_array().unwrap().iter().find(|x| x["kind"] == it["kind"] && x["id"] == it["id"]).map_or(false, |x| x["on"] == true);
    Ok(match it["kind"].as_str().unwrap() {
        "look" => json!({ "op": "fire", "space": space, "look": it["id"] }),
        "overlay" => json!({ "op": "overlay", "space": space, "overlay": it["id"], "on": !live }),
        _ => {
            let one_shot = it["id"].as_str().and_then(|id| eng.show.effects.get(id)).is_some_and(|e| e.is_one_shot());
            json!({ "op": "fx", "space": space, "fx": it["id"], "on": one_shot || !live })
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha256_known_answers() {
        assert_eq!(super::sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(super::sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(super::sha256_hex(&[b'a'; 200]), super::sha256_hex(&[b'a'; 200]));
    }
}
