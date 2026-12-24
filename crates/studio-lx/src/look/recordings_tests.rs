use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::engine::LookEngine;
use super::recordings::Data;
use super::show::load_show;
use crate::util::b64_encode;

fn frame(v: u8) -> String {
    b64_encode(&[v; 512])
}

/// A timeline: every slot of universe `u` is 10, then 200 on slot 1 from 1 s, 100 from 3 s; 4 s long.
fn timeline(u: u16) -> Value {
    let k = u.to_string();
    json!({ "mode": "timeline", "base": { k.clone(): frame(10), "999": frame(77) },
        "events": [[1000, u, 1, 200], [3000, u, 1, 100]], "durationMs": 4000 })
}

#[derive(Clone)]
struct Rig {
    t: Arc<Mutex<f64>>,
}
impl Rig {
    fn at(&self, ms: f64) {
        *self.t.lock().unwrap() = 1_000_000.0 + ms;
    }
}

fn doc(recordings: Value) -> Value {
    let mut d: Value = serde_json::from_str(include_str!("../../../../test/fixtures/sample-show.qlx.json")).unwrap();
    d["recordings"] = recordings;
    d
}

fn rec(extra: Value) -> Value {
    let mut o = json!({ "name": "Intro", "space": "interview", "number": 5 });
    for (k, v) in extra.as_object().unwrap() {
        o[k] = v.clone();
    }
    o
}

/// The universe of the space's first fixture.
fn universe(e: &LookEngine) -> u16 {
    e.show.fixtures[&e.show.spaces["interview"].fixtures[0]].universe
}

fn rig(recordings: Value) -> (Rig, LookEngine, u16) {
    let l = load_show(doc(recordings));
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let rig = Rig { t: Arc::new(Mutex::new(1_000_000.0)) };
    let t = rig.t.clone();
    let mut e = LookEngine::with_now(l.show, Box::new(move || *t.lock().unwrap()));
    let u = universe(&e);
    for id in ["intro", "other"] {
        e.recordings.put(id, Data::from_capture(&timeline(u)).unwrap());
    }
    e.exec(&json!({ "op": "fire", "look": "day" }));
    rig.at(10_000.0);
    (rig, e, u)
}

fn play(e: &mut LookEngine, id: &str) {
    let r = e.exec(&json!({ "op": "rec", "rec": id, "on": true }));
    assert!(r.ok, "{}", r.message);
}

fn out(e: &LookEngine, u: u16) -> Vec<u8> {
    e.frames()["interview"][&u].clone()
}

#[test]
fn recorded_levels_replace_only_universes_the_space_uses() {
    let (rig, mut e, u) = rig(json!({ "intro": rec(json!({})) }));
    play(&mut e, "intro");
    rig.at(10_500.0);
    assert_eq!(out(&e, u), vec![10u8; 512]);
    assert!(!e.frames()["interview"].contains_key(&999), "a universe the space does not use is never sent");
    rig.at(11_500.0);
    assert_eq!(out(&e, u)[0], 200);
    assert_eq!(e.status(None)["interview"]["rec"]["rec"], "intro");
}

#[test]
fn fade_in_trim_loop_and_play_once() {
    let (rig, mut e, u) = rig(json!({ "intro": rec(json!({ "fadeIn": 2, "in": 1.0 })), "other": rec(json!({ "number": 6, "in": 1.0, "out": 3.5, "loop": true })) }));
    let under = out(&e, u)[0] as f64;
    play(&mut e, "intro");
    rig.at(11_000.0);
    assert_eq!(out(&e, u)[0], (under + (200.0 - under) * 0.5).round() as u8, "half way in");
    // Trimmed 1 s: 3 s long, once, no fade out.
    rig.at(12_500.0);
    assert_eq!(out(&e, u)[0], 100);
    rig.at(13_100.0);
    assert_eq!(out(&e, u)[0], under as u8, "released at the out point");
    e.tick(None);
    assert!(e.status(None)["interview"]["rec"].is_null());
    play(&mut e, "other");
    rig.at(13_100.0 + 2_100.0);
    assert_eq!(out(&e, u)[0], 100);
    rig.at(13_100.0 + 2_600.0);
    assert_eq!(out(&e, u)[0], 200, "looped to the in point");
}

#[test]
fn a_second_recording_replaces_and_the_same_one_keeps_going() {
    let (rig, mut e, u) = rig(json!({ "intro": rec(json!({})), "other": rec(json!({ "number": 6 })) }));
    play(&mut e, "intro");
    rig.at(11_500.0);
    play(&mut e, "intro");
    assert_eq!(out(&e, u)[0], 200, "not restarted");
    play(&mut e, "other");
    assert_eq!(out(&e, u)[0], 10);
    assert_eq!(e.status(None)["interview"]["rec"]["rec"], "other");
}

#[test]
fn a_look_change_ends_a_recording_and_double_bang_cuts_it() {
    for op in ["fire", "release", "back"] {
        let (rig, mut e, u) = rig(json!({ "intro": rec(json!({ "loop": true })) }));
        e.exec(&json!({ "op": "fire", "look": "night", "fade": 0 }));
        play(&mut e, "intro");
        rig.at(10_200.0);
        e.exec(&json!({ "op": op, "look": "day", "space": "interview", "fade": 4 }));
        rig.at(10_300.0);
        assert!(!e.status(None)["interview"]["rec"].is_null(), "{op}: still fading");
        rig.at(20_000.0);
        e.tick(None);
        assert!(e.status(None)["interview"]["rec"].is_null(), "{op}");
        play(&mut e, "intro");
        e.exec(&json!({ "op": op, "look": "night", "space": "interview", "cutFx": true }));
        e.tick(None);
        assert!(e.status(None)["interview"]["rec"].is_null(), "{op} cut: {}", out(&e, u)[0]);
    }
}

#[test]
fn release_kill_and_unknown_ids() {
    let (_rig, mut e, u) = rig(json!({ "intro": rec(json!({ "fadeOut": 2 })) }));
    let under = out(&e, u);
    play(&mut e, "intro");
    assert!(e.exec(&json!({ "op": "rec", "rec": "intro", "on": false, "cut": true })).ok);
    assert_eq!(out(&e, u), under);
    assert!(!e.exec(&json!({ "op": "rec", "rec": "nope", "on": true })).ok);
    e.recordings.remove("intro");
    assert!(!e.exec(&json!({ "op": "rec", "rec": "intro", "on": true })).ok, "no level data");
    assert_eq!(out(&e, u), under);
}

#[test]
fn blackout_and_work_lights_win_and_gm_dims_intensity_only() {
    let (rig, mut e, u) = rig(json!({ "intro": rec(json!({ "loop": true })) }));
    play(&mut e, "intro");
    let full = out(&e, u);
    e.exec(&json!({ "op": "gm", "space": "interview", "level": 50 }));
    rig.at(10_100.0);
    let half = out(&e, u);
    assert!(half.iter().zip(&full).any(|(h, f)| *f > 0 && *h == f / 2), "intensity slots halve");
    assert!(half.iter().zip(&full).any(|(h, f)| *f > 0 && h == f), "other slots keep their value");
    e.exec(&json!({ "op": "blackout", "space": "interview", "on": true }));
    assert_ne!(out(&e, u), vec![10u8; 512]);
    e.exec(&json!({ "op": "blackout", "space": "interview", "on": false }));
    e.exec(&json!({ "op": "panic", "space": "interview", "on": true }));
    assert_ne!(out(&e, u)[0], 10);
}

/// The sample show with a strobe slot on the space's first fixture, and where that slot is.
fn strobe_rig(allow: bool) -> (LookEngine, u16, usize) {
    let mut d = doc(json!({ "intro": rec(json!({})) }));
    let probe = load_show(d.clone()).show;
    let id = probe.spaces["interview"].fixtures[0].clone();
    let (p, m) = (d["fixtures"][&id]["profile"].as_str().unwrap().to_string(), d["fixtures"][&id]["mode"].as_str().unwrap().to_string());
    d["profiles"]["strobing"] = json!({ "modes": { "m": { "slots": [{ "param": "strobe", "ch": 1 }] } } });
    assert!(p != "strobing" && !m.is_empty());
    let u = probe.fixtures[&id].universe;
    d["fixtures"]["zz-strobe"] = json!({ "space": "interview", "profile": "strobing", "mode": "m", "universe": u, "address": 500 });
    if allow { d["output"]["strobe"] = json!("allow"); }
    let l = load_show(d);
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let mut e = LookEngine::with_now(l.show, Box::new(|| 1_000_000.0));
    e.recordings.put("intro", Data::from_capture(&timeline(u)).unwrap());
    play(&mut e, "intro");
    (e, u, 499)
}

#[test]
fn a_recording_cannot_strobe_while_strobe_is_locked() {
    let (e, u, i) = strobe_rig(false);
    let f = out(&e, u);
    assert_eq!((f[i], f[i + 1]), (0, 10), "the strobe slot stays open, the rest plays");
    // the LABS player goes through the same gate
    let mut frames = e.frames();
    let own = frames["interview"][&u][i];
    super::player::play_over(&e.show, &e.runtime, &[(u, [200u8; 512])].into(), &mut frames);
    assert_eq!((frames["interview"][&u][i], frames["interview"][&u][i + 1]), (own, 200));
    let (mut e, u, i) = strobe_rig(true);
    assert_eq!(out(&e, u)[i], 10);
    e.exec(&json!({ "op": "panic", "space": "interview", "on": true }));
    assert_eq!(out(&e, u)[i], 0);
}

#[test]
fn a_second_recording_does_not_jump_the_first_to_full() {
    let (rig, mut e, u) = rig(json!({ "intro": rec(json!({ "fadeIn": 4 })), "other": rec(json!({ "number": 6, "fadeIn": 1, "fadeOut": 4 })) }));
    let look = out(&e, u);
    play(&mut e, "intro");
    rig.at(11_000.0);
    let before = out(&e, u);
    play(&mut e, "other");
    assert_eq!(out(&e, u), before, "first frame");
    // OTHER ends at 15 s and fades out over the look, not over INTRO
    rig.at(17_000.0);
    let near = |a: u8, b: f64| (a as f64 - b).abs() <= 1.0;
    let f = out(&e, u);
    assert!(f.iter().zip(&look).skip(1).all(|(v, l)| near(*v, (*l as f64 + 10.0) / 2.0)), "{:?}", &f[..12]);
}

#[test]
fn a_copy_of_the_running_state_draws_the_same_frame() {
    let (rig, mut a, u) = rig(json!({ "intro": rec(json!({ "loop": true })) }));
    play(&mut a, "intro");
    rig.at(11_500.0);
    let t = rig.t.clone();
    let mut b = LookEngine::with_now(load_show(doc(json!({ "intro": rec(json!({ "loop": true })) }))).show, Box::new(move || *t.lock().unwrap()));
    b.recordings.put("intro", Data::from_capture(&timeline(u)).unwrap());
    b.load_state(&a.state_json(), true);
    assert_eq!(out(&b, u), out(&a, u));
    assert_eq!(out(&b, u)[0], 200);
}

#[test]
fn settings_are_checked() {
    let l = load_show(doc(json!({ "bad": { "name": "x", "space": "nope" } })));
    assert!(l.errors.iter().any(|e| e.contains("Recording bad")), "{:?}", l.errors);
    let l = load_show(doc(json!({ "odd": rec(json!({ "in": 3, "out": 1 })) })));
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    assert!(l.show.recordings["odd"].out_s.is_none(), "an out before the in is dropped");
}

#[test]
fn level_data_is_saved_and_read_back() {
    let dir = std::env::temp_dir().join(format!("qlx-rec-{}", std::process::id()));
    let lib = super::recordings::Library::default();
    lib.set_dir(dir.clone());
    lib.save("a", &timeline(6)).unwrap();
    assert!(lib.save("b", &json!({ "mode": "step", "cues": [] })).is_err());
    let again = super::recordings::Library::default();
    again.set_dir(dir.clone());
    assert_eq!(again.get("a").unwrap().at(1500.0)[&6][0], 200);
    assert_eq!(again.get("a").unwrap().duration_ms, 4000.0);
    std::fs::write(dir.join("c.json"), "not json").unwrap();
    assert!(again.get("c").is_none());
    let snap = Data::from_capture(&json!({ "mode": "snapshot", "cues": [{ "levels": { "6": frame(9) } }] })).unwrap();
    assert_eq!((snap.duration_ms, snap.at(5000.0)[&6][0]), (0.0, 9));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_stage_swatches_follow_a_playing_recording() {
    let (rig, mut e, u) = rig(json!({ "intro": rec(json!({ "loop": true })) }));
    let space = vec!["interview".to_string()];
    let before = super::server::levels_spaces(&e, &space, false);
    play(&mut e, "intro");
    rig.at(11_500.0);
    let after = super::server::levels_spaces(&e, &space, false);
    assert_ne!(before, after, "stage still shows the look under the recording");
    // Every lit slot of the first fixture's frame shows on its swatch.
    let f = &e.show.fixtures[&e.show.spaces["interview"].fixtures[0]];
    assert!(out(&e, f.universe)[(f.address - 1) as usize] > 0 && u == f.universe);
    let i = &after["interview"]["i"];
    assert!(i.as_array().unwrap().iter().any(|v| v.as_i64().unwrap_or(0) > 0), "{after}");
    // Released: back to the look.
    e.exec(&json!({ "op": "rec", "rec": "intro", "on": false, "cut": true }));
    assert_eq!(super::server::levels_spaces(&e, &space, false), before);
}
