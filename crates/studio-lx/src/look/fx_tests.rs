//! FX wave / chase / random parity tests (Node `test/look-fx.test.js` core).

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::engine::LookEngine;
use super::fx::{hash01, hash32, shape_at};
use super::show::{load_show, load_show_file};

const T0: f64 = 1_000_000.0;

struct Clock {
    t: Arc<Mutex<f64>>,
}
impl Clock {
    fn new() -> Self {
        Self {
            t: Arc::new(Mutex::new(T0)),
        }
    }
    fn at(&self, ms: f64) {
        *self.t.lock().unwrap() = T0 + ms;
    }
    fn engine(&self, show: super::show::Show) -> LookEngine {
        let t = Arc::clone(&self.t);
        LookEngine::with_now(show, Box::new(move || *t.lock().unwrap()))
    }
}

fn sample_path() -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("../../test/fixtures/sample-show.qlx.json");
    p
}

fn load_sample() -> super::show::Show {
    let loaded = load_show_file(sample_path()).expect("sample");
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
    loaded.show
}

fn day_rig() -> (Clock, LookEngine) {
    let clock = Clock::new();
    let mut e = clock.engine(load_sample());
    e.exec(&json!({ "op": "fire", "look": "day" }));
    clock.at(10_000.0);
    (clock, e)
}

fn val(e: &LookEngine, f: &str, p: &str) -> f64 {
    e.space("interview")[f][p]
}

fn near(a: f64, b: f64, eps: f64) {
    assert!(
        (a - b).abs() <= eps,
        "{a} is not {b} (+/- {eps})"
    );
}

#[test]
fn sample_compiles_five_fx() {
    let show = load_sample();
    assert_eq!(show.fx.len(), 5);
    for id in ["back-pulse", "bg-rainbow", "bg-wipe", "bg-flicker", "win"] {
        assert!(show.fx.contains_key(id), "missing {id}");
    }
    assert_eq!(show.fx["back-pulse"].type_, "wave");
    assert_eq!(show.fx["bg-wipe"].type_, "chase");
    assert_eq!(show.fx["bg-flicker"].type_, "random");
}

#[test]
fn wave_shapes() {
    near(shape_at("sine", 0.0), 0.0, 1e-12);
    near(shape_at("sine", 0.5), 1.0, 1e-12);
    near(shape_at("sine", 0.25), 0.5, 1e-9);
    assert_eq!(shape_at("square", 0.2), 1.0);
    assert_eq!(shape_at("square", 0.7), 0.0);
    near(shape_at("triangle", 0.25), 0.5, 1e-12);
    near(shape_at("ramp", 0.3), 0.3, 1e-12);
    near(shape_at("saw", 0.3), 0.7, 1e-12);
}

#[test]
fn hash32_matches_node() {
    assert_eq!(hash32(&[7, 0, 1]), 84711855);
    assert_eq!(hash32(&[7, 1, 2]), 2328427313);
    assert_eq!(hash32(&[1, 0, 0]), 3884084642);
    let h = hash01(&[7, 0, 1]);
    assert!(h >= 0.0 && h < 1.0);
}

#[test]
fn wave_back_pulse_spread_sine() {
    let (clock, mut e) = day_rig();
    let r = e.exec(&json!({ "op": "fx", "fx": "back-pulse", "on": true }));
    assert_eq!(r.message, "FX BACK PULSE ON");
    clock.at(11_000.0);
    near(val(&e, "back-l", "intensity"), 90.0, 0.01);
    near(val(&e, "back-r", "intensity"), 50.0, 0.01);
    clock.at(12_000.0);
    near(val(&e, "back-l", "intensity"), 50.0, 0.01);
    near(val(&e, "back-r", "intensity"), 90.0, 0.01);
    clock.at(12_500.0);
    near(val(&e, "back-l", "intensity"), 70.0, 0.01);
    near(val(&e, "back-r", "intensity"), 70.0, 0.01);
    near(val(&e, "key-l", "intensity"), 75.0, 0.01);
}

#[test]
fn wave_fade_in_and_absolute_hue() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "back-pulse", "on": true }));
    near(val(&e, "back-l", "intensity"), 70.0, 0.01);
    clock.at(10_500.0);
    let st = e.status(None);
    let fx0 = &st["interview"]["fx"].as_array().unwrap()[0];
    assert_eq!(fx0["level"], 50);

    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "bg-rainbow", "on": true }));
    clock.at(13_000.0);
    near(val(&e, "bg-1", "hue"), 180.0, 0.01);
    near(val(&e, "bg-2", "hue"), 60.0, 0.01);
    near(val(&e, "bg-3", "hue"), 300.0, 0.01);
}

#[test]
fn chase_bg_wipe_advances() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "bg-wipe", "on": true }));
    let st = e.status(None);
    assert_eq!(st["interview"]["fx"][0]["hz"], 1.0);
    clock.at(10_400.0);
    near(val(&e, "bg-1", "intensity"), 100.0, 0.01);
    clock.at(10_900.0);
    near(val(&e, "bg-1", "intensity"), 0.0, 0.01);
    clock.at(11_400.0);
    near(val(&e, "bg-1", "intensity"), 100.0, 0.01);
}

#[test]
fn chase_win_weighted_steps() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "win", "on": true }));
    clock.at(10_300.0);
    near(val(&e, "bg-1", "intensity"), 100.0, 0.01);
    near(val(&e, "bg-1", "hue"), 0.0, 0.01);
    near(val(&e, "bg-1", "sat"), 100.0, 0.01);
    clock.at(10_800.0);
    near(val(&e, "bg-1", "hue"), 220.0, 0.01);
    near(val(&e, "bg-1", "sat"), 85.0, 0.01);
    clock.at(11_150.0);
    near(val(&e, "bg-1", "intensity"), 20.0, 0.01);
}

#[test]
fn random_bg_flicker_deterministic() {
    let (clock_a, mut a) = day_rig();
    let (clock_b, mut b) = day_rig();
    a.exec(&json!({ "op": "fx", "fx": "bg-flicker", "on": true }));
    b.exec(&json!({ "op": "fx", "fx": "bg-flicker", "on": true }));
    let mut values = std::collections::HashSet::new();
    let mut ms = 10_000.0;
    while ms < 14_000.0 {
        clock_a.at(ms);
        clock_b.at(ms);
        let v = val(&a, "bg-2", "intensity");
        assert_eq!(v, val(&b, "bg-2", "intensity"));
        if ms >= 10_008.0 {
            assert!(v >= 40.0 - 1e-9 && v <= 100.0 + 1e-9, "{v} out of range");
            values.insert((v * 1000.0).round() as i64);
        }
        ms += 37.0;
    }
    assert!(values.len() > 10, "it moves");
}

#[test]
fn stop_on_take_and_exclusive() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "win", "on": true }));
    e.exec(&json!({ "op": "fx", "fx": "back-pulse", "on": true }));
    clock.at(20_000.0);
    let fx = e.status(None)["interview"]["fx"].as_array().unwrap().clone();
    assert_eq!(fx.iter().find(|f| f["fx"] == "win").unwrap()["level"], 100);
    clock.at(21_000.0);
    assert_eq!(
        e.status(None)["interview"]["fx"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["fx"] == "win")
            .unwrap()["level"],
        50
    );
    clock.at(22_001.0);
    e.tick(None);
    let ids: Vec<_> = e
        .rt_ref("interview")
        .unwrap()
        .fx
        .iter()
        .map(|i| i.fx.clone())
        .collect();
    assert_eq!(ids, vec!["back-pulse".to_string()]);

    e.exec(&json!({ "op": "fx", "fx": "win", "on": true }));
    clock.at(23_000.0);
    e.exec(&json!({ "op": "fire", "look": "night" }));
    clock.at(24_000.0);
    let fx = e.status(None)["interview"]["fx"].as_array().unwrap().clone();
    // fades out over the look's fade (night: 4 s), 1 s in
    assert_eq!(fx.iter().find(|f| f["fx"] == "win").unwrap()["level"], 75);
    // a look change releases every FX, not only stopOnTake ones
    assert!(e.rt_ref("interview").unwrap().fx.iter().all(|i| i.rel.is_some()));

    // exclusive
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "bg-rainbow", "on": true }));
    clock.at(11_000.0);
    e.exec(&json!({ "op": "fx", "fx": "bg-wipe", "on": true }));
    clock.at(11_001.0);
    let ids: Vec<_> = e.status(None)["interview"]["fx"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["fx"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, vec!["bg-wipe".to_string()]);
}

#[test]
fn rate_change_reanchors_without_jump() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "back-pulse", "on": true }));
    clock.at(11_300.0);
    let before = val(&e, "back-l", "intensity");
    let r = e.exec(&json!({ "op": "fxrate", "fx": "back-pulse", "rate": { "hz": 1 } }));
    assert_eq!(r.message, "FX BACK PULSE RATE 1 HZ");
    near(val(&e, "back-l", "intensity"), before, 1e-9);
    let st = e.status(None);
    assert_eq!(st["interview"]["fx"][0]["hz"], 1.0);
    clock.at(12_300.0);
    near(val(&e, "back-l", "intensity"), before, 1e-6);
    clock.at(12_550.0);
    let mid = val(&e, "back-l", "intensity");
    let r = e.exec(&json!({ "op": "fxrate", "fx": "back-pulse", "rate": null }));
    assert_eq!(r.message, "FX BACK PULSE RATE FROM SHOW");
    near(val(&e, "back-l", "intensity"), mid, 1e-9);
    assert_eq!(e.status(None)["interview"]["fx"][0]["hz"], 0.5);
    assert!(!e.exec(&json!({ "op": "fxrate", "fx": "bg-wipe", "rate": { "hz": 1 } })).ok);
    assert!(!e.exec(&json!({ "op": "fxrate", "fx": "back-pulse", "rate": { "hz": 0 } })).ok);
}

#[test]
fn release_fx_all_leaves_look() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "back-pulse", "on": true }));
    e.exec(&json!({ "op": "fx", "fx": "bg-rainbow", "on": true }));
    clock.at(12_000.0);
    let r = e.exec(&json!({ "op": "fx", "space": "interview", "fx": "all", "on": false }));
    assert_eq!(r.message, "FX INTERVIEW OFF");
    assert_eq!(
        e.rt_ref("interview").unwrap().base.as_ref().unwrap().look.as_deref(),
        Some("day")
    );
    clock.at(14_000.0);
    e.tick(None);
    assert!(e.rt_ref("interview").unwrap().fx.is_empty());
}

#[test]
fn bounce_chase_sequence() {
    let text = std::fs::read_to_string(sample_path()).unwrap();
    let mut raw: serde_json::Value = serde_json::from_str(&text).unwrap();
    raw["fx"]["b"] = json!({
        "name": "B", "space": "interview", "type": "chase", "targets": ["bg"],
        "direction": "bounce", "spread": 0,
        "steps": [{ "intensity": 10 }, { "intensity": 20 }, { "intensity": 30 }],
        "bpm": 60
    });
    let loaded = load_show(raw);
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
    let clock = Clock::new();
    let mut e = clock.engine(loaded.show);
    e.exec(&json!({ "op": "fire", "look": "day", "fade": 0 }));
    e.exec(&json!({ "op": "fx", "fx": "b", "on": true }));
    let mut got = Vec::new();
    for k in 0..8 {
        clock.at(k as f64 * 1000.0 + 500.0);
        got.push(val(&e, "bg-1", "intensity").round() as i64);
    }
    assert_eq!(got, vec![10, 20, 30, 20, 10, 20, 30, 20]);
}

fn live_fx(e: &LookEngine) -> usize {
    e.rt_ref("interview").unwrap().fx.iter().filter(|i| i.rel.is_none()).count()
}

#[test]
fn look_change_releases_fx_unless_survive_and_retake_releases_all() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "back-pulse", "on": true }));
    e.exec(&json!({ "op": "fx", "fx": "bg-wipe", "on": true }));
    assert_eq!(live_fx(&e), 2);
    e.show.fx.get_mut("bg-wipe").unwrap().survive = true;
    clock.at(11_000.0);
    let r = e.exec(&json!({ "op": "fire", "look": "night" }));
    assert!(r.message.contains("RELEASED 0 OVL 1 FX 0 TALENT"), "{}", r.message);
    assert_eq!(live_fx(&e), 1, "survive stays");
    clock.at(12_000.0);
    e.exec(&json!({ "op": "fire", "look": "night" }));
    assert_eq!(live_fx(&e), 0, "re-take releases even a survive FX");
}

#[test]
fn look_change_clears_talent_and_it_times_out() {
    let (clock, mut e) = day_rig();
    let put = |e: &mut LookEngine| { let at = e.now(); let rt = e.rt("interview"); rt.talent_assign.insert("desk_a".into(), "jane".into()); rt.talent_at.insert("desk_a".into(), at); };
    put(&mut e);
    clock.at(11_000.0);
    e.exec(&json!({ "op": "fire", "look": "night" }));
    assert!(e.rt_ref("interview").unwrap().talent_assign.is_empty());
    // timeout: 60 min
    put(&mut e);
    let t0 = e.now();
    clock.at(11_000.0 + 59.0 * 60_000.0);
    assert!(e.now() - t0 > 3_000_000.0);
    e.tick(None);
    assert_eq!(e.rt_ref("interview").unwrap().talent_assign.len(), 1);
    clock.at(11_000.0 + 60.0 * 60_000.0);
    let before = e.log.len();
    e.tick(None);
    assert!(e.rt_ref("interview").unwrap().talent_assign.is_empty());
    let row = e.log.last().unwrap();
    assert_eq!(e.log.len(), before + 1);
    assert_eq!((row["by"].as_str(), row["space"].as_str()), (Some("timer"), Some("interview")));
    assert!(row["message"].as_str().unwrap().ends_with("TIMED OUT"), "{row}");
    // nothing left to end: no more rows
    e.tick(None);
    assert_eq!(e.log.len(), before + 1);
    // 0 = off
    e.talent_timeout_min = 0.0;
    put(&mut e);
    clock.at(11_000.0 + 300.0 * 60_000.0);
    e.tick(None);
    assert_eq!(e.rt_ref("interview").unwrap().talent_assign.len(), 1);
}

#[test]
fn surface_hit_after_automation_take_survives_the_next_automation_take() {
    for on in [true, false] {
        let (clock, mut e) = day_rig();
        e.manual_after_auto = on;
        clock.at(20_000.0);
        e.exec_logged(&json!({ "op": "fire", "look": "night" }), "RT", "rosstalk 10.0.0.1");
        clock.at(20_500.0);
        e.exec_logged(&json!({ "op": "fx", "fx": "back-pulse", "on": true }), "KEY", "deck studio");
        clock.at(25_000.0);
        e.exec_logged(&json!({ "op": "fire", "look": "day" }), "RT", "rosstalk 10.0.0.1");
        assert_eq!(live_fx(&e), on as usize, "switch {on}");
        // a surface take releases it either way
        clock.at(26_000.0);
        e.exec_logged(&json!({ "op": "fire", "look": "night" }), "KEY", "deck studio");
        assert_eq!(live_fx(&e), 0);
    }
}

#[test]
fn overlay_survive_and_release_fade_follow_the_look_fade() {
    let (clock, mut e) = day_rig();
    let ids: Vec<String> = e.show.overlays.keys().cloned().collect();
    let ov = ids.iter().find(|i| e.show.overlays[*i].space == "interview").cloned().expect("an interview overlay");
    e.exec(&json!({ "op": "overlay", "overlay": ov, "on": true }));
    let live = |e: &LookEngine| e.rt_ref("interview").unwrap().overlays.iter().filter(|i| i.rel.is_none()).count();
    assert_eq!(live(&e), 1);
    // survive keeps it
    e.show.overlays.get_mut(&ov).unwrap().survive = true;
    clock.at(11_000.0);
    e.exec(&json!({ "op": "fire", "look": "night", "fade": 4 }));
    assert_eq!(live(&e), 1);
    // not flagged: released at the take, fading over the look's 4 s
    e.show.overlays.get_mut(&ov).unwrap().survive = false;
    clock.at(12_000.0);
    e.exec(&json!({ "op": "fire", "look": "day", "fade": 4 }));
    assert_eq!(live(&e), 0);
    let i = e.rt_ref("interview").unwrap().overlays[0].clone();
    assert_eq!(i.out, Some(4.0));
    let o = &e.show.overlays[&ov];
    let (r, now) = (i.rel.unwrap(), e.now());
    let lvl = |t: f64| super::resolve::overlay_level(o, &i, t);
    assert!(lvl(r + 2_000.0) < lvl(r) && lvl(r + 2_000.0) > 0.0, "still fading at +2 s of 4 s (now {now})");
    assert!(super::resolve::overlay_done(o, &i, r + 4_001.0));
}

#[test]
fn an_fx_that_ends_leaves_a_timer_row() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "back-pulse", "on": true }));
    e.exec(&json!({ "op": "fx", "fx": "back-pulse", "on": false }));
    clock.at(10_000.0 + 600_000.0);
    e.tick(None);
    let rows: Vec<_> = e.log.iter().filter(|r| r["by"] == "timer").collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["message"], "FX BACK-PULSE FADE OUT DONE");
}
