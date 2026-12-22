//! The effect engine. An effect is a generator, its settings and the fixtures it runs on.

use std::collections::HashMap;

use serde_json::Value;

use super::bus::{compile_recipe, BusInst, BusRecipe};
use super::fx::{positions, RateSpec, ORDERS};
use super::params::{lerp_param, progress};
use super::resolve::{cm_tag, SpaceState};
use super::show::{compile_set_in, Show};

pub mod colour_punch;
pub mod colour_wave;
pub mod mix;
pub mod preview;

pub use colour_punch::ColourPunch;
pub use colour_wave::{ColourWave, WaveShape};
pub use mix::{mix, Blend, Colour};

#[derive(Debug, Clone)]
pub enum Generator {
    ColourWave(ColourWave),
    ColourPunch(ColourPunch),
    /// Pulse, chase and random, and old `effectsBus` recipes: drawn by the wave / chase / random code in `fx`.
    Recipe(Box<BusRecipe>),
}

#[derive(Debug, Clone)]
pub struct EffectDef {
    pub id: String,
    pub name: String,
    pub space: String,
    pub number: Option<f64>,
    pub generator: Generator,
    pub fixtures: Vec<String>,
    /// Where each fixture sits along the spread, 0..1.
    pub pos: HashMap<String, f64>,
    pub spread: f64,
    pub order: String,
    pub seed: i32,
    pub inn: f64,
    pub out: f64,
    pub duration: Option<f64>,
    pub priority: i64,
    pub htp: bool,
    pub level: f64,
    pub exclusive: Option<String>,
    pub stop_on_take: bool,
    pub clear_bus_on_cue_go: bool,
    pub rate: RateSpec,
    /// From the old `effectsBus` section, not from `effects`.
    pub legacy: bool,
}

pub(crate) fn word<'a>(s: &'a Value, key: &str, dflt: &'a str) -> &'a str {
    match s.get(key) {
        None => dflt,
        Some(v) => v.as_str().unwrap_or(""),
    }
}

/// `settings.colours`: at least `min` of `{ hue, sat, intensity? }`.
pub(crate) fn colours(s: &Value, min: usize) -> Result<Vec<Colour>, String> {
    let list = s.get("colours").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if list.len() < min {
        return Err(format!("needs at least {min} colour{}", if min == 1 { "" } else { "s" }));
    }
    list.iter()
        .map(|c| {
            let get = |k: &str, hi: f64| c.get(k).and_then(Value::as_f64).filter(|n| (0.0..=hi).contains(n));
            let (Some(hue), Some(sat)) = (get("hue", 360.0), get("sat", 100.0)) else {
                return Err("a colour needs hue 0..360 and sat 0..100".to_string());
            };
            let intensity = match c.get("intensity") {
                None => None,
                Some(_) => Some(get("intensity", 100.0).ok_or("colour intensity must be 0..100")?),
            };
            Ok(Colour { hue, sat, intensity })
        })
        .collect()
}

/// Compile one `effects.<id>` entry. Problems go to `errors`, prefixed `Effect <id>:`.
pub fn compile(id: &str, raw: &Value, show: &Show, errors: &mut Vec<String>, warnings: &mut Vec<String>) -> Option<EffectDef> {
    let before = errors.len();
    let mut bad = |m: String| errors.push(format!("Effect {id}: {m}"));
    if !raw.is_object() {
        bad("expected an object".into());
        return None;
    }
    let space = raw.get("space").and_then(Value::as_str).unwrap_or("");
    if !show.spaces.contains_key(space) {
        bad(format!("no space \"{space}\""));
        return None;
    }
    if let Some(name @ ("pulse" | "chase" | "random")) = raw.get("generator").and_then(Value::as_str) {
        return compile_recipe_effect(id, name, raw, show, errors, warnings);
    }
    let none = Value::Object(Default::default());
    let settings = raw.get("settings").unwrap_or(&none);
    let generator = match raw.get("generator").and_then(Value::as_str).unwrap_or("") {
        "colour_wave" => ColourWave::from_settings(settings).map(Generator::ColourWave),
        "colour_punch" => ColourPunch::from_settings(settings).map(Generator::ColourPunch),
        other => Err(format!("unknown generator \"{other}\"")),
    };
    let generator = match generator {
        Ok(g) => g,
        Err(m) => {
            bad(m);
            return None;
        }
    };
    let punch = matches!(generator, Generator::ColourPunch(_));

    let mut num = |k: &str, dflt: f64, lo: f64, hi: f64| match raw.get(k) {
        None => dflt,
        Some(v) => v.as_f64().filter(|n| (lo..=hi).contains(n)).unwrap_or_else(|| {
            bad(format!("{k} must be a number from {lo} to {hi}"));
            dflt
        }),
    };
    let spread = num("spread", if punch { 0.0 } else { 100.0 }, 0.0, 100.0);
    let inn = num("in", 0.0, 0.0, 3600.0);
    let out = num("out", if punch { 0.5 } else { 0.0 }, 0.0, 3600.0);
    let level = num("level", 1.0, 0.0, 1.0);
    let duration = raw.get("duration").map(|_| num("duration", 1.0, 0.001, 86_400.0));
    let priority = num("priority", if punch { 100.0 } else { 0.0 }, -1000.0, 1000.0) as i64;
    let seed = num("seed", 1.0, i32::MIN as f64, i32::MAX as f64) as i32;

    let order = word(raw, "order", "forward").to_string();
    if !ORDERS.contains(&order.as_str()) {
        bad("order must be forward, reverse, out, in or random".into());
    }
    let merge = word(raw, "merge", "ltp");
    if merge != "ltp" && merge != "htp" {
        bad("merge must be ltp or htp".into());
    }

    let mut fixtures: Vec<String> = vec![];
    for t in raw.get("targets").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        let members = if show.fixtures.contains_key(t) {
            vec![t.to_string()]
        } else if let Some(g) = show.groups.get(t) {
            g.members.clone()
        } else {
            bad(format!("no fixture or group \"{t}\""));
            continue;
        };
        for f in members {
            if show.fixtures.get(&f).map(|x| x.space.as_str()) != Some(space) {
                bad(format!("{t} includes {f}, not in space {space}"));
            } else if !fixtures.contains(&f) {
                fixtures.push(f);
            }
        }
    }

    // A punch's speed is its own times; a wave's is rate, bpm or period.
    let rate = if let Generator::ColourPunch(p) = &generator {
        RateSpec { hz: None, bpm: None, period: Some(p.period()) }
    } else {
        let given: Vec<&str> = ["rate", "bpm", "period"].into_iter().filter(|k| raw.get(*k).is_some()).collect();
        if given.len() > 1 {
            bad("give one of rate, bpm or period".into());
        }
        let mut r = RateSpec { hz: None, bpm: None, period: Some(6.0) };
        if let Some(k) = given.first() {
            match raw.get(*k).and_then(Value::as_f64).filter(|n| *n > 0.0) {
                Some(n) => {
                    r.period = None;
                    match *k {
                        "rate" => r.hz = Some(n),
                        "bpm" => r.bpm = Some(n),
                        _ => r.period = Some(n),
                    }
                }
                None => bad(format!("{k} must be above 0")),
            }
        }
        r
    };
    if fixtures.is_empty() {
        warnings.push(format!("Effect {id}: touches no fixtures"));
    }
    if errors.len() > before {
        return None;
    }
    let flag = |k: &str| raw.get(k).and_then(Value::as_bool).unwrap_or(false);
    Some(EffectDef {
        id: id.into(),
        name: raw.get("name").and_then(Value::as_str).unwrap_or(id).into(),
        space: space.into(),
        number: raw.get("number").and_then(Value::as_f64),
        generator,
        pos: positions(&fixtures, &order, seed),
        fixtures,
        spread,
        order,
        seed,
        inn,
        out,
        duration,
        priority,
        htp: merge == "htp",
        level,
        exclusive: raw.get("exclusive").and_then(Value::as_str).map(str::to_string),
        stop_on_take: flag("stopOnTake"),
        clear_bus_on_cue_go: flag("clearBusOnCueGo"),
        rate,
        legacy: false,
    })
}

impl EffectDef {
    /// What the generator puts on the fixture at `pos` (0..1 along the spread): a colour and, if it drives level,
    /// an intensity. None leaves the fixture as it is. The output and the graph both come from here.
    pub fn sample(&self, cycles: f64, pos: f64, was: Colour, under_intensity: f64) -> Option<(Colour, Option<f64>)> {
        let lag = pos * self.spread / 100.0;
        match &self.generator {
            Generator::ColourWave(w) => {
                let c = w.at(if w.reverse { -cycles - lag } else { cycles - lag });
                Some((c, c.intensity))
            }
            Generator::ColourPunch(p) => {
                let (c, env) = p.at(cycles - lag)?;
                let level = c.intensity.unwrap_or(100.0);
                Some((mix(was, Colour { intensity: None, ..c }, env, Blend::Straight), Some(under_intensity + (level - under_intensity) * env)))
            }
            // Drawn by `apply_bus`.
            Generator::Recipe(_) => None,
        }
    }

    /// Write this effect over `state` at `cycles`. `k` is its strength, 0..1: fade, level and FXGM together.
    pub fn apply(&self, show: &Show, state: &mut SpaceState, cycles: f64, k: f64) {
        if k <= 0.0 {
            return;
        }
        for f in &self.fixtures {
            let Some(fixture) = show.fixtures.get(f) else { continue };
            // Colour generators leave fixtures that cannot do colour alone.
            if !fixture.params.contains("hue") {
                continue;
            }
            let under = |p: &str| state.get(f).and_then(|s| s.get(p)).copied().unwrap_or(0.0);
            let in_hs = state.get(f).and_then(|s| s.get("_cm")).map_or(true, |t| *t == cm_tag("hs"));
            let was = Colour { hue: under("hue"), sat: if in_hs { under("sat") } else { 0.0 }, intensity: None };
            let pos = self.pos.get(f).copied().unwrap_or(0.0);
            let Some((colour, intensity)) = self.sample(cycles, pos, was, under("intensity")) else { continue };
            let st = state.entry(f.clone()).or_default();
            let mut put = |p: &str, v: f64| {
                if !fixture.params.contains(p) {
                    return;
                }
                let u = st.get(p).copied().unwrap_or(0.0);
                let v = if self.htp && p == "intensity" { v.max(u) } else { v };
                st.insert(p.into(), if k >= 1.0 { v } else { lerp_param(p, u, v, k) });
            };
            put("hue", colour.hue);
            put("sat", colour.sat);
            if let Some(i) = intensity {
                put("intensity", i);
            }
            st.insert("_cm".into(), cm_tag("hs"));
        }
    }
}

/// The running list reads old recipes and new effects alike.
pub fn from_recipe(id: &str, r: &BusRecipe, show: &Show) -> EffectDef {
    let x = &r.fx;
    let fixtures: Vec<String> = show.fixtures.keys().filter(|f| x.pos.contains_key(*f)).cloned().collect();
    EffectDef {
        id: id.into(),
        name: x.name.clone(),
        space: x.space.clone(),
        number: None,
        pos: x.pos.clone(),
        fixtures,
        spread: x.spread,
        order: x.order.clone(),
        seed: x.seed,
        inn: x.inn,
        out: x.out,
        duration: x.duration,
        priority: x.priority,
        htp: r.merge == "htp",
        level: r.level,
        exclusive: x.exclusive.clone(),
        stop_on_take: x.stop_on_take,
        clear_bus_on_cue_go: r.clear_bus_on_cue_go,
        rate: x.rate.clone(),
        legacy: true,
        generator: Generator::Recipe(Box::new(r.clone())),
    }
}

impl EffectDef {
    pub fn kind(&self) -> &str {
        match &self.generator {
            Generator::ColourWave(_) => "colour_wave",
            Generator::ColourPunch(_) => "colour_punch",
            Generator::Recipe(r) => &r.kind,
        }
    }

    pub fn is_legacy(&self) -> bool {
        self.legacy
    }

    /// A punch with a hit count: it ends by itself, and firing it again starts it over.
    pub fn is_one_shot(&self) -> bool {
        matches!(&self.generator, Generator::ColourPunch(p) if p.hits > 0)
    }
}

pub fn rate_hz(def: &EffectDef, rate: Option<&RateSpec>) -> f64 {
    if let Generator::Recipe(r) = &def.generator {
        return super::fx::rate_hz(&r.fx, rate);
    }
    let rate = rate.unwrap_or(&def.rate);
    rate.hz.or_else(|| rate.period.map(|p| 1.0 / p)).or_else(|| rate.bpm.map(|b| b / 60.0)).unwrap_or(1.0)
}

pub fn cycles(inst: &BusInst, now: f64) -> f64 {
    inst.anchor.cycles + inst.anchor.hz * (now - inst.anchor.at) / 1000.0
}

/// When a one-shot's last hit is over on its last fixture.
fn finish_at(def: &EffectDef, inst: &BusInst) -> Option<f64> {
    let Generator::ColourPunch(p) = &def.generator else { return None };
    if p.hits == 0 || inst.anchor.hz <= 0.0 {
        return None;
    }
    let last = def.pos.values().copied().fold(0.0_f64, f64::max) * def.spread / 100.0;
    Some(inst.anchor.at + (p.hits as f64 + last - inst.anchor.cycles) / inst.anchor.hz * 1000.0)
}

pub fn release_at(def: &EffectDef, inst: &BusInst) -> Option<f64> {
    inst.rel
        .or_else(|| finish_at(def, inst))
        .or_else(|| def.duration.map(|d| inst.at + ((1.0 - inst.p0) * def.inn + d) * 1000.0))
}

/// Fade level, 0..1.
pub fn level(def: &EffectDef, inst: &BusInst, now: f64) -> f64 {
    let pin = |t: f64| inst.p0 + (1.0 - inst.p0) * progress(t, inst.at, (1.0 - inst.p0) * def.inn, 0.0);
    match release_at(def, inst) {
        Some(r) if now >= r => {
            if inst.rel.is_none() && finish_at(def, inst).is_some() {
                0.0
            } else {
                pin(r) * (1.0 - progress(now, r, def.out, 0.0))
            }
        }
        _ => pin(now),
    }
}

pub fn done(def: &EffectDef, inst: &BusInst, now: f64) -> bool {
    match release_at(def, inst) {
        Some(r) if now >= r => (inst.rel.is_none() && finish_at(def, inst).is_some()) || progress(now, r, def.out, 0.0) >= 1.0,
        _ => false,
    }
}

/// Show-file edit `{ op: "effect", id, effect | null }`: the new document and what to tell the operator.
pub fn effect_edit(doc: &Value, cmd: &Value) -> Result<(Value, String), String> {
    let id = cmd.get("id").and_then(Value::as_str).filter(|s| !s.is_empty() && !s.starts_with('_')).ok_or("EFFECT NEEDS AN ID")?;
    let effect = cmd.get("effect").ok_or("EFFECT NEEDS A DEFINITION, OR NULL TO DELETE")?;
    if effect.to_string().len() > 200_000 {
        return Err("EFFECT IS TOO LARGE".into());
    }
    let mut next = doc.clone();
    let all = next
        .as_object_mut()
        .ok_or("SHOW MUST BE AN OBJECT")?
        .entry("effects")
        .or_insert_with(|| Value::Object(Default::default()))
        .as_object_mut()
        .ok_or("\"effects\" must be an object")?;
    let had = all.get(id).cloned();
    let (word, named) = if effect.is_null() {
        let old = had.ok_or_else(|| format!("NO EFFECT {}", id.to_uppercase()))?;
        all.remove(id);
        ("DELETED", old)
    } else {
        all.insert(id.into(), effect.clone());
        (if had.is_some() { "UPDATED" } else { "RECORDED" }, effect.clone())
    };
    let name = named.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(id);
    Ok((next, format!("{word} EFFECT {}", name.to_uppercase())))
}

/// Pulse, chase and random: the effect's common fields plus its settings, compiled by the recipe compiler.
fn compile_recipe_effect(id: &str, name: &str, raw: &Value, show: &Show, errors: &mut Vec<String>, warnings: &mut Vec<String>) -> Option<EffectDef> {
    const COMMON: [&str; 17] = ["name", "space", "targets", "in", "out", "duration", "priority", "rate", "bpm", "period", "spread", "order", "seed", "exclusive", "stopOnTake", "level", "merge"];
    let mut obj = raw.get("settings").and_then(Value::as_object).cloned().unwrap_or_default();
    for k in COMMON.into_iter().chain(["clearBusOnCueGo"]) {
        if let Some(v) = raw.get(k) {
            obj.insert(k.into(), v.clone());
        }
    }
    obj.insert("type".into(), Value::String(if name == "pulse" { "wave" } else { name }.into()));
    let targets = |t: &str, where_: &str, errors: &mut Vec<String>| {
        let found = if show.fixtures.contains_key(t) { Some(vec![t.to_string()]) } else { show.groups.get(t).map(|g| g.members.clone()) };
        if found.is_none() {
            errors.push(format!("{where_}: no fixture or group \"{t}\""));
        }
        found
    };
    let set = |set: &Value, space: &str, where_: &str, errors: &mut Vec<String>, warnings: &mut Vec<String>| {
        compile_set_in(&|_| true, set, space, where_, None, show, errors, warnings)
    };
    let check = |where_: &str, param: &str, _: f64, errors: &mut Vec<String>| {
        if !param.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            errors.push(format!("{where_}: \"{param}\" is not a parameter name"));
        }
    };
    let (mut found, before) = (Vec::new(), errors.len());
    let recipe = compile_recipe(id, &Value::Object(obj), show, &targets, &set, &check, &mut found, warnings);
    // The recipe compiler speaks of "FX x" and "Bus recipe x"; the operator made an effect.
    errors.extend(found.into_iter().map(|m| format!("Effect {id}:{}", m.split_once(id).map_or(m.as_str(), |x| x.1).trim_start_matches(':'))));
    let mut recipe = recipe?;
    if errors.len() > before {
        return None;
    }
    recipe.kind = name.into();
    let mut def = from_recipe(id, &recipe, show);
    def.legacy = false;
    def.number = raw.get("number").and_then(Value::as_f64);
    Some(def)
}
