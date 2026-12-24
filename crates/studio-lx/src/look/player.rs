//! LABS cue-list player: plays a capture (SNAPSHOT / STEP cues, or a TIMELINE) as raw universe frames. While a
//! capture is loaded and has output, its universes replace the look engine's frames for those universes (only
//! universes the show owns are sent). RELEASE hands them back. Per machine, not sent to the peer.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use serde_json::{json, Value};

use super::recordings::held_strobes;
use super::resolve::Runtime;
use super::show::Show;
use crate::util::{b64_decode, now_ms};

pub type Frame = [u8; 512];
type Levels = BTreeMap<u16, Frame>;

/// Lay the player's levels over the engine's frames. A space on SAFE keeps its own, and strobe slots stay open while the
/// show locks strobe.
pub fn play_over(show: &Show, rt: &Runtime, levels: &Levels, frames: &mut HashMap<String, HashMap<u16, Vec<u8>>>) {
    if levels.is_empty() { return; }
    for (id, sp) in frames.iter_mut() {
        if rt.spaces.get(id).map_or(false, |r| r.safe) { continue; }
        let held = show.spaces.get(id).map(|s| held_strobes(show, s)).unwrap_or_default();
        for (u, data) in levels {
            let Some(f) = sp.get_mut(u) else { continue };
            let own = std::mem::replace(f, data.to_vec());
            for (_, i) in held.iter().filter(|(x, _)| x == u) { if let (Some(to), Some(v)) = (f.get_mut(*i), own.get(*i)) { *to = *v; } }
        }
    }
}

fn decode(v: &Value) -> Levels {
    let mut o = Levels::new();
    for (k, s) in v.as_object().into_iter().flatten() {
        if let (Ok(u), Some(t)) = (k.parse::<u16>(), s.as_str()) {
            let b = b64_decode(t);
            let mut f = [0u8; 512];
            for (i, x) in b.iter().take(512).enumerate() { f[i] = *x; }
            o.insert(u, f);
        }
    }
    o
}

enum Kind {
    Cues(Vec<Levels>),
    Timeline { base: Levels, events: Vec<(f64, u16, usize, u8)>, duration: f64 },
}

struct Loaded {
    id: String,
    name: String,
    kind: Kind,
    /// Cues: index of the cue on its way or reached (None before the first GO).
    at: Option<usize>,
    from: Levels,
    to: Levels,
    t0: f64,
    fade_ms: f64,
    /// Timeline: when it started (None = not running).
    running: Option<f64>,
    out: bool,
}

#[derive(Default)]
pub struct Player { inner: Mutex<Option<Loaded>> }

fn mix(a: &Levels, b: &Levels, k: f64) -> Levels {
    let mut o = Levels::new();
    for u in a.keys().chain(b.keys()) {
        let z = [0u8; 512];
        let (x, y) = (a.get(u).unwrap_or(&z), b.get(u).unwrap_or(&z));
        let mut f = [0u8; 512];
        for i in 0..512 { f[i] = (x[i] as f64 + (y[i] as f64 - x[i] as f64) * k).round().clamp(0.0, 255.0) as u8; }
        o.insert(*u, f);
    }
    o
}

impl Loaded {
    fn now_frames(&self, now: f64) -> Levels {
        match &self.kind {
            Kind::Cues(_) => {
                let k = if self.fade_ms <= 0.0 { 1.0 } else { ((now - self.t0) / self.fade_ms).clamp(0.0, 1.0) };
                mix(&self.from, &self.to, k)
            }
            Kind::Timeline { base, events, .. } => {
                let mut f = base.clone();
                if let Some(t0) = self.running {
                    let t = now - t0;
                    for (ms, u, slot, v) in events { if *ms > t { break; } f.entry(*u).or_insert([0u8; 512])[*slot - 1] = *v; }
                }
                f
            }
        }
    }
}

impl Player {
    pub fn load(&self, cap: &Value) -> Result<(), String> {
        let mut g = self.inner.lock().unwrap();
        let kind = match cap["mode"].as_str() {
            Some("snapshot") | Some("step") => {
                let cues: Vec<Levels> = cap["cues"].as_array().into_iter().flatten().map(|c| decode(&c["levels"])).collect();
                if cues.is_empty() { return Err("NO CUES".into()); }
                Kind::Cues(cues)
            }
            Some("timeline") => {
                let events: Vec<(f64, u16, usize, u8)> = cap["events"].as_array().into_iter().flatten().filter_map(|e| {
                    let (t, u, s, v) = (e[0].as_f64()?, e[1].as_u64()? as u16, e[2].as_u64()? as usize, e[3].as_u64()? as u8);
                    (1..=512).contains(&s).then_some((t, u, s, v))
                }).collect();
                Kind::Timeline { base: decode(&cap["base"]), events, duration: cap["durationMs"].as_f64().unwrap_or(0.0) }
            }
            _ => return Err("CAN'T PLAY THIS".into()),
        };
        if cap["open"] == true { return Err("STILL RECORDING".into()); }
        *g = Some(Loaded { id: cap["id"].as_str().unwrap_or("").into(), name: cap["name"].as_str().unwrap_or("").into(), kind, at: None, from: Levels::new(), to: Levels::new(), t0: 0.0, fade_ms: 0.0, running: None, out: false });
        Ok(())
    }

    pub fn go(&self, now: f64, fade_s: Option<f64>) -> Result<String, String> {
        let mut g = self.inner.lock().unwrap();
        let l = g.as_mut().ok_or("NOTHING LOADED")?;
        let cur = l.now_frames(now);
        let fade = fade_s.filter(|f| f.is_finite() && *f >= 0.0).unwrap_or(1.0).min(600.0) * 1000.0;
        match &l.kind {
            Kind::Cues(c) => {
                let n = l.at.map_or(0, |i| i + 1);
                if n >= c.len() { return Err("END OF LIST".into()); }
                l.from = if l.out { cur } else { Levels::new() };
                l.to = c[n].clone(); l.t0 = now; l.fade_ms = if l.out { fade } else { 0.0 }; l.at = Some(n); l.out = true;
                Ok(format!("CUE {}", n + 1))
            }
            Kind::Timeline { .. } => { l.running = Some(now); l.out = true; Ok("TIMELINE START".into()) }
        }
    }

    /// BACK: the cue before, in a fixed 1 s. A timeline stops and releases.
    pub fn back(&self, now: f64) -> Result<String, String> {
        let mut g = self.inner.lock().unwrap();
        let l = g.as_mut().ok_or("NOTHING LOADED")?;
        let cur = l.now_frames(now);
        match &l.kind {
            Kind::Cues(c) => {
                let i = l.at.filter(|i| *i > 0).ok_or("AT FIRST CUE")?;
                l.from = cur; l.to = c[i - 1].clone(); l.t0 = now; l.fade_ms = 1000.0; l.at = Some(i - 1);
                Ok(format!("CUE {}", i))
            }
            Kind::Timeline { .. } => { l.running = None; l.out = false; Ok("TIMELINE STOPPED".into()) }
        }
    }

    /// RELEASE: hand the universes back to the look engine and unload.
    pub fn release(&self) { *self.inner.lock().unwrap() = None; }

    /// Frames to put over the engine's, empty while nothing plays.
    pub fn frames(&self, now: f64) -> Levels {
        let g = self.inner.lock().unwrap();
        match g.as_ref() { Some(l) if l.out => l.now_frames(now), _ => Levels::new() }
    }

    pub fn status(&self) -> Value {
        let g = self.inner.lock().unwrap();
        match g.as_ref() {
            None => json!({ "loaded": null }),
            Some(l) => {
                let now = now_ms();
                let (n, at, extra) = match &l.kind {
                    Kind::Cues(c) => (c.len(), l.at.map(|i| i + 1), json!(null)),
                    Kind::Timeline { duration, .. } => (0, None, json!({ "durationMs": duration, "ms": l.running.map(|t| (now - t).max(0.0).round()) })),
                };
                json!({ "loaded": { "id": l.id, "name": l.name, "mode": if matches!(l.kind, Kind::Cues(_)) { "cues" } else { "timeline" }, "cues": n, "at": at, "out": l.out, "timeline": extra,
                    "universes": l.now_frames(now).keys().collect::<Vec<_>>() } })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::b64_encode;

    fn lv(u: u16, v: u8) -> Value { let mut f = [0u8; 512]; f[0] = v; json!({ u.to_string(): b64_encode(&f) }) }

    #[test]
    fn cues_go_back_fade() {
        let p = Player::default();
        assert!(p.go(0.0, None).is_err());
        p.load(&json!({ "id": "c1", "name": "x", "mode": "step", "cues": [{ "levels": lv(6, 100) }, { "levels": lv(6, 200) }] })).unwrap();
        assert!(p.frames(0.0).is_empty()); // loaded is silent until GO
        p.go(0.0, None).unwrap();
        assert_eq!(p.frames(0.0)[&6][0], 100); // first cue snaps
        p.go(1000.0, Some(2.0)).unwrap();
        assert_eq!(p.frames(2000.0)[&6][0], 150); // halfway
        assert_eq!(p.frames(3000.0)[&6][0], 200);
        assert!(p.go(3000.0, None).is_err());
        p.back(3000.0).unwrap();
        assert_eq!(p.frames(3500.0)[&6][0], 150); // fixed 1 s
        assert_eq!(p.frames(4000.0)[&6][0], 100);
        assert!(p.back(4000.0).is_err());
        p.release();
        assert!(p.frames(4000.0).is_empty());
    }

    #[test]
    fn timeline_plays_by_time() {
        let p = Player::default();
        p.load(&json!({ "id": "c2", "name": "t", "mode": "timeline", "base": lv(6, 10), "events": [[500, 6, 1, 99], [900, 6, 1, 5]], "durationMs": 1000 })).unwrap();
        p.go(0.0, None).unwrap();
        assert_eq!(p.frames(100.0)[&6][0], 10);
        assert_eq!(p.frames(600.0)[&6][0], 99);
        assert_eq!(p.frames(950.0)[&6][0], 5);
        p.back(950.0).unwrap();
        assert!(p.frames(960.0).is_empty());
    }
}
