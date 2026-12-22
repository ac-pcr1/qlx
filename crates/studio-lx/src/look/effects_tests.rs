//! The effect engine: generators, the show section, running on the bus and the preview.

use serde_json::{json, Value};

use super::effects::mix::{mix, Blend, Colour};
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
