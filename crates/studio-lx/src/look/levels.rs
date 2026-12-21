//! Level units for captures and imports. One converter for view and import.
//! DMX 0-255 integer; N100 0-100 integer; PCT 0-100 one decimal. Rounding is half up (away from zero for positives).

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit { Dmx, N100, Pct }

impl Unit {
    pub fn parse(s: &str) -> Option<Unit> {
        match s.trim().to_ascii_lowercase().as_str() {
            "255" | "dmx" | "0-255" => Some(Unit::Dmx),
            "100" | "0-100" => Some(Unit::N100),
            "pct" | "%" | "percent" => Some(Unit::Pct),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str { match self { Unit::Dmx => "0-255", Unit::N100 => "0-100", Unit::Pct => "PCT" } }
}

fn half_up(x: f64) -> f64 { (x + 0.5).floor() }

/// DMX byte to integer 0-100.
pub fn dmx_to_100(dmx: u8) -> u8 { half_up(dmx as f64 * 100.0 / 255.0) as u8 }
/// DMX byte to percent with one decimal.
pub fn dmx_to_pct(dmx: u8) -> f64 { half_up(dmx as f64 * 1000.0 / 255.0) / 10.0 }
/// Percent (0-100, any decimals) to a DMX byte, clamped.
pub fn pct_to_dmx(p: f64) -> u8 { half_up(p.clamp(0.0, 100.0) * 255.0 / 100.0).clamp(0.0, 255.0) as u8 }
/// A value in `from` to a DMX byte.
pub fn to_dmx(v: f64, from: Unit) -> u8 {
    match from { Unit::Dmx => half_up(v).clamp(0.0, 255.0) as u8, Unit::N100 | Unit::Pct => pct_to_dmx(v) }
}
/// Percent (0-100) as the number shown in `unit`.
pub fn pct_as(p: f64, unit: Unit) -> Value {
    match unit {
        Unit::Dmx => json!(pct_to_dmx(p)),
        Unit::N100 => json!(half_up(p.clamp(0.0, 100.0))),
        Unit::Pct => json!(half_up(p.clamp(0.0, 100.0) * 10.0) / 10.0),
    }
}
/// A DMX byte as the number shown in `unit`.
pub fn dmx_as(dmx: u8, unit: Unit) -> Value {
    match unit { Unit::Dmx => json!(dmx), Unit::N100 => json!(dmx_to_100(dmx)), Unit::Pct => json!(dmx_to_pct(dmx)) }
}
pub const ROUNDING: &str = "HALF UP. 0-100: round(dmx*100/255). PCT: one decimal. TO DMX: round(v*255/100).";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges() {
        assert_eq!(dmx_to_100(0), 0); assert_eq!(dmx_to_100(1), 0); assert_eq!(dmx_to_100(127), 50); assert_eq!(dmx_to_100(128), 50);
        assert_eq!(dmx_to_100(254), 100); assert_eq!(dmx_to_100(255), 100);
        assert_eq!(dmx_to_pct(1), 0.4); assert_eq!(dmx_to_pct(127), 49.8); assert_eq!(dmx_to_pct(128), 50.2); assert_eq!(dmx_to_pct(255), 100.0);
        assert_eq!(pct_to_dmx(0.0), 0); assert_eq!(pct_to_dmx(1.0), 3); assert_eq!(pct_to_dmx(50.0), 128); assert_eq!(pct_to_dmx(100.0), 255);
        assert_eq!(pct_to_dmx(150.0), 255); assert_eq!(pct_to_dmx(-3.0), 0);
        assert_eq!(to_dmx(300.0, Unit::Dmx), 255);
    }
    #[test]
    fn pct_round_trips_every_byte() {
        for d in 0..=255u8 { assert_eq!(pct_to_dmx(dmx_to_pct(d)), d, "dmx {d}"); }
    }
    #[test]
    fn hundred_is_lossy() {
        let lost = (0..=255u8).filter(|d| pct_to_dmx(dmx_to_100(*d) as f64) != *d).count();
        assert!(lost > 0);
        assert_eq!(pct_to_dmx(dmx_to_100(255) as f64), 255);
    }
    #[test]
    fn parse() { assert_eq!(Unit::parse("255"), Some(Unit::Dmx)); assert_eq!(Unit::parse("PCT"), Some(Unit::Pct)); assert_eq!(Unit::parse("x"), None); }
}
