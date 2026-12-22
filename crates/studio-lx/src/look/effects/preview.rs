//! What the graph draws: the engine's own calculation, sampled over one pass.

use std::collections::HashMap;

use indexmap::IndexMap;
use serde::Serialize;

use super::{rate_hz, Colour, EffectDef, Generator};
use super::super::fx::{apply_fx_map, FxAnchor, FxDef, FxInst};
use super::super::resolve::SpaceState;
use super::super::show::Show;

pub const SAMPLES: usize = 200;
/// The look the graph assumes underneath: white at 30%.
pub const UNDER_INTENSITY: f64 = 30.0;

#[derive(Debug, Serialize)]
pub struct Track {
    pub id: String,
    pub label: String,
    /// intensity, hue, sat
    pub samples: Vec<[f64; 3]>,
}

#[derive(Debug, Serialize)]
pub struct Preview {
    /// Seconds shown.
    pub window: f64,
    pub step: f64,
    pub tracks: Vec<Track>,
}

fn four<T: Clone>(list: &[T]) -> Vec<T> {
    let (n, m) = (list.len(), list.len().min(4));
    (0..m).map(|i| list[if m < 2 { 0 } else { i * (n - 1) / (m - 1) }].clone()).collect()
}

pub fn preview(show: &Show, def: &EffectDef) -> Preview {
    let hz = rate_hz(def, None);
    // Four example places when nothing is picked yet (a chase or pulse needs real targets).
    let places: Vec<(String, String, f64)> = if def.fixtures.is_empty() && !matches!(def.generator, Generator::Recipe(_)) {
        (0..4).map(|i| ((i + 1).to_string(), (i + 1).to_string(), i as f64 / 4.0)).collect()
    } else {
        def.fixtures
            .iter()
            .filter_map(|f| show.fixtures.get(f))
            // Colour generators only reach fixtures that can do colour.
            .filter(|f| matches!(def.generator, Generator::Recipe(_)) || def.is_texture() || f.params.contains("hue"))
            .map(|f| (f.id.clone(), f.label.clone(), def.pos.get(&f.id).copied().unwrap_or(0.0)))
            .collect()
    };
    let cycles = match &def.generator {
        Generator::ColourPunch(p) => {
            let last = places.iter().map(|p| p.2).fold(0.0_f64, f64::max) * def.spread / 100.0;
            (if p.hits == 0 { 3 } else { p.hits }) as f64 + last
        }
        // Random holds one value a cycle, so several are needed to see it move.
        Generator::Recipe(r) if r.fx.type_ == "random" => 8.0,
        // Noise needs a few cycles to show its character.
        Generator::Fire(_) | Generator::Tv(_) => 6.0,
        Generator::Flicker(_) => 30.0,
        _ => 1.0,
    };
    let window = cycles / hz;
    let step = window / SAMPLES as f64;
    let was = Colour { hue: 0.0, sat: 0.0, intensity: None };
    let tracks = four(&places)
        .into_iter()
        .map(|(id, label, pos)| {
            let samples = match &def.generator {
                Generator::Recipe(r) => recipe_samples(show, &r.fx, &id, hz, step),
                _ if def.is_texture() => {
                    let index = def.fixtures.iter().position(|f| f == &id).unwrap_or_else(|| id.parse::<usize>().unwrap_or(1) - 1) as i32;
                    (0..SAMPLES)
                        .filter_map(|i| def.texture(index, i as f64 * step * hz, UNDER_INTENSITY))
                        .map(|(intensity, c)| [intensity, c.map_or(0.0, |c| c.hue), c.map_or(0.0, |c| c.sat)])
                        .collect()
                }
                _ => (0..SAMPLES)
                    .map(|i| match def.sample(&id, i as f64 * step * hz, pos, was, UNDER_INTENSITY) {
                        Some((c, intensity)) => [intensity.unwrap_or(UNDER_INTENSITY), c.hue, c.sat],
                        None => [UNDER_INTENSITY, 0.0, 0.0],
                    })
                    .collect(),
            };
            Track { id, label, samples }
        })
        .collect();
    Preview { window, step, tracks }
}

/// The same drawing the output uses, on one fixture, with fades left out so the graph shows the pattern.
fn recipe_samples(show: &Show, fx: &FxDef, fixture: &str, hz: f64, step: f64) -> Vec<[f64; 3]> {
    let mut fx = fx.clone();
    (fx.inn, fx.duration) = (0.0, None);
    let map: IndexMap<String, FxDef> = [(fx.id.clone(), fx.clone())].into_iter().collect();
    let inst = FxInst { fx: fx.id.clone(), at: 0.0, p0: 0.0, rel: None, out: None, anchor: FxAnchor { at: 0.0, cycles: 0.0, hz }, rate: None };
    (0..SAMPLES)
        .map(|i| {
            let under: HashMap<String, f64> = [("intensity", UNDER_INTENSITY), ("hue", 0.0), ("sat", 0.0)].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            let mut state: SpaceState = [(fixture.to_string(), under)].into_iter().collect();
            apply_fx_map(show, &map, &mut state, std::slice::from_ref(&inst), i as f64 * step * 1000.0);
            ["intensity", "hue", "sat"].map(|p| state[fixture].get(p).copied().unwrap_or(0.0))
        })
        .collect()
}
