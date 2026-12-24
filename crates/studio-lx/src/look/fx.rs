//! FX waves / chases / random (port of `src/look/fx.js`).
//!
//! Clock-anchored phase; deterministic hash noise. Prefer faithfulness to Node numbers.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::Value;

use super::params::{clamp, cm_of, lerp_param, progress, range_of, PARAMS};
use super::resolve::{cm_tag, entry_value, SpaceState};
use super::show::{Entry, Show};

pub const FX_TYPES: &[&str] = &["wave", "chase", "random"];
pub const SHAPES: &[&str] = &["sine", "triangle", "square", "ramp", "saw"];
pub const ORDERS: &[&str] = &["forward", "reverse", "out", "in", "random"];
pub const DIRECTIONS: &[&str] = &["forward", "reverse", "bounce", "random"];

#[derive(Debug, Clone)]
pub struct RateSpec {
    pub hz: Option<f64>,
    pub bpm: Option<f64>,
    pub period: Option<f64>,
}

impl RateSpec {
    pub fn hz(hz: f64) -> Self {
        Self {
            hz: Some(hz),
            bpm: None,
            period: None,
        }
    }
    pub fn from_json(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        if let Some(n) = o.get("hz").and_then(|x| x.as_f64()) {
            return Some(Self {
                hz: Some(n),
                bpm: None,
                period: None,
            });
        }
        if let Some(n) = o.get("bpm").and_then(|x| x.as_f64()) {
            return Some(Self {
                hz: None,
                bpm: Some(n),
                period: None,
            });
        }
        if let Some(n) = o.get("period").and_then(|x| x.as_f64()) {
            return Some(Self {
                hz: None,
                bpm: None,
                period: Some(n),
            });
        }
        // bare number treated as hz in some edit paths — not used at compile
        None
    }
}

#[derive(Debug, Clone)]
pub struct ChaseStep {
    pub entries: Vec<Entry>,
    pub weight: f64,
    pub fade: Option<f64>, // 0..1 fraction of step
}

#[derive(Debug, Clone)]
pub struct FxDef {
    pub id: String,
    pub name: String,
    pub space: String,
    pub type_: String, // wave | chase | random
    pub priority: i64,
    pub inn: f64,
    pub out: f64,
    pub duration: Option<f64>,
    pub stop_on_take: bool,
    /// Stays up through a look change.
    pub survive: bool,
    pub exclusive: Option<String>,
    pub spread: f64,
    pub order: String,
    pub seed: i32,
    pub fixtures: Vec<String>,
    pub pos: HashMap<String, f64>,
    pub index: HashMap<String, usize>,
    pub rate: RateSpec,
    // wave / random
    pub param: Option<String>,
    pub shape: Option<String>,
    pub mode: Option<String>, // abs | rel
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub sat_low: Option<f64>,
    pub sat_high: Option<f64>,
    pub size: Option<f64>,
    pub smooth: Option<f64>, // 0..1
    // chase
    pub fade: Option<f64>, // 0..1
    pub direction: Option<String>,
    pub steps: Vec<ChaseStep>,
    pub params: HashMap<String, HashSet<String>>, // fixture → params
    pub seq: Vec<usize>,
    pub cycle_weight: f64,
    pub number: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct FxAnchor {
    pub at: f64,
    pub cycles: f64,
    pub hz: f64,
}

#[derive(Debug, Clone)]
pub struct FxInst {
    pub fx: String,
    pub at: f64,
    pub p0: f64,
    pub rel: Option<f64>,
    /// Fade-out seconds when a look change released it; None = the FX's own `out`.
    pub out: Option<f64>,
    pub anchor: FxAnchor,
    pub rate: Option<RateSpec>,
}

// ---- deterministic noise (Math.imul parity) ----

#[inline]
fn imul(a: i32, b: i32) -> i32 {
    a.wrapping_mul(b)
}

pub fn hash32(xs: &[i32]) -> u32 {
    let mut h: i32 = 0x9e3779b9u32 as i32;
    for &x in xs {
        h = imul(h ^ x, 0x85ebca6bu32 as i32);
        h ^= ((h as u32) >> 13) as i32;
        h = imul(h, 0xc2b2ae35u32 as i32);
        h ^= ((h as u32) >> 16) as i32;
    }
    h as u32
}

pub fn hash01(xs: &[i32]) -> f64 {
    hash32(xs) as f64 / 4294967296.0
}

/// 0 up to, never at, 1: just under a whole number the subtraction rounds to 1.0, which would index past the last step.
fn frac(x: f64) -> f64 {
    (x - x.floor()).min(1.0 - f64::EPSILON / 2.0)
}

/// Shape 0..1 over one cycle, starting low.
pub fn shape_at(shape: &str, ph: f64) -> f64 {
    match shape {
        "square" => {
            if ph < 0.5 {
                1.0
            } else {
                0.0
            }
        }
        "ramp" => ph,
        "saw" => 1.0 - ph,
        "triangle" => {
            if ph < 0.5 {
                ph * 2.0
            } else {
                2.0 - ph * 2.0
            }
        }
        _ => (1.0 - (2.0 * std::f64::consts::PI * ph).cos()) / 2.0,
    }
}

/// Where each fixture sits along the spread, 0..1.
pub fn positions(list: &[String], order: &str, seed: i32) -> HashMap<String, f64> {
    let n = list.len();
    let mut out = HashMap::new();
    if n == 0 {
        return out;
    }
    if order == "random" {
        let mut idx: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = (hash32(&[seed, 0, i as i32]) as usize) % (i + 1);
            idx.swap(i, j);
        }
        for (rank, &from) in idx.iter().enumerate() {
            out.insert(list[from].clone(), rank as f64 / n as f64);
        }
        return out;
    }
    if order == "out" || order == "in" {
        let d: Vec<i32> = (0..n)
            .map(|i| ((i as f64 - (n as f64 - 1.0) / 2.0).abs().floor()) as i32)
            .collect();
        let m = d.iter().copied().max().unwrap_or(0);
        for (i, f) in list.iter().enumerate() {
            let v = if order == "out" {
                d[i]
            } else {
                m - d[i]
            };
            out.insert(f.clone(), v as f64 / (m as f64 + 1.0));
        }
    } else {
        for (i, f) in list.iter().enumerate() {
            let idx = if order == "reverse" { n - 1 - i } else { i };
            out.insert(f.clone(), idx as f64 / n as f64);
        }
    }
    out
}

fn sequence(n: usize, direction: &str) -> Vec<usize> {
    let fw: Vec<usize> = (0..n).collect();
    if direction == "reverse" {
        return fw.into_iter().rev().collect();
    }
    if direction == "bounce" && n > 2 {
        let mid: Vec<usize> = fw[1..n - 1].iter().copied().rev().collect();
        let mut out = fw;
        out.extend(mid);
        return out;
    }
    fw
}

fn shuffled(n: usize, seed: i32, pass: i32) -> Vec<usize> {
    let raw = |p: i32| {
        let mut a: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = (hash32(&[seed, p, i as i32]) as usize) % (i + 1);
            a.swap(i, j);
        }
        a
    };
    let mut a = raw(pass);
    if n > 2 && a[0] == raw(pass - 1)[n - 1] {
        a.swap(0, 1);
    }
    a
}

pub fn rate_hz(x: &FxDef, rate: Option<&RateSpec>) -> f64 {
    let rate = rate.unwrap_or(&x.rate);
    if let Some(hz) = rate.hz {
        return hz;
    }
    if let Some(period) = rate.period {
        return 1.0 / period;
    }
    if let Some(bpm) = rate.bpm {
        let div = if x.type_ == "chase" {
            x.cycle_weight
        } else {
            1.0
        };
        return bpm / 60.0 / div;
    }
    1.0
}

pub fn fx_cycles(inst: &FxInst, now: f64) -> f64 {
    inst.anchor.cycles + inst.anchor.hz * (now - inst.anchor.at) / 1000.0
}

pub fn reanchor(inst: &FxInst, now: f64, hz: f64) -> FxAnchor {
    FxAnchor {
        at: now,
        cycles: fx_cycles(inst, now),
        hz,
    }
}

pub fn fx_release_at(x: &FxDef, inst: &FxInst) -> Option<f64> {
    if let Some(r) = inst.rel {
        return Some(r);
    }
    if let Some(dur) = x.duration {
        return Some(inst.at + ((1.0 - inst.p0) * x.inn + dur) * 1000.0);
    }
    None
}

pub fn fx_level(x: &FxDef, inst: &FxInst, now: f64) -> f64 {
    let p0 = inst.p0;
    let pin = |t: f64| p0 + (1.0 - p0) * progress(t, inst.at, (1.0 - p0) * x.inn, 0.0);
    match fx_release_at(x, inst) {
        None => pin(now),
        Some(r) if now < r => pin(now),
        Some(r) => pin(r) * (1.0 - progress(now, r, inst.out.unwrap_or(x.out), 0.0)),
    }
}

pub fn fx_done(x: Option<&FxDef>, inst: &FxInst, now: f64) -> bool {
    let Some(x) = x else {
        return true;
    };
    match fx_release_at(x, inst) {
        Some(r) => now >= r && progress(now, r, inst.out.unwrap_or(x.out), 0.0) >= 1.0,
        None => false,
    }
}

pub fn fx_order<'a>(fx: &IndexMap<String, FxDef>, list: &'a [FxInst]) -> Vec<&'a FxInst> {
    let mut v: Vec<&FxInst> = list.iter().collect();
    v.sort_by(|a, b| {
        let pa = fx.get(&a.fx).map(|x| x.priority).unwrap_or(0);
        let pb = fx.get(&b.fx).map(|x| x.priority).unwrap_or(0);
        pa.cmp(&pb)
            .then(a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal))
    });
    v
}

fn map_shape(x: &FxDef, p: &str, s: f64, under: f64) -> f64 {
    if x.mode.as_deref() == Some("abs") {
        let low = x.low.unwrap_or(0.0);
        let high = x.high.unwrap_or(100.0);
        if p == "hue" {
            return ((low + (high - low) * s) % 360.0 + 360.0) % 360.0;
        }
        return lerp_param(p, low, high, s);
    }
    let size = x.size.unwrap_or(0.0);
    let v = under + size * (2.0 * s - 1.0);
    if p == "hue" {
        return (v % 360.0 + 360.0) % 360.0;
    }
    let (lo, hi) = range_of(p);
    clamp(v, lo, hi)
}

fn step_maps(
    show: &Show,
    x: &FxDef,
) -> Vec<HashMap<String, HashMap<String, f64>>> {
    x.steps
        .iter()
        .map(|s| {
            let mut m: HashMap<String, HashMap<String, f64>> = HashMap::new();
            for e in &s.entries {
                if let Some(v) = entry_value(show, e) {
                    m.entry(e.f.clone()).or_default().insert(e.p.clone(), v);
                }
            }
            m
        })
        .collect()
}

/// Apply running recipe instances to a state map (mutates in place), with definitions looked up in `fx`.
pub fn apply_fx_map(
    show: &Show,
    fx: &IndexMap<String, FxDef>,
    state: &mut SpaceState,
    insts: &[FxInst],
    now: f64,
) {
    for inst in fx_order(fx, insts) {
        let Some(x) = fx.get(&inst.fx) else { continue };
        let k = fx_level(x, inst, now);
        if k <= 0.0 {
            continue;
        }
        let c = fx_cycles(inst, now);
        let sp = x.spread / 100.0;
        let write = |state: &mut SpaceState, f: &str, p: &str, v: f64| {
            let st = state.entry(f.to_string()).or_default();
            let u = st.get(p).copied().unwrap_or(0.0);
            let nv = if k >= 1.0 {
                v
            } else {
                lerp_param(p, u, v, k)
            };
            st.insert(p.to_string(), nv);
            if let Some(cm) = cm_of(p) {
                st.insert("_cm".into(), cm_tag(cm));
            }
        };
        if x.type_ == "chase" {
            let maps = step_maps(show, x);
            let n = x.steps.len();
            for f in &x.fixtures {
                let Some(ps) = x.params.get(f) else { continue };
                let Some(fix) = show.fixtures.get(f) else { continue };
                let cf = c - x.pos.get(f).copied().unwrap_or(0.0) * sp;
                let pass = cf.floor() as i32;
                let (cur, prev, u) = if x.direction.as_deref() == Some("random") {
                    let xx = frac(cf) * n as f64;
                    let j = xx.floor() as usize;
                    let seq = shuffled(n, x.seed, pass);
                    let cur = seq[j];
                    let u = xx - j as f64;
                    let mut prev = if j > 0 {
                        seq[j - 1] as i32
                    } else {
                        shuffled(n, x.seed, pass - 1)[n - 1] as i32
                    };
                    if pass == 0 && j == 0 {
                        prev = -1;
                    }
                    (cur, prev, u)
                } else {
                    let mut xx = frac(cf) * x.cycle_weight;
                    let mut j = 0usize;
                    while j + 1 < x.seq.len() && xx >= x.steps[x.seq[j]].weight {
                        xx -= x.steps[x.seq[j]].weight;
                        j += 1;
                    }
                    let cur = x.seq[j];
                    let u = (xx / x.steps[cur].weight).min(1.0);
                    let mut prev = if j > 0 {
                        x.seq[j - 1] as i32
                    } else {
                        x.seq[x.seq.len() - 1] as i32
                    };
                    if pass == 0 && j == 0 {
                        prev = -1;
                    }
                    (cur, prev, u)
                };
                let fd = x.steps[cur].fade.unwrap_or(x.fade.unwrap_or(0.0));
                let kk = if fd > 0.0 { (u / fd).min(1.0) } else { 1.0 };
                for p in ps {
                    if !fix.params.contains(p) {
                        continue;
                    }
                    let under = state.get(f).and_then(|st| st.get(p)).copied().unwrap_or(0.0);
                    let b = maps[cur]
                        .get(f)
                        .and_then(|m| m.get(p))
                        .copied()
                        .unwrap_or(under);
                    let a = if prev < 0 {
                        under
                    } else {
                        maps[prev as usize]
                            .get(f)
                            .and_then(|m| m.get(p))
                            .copied()
                            .unwrap_or(under)
                    };
                    write(state, f, p, lerp_param(p, a, b, kk));
                }
            }
            continue;
        }
        let Some(p) = &x.param else { continue };
        for f in &x.fixtures {
            let Some(fix_) = show.fixtures.get(f) else { continue };
            if !fix_.params.contains(p) {
                continue;
            }
            let under = state.get(f).and_then(|st| st.get(p)).copied().unwrap_or(0.0);
            let cf = c - x.pos.get(f).copied().unwrap_or(0.0) * sp;
            let s = if x.type_ == "wave" {
                shape_at(x.shape.as_deref().unwrap_or("sine"), frac(cf))
            } else {
                let b = cf.floor() as i32;
                let u = cf - b as f64;
                let i = x.index.get(f).copied().unwrap_or(0) as i32;
                let r1 = hash01(&[x.seed, i, b]);
                let smooth = x.smooth.unwrap_or(0.0);
                if smooth > 0.0 && u < smooth {
                    let r0 = hash01(&[x.seed, i, b - 1]);
                    r0 + (r1 - r0) * (u / smooth)
                } else {
                    r1
                }
            };
            write(state, f, p, map_shape(x, p, s, under));
            if p == "hue" {
                if let (Some(lo), Some(hi)) = (x.sat_low, x.sat_high) {
                    if fix_.params.contains("sat") {
                        write(state, f, "sat", lerp_param("sat", lo, hi, s));
                    }
                }
            }
        }
    }
}

fn is_obj(v: &Value) -> bool {
    v.is_object()
}
fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

fn pct(v: Option<&Value>, where_: &str, errors: &mut Vec<String>) -> f64 {
    match v.and_then(num) {
        Some(n) if (0.0..=100.0).contains(&n) => n / 100.0,
        _ => {
            errors.push(format!("{where_} must be 0..100 %"));
            0.0
        }
    }
}

/// Compile one FX definition. Callbacks mirror Node's show.js helpers.
pub fn compile_fx(
    id: &str,
    raw: &Value,
    show: &Show,
    target_fixtures: &dyn Fn(&str, &str, &mut Vec<String>) -> Option<Vec<String>>,
    compile_set: &dyn Fn(
        &Value,
        &str,
        &str,
        &mut Vec<String>,
        &mut Vec<String>,
    ) -> Vec<Entry>,
    check_value: &dyn Fn(&str, &str, f64, &mut Vec<String>),
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
    bus_recipe: bool,
) -> Option<FxDef> {
    let where_ = format!("FX {id}");
    let fx_def = raw.as_object()?;
    let space = fx_def.get("space").and_then(|v| v.as_str()).unwrap_or("");
    if !show.spaces.contains_key(space) {
        errors.push(format!("{where_}: no space \"{space}\""));
        return None;
    }
    let type_ = fx_def
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("wave")
        .to_string();
    if !FX_TYPES.contains(&type_.as_str()) {
        errors.push(format!("{where_}: type must be wave, chase or random"));
        return None;
    }
    let mut fx = FxDef {
        id: id.into(),
        name: fx_def
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(id)
            .into(),
        space: space.into(),
        type_: type_.clone(),
        priority: 0,
        inn: 0.0,
        out: 0.0,
        duration: None,
        stop_on_take: fx_def.get("stopOnTake").and_then(|v| v.as_bool()).unwrap_or(false),
        survive: fx_def.get("survive").and_then(|v| v.as_bool()).unwrap_or(false),
        exclusive: fx_def
            .get("exclusive")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        spread: fx_def.get("spread").and_then(|v| v.as_f64()).unwrap_or(0.0),
        order: fx_def
            .get("order")
            .and_then(|v| v.as_str())
            .unwrap_or("forward")
            .into(),
        seed: fx_def.get("seed").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
        fixtures: vec![],
        pos: HashMap::new(),
        index: HashMap::new(),
        rate: RateSpec::hz(1.0),
        param: None,
        shape: None,
        mode: None,
        low: None,
        high: None,
        sat_low: None,
        sat_high: None,
        size: None,
        smooth: None,
        fade: None,
        direction: None,
        steps: vec![],
        params: HashMap::new(),
        seq: vec![],
        cycle_weight: 0.0,
        number: None,
    };
    for k in ["in", "out"] {
        if let Some(v) = fx_def.get(k) {
            if let Some(n) = num(v).filter(|&n| n >= 0.0) {
                if k == "in" {
                    fx.inn = n;
                } else {
                    fx.out = n;
                }
            } else {
                errors.push(format!("{where_}: {k} must be seconds"));
            }
        }
    }
    if let Some(v) = fx_def.get("priority") {
        if let Some(n) = v.as_i64() {
            fx.priority = n;
        } else {
            errors.push(format!("{where_}: priority must be a whole number"));
        }
    }
    if let Some(v) = fx_def.get("duration") {
        if let Some(n) = num(v).filter(|&n| n > 0.0) {
            fx.duration = Some(n);
        } else {
            errors.push(format!(
                "{where_}: duration must be seconds above 0 (leave it out to loop)"
            ));
        }
    }
    if let Some(v) = fx_def.get("stopOnTake") {
        if !v.is_boolean() {
            errors.push(format!("{where_}: stopOnTake must be true or false"));
        }
    }
    if let Some(v) = fx_def.get("survive") {
        if !v.is_boolean() {
            errors.push(format!("{where_}: survive must be true or false"));
        }
    }
    if let Some(v) = fx_def.get("exclusive") {
        if !v.is_string() {
            errors.push(format!("{where_}: exclusive must be a name"));
        }
    }
    if !(fx.spread >= 0.0 && fx.spread <= 100.0) {
        errors.push(format!("{where_}: spread must be 0..100"));
    }
    if !ORDERS.contains(&fx.order.as_str()) {
        errors.push(format!("{where_}: order must be forward, reverse, out or in"));
    }
    // seed: Node Number.isInteger — accept i64 from JSON
    if fx_def.get("seed").is_some() && fx_def.get("seed").and_then(|v| v.as_i64()).is_none() {
        errors.push(format!("{where_}: seed must be a whole number"));
    }

    let tlist: Vec<String> = match fx_def.get("targets") {
        None => vec![],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|t| t.as_str().map(|s| s.to_string()))
            .collect(),
        Some(v) => v
            .as_str()
            .map(|s| vec![s.to_string()])
            .unwrap_or_default(),
    };
    for t in &tlist {
        let Some(fs) = target_fixtures(t, &where_, errors) else {
            continue;
        };
        let wrong: Vec<_> = fs
            .iter()
            .filter(|f| show.fixtures.get(*f).map(|fix_| fix_.space.as_str()) != Some(space))
            .cloned()
            .collect();
        if !wrong.is_empty() {
            errors.push(format!(
                "{where_}: {t} includes {}, not in space {space}",
                wrong.join(", ")
            ));
        }
        for f in fs {
            if show.fixtures.get(&f).map(|fix_| fix_.space.as_str()) == Some(space)
                && !fx.fixtures.contains(&f)
            {
                fx.fixtures.push(f);
            }
        }
    }

    let given: Vec<&str> = ["rate", "bpm", "period"]
        .into_iter()
        .filter(|k| fx_def.get(*k).is_some())
        .collect();
    if given.len() > 1 {
        errors.push(format!("{where_}: give one of rate, bpm or period"));
    }
    if let Some(rk) = given.first() {
        let n = fx_def.get(*rk).and_then(num);
        if n.filter(|&x| x > 0.0).is_none() {
            errors.push(format!("{where_}: {rk} must be above 0"));
        } else if let Some(n) = n {
            fx.rate = match *rk {
                "rate" => RateSpec {
                    hz: Some(n),
                    bpm: None,
                    period: None,
                },
                "bpm" => RateSpec {
                    hz: None,
                    bpm: Some(n),
                    period: None,
                },
                _ => RateSpec {
                    hz: None,
                    bpm: None,
                    period: Some(n),
                },
            };
        }
    }

    if type_ == "chase" {
        let Some(steps) = fx_def.get("steps").and_then(|v| v.as_array()) else {
            errors.push(format!("{where_}: a chase needs steps"));
            return None;
        };
        if steps.is_empty() {
            errors.push(format!("{where_}: a chase needs steps"));
            return None;
        }
        fx.fade = Some(pct(fx_def.get("fade").or(Some(&Value::from(0))), &format!("{where_}: fade"), errors));
        fx.direction = Some(
            fx_def.get("direction")
                .and_then(|v| v.as_str())
                .unwrap_or("forward")
                .into(),
        );
        if !DIRECTIONS.contains(&fx.direction.as_deref().unwrap_or("")) {
            errors.push(format!(
                "{where_}: direction must be forward, reverse, bounce or random"
            ));
        }
        for (i, st) in steps.iter().enumerate() {
            let w = format!("{where_} step {}", i + 1);
            if !is_obj(st) {
                errors.push(format!("{w}: expected an object"));
                continue;
            }
            let so = st.as_object().unwrap();
            let weight = so.get("weight").and_then(num).unwrap_or(1.0);
            if !(weight > 0.0) {
                errors.push(format!("{w}: weight must be above 0"));
            }
            let under = so.get("under");
            if under.is_some() && under != Some(&Value::Bool(true)) {
                errors.push(format!("{w}: under must be true"));
            }
            if under == Some(&Value::Bool(true)) {
                if so.get("set").is_some()
                    || so.keys().any(|k| !matches!(k.as_str(), "weight" | "fade" | "under"))
                {
                    // Node: if set != null || Object.keys(vals).length — vals exclude weight/fade/under/set
                    let vals_keys: Vec<_> = so
                        .keys()
                        .filter(|k| !matches!(k.as_str(), "weight" | "fade" | "under" | "set"))
                        .collect();
                    if so.get("set").is_some() || !vals_keys.is_empty() {
                        errors.push(format!("{w}: an \"under\" step holds no values"));
                    }
                }
                fx.steps.push(ChaseStep {
                    entries: vec![],
                    weight: if weight > 0.0 { weight } else { 1.0 },
                    fade: so.get("fade").map(|v| pct(Some(v), &format!("{w}: fade"), errors)),
                });
                continue;
            }
            let mut vals: MapLite = MapLite::new();
            for (k, v) in so {
                if matches!(k.as_str(), "weight" | "fade" | "set" | "under") {
                    continue;
                }
                vals.insert(k.clone(), v.clone());
            }
            let set = so.get("set");
            let (block, mut entries) = if let Some(set) = set {
                if !vals.is_empty() {
                    errors.push(format!("{w}: use either set or values for the targets, not both"));
                }
                (set.clone(), vec![])
            } else {
                if vals.is_empty() {
                    errors.push(format!("{w}: nothing in it"));
                    continue;
                }
                if tlist.is_empty() {
                    if bus_recipe {
                        // an effects-bus recipe takes its targets when it runs
                        fx.steps.push(ChaseStep {
                            entries: vec![],
                            weight: if weight > 0.0 { weight } else { 1.0 },
                            fade: so.get("fade").map(|v| pct(Some(v), &format!("{w}: fade"), errors)),
                        });
                        continue;
                    }
                    errors.push(format!("{w}: values need targets on the FX (or use \"set\")"));
                    continue;
                }
                // { preset, ...values }: palette for every target, then values on top
                let mut entries = vec![];
                let block = if vals.get("preset").is_some() && vals.len() > 1 {
                    let mut preset_only = serde_json::Map::new();
                    let mut rest = serde_json::Map::new();
                    for (k, v) in &vals {
                        if k == "preset" {
                            preset_only.insert(k.clone(), v.clone());
                        } else {
                            rest.insert(k.clone(), v.clone());
                        }
                    }
                    let mut block_preset = serde_json::Map::new();
                    for t in &tlist {
                        block_preset.insert(t.clone(), Value::Object(preset_only.clone()));
                    }
                    entries = compile_set(
                        &Value::Object(block_preset),
                        space,
                        &w,
                        errors,
                        warnings,
                    );
                    let mut block_rest = serde_json::Map::new();
                    for t in &tlist {
                        block_rest.insert(t.clone(), Value::Object(rest.clone()));
                    }
                    Value::Object(block_rest)
                } else {
                    let mut block = serde_json::Map::new();
                    for t in &tlist {
                        block.insert(t.clone(), Value::Object(vals.clone()));
                    }
                    Value::Object(block)
                };
                (block, entries)
            };
            let more = compile_set(&block, space, &w, errors, warnings);
            entries.extend(more);
            for e in &entries {
                if !fx.fixtures.contains(&e.f) {
                    fx.fixtures.push(e.f.clone());
                }
            }
            fx.steps.push(ChaseStep {
                entries,
                weight: if weight > 0.0 { weight } else { 1.0 },
                fade: so.get("fade").map(|v| pct(Some(v), &format!("{w}: fade"), errors)),
            });
        }
        if fx.steps.is_empty() {
            return None;
        }
        for s in &fx.steps {
            for e in &s.entries {
                fx.params
                    .entry(e.f.clone())
                    .or_default()
                    .insert(e.p.clone());
            }
        }
        let dir = fx.direction.clone().unwrap_or_else(|| "forward".into());
        fx.seq = sequence(fx.steps.len(), &dir);
        fx.cycle_weight = if dir == "random" {
            fx.steps.len() as f64
        } else {
            fx.seq.iter().map(|&i| fx.steps[i].weight).sum()
        };
    } else {
        if tlist.is_empty() && !bus_recipe {
            errors.push(format!("{where_}: needs targets"));
        }
        let p = fx_def
            .get("param")
            .and_then(|v| v.as_str())
            .unwrap_or("intensity")
            .to_string();
        let ok_name = PARAMS.contains(&p.as_str())
            || (p.starts_with(|c: char| c.is_ascii_lowercase())
                && p.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
        if !ok_name {
            errors.push(format!("{where_}: \"{p}\" is not a parameter name"));
        }
        fx.param = Some(p.clone());
        if !fx.fixtures.is_empty()
            && !fx
                .fixtures
                .iter()
                .any(|f| show.fixtures.get(f).is_some_and(|fix_| fix_.params.contains(&p)))
        {
            warnings.push(format!("{where_}: no target has a {p} parameter"));
        }
        if type_ == "wave" {
            fx.shape = Some(
                fx_def.get("shape")
                    .and_then(|v| v.as_str())
                    .unwrap_or("sine")
                    .into(),
            );
            if !SHAPES.contains(&fx.shape.as_deref().unwrap_or("")) {
                errors.push(format!(
                    "{where_}: shape must be {}",
                    SHAPES.join(", ")
                ));
            }
        } else {
            fx.smooth = Some(pct(
                fx_def.get("smooth").or(Some(&Value::from(0))),
                &format!("{where_}: smooth"),
                errors,
            ));
        }
        let (lo, hi) = range_of(&p);
        if fx_def.get("size").is_some() {
            if fx_def.get("low").is_some() || fx_def.get("high").is_some() {
                errors.push(format!(
                    "{where_}: give size (around the value under it) or low and high, not both"
                ));
            }
            match fx_def.get("size").and_then(num) {
                Some(n) if n >= 0.0 => {
                    fx.mode = Some("rel".into());
                    fx.size = Some(n);
                }
                _ => errors.push(format!("{where_}: size must be 0 or more")),
            }
        } else {
            fx.mode = Some("abs".into());
            fx.low = Some(fx_def.get("low").and_then(num).unwrap_or(lo));
            fx.high = Some(fx_def.get("high").and_then(num).unwrap_or(hi));
            for (k, val) in [("low", fx.low), ("high", fx.high)] {
                if val.is_none() {
                    errors.push(format!("{where_}: {k} must be a number"));
                } else if let Some(n) = val {
                    check_value(&format!("{where_} {k}"), &p, n, errors);
                }
            }
            if p == "hue" {
                let s_lo = fx_def.get("satLow").and_then(num);
                let s_hi = fx_def.get("satHigh").and_then(num);
                if s_lo.is_some() || s_hi.is_some() {
                    if s_lo.is_none() || s_hi.is_none() {
                        errors.push(format!("{where_}: satLow and satHigh must both be set"));
                    } else {
                        for (k, n) in [("satLow", s_lo.unwrap()), ("satHigh", s_hi.unwrap())] {
                            check_value(&format!("{where_} {k}"), "sat", n, errors);
                        }
                        fx.sat_low = s_lo;
                        fx.sat_high = s_hi;
                    }
                }
            }
        }
    }
    if fx.fixtures.is_empty() {
        warnings.push(format!("{where_}: touches no fixtures"));
    }
    fx.pos = positions(&fx.fixtures, &fx.order, fx.seed);
    fx.index = fx
        .fixtures
        .iter()
        .enumerate()
        .map(|(i, f)| (f.clone(), i))
        .collect();
    Some(fx)
}

type MapLite = serde_json::Map<String, Value>;
