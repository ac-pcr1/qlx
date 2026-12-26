//! Fixture profiles → DMX (port of `src/look/profile.js`).

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::colour::{gamut_of, xy_for};
use super::params::{clamp, home_default, range_of, EMITTERS};

#[derive(Debug, Clone)]
pub struct Slot {
    pub param: String,
    pub ch: u16,
    pub bits: u8,
    pub fine: Option<u16>,
    pub min: f64,
    pub max: f64,
    pub invert: bool,
    pub home: Option<f64>,
    pub fixed: Option<f64>,
    pub points: Option<Vec<(f64, f64)>>,
}

#[derive(Debug, Clone)]
pub struct Bicolour {
    pub warm: f64,
    pub cool: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Mode {
    pub footprint: u16,
    pub slots: Vec<Slot>,
    pub bicolour: Option<Bicolour>,
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for c in s.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_us = false;
        } else if !prev_us {
            out.push('_');
            prev_us = true;
        }
    }
    out.trim_matches('_').to_string()
}

pub(super) fn eos_param(name: &str) -> String {
    match slug(name).as_str() {
        "intens" | "intensity" | "dimmer" => "intensity".into(),
        "red" => "red".into(),
        "green" => "green".into(),
        "blue" => "blue".into(),
        "white" => "white".into(),
        "amber" => "amber".into(),
        "lime" => "lime".into(),
        "color_temperature" | "colour_temperature" | "cct" | "ctc" => "cct".into(),
        "tint" | "green_magenta" => "tint".into(),
        "hue" => "hue".into(),
        "saturation" | "sat" => "sat".into(),
        "strobe" | "shutter_strobe" => "strobe".into(),
        other => other.to_string(),
    }
}

/// Normalize a mode object from a show file.
pub fn norm_mode(m: &Value, where_: &str) -> (Option<Mode>, Vec<String>) {
    let mut errors = Vec::new();
    let obj = match m.as_object() {
        Some(o) => o,
        None => return (None, vec![format!("{where_}: not an object")]),
    };

    let mut slots: Vec<Slot> = Vec::new();
    if let Some(arr) = obj.get("slots").and_then(|v| v.as_array()) {
        for s in arr {
            let so = s.as_object();
            let param = so
                .and_then(|o| o.get("param"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let ch = so.and_then(|o| o.get("ch")).and_then(|v| v.as_u64()).unwrap_or(0) as u16;
            let bits = if so.and_then(|o| o.get("bits")).and_then(|v| v.as_u64()) == Some(16) {
                16
            } else {
                8
            };
            let fine = so
                .and_then(|o| o.get("fine"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u16);
            let (lo, hi) = range_of(&param);
            let min = so
                .and_then(|o| o.get("min"))
                .and_then(|v| v.as_f64())
                .unwrap_or(lo);
            let max = so
                .and_then(|o| o.get("max"))
                .and_then(|v| v.as_f64())
                .unwrap_or(hi);
            let invert = so
                .and_then(|o| o.get("invert"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let home = so.and_then(|o| o.get("home")).and_then(|v| v.as_f64());
            let fixed = so.and_then(|o| o.get("fixed")).and_then(|v| v.as_f64());
            let points = so.and_then(|o| o.get("points")).and_then(|v| v.as_array()).map(|pts| {
                pts.iter()
                    .filter_map(|q| {
                        let a = q.as_array()?;
                        if a.len() != 2 {
                            return None;
                        }
                        Some((a[0].as_f64()?, a[1].as_f64()?))
                    })
                    .collect::<Vec<_>>()
            });
            slots.push(Slot {
                param,
                ch,
                bits,
                fine,
                min,
                max,
                invert,
                home,
                fixed,
                points,
            });
        }
    } else if let Some(params) = obj.get("params").and_then(|v| v.as_array()) {
        let cct_min = obj
            .get("cct")
            .and_then(|c| c.get("min"))
            .and_then(|v| v.as_f64())
            .unwrap_or(2700.0);
        let cct_max = obj
            .get("cct")
            .and_then(|c| c.get("max"))
            .and_then(|v| v.as_f64())
            .unwrap_or(6500.0);
        let ranges = obj.get("ranges");
        for row in params {
            let a = match row.as_array() {
                Some(a) if a.len() >= 2 => a,
                _ => continue,
            };
            let name = a[0].as_str().unwrap_or("");
            let p = eos_param(name);
            let ch = a[1].as_u64().unwrap_or(0) as u16;
            let size = a.get(2).and_then(|v| v.as_u64()).unwrap_or(1);
            let bits = if size == 2 { 16 } else { 8 };
            let (lo, hi) = range_of(&p);
            let mut slot = Slot {
                param: p.clone(),
                ch,
                bits,
                fine: None,
                min: if p == "cct" { cct_min } else { lo },
                max: if p == "cct" { cct_max } else { hi },
                invert: false,
                home: None,
                fixed: None,
                points: None,
            };
            if let Some(r) = ranges.and_then(|rs| rs.get(name)).and_then(|v| v.as_object()) {
                if let Some(v) = r.get("min").and_then(|v| v.as_f64()) {
                    slot.min = v;
                }
                if let Some(v) = r.get("max").and_then(|v| v.as_f64()) {
                    slot.max = v;
                }
                if let Some(v) = r.get("home").and_then(|v| v.as_f64()) {
                    slot.home = Some(v);
                }
                if let Some(v) = r.get("fixed").and_then(|v| v.as_f64()) {
                    slot.fixed = Some(v);
                }
                if let Some(v) = r.get("invert").and_then(|v| v.as_bool()) {
                    slot.invert = v;
                }
                if let Some(pts) = r.get("points").and_then(|v| v.as_array()) {
                    slot.points = Some(
                        pts.iter()
                            .filter_map(|q| {
                                let a = q.as_array()?;
                                Some((a[0].as_f64()?, a[1].as_f64()?))
                            })
                            .collect(),
                    );
                }
            }
            slots.push(slot);
        }
    } else {
        return (
            None,
            vec![format!("{where_}: needs \"slots\" (or Eos-style \"params\")")],
        );
    }

    let footprint = obj
        .get("footprint")
        .and_then(|v| v.as_u64())
        .map(|n| n as u16)
        .unwrap_or_else(|| {
            slots
                .iter()
                .map(|s| {
                    if s.bits == 16 {
                        s.fine.unwrap_or(s.ch + 1)
                    } else {
                        s.ch
                    }
                })
                .max()
                .unwrap_or(0)
        });

    let mut used: HashMap<u16, String> = HashMap::new();
    for s in &mut slots {
        if s.param.is_empty() {
            errors.push(format!("{where_}: a slot has no param"));
        }
        if s.ch < 1 || s.ch > footprint {
            errors.push(format!(
                "{where_}: slot {} ch {} is outside 1..{footprint}",
                s.param, s.ch
            ));
        }
        s.bits = if s.bits == 16 { 16 } else { 8 };
        if s.bits == 16 {
            s.fine = Some(s.fine.unwrap_or(s.ch + 1));
        }
        if let Some(pts) = &s.points {
            let full = if s.bits == 16 { 65535.0 } else { 255.0 };
            if pts.len() < 2
                || pts
                    .iter()
                    .any(|(_, d)| !d.is_finite() || *d < 0.0 || *d > full)
                || pts.windows(2).any(|w| w[1].0 <= w[0].0)
            {
                errors.push(format!(
                    "{where_}: slot {} \"points\" needs two or more rising [value, DMX 0-{full}] pairs",
                    s.param
                ));
            }
        }
        let channels: Vec<u16> = if s.bits == 16 {
            vec![s.ch, s.fine.unwrap()]
        } else {
            vec![s.ch]
        };
        for c in channels {
            if let Some(prev) = used.insert(c, s.param.clone()) {
                errors.push(format!(
                    "{where_}: ch {c} is used by both {prev} and {}",
                    s.param
                ));
            }
        }
    }

    let bicolour = obj.get("bicolour").and_then(|b| {
        Some(Bicolour {
            warm: b.get("warm")?.as_f64()?,
            cool: b.get("cool")?.as_f64()?,
        })
    });

    let has = |p: &str| slots.iter().any(|s| s.param == p);
    if bicolour.is_some() && !(has("warm") && has("cool")) {
        errors.push(format!("{where_}: \"bicolour\" needs a warm and a cool slot"));
    }
    if (has("warm") || has("cool")) && bicolour.is_none() {
        errors.push(format!(
            "{where_}: warm/cool slots need \"bicolour\": {{ \"warm\": K, \"cool\": K }}"
        ));
    }

    (
        Some(Mode {
            footprint,
            slots,
            bicolour,
        }),
        errors,
    )
}

/// The parameters a mode can drive, in the order Node's `modeParams` produces them (a JS Set keeps insertion order).
pub fn mode_params_ordered(mode: &Mode) -> Vec<String> {
    let mut ps: Vec<String> = vec!["intensity".into()];
    let add = |ps: &mut Vec<String>, p: &str| {
        if !ps.iter().any(|x| x == p) {
            ps.push(p.to_string());
        }
    };
    for s in &mode.slots {
        if s.fixed.is_some() {
            continue;
        }
        if s.param == "warm" || s.param == "cool" {
            add(&mut ps, "cct");
            continue;
        }
        add(&mut ps, &s.param);
    }
    if mode.slots.iter().any(|s| EMITTERS.contains(&s.param.as_str())) {
        for p in ["cct", "tint", "hue", "sat"] {
            add(&mut ps, p);
        }
    }
    if gamut_of(Some(mode)).kind.is_some() {
        add(&mut ps, "x");
        add(&mut ps, "y");
    }
    ps
}

pub fn mode_params(mode: &Mode) -> HashSet<String> {
    mode_params_ordered(mode).into_iter().collect()
}

/// Cached gamut for a mode (Node `profile.js` `gamut`).
pub fn gamut(mode: &Mode) -> super::colour::Gamut {
    gamut_of(Some(mode))
}

pub fn slot_home(mode: &Mode, p: &str) -> f64 {
    if let Some(s) = mode.slots.iter().find(|x| x.param == p && x.home.is_some()) {
        return s.home.unwrap();
    }
    home_default(p).unwrap_or(0.0)
}

pub fn kelvin_rgb(k: f64) -> [f64; 3] {
    let t = clamp(k, 1000.0, 40_000.0) / 100.0;
    let r = if t <= 66.0 {
        255.0
    } else {
        329.698727446 * (t - 60.0).powf(-0.1332047592)
    };
    let g = if t <= 66.0 {
        99.4708025861 * t.ln() - 161.1195681661
    } else {
        288.1221695283 * (t - 60.0).powf(-0.0755148492)
    };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.5177312231 * (t - 10.0).ln() - 305.0447927307
    };
    let c = [clamp(r, 0.0, 255.0) / 255.0, clamp(g, 0.0, 255.0) / 255.0, clamp(b, 0.0, 255.0) / 255.0];
    let m = c[0].max(c[1]).max(c[2]);
    [c[0] / m, c[1] / m, c[2] / m]
}

pub fn hsv_rgb(h: f64, s: f64) -> [f64; 3] {
    let s = clamp(s, 0.0, 100.0) / 100.0;
    let h = (((h % 360.0) + 360.0) % 360.0) / 60.0;
    let i = h.floor() as usize;
    let f = h - i as f64;
    let p = 1.0 - s;
    let q = 1.0 - s * f;
    let t = 1.0 - s * (1.0 - f);
    let table = [
        [1.0, t, p],
        [q, 1.0, p],
        [p, 1.0, t],
        [p, q, 1.0],
        [t, p, 1.0],
        [1.0, p, q],
    ];
    table[i % 6]
}

pub fn bicolour_split(bi: &Bicolour, cct: f64, intensity: f64) -> (f64, f64) {
    let mw = 1e6 / bi.warm;
    let mc = 1e6 / bi.cool;
    let lo = bi.warm.min(bi.cool);
    let hi = bi.warm.max(bi.cool);
    let m = 1e6 / clamp(cct, lo, hi);
    let w = clamp((m - mc) / (mw - mc), 0.0, 1.0);
    let k = w.max(1.0 - w).max(1e-12);
    (intensity * w / k, intensity * (1.0 - w) / k)
}

fn from_points(pts: &[(f64, f64)], value: f64, full: f64) -> f64 {
    if value <= pts[0].0 {
        return pts[0].1 / full;
    }
    for i in 1..pts.len() {
        let (x1, y1) = pts[i];
        if value <= x1 {
            let (x0, y0) = pts[i - 1];
            return (y0 + (y1 - y0) * (value - x0) / (x1 - x0)) / full;
        }
    }
    pts.last().unwrap().1 / full
}

fn write_slot(data: &mut [u8], base: usize, s: &Slot, value: f64) {
    let mut n = if let Some(pts) = &s.points {
        from_points(pts, value, if s.bits == 16 { 65535.0 } else { 255.0 })
    } else if (s.max - s.min).abs() < f64::EPSILON {
        0.0
    } else {
        clamp((value - s.min) / (s.max - s.min), 0.0, 1.0)
    };
    if s.invert {
        n = 1.0 - n;
    }
    let i = base + s.ch as usize - 1;
    if s.bits == 16 {
        let v = (n * 65535.0).round() as u32;
        if i < data.len() {
            data[i] = (v >> 8) as u8;
        }
        let j = base + s.fine.unwrap_or(s.ch + 1) as usize - 1;
        if j < data.len() {
            data[j] = (v & 0xff) as u8;
        }
    } else if i < data.len() {
        data[i] = (n * 255.0).round() as u8;
    }
}

fn emitters(mode: &Mode, v: &HashMap<String, f64>) -> HashMap<String, f64> {
    let want: HashSet<&str> = mode
        .slots
        .iter()
        .map(|s| s.param.as_str())
        .filter(|p| EMITTERS.contains(p))
        .collect();
    let out = HashMap::new();
    let own = mode
        .slots
        .iter()
        .any(|s| s.param == "cct" || s.param == "hue");
    let cm = v.get("_cm_tag").map(|_| ""); // unused; we pass cm separately via values map key "_cm" as string encoded differently
    let _ = cm;
    // Colour model is carried as values["_cm"] is not f64 — callers pass via RenderValues
    let _ = own;
    let _ = want;
    out
}

/// Resolved fixture parameters for rendering (physical units + optional colour model).
#[derive(Debug, Clone, Default)]
pub struct RenderValues {
    pub values: HashMap<String, f64>,
    pub cm: Option<String>,
}

impl RenderValues {
    pub fn get(&self, p: &str) -> Option<f64> {
        self.values.get(p).copied()
    }
}

fn emitters_from(mode: &Mode, v: &RenderValues) -> HashMap<String, f64> {
    let want: Vec<String> = mode
        .slots
        .iter()
        .map(|s| s.param.clone())
        .filter(|p| EMITTERS.contains(&p.as_str()))
        .collect();
    let mut out = HashMap::new();
    let own = mode
        .slots
        .iter()
        .any(|s| s.param == "cct" || s.param == "hue");
    let cm = v.cm.as_deref();
    let has_emit_direct = EMITTERS.iter().any(|p| v.get(p).is_some()) && cm.is_none();
    if own || cm == Some("emit") || has_emit_direct {
        for p in &want {
            out.insert(p.clone(), v.get(p).unwrap_or(0.0));
        }
        return out;
    }
    let rgb = if cm == Some("hs") || (cm.is_none() && v.get("sat").unwrap_or(0.0) > 0.0) {
        hsv_rgb(v.get("hue").unwrap_or(0.0), v.get("sat").unwrap_or(0.0))
    } else {
        let mut rgb = kelvin_rgb(v.get("cct").unwrap_or(home_default("cct").unwrap_or(5600.0)));
        let tint = clamp(v.get("tint").unwrap_or(0.0), -100.0, 100.0) / 100.0;
        if tint > 0.0 {
            rgb[0] *= 1.0 - tint * 0.5;
            rgb[2] *= 1.0 - tint * 0.5;
        } else if tint < 0.0 {
            rgb[1] *= 1.0 + tint * 0.5;
        }
        rgb
    };
    let mut r = rgb[0];
    let mut g = rgb[1];
    let mut b = rgb[2];
    if want.iter().any(|p| p == "white") {
        let w = r.min(g).min(b);
        out.insert("white".into(), w * 100.0);
        r -= w;
        g -= w;
        b -= w;
    }
    out.insert("red".into(), r * 100.0);
    out.insert("green".into(), g * 100.0);
    out.insert("blue".into(), b * 100.0);
    for p in &want {
        out.entry(p.clone()).or_insert(0.0);
    }
    let _ = rgb;
    out
}

/// Write one fixture into a 512-slot universe buffer at a 1-based address.
pub fn render_fixture(mode: &Mode, values: &RenderValues, data: &mut [u8], address: u16) {
    // A colour held as xy becomes this unit's own hue/sat or CCT/tint.
    let mut owned: Option<RenderValues> = None;
    let values = if values.cm.as_deref() == Some("xy") {
        if let (Some(x), Some(y)) = (values.get("x"), values.get("y")) {
            if let Some(c) = xy_for(&gamut(mode), x, y) {
                let mut merged = values.clone();
                for (k, v) in c.values {
                    merged.values.insert(k, v);
                }
                merged.cm = Some(c.cm.to_string());
                owned = Some(merged);
            }
        }
        owned.as_ref().unwrap_or(values)
    } else {
        values
    };
    let base = address as usize - 1;
    let i = clamp(values.get("intensity").unwrap_or(0.0), 0.0, 100.0);
    let has_i = mode.slots.iter().any(|s| s.param == "intensity");
    let scale = if has_i { 1.0 } else { i / 100.0 };
    let em = if mode.slots.iter().any(|s| EMITTERS.contains(&s.param.as_str())) {
        Some(emitters_from(mode, values))
    } else {
        None
    };
    let bi = mode.bicolour.as_ref().map(|b| {
        bicolour_split(b, values.get("cct").unwrap_or_else(|| slot_home(mode, "cct")), i)
    });
    for s in &mode.slots {
        if let Some(fixed) = s.fixed {
            let idx = base + s.ch as usize - 1;
            if idx < data.len() {
                data[idx] = clamp(fixed.round(), 0.0, 255.0) as u8;
            }
            continue;
        }
        let fallback = || {
            values
                .get(&s.param)
                .unwrap_or_else(|| s.home.unwrap_or_else(|| home_default(&s.param).unwrap_or(s.min)))
        };
        let v = if s.param == "intensity" {
            i
        } else if s.param == "warm" {
            bi.map(|(w, _)| w).unwrap_or_else(fallback)
        } else if s.param == "cool" {
            bi.map(|(_, c)| c).unwrap_or_else(fallback)
        } else if let Some(em) = &em {
            if let Some(ev) = em.get(&s.param) {
                *ev * scale
            } else {
                fallback()
            }
        } else {
            fallback()
        };
        write_slot(data, base, s, v);
    }
}

// silence unused helper (kept for parity with JS emitters stub)
#[allow(dead_code)]
fn _emitters_unused(mode: &Mode, v: &HashMap<String, f64>) -> HashMap<String, f64> {
    emitters(mode, v)
}
