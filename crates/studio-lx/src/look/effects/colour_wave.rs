//! Colour Wave: a waveform that runs through a list of colours, as an intensity wave runs between LOW and HIGH.

use serde_json::Value;

use super::mix::{mix, Blend, Colour};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveShape {
    /// SINE, TRIANGLE and SQUARE on the panel. With three or more colours they go round the list, last to first.
    Smooth,
    Linear,
    Step,
    /// First colour to last (or last to first), then a jump back.
    Ramp,
    Saw,
}

#[derive(Debug, Clone)]
pub struct ColourWave {
    pub colours: Vec<Colour>,
    pub blend: Blend,
    pub shape: WaveShape,
    pub reverse: bool,
}

impl ColourWave {
    pub fn from_settings(s: &Value) -> Result<Self, String> {
        let mut colours = super::colours(s, 2)?;
        for c in &mut colours {
            c.intensity.get_or_insert(100.0);
        }
        let blend = match super::word(s, "blend", "straight") {
            "straight" => Blend::Straight,
            "wheel" => Blend::Wheel,
            _ => return Err("blend must be straight or wheel".into()),
        };
        let shape = match super::word(s, "shape", "smooth") {
            "smooth" => WaveShape::Smooth,
            "linear" => WaveShape::Linear,
            "step" => WaveShape::Step,
            "ramp" => WaveShape::Ramp,
            "saw" => WaveShape::Saw,
            _ => return Err("shape must be smooth, linear, step, ramp or saw".into()),
        };
        let reverse = match super::word(s, "direction", "forward") {
            "forward" => false,
            "reverse" => true,
            _ => return Err("direction must be forward or reverse".into()),
        };
        Ok(Self { colours, blend, shape, reverse })
    }
}

impl ColourWave {
    /// The colour at `cf` cycles. One cycle passes through every colour and back to the first.
    pub fn at(&self, cf: f64) -> Colour {
        self.at_of(&self.colours, cf)
    }

    /// `at` with one fixture's own colours (a saved palette gives each its own).
    pub fn at_of(&self, colours: &[Colour], cf: f64) -> Colour {
        let (i, j, f) = self.between(colours.len(), cf);
        mix(colours[i], colours[j], f, self.blend)
    }

    /// Which two of `n` colours it is between at `cf` cycles, and how far from the first to the second.
    fn between(&self, n: usize, cf: f64) -> (usize, usize, f64) {
        let ph = cf - cf.floor();
        if let WaveShape::Ramp | WaveShape::Saw = self.shape {
            let x = (if self.shape == WaveShape::Saw { 1.0 - ph } else { ph }) * (n - 1) as f64;
            let i = (x.floor() as usize).min(n - 2);
            return (i, i + 1, x - i as f64);
        }
        let x = ph * n as f64;
        let i = (x.floor() as usize).min(n - 1);
        let f = match self.shape {
            WaveShape::Linear => x - i as f64,
            WaveShape::Smooth => (1.0 - (std::f64::consts::PI * (x - i as f64)).cos()) / 2.0,
            _ => 0.0,
        };
        (i, (i + 1) % n, f)
    }

    /// Goes round the list from the last colour straight to the first (three or more colours that fade).
    pub fn goes_round(&self) -> bool {
        self.colours.len() > 2 && matches!(self.shape, WaveShape::Smooth | WaveShape::Linear)
    }

    /// The waveform itself: 0 is the first colour, 1 the second and so on. Going round, the first is also at the top.
    pub fn place(&self, cf: f64) -> f64 {
        let n = self.colours.len();
        let (i, j, f) = self.between(n, cf);
        if j < i && !self.goes_round() { i as f64 * (1.0 - f) } else { i as f64 + f }
    }
}
