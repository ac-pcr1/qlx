//! Library numbers (port of `src/look/library-numbers.js`): looks, overlays and FX each have a number pool per
//! space. A show that arrives without numbers gets them filled in before it compiles.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

pub const SECTIONS: [&str; 3] = ["looks", "overlays", "effects"];

pub const MAX_NUMBER: f64 = 9_007_199_254_740_991.0;

pub fn number_ok(n: f64) -> bool {
    n.is_finite() && n > 0.0 && n <= MAX_NUMBER
}

fn key(n: f64) -> u64 {
    n.to_bits()
}

fn first_free(used: &HashSet<u64>) -> f64 {
    let mut n = 1.0;
    while used.contains(&key(n)) {
        n += 1.0;
    }
    n
}

fn num_json(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 1e15 { json!(n as i64) } else { json!(n) }
}

/// `/^\d+(?:\.\d+)?$/`
fn numeric_id(id: &str) -> Option<f64> {
    let (a, b) = id.split_once('.').map_or((id, None), |(a, b)| (a, Some(b)));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if digits(a) && b.map_or(true, digits) { id.parse().ok() } else { None }
}

pub fn fill_library_numbers(doc: &mut Value) {
    for section in SECTIONS {
        let Some(map) = doc.get_mut(section).and_then(|v| v.as_object_mut()) else { continue };
        let mut pools: HashMap<String, HashSet<u64>> = HashMap::new();
        let mut missing: Vec<(String, String)> = Vec::new();
        for (id, o) in map.iter() {
            if id.starts_with('_') || !o.is_object() {
                continue;
            }
            let space = o.get("space").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let used = pools.entry(space.clone()).or_default();
            match o.get("number") {
                None | Some(Value::Null) => missing.push((id.clone(), space)),
                Some(n) => {
                    if let Some(n) = n.as_f64().filter(|n| number_ok(*n)) {
                        used.insert(key(n));
                    }
                }
            }
        }
        for (id, space) in &missing {
            if let Some(n) = numeric_id(id).filter(|n| number_ok(*n)) {
                let used = pools.get_mut(space).unwrap();
                if !used.contains(&key(n)) {
                    map.get_mut(id).unwrap()["number"] = num_json(n);
                    used.insert(key(n));
                }
            }
        }
        for (id, space) in &missing {
            if map[id].get("number").map_or(true, |v| v.is_null()) {
                let used = pools.get_mut(space).unwrap();
                let n = first_free(used);
                used.insert(key(n));
                map.get_mut(id).unwrap()["number"] = num_json(n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_per_space_and_keeps_given() {
        let mut d = json!({"looks": {"a": {"space": "s", "number": 2}, "b": {"space": "s"}, "c": {"space": "t"}, "7": {"space": "s"}}});
        fill_library_numbers(&mut d);
        assert_eq!(d["looks"]["a"]["number"], 2);
        assert_eq!(d["looks"]["7"]["number"], 7);
        assert_eq!(d["looks"]["b"]["number"], 1);
        assert_eq!(d["looks"]["c"]["number"], 1);
    }
}
