//! The effect engine: generators, the show section, running on the bus and the preview.

use serde_json::{json, Value};

use super::effects::{mix, Blend, Colour, ColourPunch, ColourWave, WaveShape, Fire, Flicker, Lightning, Tv};
use super::resolve::SpaceState;
use super::bus::{apply_bus, BusInst};
use super::effects::{preview::preview, rate_hz};
use super::fx::FxAnchor;
use super::engine::LookEngine;
use super::show::Show;
use std::sync::{Arc, Mutex};
use super::show::{load_show, ShowLoad};

pub(super) fn near(a: f64, b: f64, eps: f64) {
    assert!((a - b).abs() <= eps, "{a} is not {b} (+/- {eps})");
}

fn c(hue: f64, sat: f64) -> Colour { Colour { hue, sat, intensity: None } }

pub(super) fn sample_doc() -> Value {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/sample-show.qlx.json");
    serde_json::from_str(&std::fs::read_to_string(p).expect("sample show")).expect("json")
}

pub(super) fn load_with(effects: Value) -> ShowLoad {
    let mut doc = sample_doc();
    // The sample triggers name `win`, so it stays; the rest of the sample's effects make way for the test's.
    let mut own = effects;
    own["win"] = doc["effects"]["win"].clone();
    doc["effects"] = own;
    load_show(doc)
}

#[test]
fn straight_blend_of_blue_and_yellow_passes_through_white() {
    near(mix(c(240.0, 100.0), c(60.0, 100.0), 0.5, Blend::Straight).sat, 0.0, 0.01);
}

#[test]
fn straight_blend_of_red_and_blue_is_magenta() {
    let m = mix(c(0.0, 100.0), c(240.0, 100.0), 0.5, Blend::Straight);
    near(m.hue, 300.0, 0.01);
    near(m.sat, 100.0, 0.01);
}

#[test]
fn wheel_blend_takes_the_short_way() {
    near(mix(c(350.0, 100.0), c(10.0, 100.0), 0.5, Blend::Wheel).hue % 360.0, 0.0, 0.01);
}

#[test]
fn effects_section_compiles_a_punch_and_a_wave() {
    let ok = load_with(json!({
        "p": { "name": "P", "space": "interview", "generator": "colour_punch",
               "settings": { "colours": [{ "hue": 30, "sat": 100 }] }, "targets": ["bg-1"] },
        "w": { "space": "interview", "generator": "colour_wave",
               "settings": { "colours": [{ "hue": 0, "sat": 100 }, { "hue": 240, "sat": 100 }] }, "targets": ["bg-1", "bg-2"] }
    }));
    assert!(ok.errors.is_empty(), "{:?}", ok.errors);
    assert_eq!(ok.show.effects["p"].priority, 100);
    assert_eq!(ok.show.effects["p"].out, 0.5);
    near(ok.show.effects["p"].rate.period.unwrap(), 1.0, 1e-9);
    assert_eq!(ok.show.effects["w"].priority, 0);
    assert_eq!(ok.show.effects["w"].spread, 100.0);
    assert_eq!(ok.show.effects["w"].rate.period, Some(6.0));
}

#[test]
fn effects_section_refuses_no_colours_and_zero_time() {
    for settings in [
        json!({ "colours": [] }),
        json!({ "colours": [{ "hue": 0, "sat": 100 }], "attack": 0, "hold": 0, "decay": 0, "gap": 0 }),
    ] {
        let bad = load_with(json!({ "p": { "space": "interview", "generator": "colour_punch", "settings": settings, "targets": ["bg-1"] } }));
        assert!(bad.errors.iter().any(|e| e.starts_with("Effect p:")), "{:?}", bad.errors);
    }
}

fn wave() -> ColourWave {
    ColourWave { colours: vec![c(0.0, 100.0), c(240.0, 100.0)], blend: Blend::Straight, shape: WaveShape::Linear, reverse: false }
}

fn punch() -> ColourPunch {
    let lit = |h| Colour { hue: h, sat: 100.0, intensity: Some(100.0) };
    ColourPunch { colours: vec![lit(30.0), lit(240.0)], hits: 3, attack: 0.1, hold: 0.2, decay: 0.6, gap: 0.1 }
}

#[test]
fn wave_quarters() {
    for (cf, hue) in [(0.0, 0.0), (0.25, 300.0), (0.5, 240.0), (0.75, 300.0), (1.0, 0.0), (-0.5, 240.0)] {
        near(wave().at(cf).hue % 360.0, hue, 0.01);
    }
}

#[test]
fn punch_envelope_and_colours() {
    let p = punch(); // period 1.0 s, so cf is seconds within a hit
    for (cf, env) in [(0.05, 0.5), (0.2, 1.0), (0.6, 0.5), (1.05, 0.5)] {
        near(p.at(cf).unwrap().1, env, 0.001);
    }
    assert!(p.at(0.95).is_none() && p.at(-0.1).is_none() && p.at(3.0).is_none());
    near(p.at(1.2).unwrap().0.hue, 240.0, 0.001);
    near(p.at(2.2).unwrap().0.hue, 30.0, 0.001);
}

fn state_of(f: &str, values: &[(&str, f64)]) -> SpaceState {
    let mut st = SpaceState::new();
    st.insert(f.into(), values.iter().map(|(p, v)| (p.to_string(), *v)).collect());
    st
}

fn one_punch(target: &str) -> ShowLoad {
    let l = load_with(json!({ "p": { "space": "interview", "generator": "colour_punch",
        "settings": { "colours": [{ "hue": 30, "sat": 100 }], "attack": 0.1, "hold": 0.2, "decay": 0.6, "gap": 0.1 },
        "targets": [target] } }));
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    l
}

#[test]
fn punch_over_a_dark_look_is_visible() {
    let l = one_punch("bg-1");
    let mut st = state_of("bg-1", &[("intensity", 0.0), ("hue", 0.0), ("sat", 0.0)]);
    l.show.effects["p"].apply(&l.show, &mut st, 0.2, 1.0);
    near(st["bg-1"]["intensity"], 100.0, 0.001);
    near(st["bg-1"]["hue"], 30.0, 0.001);
    near(st["bg-1"]["sat"], 100.0, 0.001);
}

#[test]
fn level_scales_the_punch_toward_what_is_under() {
    let l = one_punch("bg-1");
    let mut st = state_of("bg-1", &[("intensity", 20.0), ("hue", 0.0), ("sat", 0.0)]);
    l.show.effects["p"].apply(&l.show, &mut st, 0.2, 0.5);
    near(st["bg-1"]["intensity"], 60.0, 0.001);
}

#[test]
fn fixtures_without_colour_are_left_alone() {
    let l = one_punch("back-l");
    let mut st = state_of("back-l", &[("intensity", 40.0)]);
    let before = st.clone();
    l.show.effects["p"].apply(&l.show, &mut st, 0.2, 1.0);
    assert_eq!(st, before);
}

struct Rig {
    t: Arc<Mutex<f64>>,
}
impl Rig {
    fn at(&self, ms: f64) {
        *self.t.lock().unwrap() = 1_000_000.0 + ms;
    }
}

fn engine_for(show: Show, rig: &Rig) -> LookEngine {
    let t = Arc::clone(&rig.t);
    LookEngine::with_now(show, Box::new(move || *t.lock().unwrap()))
}

fn rig_with(effects: Value) -> (Rig, LookEngine) {
    let l = load_with(effects);
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let rig = Rig { t: Arc::new(Mutex::new(1_000_000.0)) };
    let mut e = engine_for(l.show, &rig);
    e.exec(&json!({ "op": "fire", "look": "day" }));
    rig.at(10_000.0);
    (rig, e)
}

fn team_punch() -> Value {
    json!({ "name": "Team Punch", "space": "interview", "generator": "colour_punch", "targets": ["bg-1"],
        "settings": { "colours": [{ "hue": 30, "sat": 100 }], "hits": 3, "attack": 0.1, "hold": 0.2, "decay": 0.6, "gap": 0.1 } })
}

fn team_wave() -> Value {
    json!({ "name": "Team Wave", "space": "interview", "generator": "colour_wave", "targets": ["bg-1", "bg-2", "bg-3"],
        "settings": { "colours": [{ "hue": 0, "sat": 100 }, { "hue": 240, "sat": 100 }] } })
}

fn both() -> Value {
    json!({ "team-punch": team_punch(), "team-wave": team_wave() })
}

fn take(e: &mut LookEngine, id: &str) -> String {
    e.exec(&json!({ "op": "fx", "space": "interview", "fx": id, "on": true })).message
}

fn bus_rows(e: &LookEngine) -> usize {
    e.status(None)["interview"]["bus"].as_array().unwrap().len()
}

#[test]
fn punch_releases_itself_and_leaves_the_look() {
    let (clock, mut e) = rig_with(both());
    let before = e.space("interview")["bg-1"].clone();
    assert_eq!(take(&mut e, "team-punch"), "FX TEAM PUNCH ON");
    clock.at(10_200.0);
    near(e.space("interview")["bg-1"]["intensity"], 100.0, 0.5);
    near(e.space("interview")["bg-1"]["hue"], 30.0, 0.5);
    assert_eq!(e.status(None)["interview"]["fx"][0]["fx"], "team-punch");
    clock.at(13_100.0);
    assert_eq!(e.space("interview")["bg-1"], before);
    assert_eq!(bus_rows(&e), 0);
}

#[test]
fn punch_fired_again_restarts() {
    let (clock, mut e) = rig_with(both());
    take(&mut e, "team-punch");
    clock.at(12_500.0);
    assert_eq!(take(&mut e, "team-punch"), "FX TEAM PUNCH ON");
    clock.at(14_000.0);
    assert_eq!(bus_rows(&e), 1);
}

#[test]
fn a_wave_taken_twice_keeps_running() {
    let (_clock, mut e) = rig_with(both());
    take(&mut e, "team-wave");
    assert_eq!(take(&mut e, "team-wave"), "FX TEAM WAVE ALREADY RUNNING");
}

#[test]
fn punch_over_wave_returns_to_the_wave() {
    let (clock, mut e) = rig_with(both());
    take(&mut e, "team-wave");
    take(&mut e, "team-punch");
    clock.at(13_100.0);
    let with_punch_done = e.space("interview")["bg-1"].clone();
    let (other_clock, mut other) = rig_with(both());
    take(&mut other, "team-wave");
    other_clock.at(13_100.0);
    assert_eq!(with_punch_done, other.space("interview")["bg-1"]);
}

#[test]
fn rate_change_does_not_jump() {
    let (clock, mut e) = rig_with(both());
    take(&mut e, "team-wave");
    clock.at(11_000.0);
    let before = e.space("interview")["bg-1"]["hue"];
    let r = e.exec(&json!({ "op": "fxrate", "space": "interview", "fx": "team-wave", "rate": { "period": 2 } }));
    assert!(r.ok, "{}", r.message);
    near(e.space("interview")["bg-1"]["hue"], before, 0.01);
}

#[test]
fn two_engines_from_one_runtime_record_draw_the_same() {
    let (clock, mut a) = rig_with(both());
    take(&mut a, "team-wave");
    take(&mut a, "team-punch");
    clock.at(10_700.0);
    let mut b = engine_for(load_with(both()).show, &clock);
    assert!(b.load_state(&a.state_json(), true));
    for ms in [10_700.0, 10_800.0, 11_600.0] {
        clock.at(ms);
        assert_eq!(a.space("interview"), b.space("interview"), "at {ms}");
    }
}

#[test]
fn release_stops_every_effect() {
    let mut fx = both();
    fx["team-wave"]["survive"] = json!(true);
    let (clock, mut e) = rig_with(fx);
    take(&mut e, "team-wave");
    take(&mut e, "team-punch");
    e.exec(&json!({ "op": "release", "space": "interview" }));
    clock.at(20_000.0);
    assert_eq!(bus_rows(&e), 0);
}

#[test]
fn retaking_the_live_look_stops_effects() {
    let (clock, mut e) = rig_with(both());
    take(&mut e, "team-wave");
    e.exec(&json!({ "op": "fire", "look": "day" }));
    clock.at(20_000.0);
    assert_eq!(bus_rows(&e), 0);
}

#[test]
fn back_to_an_empty_stage_stops_effects() {
    let (clock, mut e) = rig_with(both());
    take(&mut e, "team-wave");
    let r = e.exec(&json!({ "op": "back", "space": "interview" }));
    assert!(r.ok, "{}", r.message);
    clock.at(30_000.0);
    assert_eq!(bus_rows(&e), 0);
}

#[test]
fn stop_all_fx_stops_effects() {
    let (clock, mut e) = rig_with(both());
    take(&mut e, "team-wave");
    let r = e.exec(&json!({ "op": "fx", "space": "interview", "fx": "all", "on": false }));
    assert_eq!(r.message, "FX INTERVIEW OFF");
    clock.at(11_000.0);
    assert_eq!(bus_rows(&e), 0);
}

#[test]
fn deleting_or_editing_a_running_effect_does_not_panic() {
    let (clock, mut e) = rig_with(both());
    take(&mut e, "team-wave");
    let mut one_colour = team_punch();
    one_colour["settings"]["colours"] = json!([{ "hue": 120, "sat": 100 }]);
    e.set_show(load_with(json!({ "team-wave": one_colour })).show);
    clock.at(10_100.0);
    let _ = e.space("interview");
    e.set_show(load_with(json!({})).show);
    assert_eq!(bus_rows(&e), 0);
    let _ = e.space("interview");
}

#[test]
fn preview_matches_the_engine() {
    let l = load_with(json!({ "team-punch": team_punch(), "team-wave": team_wave() }));
    for id in ["team-punch", "team-wave"] {
        let def = &l.show.effects[id];
        let p = preview(&l.show, def, Some(0.0), None);
        let start = 1_000_000.0;
        let hz = rate_hz(def, None);
        let inst = BusInst { id: "1".into(), recipe: id.into(), at: start, p0: 0.0, rel: None, let_go: None,
            anchor: FxAnchor { at: start, cycles: 0.0, hz }, rate: None, level: 1.0 };
        for i in [4, 40, 120] {
            let mut st = state_of("bg-1", &[("intensity", 30.0), ("hue", 0.0), ("sat", 0.0)]);
            apply_bus(&l.show, &mut st, std::slice::from_ref(&inst), start + i as f64 * p.step * 1000.0, 100.0);
            for (n, key) in ["intensity", "hue", "sat"].into_iter().enumerate() {
                near(st["bg-1"][key], p.tracks[0].samples[i][n], 0.01);
            }
        }
    }
}

#[test]
fn preview_window_and_tracks() {
    let mut wide = team_wave();
    wide["targets"] = json!(["bg-1", "bg-2", "bg-3", "key-l", "key-r", "fill"]);
    let mut bare = team_punch();
    bare["targets"] = json!([]);
    bare["settings"]["hits"] = json!(0);
    let l = load_with(json!({ "team-punch": team_punch(), "wide": wide, "bare": bare }));
    let p = preview(&l.show, &l.show.effects["team-punch"], Some(0.0), None);
    near(p.window, 3.0, 1e-9);
    assert_eq!((p.tracks.len(), p.tracks[0].samples.len()), (1, 200));
    let w = preview(&l.show, &l.show.effects["wide"], Some(0.0), None);
    near(w.window, 6.0, 1e-9);
    assert_eq!(w.tracks.len(), 3, "only the three colour fixtures can show colour");
    let b = preview(&l.show, &l.show.effects["bare"], Some(0.0), None);
    near(b.window, 3.0, 1e-9);
    assert_eq!(b.tracks.iter().map(|t| t.label.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4"]);
}

#[test]
fn pulse_chase_and_random_preview_one_cycle() {
    for (generator, settings) in [
        ("pulse", json!({ "param": "intensity", "low": 0, "high": 100 })),
        ("chase", json!({ "steps": [{ "intensity": 100 }, { "intensity": 0 }] })),
        ("random", json!({ "param": "intensity", "low": 0, "high": 100 })),
    ] {
        let l = load_with(json!({ "x": { "space": "interview", "generator": generator, "period": 2, "in": 5, "targets": ["back-l", "back-r"], "settings": settings } }));
        assert!(l.errors.is_empty(), "{:?}", l.errors);
        let p = preview(&l.show, &l.show.effects["x"], Some(0.0), None);
        near(p.window, if generator == "random" { 16.0 } else { 2.0 }, 1e-9);
        assert_eq!(p.tracks.len(), 2, "{generator}");
        let moves = p.tracks[0].samples.iter().any(|s| (s[0] - p.tracks[0].samples[0][0]).abs() > 1.0);
        assert!(moves, "{generator} graph is flat");
    }
}

#[test]
fn a_bad_chase_is_refused_as_an_effect() {
    let bad = load_with(json!({ "x": { "space": "interview", "generator": "chase", "targets": ["bg-1"], "settings": { "steps": [] } } }));
    assert!(bad.errors.iter().any(|e| e.starts_with("Effect x:")), "{:?}", bad.errors);
}

#[test]
fn old_sections_warn_and_are_left_in_the_file() {
    let mut doc = sample_doc();
    doc["fx"] = json!({ "old-wave": { "name": "Old", "space": "interview", "type": "wave", "targets": ["bg"] } });
    doc["effectsBus"] = json!({ "recipes": { "old-pulse": { "name": "Old", "space": "interview", "kind": "pulse", "targets": ["bg"] } } });
    let l = load_show(doc);
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    for w in ["\"fx\" is no longer used and was ignored", "\"effectsBus\" is no longer used and was ignored"] {
        assert!(l.warnings.iter().any(|x| x == w), "{:?}", l.warnings);
    }
    assert!(l.doc.get("fx").is_some() && l.doc.get("effectsBus").is_some());
    assert!(!l.show.effects.contains_key("old-wave") && !l.show.effects.contains_key("old-pulse"));
}

/// 1,000 samples over 20 cycles, the same on a second call and inside 0..1.
fn factors(at: &dyn Fn(i32, f64) -> (f64, Option<Colour>), index: i32) -> Vec<f64> {
    let run = || -> Vec<f64> { (0..1000).map(|i| at(index, i as f64 * 0.02).0).collect() };
    let first = run();
    assert_eq!(first, run(), "not repeatable");
    assert!(first.iter().all(|f| (0.0..=1.0).contains(f)), "out of range");
    // Nothing steps between samples this close together.
    let fine: Vec<f64> = (0..20_000).map(|i| at(index, i as f64 * 0.001).0).collect();
    assert!(fine.windows(2).all(|w| (w[1] - w[0]).abs() < 0.3), "steps");
    first
}

#[test]
fn fire_is_repeatable_and_in_range() {
    let fire = Fire::from_settings(&json!({})).unwrap();
    let at = |i: i32, cf: f64| fire.at(1, i, cf);
    assert_ne!(factors(&at, 0), factors(&at, 1));
    assert!(fire.at(1, 0, 3.5).1.is_none(), "no shift keeps the fixture's colour");
    let still = Fire::from_settings(&json!({ "amount": 0 })).unwrap();
    assert!(factors(&|i, cf| still.at(1, i, cf), 0).iter().all(|f| *f == 1.0));
    let shifted = Fire::from_settings(&json!({ "shift": 40 })).unwrap().at(1, 0, 3.5).1.expect("a colour");
    assert!((10.0..=50.0).contains(&shifted.hue), "{}", shifted.hue);
}

#[test]
fn flicker_is_repeatable_and_in_range() {
    let flicker = Flicker::from_settings(&json!({})).unwrap();
    let at = |i: i32, cf: f64| flicker.at(1, i, cf);
    let a = factors(&at, 0);
    assert_ne!(a, factors(&at, 1));
    assert!(a.iter().any(|f| *f < 0.9) && a.iter().any(|f| *f == 1.0), "dips some of the time");
    let still = Flicker::from_settings(&json!({ "amount": 0 })).unwrap();
    assert!(factors(&|i, cf| still.at(1, i, cf), 0).iter().all(|f| *f == 1.0));
}

#[test]
fn lightning_is_repeatable_and_in_range() {
    let strike = Lightning::from_settings(&json!({}), 6.0).unwrap();
    let at = |i: i32, cf: f64| strike.at(1, i, cf);
    // A 6 s cycle: sample finely enough to see the flashes.
    let a: Vec<f64> = (0..6000).map(|i| at(0, i as f64 * 0.001).0).collect();
    assert!(a.iter().all(|f| (0.0..=1.0).contains(f)));
    assert_eq!(a, (0..6000).map(|i| at(3, i as f64 * 0.001).0).collect::<Vec<_>>(), "strikes together");
    assert!(a.iter().any(|f| *f > 0.4) && a.iter().filter(|f| **f == 0.0).count() > 3000, "mostly dark between strikes");
    let none = Lightning::from_settings(&json!({ "flashes": 0 }), 6.0).unwrap();
    assert!((0..6000).all(|i| none.at(1, 0, i as f64 * 0.001).0 == 0.0));
}

#[test]
fn tv_is_repeatable_and_in_range() {
    let tv = Tv::from_settings(&json!({})).unwrap();
    let at = |i: i32, cf: f64| tv.at(1, i, cf);
    assert_ne!(factors(&at, 0), factors(&at, 1));
    assert!(tv.at(1, 0, 3.5).1.is_none());
    let still = Tv::from_settings(&json!({ "amount": 0 })).unwrap();
    assert!(factors(&|i, cf| still.at(1, i, cf), 0).iter().all(|f| *f == 1.0));
    assert_eq!(Tv::from_settings(&json!({ "colour": 60 })).unwrap().at(1, 0, 3.5).1.expect("a colour").sat, 60.0);
}

#[test]
fn texture_effects_work_on_intensity_only_fixtures_and_keep_colour() {
    for name in ["fire", "flicker", "tv"] {
        let l = load_with(json!({ "x": { "space": "interview", "generator": name, "targets": ["back-l", "bg-1"] } }));
        assert!(l.errors.is_empty(), "{:?}", l.errors);
        let def = &l.show.effects["x"];
        let mut dimmed = false;
        for step in 0..400 {
            let mut st = state_of("back-l", &[("intensity", 80.0)]);
            st.extend(state_of("bg-1", &[("intensity", 80.0), ("hue", 200.0), ("sat", 70.0)]));
            def.apply(&l.show, &mut st, step as f64 * 0.05, 1.0);
            dimmed |= st["back-l"]["intensity"] < 79.0;
            assert!(st["back-l"]["intensity"] <= 80.0, "{name}: scales what is under");
            assert_eq!((st["bg-1"]["hue"], st["bg-1"]["sat"]), (200.0, 70.0), "{name}: keeps the colour");
        }
        assert!(dimmed, "{name} did nothing");
    }
}

#[test]
fn lightning_lifts_a_dark_look_and_every_texture_previews() {
    let l = load_with(json!({ "x": { "space": "interview", "generator": "lightning", "targets": ["back-l"], "settings": { "peak": 90 } } }));
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let mut top = 0.0_f64;
    for step in 0..6000 {
        let mut st = state_of("back-l", &[("intensity", 0.0)]);
        l.show.effects["x"].apply(&l.show, &mut st, step as f64 * 0.001, 1.0);
        top = top.max(st["back-l"]["intensity"]);
    }
    assert!(top > 35.0 && top <= 90.0, "{top}");
    for (name, window) in [("fire", 6.0), ("flicker", 4.5), ("lightning", 6.0), ("tv", 15.0)] {
        let l = load_with(json!({ "x": { "space": "interview", "generator": name, "targets": ["back-l", "back-r"] } }));
        let p = preview(&l.show, &l.show.effects["x"], Some(0.0), None);
        near(p.window, window, 1e-9);
        assert_eq!(p.tracks.len(), 2, "{name}");
        assert!(p.tracks[0].samples.iter().any(|s| (s[0] - p.tracks[0].samples[0][0]).abs() > 1.0), "{name} graph is flat");
        // No targets yet: example places, so the pattern can be seen while setting up.
        let l = load_with(json!({ "x": { "space": "interview", "generator": name } }));
        assert_eq!(preview(&l.show, &l.show.effects["x"], Some(0.0), None).tracks.len(), 4, "{name}");
    }
}

#[test]
fn a_trigger_or_kiosk_key_naming_an_old_effect_does_not_stop_the_show_loading() {
    let mut doc = sample_doc();
    doc["fx"] = json!({ "old-wave": { "space": "interview" } });
    doc["effectsBus"] = json!({ "recipes": { "old-bus": { "space": "interview" } } });
    doc["triggers"]["rosstalk"]["OLD 1"] = json!({ "op": "fx", "space": "interview", "fx": "old-wave", "on": true });
    doc["triggers"]["rosstalk"]["OLD 2"] = json!({ "op": "bus", "space": "interview", "recipe": "old-bus", "on": true });
    doc["kiosks"] = json!({ "desk": { "space": "interview", "items": [{ "fx": "old-wave" }, { "look": "day" }] } });
    let l = load_show(doc.clone());
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    for name in ["old-wave", "old-bus"] {
        assert!(l.warnings.iter().any(|w| w.contains(name)), "{:?}", l.warnings);
    }
    // A name that exists nowhere is still a mistake.
    doc["triggers"]["rosstalk"]["BAD"] = json!({ "op": "fx", "space": "interview", "fx": "no-such", "on": true });
    assert!(load_show(doc.clone()).errors.iter().any(|e| e.contains("no-such")));
}

#[test]
fn effects_fade_out_with_the_released_look() {
    let fx = both();
    let (clock, mut e) = rig_with(fx);
    take(&mut e, "team-wave");
    clock.at(11_000.0);
    let sat = e.space("interview")["bg-1"]["sat"];
    e.exec(&json!({ "op": "fire", "look": "night", "fade": 5 }));
    clock.at(11_025.0);
    assert!(e.space("interview")["bg-1"]["sat"] > sat * 0.9, "snapped off");
    assert_eq!(bus_rows(&e), 1);
    clock.at(16_100.0);
    assert_eq!(bus_rows(&e), 0);
}

#[test]
fn a_long_effect_out_does_not_outlast_the_released_look() {
    let mut fx = both();
    fx["team-punch"]["settings"]["hits"] = json!(0);
    fx["team-punch"]["out"] = json!(30);
    let (clock, mut e) = rig_with(fx.clone());
    take(&mut e, "team-punch");
    e.exec(&json!({ "op": "release", "space": "interview" }));
    // The space fades over 3 s.
    clock.at(13_100.0);
    assert_eq!(bus_rows(&e), 0, "RELEASE");
    // Already stopping on its own long fade when the look is released.
    let (clock, mut e) = rig_with(fx);
    take(&mut e, "team-punch");
    e.exec(&json!({ "op": "fx", "space": "interview", "fx": "team-punch", "on": false }));
    clock.at(11_000.0);
    e.exec(&json!({ "op": "release", "space": "interview" }));
    clock.at(14_100.0);
    assert_eq!(bus_rows(&e), 0, "STOP then RELEASE");
}

#[test]
fn a_release_fade_survives_the_hand_over_to_the_other_machine() {
    let (clock, mut a) = rig_with(both());
    take(&mut a, "team-wave");
    a.exec(&json!({ "op": "release", "space": "interview" }));
    clock.at(11_500.0);
    let mut b = engine_for(load_with(both()).show, &clock);
    assert!(b.load_state(&a.state_json(), true));
    assert_eq!(a.space("interview"), b.space("interview"));
}

#[test]
fn saving_a_new_speed_changes_a_running_effect_without_a_jump() {
    let (clock, mut e) = rig_with(both());
    take(&mut e, "team-wave");
    clock.at(11_000.0);
    let before = e.space("interview")["bg-1"]["hue"];
    let mut fx = both();
    fx["team-wave"]["period"] = json!(1);
    e.set_show(load_with(fx).show);
    near(e.space("interview")["bg-1"]["hue"], before, 0.01);
    near(e.status(None)["interview"]["fx"][0]["hz"].as_f64().unwrap(), 1.0, 1e-9);
}

#[test]
fn stop_all_fx_with_cut_cuts() {
    let mut fx = both();
    fx["team-wave"]["out"] = json!(30);
    let (_clock, mut e) = rig_with(fx);
    take(&mut e, "team-wave");
    e.exec(&json!({ "op": "fx", "space": "interview", "fx": "all", "on": false, "cut": true }));
    assert_eq!(bus_rows(&e), 0);
}

#[test]
fn a_random_chase_survives_a_phase_just_under_a_whole_cycle() {
    let l = load_with(json!({ "ch": { "space": "interview", "generator": "chase", "targets": ["bg-1", "bg-2"], "spread": 100, "period": 1,
        "settings": { "direction": "random", "steps": [{ "intensity": 100 }, { "intensity": 0 }, { "intensity": 50 }] } } }));
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let mut st = SpaceState::new();
    // bg-2 sits at 0.5: this phase is one rounding step short of it
    let inst = BusInst { id: "1".into(), recipe: "ch".into(), at: 0.0, p0: 0.0, rel: None, let_go: None, anchor: FxAnchor { at: 0.0, cycles: 0.5 - f64::EPSILON / 4.0, hz: 1.0 }, rate: None, level: 1.0 };
    apply_bus(&l.show, &mut st, &[inst], 0.0, 100.0);
    assert!(st["bg-2"]["intensity"].is_finite());
}

#[test]
fn starter_effects_load_and_include_a_wave_and_a_punch() {
    let mut doc = sample_doc();
    doc.as_object_mut().unwrap().remove("triggers");
    doc.as_object_mut().unwrap().remove("kiosks");
    super::demos::attach_starter_effects(&mut doc);
    let l = load_show(doc.clone());
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    for kind in ["colour_wave", "colour_punch"] {
        assert!(l.show.effects.values().any(|e| e.kind() == kind && !e.fixtures.is_empty()), "no {kind}");
    }
}

#[test]
fn a_look_take_or_back_ends_every_effect_with_the_look() {
    let (clock, mut e) = rig_with(both());
    take(&mut e, "team-wave");
    clock.at(11_000.0);
    e.exec(&json!({ "op": "fire", "look": "night", "fade": 4 }));
    clock.at(12_000.0);
    assert_eq!(bus_rows(&e), 1, "still fading");
    clock.at(15_100.0);
    assert_eq!(bus_rows(&e), 0, "take");
    take(&mut e, "team-wave");
    e.exec(&json!({ "op": "back", "space": "interview", "fade": 2 }));
    clock.at(17_200.0);
    assert_eq!(bus_rows(&e), 0, "back");
}

#[test]
fn a_double_bang_take_cuts_effects() {
    for op in ["fire", "back", "release"] {
        let (_clock, mut e) = rig_with(both());
        e.exec(&json!({ "op": "fire", "look": "night" }));
        take(&mut e, "team-wave");
        e.exec(&json!({ "op": op, "look": "day", "space": "interview", "cutFx": true }));
        assert_eq!(bus_rows(&e), 0, "{op}");
    }
}

#[test]
fn a_wave_carries_level_with_colour() {
    let l = load_with(json!({ "w": { "space": "interview", "generator": "colour_wave", "targets": ["bg-1"], "spread": 0,
        "settings": { "shape": "linear", "colours": [{ "hue": 0, "sat": 100, "intensity": 80 }, { "hue": 240, "sat": 100, "intensity": 20 }] } },
        "d": { "space": "interview", "generator": "colour_wave", "targets": ["bg-1"], "settings": { "colours": [{ "hue": 0, "sat": 100 }, { "hue": 240, "sat": 100 }] } } }));
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let at = |id: &str, cycles: f64| {
        let mut st = state_of("bg-1", &[("intensity", 0.0), ("hue", 0.0), ("sat", 0.0)]);
        l.show.effects[id].apply(&l.show, &mut st, cycles, 1.0);
        st["bg-1"]["intensity"]
    };
    near(at("w", 0.0), 80.0, 0.001);
    near(at("w", 0.25), 50.0, 0.001);
    near(at("w", 0.5), 20.0, 0.001);
    near(at("d", 0.0), 100.0, 0.001);
}

fn with_palette(effects: Value) -> ShowLoad {
    let mut doc = sample_doc();
    doc["presets"]["team"] = json!({ "name": "Team", "palette": "color", "values": { "bg-1": { "hue": 120, "sat": 90 }, "bg-2": { "cct": 3200 } } });
    let mut own = effects;
    own["win"] = doc["effects"]["win"].clone();
    doc["effects"] = own;
    load_show(doc)
}

#[test]
fn wave_and_punch_take_their_colours_from_a_saved_palette() {
    let effect = |g: &str, preset: &str| json!({ "space": "interview", "generator": g, "targets": ["bg-1", "bg-2", "bg-3"], "spread": 0,
        "settings": { "colours": [{ "preset": preset }, { "preset": preset }], "attack": 0 } });
    for g in ["colour_wave", "colour_punch"] {
        let l = with_palette(json!({ "x": effect(g, "team") }));
        assert!(l.errors.is_empty(), "{:?}", l.errors);
        let mut st = SpaceState::new();
        for f in ["bg-1", "bg-2", "bg-3"] {
            st.extend(state_of(f, &[("intensity", 30.0), ("hue", 0.0), ("sat", 0.0)]));
        }
        l.show.effects["x"].apply(&l.show, &mut st, 0.05, 1.0);
        near(st["bg-1"]["hue"], 120.0, 0.001);
        near(st["bg-1"]["sat"], 90.0, 0.001);
        // A white-temperature entry comes across as the matching warm colour.
        assert!((10.0..60.0).contains(&st["bg-2"]["hue"]) && st["bg-2"]["sat"] > 20.0, "{:?}", st["bg-2"]);
        // A fixture the palette leaves out takes its first colour.
        near(st["bg-3"]["hue"], 120.0, 0.001);
        assert!(preview(&l.show, &l.show.effects["x"], Some(0.0), None).tracks.iter().any(|t| (t.samples[5][1] - 120.0).abs() < 0.001));
    }
    assert!(with_palette(json!({ "x": effect("colour_wave", "nope") })).errors.iter().any(|e| e.contains("nope")));
}

#[test]
fn a_punch_over_warm_white_fades_back_without_changing_colour_on_the_way() {
    let l = one_punch("bg-1");
    let mut st = state_of("bg-1", &[("intensity", 40.0), ("cct", 3200.0), ("_cm", super::resolve::cm_tag("cct"))]);
    // Nearly over: the envelope is at about 2%.
    l.show.effects["p"].apply(&l.show, &mut st, 0.89, 1.0);
    let [x, y] = super::colour::cct_to_xy(3200.0, 0.0);
    let warm = super::colour::xy_to_hs(x, y);
    near(st["bg-1"]["hue"], warm.hue, 3.0);
    near(st["bg-1"]["sat"], warm.sat, 3.0);
}

#[test]
fn safe_stops_effects_so_nothing_flashes() {
    // A fixture with no work-look value once kept pulsing under SAFE.
    let mut l = load_with(json!({ "p": { "space": "interview", "generator": "pulse", "period": 0.4, "targets": ["bg-1"],
        "settings": { "param": "intensity", "shape": "square", "low": 0, "high": 100 } } }));
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    l.show.spaces.get_mut("interview").unwrap().safe.clear();
    let clock = Arc::new(Mutex::new(1.0e12));
    let c = clock.clone();
    let mut e = LookEngine::with_now(l.show, Box::new(move || *c.lock().unwrap()));
    assert!(e.exec(&json!({ "op": "fx", "space": "interview", "fx": "p", "on": true })).ok);
    let samples = |e: &LookEngine| (0..8).map(|_| {
        *clock.lock().unwrap() += 110.0;
        format!("{:?}", e.space("interview").get("bg-1").and_then(|o| o.get("intensity").copied()))
    }).collect::<std::collections::HashSet<_>>().len();
    assert!(samples(&e) > 1, "the effect runs");
    assert!(e.exec(&json!({ "op": "panic", "space": "interview", "on": true })).ok);
    assert_eq!(samples(&e), 1, "nothing flashes under SAFE");
    assert!(e.exec(&json!({ "op": "panic", "space": "interview", "on": false })).ok);
    assert!(samples(&e) > 1, "the effect is back");
}

// ---- the graph's waveform lanes ----

fn drawn(effect: Value) -> super::effects::preview::Preview {
    let show = load_with(json!({})).show;
    super::effects::preview::preview_of(&effect, &show, None, None).unwrap()
}

fn wave_of(n: usize, shape: &str) -> ColourWave {
    let colours: Vec<Value> = (0..n).map(|i| json!({ "hue": i * 90, "sat": 100 })).collect();
    ColourWave::from_settings(&json!({ "colours": colours, "shape": shape })).unwrap()
}

#[test]
fn a_two_colour_wave_is_the_intensity_waveform_between_its_colours() {
    use super::fx::shape_at;
    for (colour, intensity) in [("smooth", "sine"), ("linear", "triangle"), ("ramp", "ramp"), ("saw", "saw")] {
        let w = wave_of(2, colour);
        for i in 0..100 {
            let ph = i as f64 / 100.0;
            near(w.place(ph), shape_at(intensity, ph), 1e-9);
        }
    }
    // SQUARE is the same wave, starting on the first colour.
    for ph in [0.1, 0.4, 0.6, 0.9] {
        near(wave_of(2, "step").place(ph), 1.0 - shape_at("square", ph), 1e-9);
    }
}

#[test]
fn ramp_and_saw_run_first_to_last_and_jump_back() {
    let (ramp, saw) = (wave_of(3, "ramp"), wave_of(3, "saw"));
    for (cf, place, hue) in [(0.0, 0.0, 0.0), (0.5, 1.0, 90.0), (0.999_999, 2.0, 180.0), (1.0, 0.0, 0.0)] {
        near(ramp.place(cf), place, 0.001);
        near(ramp.at(cf).hue, hue, 0.01);
    }
    near(saw.at(0.0).hue, 180.0, 0.01);
    near(saw.at(0.999_999).hue, 0.0, 0.01);
    near(saw.at(-0.25).hue, ramp.at(0.25).hue, 0.01);
}

#[test]
fn a_colour_wave_draws_its_waveform_and_its_level_only_when_that_moves() {
    let wave = |colours: Value, shape: &str| drawn(json!({ "space": "interview", "generator": "colour_wave", "targets": ["bg-1", "bg-2"], "settings": { "colours": colours, "shape": shape } }));
    let two = wave(json!([{ "hue": 0, "sat": 100 }, { "hue": 240, "sat": 100 }]), "smooth");
    let lanes = &two.tracks[0].lanes;
    assert_eq!(lanes.iter().map(|l| l.param.as_str()).collect::<Vec<_>>(), ["colour"]);
    assert_eq!(lanes[0].stops.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["1", "2"]);
    let v: Vec<f64> = lanes[0].values.iter().map(|v| v.unwrap()).collect();
    near(v[0], 0.0, 1e-9);
    near(v[100], 1.0, 1e-9);
    // The height and the colour put out are one calculation: on a colour's line, the output is that colour.
    near(two.tracks[0].samples[100][1], 240.0, 0.01);
    assert!(!two.example);
    let round = wave(json!([{ "hue": 0, "sat": 100 }, { "hue": 120, "sat": 100 }, { "hue": 240, "sat": 100, "intensity": 20 }]), "linear");
    let lanes = &round.tracks[0].lanes;
    assert_eq!(lanes.iter().map(|l| l.param.as_str()).collect::<Vec<_>>(), ["colour", "intensity"]);
    assert_eq!(lanes[0].stops.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "1"]);
    assert!(lanes[0].round);
}

#[test]
fn a_wave_on_hue_or_white_temperature_draws_that_channel() {
    for (param, low, high) in [("hue", 0.0, 90.0), ("sat", 20.0, 80.0), ("cct", 3200.0, 5600.0)] {
        // A pulse with no targets is drawn on example fixtures.
        let p = drawn(json!({ "space": "interview", "generator": "pulse", "period": 2, "settings": { "param": param, "shape": "ramp", "low": low, "high": high } }));
        assert!(p.example);
        assert_eq!(p.tracks.len(), 4);
        let lane = &p.tracks[0].lanes[0];
        assert_eq!((p.tracks[0].lanes.len(), lane.param.as_str()), (1, param));
        near(lane.values[0].unwrap(), low, 0.01);
        assert!(lane.values[199].unwrap() > low + (high - low) * 0.95, "{param}");
        assert!(p.tracks[0].samples.windows(2).any(|w| w[0][1..] != w[1][1..]), "{param}: the light shows no colour change");
    }
}

#[test]
fn a_chase_draws_its_steps_and_its_level() {
    let steps = json!([{ "intensity": 100, "hue": 0, "sat": 100 }, { "intensity": 100, "hue": 220, "sat": 85 }, { "intensity": 20, "weight": 0.5 }]);
    for targets in [json!(["bg-1"]), json!([])] {
        let p = drawn(json!({ "space": "interview", "generator": "chase", "targets": targets, "period": 1.25, "settings": { "steps": steps, "fade": 20 } }));
        let lanes = &p.tracks[0].lanes;
        assert_eq!(lanes.iter().map(|l| l.param.as_str()).collect::<Vec<_>>(), ["colour", "intensity"]);
        assert_eq!(lanes[0].stops.len(), 3);
        near(lanes[0].stops[1].colour.unwrap()[0], 220.0, 0.01);
        assert!(lanes[0].values.iter().all(|v| v.is_some()), "once it repeats, each step comes from the last");
        near(lanes[0].values[0].unwrap(), 2.0, 1e-9);
        near(lanes[0].values[60].unwrap(), 0.0, 1e-9);
        near(lanes[0].values[140].unwrap(), 1.0, 1e-9);
        assert_eq!(p.repeats, Some(1));
    }
    let l = load_with(json!({ "c": { "space": "interview", "generator": "chase", "targets": ["bg-1"], "settings": { "steps": steps, "fade": 20 } } }));
    assert!(preview(&l.show, &l.show.effects["c"], Some(0.0), None).tracks[0].lanes[0].values[0].is_none(), "its first step comes up from the look");
    let level = drawn(json!({ "space": "interview", "generator": "chase", "settings": { "steps": [{ "intensity": 100, "hue": 220, "sat": 85 }, { "intensity": 20, "hue": 220, "sat": 85 }] } }));
    assert_eq!(level.tracks[0].lanes.iter().map(|l| l.param.as_str()).collect::<Vec<_>>(), ["intensity"]);
    // A palette step shows the palette's colour on the examples too.
    let palette = drawn(json!({ "space": "interview", "generator": "chase", "settings": { "steps": [{ "preset": "bg-blue", "intensity": 100 }, { "hue": 0, "sat": 100 }] } }));
    assert!(palette.tracks[0].samples[80][2] > 20.0, "{:?}", palette.tracks[0].samples[80]);
}

#[test]
fn every_template_draws_with_no_targets() {
    let show = load_with(json!({})).show;
    for (id, t) in super::demos::fx_templates().as_object().unwrap() {
        let mut e = t.clone();
        e["space"] = json!("interview");
        let p = super::effects::preview::preview_of(&e, &show, None, None).unwrap_or_else(|m| panic!("{id}: {m}"));
        assert!(p.example && p.tracks.len() == 4, "{id}");
        assert!(p.tracks.iter().all(|t| !t.lanes.is_empty() && t.lanes.iter().all(|l| l.values.len() == t.samples.len() && l.hi > l.lo)), "{id}");
    }
}

#[test]
fn punch_hits_carry_the_number_of_their_colour() {
    let p = drawn(json!({ "space": "interview", "generator": "colour_punch", "targets": ["bg-1"], "settings": { "colours": [{ "hue": 0, "sat": 100 }, { "hue": 240, "sat": 100 }], "hits": 3 } }));
    let hits: Vec<&str> = p.tracks[0].lanes[0].hits.iter().map(|h| h.1.as_str()).collect();
    assert_eq!(hits, ["1", "2", "1"]);
    let i = p.tracks[0].lanes[0].hits[1].0;
    near(p.tracks[0].samples[i][1], 240.0, 0.01);
}

/// What a running effect reports is where its graph has to stand: every generator's drawing, taken at the reported
/// cycle, is what the engine puts out then, in the first pass and long after.
#[test]
fn the_graph_at_the_reported_cycle_is_the_live_output() {
    let hue = |h: i32| json!({ "hue": h, "sat": 100 });
    let mut effects = json!({
        "w": { "generator": "colour_wave", "period": 3, "settings": { "colours": [hue(0), hue(120), hue(240)], "shape": "ramp" } },
        "p": { "generator": "colour_punch", "settings": { "colours": [hue(0), hue(240)], "hits": 0 } },
        "h": { "generator": "pulse", "period": 3, "settings": { "param": "hue", "shape": "triangle", "low": 10, "high": 200 } },
        "c": { "generator": "chase", "period": 2, "settings": { "steps": [{ "intensity": 100, "hue": 0, "sat": 100 }, { "intensity": 40, "hue": 220, "sat": 85 }], "fade": 40 } },
        "r": { "generator": "random", "period": 1, "settings": { "param": "hue", "low": 0, "high": 300, "smooth": 50 } },
        "t": { "generator": "tv", "settings": { "colour": 80 } },
    });
    for e in effects.as_object_mut().unwrap().values_mut() {
        e["space"] = json!("interview");
        e["targets"] = json!(["bg-1", "bg-2"]);
    }
    let (clock, mut eng) = rig_with(effects.clone());
    for (n, id) in ["w", "p", "h", "c", "r", "t"].into_iter().enumerate() {
        let t0 = 200_000.0 * (n + 1) as f64;
        clock.at(t0 - 100_000.0);
        eng.exec(&json!({ "op": "fx", "space": "interview", "fx": "all", "on": false }));
        clock.at(t0);
        take(&mut eng, id);
        // A punch in its hold: while it fades, what shows depends on the look under it, and the graph assumes white.
        for ms in if id == "p" { [150.0, 5_150.0, 62_150.0] } else { [700.0, 5_300.0, 61_900.0] } {
            clock.at(t0 + ms);
            let status = eng.status(None);
            let row = status["interview"]["bus"].as_array().unwrap().iter().find(|o| o["recipe"] == id).cloned().unwrap_or_else(|| panic!("{id} at {ms}"));
            let cycles = row["cycles"].as_f64().unwrap();
            let show = &eng.show;
            let first = preview(show, &show.effects[id], Some(0.0), None);
            let page = (cycles / first.cycles).floor();
            let page = first.repeats.map_or(page, |r| page.min(r as f64));
            let p = preview(show, &show.effects[id], Some(page * first.cycles), None);
            let share = (cycles / first.cycles).fract();
            let i = ((share * p.tracks[1].samples.len() as f64).round() as usize).min(p.tracks[1].samples.len() - 1);
            let live = eng.space("interview")["bg-2"].clone();
            let near_by = |n: usize, key: &str| p.tracks[1].samples[i.saturating_sub(1)..=(i + 1).min(p.tracks[1].samples.len() - 1)].iter().map(|s| (s[n] - live[key]).abs()).fold(f64::MAX, f64::min);
            assert!(near_by(1, "hue") < 4.0, "{id} at {ms} ms: hue {} is not on the graph near {:?}", live["hue"], p.tracks[1].samples[i]);
        }
    }
}

/// The panel's fields go by these limits, so the engine has to take each end of them and refuse just past it.
#[test]
fn the_limits_sent_to_the_panel_are_the_ones_the_engine_checks() {
    let l = super::effects::limits::json();
    let show = load_with(json!({})).show;
    let refused = |generator: &str, key: &str, common: bool, v: f64| {
        let mut e = json!({ "space": "interview", "generator": generator, "targets": ["bg-1"], "settings": { "colours": [{ "hue": 0, "sat": 100 }, { "hue": 90, "sat": 100 }], "steps": [{ "intensity": 100 }] } });
        let v = if v.fract() == 0.0 && v.abs() < 1e15 { json!(v as i64) } else { json!(v) };
        if common { e[key] = v } else { e["settings"][key] = v }
        super::effects::preview::preview_of(&e, &show, None, None).err()
    };
    let check = |generator: &str, key: &str, common: bool, limit: &Value| {
        let (min, max, above, whole) = (limit["min"].as_f64().unwrap(), limit["max"].as_f64(), limit["above"] == true, limit["whole"] == true);
        let by = if whole { 1.0 } else { 0.001 };
        for ok in [Some(if above { min + 0.5 } else { min }), max].into_iter().flatten() {
            assert_eq!(refused(generator, key, common, ok), None, "{generator} {key} {ok}");
        }
        for bad in [Some(if above { min } else { min - by }), max.map(|m| m + by)].into_iter().flatten() {
            assert!(refused(generator, key, common, bad).is_some(), "{generator} {key} took {bad}");
        }
    };
    for (key, limit) in l["common"].as_object().unwrap() {
        // A library number is checked when the show loads.
        if key != "number" { check("colour_wave", key, true, limit); }
    }
    check("pulse", "spread", true, &l["common"]["spread"]);
    for (generator, list) in l["settings"].as_object().unwrap() {
        for (key, limit) in list.as_object().unwrap() { check(generator, key, false, limit); }
    }
    let none = json!({ "attack": 0, "hold": 0, "decay": 0, "gap": 0.019, "colours": [{ "hue": 0, "sat": 100 }] });
    let e = json!({ "space": "interview", "generator": "colour_punch", "settings": none });
    assert!(super::effects::preview::preview_of(&e, &show, None, None).is_err());
}

// ---- which channels, in which order ----

/// A show with `n` colour fixtures, 1 to n, with a white one after every fourth, all placed right to left on the plan.
fn rig_of(n: usize) -> Show {
    let mut doc = sample_doc();
    for u in 20..=20 + n / 100 {
        doc["spaces"]["interview"]["universes"][u.to_string()] = json!({ "priority": 150 });
    }
    let (colour, white) = (doc["fixtures"]["bg-1"].clone(), doc["fixtures"]["back-l"].clone());
    for i in 1..=n {
        let mut f = if i % 5 == 0 { white.clone() } else { colour.clone() };
        f["label"] = json!(format!("CH {i}"));
        f["universe"] = json!(20 + i / 100);
        f["address"] = json!(1 + (i % 100) * 5);
        f["map"] = json!({ "x": 100.0 - i as f64 * 100.0 / (n + 1) as f64, "y": 50 });
        doc["fixtures"][i.to_string()] = f;
    }
    let l = load_show(doc);
    assert!(l.errors.is_empty(), "{:?}", &l.errors[..l.errors.len().min(3)]);
    l.show
}

fn compiled(show: &Show, effect: &Value) -> super::effects::EffectDef {
    let (mut e, mut w) = (vec![], vec![]);
    super::effects::compile("x", effect, show, &mut e, &mut w).unwrap_or_else(|| panic!("{e:?}"))
}

fn wave_on(targets: Vec<String>, more: Value) -> Value {
    let mut e = json!({ "space": "interview", "generator": "colour_wave", "period": 4, "targets": targets,
        "settings": { "colours": [{ "hue": 0, "sat": 100 }, { "hue": 240, "sat": 100 }] } });
    for (k, v) in more.as_object().unwrap() {
        e[k] = v.clone();
    }
    e
}

fn ids(list: std::ops::RangeInclusive<usize>) -> Vec<String> {
    list.map(|i| i.to_string()).collect()
}

#[test]
fn a_fixture_that_cannot_do_it_keeps_its_place_until_gaps_are_closed() {
    let show = rig_of(10);
    let old = compiled(&show, &wave_on(ids(1..=10), json!({})));
    near(old.pos["6"], 0.5, 1e-9);
    assert_eq!(old.fixtures.len(), 10, "a saved effect stays as it was");
    let closed = compiled(&show, &wave_on(ids(1..=10), json!({ "gaps": false })));
    assert_eq!(closed.fixtures, ["1", "2", "3", "4", "6", "7", "8", "9"]);
    near(closed.pos["6"], 0.5, 1e-9);
    near(closed.pos["9"], 7.0 / 8.0, 1e-9);
    // The same for the ones the recipe compiler makes.
    let hue = json!({ "space": "interview", "generator": "pulse", "targets": ids(1..=10), "gaps": false, "settings": { "param": "hue", "low": 0, "high": 360 } });
    assert_eq!(compiled(&show, &hue).listed(), ["1", "2", "3", "4", "6", "7", "8", "9"]);
    // Nothing it works on: it loads, and puts nothing out.
    assert_eq!(compiled(&show, &wave_on(vec!["5".into(), "10".into()], json!({ "gaps": false }))).listed(), ["5", "10"]);
}

#[test]
fn sort_is_by_channel_or_by_place_on_the_stage() {
    let show = rig_of(12);
    let mixed: Vec<String> = ["11", "2", "7", "bg-1"].map(String::from).to_vec();
    let of = |sort: &str| compiled(&show, &wave_on(mixed.clone(), json!({ "sort": sort }))).listed().to_vec();
    assert_eq!(of("pick"), mixed);
    let address = show.fixtures["bg-1"].address as f64;
    let mut by_number: Vec<(f64, &str)> = vec![(11.0, "11"), (2.0, "2"), (7.0, "7"), (address, "bg-1")];
    by_number.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(of("channel"), by_number.iter().map(|x| x.1).collect::<Vec<_>>());
    assert_eq!(of("stage"), ["11", "7", "2", "bg-1"], "left to right, then what is not on the plan");
    let (mut e, mut w) = (vec![], vec![]);
    assert!(super::effects::compile("x", &wave_on(mixed, json!({ "sort": "size", "gaps": 1 })), &show, &mut e, &mut w).is_none());
    assert_eq!(e.len(), 2, "{e:?}");
}

#[test]
fn a_hundred_channels_are_all_in_the_map() {
    use super::effects::preview::{preview_of, MAP_CELLS, SAMPLES, WAVES};
    let show = rig_of(130);
    let kinds = [
        wave_on(ids(1..=130), json!({ "order": "out" })),
        json!({ "space": "interview", "generator": "pulse", "period": 2, "targets": ids(1..=130), "settings": { "param": "intensity", "shape": "sine", "low": 0, "high": 100 } }),
        json!({ "space": "interview", "generator": "chase", "period": 2, "targets": ids(1..=130), "settings": { "fade": 20, "steps": [{ "intensity": 100, "hue": 0, "sat": 100 }, { "intensity": 10, "hue": 240, "sat": 100 }] } }),
        json!({ "space": "interview", "generator": "fire", "targets": ids(1..=130), "settings": { "amount": 60 } }),
    ];
    for e in kinds {
        let g = e["generator"].clone();
        let p = preview_of(&e, &show, None, Some("77")).unwrap();
        let m = p.map.as_ref().expect("a map");
        let rgb = crate::util::b64_decode(&m.rgb);
        assert_eq!((m.each, p.line.len(), rgb.len()), (1, p.of, p.of * MAP_CELLS * 3), "{g}");
        assert_eq!(p.of + p.skipped.len(), 130, "{g}");
        assert_eq!(p.skipped.contains(&"5".to_string()), g == "colour_wave", "{g}");
        assert_eq!(p.tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["77"], "{g}: the open channel");
        // Its row is its own waveform.
        let row = p.line.iter().position(|f| f == "77").unwrap() * MAP_CELLS * 3;
        for c in (0..MAP_CELLS).step_by(9) {
            let s = p.tracks[0].samples[c * SAMPLES / MAP_CELLS];
            let level = if g == "colour_wave" { 1.0 } else { s[0] / 100.0 };
            let top = *rgb[row + c * 3..row + c * 3 + 3].iter().max().unwrap() as f64;
            near(top, 255.0 * level, 1.0);
        }
        // In the order the spread runs.
        let def = compiled(&show, &e);
        assert!(p.line.windows(2).all(|w| def.pos[&w[0]] <= def.pos[&w[1]]), "{g}");
        // A channel it is not on falls back to the first.
        assert_eq!(preview_of(&e, &show, None, Some("bg-1")).unwrap().tracks[0].id, p.line[0], "{g}");
    }
    // Few enough for a waveform each: no map.
    let few = preview_of(&wave_on(ids(1..=5), json!({})), &show, None, Some("3")).unwrap();
    assert_eq!((few.tracks.len(), few.map.is_none(), few.skipped), (WAVES, true, vec!["5".to_string()]));
}

#[test]
fn a_very_long_list_is_thinned_in_the_map() {
    use super::effects::preview::{preview_of, MAP_CELLS, MAP_ROWS};
    let show = rig_of(1500);
    let p = preview_of(&wave_on(ids(1..=1500), json!({})), &show, None, None).unwrap();
    let m = p.map.unwrap();
    let rows = crate::util::b64_decode(&m.rgb).len() / 3 / MAP_CELLS;
    assert!(rows <= MAP_ROWS && rows * m.each >= p.of, "{rows} rows of {} for {}", m.each, p.of);
}
