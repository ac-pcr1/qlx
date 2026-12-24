//! Cineo Quantum Studio personalities. Eos and station files carry one layout (RGBK +/-G, 8-bit); the fixture has 13.
//! Source: Quantum II user guide 1.1, appendix B (slot counts only). Assumed to match Quantum Studio.
//! UNVERIFIED: slot order of every mode but RGBK-G 8-bit (the imported `std`), and 16-bit as coarse/fine pairs.
use serde_json::{json, Value};

/// True for a profile name like `Cineo_Quantum_Studio_RGBK+-G`.
pub fn is_quantum_studio(name: &str) -> bool {
    let n: String = name.to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    n.contains("cineoquantumstudio")
}

/// (mode id, personality number, label, slot params, 16-bit)
const MODES: [(&str, u8, &str, &[&str], bool); 12] = [
    ("hsik", 1, "HSIK 8-bit", &["intensity", "cct", "hue", "sat"], false),
    ("hsik16", 2, "HSIK 16-bit", &["intensity", "cct", "hue", "sat"], true),
    ("rgbk", 3, "RGBK 8-bit", &["red", "green", "blue", "cct"], false),
    ("rgbk16", 4, "RGBK 16-bit", &["red", "green", "blue", "cct"], true),
    ("hsikg", 5, "HSIK +/-G 8-bit", &["intensity", "cct", "hue", "sat", "tint"], false),
    ("hsikg16", 6, "HSIK +/-G 16-bit", &["intensity", "cct", "hue", "sat", "tint"], true),
    ("rgbkg", 7, "RGBK +/-G 8-bit", &["red", "green", "blue", "cct", "tint"], false),
    ("rgbkg16", 8, "RGBK +/-G 16-bit", &["red", "green", "blue", "cct", "tint"], true),
    ("dim", 9, "DIM only 8-bit", &["intensity"], false),
    ("dim16", 10, "DIM only 16-bit", &["intensity"], true),
    ("dimcct", 11, "DIM + CCT 8-bit", &["intensity", "cct"], false),
    ("dimcct16", 12, "DIM + CCT 16-bit", &["intensity", "cct"], true),
];

fn mode(params: &[&str], wide: bool) -> Value {
    let step = if wide { 2 } else { 1 };
    let slots: Vec<Value> = params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let ch = i * step + 1;
            if wide { json!({ "param": p, "ch": ch, "bits": 16 }) } else { json!({ "param": p, "ch": ch }) }
        })
        .collect();
    json!({ "footprint": params.len() * step, "slots": slots })
}

/// Add the personalities the profile lacks. The imported mode keeps its id and stays the default.
pub fn add_modes(profile: &mut Value) {
    let name = profile["name"].as_str().unwrap_or("").to_string();
    if !is_quantum_studio(&name) { return; }
    let Some(modes) = profile["modes"].as_object_mut() else { return };
    for (id, num, label, params, wide) in MODES {
        // Personality 7 is the imported layout.
        if id == "rgbkg" { continue; }
        if modes.contains_key(id) { continue; }
        let mut m = mode(params, wide);
        m["label"] = json!(format!("{num} {label}"));
        modes.insert(id.to_string(), m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::profile::norm_mode;

    #[test]
    fn matches_names() {
        assert!(is_quantum_studio("Cineo_Quantum_Studio_RGBK+-G"));
        assert!(is_quantum_studio("Cineo Quantum Studio"));
        assert!(!is_quantum_studio("Cineo_Maverick"));
    }

    #[test]
    fn adds_eleven_modes_and_keeps_std() {
        let mut p = json!({ "name": "Cineo_Quantum_Studio_RGBK+-G", "modes": { "std": { "footprint": 5, "params": [["Red",1,1,3]] } } });
        add_modes(&mut p);
        let m = p["modes"].as_object().unwrap();
        assert_eq!(m.len(), 12);
        assert_eq!(m["std"]["footprint"], 5);
        assert_eq!(m["rgbkg16"]["footprint"], 10);
        for (k, v) in m { assert!(norm_mode(v, k).0.is_some(), "{k}"); }
        let (mm, errs) = norm_mode(&p["modes"]["rgbk16"], "m");
        assert!(errs.is_empty());
        assert_eq!(mm.unwrap().slots[3].ch, 7);
    }

    #[test]
    fn other_types_untouched() {
        let mut p = json!({ "name": "Dimmer", "modes": { "std": { "footprint": 1, "slots": [] } } });
        add_modes(&mut p);
        assert_eq!(p["modes"].as_object().unwrap().len(), 1);
    }
}
