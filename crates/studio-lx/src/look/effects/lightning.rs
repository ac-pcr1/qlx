//! Lightning: one strike a cycle, of a few quick flashes, on every fixture together.

use serde_json::Value;

use super::mix::Colour;
use super::{hash, num};

#[derive(Debug, Clone)]
pub struct Lightning {
    pub flashes: u32,
    /// Seconds each flash takes to die.
    pub decay: f64,
    /// Intensity at the top of a full flash.
    pub peak: f64,
    /// Seconds from strike to strike.
    pub period: f64,
}

impl Lightning {
    pub fn from_settings(s: &Value, period: f64) -> Result<Self, String> {
        Ok(Self { flashes: num(s, "lightning", "flashes", 3.0)? as u32, decay: num(s, "lightning", "decay", 0.12)?, peak: num(s, "lightning", "peak", 100.0)?, period })
    }

    /// How far toward `peak` at `cf` strikes. The index is not used: a strike lights everything at once.
    pub fn at(&self, seed: i32, _index: i32, cf: f64) -> (f64, Option<Colour>) {
        let n = cf.floor();
        let (t, n) = ((cf - n) * self.period, n as i32);
        // Strikes come at uneven moments in their cycle.
        let mut start = hash(seed, 0, n, 0) * 0.4 * self.period;
        let mut level = 0.0_f64;
        for k in 0..self.flashes as i32 {
            if t >= start && self.decay > 0.0 {
                let amp = if k == 0 { 1.0 } else { 0.4 + 0.6 * hash(seed, k, n, 1) };
                level = level.max(amp * (1.0 - (t - start) / self.decay).max(0.0));
            }
            start += 0.06 + 0.2 * hash(seed, k, n, 2);
        }
        (level, None)
    }
}
