//! Parity tests against Node `test/look-engine.test.js` (core slice).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;

use serde_json::json;

use super::engine::LookEngine;
use super::output::all_frames;
use super::params::lerp_param;
use super::profile::{bicolour_split, kelvin_rgb, norm_mode, render_fixture, Bicolour, RenderValues};
use super::show::{load_show, load_show_file};

fn sample_path() -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("../../test/fixtures/sample-show.qlx.json");
    p
}

fn load_sample() -> super::show::Show {
    let loaded = load_show_file(sample_path()).expect("read sample show");
    assert!(
        loaded.errors.is_empty(),
        "sample show errors: {:?}",
        loaded.errors
    );
    loaded.show
}

struct Clock {
    t: Arc<Mutex<f64>>,
}

impl Clock {
    fn new() -> Self {
        Self {
            t: Arc::new(Mutex::new(1_000_000.0)),
        }
    }
    fn at(&self, ms: f64) {
        *self.t.lock().unwrap() = 1_000_000.0 + ms;
    }
    fn engine(&self, show: super::show::Show) -> LookEngine {
        let t = Arc::clone(&self.t);
        LookEngine::with_now(show, Box::new(move || *t.lock().unwrap()))
    }
}

fn dmx(e: &LookEngine, space: &str, u: u16) -> Vec<u8> {
    let frames = all_frames(&e.show, &e.resolved(None));
    frames[space][&u].clone()
}

#[test]
fn profile_bits_ranges_invert_fixed() {
    let raw = json!({
        "footprint": 5,
        "slots": [
            { "param": "intensity", "ch": 1, "bits": 16 },
            { "param": "cct", "ch": 3, "min": 2700, "max": 6500 },
            { "param": "zoom", "ch": 4, "invert": true },
            { "param": "fan", "ch": 5, "fixed": 17 }
        ]
    });
    let (mode, errs) = norm_mode(&raw, "mode");
    assert!(errs.is_empty(), "{errs:?}");
    let mode = mode.unwrap();
    let mut d = vec![0u8; 512];
    let mut v = RenderValues::default();
    v.values.insert("intensity".into(), 50.0);
    v.values.insert("cct".into(), 4600.0);
    v.values.insert("zoom".into(), 25.0);
    render_fixture(&mode, &v, &mut d, 11);
    assert_eq!(&d[10..15], &[0x80, 0x00, 128, 191, 17]);
    v.values.insert("intensity".into(), 100.0);
    v.values.insert("cct".into(), 9000.0);
    render_fixture(&mode, &v, &mut d, 11);
    assert_eq!(&d[10..13], &[255, 255, 255]);
}

#[test]
fn profile_bicolour_mireds_full_output() {
    let bi = Bicolour {
        warm: 3200.0,
        cool: 5600.0,
    };
    let (w, c) = bicolour_split(&bi, 3200.0, 80.0);
    assert!((w - 80.0).abs() < 1e-9 && c.abs() < 1e-9);
    let (w, c) = bicolour_split(&bi, 5600.0, 80.0);
    assert!(w.abs() < 1e-9 && (c - 80.0).abs() < 1e-9);
    let mid = 1e6 / ((1e6 / 3200.0 + 1e6 / 5600.0) / 2.0);
    let (w, c) = bicolour_split(&bi, mid, 80.0);
    assert!((w - 80.0).abs() < 0.01);
    assert!((c - 80.0).abs() < 0.01);
}

#[test]
fn profile_rgbw_virtual_intensity() {
    let raw = json!({
        "footprint": 4,
        "slots": [
            { "param": "red", "ch": 1 },
            { "param": "green", "ch": 2 },
            { "param": "blue", "ch": 3 },
            { "param": "white", "ch": 4 }
        ]
    });
    let (mode, _) = norm_mode(&raw, "mode");
    let mode = mode.unwrap();
    let mut d = vec![0u8; 512];
    let mut v = RenderValues {
        cm: Some("hs".into()),
        ..Default::default()
    };
    v.values.insert("intensity".into(), 100.0);
    v.values.insert("hue".into(), 0.0);
    v.values.insert("sat".into(), 100.0);
    render_fixture(&mode, &v, &mut d, 1);
    assert_eq!(&d[0..4], &[255, 0, 0, 0]);

    v.values.insert("intensity".into(), 50.0);
    v.values.insert("sat".into(), 0.0);
    render_fixture(&mode, &v, &mut d, 1);
    assert_eq!(&d[0..4], &[0, 0, 0, 128]);

    v.cm = Some("cct".into());
    v.values.insert("intensity".into(), 100.0);
    v.values.insert("cct".into(), 3000.0);
    render_fixture(&mode, &v, &mut d, 1);
    assert!(d[0] > d[2], "warm white has more red than blue");

    v.cm = Some("emit".into());
    v.values.insert("red".into(), 10.0);
    v.values.insert("green".into(), 20.0);
    v.values.insert("blue".into(), 30.0);
    v.values.insert("white".into(), 40.0);
    render_fixture(&mode, &v, &mut d, 1);
    assert_eq!(&d[0..4], &[26, 51, 77, 102]);

    let k = kelvin_rgb(6600.0);
    let rounded: Vec<i32> = k.iter().map(|v| (v * 100.0).round() as i32).collect();
    assert_eq!(rounded, vec![100, 100, 100]);
}

#[test]
fn golden_dmx_day_interview() {
    let clock = Clock::new();
    let mut e = clock.engine(load_sample());
    e.exec(&json!({ "op": "fire", "space": "interview", "look": "day" }));
    clock.at(10_000.0);
    let u = dmx(&e, "interview", 6);
    assert_eq!(&u[0..10], &[191, 255, 195, 176, 163, 195, 0, 102, 179, 179]);
    assert_eq!(u[99], 0, "work light off");
    assert_eq!(u[10..20].iter().map(|&b| b as u32).sum::<u32>(), 0);
}

#[test]
fn base_looks_absolute_unset_goes_home() {
    let text = std::fs::read_to_string(sample_path()).unwrap();
    let mut raw: serde_json::Value = serde_json::from_str(&text).unwrap();
    raw["looks"]["keysonly"] = json!({
        "space": "interview",
        "set": { "keys": { "intensity": 50 } }
    });
    let loaded = load_show(raw);
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
    let clock = Clock::new();
    let mut e = clock.engine(loaded.show);
    e.exec(&json!({ "op": "fire", "look": "day" }));
    clock.at(10_000.0);
    assert!((e.space("interview")["back-l"]["intensity"] - 70.0).abs() < 0.01);
    e.exec(&json!({ "op": "fire", "look": "keysonly" }));
    clock.at(20_000.0);
    assert!(
        (e.space("interview")["back-l"]["intensity"] - 0.0).abs() < 0.01,
        "backs went home"
    );
    assert!((e.space("interview")["key-l"]["cct"] - 5600.0).abs() < 0.01);
}

#[test]
fn fades_class_time_cct_mireds_refire() {
    let clock = Clock::new();
    let show = load_sample();
    let mut e = clock.engine(show);
    e.exec(&json!({ "op": "fire", "look": "day" }));
    clock.at(1500.0);
    let back = e.space("interview")["back-l"]["intensity"];
    assert!((back - 35.0).abs() < 0.01, "halfway to 70, got {back}");
    clock.at(10_000.0);
    e.exec(&json!({ "op": "fire", "look": "night" }));
    clock.at(12_000.0);
    let s = e.space("interview");
    assert!((s["back-l"]["intensity"] - (70.0 - 10.0 * 0.5)).abs() < 0.01);
    assert!((s["bg-1"]["intensity"] - 60.0).abs() < 0.01);
    let cct = s["key-l"]["cct"];
    let expect = lerp_param("cct", 5600.0, 3600.0, 0.5);
    assert!((cct - expect).abs() < 0.01);
    clock.at(13_000.0);
    let before = dmx(&e, "interview", 6);
    e.exec(&json!({ "op": "fire", "look": "day" }));
    let after = dmx(&e, "interview", 6);
    assert_eq!(before, after, "re-fire mid-fade must not jump");
}

#[test]
fn take_idempotent() {
    let clock = Clock::new();
    let mut e = clock.engine(load_sample());
    e.exec(&json!({ "op": "fire", "look": "night" }));
    clock.at(10_000.0);
    let a = dmx(&e, "interview", 6);
    e.exec(&json!({ "op": "fire", "look": "day" }));
    clock.at(11_000.0);
    e.exec(&json!({ "op": "fire", "look": "night" }));
    clock.at(30_000.0);
    assert_eq!(dmx(&e, "interview", 6), a);
}

#[test]
fn command_fade_override() {
    let clock = Clock::new();
    let mut e = clock.engine(load_sample());
    e.exec(&json!({ "op": "fire", "look": "day", "fade": 0 }));
    assert!((e.space("interview")["back-l"]["intensity"] - 70.0).abs() < 0.01);
    e.exec(&json!({ "op": "fire", "look": "night", "fade": 10 }));
    clock.at(5000.0);
    assert!((e.space("interview")["back-l"]["intensity"] - 65.0).abs() < 0.01);
}

#[test]
fn looks_follow_presets() {
    let text = std::fs::read_to_string(sample_path()).unwrap();
    let mut raw: serde_json::Value = serde_json::from_str(&text).unwrap();
    raw["presets"]["key-day"]["values"]["keys"]["intensity"] = json!(40);
    let loaded = load_show(raw);
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
    let clock = Clock::new();
    let mut e = clock.engine(loaded.show);
    e.exec(&json!({ "op": "fire", "look": "day" }));
    clock.at(10_000.0);
    assert!((e.space("interview")["key-l"]["intensity"] - 40.0).abs() < 0.01);
}

#[test]
fn gm_and_safe() {
    let clock = Clock::new();
    let mut e = clock.engine(load_sample());
    e.exec(&json!({ "op": "fire", "look": "day", "fade": 0 }));
    e.exec(&json!({ "op": "gm", "space": "interview", "level": 50 }));
    let i = e.space("interview")["back-l"]["intensity"];
    assert!((i - 35.0).abs() < 0.01, "GM 50 → intensity {i}");
    e.exec(&json!({ "op": "panic", "space": "interview" }));
    assert!((e.space("interview")["work"]["intensity"] - 100.0).abs() < 0.01);
}

#[test]
fn a_take_fades_from_manual_levels_instead_of_dropping_them() {
    let (clock, mut e) = { let c = Clock::new(); let e = c.engine(load_sample()); (c, e) };
    let level = |e: &LookEngine| e.space("interview")["back-l"]["intensity"];
    let set = |e: &mut LookEngine, layer: &str| {
        let r = e.exec(&json!({ "op": "set", "space": "interview", "layer": layer, "targets": ["fix:back-l"], "values": { "intensity": 80 } }));
        assert!(r.ok, "{}", r.message);
    };
    // over a dark stage: the take must start from the 80 on stage, not from 0
    set(&mut e, "manual");
    assert!((level(&e) - 80.0).abs() < 0.01);
    e.exec(&json!({ "op": "fire", "look": "day", "fade": 4 }));
    assert!((level(&e) - 80.0).abs() < 0.01, "first frame of the take: {}", level(&e));
    clock.at(2000.0);
    assert!((level(&e) - 75.0).abs() < 0.01, "half way to 70: {}", level(&e));
    clock.at(10_000.0);
    assert!((level(&e) - 70.0).abs() < 0.01);
    // RELEASE fades both hand layers out with the look
    set(&mut e, "manual");
    set(&mut e, "programmer");
    e.exec(&json!({ "op": "release", "space": "interview" }));
    assert!((level(&e) - 80.0).abs() < 0.01, "first frame of the release: {}", level(&e));
    clock.at(60_000.0);
    assert!(level(&e).abs() < 0.01);
    // on air the programmer is not on stage, so it is not what the release fades from
    e.exec(&json!({ "op": "onair", "space": "interview", "on": true }));
    set(&mut e, "programmer");
    e.exec(&json!({ "op": "release", "space": "interview" }));
    assert!(level(&e).abs() < 0.01);
}

#[test]
fn talent_trims_leave_with_the_fade() {
    for op in ["fire", "back", "release"] {
        let clock = Clock::new();
        let mut e = clock.engine(load_sample());
        e.exec(&json!({ "op": "fire", "look": "night", "fade": 0 }));
        e.exec(&json!({ "op": "fire", "look": "day", "fade": 0 }));
        let plain = dmx(&e, "interview", 6);
        assert!(e.exec(&json!({ "op": "talent", "space": "interview", "position": "desk_a", "person": "jane" })).ok);
        let before = dmx(&e, "interview", 6);
        assert_ne!(before, plain);
        e.exec(&json!({ "op": op, "look": "night", "space": "interview", "fade": 4 }));
        assert_eq!(dmx(&e, "interview", 6), before, "{op}: first frame");
        assert!(e.runtime.spaces["interview"].talent_assign.is_empty());
    }
}

#[test]
fn an_overlay_let_go_by_a_take_fades_the_same_on_the_other_copy() {
    let clock = Clock::new();
    let mut a = clock.engine(load_sample());
    a.exec(&json!({ "op": "overlay", "overlay": "bg-red", "on": true }));
    clock.at(20_000.0);
    a.exec(&json!({ "op": "fire", "look": "day", "fade": 30 }));
    clock.at(30_000.0);
    let mut b = clock.engine(load_sample());
    assert!(b.load_state(&a.state_json(), true));
    assert_eq!(dmx(&b, "interview", 6), dmx(&a, "interview", 6));
}

#[test]
fn a_clock_set_back_does_not_bring_the_old_look_back() {
    let clock = Clock::new();
    let mut e = clock.engine(load_sample());
    e.exec(&json!({ "op": "fire", "look": "day", "fade": 0 }));
    clock.at(100_000.0);
    e.exec(&json!({ "op": "fire", "look": "night", "fade": 2 }));
    e.exec(&json!({ "op": "gm", "space": "interview", "level": 50, "time": 1 }));
    clock.at(110_000.0);
    e.tick(None);
    let night = dmx(&e, "interview", 6);
    clock.at(50_000.0); // NTP steps the clock back 60 s
    e.tick(None);
    assert_eq!(dmx(&e, "interview", 6), night, "still NIGHT at GM 50");
    // a fade under way carries on
    e.exec(&json!({ "op": "fire", "look": "day", "fade": 4 }));
    clock.at(52_000.0);
    e.tick(None);
    let half = dmx(&e, "interview", 6);
    clock.at(20_000.0);
    e.tick(None);
    assert_eq!(dmx(&e, "interview", 6), half);
    clock.at(22_100.0);
    e.tick(None);
    clock.at(22_100.0 + 60_000.0);
    let day = dmx(&e, "interview", 6);
    // a restart with the clock behind the saved state
    clock.at(-500_000.0);
    let mut b = clock.engine(load_sample());
    b.load_state(&e.state_json(), false);
    b.tick(None);
    assert_eq!(dmx(&b, "interview", 6), day);
}

// silence unused imports in some rustc versions
#[allow(dead_code)]
fn _keep() {
    let _ = Rc::new(Cell::new(0));
}
