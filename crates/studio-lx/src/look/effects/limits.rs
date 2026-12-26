//! What each number of an effect may be: checked here, and sent to the panel so its fields hold nothing else.

use serde::Serialize;
use serde_json::{json, Value};

use super::super::library_numbers::MAX_NUMBER;
use super::super::params::range_of;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Limit {
    pub min: f64,
    /// None: no upper end.
    pub max: Option<f64>,
    /// `min` itself is refused.
    pub above: bool,
    pub whole: bool,
}

const fn to(min: f64, max: f64) -> Limit {
    Limit { min, max: Some(max), above: false, whole: false }
}
const fn whole(min: f64, max: f64) -> Limit {
    Limit { min, max: Some(max), above: false, whole: true }
}
const ABOVE_0: Limit = Limit { min: 0.0, max: None, above: true, whole: false };
const FROM_0: Limit = Limit { min: 0.0, max: None, above: false, whole: false };

impl Limit {
    pub fn ok(&self, n: f64) -> bool {
        n.is_finite() && if self.above { n > self.min } else { n >= self.min } && self.max.map_or(true, |m| n <= m)
    }
}

/// Fields every effect has.
pub const COMMON: [(&str, Limit); 11] = [
    ("spread", to(0.0, 100.0)),
    ("in", to(0.0, 3600.0)),
    ("out", to(0.0, 3600.0)),
    ("level", to(0.0, 1.0)),
    ("duration", to(0.001, 86_400.0)),
    ("priority", whole(-1000.0, 1000.0)),
    ("seed", whole(i32::MIN as f64, i32::MAX as f64)),
    ("period", ABOVE_0),
    ("rate", ABOVE_0),
    ("bpm", ABOVE_0),
    ("number", Limit { min: 0.0, max: Some(MAX_NUMBER), above: true, whole: false }),
];

/// A colour in a generator's list.
pub const COLOUR: [(&str, Limit); 3] = [("hue", to(0.0, 360.0)), ("sat", to(0.0, 100.0)), ("intensity", to(0.0, 100.0))];

/// Each generator's own settings. LOW and HIGH go by the parameter: see `json`.
pub const SETTINGS: [(&str, &[(&str, Limit)]); 8] = [
    ("colour_punch", &[("hits", whole(0.0, 1000.0)), ("attack", FROM_0), ("hold", FROM_0), ("decay", FROM_0), ("gap", FROM_0)]),
    ("pulse", &[("size", FROM_0)]),
    ("chase", &[("fade", to(0.0, 100.0))]),
    ("random", &[("size", FROM_0), ("smooth", to(0.0, 100.0))]),
    ("fire", &[("amount", to(0.0, 100.0)), ("shift", to(0.0, 60.0))]),
    ("flicker", &[("amount", to(0.0, 100.0)), ("dips", to(0.0, 100.0))]),
    ("lightning", &[("flashes", whole(0.0, 20.0)), ("decay", to(0.0, 10.0)), ("peak", to(0.0, 100.0))]),
    ("tv", &[("amount", to(0.0, 100.0)), ("scene", to(0.1, 600.0)), ("colour", to(0.0, 100.0))]),
];

/// Seconds a punch's four times have to add up to.
pub const PUNCH_PERIOD: f64 = 0.02;

fn find(list: &[(&str, Limit)], key: &str) -> Limit {
    list.iter().find(|(k, _)| *k == key).map_or_else(|| panic!("no limit for {key}"), |(_, l)| *l)
}
pub fn common(key: &str) -> Limit {
    find(&COMMON, key)
}
pub fn setting(generator: &str, key: &str) -> Limit {
    find(SETTINGS.iter().find(|(g, _)| *g == generator).map_or(&[], |(_, l)| l), key)
}
pub fn colour(key: &str) -> Limit {
    find(&COLOUR, key)
}

/// All of them, for the effect editor.
pub fn json() -> Value {
    let list = |l: &[(&str, Limit)]| Value::Object(l.iter().map(|(k, l)| (k.to_string(), json!(l))).collect());
    let param = |p: &str| {
        let (lo, hi) = range_of(p);
        (p.to_string(), json!(to(lo, hi)))
    };
    json!({
        "common": list(&COMMON),
        "colour": list(&COLOUR),
        "settings": Value::Object(SETTINGS.iter().map(|(g, l)| (g.to_string(), list(l))).collect()),
        "params": Value::Object(["intensity", "hue", "sat", "cct"].into_iter().map(param).collect()),
        "punchPeriod": PUNCH_PERIOD,
    })
}
