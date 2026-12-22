//! The effect engine: generators, the show section, running on the bus and the preview.

use serde_json::{json, Value};

use super::effects::{mix, Blend, Colour, ColourPunch, ColourWave, WaveShape};
use super::resolve::SpaceState;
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
    doc["effects"] = effects;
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
