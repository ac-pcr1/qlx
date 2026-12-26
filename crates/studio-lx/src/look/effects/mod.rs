//! The effect engine. An effect is a generator, its settings and the fixtures it runs on.

use std::collections::HashMap;

use serde_json::Value;

use super::bus::{compile_recipe, BusInst, BusRecipe};
use super::fx::{positions, RateSpec, ORDERS};
use super::params::{lerp_param, progress};
use super::resolve::{cm_tag, SpaceState};
use super::show::{compile_set_in, Fixture, Show};
use super::colour::{native_xy, xy_to_hs};
use super::resolve::{cm_from_tag, FixState};
use indexmap::IndexMap;
use super::fx::hash01;

pub mod colour_punch;
pub mod fire;
pub mod flicker;
pub mod lightning;
pub mod limits;
pub mod tv;
pub mod colour_wave;
pub mod mix;
pub mod preview;

pub use colour_punch::ColourPunch;
pub use fire::Fire;
pub use flicker::Flicker;
pub use lightning::Lightning;
pub use tv::Tv;
pub use colour_wave::{ColourWave, WaveShape};
pub use mix::{mix, Blend, Colour};

#[derive(Debug, Clone)]
pub enum Generator {
    ColourWave(ColourWave),
    ColourPunch(ColourPunch),
    Fire(Fire),
    Flicker(Flicker),
    Lightning(Lightning),
    Tv(Tv),
    /// Pulse, chase and random: drawn by the wave / chase / random code in `fx`.
    Recipe(Box<BusRecipe>),
}

#[derive(Debug, Clone)]
pub struct EffectDef {
    pub id: String,
    pub name: String,
    pub space: String,
    pub number: Option<f64>,
    pub generator: Generator,
    /// Each fixture's colours, where a saved palette gives them their own.
    pub own: HashMap<String, Vec<Colour>>,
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
    pub clear_bus_on_cue_go: bool,
    pub rate: RateSpec,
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
            let get = |k: &str| c.get(k).and_then(Value::as_f64).filter(|n| limits::colour(k).ok(*n));
            let (Some(hue), Some(sat)) = (get("hue"), get("sat")) else {
                return Err("a colour needs hue 0..360 and sat 0..100".to_string());
            };
            let intensity = match c.get("intensity") {
                None => None,
                Some(_) => Some(get("intensity").ok_or("colour intensity must be 0..100")?),
            };
            Ok(Colour { hue, sat, intensity })
        })
        .collect()
}

/// What SORT may be: the order the spread runs in before ORDER is applied.
pub const SORTS: [&str; 3] = ["pick", "channel", "stage"];

/// Compile one `effects.<id>` entry. Problems go to `errors`, prefixed `Effect <id>:`.
///
/// `sort` puts the targets in channel or stage order (left to right on the plan) instead of the order they are listed.
/// `gaps: false` spreads the effect over only the fixtures it works on; without it a fixture that cannot do the effect
/// keeps its place in the spread. An effect with neither compiles as it always has.
pub fn compile(id: &str, raw: &Value, show: &Show, errors: &mut Vec<String>, warnings: &mut Vec<String>) -> Option<EffectDef> {
    let def = compile_listed(id, raw, show, errors, warnings)?;
    let mut ok = true;
    let sort = raw.get("sort").map_or(Some("pick"), Value::as_str).filter(|s| SORTS.contains(s)).unwrap_or_else(|| {
        errors.push(format!("Effect {id}: sort must be pick, channel or stage"));
        ok = false;
        "pick"
    });
    let gaps = raw.get("gaps").map_or(Some(true), Value::as_bool).unwrap_or_else(|| {
        errors.push(format!("Effect {id}: gaps must be true or false"));
        ok = false;
        true
    });
    if !ok {
        return None;
    }
    if gaps && sort == "pick" {
        return Some(def);
    }
    let mut list = def.listed().to_vec();
    if !gaps {
        list.retain(|f| show.fixtures.get(f).is_some_and(|x| def.drives(x)));
    }
    sort_fixtures(&mut list, sort, show);
    // With none it works on there is nothing to spread: it stays as listed, and puts nothing out.
    if list.is_empty() || list == def.listed() {
        return Some(def);
    }
    let mut raw = raw.clone();
    raw["targets"] = serde_json::json!(list);
    compile_listed(id, &raw, show, errors, &mut vec![])
}

fn sort_fixtures(list: &mut [String], sort: &str, show: &Show) {
    if sort == "pick" {
        return;
    }
    // The channel number the panel shows: the id, or the address of a fixture with a name. What is not on the plan
    // comes after what is.
    let key = |f: &String| {
        let fixture = show.fixtures.get(f);
        let x = if sort == "stage" { fixture.and_then(|x| x.map).map_or(f64::INFINITY, |m| m.0) } else { 0.0 };
        (x, f.parse::<f64>().ok().or(fixture.map(|x| x.address as f64)).unwrap_or(f64::INFINITY), f.clone())
    };
    list.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
}

fn compile_listed(id: &str, raw: &Value, show: &Show, errors: &mut Vec<String>, warnings: &mut Vec<String>) -> Option<EffectDef> {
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
    let (settings, sources) = match palette_colours(settings, show) {
        Ok(x) => x,
        Err(m) => {
            bad(m);
            return None;
        }
    };
    let settings = &settings;
    let generator = match raw.get("generator").and_then(Value::as_str).unwrap_or("") {
        "colour_wave" => ColourWave::from_settings(settings).map(Generator::ColourWave),
        "colour_punch" => ColourPunch::from_settings(settings).map(Generator::ColourPunch),
        "fire" => Fire::from_settings(settings).map(Generator::Fire),
        "flicker" => Flicker::from_settings(settings).map(Generator::Flicker),
        // Its flashes are timed in seconds, so it takes the cycle length once the speed is known.
        "lightning" => Lightning::from_settings(settings, 6.0).map(Generator::Lightning),
        "tv" => Tv::from_settings(settings).map(Generator::Tv),
        other => Err(format!("unknown generator \"{other}\"")),
    };
    let mut generator = match generator {
        Ok(g) => g,
        Err(m) => {
            bad(m);
            return None;
        }
    };
    let punch = matches!(generator, Generator::ColourPunch(_));

    let mut num = |k: &str, dflt: f64| match raw.get(k) {
        None => dflt,
        Some(v) => v.as_f64().filter(|n| limits::common(k).ok(*n)).unwrap_or_else(|| {
            let l = limits::common(k);
            bad(format!("{k} must be a number from {} to {}", l.min, l.max.unwrap_or(f64::INFINITY)));
            dflt
        }),
    };
    let spread = num("spread", if punch { 0.0 } else { 100.0 });
    let inn = num("in", 0.0);
    let out = num("out", if punch { 0.5 } else { 0.0 });
    let level = num("level", 1.0);
    let duration = raw.get("duration").map(|_| num("duration", 1.0));
    let priority = num("priority", if punch { 100.0 } else { 0.0 }) as i64;
    let seed = num("seed", 1.0) as i32;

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

    // A punch's speed is its own times and a TV's its scene length; the rest take rate, bpm or period.
    let own = match &generator {
        Generator::ColourPunch(p) => Some(p.period()),
        Generator::Tv(tv) => Some(tv.scene),
        _ => None,
    };
    let dflt = match &generator {
        Generator::Fire(_) => 1.0,
        Generator::Flicker(_) => 0.15,
        _ => 6.0,
    };
    let rate = if let Some(period) = own {
        RateSpec { hz: None, bpm: None, period: Some(period) }
    } else {
        let given: Vec<&str> = ["rate", "bpm", "period"].into_iter().filter(|k| raw.get(*k).is_some()).collect();
        if given.len() > 1 {
            bad("give one of rate, bpm or period".into());
        }
        let mut r = RateSpec { hz: None, bpm: None, period: Some(dflt) };
        if let Some(k) = given.first() {
            match raw.get(*k).and_then(Value::as_f64).filter(|n| limits::common(k).ok(*n)) {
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
    if let Generator::Lightning(l) = &mut generator {
        l.period = rate.period.or_else(|| rate.hz.map(|h| 1.0 / h)).or_else(|| rate.bpm.map(|b| 60.0 / b)).unwrap_or(dflt);
    }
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
        own: if sources.iter().any(|c| matches!(c, Source::Palette(..))) {
            fixtures.iter().map(|f| (f.clone(), sources.iter().map(|c| c.on(show, f)).collect())).collect()
        } else {
            HashMap::new()
        },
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
        clear_bus_on_cue_go: flag("clearBusOnCueGo"),
        rate,
    })
}

impl EffectDef {
    /// What the generator puts on the fixture at `pos` (0..1 along the spread): a colour and, if it drives level,
    /// an intensity. None leaves the fixture as it is. The output and the graph both come from here.
    pub fn sample(&self, fixture: &str, cycles: f64, pos: f64, was: Colour, under_intensity: f64) -> Option<(Colour, Option<f64>)> {
        let lag = pos * self.spread / 100.0;
        match &self.generator {
            Generator::ColourWave(w) => {
                let c = w.at_of(self.own.get(fixture).unwrap_or(&w.colours), if w.reverse { -cycles - lag } else { cycles - lag });
                Some((c, c.intensity))
            }
            Generator::ColourPunch(p) => {
                let (c, env) = p.at_of(self.own.get(fixture).unwrap_or(&p.colours), cycles - lag)?;
                let level = c.intensity.unwrap_or(100.0);
                Some((mix(was, Colour { intensity: None, ..c }, env, Blend::Straight), Some(under_intensity + (level - under_intensity) * env)))
            }
            // Drawn by `apply_bus`.
            Generator::Recipe(_) => None,
            // Intensity textures: see `texture`.
            Generator::Fire(_) | Generator::Flicker(_) | Generator::Lightning(_) | Generator::Tv(_) => None,
        }
    }

    /// Write this effect over `state` at `cycles`. `k` is its strength, 0..1: fade, level and FXGM together.
    pub fn apply(&self, show: &Show, state: &mut SpaceState, cycles: f64, k: f64) {
        if k <= 0.0 {
            return;
        }
        if self.is_texture() {
            return self.apply_texture(show, state, cycles, k);
        }
        for f in &self.fixtures {
            let Some(fixture) = show.fixtures.get(f) else { continue };
            // Colour generators leave fixtures that cannot do colour alone.
            if !fixture.params.contains("hue") {
                continue;
            }
            let under = |p: &str| state.get(f).and_then(|s| s.get(p)).copied().unwrap_or(0.0);
            // What is there, in hue and saturation, so a warm white is faded from and back to as itself.
            let was = state.get(f).map_or(Colour { hue: 0.0, sat: 0.0, intensity: None }, as_hs);
            let pos = self.pos.get(f).copied().unwrap_or(0.0);
            let Some((colour, intensity)) = self.sample(f, cycles, pos, was, under("intensity")) else { continue };
            let st = state.entry(f.clone()).or_default();
            let mut put = |p: &str, v: f64| {
                if !fixture.params.contains(p) {
                    return;
                }
                let u = match p {
                    "hue" => was.hue,
                    "sat" => was.sat,
                    _ => st.get(p).copied().unwrap_or(0.0),
                };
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
        clear_bus_on_cue_go: r.clear_bus_on_cue_go,
        rate: x.rate.clone(),
        own: HashMap::new(),
        generator: Generator::Recipe(Box::new(r.clone())),
    }
}

impl EffectDef {
    /// Every fixture it is put on, in the order the spread is worked out from.
    pub fn listed(&self) -> &[String] {
        match &self.generator {
            Generator::Recipe(r) => &r.fx.fixtures,
            _ => &self.fixtures,
        }
    }

    /// Whether it does anything on this fixture: a colour effect does nothing on a white one.
    pub fn drives(&self, f: &Fixture) -> bool {
        match &self.generator {
            Generator::Recipe(r) => match &r.fx.param {
                Some(p) => f.params.contains(p),
                None => r.fx.params.get(&f.id).is_some_and(|own| own.iter().any(|p| f.params.contains(p))),
            },
            _ if self.is_texture() => f.params.contains("intensity"),
            _ => f.params.contains("hue"),
        }
    }

    /// Fire, flicker, lightning and TV: they shape intensity and leave the fixture's colour unless asked.
    pub fn is_texture(&self) -> bool {
        matches!(self.generator, Generator::Fire(_) | Generator::Flicker(_) | Generator::Lightning(_) | Generator::Tv(_))
    }

    /// Intensity over `under`, and a colour if the texture has one, for the fixture at `index` in the effect.
    pub fn texture(&self, index: i32, cycles: f64, under: f64) -> Option<(f64, Option<Colour>)> {
        let ((factor, colour), peak) = match &self.generator {
            Generator::Fire(g) => (g.at(self.seed, index, cycles), None),
            Generator::Flicker(g) => (g.at(self.seed, index, cycles), None),
            Generator::Tv(g) => (g.at(self.seed, index, cycles), None),
            Generator::Lightning(g) => (g.at(self.seed, index, cycles), Some(g.peak)),
            _ => return None,
        };
        // Lightning lifts toward its peak, so it shows over a dark look; the others dim what is there.
        let intensity = peak.map_or(under * factor, |peak| under + (peak - under) * factor);
        Some((intensity, colour))
    }

    fn apply_texture(&self, show: &Show, state: &mut SpaceState, cycles: f64, k: f64) {
        for (index, f) in self.fixtures.iter().enumerate() {
            let Some(fixture) = show.fixtures.get(f) else { continue };
            if !fixture.params.contains("intensity") {
                continue;
            }
            let under = state.get(f).and_then(|s| s.get("intensity")).copied().unwrap_or(0.0);
            let Some((intensity, colour)) = self.texture(index as i32, cycles, under) else { return };
            let st = state.entry(f.clone()).or_default();
            let mut put = |p: &str, v: f64| {
                if !fixture.params.contains(p) {
                    return;
                }
                let u = st.get(p).copied().unwrap_or(0.0);
                let v = if self.htp && p == "intensity" { v.max(u) } else { v };
                st.insert(p.into(), if k >= 1.0 { v } else { lerp_param(p, u, v, k) });
            };
            put("intensity", intensity);
            if let Some(c) = colour {
                put("hue", c.hue);
                put("sat", c.sat);
                if fixture.params.contains("hue") {
                    st.insert("_cm".into(), cm_tag("hs"));
                }
            }
        }
    }

    pub fn kind(&self) -> &str {
        match &self.generator {
            Generator::ColourWave(_) => "colour_wave",
            Generator::ColourPunch(_) => "colour_punch",
            Generator::Fire(_) => "fire",
            Generator::Flicker(_) => "flicker",
            Generator::Lightning(_) => "lightning",
            Generator::Tv(_) => "tv",
            Generator::Recipe(r) => &r.kind,
        }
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
    if let Some((at, secs, from)) = inst.let_go {
        return from * (1.0 - progress(now, at, secs, 0.0));
    }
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
    if let Some((at, secs, _)) = inst.let_go {
        return progress(now, at, secs, 0.0) >= 1.0;
    }
    match release_at(def, inst) {
        Some(r) if now >= r => (inst.rel.is_none() && finish_at(def, inst).is_some()) || progress(now, r, def.out, 0.0) >= 1.0,
        _ => false,
    }
}

/// Longest effect, as JSON text, that can be saved or drawn.
pub const MAX_EFFECT_JSON: usize = 200_000;

/// Show-file edit `{ op: "effect", id, effect | null }`: the new document and what to tell the operator.
pub fn effect_edit(doc: &Value, cmd: &Value) -> Result<(Value, String), String> {
    let id = cmd.get("id").and_then(Value::as_str).filter(|s| !s.is_empty() && !s.starts_with('_')).ok_or("EFFECT NEEDS AN ID")?;
    let effect = cmd.get("effect").ok_or("EFFECT NEEDS A DEFINITION, OR NULL TO DELETE")?;
    if effect.to_string().len() > MAX_EFFECT_JSON {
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
    def.number = raw.get("number").and_then(Value::as_f64);
    Some(def)
}

/// A generator's setting within its limits, or `dflt` when it is left out.
pub(crate) fn num(s: &Value, generator: &str, key: &str, dflt: f64) -> Result<f64, String> {
    let l = limits::setting(generator, key);
    match s.get(key) {
        None => Ok(dflt),
        Some(v) => v.as_f64().filter(|n| l.ok(*n)).ok_or_else(|| format!("{key} must be a number from {} to {}", l.min, l.max.unwrap_or(f64::INFINITY))),
    }
}

/// Repeatable 0..1 for a fixture, cycle and layer.
pub(crate) fn hash(seed: i32, index: i32, cycle: i32, layer: i32) -> f64 {
    hash01(&[seed, index, cycle, layer])
}

/// `hash` eased from one cycle's value to the next, so nothing steps at frame rate.
pub(crate) fn noise(seed: i32, index: i32, layer: i32, cf: f64) -> f64 {
    let n = cf.floor();
    let t = cf - n;
    let (a, b) = (hash(seed, index, n as i32, layer), hash(seed, index, n as i32 + 1, layer));
    a + (b - a) * t * t * (3.0 - 2.0 * t)
}

/// The colour a fixture's state shows, as hue and saturation.
fn as_hs(state: &FixState) -> Colour {
    let cm = state.get("_cm").and_then(|t| cm_from_tag(*t));
    let get = |p: &str| state.get(p).copied().unwrap_or(0.0);
    if cm.is_none() || cm == Some("hs") {
        return Colour { hue: get("hue"), sat: get("sat"), intensity: None };
    }
    let values = state.iter().filter(|(p, _)| p.as_str() != "_cm").map(|(p, v)| (p.to_string(), *v)).collect();
    native_xy(cm, &values).map_or(Colour { hue: 0.0, sat: 0.0, intensity: None }, |[x, y]| {
        let hs = xy_to_hs(x, y);
        Colour { hue: hs.hue, sat: hs.sat, intensity: None }
    })
}

/// Where one of an effect's colours comes from.
enum Source {
    Own(Value),
    /// A saved palette, and a level that overrides the palette's own.
    Palette(String, Option<f64>),
}

/// The colour a palette holds for one fixture's values, whether saved as hue/sat, xy or white temperature.
fn palette_colour(values: &IndexMap<String, f64>) -> Option<Colour> {
    let intensity = values.get("intensity").copied();
    if let (Some(&hue), Some(&sat)) = (values.get("hue"), values.get("sat")) {
        return Some(Colour { hue, sat, intensity });
    }
    let cm = values.contains_key("x").then_some("xy");
    let values = values.iter().map(|(p, v)| (p.clone(), *v)).collect();
    let [x, y] = native_xy(cm, &values)?;
    let hs = xy_to_hs(x, y);
    Some(Colour { hue: hs.hue, sat: hs.sat, intensity })
}

impl Source {
    /// This colour as `fixture` shows it. A fixture the palette leaves out takes its first colour.
    fn on(&self, show: &Show, fixture: &str) -> Colour {
        let mut c = match self {
            Source::Own(v) => colours(&serde_json::json!({ "colours": [v] }), 1).map_or(Colour { hue: 0.0, sat: 0.0, intensity: None }, |c| c[0]),
            Source::Palette(id, level) => {
                let preset = &show.presets[id.as_str()];
                let mine = preset.values.get(fixture).and_then(palette_colour).or_else(|| preset.values.values().find_map(palette_colour));
                let mut c = mine.unwrap_or(Colour { hue: 0.0, sat: 0.0, intensity: None });
                c.intensity = level.or(c.intensity);
                c
            }
        };
        c.intensity.get_or_insert(100.0);
        c
    }
}

/// `settings` with palette colours written out as their first colour, and where each colour came from.
fn palette_colours(settings: &Value, show: &Show) -> Result<(Value, Vec<Source>), String> {
    let mut out = settings.clone();
    let mut sources = vec![];
    for c in out.get_mut("colours").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(id) = c.get("preset").and_then(Value::as_str).map(str::to_string) else {
            sources.push(Source::Own(c.clone()));
            continue;
        };
        let preset = show.presets.get(&id).ok_or_else(|| format!("no palette \"{id}\""))?;
        if !preset.values.values().any(|v| palette_colour(v).is_some()) {
            return Err(format!("palette \"{id}\" has no colour"));
        }
        let source = Source::Palette(id, c.get("intensity").and_then(Value::as_f64).filter(|n| (0.0..=100.0).contains(n)));
        let first = source.on(show, "");
        *c = serde_json::json!({ "hue": first.hue, "sat": first.sat, "intensity": first.intensity });
        sources.push(source);
    }
    Ok((out, sources))
}

