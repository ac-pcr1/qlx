//! Capture import: a SNAPSHOT or STEP cue becomes a look through the patch. Pure: takes the show doc and a capture,
//! returns the looks to add and a preview. Unpatched addresses are dropped and listed. Design: docs/design/capture.md.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Map, Value};

use super::import_station::js_entries;
use super::levels::{pct_as, Unit, ROUNDING};
use super::params::{home_default, EMITTERS};
use super::profile::{norm_mode, Mode, Slot};

pub struct Plan { pub looks: Vec<(String, Value)>, pub preview: Value }

fn round_to(v: f64, dec: i32) -> f64 { let k = 10f64.powi(dec); ((v * k) + 0.5).floor() / k }

/// Slot DMX (0..255 or 0..65535) back to the param value. Inverse of `profile::write_slot`.
fn decode_slot(s: &Slot, raw: u32) -> f64 {
    let full = if s.bits == 16 { 65535.0 } else { 255.0 };
    let d = raw as f64;
    if let Some(pts) = &s.points {
        let d = if s.invert { full - d } else { d };
        // the segment whose DMX span holds d (points are [value, dmx] rising in value)
        for w in pts.windows(2) {
            let ((x0, y0), (x1, y1)) = (w[0], w[1]);
            let (lo, hi) = (y0.min(y1), y0.max(y1));
            if d >= lo && d <= hi { return if (y1 - y0).abs() < f64::EPSILON { x0 } else { x0 + (x1 - x0) * (d - y0) / (y1 - y0) }; }
        }
        let first = pts[0]; let last = pts[pts.len() - 1];
        return if (d - first.1).abs() <= (d - last.1).abs() { first.0 } else { last.0 };
    }
    let mut n = d / full;
    if s.invert { n = 1.0 - n; }
    s.min + n * (s.max - s.min)
}

fn ranges(mut v: Vec<u16>) -> Vec<String> {
    v.sort_unstable(); v.dedup();
    let mut out = vec![]; let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j + 1 < v.len() && v[j + 1] == v[j] + 1 { j += 1; }
        out.push(if j > i { format!("{}-{}", v[i], v[j]) } else { v[i].to_string() });
        i = j + 1;
    }
    out
}

struct Fx { id: String, label: String, space: String, universe: u16, address: u16, mode: Option<Mode> }

fn fixtures(doc: &Value) -> Vec<Fx> {
    js_entries(&doc["fixtures"]).into_iter().filter_map(|(id, f)| {
        let u = crate::util::to_num(&f["universe"]); let a = crate::util::to_num(&f["address"]);
        if !u.is_finite() || !a.is_finite() || u < 1.0 || a < 1.0 { return None; }
        let pid = qlx_cli::util::js_str(&f["profile"]);
        let mid = f["mode"].as_str().filter(|m| !m.is_empty()).unwrap_or("std").to_string();
        let mode = doc["profiles"][pid.as_str()]["modes"].get(&mid).and_then(|m| norm_mode(m, "mode").0);
        Some(Fx { label: f["label"].as_str().unwrap_or(&id).to_string(), space: qlx_cli::util::js_str(&f["space"]), id, universe: u as u16, address: a as u16, mode })
    }).collect()
}

/// Params of one fixture from its slice of the universe. None: not decodable (reason in Err). Ok(None): dark, left out.
type Decoded = Option<(Map<String, Value>, f64)>;
fn decode_fixture(m: &Mode, data: &[u8], address: u16) -> Result<Decoded, &'static str> {
    if m.bicolour.is_some() || m.slots.iter().any(|s| s.param == "warm" || s.param == "cool") { return Err("BICOLOUR NOT DECODED"); }
    let base = address as usize - 1;
    let at = |c: u16| data.get(base + c as usize - 1).copied().unwrap_or(0) as u32;
    let mut vals: Vec<(String, f64, bool)> = vec![]; // param, value, 16-bit
    for s in &m.slots {
        if s.fixed.is_some() { continue; }
        let raw = if s.bits == 16 { (at(s.ch) << 8) | at(s.fine.unwrap_or(s.ch + 1)) } else { at(s.ch) };
        vals.push((s.param.clone(), decode_slot(s, raw), s.bits == 16));
    }
    let has_i = m.slots.iter().any(|s| s.param == "intensity");
    let mut set = Map::new();
    let intensity;
    if has_i {
        intensity = vals.iter().find(|v| v.0 == "intensity").map(|v| v.1).unwrap_or(0.0);
        if intensity <= 0.0 { return Ok(None); }
        set.insert("intensity".into(), json!(round_to(intensity, 1)));
    } else {
        // No dimmer slot: the engine scales emitters by intensity. Intensity = brightest emitter, emitters rescaled to it.
        let top = vals.iter().filter(|v| EMITTERS.contains(&v.0.as_str())).map(|v| v.1).fold(0.0, f64::max);
        if top <= 0.0 { return Ok(None); }
        intensity = top;
        set.insert("intensity".into(), json!(round_to(top, 1)));
    }
    for (p, v, wide) in &vals {
        if p == "intensity" { continue; }
        let slot = m.slots.iter().find(|s| &s.param == p);
        let home = slot.and_then(|s| s.home).or_else(|| home_default(p)).unwrap_or(0.0);
        let emit = EMITTERS.contains(&p.as_str());
        let out = if emit && !has_i { v * 100.0 / intensity } else { *v };
        if !emit && (out - home).abs() < 0.05 { continue; }
        if emit && out <= 0.0 { continue; }
        let dec = if p == "cct" || p == "hue" { 0 } else if *wide { 3 } else { 1 };
        set.insert(p.clone(), json!(round_to(out, dec)));
    }
    Ok(Some((set, intensity)))
}

/// One fixture as its slice of a DMX frame shows it, for drawing: a dark or undecodable fixture is `None`.
pub fn frame_state(m: &Mode, data: &[u8], address: u16) -> Option<std::collections::HashMap<String, f64>> {
    let (set, _) = decode_fixture(m, data, address).ok()??;
    Some(set.into_iter().filter_map(|(k, v)| Some((k, v.as_f64()?))).collect())
}

/// Looks and a preview from one capture. `cue`: only that cue number; None: every cue (one look per cue and space).
pub fn plan(doc: &Value, cap: &Value, unit: Unit, cue: Option<usize>, only_space: Option<&str>) -> Result<Plan, String> {
    if cap["mode"] == "timeline" { return Err("TIMELINE: IMPORT A SNAPSHOT OR STEP CAPTURE".into()); }
    let cues = cap["cues"].as_array().ok_or("NO CUES")?;
    let picked: Vec<&Value> = cues.iter().filter(|c| cue.map_or(true, |n| c["n"].as_u64() == Some(n as u64))).collect();
    if picked.is_empty() { return Err(if cue.is_some() { "NO SUCH CUE".into() } else { "NO CUES".to_string() }); }
    let fx = fixtures(doc);
    let mut covered: HashMap<u16, HashSet<u16>> = HashMap::new();
    for f in &fx {
        let fp = f.mode.as_ref().map(|m| m.footprint).unwrap_or(1);
        let e = covered.entry(f.universe).or_default();
        for a in f.address..f.address.saturating_add(fp).min(513) { e.insert(a); }
    }
    let cap_name = cap["name"].as_str().unwrap_or("CAPTURE").to_string();
    let cap_id = cap["id"].as_str().unwrap_or("c").to_string();
    let mut taken: HashSet<String> = HashSet::new();
    let mut looks: Vec<(String, Value)> = vec![];
    let mut out_cues: Vec<Value> = vec![];
    for c in picked {
        let n = c["n"].as_u64().unwrap_or(0);
        let levels: HashMap<u16, Vec<u8>> = c["levels"].as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.parse::<u16>().ok()?, crate::util::b64_decode(v.as_str()?)))).collect()).unwrap_or_default();
        let mut by_space: Vec<(String, Map<String, Value>, Vec<Value>)> = vec![];
        let mut skipped: Vec<Value> = vec![];
        for f in &fx {
            if only_space.is_some_and(|s| s != f.space) { continue; }
            let Some(data) = levels.get(&f.universe) else { continue };
            let Some(m) = &f.mode else { skipped.push(json!({ "f": f.id, "why": "NO MODE" })); continue };
            match decode_fixture(m, data, f.address) {
                Err(why) => skipped.push(json!({ "f": f.id, "why": why })),
                Ok(None) => {}
                Ok(Some((set, i))) => {
                    let i = set["intensity"].as_f64().unwrap_or(i);
                    let ix = match by_space.iter().position(|s| s.0 == f.space) { Some(x) => x, None => { by_space.push((f.space.clone(), Map::new(), vec![])); by_space.len() - 1 } };
                    by_space[ix].1.insert(f.id.clone(), Value::Object(set));
                    by_space[ix].2.push(json!({ "f": f.id, "label": f.label, "u": f.universe, "a": f.address, "level": pct_as(i, unit) }));
                }
            }
        }
        // nonzero addresses no fixture covers
        let mut unm: Vec<String> = vec![]; let mut unm_n = 0usize;
        let mut us: Vec<&u16> = levels.keys().collect(); us.sort();
        for u in us {
            let cov = covered.get(u);
            let a: Vec<u16> = levels[u].iter().enumerate().filter(|(i, v)| **v > 0 && !cov.is_some_and(|c| c.contains(&(*i as u16 + 1)))).map(|(i, _)| i as u16 + 1).collect();
            unm_n += a.len();
            if !a.is_empty() { unm.push(format!("U{u}: {}", ranges(a).join(", "))); }
        }
        let many = by_space.len() > 1;
        let mut made = vec![];
        for (space, set, rows) in by_space {
            let mut id = format!("cap-{cap_id}-{n}{}", if many { format!("-{space}") } else { String::new() });
            id = id.chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '-' }).collect();
            let base = id.clone(); let mut k = 2;
            while taken.contains(&id) || doc["looks"].get(&id).is_some_and(|v| !v.is_null()) || doc["overlays"].get(&id).is_some_and(|v| !v.is_null()) { id = format!("{base}-{k}"); k += 1; }
            taken.insert(id.clone());
            let name = if cues.len() == 1 { cap_name.clone() } else { format!("{cap_name} {n}") };
            let nfx = rows.len();
            looks.push((id.clone(), json!({ "name": name, "space": space, "tags": ["captured"], "source": format!("capture {cap_name} cue {n}"), "set": Value::Object(set) })));
            made.push(json!({ "id": id, "name": name, "space": space, "fixtures": nfx, "rows": rows.into_iter().take(500).collect::<Vec<_>>() }));
        }
        out_cues.push(json!({ "n": n, "looks": made, "skipped": skipped, "unmapped": unm.into_iter().take(20).collect::<Vec<_>>(), "unmappedCount": unm_n }));
    }
    if looks.is_empty() { return Err("NOTHING MAPS: NO PATCHED FIXTURE IS LIT IN THIS CAPTURE".into()); }
    Ok(Plan { looks, preview: json!({ "capture": cap_name, "unit": unit.label(), "rounding": ROUNDING, "cues": out_cues }) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::profile::{render_fixture, RenderValues};
    use crate::util::b64_encode;

    fn doc() -> Value {
        json!({
            "profiles": {
                "dim": { "modes": { "std": { "footprint": 2, "slots": [ { "param": "intensity", "ch": 1 }, { "param": "cct", "ch": 2, "min": 2700, "max": 6500 } ] } } },
                "rgb": { "modes": { "std": { "footprint": 3, "slots": [ { "param": "red", "ch": 1 }, { "param": "green", "ch": 2 }, { "param": "blue", "ch": 3 } ] } } },
                "bi":  { "modes": { "std": { "footprint": 2, "bicolour": { "warm": 3200, "cool": 5600 }, "slots": [ { "param": "warm", "ch": 1 }, { "param": "cool", "ch": 2 } ] } } }
            },
            "fixtures": {
                "1": { "label": "KEY", "profile": "dim", "mode": "std", "space": "main", "universe": 1, "address": 1 },
                "2": { "label": "WASH", "profile": "rgb", "mode": "std", "space": "main", "universe": 1, "address": 11 },
                "3": { "label": "BI", "profile": "bi", "mode": "std", "space": "main", "universe": 1, "address": 21 },
                "4": { "label": "DARK", "profile": "dim", "mode": "std", "space": "main", "universe": 1, "address": 31 }
            },
            "looks": {}, "overlays": {}
        })
    }
    fn cap(frame: &[u8; 512]) -> Value {
        json!({ "id": "c1", "name": "SNAP", "mode": "snapshot", "cues": [ { "n": 1, "levels": { "1": b64_encode(frame) } } ] })
    }

    #[test]
    fn maps_and_round_trips() {
        let mut f = [0u8; 512];
        f[0] = 200; f[1] = 128;            // dim: 78.4% intensity, cct mid
        f[10] = 255; f[11] = 64; f[12] = 0; // rgb
        f[20] = 90;                         // bicolour: not decoded
        f[99] = 77;                         // unpatched
        let d = doc();
        let p = plan(&d, &cap(&f), Unit::Pct, None, None).unwrap();
        assert_eq!(p.looks.len(), 1);
        let set = &p.looks[0].1["set"];
        assert!(set.get("4").is_none(), "dark fixture left out");
        assert!(set.get("3").is_none());
        let cue = &p.preview["cues"][0];
        assert_eq!(cue["skipped"][0]["f"], "3");
        assert_eq!(cue["unmapped"][0], "U1: 100");
        assert_eq!(cue["unmappedCount"], 1);
        // render the look values back: same DMX
        let mut out = [0u8; 512];
        for (id, addr) in [("1", 1u16), ("2", 11)] {
            let prof = if id == "1" { "dim" } else { "rgb" };
            let (mode, _) = norm_mode(&d["profiles"][prof]["modes"]["std"], "m");
            let mut rv = RenderValues::default();
            for (k, v) in set[id].as_object().unwrap() { rv.values.insert(k.clone(), v.as_f64().unwrap()); }
            render_fixture(&mode.unwrap(), &rv, &mut out, addr);
        }
        assert_eq!(&out[0..2], &f[0..2], "dimmer + cct");
        assert_eq!(&out[10..13], &f[10..13], "rgb without dimmer");
    }

    #[test]
    fn step_one_look_per_cue_and_unit_in_preview() {
        let mut a = [0u8; 512]; a[0] = 255;
        let mut b = [0u8; 512]; b[0] = 128;
        let c = json!({ "id": "c2", "name": "RUN", "mode": "step", "cues": [ { "n": 1, "levels": { "1": b64_encode(&a) } }, { "n": 2, "levels": { "1": b64_encode(&b) } } ] });
        let p = plan(&doc(), &c, Unit::Dmx, None, None).unwrap();
        assert_eq!(p.looks.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["cap-c2-1", "cap-c2-2"]);
        assert_eq!(p.preview["cues"][1]["looks"][0]["rows"][0]["level"], 128);
        let one = plan(&doc(), &c, Unit::N100, Some(2), None).unwrap();
        assert_eq!(one.looks.len(), 1);
        assert_eq!(one.preview["cues"][0]["looks"][0]["rows"][0]["level"], 50.0);
    }

    #[test]
    fn refuses_timeline_and_empty() {
        assert!(plan(&doc(), &json!({ "mode": "timeline" }), Unit::Pct, None, None).is_err());
        let z = [0u8; 512];
        assert!(plan(&doc(), &cap(&z), Unit::Pct, None, None).is_err());
    }

    #[test]
    fn id_taken_gets_suffix() {
        let mut f = [0u8; 512]; f[0] = 255;
        let mut d = doc(); d["looks"]["cap-c1-1"] = json!({ "name": "x" });
        assert_eq!(plan(&d, &cap(&f), Unit::Pct, None, None).unwrap().looks[0].0, "cap-c1-1-2");
    }
}
