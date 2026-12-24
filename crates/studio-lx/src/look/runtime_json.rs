//! The engine's live state as JSON, in the shape of Node's `engine.state()`: what a pair follower copies from its
//! leader, and what a restart restores. Port of `state()` / `loadState()` in `src/look/engine.js`.

use serde_json::{json, Map, Value};
use std::collections::HashMap;

use super::engine::LookEngine;
use super::fx::{FxAnchor, RateSpec};
use super::bus::BusInst;
use super::resolve::{BaseRec, GmRec, LayerEntry, TimeSpec, OverlayInst, Runtime, SpaceRuntime, SpaceState};
use super::show::EntryVal;

fn f(v: &Value, k: &str) -> f64 { v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) }
fn fo(v: &Value, k: &str) -> Option<f64> { v.get(k).and_then(|x| x.as_f64()) }
fn s(v: &Value, k: &str) -> String { v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string() }

fn rate_json(r: &RateSpec) -> Value {
    if let Some(h) = r.hz { json!({ "hz": h }) } else if let Some(b) = r.bpm { json!({ "bpm": b }) } else if let Some(p) = r.period { json!({ "period": p }) } else { json!({}) }
}
fn rate_of(v: &Value) -> Option<RateSpec> {
    v.as_object().map(|_| RateSpec { hz: fo(v, "hz"), bpm: fo(v, "bpm"), period: fo(v, "period") })
}
fn anchor_json(a: &FxAnchor) -> Value { json!({ "at": a.at, "cycles": a.cycles, "hz": a.hz }) }
fn anchor_of(v: &Value) -> FxAnchor { FxAnchor { at: f(v, "at"), cycles: f(v, "cycles"), hz: f(v, "hz") } }
fn gm_json(g: &Option<GmRec>) -> Value { g.as_ref().map_or(Value::Null, |g| json!({ "from": g.from, "level": g.level, "at": g.at, "time": g.time })) }
fn gm_of(v: &Value) -> Option<GmRec> { v.is_object().then(|| GmRec { from: f(v, "from"), level: f(v, "level"), at: f(v, "at"), time: f(v, "time") }) }
fn state_json(st: &SpaceState) -> Value {
    let mut m = Map::new();
    let mut ids: Vec<&String> = st.keys().collect();
    ids.sort();
    for id in ids { let mut p = Map::new(); let mut ks: Vec<&String> = st[id].keys().collect(); ks.sort(); for k in ks { p.insert(k.clone(), json!(st[id][k])); } m.insert(id.clone(), Value::Object(p)); }
    Value::Object(m)
}
fn state_of(v: &Value) -> SpaceState {
    v.as_object().map(|o| o.iter().map(|(id, p)| (id.clone(), p.as_object().map(|p| p.iter().filter_map(|(k, n)| n.as_f64().map(|n| (k.clone(), n))).collect()).unwrap_or_default())).collect()).unwrap_or_default()
}
fn time_json(t: TimeSpec) -> Value {
    match t {
        TimeSpec::Sec(n) => json!(n),
        TimeSpec::UpDown(u, d) => { let mut o = Map::new(); if let Some(u) = u { o.insert("up".into(), json!(u)); } if let Some(d) = d { o.insert("down".into(), json!(d)); } Value::Object(o) }
    }
}
pub fn time_of(v: &Value) -> Option<TimeSpec> {
    if let Some(n) = v.as_f64() { return Some(TimeSpec::Sec(n)); }
    v.as_object().map(|o| TimeSpec::UpDown(o.get("up").and_then(|x| x.as_f64()), o.get("down").and_then(|x| x.as_f64())))
}
pub fn entry_json(e: &LayerEntry) -> Value {
    let v = match &e.v { EntryVal::Num(n) => json!(n), EntryVal::Preset(p) => json!({ "preset": p }) };
    let mut o = json!({ "f": e.f, "p": e.p, "v": v });
    if e.out { o["out"] = json!(true); }
    if e.from.is_some() { o["from"] = json!(e.from); }
    if let Some(a) = e.at { o["at"] = json!(a); }
    if let Some(t) = e.t { o["t"] = time_json(t); }
    o
}
pub fn entry_of(v: &Value) -> Option<LayerEntry> {
    let val = match v.get("v")? { x if x.is_number() => EntryVal::Num(x.as_f64()?), x => EntryVal::Preset(x.get("preset")?.as_str()?.to_string()) };
    Some(LayerEntry { f: s(v, "f"), p: s(v, "p"), v: val, at: fo(v, "at"), from: fo(v, "from"), t: v.get("t").and_then(time_of), out: v.get("out") == Some(&json!(true)) })
}

pub fn runtime_json(rt: &Runtime) -> Value {
    let mut spaces = Map::new();
    let mut ids: Vec<&String> = rt.spaces.keys().collect();
    ids.sort();
    for id in ids {
        let r = &rt.spaces[id];
        let base = r.base.as_ref().map_or(Value::Null, |b| {
            let mut o = json!({ "look": b.look, "at": b.at, "from": b.from.as_ref().map_or(json!({}), state_json), "via": b.via });
            if let Some(fd) = b.fade { o["fade"] = json!(fd); }
            o
        });
        spaces.insert(id.clone(), json!({
            "base": base,
            "prev": r.prev.as_ref().map_or(Value::Null, |p| json!({ "look": p })),
            "overlays": r.overlays.iter().map(|i| { let mut o = json!({ "overlay": i.overlay, "at": i.at, "p0": i.p0, "rel": i.rel }); if let Some(s) = i.out { o["out"] = json!(s); } o }).collect::<Vec<_>>(),
            "bus": r.bus.iter().map(|i| { let mut o = json!({ "id": i.id, "recipe": i.recipe, "at": i.at, "p0": i.p0, "rel": i.rel, "anchor": anchor_json(&i.anchor), "level": i.level }); if let Some(x) = &i.rate { o["rate"] = rate_json(x); }
                if let Some((a, s, l)) = i.let_go { o["letGo"] = json!([a, s, l]); } o }).collect::<Vec<_>>(),
            "play": r.play.as_ref().map(|p| json!({ "id": p.id, "at": p.at, "rel": p.rel.map(|(a, s, l)| json!([a, s, l])), "prev": p.prev.as_ref().map(|(i, a)| json!([i, a])) })), "busSeq": r.bus_seq, "fxgm": gm_json(&r.fxgm),
            "manual": r.manual.iter().map(entry_json).collect::<Vec<_>>(),
            "programmer": r.programmer.iter().map(entry_json).collect::<Vec<_>>(),
            "parked": r.parked.iter().map(entry_json).collect::<Vec<_>>(), "talentAssign": r.talent_assign.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<Map<String, Value>>(), "talentRecent": r.talent_recent.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<Map<String, Value>>(),
            "talentAt": r.talent_at.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<Map<String, Value>>(),
            "autoTakeAt": r.auto_take_at, "kept": r.kept,
            "onAir": r.on_air, "gm": gm_json(&r.gm), "blackout": r.blackout, "safe": r.safe,
        }));
    }
    json!({ "seq": rt.seq, "spaces": spaces })
}

fn space_of(v: &Value) -> SpaceRuntime {
    let list = |k: &str| v.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default();
    SpaceRuntime {
        base: v.get("base").filter(|b| b.is_object()).map(|b| BaseRec {
            look: b.get("look").and_then(|x| x.as_str()).map(String::from), at: f(b, "at"),
            from: b.get("from").filter(|x| x.is_object()).map(state_of), fade: fo(b, "fade"), via: s(b, "via"),
        }),
        prev: v.get("prev").filter(|p| p.is_object()).map(|p| p.get("look").and_then(|x| x.as_str()).map(String::from)),
        overlays: list("overlays").iter().map(|i| OverlayInst { overlay: s(i, "overlay"), at: f(i, "at"), p0: f(i, "p0"), rel: fo(i, "rel"), out: fo(i, "out") }).collect(),
        bus: list("bus").iter().map(|i| BusInst { id: s(i, "id"), recipe: s(i, "recipe"), at: f(i, "at"), p0: f(i, "p0"), rel: fo(i, "rel"), let_go: i.get("letGo").and_then(|x| Some((x[0].as_f64()?, x[1].as_f64()?, x[2].as_f64()?))), anchor: anchor_of(&i["anchor"]), rate: i.get("rate").and_then(rate_of), level: i.get("level").and_then(|x| x.as_f64()).unwrap_or(1.0) }).collect(),
        play: v.get("play").filter(|p| p.is_object()).map(|p| super::recordings::PlayInst {
            id: s(p, "id"),
            at: f(p, "at"),
            rel: p.get("rel").and_then(|x| Some((x[0].as_f64()?, x[1].as_f64()?, x[2].as_f64()?))),
            prev: p.get("prev").and_then(|x| Some((x[0].as_str()?.to_string(), x[1].as_f64()?))),
        }),
        bus_seq: v.get("busSeq").and_then(|x| x.as_u64()).unwrap_or(0),
        fxgm: v.get("fxgm").and_then(gm_of),
        manual: list("manual").iter().filter_map(entry_of).collect(),
        programmer: list("programmer").iter().filter_map(entry_of).collect(),
        parked: list("parked").iter().filter_map(entry_of).collect(),
        on_air: v.get("onAir") == Some(&json!(true)),
        gm: v.get("gm").and_then(gm_of),
        blackout: v.get("blackout") == Some(&json!(true)),
        safe: v.get("safe") == Some(&json!(true)),
        talent_assign: v.get("talentAssign").and_then(|x| x.as_object()).map(|m| m.iter().filter_map(|(k, x)| x.as_str().map(|s| (k.clone(), s.to_string()))).collect()).unwrap_or_default(),
        talent_recent: v.get("talentRecent").and_then(|x| x.as_object()).map(|m| m.iter().filter_map(|(k, x)| x.as_array().map(|a| (k.clone(), a.iter().filter_map(|y| y.as_str().map(String::from)).collect()))).collect()).unwrap_or_default(),
        talent_at: v.get("talentAt").and_then(|x| x.as_object()).map(|m| m.iter().filter_map(|(k, x)| x.as_f64().map(|n| (k.clone(), n))).collect()).unwrap_or_default(),
        auto_take_at: fo(v, "autoTakeAt"),
        kept: list("kept").iter().filter_map(|k| Some((k[0].as_bool()?, k[1].as_str()?.to_string(), k[2].as_u64()?))).collect(),
    }
}

/// Every time in a space's state: when each layer started, and when it was released.
fn times(rt: &mut SpaceRuntime) -> Vec<&mut f64> {
    let mut t: Vec<&mut f64> = vec![];
    t.extend(rt.base.iter_mut().map(|b| &mut b.at));
    t.extend(rt.gm.iter_mut().chain(rt.fxgm.iter_mut()).map(|g| &mut g.at));
    for i in rt.overlays.iter_mut() { t.push(&mut i.at); t.extend(i.rel.iter_mut()); }
    for i in rt.bus.iter_mut() { t.push(&mut i.at); t.push(&mut i.anchor.at); t.extend(i.rel.iter_mut()); t.extend(i.let_go.iter_mut().map(|l| &mut l.0)); }
    for p in rt.play.iter_mut() { t.push(&mut p.at); t.extend(p.rel.iter_mut().map(|r| &mut r.0)); t.extend(p.prev.iter_mut().map(|x| &mut x.1)); }
    for l in [&mut rt.manual, &mut rt.programmer, &mut rt.parked] { t.extend(l.iter_mut().filter_map(|e| e.at.as_mut())); }
    t
}

/// A saved state from after `now` (this machine's clock was fast then, or is behind at start): its fades would wait at
/// their first frame until the clock got there. Move it back as a whole, far enough that every fade is over.
fn settle_future(spaces: &mut HashMap<String, SpaceRuntime>, now: f64) {
    const OVER_MS: f64 = 3_600_000.0;
    let latest = spaces.values_mut().flat_map(times).map(|t| *t).fold(f64::NEG_INFINITY, f64::max);
    if latest <= now { return; }
    for t in spaces.values_mut().flat_map(times) { *t -= latest - now + OVER_MS; }
}

impl LookEngine {
    /// Node `state()`.
    pub fn state_json(&self) -> Value { runtime_json(&self.runtime) }

    /// Node `loadState()`: take over a saved or replicated state. Stale records are refused unless `force` (a follower
    /// copying its leader: the leader's state wins whatever this copy's own seq says).
    pub fn load_state(&mut self, st: &Value, force: bool) -> bool {
        let Some(spaces) = st.get("spaces").filter(|s| s.is_object()) else { return false };
        let seq = st.get("seq").and_then(|x| x.as_u64()).unwrap_or(0);
        if !force && seq < self.runtime.seq { return false; }
        let mut next: HashMap<String, SpaceRuntime> = HashMap::new();
        for id in self.show.spaces.keys() {
            next.insert(id.clone(), spaces.get(id).map(space_of).unwrap_or_default());
        }
        if !force { settle_future(&mut next, self.now()); }
        self.runtime = Runtime { seq, spaces: next };
        // A restart with the clock behind the saved state (not set yet after a power cut): how long ago it was saved is
        // unknown, so its fades count as done (an hour old). Not on a copy of the leader, whose times are read again at
        // every poll.
        if !force {
            let now = self.now();
            if let Some(d) = self.runtime.newest().map(|t| now - t).filter(|d| *d < 0.0) { self.runtime.shift((d - 3_600_000.0).floor()); }
        }
        self.drop_missing();
        true
    }

    /// At start: a programmer that came back with the saved state waits parked, off stage, until RESTORE or DISCARD
    /// PROGRAMMER. Returns how many fixtures were parked.
    pub fn park_programmer(&mut self) -> usize {
        let mut n = 0;
        for rt in self.runtime.spaces.values_mut() {
            let live: Vec<LayerEntry> = rt.programmer.iter().filter(|e| !e.out).cloned().collect();
            if live.is_empty() { rt.programmer.clear(); continue; }
            let have: std::collections::HashSet<(String, String)> = live.iter().map(|e| (e.f.clone(), e.p.clone())).collect();
            rt.parked.retain(|e| !have.contains(&(e.f.clone(), e.p.clone())));
            n += live.iter().map(|e| &e.f).collect::<std::collections::HashSet<_>>().len();
            rt.parked.extend(live);
            rt.programmer.clear();
        }
        if n > 0 { self.runtime.seq += 1; }
        n
    }

    /// What is up stays up only where the show still has it.
    pub fn drop_missing(&mut self) {
        let show = &self.show;
        for (sid, rt) in self.runtime.spaces.iter_mut() {
            if let Some(b) = rt.base.as_mut() { if b.look.as_ref().map_or(false, |l| !show.looks.contains_key(l)) { b.look = None; } }
            if rt.prev.as_ref().and_then(|p| p.as_ref()).map_or(false, |l| !show.looks.contains_key(l)) { rt.prev = None; }
            rt.overlays.retain(|i| show.overlays.contains_key(&i.overlay));
            rt.bus.retain(|i| show.effects.get(&i.recipe).map_or(false, |d| &d.space == sid));
            let ok = |e: &LayerEntry| show.fixtures.get(&e.f).map_or(false, |fx| fx.params.contains(&e.p)) && match &e.v {
                EntryVal::Num(_) => true,
                EntryVal::Preset(p) => show.presets.get(p).map_or(false, |pr| pr.values.get(&e.f).map_or(false, |m| m.contains_key(&e.p))),
            };
            rt.manual.retain(|e| ok(e));
            rt.programmer.retain(|e| ok(e));
            rt.parked.retain(|e| ok(e));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn engine() -> LookEngine {
        let p = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test/fixtures/sample-show.qlx.json"));
        LookEngine::new(super::super::load_show_file(p).unwrap().show)
    }

    #[test]
    fn state_round_trips_and_gives_the_same_output() {
        let mut a = engine();
        for c in [json!({ "op": "fire", "look": "day" }), json!({ "op": "overlay", "space": "interview", "overlay": "bg-red", "on": true }),
                  json!({ "op": "fx", "space": "interview", "fx": "bg-wipe", "on": true }), json!({ "op": "gm", "space": "interview", "level": 70 }),
                  json!({ "op": "blackout", "space": "flash1", "on": true }), json!({ "op": "bus", "space": "interview", "recipe": "cyc-pulse", "on": true })] {
            assert!(a.exec(&c).ok, "{c}");
        }
        let st = a.state_json();
        let mut b = engine();
        assert!(b.load_state(&st, true));
        assert_eq!(b.state_json(), st);
        let now = a.now();
        assert_eq!(super::super::output::all_frames(&a.show, &a.resolved(Some(now))), super::super::output::all_frames(&b.show, &b.resolved(Some(now))));
        assert!(!engine().load_state(&json!({ "seq": 0 }), true));
        // stale records are refused unless forced
        let mut c = engine();
        c.runtime.seq = 99;
        assert!(!c.load_state(&st, false) && c.load_state(&st, true));
    }

    /// A standby (or a restart) in the middle of a look change shows what the leader shows, and keeps the same hits and
    /// talent timers.
    #[test]
    fn a_takeover_mid_look_change_gives_the_same_output() {
        use std::sync::{Arc, Mutex};
        let clock = Arc::new(Mutex::new(1.0e12));
        let p = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test/fixtures/sample-show.qlx.json"));
        let mut show = super::super::load_show_file(p).unwrap().show;
        show.overlays.get_mut("bg-red").unwrap().out = 0.0;
        show.overlays.get_mut("bg-red").unwrap().survive = false;
        let eng = |show: &super::super::show::Show| { let c = clock.clone(); LookEngine::with_now(show.clone(), Box::new(move || *c.lock().unwrap())) };
        let mut a = eng(&show);
        let on = |e: &mut LookEngine, c: Value, by: &str| assert!(e.exec_raw_logged(&c, "T", by).ok, "{c}");
        on(&mut a, json!({ "op": "fire", "look": "day", "fade": 0 }), "rosstalk 10.0.0.9");
        *clock.lock().unwrap() += 100.0;
        on(&mut a, json!({ "op": "overlay", "overlay": "bg-red", "on": true }), "panel");
        a.rt("interview").talent_assign.insert("host".into(), "x".into());
        a.rt("interview").talent_at.insert("host".into(), 1.0e12);
        let mut b = eng(&show);
        assert!(b.load_state(&a.state_json(), true));
        let (ra, rb) = (a.rt("interview").clone(), b.rt("interview").clone());
        assert!(!ra.kept.is_empty());
        assert_eq!((ra.kept, ra.auto_take_at, ra.talent_at), (rb.kept, rb.auto_take_at, rb.talent_at));
        *clock.lock().unwrap() += 5000.0;
        on(&mut a, json!({ "op": "fire", "look": "day", "fade": 4 }), "panel"); // the overlay leaves over the look's 4 s
        *clock.lock().unwrap() += 1000.0;
        assert!(b.load_state(&a.state_json(), true));
        let now = a.now();
        let frames = |e: &LookEngine| super::super::output::all_frames(&e.show, &e.resolved(Some(now)));
        assert_eq!(super::super::failsim::frame_diff(&frames(&a), &frames(&b)).1, 0);
    }
}
