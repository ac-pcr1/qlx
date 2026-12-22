//! The effect engine. An effect is a generator, its settings and the fixtures it runs on.

use std::collections::HashMap;

use serde_json::Value;

use super::fx::{positions, RateSpec, ORDERS};
use super::show::Show;

pub mod colour_punch;
pub mod colour_wave;
pub mod mix;

pub use colour_punch::ColourPunch;
pub use colour_wave::{ColourWave, WaveShape};
pub use mix::{Blend, Colour};

#[derive(Debug, Clone)]
pub enum Generator {
    ColourWave(ColourWave),
    ColourPunch(ColourPunch),
}

#[derive(Debug, Clone)]
pub struct EffectDef {
    pub id: String,
    pub name: String,
    pub space: String,
    pub number: Option<f64>,
    pub generator: Generator,
    pub fixtures: Vec<String>,
    /// Where each fixture sits along the spread, 0..1.
    pub pos: HashMap<String, f64>,
    pub spread: f64,
    pub order: String,
    pub seed: i32,
    pub inn: f64,
    pub out: f64,
    pub duration: Option<f64>,
    pub priority: i64,
    pub htp: bool,
    pub level: f64,
    pub exclusive: Option<String>,
    pub stop_on_take: bool,
    pub clear_bus_on_cue_go: bool,
    pub rate: RateSpec,
}

pub(crate) fn word<'a>(s: &'a Value, key: &str, dflt: &'a str) -> &'a str {
    match s.get(key) {
        None => dflt,
        Some(v) => v.as_str().unwrap_or(""),
    }
}

/// `settings.colours`: at least `min` of `{ hue, sat, intensity? }`.
pub(crate) fn colours(s: &Value, min: usize) -> Result<Vec<Colour>, String> {
    let list = s.get("colours").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if list.len() < min {
        return Err(format!("needs at least {min} colour{}", if min == 1 { "" } else { "s" }));
    }
    list.iter()
        .map(|c| {
            let get = |k: &str, hi: f64| c.get(k).and_then(Value::as_f64).filter(|n| (0.0..=hi).contains(n));
            let (Some(hue), Some(sat)) = (get("hue", 360.0), get("sat", 100.0)) else {
                return Err("a colour needs hue 0..360 and sat 0..100".to_string());
            };
            let intensity = match c.get("intensity") {
                None => None,
                Some(_) => Some(get("intensity", 100.0).ok_or("colour intensity must be 0..100")?),
            };
            Ok(Colour { hue, sat, intensity })
        })
        .collect()
}

/// Compile one `effects.<id>` entry. Problems go to `errors`, prefixed `Effect <id>:`.
pub fn compile(id: &str, raw: &Value, show: &Show, errors: &mut Vec<String>, warnings: &mut Vec<String>) -> Option<EffectDef> {
    let before = errors.len();
    let mut bad = |m: String| errors.push(format!("Effect {id}: {m}"));
    if !raw.is_object() {
        bad("expected an object".into());
        return None;
    }
    let space = raw.get("space").and_then(Value::as_str).unwrap_or("");
    if !show.spaces.contains_key(space) {
        bad(format!("no space \"{space}\""));
        return None;
    }
    let none = Value::Object(Default::default());
    let settings = raw.get("settings").unwrap_or(&none);
    let generator = match raw.get("generator").and_then(Value::as_str).unwrap_or("") {
        "colour_wave" => ColourWave::from_settings(settings).map(Generator::ColourWave),
        "colour_punch" => ColourPunch::from_settings(settings).map(Generator::ColourPunch),
        other => Err(format!("unknown generator \"{other}\"")),
    };
    let generator = match generator {
        Ok(g) => g,
        Err(m) => {
            bad(m);
            return None;
        }
    };
    let punch = matches!(generator, Generator::ColourPunch(_));

    let mut num = |k: &str, dflt: f64, lo: f64, hi: f64| match raw.get(k) {
        None => dflt,
        Some(v) => v.as_f64().filter(|n| (lo..=hi).contains(n)).unwrap_or_else(|| {
            bad(format!("{k} must be a number from {lo} to {hi}"));
            dflt
        }),
    };
    let spread = num("spread", if punch { 0.0 } else { 100.0 }, 0.0, 100.0);
    let inn = num("in", 0.0, 0.0, 3600.0);
    let out = num("out", if punch { 0.5 } else { 0.0 }, 0.0, 3600.0);
    let level = num("level", 1.0, 0.0, 1.0);
    let duration = raw.get("duration").map(|_| num("duration", 1.0, 0.001, 86_400.0));
    let priority = num("priority", if punch { 100.0 } else { 0.0 }, -1000.0, 1000.0) as i64;
    let seed = num("seed", 1.0, i32::MIN as f64, i32::MAX as f64) as i32;

    let order = word(raw, "order", "forward").to_string();
    if !ORDERS.contains(&order.as_str()) {
        bad("order must be forward, reverse, out, in or random".into());
    }
    let merge = word(raw, "merge", "ltp");
    if merge != "ltp" && merge != "htp" {
        bad("merge must be ltp or htp".into());
    }

    let mut fixtures: Vec<String> = vec![];
    for t in raw.get("targets").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        let members = if show.fixtures.contains_key(t) {
            vec![t.to_string()]
        } else if let Some(g) = show.groups.get(t) {
            g.members.clone()
        } else {
            bad(format!("no fixture or group \"{t}\""));
            continue;
        };
        for f in members {
            if show.fixtures.get(&f).map(|x| x.space.as_str()) != Some(space) {
                bad(format!("{t} includes {f}, not in space {space}"));
            } else if !fixtures.contains(&f) {
                fixtures.push(f);
            }
        }
    }

    // A punch's speed is its own times; a wave's is rate, bpm or period.
    let rate = if let Generator::ColourPunch(p) = &generator {
        RateSpec { hz: None, bpm: None, period: Some(p.period()) }
    } else {
        let given: Vec<&str> = ["rate", "bpm", "period"].into_iter().filter(|k| raw.get(*k).is_some()).collect();
        if given.len() > 1 {
            bad("give one of rate, bpm or period".into());
        }
        let mut r = RateSpec { hz: None, bpm: None, period: Some(6.0) };
        if let Some(k) = given.first() {
            match raw.get(*k).and_then(Value::as_f64).filter(|n| *n > 0.0) {
                Some(n) => {
                    r.period = None;
                    match *k {
                        "rate" => r.hz = Some(n),
                        "bpm" => r.bpm = Some(n),
                        _ => r.period = Some(n),
                    }
                }
                None => bad(format!("{k} must be above 0")),
            }
        }
        r
    };
    if fixtures.is_empty() {
        warnings.push(format!("Effect {id}: touches no fixtures"));
    }
    if errors.len() > before {
        return None;
    }
    let flag = |k: &str| raw.get(k).and_then(Value::as_bool).unwrap_or(false);
    Some(EffectDef {
        id: id.into(),
        name: raw.get("name").and_then(Value::as_str).unwrap_or(id).into(),
        space: space.into(),
        number: raw.get("number").and_then(Value::as_f64),
        generator,
        pos: positions(&fixtures, &order, seed),
        fixtures,
        spread,
        order,
        seed,
        inn,
        out,
        duration,
        priority,
        htp: merge == "htp",
        level,
        exclusive: raw.get("exclusive").and_then(Value::as_str).map(str::to_string),
        stop_on_take: flag("stopOnTake"),
        clear_bus_on_cue_go: flag("clearBusOnCueGo"),
        rate,
    })
}
