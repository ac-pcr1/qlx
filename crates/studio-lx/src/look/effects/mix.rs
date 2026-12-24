//! Effect colours and how two of them blend.

use super::super::params::lerp_param;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colour {
    pub hue: f64,
    pub sat: f64,
    pub intensity: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blend {
    /// Crossfade the light itself: blue to yellow passes through white.
    Straight,
    /// Travel round the colour wheel, the short way.
    Wheel,
}

fn rgb(c: Colour) -> [f64; 3] {
    let (h, s) = (c.hue.rem_euclid(360.0) / 60.0, (c.sat / 100.0).clamp(0.0, 1.0));
    let ch = |n: f64| {
        let k = (n + h) % 6.0;
        1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [ch(5.0), ch(3.0), ch(1.0)]
}

/// Hue and saturation of a light mix, taken at full level (level is intensity's job).
fn hue_sat([r, g, b]: [f64; 3]) -> (f64, f64) {
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    if max <= 0.0 || d <= 1e-12 {
        return (0.0, 0.0);
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, d / max * 100.0)
}

/// `a` to `b`, `f` in 0..1. Intensity follows only when both colours give one.
pub fn mix(a: Colour, b: Colour, f: f64, blend: Blend) -> Colour {
    let f = f.clamp(0.0, 1.0);
    let intensity = match (a.intensity, b.intensity) {
        (Some(x), Some(y)) => Some(x + (y - x) * f),
        (x, y) => if f < 0.5 { x } else { y },
    };
    let (hue, sat) = if f <= 0.0 {
        (a.hue, a.sat)
    } else if f >= 1.0 {
        (b.hue, b.sat)
    } else {
        match blend {
            Blend::Wheel => (lerp_param("hue", a.hue, b.hue, f), a.sat + (b.sat - a.sat) * f),
            Blend::Straight => {
                let (x, y) = (rgb(a), rgb(b));
                hue_sat([0, 1, 2].map(|i| x[i] + (y[i] - x[i]) * f))
            }
        }
    };
    Colour { hue, sat, intensity }
}
