//! Resolver: home → base → overlays → FX → bus → manual/programmer → GM → safe
//! (port of `src/look/resolve.js`).

use std::collections::HashMap;

use super::bus::{apply_bus, fxgm_level, BusInst};
use super::colour::native_xy;
use super::params::{
    class_of, class_time, cm_of, delay_of, is_strobe, lerp_param, progress, ParamClass,
};
use super::profile::slot_home;
use super::show::{Entry, EntryVal, Show, Space};

pub type FixState = HashMap<String, f64>;
pub type SpaceState = HashMap<String, FixState>;

#[derive(Debug, Clone, Default)]
pub struct BaseRec {
    pub look: Option<String>,
    pub at: f64,
    pub from: Option<SpaceState>,
    pub fade: Option<f64>,
    pub via: String,
}

#[derive(Debug, Clone)]
pub struct OverlayInst {
    pub overlay: String,
    pub at: f64,
    pub p0: f64,
    pub rel: Option<f64>,
    /// Fade-out seconds when a look change released it (the look's fade); None = the overlay's own `out`.
    pub out: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct LayerEntry {
    pub f: String,
    pub p: String,
    pub v: EntryVal,
    pub at: Option<f64>,
    pub from: Option<f64>,
    pub t: Option<TimeSpec>,
    /// A timed take-out: fades from `from` to what is underneath, then goes.
    pub out: bool,
}

/// A fade time: seconds, or `{ up, down }` (either may be missing).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimeSpec {
    Sec(f64),
    UpDown(Option<f64>, Option<f64>),
}

impl TimeSpec {
    /// Seconds for a move from `from` to `to` (up when `to` is above).
    pub fn secs(&self, from: f64, to: f64) -> f64 {
        match *self {
            TimeSpec::Sec(t) => t,
            TimeSpec::UpDown(up, down) => (if to > from { up.or(down) } else { down.or(up) }).unwrap_or(0.0),
        }
    }
    /// The longest of the two (when a take-out is done).
    pub fn longest(&self) -> f64 {
        match *self {
            TimeSpec::Sec(t) => t,
            TimeSpec::UpDown(up, down) => up.unwrap_or(0.0).max(down.unwrap_or(0.0)),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GmRec {
    pub level: f64,
    pub from: f64,
    pub at: f64,
    pub time: f64,
}

#[derive(Debug, Clone, Default)]
pub struct SpaceRuntime {
    pub base: Option<BaseRec>,
    pub prev: Option<Option<String>>,
    pub overlays: Vec<OverlayInst>,
    pub bus: Vec<BusInst>,
    pub bus_seq: u64,
    /// The recording playing here, if any.
    pub play: Option<super::recordings::PlayInst>,
    pub fxgm: Option<GmRec>,
    pub manual: Vec<LayerEntry>,
    pub programmer: Vec<LayerEntry>,
    /// A programmer that came back with the saved state, waiting off stage.
    pub parked: Vec<LayerEntry>,
    pub on_air: bool,
    pub gm: Option<GmRec>,
    pub blackout: bool,
    pub safe: bool,
    /// Talent: position id to the person on it, and the people recently on each position (newest first).
    pub talent_assign: indexmap::IndexMap<String, String>,
    pub talent_recent: indexmap::IndexMap<String, Vec<String>>,
    /// When each position got its person (ms), for TALENT TIMEOUT.
    pub talent_at: indexmap::IndexMap<String, f64>,
    /// When automation last took a look here (ms).
    pub auto_take_at: Option<f64>,
    /// Surface hits that follow an automation take: (is FX, id, start ms). Automation look changes leave them up.
    pub kept: Vec<(bool, String, u64)>,
}

#[derive(Debug, Clone, Default)]
pub struct Runtime {
    pub seq: u64,
    pub spaces: HashMap<String, SpaceRuntime>,
}

impl Runtime {
    /// Move every time in the record by `d` ms (whole ms, so `kept` still names the hits it did).
    pub fn shift(&mut self, d: f64) {
        for rt in self.spaces.values_mut() {
            if let Some(b) = rt.base.as_mut() { b.at += d; }
            for g in [&mut rt.gm, &mut rt.fxgm].into_iter().flatten() { g.at += d; }
            for i in &mut rt.overlays {
                i.at += d;
                if let Some(r) = i.rel.as_mut() { *r += d; }
            }
            for i in &mut rt.bus {
                i.at += d;
                i.anchor.at += d;
                if let Some(r) = i.rel.as_mut() { *r += d; }
                if let Some(l) = i.let_go.as_mut() { l.0 += d; }
            }
            if let Some(p) = rt.play.as_mut() {
                p.at += d;
                if let Some(r) = p.rel.as_mut() { r.0 += d; }
                if let Some(x) = p.prev.as_mut() { x.1 += d; }
            }
            for e in rt.manual.iter_mut().chain(&mut rt.programmer).chain(&mut rt.parked) {
                if let Some(a) = e.at.as_mut() { *a += d; }
            }
            for a in rt.talent_at.values_mut() { *a += d; }
            if let Some(a) = rt.auto_take_at.as_mut() { *a += d; }
            for k in &mut rt.kept { k.2 = (k.2 as f64 + d).max(0.0) as u64; }
        }
    }

    /// The latest start or release time in the record.
    pub fn newest(&self) -> Option<f64> {
        self.spaces.values().flat_map(|rt| {
            rt.base.iter().map(|b| b.at)
                .chain([&rt.gm, &rt.fxgm].into_iter().flatten().map(|g| g.at))
                .chain(rt.overlays.iter().flat_map(|i| [i.at, i.rel.unwrap_or(i.at)]))
                .chain(rt.bus.iter().flat_map(|i| [i.at, i.anchor.at, i.rel.unwrap_or(i.at)]))
                .chain(rt.play.iter().map(|p| p.at))
                .chain(rt.manual.iter().chain(&rt.programmer).filter_map(|e| e.at))
                .collect::<Vec<_>>()
        }).reduce(f64::max)
    }
}

#[derive(Debug, Clone)]
pub struct ResolveOpts {
    pub preview: bool,
    pub masters: bool,
    pub bus: bool,
}

impl Default for ResolveOpts {
    fn default() -> Self {
        Self {
            preview: false,
            masters: true,
            bus: true,
        }
    }
}

pub fn entry_value(show: &Show, e: &Entry) -> Option<f64> {
    match &e.v {
        EntryVal::Num(n) => Some(*n),
        EntryVal::Preset(id) => show
            .presets
            .get(id)
            .and_then(|preset| preset.values.get(&e.f))
            .and_then(|m| m.get(&e.p))
            .copied(),
    }
}

fn entry_value_layer(show: &Show, e: &LayerEntry) -> Option<f64> {
    match &e.v {
        EntryVal::Num(n) => Some(*n),
        EntryVal::Preset(id) => show
            .presets
            .get(id)
            .and_then(|preset| preset.values.get(&e.f))
            .and_then(|m| m.get(&e.p))
            .copied(),
    }
}

fn apply_entries(show: &Show, state: &mut SpaceState, entries: &[Entry]) {
    for e in entries {
        let Some(v) = entry_value(show, e) else { continue };
        let st = state.entry(e.f.clone()).or_default();
        st.insert(e.p.clone(), v);
        if let Some(cm) = cm_of(&e.p) {
            // encode colour model as special key
            st.insert("_cm".into(), cm_tag(cm));
        }
    }
}

pub fn cm_tag(cm: &str) -> f64 {
    match cm {
        "xy" => 1.0,
        "hs" => 2.0,
        "cct" => 3.0,
        "emit" => 4.0,
        _ => 0.0,
    }
}

pub fn cm_from_tag(n: f64) -> Option<&'static str> {
    match n as i32 {
        1 => Some("xy"),
        2 => Some("hs"),
        3 => Some("cct"),
        4 => Some("emit"),
        _ => None,
    }
}

fn copy_state(st: &SpaceState) -> SpaceState {
    st.iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

pub fn home_state(show: &Show, space: &Space) -> SpaceState {
    let mut st = SpaceState::new();
    let pal = space
        .home_palette
        .as_ref()
        .and_then(|id| show.presets.get(id))
        .map(|p| &p.values);
    for id in &space.fixtures {
        let fix_ = &show.fixtures[id];
        let mut o = FixState::new();
        let hp = pal.and_then(|p| p.get(id));
        for p in &fix_.params {
            if p == "x" || p == "y" {
                if let Some(v) = hp.and_then(|h| h.get(p)) {
                    o.insert(p.clone(), *v);
                    o.insert("_cm".into(), cm_tag("xy"));
                }
                continue;
            }
            let v = hp
                .and_then(|h| h.get(p))
                .copied()
                .unwrap_or_else(|| slot_home(&fix_.mode, p));
            o.insert(p.clone(), v);
        }
        st.insert(id.clone(), o);
    }
    apply_entries(show, &mut st, &space.home);
    st
}

pub fn look_target(show: &Show, space: &Space, look_id: Option<&str>) -> SpaceState {
    let mut st = home_state(show, space);
    if let Some(id) = look_id {
        if let Some(lk_) = show.looks.get(id) {
            apply_entries(show, &mut st, &lk_.entries);
        }
    }
    st
}

pub fn base_state(show: &Show, space: &Space, base: Option<&BaseRec>, now: f64) -> SpaceState {
    let look_id = base.and_then(|b| b.look.as_deref());
    let target = look_target(show, space, look_id);
    let Some(base) = base else {
        return target;
    };
    let Some(from) = &base.from else {
        return target;
    };
    let lk_ = base.look.as_ref().and_then(|id| show.looks.get(id));
    let override_timing = base.fade.map(|f| super::params::Timing {
        intensity: super::params::TimingVal::Sec(f),
        color: super::params::TimingVal::Sec(f),
        other: super::params::TimingVal::Sec(f),
        delay: lk_.and_then(|l| l.timing.as_ref()).and_then(|t| t.delay),
    });
    let timing = if override_timing.is_some() {
        override_timing.as_ref()
    } else {
        lk_.and_then(|l| l.timing.as_ref())
    };
    let delay = delay_of(timing, Some(&space.fade));
    let mut out = SpaceState::new();
    for (f, tv) in &target {
        let fv = from.get(f);
        let mut o = FixState::new();
        let mut moved = false;
        for (p, &b) in tv {
            if p == "_cm" {
                continue;
            }
            let mut a = fv.and_then(|m| m.get(p)).copied().unwrap_or(b);
            // Into an xy colour from CCT or hue/sat: start from the xy the fixture showed.
            if fv.and_then(|m| m.get(p)).is_none() && (p == "x" || p == "y") {
                if let Some(fv_map) = fv {
                    let cm = fv_map
                        .get("_cm")
                        .and_then(|n| cm_from_tag(*n));
                    let mut vals = fv_map.clone();
                    vals.remove("_cm");
                    if let Some(n) = native_xy(cm, &vals) {
                        a = if p == "x" { n[0] } else { n[1] };
                    }
                }
            }
            let t = class_time(timing, Some(&space.fade), class_of(p), b > a);
            let k = progress(now, base.at, t, delay);
            if k > 0.0 {
                moved = true;
            }
            o.insert(p.clone(), lerp_param(p, a, b, k));
        }
        let cm = if moved {
            tv.get("_cm").copied()
        } else {
            fv.and_then(|m| m.get("_cm").copied())
                .or_else(|| tv.get("_cm").copied())
        };
        if let Some(c) = cm {
            o.insert("_cm".into(), c);
        }
        out.insert(f.clone(), o);
    }
    out
}

pub fn base_duration(show: &Show, space: &Space, base: Option<&BaseRec>) -> f64 {
    let Some(base) = base else {
        return 0.0;
    };
    if base.from.is_none() {
        return 0.0;
    }
    let lk_ = base.look.as_ref().and_then(|id| show.looks.get(id));
    let override_timing = base.fade.map(|f| super::params::Timing {
        intensity: super::params::TimingVal::Sec(f),
        color: super::params::TimingVal::Sec(f),
        other: super::params::TimingVal::Sec(f),
        delay: lk_.and_then(|l| l.timing.as_ref()).and_then(|t| t.delay),
    });
    let timing = if override_timing.is_some() {
        override_timing.as_ref()
    } else {
        lk_.and_then(|l| l.timing.as_ref())
    };
    let mut t = 0.0_f64;
    for cls in [ParamClass::Intensity, ParamClass::Color, ParamClass::Other] {
        for rising in [true, false] {
            t = t.max(class_time(timing, Some(&space.fade), cls, rising));
        }
    }
    delay_of(timing, Some(&space.fade)) + t
}

pub fn overlay_release_at(ov_: &super::show::Overlay, inst: &OverlayInst) -> Option<f64> {
    if let Some(r) = inst.rel {
        return Some(r);
    }
    if let Some(hit) = &ov_.hit {
        return Some(inst.at + ((1.0 - inst.p0) * ov_.inn + hit.hold) * 1000.0);
    }
    None
}

pub fn overlay_level(ov_: &super::show::Overlay, inst: &OverlayInst, now: f64) -> f64 {
    let p0 = inst.p0;
    let pin = |t: f64| p0 + (1.0 - p0) * progress(t, inst.at, (1.0 - p0) * ov_.inn, 0.0);
    match overlay_release_at(ov_, inst) {
        None => pin(now),
        Some(r) if now < r => pin(now),
        Some(r) => pin(r) * (1.0 - progress(now, r, inst.out.unwrap_or(ov_.out), 0.0)),
    }
}

pub fn overlay_done(ov_: &super::show::Overlay, inst: &OverlayInst, now: f64) -> bool {
    match overlay_release_at(ov_, inst) {
        Some(r) => now >= r && progress(now, r, inst.out.unwrap_or(ov_.out), 0.0) >= 1.0,
        None => false,
    }
}

fn apply_overlays(show: &Show, state: &mut SpaceState, insts: &[OverlayInst], now: f64) {
    let mut list: Vec<&OverlayInst> = insts.iter().collect();
    list.sort_by(|a, b| {
        let pa = show.overlays.get(&a.overlay).map(|o| o.priority).unwrap_or(0);
        let pb = show.overlays.get(&b.overlay).map(|o| o.priority).unwrap_or(0);
        pa.cmp(&pb)
            .then(a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal))
    });
    for inst in list {
        let Some(ov_) = show.overlays.get(&inst.overlay) else { continue };
        let k = overlay_level(ov_, inst, now);
        if k <= 0.0 {
            continue;
        }
        for e in &ov_.entries {
            let Some(v) = entry_value(show, e) else { continue };
            let st = state.entry(e.f.clone()).or_default();
            let u = st.get(&e.p).copied().unwrap_or(0.0);
            let nv = if ov_.merge == "htp" && e.p == "intensity" {
                u.max(v * k)
            } else {
                lerp_param(&e.p, u, v, k)
            };
            st.insert(e.p.clone(), nv);
            if let Some(cm) = cm_of(&e.p) {
                st.insert("_cm".into(), cm_tag(cm));
            }
        }
    }
}

pub fn gm_level(rt: &SpaceRuntime, now: f64) -> f64 {
    if rt.blackout {
        return 0.0;
    }
    let Some(g) = &rt.gm else {
        return 100.0;
    };
    lerp_param(
        "intensity",
        g.from,
        g.level,
        progress(now, g.at, g.time, 0.0),
    )
}

/// A layer entry's value now: its own fade when it has one (Node `layerValue`).
pub fn layer_value(show: &Show, e: &LayerEntry, now: f64) -> Option<f64> {
    let v = entry_value_layer(show, e)?;
    match (e.from, e.t) {
        (Some(from), Some(t)) => Some(lerp_param(&e.p, from, v, progress(now, e.at.unwrap_or(0.0), t.secs(from, v), 0.0))),
        _ => Some(v),
    }
}

/// A timed take-out that has finished fading (Node `layerOutDone`).
pub fn layer_out_done(e: &LayerEntry, now: f64) -> bool {
    e.out && progress(now, e.at.unwrap_or(0.0), e.t.map_or(0.0, |t| t.longest()), 0.0) >= 1.0
}

pub(super) fn apply_layer(show: &Show, st: &mut SpaceState, entries: &[LayerEntry], now: f64) {
    for e in entries {
        if e.out {
            if layer_out_done(e, now) {
                continue;
            }
            let from = e.from.unwrap_or(0.0);
            let under = st.get(&e.f).and_then(|o| o.get(&e.p)).copied();
            let o = st.entry(e.f.clone()).or_default();
            let to = under.or(if e.p == "intensity" { Some(0.0) } else { None });
            let v = match to {
                None => from,
                Some(to) => lerp_param(&e.p, from, to, progress(now, e.at.unwrap_or(0.0), e.t.map_or(0.0, |t| t.secs(from, to)), 0.0)),
            };
            o.insert(e.p.clone(), v);
            continue;
        }
        let Some(v) = layer_value(show, e, now) else { continue };
        let o = st.entry(e.f.clone()).or_default();
        o.insert(e.p.clone(), v);
        if let Some(cm) = cm_of(&e.p) {
            o.insert("_cm".into(), cm_tag(cm));
        }
    }
}

pub fn resolve_space(
    show: &Show,
    space: &Space,
    rt: &SpaceRuntime,
    now: f64,
    opts: &ResolveOpts,
) -> SpaceState {
    let mut st = copy_state(&base_state(show, space, rt.base.as_ref(), now));
    apply_overlays(show, &mut st, &rt.overlays, now);
    super::talent::apply_talent(show, space, &mut st, &rt.talent_assign);
    // SAFE stops effects: a fixture the work look doesn't cover must not go on flashing.
    if opts.bus && !rt.bus.is_empty() && !(opts.masters && rt.safe) {
        apply_bus(show, &mut st, &rt.bus, now, fxgm_level(rt, now));
    }
    if !rt.manual.is_empty() {
        apply_layer(show, &mut st, &rt.manual, now);
    }
    if !rt.programmer.is_empty() && (opts.preview || !rt.on_air) {
        apply_layer(show, &mut st, &rt.programmer, now);
    }
    if !opts.masters {
        return st;
    }
    let g = gm_level(rt, now);
    if g < 100.0 {
        for o in st.values_mut() {
            if let Some(i) = o.get_mut("intensity") {
                *i *= g / 100.0;
            }
        }
    }
    if rt.safe {
        apply_entries(show, &mut st, &space.safe);
    }
    if rt.safe || show.output.strobe != "allow" {
        for o in st.values_mut() {
            o.retain(|p, _| !is_strobe(p));
        }
    }
    st
}

pub fn resolve(
    show: &Show,
    runtime: &Runtime,
    now: f64,
    opts: &ResolveOpts,
) -> HashMap<String, SpaceState> {
    let mut out = HashMap::new();
    for (id, space) in &show.spaces {
        let rt = runtime.spaces.get(id).cloned().unwrap_or_default();
        out.insert(id.clone(), resolve_space(show, space, &rt, now, opts));
    }
    out
}
