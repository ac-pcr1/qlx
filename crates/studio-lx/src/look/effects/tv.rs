//! TV: the light of a screen changing scene.

use serde_json::Value;

use super::mix::Colour;
use super::{hash, num};

#[derive(Debug, Clone)]
pub struct Tv {
    /// How much darker the darkest scene is, 0..1.
    pub amount: f64,
    /// Seconds a scene lasts.
    pub scene: f64,
    /// Saturation of the scene colours; 0 keeps each fixture's colour.
    pub colour: f64,
}

/// Share of a scene spent getting there: reads as a cut without stepping.
const CUT: f64 = 0.1;

impl Tv {
    pub fn from_settings(s: &Value) -> Result<Self, String> {
        let scene = num(s, "scene", 2.5, 600.0)?;
        if scene < 0.1 {
            return Err("scene must be at least 0.1 seconds".into());
        }
        Ok(Self { amount: num(s, "amount", 50.0, 100.0)? / 100.0, scene, colour: num(s, "colour", 0.0, 100.0)? })
    }

    pub fn at(&self, seed: i32, index: i32, cf: f64) -> (f64, Option<Colour>) {
        let n = cf.floor();
        let (into, n) = (((cf - n) / CUT).min(1.0), n as i32);
        let dim = |n: i32| self.amount * hash(seed, index, n, 0);
        let (a, b) = (dim(n - 1), dim(n));
        let colour = (self.colour > 0.0).then(|| Colour { hue: 360.0 * hash(seed, index, n, 1), sat: self.colour, intensity: None });
        (1.0 - (a + (b - a) * into), colour)
    }
}
