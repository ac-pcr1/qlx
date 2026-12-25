//! Restore by part: the plan on documents, then the three routes on a running server.
use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

use super::{export, items, parse_opts, plan, Plan};
use crate::look::server::{start_look_server, LookServer, LookServerOpts, ReqCtx};
use crate::look::show::load_show;

const SAMPLE: &str = include_str!("../../../../test/fixtures/sample-show.qlx.json");
fn sample() -> Value { load_show(serde_json::from_str(SAMPLE).unwrap()).doc }
fn run(cur: &Value, src: &Value, picks: Value) -> Plan { plan(cur, src, &parse_opts(&picks).expect("picks")) }
fn ids(doc: &Value, sect: &str) -> Vec<String> { items(doc, sect).into_iter().map(|x| x.0).collect() }
fn has(doc: &Value, sect: &str, id: &str) -> bool { ids(doc, sect).iter().any(|x| x == id) }
fn errors(doc: &Value) -> Vec<String> { load_show(doc.clone()).errors }

/// The live show has a look of its own; the source has one of its own and a different DAY.
fn two_shows() -> (Value, Value) {
    let mut cur = sample();
    cur["looks"]["live-only"] = json!({ "name": "Live only", "space": "interview", "number": 9, "set": { "fill": { "intensity": 10 } } });
    let mut src = sample();
    src["looks"]["day"]["set"]["fill"]["intensity"] = json!(77);
    src["looks"]["src-only"] = json!({ "name": "Source only", "space": "interview", "number": 9, "set": { "fill": { "intensity": 20 } } });
    (cur, src)
}

#[test]
fn replace_removes_live_only_items_and_merge_keeps_them() {
    let (cur, src) = two_shows();
    let merged = run(&cur, &src, json!({ "sections": { "looks": { "mode": "merge" } } }));
    assert!(has(&merged.next, "looks", "live-only") && has(&merged.next, "looks", "src-only"));
    assert_eq!(merged.next["looks"]["day"]["set"]["fill"]["intensity"], 77);
    assert!(errors(&merged.next).is_empty(), "{:?}", errors(&merged.next));
    let replaced = run(&cur, &src, json!({ "sections": { "looks": { "mode": "replace" } } }));
    assert!(!has(&replaced.next, "looks", "live-only") && has(&replaced.next, "looks", "src-only"));
    // only the picked section moved
    for k in ["fixtures", "presets", "overlays", "triggers", "spaces", "name", "output"] { assert_eq!(replaced.next[k], cur[k], "{k}"); }
}

#[test]
fn live_wins_for_the_section_and_one_item_can_say_otherwise() {
    let (cur, mut src) = two_shows();
    src["looks"]["night"]["name"] = json!("Night (old)");
    let p = run(&cur, &src, json!({ "sections": { "looks": { "conflict": "live" } }, "items": { "looks": { "night": "source" } } }));
    assert_eq!(p.next["looks"]["day"], cur["looks"]["day"]);
    assert_eq!(p.next["looks"]["night"]["name"], "Night (old)");
    let choices: Vec<(&str, &str)> = p.report["collisions"].as_array().unwrap().iter().map(|c| (c["id"].as_str().unwrap(), c["choice"].as_str().unwrap())).collect();
    assert!(choices.contains(&("day", "live")) && choices.contains(&("night", "source")), "{choices:?}");
}

#[test]
fn a_restored_item_takes_the_next_free_number_and_the_live_one_keeps_its_own() {
    let (cur, src) = two_shows();
    let p = run(&cur, &src, json!({ "sections": { "looks": {} } }));
    assert_eq!(p.next["looks"]["live-only"]["number"], 9);
    assert_ne!(p.next["looks"]["src-only"]["number"], 9);
    assert_eq!(p.report["renumbered"][0]["id"], "src-only");
    let numbers: Vec<f64> = items(&p.next, "looks").iter().filter(|(_, l)| l["space"] == "interview").map(|(_, l)| l["number"].as_f64().unwrap()).collect();
    let mut unique = numbers.clone(); unique.sort_by(f64::total_cmp); unique.dedup();
    assert_eq!(numbers.len(), unique.len(), "{numbers:?}");
}

#[test]
fn rename_keeps_both_and_references_inside_the_picked_parts_follow() {
    let cur = sample();
    let mut src = sample();
    src["presets"]["key-day"]["values"]["keys"]["intensity"] = json!(33);
    let p = run(&cur, &src, json!({ "sections": { "presets": { "conflict": "rename" }, "looks": { "conflict": "rename" } } }));
    // the palette comes in beside the live one
    assert_eq!(p.next["presets"]["key-day"], cur["presets"]["key-day"]);
    assert_eq!(p.next["presets"]["key-day-2"]["values"]["keys"]["intensity"], 33);
    assert_eq!(p.next["presets"]["key-day-2"]["name"], "Key day 2");
    // DAY was identical, but in the source it means the source palette: so it comes in under a new name too
    assert_eq!(p.next["looks"]["day"], cur["looks"]["day"]);
    assert_eq!(p.next["looks"]["day-2"]["set"]["keys"]["preset"], "key-day-2");
    assert_ne!(p.next["looks"]["day-2"]["number"], p.next["looks"]["day"]["number"]);
    assert!(errors(&p.next).is_empty(), "{:?}", errors(&p.next));
}

#[test]
fn rename_rewrites_triggers_kiosks_and_deck_keys_that_are_picked() {
    let mut cur = sample();
    let mut src = sample();
    src["looks"]["day"]["set"]["fill"]["intensity"] = json!(77);
    src["kiosks"] = json!({ "desk": { "space": "interview", "items": [{ "look": "day" }], "style": { "labels": { "look:day": "Morning" } } } });
    src["decks"] = json!({ "d": { "name": "D", "model": "mk2", "pages": [{ "name": "1", "keys": { "0": { "do": "look", "id": "day" }, "1": { "do": "overlay", "id": "goal" } } }] } });
    cur["decks"] = json!({});
    let p = run(&cur, &src, json!({ "sections": { "looks": { "conflict": "rename" }, "kiosks": {}, "decks": {}, "triggers": {} } }));
    assert_eq!(p.next["kiosks"]["desk"]["items"][0]["look"], "day-2");
    assert_eq!(p.next["kiosks"]["desk"]["style"]["labels"]["look:day-2"], "Morning");
    assert_eq!(p.next["decks"]["d"]["pages"][0]["keys"]["0"]["id"], "day-2");
    assert_eq!(p.next["decks"]["d"]["pages"][0]["keys"]["1"]["id"], "goal");
    // a source trigger that fired DAY now fires the restored copy
    assert_eq!(p.next["triggers"]["gpi"]["1"]["look"], "day-2");
    assert!(errors(&p.next).is_empty(), "{:?}", errors(&p.next));
}

#[test]
fn a_renamed_group_and_channel_are_followed_by_sets_and_members() {
    let cur = sample();
    let mut src = sample();
    src["fixtures"]["back-l"]["label"] = json!("Back left (other)");
    src["fixtures"]["back-l"]["address"] = json!(200);
    src["groups"]["backs"]["name"] = json!("Backs (other)");
    let p = run(&cur, &src, json!({ "sections": { "fixtures": { "conflict": "rename" }, "groups": { "conflict": "rename" }, "looks": {} } }));
    assert_eq!(p.next["fixtures"]["back-l-2"]["address"], 200);
    assert_eq!(p.next["groups"]["backs-2"]["members"], json!(["back-l-2", "back-r"]));
    assert_eq!(p.next["looks"]["day"]["set"]["backs-2"]["intensity"], 70);
    // TALENT was identical but holds the renamed group
    assert_eq!(p.next["groups"]["talent"], cur["groups"]["talent"]);
    assert_eq!(p.next["groups"]["talent-2"]["members"], json!(["keys", "fill", "backs-2"]));
    assert!(errors(&p.next).is_empty(), "{:?}", errors(&p.next));
}

#[test]
fn spaces_and_triggers_keep_the_live_one_instead_of_renaming() {
    let cur = sample();
    let mut src = sample();
    src["triggers"]["gpi"]["1"] = json!({ "op": "panic", "space": "all" });
    let p = run(&cur, &src, json!({ "sections": { "triggers": { "conflict": "rename" } } }));
    assert_eq!(p.next["triggers"], cur["triggers"]);
    assert_eq!(p.report["keptNames"][0]["id"], "gpi 1");
    assert!(parse_opts(&json!({ "sections": { "triggers": {} }, "items": { "triggers": { "gpi 1": "rename" } } })).is_err());
}

#[test]
fn what_a_restored_look_needs_comes_with_it() {
    let cur = sample();
    let mut src = sample();
    src["fixtures"]["extra"] = json!({ "label": "Extra", "profile": "dimmer", "mode": "1ch", "space": "interview", "universe": 6, "address": 300 });
    src["groups"]["extras"] = json!({ "name": "Extras", "members": ["extra"] });
    src["presets"]["pal-new"] = json!({ "name": "New", "values": { "extras": { "intensity": 40 } } });
    src["looks"]["new"] = json!({ "name": "New", "space": "interview", "set": { "extras": { "preset": "pal-new" } } });
    let p = run(&cur, &src, json!({ "sections": { "looks": {} } }));
    for (s, id) in [("looks", "new"), ("presets", "pal-new"), ("groups", "extras"), ("fixtures", "extra")] { assert!(has(&p.next, s, id), "{s} {id}"); }
    assert_eq!(p.report["included"].as_array().unwrap().len(), 3, "{}", p.report["included"]);
    assert_eq!(p.report["missing"], json!([]));
    assert!(errors(&p.next).is_empty(), "{:?}", errors(&p.next));
    // turned off: the look is short of what it needs, the report says which, and the checker refuses it
    let off = run(&cur, &src, json!({ "sections": { "looks": {} }, "deps": false }));
    assert!(!has(&off.next, "presets", "pal-new"));
    assert!(off.report["missing"].as_array().unwrap().iter().any(|m| m["needs"] == "presets" && m["ref"] == "pal-new" && m["inSource"] == true), "{}", off.report["missing"]);
    assert!(!errors(&off.next).is_empty());
}

#[test]
fn a_live_dependency_that_differs_is_used_and_named() {
    let cur = sample();
    let mut src = sample();
    src["presets"]["key-day"]["values"]["keys"]["intensity"] = json!(33);
    src["looks"]["new"] = json!({ "name": "New", "space": "interview", "set": { "keys": { "preset": "key-day" } } });
    let p = run(&cur, &src, json!({ "sections": { "looks": {} } }));
    assert_eq!(p.next["presets"], cur["presets"]);
    assert_eq!(p.report["liveUsed"][0]["id"], "key-day");
}

#[test]
fn a_channel_that_lands_on_a_live_one_is_named_with_the_first_free_address() {
    let cur = sample();
    let mut src = sample();
    src["fixtures"]["extra"] = json!({ "label": "Extra", "profile": "dimmer", "mode": "1ch", "space": "interview", "universe": 6, "address": 1 });
    let p = run(&cur, &src, json!({ "sections": { "fixtures": {} } }));
    assert_eq!(p.report["overlaps"][0], json!({ "id": "extra", "with": "key-l", "at": "6/001", "free": "6/011" }));
    assert!(!errors(&p.next).is_empty());
}

#[test]
fn picks_that_are_not_understood_are_refused() {
    for bad in [json!({}), json!({ "sections": {} }), json!({ "sections": { "cues": {} } }), json!({ "sections": { "looks": { "mode": "wipe" } } }), json!({ "sections": { "looks": {} }, "items": { "looks": { "day": "mine" } } })] {
        assert!(parse_opts(&bad).is_err(), "{bad}");
    }
}

#[test]
fn every_part_exports_as_a_show_that_loads_by_itself() {
    let mut cur = sample();
    cur["kiosks"] = json!({ "desk": { "space": "interview", "items": [{ "look": "day" }], "groups": ["keys"] } });
    cur["decks"] = json!({ "d": { "name": "D", "model": "mk2", "pages": [{ "name": "1", "keys": { "0": { "do": "look", "id": "day" } } }] } });
    for sect in crate::look::import::SECTIONS {
        let file = export(&cur, &[sect]).unwrap_or_else(|e| panic!("{sect}: {e}"));
        assert!(errors(&file).is_empty(), "{sect}: {:?}", errors(&file));
        assert_eq!(ids(&file, sect), ids(&cur, sect), "{sect} is whole");
        assert_eq!(file["_part"], json!([sect]));
    }
}

#[test]
fn a_trigger_naming_an_old_effect_exports_and_restores() {
    let mut cur = sample();
    cur["fx"] = json!({ "old_hit": { "name": "OLD HIT", "space": "interview" }, "unused": {} });
    cur["triggers"]["rosstalk"]["HIT"] = json!({ "op": "fx", "space": "interview", "fx": "old_hit" });
    assert_eq!(errors(&cur), Vec::<String>::new());
    let out = export(&cur, &["triggers"]).unwrap();
    assert_eq!(errors(&out), Vec::<String>::new());
    assert_eq!(out["fx"].as_object().unwrap().keys().collect::<Vec<_>>(), ["old_hit"]);
    let r = run(&sample(), &out, json!({ "sections": { "triggers": {} } }));
    assert_eq!(errors(&r.next), Vec::<String>::new());
    assert!(r.report["missing"].as_array().unwrap().is_empty(), "{}", r.report["missing"]);
}

#[test]
fn a_part_holds_what_its_looks_need_and_no_more() {
    let mut cur = sample();
    cur["presets"]["unused"] = json!({ "name": "Unused", "values": { "keys": { "intensity": 1 } } });
    let file = export(&cur, &["looks"]).unwrap();
    assert!(has(&file, "presets", "key-day") && has(&file, "groups", "keys") && has(&file, "fixtures", "key-l"));
    assert_eq!(ids(&file, "overlays"), Vec::<String>::new());
    assert_eq!(ids(&file, "effects"), Vec::<String>::new());
    assert!(!has(&file, "presets", "unused"), "a palette no look uses stays out");
    assert_eq!(file["name"], "Sample studio (PART: LOOKS)");
    // back into a show that lost a look
    let mut lost = sample();
    lost["looks"].as_object_mut().unwrap().shift_remove("night");
    lost["triggers"] = json!({ "gpi": {}, "rosstalk": {}, "closures": {} });
    let p = run(&lost, &load_show(file).doc, json!({ "sections": { "looks": {} } }));
    assert_eq!(p.next["looks"]["night"], cur["looks"]["night"]);
    assert!(errors(&p.next).is_empty());
    assert!(export(&cur, &["cues"]).is_err() && export(&cur, &[]).is_err() && export(&cur, &["decks"]).is_err());
}

// ---------------------------------------------------------------- on a running server
struct Rig { s: LookServer, ctx: ReqCtx, dir: PathBuf }

fn rig(name: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("qlx-part-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("show.qlx.json");
    fs::write(&file, SAMPLE).unwrap();
    let s = start_look_server(LookServerOpts::for_tests(&file)).expect("start");
    let key = s.unlock_setup("2468").unwrap();
    Rig { s, ctx: ReqCtx { setup: Some(key), local: true, ..Default::default() }, dir }
}

impl Rig {
    fn post(&self, path: &str, body: Value) -> Value { self.s.request_as("POST", path, Some(body), self.ctx.clone()).1 }
    fn get(&self, path: &str) -> Value { self.s.request_as("GET", path, None, self.ctx.clone()).1 }
    fn show(&self) -> Value { self.get("/api/show") }
    fn levels(&self) -> Value { self.get("/api/levels?space=interview")["spaces"].clone() }
    fn cmd(&self, cmd: Value) -> Value {
        let r = self.post("/api/command", json!({ "cmd": cmd }));
        assert_eq!(r["ok"], true, "{r}");
        r
    }
    fn read_doc(&self, doc: &Value) -> Value {
        self.post("/api/part/read", json!({ "from": "file", "name": "other.qlx.json", "data": b64(doc.to_string().as_bytes()) }))
    }
    fn review(&self, token: &Value, parts: Value) -> Value { self.post("/api/part/review", json!({ "token": token, "parts": parts })) }
    fn apply(&self, token: &Value, parts: Value, confirm: bool) -> Value { self.post("/api/part/apply", json!({ "token": token, "parts": parts, "confirmOutput": confirm })) }
}

fn b64(b: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 { out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }); }
    }
    out
}

#[test]
fn output_holds_through_apply_and_undo_and_undo_returns_the_same_show() {
    let r = rig("hold");
    r.cmd(json!({ "op": "fire", "look": "day", "fade": 0 }));
    r.cmd(json!({ "op": "overlay", "overlay": "goal", "on": true }));
    std::thread::sleep(std::time::Duration::from_millis(700));
    let (before, levels) = (r.show(), r.levels());
    let mut other = sample();
    other["looks"]["night"]["name"] = json!("Night (other)");
    other["looks"]["extra"] = json!({ "name": "Extra", "space": "interview", "set": { "fill": { "intensity": 5 } } });
    let t = r.read_doc(&other);
    assert_eq!(t["ok"], true, "{t}");
    let parts = json!({ "sections": { "looks": {} } });
    let v = r.review(&t["token"], parts.clone());
    assert_eq!(v["needsConfirm"], false, "{v}");
    assert_eq!(v["changes"], 2);
    assert_eq!(r.show(), before, "a review writes nothing");

    let a = r.apply(&t["token"], parts.clone(), false);
    assert_eq!(a["ok"], true, "{a}");
    assert_eq!(r.levels(), levels, "output is the same after apply");
    let state = r.get("/api/state");
    assert_eq!(state["spaces"]["interview"]["look"], "day", "{}", state["spaces"]["interview"]);
    assert_eq!(r.show()["looks"]["night"]["name"], "Night (other)");

    // the copy kept before the apply is in HISTORY
    let kept = a["kept"].as_str().unwrap().to_string();
    assert!(r.get("/api/show/history")["items"].as_array().unwrap().iter().any(|x| x["file"] == kept.as_str()));

    let u = r.post("/api/command", json!({ "cmd": { "op": "undo" } }));
    assert_eq!(u["ok"], true, "{u}");
    assert_eq!(u["message"], "UNDONE: PART RESTORE");
    assert_eq!(r.show(), before, "undo returns the exact prior document");
    assert_eq!(r.levels(), levels, "output is the same after undo");
    // the token is spent
    assert_eq!(r.apply(&t["token"], parts, false)["message"], "RESTORE EXPIRED: PICK THE SOURCE AGAIN");
}

#[test]
fn a_change_to_what_is_on_stage_needs_a_second_yes() {
    let r = rig("confirm");
    r.cmd(json!({ "op": "fire", "look": "day", "fade": 0 }));
    std::thread::sleep(std::time::Duration::from_millis(300));
    let levels = r.levels();
    let mut other = sample();
    other["looks"]["day"]["set"]["fill"]["intensity"] = json!(95);
    let t = r.read_doc(&other);
    let parts = json!({ "sections": { "looks": {} } });
    let v = r.review(&t["token"], parts.clone());
    assert_eq!(v["needsConfirm"], true, "{v}");
    assert_eq!(v["review"]["liveChanged"][0]["id"], "day");
    assert_eq!(v["review"]["output"][0]["universe"], 6);
    let a = r.apply(&t["token"], parts.clone(), false);
    assert_eq!(a["message"], "OUTPUT CHANGES: CONFIRM");
    assert_eq!(r.levels(), levels, "nothing moved without the yes");
    let a = r.apply(&t["token"], parts, true);
    assert_eq!(a["ok"], true, "{a}");
    assert_ne!(r.levels(), levels);
}

#[test]
fn restore_never_takes_away_what_is_up() {
    let r = rig("up");
    let mut other = sample();
    other["looks"].as_object_mut().unwrap().shift_remove("day");
    other["triggers"] = json!({ "gpi": {}, "rosstalk": {}, "closures": {} });
    r.cmd(json!({ "op": "fire", "look": "day", "fade": 0 }));
    let before = r.show();
    let t = r.read_doc(&other);
    let parts = json!({ "sections": { "looks": { "mode": "replace" }, "triggers": { "mode": "replace" } } });
    let v = r.review(&t["token"], parts.clone());
    assert_eq!(v["blocked"], "DAY IS UP \u{b7} TAKE ANOTHER LOOK FIRST", "{v}");
    let a = r.apply(&t["token"], parts.clone(), true);
    assert_eq!(a["ok"], false);
    assert_eq!(r.show(), before);
    r.cmd(json!({ "op": "fire", "look": "night", "fade": 0 }));
    let a = r.apply(&t["token"], parts, true);
    assert_eq!(a["ok"], true, "{a}");
}

#[test]
fn a_restore_that_would_not_load_or_would_overlap_is_refused() {
    let r = rig("refuse");
    let before = r.show();
    // in the source KEY-L moved and EXTRA took its place; keeping the live KEY-L puts the two on one address
    let mut other = sample();
    other["fixtures"]["key-l"]["address"] = json!(400);
    other["fixtures"]["extra"] = json!({ "label": "Extra", "profile": "dimmer", "mode": "1ch", "space": "interview", "universe": 6, "address": 1 });
    let t = r.read_doc(&other);
    let a = r.apply(&t["token"], json!({ "sections": { "fixtures": { "conflict": "live" } } }), true);
    assert_eq!(a["message"], "PATCH: EXTRA OVERLAPS KEY-L AT 6/001 \u{b7} FIRST FREE 6/011", "{a}");
    let mut other = sample();
    other["looks"]["new"] = json!({ "name": "New", "space": "interview", "set": { "keys": { "preset": "gone-soon" } } });
    other["presets"]["gone-soon"] = json!({ "name": "G", "values": { "keys": { "intensity": 1 } } });
    let t = r.read_doc(&other);
    let a = r.apply(&t["token"], json!({ "sections": { "looks": {} }, "deps": false }), true);
    assert!(a["message"].as_str().unwrap().starts_with("THE SHOW WOULDN'T LOAD"), "{a}");
    assert_eq!(r.show(), before);
}

#[test]
fn an_edit_after_the_review_stops_the_apply() {
    let r = rig("stale");
    let mut other = sample();
    other["looks"]["night"]["name"] = json!("Night (other)");
    let t = r.read_doc(&other);
    let parts = json!({ "sections": { "looks": {} } });
    let v = r.review(&t["token"], parts.clone());
    r.cmd(json!({ "op": "label", "kind": "look", "id": "day", "name": "Day two" }));
    let a = r.post("/api/part/apply", json!({ "token": t["token"], "parts": parts, "expectedShow": v["expectedShow"] }));
    assert_eq!(a["message"], "SHOW CHANGED: REVIEW AGAIN", "{a}");
}

#[test]
fn an_exported_part_is_read_back_and_its_needs_cannot_replace() {
    let r = rig("export");
    let out = r.get("/api/part/export?parts=looks");
    let body = out["download"]["body"].as_str().unwrap_or_else(|| panic!("{out}"));
    assert_eq!(out["download"]["name"], "sample-studio-part-looks.qlx.json");
    let file: Value = serde_json::from_str(body).unwrap();
    let t = r.read_doc(&file);
    assert_eq!(t["ok"], true, "{t}");
    assert_eq!(t["part"], json!(["looks"]));
    let needed = |id: &str| t["sections"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap()["neededOnly"].clone();
    assert_eq!((needed("looks"), needed("presets")), (json!(false), json!(true)));
    let v = r.review(&t["token"], json!({ "sections": { "presets": { "mode": "replace" } } }));
    assert_eq!(v["message"], "PALETTES IN THIS FILE IS ONLY WHAT ITS PARTS NEED \u{b7} MERGE", "{v}");
    assert_eq!(r.apply(&t["token"], json!({ "sections": { "presets": { "mode": "replace" } } }), true)["ok"], false);
    assert_eq!(r.review(&t["token"], json!({ "sections": { "looks": { "mode": "replace" } } }))["ok"], true);
    assert_eq!(r.get("/api/part/export?parts=cues")["message"], "NO SECTION CUES");
    let (code, body) = r.s.request("GET", "/api/part/export?parts=looks", None);
    assert_eq!((code, body["message"].as_str()), (403, Some("SETUP LOCKED")));
}

#[test]
fn sources_are_history_backups_and_files_and_are_checked() {
    let r = rig("sources");
    let h = r.get("/api/show/history");
    let start = h["items"][0]["file"].as_str().unwrap().to_string();
    r.cmd(json!({ "op": "delete", "kind": "overlay", "id": "bg-gold" }));
    let t = r.post("/api/part/read", json!({ "from": "history", "file": start }));
    assert_eq!(t["ok"], true, "{t}");
    let overlays = t["sections"].as_array().unwrap().iter().find(|s| s["id"] == "overlays").unwrap().clone();
    assert_eq!((overlays["source"].as_u64(), overlays["live"].as_u64(), overlays["differs"].as_bool()), (Some(3), Some(2), Some(true)));
    let a = r.apply(&t["token"], json!({ "sections": { "overlays": {} } }), true);
    assert_eq!(a["ok"], true, "{a}");
    assert!(r.show()["overlays"]["bg-gold"].is_object());

    let b = r.post("/api/backup/now", json!({}));
    let file = b["items"][0]["file"].as_str().unwrap().to_string();
    assert_eq!(r.post("/api/part/read", json!({ "from": "backup", "file": file }))["ok"], true);
    let copy = fs::read(r.dir.join("show.qlx.json")).unwrap();
    fs::create_dir_all(r.dir.join("shows")).unwrap();
    fs::write(r.dir.join("shows/spare.qlx.json"), &copy).unwrap();
    assert_eq!(r.post("/api/part/read", json!({ "from": "file", "file": "spare" }))["ok"], true);
    assert_eq!(fs::read(r.dir.join("shows/spare.qlx.json")).unwrap(), copy, "a source is never written");

    let mut newer = sample();
    newer["qlx"] = json!(2);
    assert_eq!(r.read_doc(&newer)["message"], "MADE BY A NEWER QLX: UPDATE THIS ONE FIRST");
    assert_eq!(r.read_doc(&json!({ "hello": 1 }))["message"], "NOT A QLX SHOW FILE (.QLX.JSON)");
    assert_eq!(r.post("/api/part/read", json!({ "from": "history", "file": "../show.qlx.json" }))["message"], "NO SUCH COPY");
    assert_eq!(r.post("/api/part/read", json!({ "from": "file", "file": "../show" }))["ok"], false);
    for path in ["/api/part/read", "/api/part/review", "/api/part/apply"] {
        let (code, body) = r.s.request("POST", path, Some(json!({ "from": "history", "file": start })));
        assert_eq!((code, body["message"].as_str()), (403, Some("SETUP LOCKED")), "{path}");
    }
}
