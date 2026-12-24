//! Recordings: a captured sACN stream played over the look, per space. Settings live in the show (`recordings.<id>`),
//! levels in `<show>.recordings/<id>.json` (the capture as it was saved). See the 2026-12-22 recordings design.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::output::space_frames;
use super::params::is_strobe;
use super::resolve::{cm_tag, gm_level, FixState, SpaceRuntime, SpaceState};
use super::show::{Show, Space};
use crate::util::b64_decode;

pub type Levels = BTreeMap<u16, [u8; 512]>;

#[derive(Debug, Clone)]
pub struct RecordingDef {
    pub name: String,
    pub space: String,
    pub number: Option<f64>,
    pub in_s: f64,
    pub out_s: Option<f64>,
    pub looping: bool,
    pub fade_in: f64,
    pub fade_out: f64,
}

/// Compile one `recordings.<id>` entry.
pub fn compile(id: &str, raw: &Value, show: &Show, errors: &mut Vec<String>) -> Option<RecordingDef> {
    let space = raw.get("space").and_then(Value::as_str).unwrap_or("");
    if !show.spaces.contains_key(space) {
        errors.push(format!("Recording {id}: no space \"{space}\""));
        return None;
    }
    let secs = |k: &str| raw.get(k).and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0);
    let in_s = secs("in").unwrap_or(0.0);
    Some(RecordingDef {
        name: raw.get("name").and_then(Value::as_str).unwrap_or(id).to_string(),
        space: space.to_string(),
        number: raw.get("number").and_then(Value::as_f64),
        in_s,
        out_s: secs("out").filter(|o| *o > in_s),
        looping: raw.get("loop").and_then(Value::as_bool).unwrap_or(false),
        fade_in: secs("fadeIn").unwrap_or(0.0),
        fade_out: secs("fadeOut").unwrap_or(0.0),
    })
}

/// `{ op: "recording", id, recording }`: add or change a recording's settings, or delete with null. The level data
/// is left in place, so UNDO brings a deleted one back whole.
pub fn edit(doc: &Value, cmd: &Value) -> Result<(Value, String), String> {
    let id = cmd.get("id").and_then(Value::as_str).filter(|s| !s.is_empty() && !s.starts_with('_')).ok_or("REC NEEDS AN ID")?;
    let entry = cmd.get("recording").ok_or("REC NEEDS SETTINGS, OR NULL TO DELETE")?;
    let mut next = doc.clone();
    let all = next.as_object_mut().ok_or("SHOW MUST BE AN OBJECT")?.entry("recordings").or_insert_with(|| Value::Object(Default::default()))
        .as_object_mut().ok_or("\"recordings\" must be an object")?;
    let had = all.get(id).cloned();
    let (word, named) = if entry.is_null() {
        let old = had.ok_or_else(|| format!("NO REC {}", id.to_uppercase()))?;
        all.remove(id);
        ("DELETED", old)
    } else {
        all.insert(id.into(), entry.clone());
        (if had.is_some() { "UPDATED" } else { "RECORDED" }, entry.clone())
    };
    let name = named.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(id);
    Ok((next, format!("{word} REC {}", name.to_uppercase())))
}

/// The levels of one recording.
pub struct Data {
    base: Levels,
    events: Vec<(f64, u16, usize, u8)>,
    pub duration_ms: f64,
    /// When it was saved, matching the show entry, so the other copy of a pair can tell a stale file.
    pub stamp: u64,
}

fn decode(v: &Value) -> Levels {
    let mut o = Levels::new();
    for (k, s) in v.as_object().into_iter().flatten() {
        if let (Ok(u), Some(t)) = (k.parse::<u16>(), s.as_str()) {
            let mut f = [0u8; 512];
            for (i, x) in b64_decode(t).iter().take(512).enumerate() {
                f[i] = *x;
            }
            o.insert(u, f);
        }
    }
    o
}

impl Data {
    /// A TIMELINE or SNAPSHOT capture. Step cue lists stay with the LABS player.
    pub fn from_capture(c: &Value) -> Result<Data, String> {
        let data = match c["mode"].as_str() {
            Some("timeline") => Data {
                base: decode(&c["base"]),
                events: c["events"].as_array().into_iter().flatten().filter_map(|e| {
                    let (t, u, s, v) = (e[0].as_f64()?, e[1].as_u64()? as u16, e[2].as_u64()? as usize, e[3].as_u64()? as u8);
                    (1..=512).contains(&s).then_some((t, u, s, v))
                }).collect(),
                duration_ms: c["durationMs"].as_f64().unwrap_or(0.0).max(0.0),
                stamp: c["stamp"].as_u64().unwrap_or(0),
            },
            Some("snapshot") => Data { base: decode(&c["cues"][0]["levels"]), events: vec![], duration_ms: 0.0, stamp: c["stamp"].as_u64().unwrap_or(0) },
            _ => return Err("ONLY A TIMELINE OR SNAPSHOT CAN BE A RECORDING".into()),
        };
        if c["open"] == true {
            return Err("STILL RECORDING".into());
        }
        if data.base.is_empty() {
            return Err("NO LEVELS".into());
        }
        Ok(data)
    }

    pub fn at(&self, ms: f64) -> Levels {
        let mut f = self.base.clone();
        for (t, u, slot, v) in &self.events {
            if *t > ms {
                break;
            }
            f.entry(*u).or_insert([0u8; 512])[*slot - 1] = *v;
        }
        f
    }
}

/// Level data by recording id, read from disk when first asked for.
#[derive(Default)]
pub struct Library {
    dir: Mutex<Option<PathBuf>>,
    cache: Mutex<HashMap<String, Arc<Data>>>,
}

impl Library {
    pub fn set_dir(&self, dir: PathBuf) {
        *self.dir.lock().unwrap() = Some(dir);
        self.cache.lock().unwrap().clear();
    }

    fn file(&self, id: &str) -> Option<PathBuf> {
        let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && !id.starts_with('.');
        self.dir.lock().unwrap().as_ref().filter(|_| plain).map(|d| d.join(format!("{id}.json")))
    }

    pub fn put(&self, id: &str, data: Data) {
        self.cache.lock().unwrap().insert(id.into(), Arc::new(data));
    }

    /// Keep a capture as recording `id`.
    pub fn save(&self, id: &str, capture: &Value) -> Result<(), String> {
        let data = Data::from_capture(capture)?;
        let file = self.file(id).ok_or("NO PLACE TO KEEP IT")?;
        std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        super::files::write_json_atomic(&file, capture)?;
        self.put(id, data);
        Ok(())
    }

    /// The capture file as saved, for the other copy of a pair.
    pub fn raw(&self, id: &str) -> Option<Value> {
        serde_json::from_str(&std::fs::read_to_string(self.file(id)?).ok()?).ok()
    }

    pub fn get(&self, id: &str) -> Option<Arc<Data>> {
        if let Some(d) = self.cache.lock().unwrap().get(id) {
            return Some(d.clone());
        }
        let data = Arc::new(Data::from_capture(&self.raw(id)?).ok()?);
        self.cache.lock().unwrap().insert(id.into(), data.clone());
        Some(data)
    }

    /// Forget a recording's levels, and its file.
    pub fn remove(&self, id: &str) {
        self.cache.lock().unwrap().remove(id);
        if let Some(f) = self.file(id) {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// A recording playing in a space.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayInst {
    pub id: String,
    pub at: f64,
    /// Released: when, over how many seconds, from what level.
    pub rel: Option<(f64, f64, f64)>,
    /// The one it replaced and when that started, shown under this one while it fades in.
    pub prev: Option<(String, f64)>,
}

/// Where `at`'s recording is, `now`: milliseconds into its data.
fn position(def: &RecordingDef, data: &Data, at: f64, now: f64) -> f64 {
    let start = (def.in_s * 1000.0).min(data.duration_ms);
    let len = span(def, data);
    if len <= 0.0 {
        return start;
    }
    let t = (now - at).max(0.0);
    start + if def.looping { t % len } else { t.min(len) }
}

/// Trimmed length in ms; 0 for a still.
fn span(def: &RecordingDef, data: &Data) -> f64 {
    let end = def.out_s.map_or(data.duration_ms, |o| (o * 1000.0).min(data.duration_ms));
    (end - (def.in_s * 1000.0).min(data.duration_ms)).max(0.0)
}

fn fade(elapsed_ms: f64, secs: f64) -> f64 {
    if secs <= 0.0 { 1.0 } else { (elapsed_ms / (secs * 1000.0)).clamp(0.0, 1.0) }
}

/// How much of the recording shows: 0 once it is over.
pub fn level(def: &RecordingDef, data: &Data, p: &PlayInst, now: f64) -> f64 {
    let up = fade(now - p.at, def.fade_in);
    if let Some((when, secs, from)) = p.rel {
        return if secs <= 0.0 { 0.0 } else { from * (1.0 - fade(now - when, secs)) };
    }
    let len = span(def, data);
    let over = now - p.at - len;
    if !def.looping && len > 0.0 && over >= 0.0 {
        return if def.fade_out <= 0.0 { 0.0 } else { up * (1.0 - fade(over, def.fade_out)) };
    }
    up
}

/// Which slots of each universe follow the grand master: those that move when a fixture's intensity does.
fn dimmed(show: &Show, space: &Space) -> HashMap<u16, Vec<u8>> {
    let state = |i: f64| -> SpaceState {
        space.fixtures.iter().map(|f| {
            let s: FixState = [("intensity", i), ("hue", 0.0), ("sat", 0.0), ("_cm", cm_tag("hs"))].into_iter().map(|(k, v)| (k.into(), v)).collect();
            (f.clone(), s)
        }).collect()
    };
    let (dark, full) = (space_frames(show, space, &state(0.0)), space_frames(show, space, &state(100.0)));
    full.into_iter().map(|(u, f)| {
        let d = &dark[&u];
        (u, f.iter().zip(d).map(|(a, b)| u8::from(a != b)).collect())
    }).collect()
}

/// The strobe and shutter slots (universe, index) raw levels may not touch: all of them, unless the show allows strobe.
pub fn held_strobes(show: &Show, space: &Space) -> std::collections::HashSet<(u16, usize)> {
    if show.output.strobe == "allow" {
        return Default::default();
    }
    space.fixtures.iter().filter_map(|id| show.fixtures.get(id)).flat_map(|f| {
        let slots: Vec<usize> = f.mode.slots.iter().filter(|s| is_strobe(&s.param)).flat_map(|s| [Some(s.ch), s.fine]).flatten().map(|c| c as usize).collect();
        std::iter::once((f.universe, f.address)).chain(f.also.iter().copied())
            .flat_map(move |(u, a)| slots.clone().into_iter().map(move |c| (u, a as usize + c - 2)))
    }).collect()
}

/// Lay a space's recording over the engine's frames for it. BLACKOUT and WORK LIGHTS win; GM dims.
pub fn play_over(show: &Show, library: &Library, space_id: &str, rt: &SpaceRuntime, frames: &mut HashMap<u16, Vec<u8>>, now: f64) {
    let Some(p) = &rt.play else { return };
    if rt.blackout || rt.safe {
        return;
    }
    let (Some(def), Some(data), Some(space)) = (show.recordings.get(&p.id), library.get(&p.id), show.spaces.get(space_id)) else { return };
    let k = level(def, &data, p, now);
    // The one it replaced shows under it while it fades in, from the first frame, and not again in its fade out.
    let prev = p.prev.as_ref().filter(|_| p.rel.is_none() && fade(now - p.at, def.fade_in) < 1.0);
    if k <= 0.0 && prev.is_none() {
        return;
    }
    let gm = gm_level(rt, now) / 100.0;
    let mask = (gm < 1.0).then(|| dimmed(show, space));
    let open = held_strobes(show, space);
    let draw = |frames: &mut HashMap<u16, Vec<u8>>, levels: Levels, k: f64| {
        for (u, rec) in levels {
            let Some(f) = frames.get_mut(&u) else { continue };
            for i in 0..f.len().min(512) {
                if open.contains(&(u, i)) { continue; }
                let dim = mask.as_ref().and_then(|m| m.get(&u)).map_or(false, |m| m[i] != 0);
                let to = rec[i] as f64 * if dim { gm } else { 1.0 };
                f[i] = (f[i] as f64 + (to - f[i] as f64) * k).round().clamp(0.0, 255.0) as u8;
            }
        }
    };
    if let Some((id, at)) = prev {
        if let (Some(d), Some(x)) = (show.recordings.get(id), library.get(id)) {
            // As far as it had faded in itself, or it would jump to full here.
            draw(frames, x.at(position(d, &x, *at, now)), fade(now - at, d.fade_in));
        }
    }
    draw(frames, data.at(position(def, &data, p.at, now)), k);
}
