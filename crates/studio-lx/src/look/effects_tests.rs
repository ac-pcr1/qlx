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
        let p = preview(&l.show, def);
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
    let p = preview(&l.show, &l.show.effects["team-punch"]);
    near(p.window, 3.0, 1e-9);
    assert_eq!((p.tracks.len(), p.tracks[0].samples.len()), (1, 200));
    let w = preview(&l.show, &l.show.effects["wide"]);
    near(w.window, 6.0, 1e-9);
    assert_eq!(w.tracks.len(), 3, "only the three colour fixtures can show colour");
    let b = preview(&l.show, &l.show.effects["bare"]);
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
        let p = preview(&l.show, &l.show.effects["x"]);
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
        let p = preview(&l.show, &l.show.effects["x"]);
        near(p.window, window, 1e-9);
        assert_eq!(p.tracks.len(), 2, "{name}");
        assert!(p.tracks[0].samples.iter().any(|s| (s[0] - p.tracks[0].samples[0][0]).abs() > 1.0), "{name} graph is flat");
        // No targets yet: example places, so the pattern can be seen while setting up.
        let l = load_with(json!({ "x": { "space": "interview", "generator": name } }));
        assert_eq!(preview(&l.show, &l.show.effects["x"]).tracks.len(), 4, "{name}");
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
        assert!(preview(&l.show, &l.show.effects["x"]).tracks.iter().any(|t| (t.samples[5][1] - 120.0).abs() < 0.001));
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
