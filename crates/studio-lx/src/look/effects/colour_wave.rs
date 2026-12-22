//! Colour Wave: two or more colours following each other across the targets.

use serde_json::Value;

use super::mix::{mix, Blend, Colour};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveShape {
    Smooth,
    Linear,
    Step,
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
            _ => return Err("shape must be smooth, linear or step".into()),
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
        let n = colours.len();
        let x = (cf - cf.floor()) * n as f64;
        let i = (x.floor() as usize).min(n - 1);
        let f = match self.shape {
            WaveShape::Step => 0.0,
            WaveShape::Linear => x - i as f64,
            WaveShape::Smooth => (1.0 - (std::f64::consts::PI * (x - i as f64)).cos()) / 2.0,
        };
        mix(colours[i], colours[(i + 1) % n], f, self.blend)
    }
}
