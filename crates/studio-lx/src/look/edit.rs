//! Show edits (port of `placeEdit` in `src/look/config.js` and the `place` check in `src/look/commands.js`).
//!
//! Only `place` so far: `{ op: "place", positions: { <fixture>: { x, y } | null } }` sets or clears
//! `fixtures.<id>.map`, where fixtures sit on the STAGE plan (% of the plan, 0..100, rounded to 0.1).
//! It changes no output, so it needs no Setup PIN.

use serde_json::{Map, Value};

use super::show::Show;

pub const MAX_PLACE_FIXTURES: usize = 5000;
const PLAN_STEP: f64 = 10.0;

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

/// What the 3D viewer keeps on `map` beside x and y: head height in ft, plan aim in degrees, and the point the
/// fixture is aimed at (`[x %, y %, height ft]`, which wins over `aim`).
pub const VIEW_KEYS: [&str; 3] = ["trim", "aim", "target"];

/// Whether a `VIEW_KEYS` value is usable.
pub fn view_ok(key: &str, v: &Value) -> bool {
    match key {
        "trim" => num(v).map_or(false, |n| n > 0.0 && n < 200.0),
        "aim" => num(v).is_some(),
        "target" => v.as_array().map_or(false, |a| a.len() == 3 && a.iter().all(|n| num(n).is_some())),
        _ => false,
    }
}

/// What is wrong with a place command (lowercase, as Node's `checkCommand`), or `None`.
pub fn check_place(show: &Show, cmd: &Value) -> Option<String> {
    let Some(positions) = cmd.get("positions").and_then(|v| v.as_object()) else {
        return Some("place needs positions: { fixture: { x, y } | null }".into());
    };
    if positions.is_empty() || positions.len() > MAX_PLACE_FIXTURES {
        return Some("place needs fixtures".into());
    }
    for (f, p) in positions {
        if !show.fixtures.contains_key(f) {
            return Some(format!("no fixture \"{f}\""));
        }
        if p.is_null() {
            continue;
        }
        let shape = format!("fixture \"{f}\": position must be {{ x, y }}");
        let Some(o) = p.as_object() else { return Some(shape) };
        let (Some(x), Some(y)) = (o.get("x").and_then(num), o.get("y").and_then(num)) else { return Some(shape) };
        if o.keys().any(|k| k != "x" && k != "y") {
            return Some(shape);
        }
        if !(0.0..=100.0).contains(&x) || !(0.0..=100.0).contains(&y) {
            return Some(format!("fixture \"{f}\": x and y are 0..100 (% of the plan)"));
        }
    }
    None
}

/// A plan coordinate as Node writes it: rounded to 0.1, whole numbers without a decimal point.
fn plan_value(n: f64) -> Value {
    let r = (n * PLAN_STEP).round() / PLAN_STEP;
    if r.fract() == 0.0 { Value::from(r as i64) } else { Value::from(r) }
}

/// The show document with the positions applied, and the message; or the refusal.
/// `positions` must already have passed `check_place`.
pub fn place_edit(doc: &Value, positions: &Map<String, Value>) -> Result<(Value, String), String> {
    let mut next = doc.clone();
    let (mut placed, mut cleared) = (0usize, 0usize);
    for (id, p) in positions {
        let Some(fix_) = next.get_mut("fixtures").and_then(|v| v.get_mut(id)).and_then(|v| v.as_object_mut()) else {
            return Err(format!("NO FIXTURE {}", id.to_uppercase()));
        };
        if p.is_null() {
            if fix_.remove("map").is_some() {
                cleared += 1;
            }
            continue;
        }
        let x = p.get("x").and_then(num).unwrap_or(0.0);
        let y = p.get("y").and_then(num).unwrap_or(0.0);
        let mut m = Map::new();
        m.insert("x".into(), plan_value(x));
        m.insert("y".into(), plan_value(y));
        // Moving a fixture on the plan keeps its height and aim.
        for k in VIEW_KEYS {
            if let Some(v) = fix_.get("map").and_then(|o| o.get(k)).filter(|v| !v.is_null()) {
                m.insert(k.into(), v.clone());
            }
        }
        fix_.insert("map".into(), Value::Object(m));
        placed += 1;
    }
    if placed == 0 && cleared == 0 {
        return Err("NOTHING TO PLACE".into());
    }
    let mut parts = Vec::new();
    if placed > 0 {
        parts.push(format!("PLACED {placed}"));
    }
    if cleared > 0 {
        parts.push(format!("TOOK {cleared} OFF THE PLAN"));
    }
    Ok((next, parts.join(" · ")))
}
