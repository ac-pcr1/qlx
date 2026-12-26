//! Colour Punch: hits of colour over whatever is on stage.

use serde_json::Value;

use super::limits;
use super::mix::Colour;

#[derive(Debug, Clone)]
pub struct ColourPunch {
    pub colours: Vec<Colour>,
    /// 0 repeats until released.
    pub hits: u32,
    pub attack: f64,
    pub hold: f64,
    pub decay: f64,
    pub gap: f64,
}

impl ColourPunch {
    pub fn from_settings(s: &Value) -> Result<Self, String> {
        let mut colours = super::colours(s, 1)?;
        for c in &mut colours {
            c.intensity.get_or_insert(100.0);
        }
        let secs = |k: &str, dflt: f64| match s.get(k) {
            None => Ok(dflt),
            Some(v) => v.as_f64().filter(|n| limits::setting("colour_punch", k).ok(*n)).ok_or_else(|| format!("{k} must be seconds, 0 or more")),
        };
        let hits = match s.get("hits") {
            None => 3,
            Some(v) => v.as_u64().filter(|n| limits::setting("colour_punch", "hits").ok(*n as f64)).ok_or("hits must be a whole number, 0 to 1000")? as u32,
        };
        let p = Self { colours, hits, attack: secs("attack", 0.05)?, hold: secs("hold", 0.2)?, decay: secs("decay", 0.6)?, gap: secs("gap", 0.15)? };
        if p.period() < limits::PUNCH_PERIOD {
            return Err(format!("attack, hold, decay and gap together must be at least {} seconds", limits::PUNCH_PERIOD));
        }
        Ok(p)
    }

    /// Seconds from one hit to the next.
    pub fn period(&self) -> f64 {
        self.attack + self.hold + self.decay + self.gap
    }
}

impl ColourPunch {
    /// The colour and envelope (0..1) at `cf` hits. None before the first, in the gap and after the last.
    pub fn at(&self, cf: f64) -> Option<(Colour, f64)> {
        self.at_of(&self.colours, cf)
    }

    /// `at` with one fixture's own colours.
    pub fn at_of(&self, colours: &[Colour], cf: f64) -> Option<(Colour, f64)> {
        if cf < 0.0 || (self.hits > 0 && cf >= self.hits as f64) {
            return None;
        }
        let n = cf.floor();
        let t = (cf - n) * self.period();
        let env = if t < self.attack {
            t / self.attack
        } else if t <= self.attack + self.hold {
            1.0
        } else if t < self.attack + self.hold + self.decay {
            1.0 - (t - self.attack - self.hold) / self.decay
        } else {
            return None;
        };
        Some((colours[n as usize % colours.len()], env))
    }
}
