//! What the graph draws: the engine's own calculation, sampled over one pass.

use serde::Serialize;

use super::{rate_hz, Colour, EffectDef, Generator};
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
    // Four example places when nothing is picked yet.
    let places: Vec<(String, String, f64)> = if def.fixtures.is_empty() {
        (0..4).map(|i| ((i + 1).to_string(), (i + 1).to_string(), i as f64 / 4.0)).collect()
    } else {
        def.fixtures
            .iter()
            .filter_map(|f| show.fixtures.get(f))
            .filter(|f| f.params.contains("hue"))
            .map(|f| (f.id.clone(), f.label.clone(), def.pos.get(&f.id).copied().unwrap_or(0.0)))
            .collect()
    };
    let cycles = match &def.generator {
        Generator::ColourPunch(p) => {
            let last = places.iter().map(|p| p.2).fold(0.0_f64, f64::max) * def.spread / 100.0;
            (if p.hits == 0 { 3 } else { p.hits }) as f64 + last
        }
        _ => 1.0,
    };
    let window = cycles / hz;
    let step = window / SAMPLES as f64;
    let was = Colour { hue: 0.0, sat: 0.0, intensity: None };
    let tracks = four(&places)
        .into_iter()
        .map(|(id, label, pos)| Track {
            id,
            label,
            samples: (0..SAMPLES)
                .map(|i| match def.sample(i as f64 * step * hz, pos, was, UNDER_INTENSITY) {
                    Some((c, intensity)) => [intensity.unwrap_or(UNDER_INTENSITY), c.hue, c.sat],
                    None => [UNDER_INTENSITY, 0.0, 0.0],
                })
                .collect(),
        })
        .collect();
    Preview { window, step, tracks }
}
