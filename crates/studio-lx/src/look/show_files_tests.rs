//! Show files on disk and the importers: nothing lost, nothing overwritten unasked, and no input file that can stop the
//! controller.
use serde_json::{json, Value};

use super::import::read_import;

/// Runs `f` on its own thread: its answer, or None when it panicked or took over ten seconds.
fn answers<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(f()); });
    rx.recv_timeout(std::time::Duration::from_secs(10)).ok()
}
/// Import a file with no show open: Ok(show) or the refusal.
fn import(name: &'static str, file: impl Into<Vec<u8>>) -> Option<Result<Value, String>> {
    let b = file.into();
    answers(move || read_import(name, &b, &[], &json!({}), &json!({})).map(|i| i.show))
}

#[test]
fn an_eos_csv_with_huge_ranges_does_not_hang_or_fill_memory() {
    let csv = |chans: &str, addr: &str| format!("START_TARGETS\nTARGET_TYPE_AS_TEXT,TARGET_ID,LABEL,TIME_DATA\nGroup,1,Keys,{chans}\nEND_TARGETS\nSTART_CHANNELS\nCHANNEL,ADDRESS,FIXTURE_TYPE,LABEL\n1,1/1,Dimmer,Key\n2,{addr},Dimmer,Fill\nEND_CHANNELS\n");
    for c in ["1>99999999999999999999999 1", "99999999999999999999999 1", "1>99999 1"] {
        let show = import("e.csv", csv(c, "1/2")).expect("read in time").expect("imported");
        assert_eq!(show["groups"]["g1"]["members"][0], "1");
    }
    // the odd address is left out, the rest of the patch stays
    let show = import("e.csv", csv("1>2", "1/1<40000000")).expect("read in time").expect("imported");
    assert_eq!(show["fixtures"].as_object().unwrap().keys().collect::<Vec<_>>(), ["1"]);
}

#[test]
fn deeply_nested_xml_does_not_overflow_the_stack() {
    // An abort here takes the whole test run down, as it did the controller.
    let x = format!("<MA>{}", "<a>".repeat(400_000));
    assert!(import("m.xml", x).is_some());
}

#[test]
fn a_dimmer_curve_with_a_short_point_does_not_stop_the_load() {
    let mut d: Value = serde_json::from_str(include_str!("../../../../test/fixtures/sample-show.qlx.json")).unwrap();
    d["fixtures"]["key-l"]["curve"] = json!([[0, 0], [50], [], [100, 100]]);
    let l = answers(move || super::load_show(d)).expect("no panic");
    assert!(matches!(&l.show.fixtures["key-l"].curve, super::show::Curve::Points(p) if p.len() == 2), "{:?}", l.errors);
}

#[test]
fn a_room_grid_with_a_tiny_or_negative_spacing_is_built() {
    for sp in [json!([-1, 5]), json!([5, -1]), json!([0.0000001, 0.0000001])] {
        let room = json!({ "qlxRoom": 1, "spaces": [{ "id": "a", "width": 40, "depth": 30, "gridHeight": 14, "positions": [{ "id": "g", "type": "grid", "spacing": sp }] }] });
        let r = answers(move || super::room::build_room(&room, &[]).map(|b| b.boxes.len())).expect("built in time");
        assert!(r.map_or(true, |n| n < 5000));
    }
}
