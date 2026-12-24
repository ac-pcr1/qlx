//! Show files on disk and the importers: nothing lost, nothing overwritten unasked, and no input file that can stop the
//! controller.
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::import::read_import;
use super::server::{start_look_server, LookServer, LookServerOpts, ReqCtx};

const SAMPLE: &str = include_str!("../../../../test/fixtures/sample-show.qlx.json");
fn sample() -> Value { serde_json::from_str(SAMPLE).unwrap() }
fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("qlx-showfiles-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}
fn read(p: impl AsRef<Path>) -> Value { serde_json::from_str(&fs::read_to_string(p.as_ref()).unwrap()).unwrap() }
/// A server on the sample show at `file`, and an unlocked Setup session.
fn server(file: &Path) -> (LookServer, ReqCtx) {
    if !file.exists() { fs::create_dir_all(file.parent().unwrap()).unwrap(); fs::write(file, SAMPLE).unwrap(); }
    let s = start_look_server(LookServerOpts::for_tests(file)).expect("start");
    let key = s.unlock_setup("2468").unwrap();
    (s, ReqCtx { setup: Some(key), local: true, ..Default::default() })
}
/// Another show than the sample, as a file.
fn other(name: &str) -> Value { let mut d = sample(); d["name"] = json!(name); d }
/// OPEN SHOW: read, then open.
fn open(s: &LookServer, ctx: &ReqCtx, what: Value) -> Value {
    let (_, r) = s.request_as("POST", "/api/show/open/read", Some(what), ctx.clone());
    if r["ok"] != true { return r; }
    s.request_as("POST", "/api/show/open", Some(json!({ "id": r["id"] })), ctx.clone()).1
}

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
fn an_eos_export_with_an_unreadable_patch_address_is_read() {
    let asc = "Ident 3:0\n$Personality 1\n   $$Model Dimmer\n   $$Footprint 1\n   $$PersChan 1 1 1 0 0\n$ParamType 1 0 Intens\n$Personality 2\n   $$Model Odd\n   $$Footprint 1\n   $$PersChan 1 1\n$Patch 1 1 10 0 1\n$Patch 2 1 x 0 1\n$Patch 3 1\n$Patch 4 2 20\n";
    let show = import("a.asc", asc).expect("no panic").expect("imported");
    assert_eq!(show["fixtures"].as_object().unwrap().keys().collect::<Vec<_>>(), ["1"], "{show}");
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
fn an_open_fixture_library_file_with_accents_before_the_kelvin_is_read() {
    let f = json!({ "name": "P", "availableChannels": { "C": { "capability": { "type": "ColorTemperature", "colorTemperatureStart": "é2700K", "colorTemperatureEnd": "6500K" } } }, "modes": [{ "name": "m", "channels": ["C"] }] });
    let show = import("o.json", f.to_string()).expect("no panic").expect("imported");
    let (_, p) = show["profiles"].as_object().unwrap().iter().next().unwrap();
    assert_eq!(p["modes"]["m"]["slots"][0]["min"], 2700, "{p}");
}

#[test]
fn a_station_file_with_odd_channel_lists_and_names_is_answered() {
    let st = |ch: &str, label: &str| json!({ "station": { "name": "S" }, "spaces": [{ "id": "a", "universe": 1, "groups": { "k_u1": { "label": label, "ch": ch, "u": 1, "eos": 4 }, "k_u2": { "label": label, "ch": "9", "u": 1, "eos": 4 } } }] }).to_string();
    assert!(import("s.json", st("1-3", "Keys")).expect("no panic").is_ok());
    assert!(import("s.json", st("99999999999999999999", "Keys")).expect("no panic").is_err());
    assert!(import("s.json", st("1-99999999999999999999", "Keys")).expect("no panic").is_err());
    assert!(import("s.json", st("1", "\u{130}\u{130}_u1\u{2615}")).expect("no panic").is_ok());
}

#[test]
fn a_grandma3_default_with_an_accent_is_read() {
    let x = "<GMA3><FixtureType Name=\"P\"><DMXModes><DMXMode Name=\"m\"><DMXChannels><DMXChannel Coarse=\"1\" Default=\"0\u{2615}\"><LogicalChannel Attribute=\"Dimmer\"/></DMXChannel></DMXChannels></DMXMode></DMXModes></FixtureType></GMA3>";
    assert!(import("m.xml", x).expect("no panic").is_ok());
}

#[test]
fn a_packed_grandma_file_unpacks_to_a_limit() {
    // 300 MB of spaces in about 300 KB
    let z = miniz_oxide::deflate::compress_to_vec(&vec![b' '; 300 << 20], 1);
    let mut f = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0];
    f.extend(z);
    f.extend([0u8; 8]);
    let packed = f.len();
    assert_eq!(answers(move || super::ma_xml::unwrap_ma_buffer(&f).map(|b| b.len())).expect("no panic"), Ok(packed), "left packed, so it is refused as unknown");
}

#[test]
fn deeply_nested_xml_does_not_overflow_the_stack() {
    // An abort here takes the whole test run down, as it did the controller.
    let x = format!("<MA>{}", "<a>".repeat(400_000));
    assert!(import("m.xml", x).is_some());
}

#[test]
fn a_dimmer_curve_with_a_short_point_does_not_stop_the_load() {
    let mut d: Value = sample();
    d["fixtures"]["key-l"]["curve"] = json!([[0, 0], [50], [], [100, 100]]);
    let l = answers(move || super::load_show(d)).expect("no panic");
    assert!(matches!(&l.show.fixtures["key-l"].curve, super::show::Curve::Points(p) if p.len() == 2), "{:?}", l.errors);
}

#[test]
fn a_demo_named_with_accents_is_listed() {
    assert_eq!(super::demos::describe(&json!({ "_about": "Mise e\u{2615}\u{2615} scene. More." })), "Mise e\u{2615}\u{2615} scene.");
    let d = std::env::temp_dir().join(format!("qlx-demos-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("a.qlx.json"), json!({ "name": "Caf\u{2615}", "spaces": {} }).to_string()).unwrap();
    assert_eq!(super::demos::list_demos(&d)[0]["name"], "Caf\u{2615}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_room_grid_with_a_tiny_or_negative_spacing_is_built() {
    for sp in [json!([-1, 5]), json!([5, -1]), json!([0.0000001, 0.0000001])] {
        let room = json!({ "qlxRoom": 1, "spaces": [{ "id": "a", "width": 40, "depth": 30, "gridHeight": 14, "positions": [{ "id": "g", "type": "grid", "spacing": sp }] }] });
        let r = answers(move || super::room::build_room(&room, &[]).map(|b| b.boxes.len())).expect("built in time");
        assert!(r.map_or(true, |n| n < 5000));
    }
}

#[test]
fn save_after_opening_from_a_location_leaves_the_last_named_show_alone() {
    let d = tmp("loc-open");
    let away = d.join("away");
    fs::create_dir_all(&away).unwrap();
    fs::write(away.join("Other.qlx.json"), other("Other").to_string()).unwrap();
    fs::write(d.join("locations.json"), json!({ "detect": false, "locations": [{ "id": "away", "kind": "folder", "path": away }] }).to_string()).unwrap();
    let (s, ctx) = server(&d.join("show.qlx.json"));
    assert_eq!(s.request("POST", "/api/show/saveas", Some(json!({ "name": "Mine" }))).1["ok"], true);
    let r = s.request_as("POST", "/api/locations/open", Some(json!({ "loc": "away", "file": "Other.qlx.json" })), ctx).1;
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(s.request("POST", "/api/show/save", None).1["ok"], true);
    assert_eq!(read(d.join("shows/mine.qlx.json"))["name"], "Sample studio", "MINE still holds its own show");
    assert_eq!(read(d.join("show.qlx.json"))["name"], "Other");
}

#[test]
fn save_as_refuses_the_live_show_files_own_name() {
    // The default data folder is ./shows, which is also the shows folder: SAVE AS "show" is the live file itself.
    let d = tmp("live-name");
    let (s, ctx) = server(&d.join("shows/show.qlx.json"));
    let r = s.request("POST", "/api/show/saveas", Some(json!({ "name": "Show", "overwrite": true }))).1;
    assert_eq!((r["ok"].clone(), r["message"].clone()), (json!(false), json!("THAT IS THE LIVE SHOW FILE")));
    assert!(s.request("GET", "/api/show/saved", None).1["savedAs"].is_null());
    assert_eq!(s.request("POST", "/api/show/saveas", Some(json!({ "name": "Mine" }))).1["ok"], true);
    fs::write(d.join("shows/other.qlx.json"), other("Other").to_string()).unwrap();
    assert_eq!(open(&s, &ctx, json!({ "file": "other.qlx.json" }))["ok"], true);
    assert_eq!(read(d.join("shows/mine.qlx.json"))["name"], "Sample studio");
}

#[test]
fn a_show_copied_into_the_shows_folder_opens_under_any_name() {
    let d = tmp("lib-name");
    let (s, ctx) = server(&d.join("show.qlx.json"));
    fs::create_dir_all(d.join("shows")).unwrap();
    fs::write(d.join("shows/KGO Morning (2).qlx.json"), other("Morning").to_string()).unwrap();
    fs::write(d.join("shows/kgo-morning-2.qlx.json"), other("Someone else's").to_string()).unwrap();
    let r = open(&s, &ctx, json!({ "file": "KGO Morning (2).qlx.json" }));
    assert_eq!((r["ok"].clone(), r["savedAs"].clone()), (json!(true), json!("KGO Morning (2)")), "{r}");
    // SAVE writes back to the file it came from
    assert_eq!(s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { "key-l": { "x": 11, "y": 20 } } } }))).1["ok"], true);
    assert_eq!(s.request("POST", "/api/show/save", None).1["ok"], true);
    assert_eq!(read(d.join("shows/KGO Morning (2).qlx.json"))["fixtures"]["key-l"]["map"]["x"], 11);
    assert_eq!(read(d.join("shows/kgo-morning-2.qlx.json"))["name"], "Someone else's");
    for bad in ["../show.qlx.json", "..\\show.qlx.json", "/etc/passwd", ".qlx.json", "C:show.qlx.json"] {
        assert_eq!(open(&s, &ctx, json!({ "file": bad }))["ok"], false, "{bad}");
    }
}

#[test]
fn saves_and_edits_at_the_same_time_leave_the_last_edit_on_disk() {
    let d = tmp("race");
    let (s, _) = server(&d.join("show.qlx.json"));
    assert_eq!(s.request("POST", "/api/show/saveas", Some(json!({ "name": "Mine" }))).1["ok"], true);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let bad: Vec<String> = std::thread::scope(|t| {
        let savers: Vec<_> = (0..3).map(|_| t.spawn(|| {
            let mut bad = vec![];
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                let r = s.request("POST", "/api/show/save", None).1;
                if r["ok"] != true { bad.push(r.to_string()); }
            }
            bad
        })).collect();
        let mut bad = vec![];
        for i in 0..150 {
            let r = s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { "key-l": { "x": i % 90, "y": 20 } } } }))).1;
            if r["ok"] != true || r["message"].as_str().unwrap_or("").contains("NOT SAVED") { bad.push(r.to_string()); }
            let on_disk = fs::read_to_string(d.join("show.qlx.json")).unwrap();
            match serde_json::from_str::<Value>(&on_disk) {
                Err(e) => bad.push(format!("edit {i}: half a file on disk: {e}")),
                Ok(v) if v["fixtures"]["key-l"]["map"]["x"] != i % 90 => bad.push(format!("edit {i}: an older show on disk")),
                _ => {}
            }
        }
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        for h in savers { bad.extend(h.join().unwrap()); }
        bad
    });
    assert!(bad.is_empty(), "{} problems, first: {}", bad.len(), bad[0]);
}

#[test]
fn a_backup_missed_by_the_second_folder_is_copied_when_it_is_back() {
    let d = tmp("copyto");
    let (dir, share) = (d.join("b"), d.join("share"));
    let doc = json!({ "name": "A" });
    fs::write(&share, "in the way").unwrap(); // the share is down
    let t = 1_800_000_000_000.0;
    assert!(super::backup::write(&doc, &dir, Some(&share), "scheduled", false, 5, 0, t).is_err());
    assert!(super::backup::write(&doc, &dir, Some(&share), "scheduled", false, 5, 0, t + 3.6e6).is_err(), "still down, still said");
    fs::remove_file(&share).unwrap();
    super::backup::write(&doc, &dir, Some(&share), "scheduled", false, 5, 0, t + 7.2e6).unwrap();
    let n = fs::read_dir(&share).unwrap().count();
    assert_eq!(n, 1, "the show is in the second folder though it has not changed since");
    assert_eq!(super::backup::write(&doc, &dir, Some(&share), "scheduled", false, 5, 0, t + 1.08e7), Ok(None));
}

#[test]
fn backup_retention_only_deletes_backups() {
    // FOLDER or ALSO COPY TO may be a folder that holds other shows: the shows folder, a OneDrive folder.
    let d = tmp("retention");
    for f in ["alpha.qlx.json", "2025-show.qlx.json", "show.qlx.json", "2020-01-01T00-00-00-000Z__saved.qlx.json"] { fs::write(d.join(f), "{}").unwrap(); }
    let t = 1_800_000_000_000.0;
    for i in 0..5 { super::backup::write(&json!({ "n": i }), &d, None, "scheduled", false, 2, 14, t + i as f64 * 3.6e6).unwrap(); }
    for f in ["alpha.qlx.json", "2025-show.qlx.json", "show.qlx.json", "2020-01-01T00-00-00-000Z__saved.qlx.json"] { assert!(d.join(f).exists(), "{f} deleted"); }
    assert_eq!(fs::read_dir(&d).unwrap().count(), 4 + 2, "two backups kept");
    assert_eq!(super::backup::write(&json!({ "n": 4 }), &d, None, "scheduled", false, 2, 14, t + 9.0e7), Ok(None), "unchanged is still seen");
    assert_eq!(super::backup::list(&d).as_array().unwrap().len(), 2, "only backups are listed");
}

#[test]
fn autosave_of_a_long_named_show_does_not_replace_a_saved_copy() {
    let d = tmp("long");
    let away = d.join("away");
    fs::create_dir_all(&away).unwrap();
    let long = "A".repeat(70);
    fs::write(d.join("show.qlx.json"), other(&long).to_string()).unwrap();
    fs::write(d.join("locations.json"), json!({ "detect": false, "autosave": "away", "locations": [{ "id": "away", "kind": "folder", "path": away }] }).to_string()).unwrap();
    let (s, _) = server(&d.join("show.qlx.json"));
    let r = s.request("POST", "/api/locations/save", Some(json!({ "loc": "away", "name": long }))).1;
    assert_eq!(r["ok"], true, "{r}");
    s.request("POST", "/api/command", Some(json!({ "cmd": { "op": "place", "positions": { "key-l": { "x": 10, "y": 20 } } } })));
    let t0 = std::time::Instant::now();
    while s.request("GET", "/api/show/saved", None).1["autosave"]["location"]["ok"] != true && t0.elapsed().as_secs() < 8 { std::thread::sleep(std::time::Duration::from_millis(100)); }
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(read(away.join(r["file"].as_str().unwrap()))["fixtures"]["key-l"].get("map").is_none(), "the saved copy is as it was saved");
    let names: Vec<String> = fs::read_dir(&away).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert!(names.iter().any(|n| n.ends_with(" (autosave).qlx.json")), "{names:?}");
}

#[test]
fn a_state_saved_with_the_clock_ahead_comes_back_settled() {
    // The machine's clock was an hour fast when the look went up and is right again after the restart.
    let show = super::load_show(sample()).show;
    let t = 1_800_000_000_000.0;
    let ahead = t + 3.6e6;
    let mut a = super::LookEngine::with_now(show.clone(), Box::new(move || ahead));
    for c in [json!({ "op": "fire", "look": "day", "fade": 3 }), json!({ "op": "gm", "space": "interview", "level": 70, "time": 2 }), json!({ "op": "overlay", "space": "interview", "overlay": "bg-red", "on": true })] { assert!(a.exec(&c).ok, "{c}"); }
    let want = a.resolved(Some(ahead + 60_000.0));
    let mut b = super::LookEngine::with_now(show, Box::new(move || t));
    assert!(b.load_state(&a.state_json(), false));
    assert_eq!(super::all_frames(&b.show, &b.resolved(Some(t))), super::all_frames(&a.show, &want));
}

#[test]
fn save_on_a_copy_that_took_the_leaders_show_leaves_its_own_named_show_alone() {
    let port = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (pa, pb) = (port(), port());
    let mk = |node: &str, port: u16, peer: u16, name: &str| {
        let d = tmp(&format!("pair-{node}"));
        fs::write(d.join("show.qlx.json"), other(name).to_string()).unwrap();
        let mut o = LookServerOpts::for_tests(d.join("show.qlx.json"));
        o.port = port;
        // each copy has saved its own show as MINE
        fs::create_dir_all(d.join("shows")).unwrap();
        fs::write(d.join("shows/mine.qlx.json"), other(name).to_string()).unwrap();
        fs::write(d.join("show.rev.json"), json!({ "rev": 3, "saved": 3, "name": "mine" }).to_string()).unwrap();
        o.pair_cli = json!({ "node": node, "peer": format!("127.0.0.1:{peer}"), "key": "pairkey-0123456789abcdef", "failoverMs": 500, "pollMs": 100 });
        (start_look_server(o).expect("start"), d)
    };
    let (a, _) = mk("A", pa, pb, "Leader show");
    let (b, db) = mk("B", pb, pa, "Follower show");
    let t0 = std::time::Instant::now();
    while read(db.join("show.qlx.json"))["name"] != "Leader show" { assert!(t0.elapsed().as_secs() < 12, "no copy"); std::thread::sleep(std::time::Duration::from_millis(100)); }
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(b.request("POST", "/api/show/save", None).1["ok"], true);
    assert_eq!(read(db.join("shows/mine.qlx.json"))["name"], "Follower show");
    assert_eq!(a.request("GET", "/api/show/saved", None).1["savedAs"], "mine", "the leader keeps its name");
    b.close();
    a.close();
}

// ---- RESTORE PART
fn part(s: &LookServer, ctx: &ReqCtx, path: &str, body: Value) -> Value { s.request_as("POST", path, Some(body), ctx.clone()).1 }
fn b64(v: &Value) -> String { crate::util::b64_encode(v.to_string().as_bytes()) }

#[test]
fn restoring_looks_from_a_file_leaves_the_patch_and_can_be_undone() {
    let d = tmp("part-looks");
    let (s, ctx) = server(&d.join("show.qlx.json"));
    let before = s.request("GET", "/api/show", None).1;
    let mut src = other("Old");
    src["looks"]["day"]["name"] = json!("Day (old)");
    src["fixtures"].as_object_mut().unwrap().remove("key-l"); // a patch change the restore must not bring
    let r = part(&s, &ctx, "/api/part/read", json!({ "from": "file", "name": "old.qlx.json", "data": b64(&src) }));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["sections"]["looks"]["changed"], json!(["day"]));
    let parts = json!([{ "section": "looks", "mode": "merge" }]);
    let rv = part(&s, &ctx, "/api/part/review", json!({ "id": r["id"], "parts": parts }));
    assert_eq!(rv["review"]["sections"]["looks"]["changed"], json!(["day"]), "{rv}");
    assert!(rv["review"]["sections"].get("fixtures").map_or(true, |f| f["counts"]["removed"] == 0 && f["counts"]["changed"] == 0), "{rv}");
    let a = part(&s, &ctx, "/api/part/apply", json!({ "id": r["id"], "parts": parts }));
    assert_eq!(a["ok"], true, "{a}");
    let now = s.request("GET", "/api/show", None).1;
    assert_eq!(now["looks"]["day"]["name"], "Day (old)");
    assert_eq!(now["fixtures"], before["fixtures"]);
    assert!(a["kept"].is_string(), "a safety copy is kept: {a}");
    let (_, u) = s.request_as("POST", "/api/command", Some(json!({ "cmd": { "op": "undo" } })), ctx.clone());
    assert_eq!(u["ok"], true, "{u}");
    assert_eq!(s.request("GET", "/api/show", None).1["looks"], before["looks"]);
    s.close();
}

#[test]
fn a_restore_that_leaves_a_missing_reference_or_a_patch_overlap_is_refused() {
    let d = tmp("part-refuse");
    let (s, ctx) = server(&d.join("show.qlx.json"));
    let before = s.request("GET", "/api/show", None).1;
    // Groups from a show whose patch has other fixtures: members point at ids the live patch lacks.
    let mut src = other("Old");
    src["groups"]["ghosts"] = json!({ "name": "Ghosts", "members": ["no-such-fixture"] });
    let r = part(&s, &ctx, "/api/part/read", json!({ "from": "file", "name": "old.qlx.json", "data": b64(&src) }));
    let a = part(&s, &ctx, "/api/part/apply", json!({ "id": r["id"], "parts": [{ "section": "groups" }] }));
    assert_eq!(a["ok"], false, "{a}");
    // Patch: two fixtures on one address.
    let mut src2 = other("Old");
    let f = src2["fixtures"]["key-l"].clone();
    src2["fixtures"]["clash"] = f;
    let r2 = part(&s, &ctx, "/api/part/read", json!({ "from": "file", "name": "old.qlx.json", "data": b64(&src2) }));
    let a2 = part(&s, &ctx, "/api/part/apply", json!({ "id": r2["id"], "parts": [{ "section": "fixtures" }] }));
    assert_eq!(a2["ok"], false, "{a2}");
    let hint = a2["review"]["hints"][0].as_str().unwrap_or("");
    assert!(hint.starts_with("CLASH FIRST FREE U"), "a free gap is named: {a2}");
    // Looks alone point at groups and fixtures the source has: both are offered.
    let rn = part(&s, &ctx, "/api/part/review", json!({ "id": r2["id"], "parts": [{ "section": "looks" }] }));
    assert!(rn["review"]["needs"].as_array().unwrap().iter().any(|x| x == "fixtures"), "{rn}");
    assert_eq!(s.request("GET", "/api/show", None).1, before, "nothing changed");
    // A newer file version and a locked Setup are refused.
    let mut v2 = other("New");
    v2["qlx"] = json!(2);
    assert_eq!(part(&s, &ctx, "/api/part/read", json!({ "from": "file", "data": b64(&v2) }))["ok"], false);
    assert_eq!(s.request("POST", "/api/part/read", Some(json!({ "from": "file", "data": b64(&src) }))).1["setup"], false);
    s.close();
}

#[test]
fn a_history_copy_is_a_source() {
    let d = tmp("part-hist");
    let (s, ctx) = server(&d.join("show.qlx.json"));
    let h = s.request_as("GET", "/api/show/history", None, ctx.clone()).1;
    let file = h["items"][0]["file"].as_str().map(String::from);
    if let Some(file) = file {
        let r = part(&s, &ctx, "/api/part/read", json!({ "from": "history", "file": file }));
        assert_eq!(r["ok"], true, "{r}");
    }
    assert_eq!(part(&s, &ctx, "/api/part/read", json!({ "from": "history", "file": "../x.qlx.json" }))["ok"], false);
    s.close();
}

#[test]
fn a_part_export_restores_into_another_show() {
    let d = tmp("part-export");
    let (s, ctx) = server(&d.join("show.qlx.json"));
    let (_, e) = s.request_as("GET", "/api/part/export?parts=looks,presets", None, ctx.clone());
    let body = e["download"]["body"].as_str().expect("download").to_string();
    assert!(e["download"]["name"].as_str().unwrap().contains("-part-looks-presets-"));
    let exp: Value = serde_json::from_str(&body).unwrap();
    assert!(exp.get("fixtures").is_none());
    let r = part(&s, &ctx, "/api/part/read", json!({ "from": "file", "name": "p.qlx.json", "data": crate::util::b64_encode(body.as_bytes()) }));
    assert_eq!(r["ok"], true, "{r}");
    assert!(r["sections"]["fixtures"]["source"] == 0 && r["sections"]["looks"]["same"].as_u64().unwrap() > 0, "{r}");
    assert_eq!(s.request("GET", "/api/part/export?parts=looks", None).1["setup"], false, "Setup PIN needed");
    s.close();
}
