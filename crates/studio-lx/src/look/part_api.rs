//! Restore by part, the server side: `POST /api/part/read` (a HISTORY copy, a BACKUP or a show file, checked and held),
//! `review` (nothing written) and `apply` (checked again, then one Setup undo step). A child of the server module.

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use super::super::part::{export, items, parse_opts, part_of, plan, word, Opts};
use super::{backup_dir, commit_keep_undo, new_uuid, Shared};
use crate::look::engine::{Frames, LookEngine};
use crate::look::files::lib_slug;
use crate::look::import::{js_normalize, review, SECTIONS};
use crate::look::show::{load_show, ShowLoad};
use crate::util::now_ms;

#[derive(Clone)]
pub(crate) struct StoredPart { doc: Value, label: String, at: f64 }

const HOLD_MS: f64 = 30.0 * 60_000.0;
const MAX_HELD: usize = 3;
const MAX_FILE: usize = 55_000_000;
/// The show file format this build writes.
const FORMAT: u64 = 1;

fn fail(m: impl Into<String>) -> Value { json!({ "ok": false, "message": m.into() }) }

/// The source document and what to call it. The source is only ever read.
fn source(sh: &Shared, b: &Value) -> Result<(Value, String), String> {
    let file = b["file"].as_str().unwrap_or("");
    match b["from"].as_str() {
        Some("history") => {
            let f = sh.files.hist_file(file).ok_or("NO SUCH COPY")?;
            Ok((sh.files.read_history_file(&f).ok_or("THAT COPY CAN'T BE READ")?, format!("HISTORY {f}")))
        }
        Some("backup") => Ok((super::super::backup::read(&backup_dir(sh), file).ok_or("NO SUCH BACKUP, OR IT CAN'T BE READ")?, format!("BACKUP {file}"))),
        Some("file") => {
            let (text, name) = if b["data"].is_string() {
                (crate::util::b64_decode(b["data"].as_str().unwrap_or("")), b["name"].as_str().unwrap_or("file").chars().take(200).collect::<String>())
            } else {
                let (p, _) = sh.files.lib_pick(file).ok_or("NO SUCH SHOW IN THE SHOWS FOLDER")?;
                if std::fs::metadata(&p).is_ok_and(|m| m.len() > MAX_FILE as u64) { return Err("FILE TOO BIG (55 MB MAX)".into()); }
                (std::fs::read(&p).map_err(|e| format!("CAN'T READ: {e}").to_uppercase())?, file.to_string())
            };
            if text.is_empty() { return Err("EMPTY FILE".into()); }
            if text.len() > MAX_FILE { return Err("FILE TOO BIG (55 MB MAX)".into()); }
            let doc = serde_json::from_slice(&text).map_err(|_| "NOT A QLX SHOW FILE (.QLX.JSON)".to_string())?;
            Ok((doc, format!("FILE {name}")))
        }
        _ => Err("FROM HISTORY, BACKUP OR FILE".into()),
    }
}

pub(crate) fn read(sh: &Shared, b: &Value) -> Value {
    let (doc, label) = match source(sh, b) { Ok(x) => x, Err(e) => return fail(e) };
    match doc["qlx"].as_u64() {
        Some(FORMAT) => {}
        Some(n) if n > FORMAT => return fail("MADE BY A NEWER QLX: UPDATE THIS ONE FIRST"),
        _ => return fail("NOT A QLX SHOW FILE (.QLX.JSON)"),
    }
    let loaded = load_show(doc);
    if let Some(e) = loaded.errors.first() { return fail(format!("SOURCE HAS ERRORS ({}): {}", loaded.errors.len(), e.to_uppercase())); }
    let src = loaded.doc;
    let cur = sh.doc.lock().unwrap().clone();
    let sections: Vec<Value> = SECTIONS.iter().map(|s| {
        let (a, l) = (items(&src, s), items(&cur, s));
        let live: std::collections::HashMap<&String, &Value> = l.iter().map(|(k, v)| (k, v)).collect();
        let differs = a.len() != l.len() || a.iter().any(|(k, v)| live.get(k) != Some(&v));
        // in a part file, a section that was not picked at export holds only what the picked ones need
        let needed_only = part_of(&src).is_some_and(|p| !p.contains(s));
        json!({ "id": s, "name": word(s), "source": a.len(), "live": l.len(), "differs": differs, "neededOnly": needed_only })
    }).collect();
    let token = new_uuid();
    let show = src["name"].as_str().unwrap_or("").to_string();
    let part = part_of(&src);
    let mut held = sh.parts.lock().unwrap();
    let now = now_ms();
    held.retain(|(_, v)| now - v.at <= HOLD_MS);
    while held.len() >= MAX_HELD { held.remove(0); }
    held.push((token.clone(), StoredPart { doc: src, label: label.clone(), at: now }));
    json!({ "ok": true, "token": token, "label": label, "show": show, "part": part, "sections": sections })
}

/// REPLACE would remove every live item a part file left out only because nothing needed it.
fn whole_sections(src: &Value, o: &Opts) -> Result<(), String> {
    let Some(picked) = part_of(src) else { return Ok(()) };
    match SECTIONS.iter().find(|s| o.replaces(s) && !picked.contains(s)) {
        Some(s) => Err(format!("{} IN THIS FILE IS ONLY WHAT ITS PARTS NEED \u{b7} MERGE", word(s))),
        None => Ok(()),
    }
}

/// `GET /api/part/export?parts=looks,presets`: the picked sections of the live show as a show file to download.
pub(crate) fn export_route(sh: &Shared, parts: &str) -> (u16, Value) {
    let cur = sh.doc.lock().unwrap().clone();
    let picked: Vec<&str> = parts.split(',').filter(|s| !s.is_empty()).collect();
    let doc = match export(&cur, &picked) { Ok(d) => d, Err(e) => return (400, fail(e)) };
    // what can't be read back is not worth saving
    let loaded = load_show(doc.clone());
    if let Some(e) = loaded.errors.first() { return (400, fail(format!("CAN'T EXPORT: {}", e.to_uppercase()))); }
    let show = Some(lib_slug(cur["name"].as_str().unwrap_or(""))).filter(|s| !s.is_empty()).unwrap_or_else(|| "show".into());
    let names = doc["_part"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|s| word(s).to_lowercase()).collect::<Vec<_>>().join("-");
    let body = serde_json::to_string_pretty(&doc).unwrap_or_default();
    (200, json!({ "download": { "name": format!("{show}-part-{names}.qlx.json"), "type": "application/json; charset=utf-8", "body": body } }))
}

struct Checked { loaded: ShowLoad, report: Value }

/// Plan and check, without the engine: the compile is the slow part and output must not wait for it.
fn check(cur: &Value, src: &Value, o: &Opts) -> Checked {
    let p = plan(cur, src, o);
    let verdict = review(cur, &p.next);
    let loaded = load_show(p.next);
    let mut report = p.report;
    for (k, v) in verdict.as_object().into_iter().flatten() { report[k] = v.clone(); }
    Checked { loaded, report }
}

/// What is up, in or running now, as (section, id, space).
fn running(eng: &LookEngine) -> Vec<(&'static str, String, String)> {
    let now = eng.now();
    let mut out = vec![];
    for (sp, rt) in &eng.runtime.spaces {
        if let Some(l) = rt.base.as_ref().and_then(|b| b.look.as_ref()) { out.push(("looks", l.clone(), sp.clone())); }
        for i in &rt.overlays {
            if eng.show.overlays.get(&i.overlay).is_some_and(|o| !crate::look::resolve::overlay_done(o, i, now)) { out.push(("overlays", i.overlay.clone(), sp.clone())); }
        }
        for i in &rt.bus {
            if !crate::look::bus::bus_done(eng.show.effects.get(&i.recipe), i, now) { out.push(("effects", i.recipe.clone(), sp.clone())); }
        }
    }
    out.sort();
    out
}

/// Slots that differ, per space and universe.
fn output_changes(a: &Frames, b: &Frames) -> Vec<Value> {
    let keys: std::collections::BTreeSet<(&String, u16)> = [a, b].iter().flat_map(|f| f.iter().flat_map(|(s, u)| u.keys().map(move |u| (s, *u)))).collect();
    keys.into_iter().filter_map(|(space, u)| {
        let (x, y) = (a.get(space).and_then(|m| m.get(&u)), b.get(space).and_then(|m| m.get(&u)));
        let n = match (x, y) {
            (Some(x), Some(y)) => x.iter().zip(y).filter(|(p, q)| p != q).count(),
            // a universe that starts or stops being sent
            _ => return Some(json!({ "space": space, "universe": u, "channels": 0, "stops": y.is_none() })),
        };
        (n > 0).then(|| json!({ "space": space, "universe": u, "channels": n }))
    }).collect()
}

/// Add what only the running engine knows: items that are up and would go (refused), items that are up and would change,
/// and the DMX that would change the moment it is applied.
fn live_view(eng: &LookEngine, cur: &Value, c: &mut Checked) {
    let next = &c.loaded.doc;
    let (mut gone, mut changed) = (vec![], vec![]);
    let mut seen = HashSet::new();
    for (sect, id, space) in running(eng) {
        if !seen.insert((sect, id.clone())) { continue; }
        let now = &cur[sect][id.as_str()];
        if now.is_null() { continue; }
        let row = json!({ "section": sect, "id": id, "space": space, "name": now["name"].as_str() });
        match next[sect].get(&id) {
            None => gone.push(row),
            Some(n) if js_normalize(n.clone()) != js_normalize(now.clone()) => changed.push(row),
            _ => {}
        }
    }
    let output = if c.loaded.errors.is_empty() { let (a, b) = eng.frames_compare(&c.loaded.show); output_changes(&a, &b) } else { vec![] };
    c.report["running"] = json!(gone);
    c.report["liveChanged"] = json!(changed);
    c.report["output"] = json!(output);
}

fn list_len(v: &Value) -> usize { v.as_array().map_or(0, |a| a.len()) }

/// Why APPLY would be refused, if it would.
fn blocked(report: &Value) -> Option<String> {
    if let Some(r) = report["running"].as_array().and_then(|a| a.first()) {
        let (sect, name) = (r["section"].as_str().unwrap_or(""), r["name"].as_str().or(r["id"].as_str()).unwrap_or("").to_uppercase());
        return Some(match sect {
            "looks" => format!("{name} IS UP \u{b7} TAKE ANOTHER LOOK FIRST"),
            "overlays" => format!("{name} IS IN \u{b7} TAKE IT OUT FIRST"),
            _ => format!("{name} IS RUNNING \u{b7} STOP IT FIRST"),
        });
    }
    if let Some(o) = report["overlaps"].as_array().and_then(|a| a.first()) {
        let free = o["free"].as_str().map_or("NO ROOM IN THE SPACE".to_string(), |f| format!("FIRST FREE {f}"));
        return Some(format!("PATCH: {} OVERLAPS {} AT {} \u{b7} {free}", o["id"].as_str().unwrap_or("").to_uppercase(), o["with"].as_str().unwrap_or("").to_uppercase(), o["at"].as_str().unwrap_or("")));
    }
    let n = report["errorCount"].as_u64().unwrap_or(0);
    (n > 0).then(|| format!("THE SHOW WOULDN'T LOAD ({n}): {}", report["errors"][0].as_str().unwrap_or("").to_uppercase()))
}

fn refusal(report: &Value, confirmed: bool) -> Option<String> {
    if let Some(m) = blocked(report) { return Some(m); }
    if changes(report) == 0 { return Some("NOTHING WOULD CHANGE".into()); }
    (moves_output(report) && !confirmed).then(|| "OUTPUT CHANGES: CONFIRM".into())
}

/// Does applying move light? Then it needs a second yes.
fn moves_output(report: &Value) -> bool { list_len(&report["output"]) > 0 || list_len(&report["liveChanged"]) > 0 }

fn changes(report: &Value) -> usize {
    report["sections"].as_object().map_or(0, |m| m.values().map(|s| ["added", "changed", "removed"].iter().map(|k| s["counts"][*k].as_u64().unwrap_or(0) as usize).sum::<usize>()).sum())
}

fn held(sh: &Shared, b: &Value) -> Result<StoredPart, String> {
    let now = now_ms();
    sh.parts.lock().unwrap().iter().find(|(k, v)| b["token"].as_str() == Some(k.as_str()) && now - v.at <= HOLD_MS).map(|(_, v)| v.clone())
        .ok_or_else(|| "RESTORE EXPIRED: PICK THE SOURCE AGAIN".to_string())
}

/// The held source and the picks, or why not.
fn picked(sh: &Shared, b: &Value) -> Result<(StoredPart, Opts), String> {
    let st = held(sh, b)?;
    let o = parse_opts(&b["parts"])?;
    whole_sections(&st.doc, &o)?;
    Ok((st, o))
}

fn view(report: Value, seq: u64) -> Value {
    let mut r = json!({ "ok": true, "changes": changes(&report), "blocked": blocked(&report), "needsConfirm": moves_output(&report), "expectedShow": seq });
    r["review"] = report;
    r
}

pub(crate) fn review_route(sh: &Shared, b: &Value) -> Value {
    let (st, o) = match picked(sh, b) { Ok(x) => x, Err(e) => return fail(e) };
    let seq = *sh.show_seq.lock().unwrap();
    let cur = sh.doc.lock().unwrap().clone();
    let mut c = check(&cur, &st.doc, &o);
    live_view(&sh.engine.lock().unwrap(), &cur, &mut c);
    view(c.report, seq)
}

pub(crate) fn apply(sh: &Shared, b: &Value) -> Value {
    if sh.pair.lock().unwrap().as_ref().is_some_and(|p| !p.leading()) { return fail("RESTORE ON THE LEADER"); }
    let (st, o) = match picked(sh, b) { Ok(x) => x, Err(e) => return fail(e) };
    let seq = *sh.show_seq.lock().unwrap();
    if b["expectedShow"].as_u64().is_some_and(|n| n != seq) { return fail("SHOW CHANGED: REVIEW AGAIN"); }
    let cur = sh.doc.lock().unwrap().clone();
    let mut c = check(&cur, &st.doc, &o);
    let confirmed = b["confirmOutput"] == json!(true);
    let refuse = |m: String, report: Value| { let mut r = view(report, seq); r["ok"] = json!(false); r["message"] = json!(m); r };
    {
        let eng = sh.engine.lock().unwrap();
        live_view(&eng, &cur, &mut c);
    }
    if let Some(m) = refusal(&c.report, confirmed) { return refuse(m, c.report); }
    // the copy is written with the engine free: a slow disk must not hold the output
    let Some(kept) = sh.files.snapshot(&cur, &format!("before part restore {}", st.label.split(' ').next().unwrap_or("")), false, None) else { return fail("REFUSED: CAN'T WRITE THE HISTORY COPY") };
    let mut eng = sh.engine.lock().unwrap();
    // an edit or a TAKE that landed while this was being written is not written over, or walked into
    if *sh.show_seq.lock().unwrap() != seq { return fail("SHOW CHANGED: REVIEW AGAIN"); }
    live_view(&eng, &cur, &mut c);
    if let Some(m) = refusal(&c.report, confirmed) { return refuse(m, c.report); }
    let summary = summary(&c.report);
    let out: Map<String, Value> = c.report["sections"].as_object().cloned().unwrap_or_default();
    commit_keep_undo(sh, &mut eng, cur, c.loaded, "PART RESTORE");
    eng.log_push(json!({ "at": now_ms(), "input": "RESTORE", "cmd": null, "ok": true, "message": format!("PART RESTORE FROM {}: {summary}", st.label.to_uppercase()).chars().take(160).collect::<String>() }));
    drop(eng);
    sh.parts.lock().unwrap().retain(|(k, _)| b["token"].as_str() != Some(k.as_str()));
    json!({ "ok": true, "message": format!("PART RESTORE: {summary} \u{b7} UNDO STEPS BACK"), "kept": kept, "sections": out })
}

/// "LOOKS +2 ~1 · PATCH +4"
fn summary(report: &Value) -> String {
    SECTIONS.iter().filter_map(|s| {
        let c = &report["sections"][*s]["counts"];
        let parts: Vec<String> = [("added", "+"), ("changed", "~"), ("removed", "-")].iter()
            .filter_map(|(k, mark)| c[*k].as_u64().filter(|n| *n > 0).map(|n| format!("{mark}{n}"))).collect();
        (!parts.is_empty()).then(|| format!("{} {}", word(s), parts.join(" ")))
    }).collect::<Vec<_>>().join(" \u{b7} ")
}
