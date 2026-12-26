//! What the graph draws: the engine's own calculation, sampled over a window of cycles.
//!
//! Each track is one fixture, and each lane is one thing the effect drives on it: intensity, hue, saturation, white
//! temperature, or COLOUR, which is where the waveform stands between the effect's own colours.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{json, Value};

use super::{as_hs, compile, palette_colour, rate_hz, Colour, EffectDef, Generator};
use super::super::fx::{apply_fx_map, chase_at, FxAnchor, FxDef, FxInst};
use super::super::params::{class_of, home_default, ParamClass};
use super::super::resolve::SpaceState;
use super::super::show::{Curve, Fixture, Show};

pub const SAMPLES: usize = 200;
/// Up to this many channels are drawn one waveform each; more are drawn as a map, a row for every one.
pub const WAVES: usize = 4;
/// Moments across the map, and the most rows it holds: past that it takes every second channel, every third, and so on.
pub const MAP_CELLS: usize = 100;
pub const MAP_ROWS: usize = 512;
/// The look the graph assumes underneath: white at 30%.
pub const UNDER_INTENSITY: f64 = 30.0;

/// Saturation of that look: none, but for a wave on hue alone, which shows only where the look has colour.
fn under_sat(def: &EffectDef) -> f64 {
    match &def.generator {
        Generator::Recipe(r) if r.fx.param.as_deref() == Some("hue") && r.fx.sat_low.is_none() => 100.0,
        _ => 0.0,
    }
}

/// A named height on a lane, and the colour it stands for (hue, sat).
#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Stop {
    pub at: f64,
    pub name: String,
    pub colour: Option<[f64; 2]>,
}

/// The waveform on one parameter. A null value is where the line breaks.
#[derive(Debug, Serialize)]
pub struct Lane {
    pub param: String,
    pub lo: f64,
    pub hi: f64,
    /// The top meets the bottom (hue, or a wave going round its colours): a fall from one to the other is no jump.
    pub round: bool,
    pub stops: Vec<Stop>,
    /// Which colour each hit of a punch takes: the sample it stands over, and its number in the list.
    pub hits: Vec<(usize, String)>,
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Serialize)]
pub struct Track {
    pub id: String,
    pub label: String,
    /// intensity, hue, sat
    pub samples: Vec<[f64; 3]>,
    pub lanes: Vec<Lane>,
}

/// Every channel over the same window: a row each, in the order the spread runs.
#[derive(Debug, Serialize)]
pub struct Map {
    pub cells: usize,
    /// A row stands for this many channels.
    pub each: usize,
    /// Row after row, three bytes (red, green, blue) a cell, as base64.
    pub rgb: String,
}

#[derive(Debug, Serialize)]
pub struct Preview {
    /// Seconds shown.
    pub window: f64,
    pub step: f64,
    /// Cycles shown, and the one it starts at.
    pub cycles: f64,
    pub from: f64,
    /// The window (0 the first) from which every later one is the same; null when they all differ.
    pub repeats: Option<u32>,
    /// Nothing is picked to run it on, so the tracks are example fixtures.
    pub example: bool,
    /// Saturation of the look it is drawn over.
    pub under_sat: f64,
    /// Fixtures it runs on.
    pub of: usize,
    /// Those fixtures in the order the spread runs, and the ones picked that it does nothing on.
    pub line: Vec<String>,
    pub skipped: Vec<String>,
    /// The fixtures drawn as waveforms: all of them up to `WAVES`, else the one asked for.
    pub tracks: Vec<Track>,
    pub map: Option<Map>,
}

/// Compile an effect as it stands in the editor and draw it. One that has no targets yet, which puts nothing out, is
/// drawn on four example fixtures that can do everything.
pub fn preview_of(raw: &Value, show: &Show, from: Option<f64>, open: Option<&str>) -> Result<Preview, String> {
    let id = raw["id"].as_str().unwrap_or("preview");
    let (mut errors, mut warnings) = (vec![], vec![]);
    let def = compile(id, raw, show, &mut errors, &mut warnings).ok_or_else(|| errors.join("; "))?;
    if !def.fixtures.is_empty() || !matches!(def.generator, Generator::Recipe(_)) {
        return Ok(preview(show, &def, from, open));
    }
    let mut show = show.clone();
    let mut raw = raw.clone();
    let names: Vec<String> = (1..=4).map(|i| i.to_string()).collect();
    for name in &names {
        let params = ["intensity", "hue", "sat", "cct"].into_iter().map(String::from).chain(raw["settings"]["param"].as_str().map(String::from)).collect();
        show.fixtures.insert(name.clone(), Fixture {
            id: name.clone(), label: name.clone(), profile: String::new(), space: def.space.clone(), universe: 0, address: 0, also: vec![],
            mode: Default::default(), params, trim: HashMap::new(), curve: Curve::Linear, map: None,
        });
    }
    raw["targets"] = json!(names);
    // A palette holds values for the show's own fixtures: the examples take its first colour.
    for st in raw["settings"]["steps"].as_array_mut().into_iter().flatten() {
        let Some(palette) = st["preset"].as_str().and_then(|p| show.presets.get(p)) else { continue };
        let mut step = json!({ "intensity": palette.values.values().find_map(|v| v.get("intensity")).copied().unwrap_or(100.0) });
        if let Some(c) = palette.values.values().find_map(palette_colour) {
            (step["hue"], step["sat"]) = (json!(c.hue), json!(c.sat));
        }
        for (k, v) in st.as_object().into_iter().flatten().filter(|(k, _)| k.as_str() != "preset") {
            step[k] = v.clone();
        }
        *st = step;
    }
    let def = compile(id, &raw, &show, &mut errors, &mut warnings).ok_or_else(|| errors.join("; "))?;
    Ok(Preview { example: true, ..preview(&show, &def, from, None) })
}

/// `from` is the cycle to start at: a running effect that never repeats is drawn where it is now. Without it, the
/// drawing is of the pattern once it repeats. `open` is the channel drawn as a waveform above the map.
pub fn preview(show: &Show, def: &EffectDef, from: Option<f64>, open: Option<&str>) -> Preview {
    let hz = rate_hz(def, None);
    // Four example places when nothing is picked yet (`preview_of` gives a pulse, chase or random real ones).
    let mut places: Vec<(String, String, f64)> = if def.fixtures.is_empty() && !matches!(def.generator, Generator::Recipe(_)) {
        (0..4).map(|i| ((i + 1).to_string(), (i + 1).to_string(), i as f64 / 4.0)).collect()
    } else {
        def.listed()
            .iter()
            .filter_map(|f| show.fixtures.get(f))
            .filter(|f| def.drives(f))
            .map(|f| (f.id.clone(), f.label.clone(), def.pos.get(&f.id).copied().unwrap_or(0.0)))
            .collect()
    };
    places.sort_by(|a, b| a.2.total_cmp(&b.2));
    let line: Vec<String> = places.iter().map(|p| p.0.clone()).collect();
    let skipped = def.listed().iter().filter(|f| !line.contains(f)).cloned().collect();
    let (cycles, repeats) = match &def.generator {
        Generator::ColourWave(_) => (1.0, Some(0)),
        Generator::ColourPunch(p) => {
            let last = places.iter().map(|p| p.2).fold(0.0_f64, f64::max) * def.spread / 100.0;
            if p.hits == 0 { (3.0 + last, None) } else { (p.hits as f64 + last, Some(0)) }
        }
        // Random holds one value a cycle, so several are needed to see it move.
        Generator::Recipe(r) if r.fx.type_ == "random" => (8.0, None),
        Generator::Recipe(r) if r.fx.type_ == "wave" => (1.0, Some(0)),
        // Its first step comes up from the look; after that it fades from its last.
        Generator::Recipe(r) => (1.0, (r.fx.direction.as_deref() != Some("random")).then_some(1)),
        // Noise needs a few cycles to show its character.
        Generator::Fire(_) | Generator::Tv(_) => (6.0, None),
        Generator::Flicker(_) => (30.0, None),
        Generator::Lightning(_) => (1.0, None),
    };
    let from = from.unwrap_or(repeats.unwrap_or(0) as f64 * cycles);
    let window = cycles / hz;
    let step = window / SAMPLES as f64;
    let at = |i: usize| from + i as f64 * step * hz;
    let was = Colour { hue: 0.0, sat: 0.0, intensity: None };
    let many = places.len() > WAVES;
    let drawn: Vec<(String, String, f64)> =
        if many { places.iter().find(|p| Some(p.0.as_str()) == open).or(places.first()).cloned().into_iter().collect() } else { places.clone() };
    let tracks = drawn
        .into_iter()
        .map(|(id, label, pos)| {
            let lag = pos * def.spread / 100.0;
            let intensity = |samples: &[[f64; 3]]| lane("intensity", 0.0, 100.0, samples.iter().map(|s| Some(s[0])).collect());
            let (samples, lanes) = match &def.generator {
                Generator::Recipe(r) => recipe(show, &r.fx, &id, under_sat(def), hz, from, step),
                Generator::Fire(_) | Generator::Flicker(_) | Generator::Lightning(_) | Generator::Tv(_) => {
                    let index = def.fixtures.iter().position(|f| f == &id).unwrap_or_else(|| id.parse::<usize>().unwrap_or(1) - 1) as i32;
                    let drawn: Vec<(f64, Option<Colour>)> = (0..SAMPLES).filter_map(|i| def.texture(index, at(i), UNDER_INTENSITY)).collect();
                    let samples: Vec<[f64; 3]> = drawn.iter().map(|(v, c)| [*v, c.map_or(0.0, |c| c.hue), c.map_or(0.0, |c| c.sat)]).collect();
                    let mut lanes = vec![intensity(&samples)];
                    if drawn.iter().any(|(_, c)| c.is_some()) {
                        lanes.push(hue_lane(&samples));
                    }
                    (samples, lanes)
                }
                Generator::ColourWave(_) | Generator::ColourPunch(_) => {
                    let samples: Vec<[f64; 3]> = (0..SAMPLES)
                        .map(|i| match def.sample(&id, at(i), pos, was, UNDER_INTENSITY) {
                            Some((c, intensity)) => [intensity.unwrap_or(UNDER_INTENSITY), c.hue, c.sat],
                            None => [UNDER_INTENSITY, 0.0, 0.0],
                        })
                        .collect();
                    let (colour, level) = colour_lane(def, &id, lag, &at);
                    let mut lanes = vec![colour];
                    if level {
                        lanes.push(intensity(&samples));
                    }
                    (samples, lanes)
                }
            };
            Track { id, label, samples, lanes }
        })
        .collect();
    Preview { window, step, cycles, from, repeats, example: def.fixtures.is_empty(), under_sat: under_sat(def), of: places.len(), line, skipped, tracks, map: many.then(|| map(show, def, &places, hz, from, window / MAP_CELLS as f64)) }
}

/// What every channel puts out at each moment. A colour effect that leaves the level alone is drawn at full, so its
/// colours can be told apart.
fn map(show: &Show, def: &EffectDef, places: &[(String, String, f64)], hz: f64, from: f64, step: f64) -> Map {
    let each = places.len().div_ceil(MAP_ROWS);
    let rows: Vec<&(String, String, f64)> = places.iter().step_by(each).collect();
    let index: HashMap<&str, i32> = def.fixtures.iter().enumerate().map(|(i, f)| (f.as_str(), i as i32)).collect();
    let mut cells = vec![[0.0; 3]; rows.len() * MAP_CELLS];
    let was = Colour { hue: 0.0, sat: 0.0, intensity: None };
    match &def.generator {
        Generator::Recipe(r) => {
            let names: Vec<&str> = rows.iter().map(|p| p.0.as_str()).collect();
            for (c, mut state) in states(show, &r.fx, &names, under_sat(def), hz, from, step, MAP_CELLS).into_iter().enumerate() {
                for (r, name) in names.iter().enumerate() {
                    cells[r * MAP_CELLS + c] = shown(&state.remove(*name).unwrap_or_default());
                }
            }
        }
        _ => {
            for (r, (id, _, pos)) in rows.iter().enumerate() {
                for c in 0..MAP_CELLS {
                    let at = from + c as f64 * step * hz;
                    cells[r * MAP_CELLS + c] = if def.is_texture() {
                        def.texture(index.get(id.as_str()).copied().unwrap_or(0), at, UNDER_INTENSITY).map_or([UNDER_INTENSITY, 0.0, 0.0], |(v, c)| [v, c.map_or(0.0, |c| c.hue), c.map_or(0.0, |c| c.sat)])
                    } else {
                        def.sample(id, at, *pos, was, UNDER_INTENSITY).map_or([UNDER_INTENSITY, 0.0, 0.0], |(c, v)| [v.unwrap_or(UNDER_INTENSITY), c.hue, c.sat])
                    };
                }
            }
        }
    }
    let level = cells.iter().any(|c| (c[0] - UNDER_INTENSITY).abs() > 0.01);
    let rgb: Vec<u8> = cells.iter().flat_map(|c| rgb_of([if level { c[0] } else { 100.0 }, c[1], c[2]])).collect();
    Map { cells: MAP_CELLS, each, rgb: crate::util::b64_encode(&rgb) }
}

/// Level, hue and saturation as the graph on the panel shows them.
fn rgb_of([level, hue, sat]: [f64; 3]) -> [u8; 3] {
    let (v, s) = ((level / 100.0).clamp(0.0, 1.0), (sat / 100.0).clamp(0.0, 1.0));
    [5.0, 3.0, 1.0].map(|n| {
        let k = (n + hue / 60.0_f64).rem_euclid(6.0);
        (255.0 * v * (1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0))).round() as u8
    })
}

fn lane(param: &str, lo: f64, hi: f64, values: Vec<Option<f64>>) -> Lane {
    Lane { param: param.into(), lo, hi, round: false, stops: vec![], hits: vec![], values }
}

/// Hue against the whole circle, whose top is its bottom.
fn hue_lane(samples: &[[f64; 3]]) -> Lane {
    Lane { round: true, ..lane("hue", 0.0, 360.0, samples.iter().map(|s| Some(s[1])).collect()) }
}

fn stop(at: usize, name: &str, c: Colour) -> Stop {
    Stop { at: at as f64, name: name.into(), colour: Some([c.hue, c.sat]) }
}

/// A colour generator's waveform on one fixture, and whether it moves the level too.
fn colour_lane(def: &EffectDef, fixture: &str, lag: f64, at: &dyn Fn(usize) -> f64) -> (Lane, bool) {
    match &def.generator {
        Generator::ColourWave(w) => {
            let colours = def.own.get(fixture).unwrap_or(&w.colours);
            let round = w.goes_round();
            let mut stops: Vec<Stop> = colours.iter().enumerate().map(|(i, c)| stop(i, &(i + 1).to_string(), *c)).collect();
            if round {
                stops.push(stop(colours.len(), "1", colours[0]));
            }
            let values = (0..SAMPLES).map(|i| Some(w.place(if w.reverse { -at(i) - lag } else { at(i) - lag }))).collect();
            let level = colours.iter().any(|c| c.intensity != colours[0].intensity);
            (Lane { round, hi: (stops.len() - 1) as f64, stops, ..lane("colour", 0.0, 1.0, values) }, level)
        }
        Generator::ColourPunch(p) => {
            // From the look up to the hit's colour. The hits take the colours in turn, so the top has no colour of its own
            // unless there is only one.
            let colours = def.own.get(fixture).unwrap_or(&p.colours);
            let top = Stop { at: 1.0, name: if colours.len() == 1 { "1" } else { "HIT" }.into(), colour: (colours.len() == 1).then(|| [colours[0].hue, colours[0].sat]) };
            let values = (0..SAMPLES).map(|i| Some(p.at_of(colours, at(i) - lag).map_or(0.0, |(_, env)| env))).collect();
            // Over the middle of each hold.
            let mid = (p.attack + p.hold / 2.0) / p.period();
            let mut hits: Vec<(usize, String)> = vec![];
            for i in 1..SAMPLES {
                let (a, b) = (at(i - 1) - lag, at(i) - lag);
                let n = (b - mid).floor();
                if colours.len() > 1 && n >= 0.0 && a < n + mid && p.at_of(colours, n + mid).is_some() {
                    hits.push((i, (n as usize % colours.len() + 1).to_string()));
                }
            }
            (Lane { hits, stops: vec![Stop { at: 0.0, name: "LOOK".into(), colour: None }, top], ..lane("colour", 0.0, 1.0, values) }, true)
        }
        _ => (lane("colour", 0.0, 1.0, vec![]), false),
    }
}

/// The output's own drawing of a pulse, chase or random on some fixtures, `n` moments a `step` apart, with fades left
/// out so the graph shows the pattern.
#[allow(clippy::too_many_arguments)]
fn states(show: &Show, fx: &FxDef, fixtures: &[&str], sat: f64, hz: f64, from: f64, step: f64, n: usize) -> Vec<SpaceState> {
    let mut fx = fx.clone();
    (fx.inn, fx.duration) = (0.0, None);
    let inst = FxInst { fx: fx.id.clone(), at: 0.0, p0: 0.0, rel: None, out: None, anchor: FxAnchor { at: 0.0, cycles: from, hz }, rate: None };
    let map: IndexMap<String, FxDef> = [(fx.id.clone(), fx)].into_iter().collect();
    let mut under: HashMap<String, f64> = [("intensity", UNDER_INTENSITY), ("hue", 0.0), ("sat", sat)].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    if let Some(k) = home_default("cct") {
        under.insert("cct".into(), k);
    }
    (0..n)
        .map(|i| {
            let mut state: SpaceState = fixtures.iter().map(|f| (f.to_string(), under.clone())).collect();
            apply_fx_map(show, &map, &mut state, std::slice::from_ref(&inst), i as f64 * step * 1000.0);
            state
        })
        .collect()
}

/// intensity, hue, sat
fn shown(s: &HashMap<String, f64>) -> [f64; 3] {
    let c = as_hs(s);
    [s.get("intensity").copied().unwrap_or(0.0), c.hue, c.sat]
}

/// One fixture's waveforms.
fn recipe(show: &Show, fx: &FxDef, fixture: &str, sat: f64, hz: f64, from: f64, step: f64) -> (Vec<[f64; 3]>, Vec<Lane>) {
    let states: Vec<HashMap<String, f64>> = states(show, fx, &[fixture], sat, hz, from, step, SAMPLES).into_iter().map(|mut s| s.remove(fixture).unwrap_or_default()).collect();
    let of = |p: &str| states.iter().map(|s| s.get(p).copied()).collect::<Vec<Option<f64>>>();
    let samples: Vec<[f64; 3]> = states.iter().map(shown).collect();
    let one = |p: &str| match p {
        "hue" => hue_lane(&samples),
        "cct" => {
            let (a, b) = (fx.low.unwrap_or(0.0), fx.high.unwrap_or(0.0));
            let values = of("cct");
            let (lo, hi) = if fx.mode.as_deref() == Some("abs") && a != b {
                (a.min(b), a.max(b))
            } else {
                let got = values.iter().flatten();
                (got.clone().copied().fold(f64::MAX, f64::min) - 100.0, got.copied().fold(f64::MIN, f64::max) + 100.0)
            };
            lane("cct", lo, hi, values)
        }
        p => lane(p, 0.0, 100.0, of(p)),
    };
    let lanes = if fx.type_ == "chase" {
        chase_lanes(fx, fixture, &samples, hz, from, step)
    } else {
        let param = fx.param.as_deref().unwrap_or("intensity");
        let mut lanes = vec![one(param)];
        if param == "hue" && fx.sat_low.is_some() && fx.sat_high.is_some() {
            lanes.push(one("sat"));
        }
        lanes
    };
    (samples, lanes)
}

/// A chase steps through its own list: which step the colour is on, and the level.
fn chase_lanes(fx: &FxDef, fixture: &str, samples: &[[f64; 3]], hz: f64, from: f64, step: f64) -> Vec<Lane> {
    let none = HashSet::new();
    let params = fx.params.get(fixture).unwrap_or(&none);
    let mut lanes = vec![];
    let lag = fx.pos.get(fixture).copied().unwrap_or(0.0) * fx.spread / 100.0;
    // Colour that never changes from step to step is no waveform.
    let coloured = params.iter().any(|p| class_of(p) == ParamClass::Color);
    let settled: Vec<(usize, i32, f64)> = (0..samples.len()).map(|i| chase_at(fx, from + i as f64 * step * hz - lag)).collect();
    let mut stops: Vec<Option<[f64; 2]>> = vec![None; fx.steps.len()];
    for ((cur, _, kk), s) in settled.iter().zip(samples) {
        if *kk >= 1.0 {
            stops[*cur] = Some([s[1], s[2]]);
        }
    }
    let seen: Vec<[f64; 2]> = stops.iter().flatten().copied().collect();
    if coloured && seen.iter().any(|c| (c[0] - seen[0][0]).abs() > 0.01 || (c[1] - seen[0][1]).abs() > 0.01) {
        // No height for the look its first step comes up from: the line starts where that step is reached.
        let values = settled.iter().map(|(cur, prev, kk)| if *prev < 0 && *kk < 1.0 { None } else { Some(*prev as f64 + (*cur as f64 - *prev as f64) * kk) }).collect();
        let stops = stops.into_iter().enumerate().map(|(i, colour)| Stop { at: i as f64, name: (i + 1).to_string(), colour }).collect();
        lanes.push(Lane { stops, ..lane("colour", 0.0, (fx.steps.len() - 1) as f64, values) });
    }
    if params.contains("intensity") || lanes.is_empty() {
        lanes.push(lane("intensity", 0.0, 100.0, samples.iter().map(|s| Some(s[0])).collect()));
    }
    lanes
}
