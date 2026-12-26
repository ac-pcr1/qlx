//! Flicker: a faulty lamp, mostly steady with short dips.

use serde_json::Value;

use super::mix::Colour;
use super::{hash, num};

#[derive(Debug, Clone)]
pub struct Flicker {
    /// Deepest dip, 0..1.
    pub amount: f64,
    /// Share of cycles that dip, 0..1.
    pub dips: f64,
}

impl Flicker {
    pub fn from_settings(s: &Value) -> Result<Self, String> {
        Ok(Self { amount: num(s, "flicker", "amount", 40.0)? / 100.0, dips: num(s, "flicker", "dips", 20.0)? / 100.0 })
    }

    pub fn at(&self, seed: i32, index: i32, cf: f64) -> (f64, Option<Colour>) {
        let dip = |n: i32| if hash(seed, index, n, 0) < self.dips { self.amount * (0.5 + 0.5 * hash(seed, index, n, 1)) } else { 0.0 };
        let n = cf.floor();
        let (a, b) = (dip(n as i32), dip(n as i32 + 1));
        (1.0 - (a + (b - a) * (cf - n)), None)
    }
}
