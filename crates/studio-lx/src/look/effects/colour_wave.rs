//! Colour Wave: two or more colours following each other across the targets.

use serde_json::Value;

use super::mix::{Blend, Colour};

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
        let colours = super::colours(s, 2)?;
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
