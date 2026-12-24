//! Live effects bus parity tests (Node `test/look-bus.test.js` core).

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::engine::LookEngine;
use super::osc::osc_request;
use super::show::{load_show, load_show_file};
use super::triggers::ross_talk_command;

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
    assert!((a - b).abs() <= eps, "{a} is not {b} (+/- {eps})");
}

#[test]
fn sample_bus_effects_compile() {
    let show = load_sample();
    for (id, kind) in [("cyc-pulse", "pulse"), ("bg-wash", "pulse"), ("win-bus", "chase")] {
        assert_eq!(show.effects.get(id).map(|e| e.kind()), Some(kind), "{id}");
    }
}

#[test]
fn bus_pulse_fxgm_zero_restores_look() {
    let (clock, mut e) = day_rig();
    let under = val(&e, "bg-1", "intensity");
    let r = e.exec(&json!({ "op": "bus", "recipe": "cyc-pulse", "on": true }));
    assert_eq!(r.message, "BUS CYC PULSE ON");
    clock.at(11_500.0);
    let with_bus = val(&e, "bg-1", "intensity");
    assert!(
        (with_bus - under).abs() > 1.0,
        "bus should move intensity (under {under}, got {with_bus})"
    );
    let st = e.status(None);
    assert_eq!(st["interview"]["bus"][0]["recipe"], "cyc-pulse");
    assert_eq!(st["interview"]["fxgm"], 100);

    e.exec(&json!({ "op": "fxgm", "space": "interview", "level": 0 }));
    near(val(&e, "bg-1", "intensity"), under, 0.05);
    assert_eq!(
        e.rt_ref("interview").unwrap().bus.len(),
        1,
        "FXGM 0 keeps instances armed"
    );
    assert_eq!(
        e.rt_ref("interview")
            .unwrap()
            .base
            .as_ref()
            .and_then(|b| b.look.as_deref()),
        Some("day")
    );

    e.exec(&json!({ "op": "fxgm", "space": "interview", "level": 100 }));
    near(val(&e, "bg-1", "intensity"), with_bus, 0.5);
}

#[test]
fn bus_off_releases_look_stays() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "bus", "recipe": "cyc-pulse", "on": true }));
    clock.at(11_000.0);
    let r = e.exec(&json!({ "op": "bus", "space": "interview", "recipe": "all", "on": false }));
    assert_eq!(r.message, "BUS INTERVIEW OFF");
    clock.at(12_000.0);
    e.tick(None);
    assert!(e.rt_ref("interview").unwrap().bus.is_empty());
    assert_eq!(
        e.rt_ref("interview")
            .unwrap()
            .base
            .as_ref()
            .and_then(|b| b.look.as_deref()),
        Some("day")
    );
}

#[test]
fn fx_and_bus_words_share_one_list_under_the_effects_master() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "fx", "fx": "back-pulse", "on": true }));
    e.exec(&json!({ "op": "bus", "recipe": "cyc-pulse", "on": true }));
    clock.at(11_000.0);
    let st = e.status(None);
    for id in ["back-pulse", "cyc-pulse"] {
        assert!(st["interview"]["fx"].as_array().unwrap().iter().any(|f| f["fx"] == id), "{id} under fx");
        assert!(st["interview"]["bus"].as_array().unwrap().iter().any(|f| f["recipe"] == id), "{id} under bus");
    }
    e.exec(&json!({ "op": "fxgm", "space": "interview", "level": 0 }));
    near(val(&e, "back-l", "intensity"), 70.0, 0.01);
}

#[test]
fn buskill_by_id_or_recipe() {
    let (clock, mut e) = day_rig();
    e.exec(&json!({ "op": "bus", "recipe": "cyc-pulse", "on": true }));
    clock.at(10_100.0);
    let id = e.rt_ref("interview").unwrap().bus[0].id.clone();
    let r = e.exec(&json!({ "op": "buskill", "id": id }));
    assert!(r.message.starts_with("KILL BUS "));
    assert!(e.rt_ref("interview").unwrap().bus.is_empty());
    e.exec(&json!({ "op": "bus", "recipe": "bg-wash", "on": true }));
    assert!(e.exec(&json!({ "op": "buskill", "id": "bg-wash" })).ok);
    assert!(e.rt_ref("interview").unwrap().bus.is_empty());
}

#[test]
fn rosstalk_bus_and_fxgm() {
    let cmd = |line: &str| ross_talk_command(line).unwrap().unwrap();
    assert_eq!(
        cmd("BUS interview cyc-pulse"),
        json!({ "op": "bus", "space": "interview", "recipe": "cyc-pulse", "on": true })
    );
    assert_eq!(
        cmd("BUS interview cyc-pulse OFF"),
        json!({ "op": "bus", "space": "interview", "recipe": "cyc-pulse", "on": false })
    );
    assert_eq!(
        cmd("BUS interview ALL OFF"),
        json!({ "op": "bus", "space": "interview", "recipe": "all", "on": false })
    );
    assert_eq!(
        cmd("FXGM interview 40 TIME 2"),
        json!({ "op": "fxgm", "space": "interview", "level": 40.0, "time": 2.0 })
    );
    assert_eq!(
        cmd("FX interview back-pulse"),
        json!({ "op": "fx", "space": "interview", "fx": "back-pulse", "on": true })
    );
}

#[test]
fn osc_bus_and_fxgm() {
    assert_eq!(
        osc_request("/qlx/bus", &[json!("cyc-pulse"), json!(1)]).unwrap(),
        json!({ "op": "bus", "recipe": "cyc-pulse", "on": true })
    );
    assert_eq!(
        osc_request("/qlx/busoff", &[json!("interview")]).unwrap(),
        json!({ "op": "bus", "space": "interview", "recipe": "all", "on": false })
    );
    assert_eq!(
        osc_request("/qlx/fxgm", &[json!("interview"), json!(50)]).unwrap(),
        json!({ "op": "fxgm", "space": "interview", "level": 50.0 })
    );
}

#[test]
fn bad_effect_refused() {
    let text = std::fs::read_to_string(sample_path()).unwrap();
    let mut raw: serde_json::Value = serde_json::from_str(&text).unwrap();
    raw["effects"] = json!({ "x": { "space": "interview", "generator": "spin", "targets": ["bg"] } });
    let loaded = load_show(raw);
    assert!(loaded.errors.iter().any(|e| e.contains("Effect x:")), "{:?}", loaded.errors);
}
