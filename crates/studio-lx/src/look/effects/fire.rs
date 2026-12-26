//! Fire: intensity wandering below what is on stage, optionally in flame colours.

use serde_json::Value;

use super::mix::Colour;
use super::{noise, num};

#[derive(Debug, Clone)]
pub struct Fire {
    /// How deep the flames dip, 0..1.
    pub amount: f64,
    /// Degrees of hue the flame colour wanders; 0 keeps each fixture's colour.
    pub shift: f64,
}

/// Flame orange.
const FLAME: f64 = 30.0;

impl Fire {
    pub fn from_settings(s: &Value) -> Result<Self, String> {
        Ok(Self { amount: num(s, "fire", "amount", 60.0)? / 100.0, shift: num(s, "fire", "shift", 0.0)? })
    }

    /// Intensity factor 0..1 at `cf` cycles, and a colour when `shift` asks for one.
    pub fn at(&self, seed: i32, index: i32, cf: f64) -> (f64, Option<Colour>) {
        // A slow swell with a quicker lick on top.
        let v = 0.7 * noise(seed, index, 0, cf) + 0.3 * noise(seed, index, 1, cf * 3.0);
        let colour = (self.shift > 0.0).then(|| Colour { hue: FLAME + self.shift * (noise(seed, index, 2, cf) - 0.5), sat: 100.0, intensity: None });
        (1.0 - self.amount * v, colour)
    }
}
