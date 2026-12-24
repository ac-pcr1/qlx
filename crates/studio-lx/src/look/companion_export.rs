//! Bitfocus Companion import files for Stream Deck layouts. Port of `src/look/companion-export.js`; the files are
//! the same (Companion 4.3 page format, version 12) apart from the random ids.

use super::deck::{enc, key_hold, key_label, key_query, model};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const CONNECTION: &str = "qlx";
const STATE_VAR: &str = "qlx";
const KEY_VAR: &str = "qlx_key";
const KEY_HEADER: &str = "x-qlx-companion-key";
const URL_VAR: &str = "qlx_url";
const MISS_LIMIT: u32 = 2;
const MISS_START: u32 = 9;
const WHITE: u32 = 0xffffff;
const BLACK: u32 = 0;
const OFF_BG: u32 = 0x1b2026;
const PAIR_OK: u32 = 0x2fd17c;
const PAIR_DOWN: u32 = 0xe5383b;
const ALERT_DIM: u32 = 0x5a1214;
/// Flash phase: on for even seconds. `$(internal:time_s)` changes each second, so the key re-draws without a poll.
const FLASH: &str = "$(internal:time_s) % 2 == 0";

/// (url, state, n, miss) variable names of copy A / B.
fn pv(l: char) -> (&'static str, &'static str, &'static str, &'static str) {
    if l == 'A' { ("qlx_a_url", "qlx_a", "qlx_a_n", "qlx_a_miss") } else { ("qlx_b_url", "qlx_b", "qlx_b_n", "qlx_b_miss") }
}

pub struct Opts { pub base: String, pub key: bool, pub build: String, pub pair: Option<(String, String)>, pub start: usize }

struct Ids;
impl Ids {
    fn next(&mut self) -> String {
        const A: &[u8] = b"useandom-26T198340PX75pxJACKVERYMINDBUSHWOLF_GQZbfghjklqvwyzrict";
        let mut b = [0u8; 21];
        getrandom::getrandom(&mut b).ok();
        b.iter().map(|x| A[(*x & 63) as usize] as char).collect()
    }
}

fn s(v: &str) -> String { serde_json::to_string(v).unwrap() }
fn cv(n: &str) -> String { format!("$(custom:{n})") }
fn field(v: &str, k: &str) -> String { format!("{}[{}]", cv(v), s(k)) }
fn miss_of(l: char) -> String { format!("({} ?? {MISS_START})", cv(pv(l).3)) }

fn rgb(c: &Value) -> Option<u32> {
    let t = c.as_str()?;
    if t.len() == 7 && t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_hexdigit()) { u32::from_str_radix(&t[1..], 16).ok() } else { None }
}
fn lit_color(d: &str) -> u32 {
    match d { "look" => 0x2fd17c, "overlay" | "fx" | "rec" | "handover" => 0xf2a33a, _ => 0xe5383b }
}
fn lit_var(key: &Value) -> Option<String> {
    let id = key["id"].as_str().unwrap_or("");
    match key["do"].as_str()? {
        "look" => Some(format!("look_{id}")),
        "overlay" => Some(format!("overlay_{id}")),
        "fx" => Some(format!("fx_{id}")),
        "rec" => Some(format!("rec_{id}")),
        d @ ("onair" | "blackout" | "safe") => Some(format!("{}_{d}", key["space"].as_str().unwrap_or(""))),
        "handover" => Some("pair_armed".into()),
        "output" => Some("out_killed".into()),
        _ => None,
    }
}

fn header_opt(key: bool) -> String { if key { json!({ KEY_HEADER: format!("$(custom:{KEY_VAR})") }).to_string() } else { String::new() } }

fn http_get(ids: &mut Ids, url: &str, o: &Opts, store: &str) -> Value {
    json!({
        "id": ids.next(), "type": "action", "definitionId": "get", "connectionId": CONNECTION, "upgradeIndex": 2,
        "options": {
            "url": { "isExpression": false, "value": url },
            "header": { "isExpression": false, "value": header_opt(o.key) },
            "jsonResultDataVariable": { "isExpression": false, "value": store },
            "result_stringify": { "isExpression": false, "value": store.is_empty() },
            "statusCodeVariable": { "isExpression": false, "value": "" },
        },
    })
}
fn at(o: &Opts, p: &str) -> String { if o.pair.is_some() { format!("$(custom:{URL_VAR}){p}") } else { p.to_string() } }
fn refresh(ids: &mut Ids, o: &Opts) -> Value { http_get(ids, &at(o, "/api/companion"), o, STATE_VAR) }

fn set_var(ids: &mut Ids, name: &str, expr: &str) -> Value {
    json!({ "id": ids.next(), "type": "action", "definitionId": "custom_variable_set_value", "connectionId": "internal",
        "options": { "name": { "isExpression": false, "value": name }, "create": { "isExpression": false, "value": true }, "value": { "isExpression": true, "value": expr } } })
}
fn sequence(ids: &mut Ids, children: Vec<Value>) -> Value {
    json!({ "id": ids.next(), "type": "action", "definitionId": "action_group", "connectionId": "internal",
        "options": { "execution_mode": { "isExpression": false, "value": "sequential" } }, "children": { "default": children } })
}

fn pair_poll(ids: &mut Ids, o: &Opts) -> Vec<Value> {
    let (a, b) = o.pair.clone().unwrap();
    let (au, astate, an, am) = pv('A');
    let (bu, bstate, bn, bm) = pv('B');
    let url = |u: &str| format!("($(this:current) ?? \"\") == \"\" ? {} : $(this:current)", s(u));
    let miss = |l: char| {
        let (_, st, n, _) = pv(l);
        let nn = format!("({} ?? -1)", field(st, "pair_n"));
        format!("({nn} == -1 || {nn} == ({} ?? -1)) ? (($(this:current) ?? {MISS_START}) >= 99 ? 99 : ($(this:current) ?? {MISS_START}) + 1) : 0", cv(n))
    };
    let nexp = |l: char| { let (_, st, _, _) = pv(l); format!("{} ?? -1", field(st, "pair_n")) };
    let route = format!("{} < {MISS_LIMIT} && {} == 1 ? {} : {} < {MISS_LIMIT} && {} == 1 ? {} : {} < {MISS_LIMIT} ? {} : {} < {MISS_LIMIT} ? {} : ($(this:current) ?? \"\")",
        miss_of('A'), field("qlx_a", "pair_lead"), cv(au), miss_of('B'), field("qlx_b", "pair_lead"), cv(bu), miss_of('A'), cv(au), miss_of('B'), cv(bu));
    let children = vec![
        set_var(ids, au, &url(&a)), set_var(ids, bu, &url(&b)),
        set_var(ids, am, &miss('A')), set_var(ids, an, &nexp('A')),
        set_var(ids, bm, &miss('B')), set_var(ids, bn, &nexp('B')),
        set_var(ids, URL_VAR, &route),
    ];
    let seq = sequence(ids, children);
    let ga = http_get(ids, &format!("{}/api/companion", cv(au)), o, astate);
    let gb = http_get(ids, &format!("{}/api/companion", cv(bu)), o, bstate);
    let r = refresh(ids, o);
    vec![seq, ga, gb, r]
}

fn set_page(ids: &mut Ids, offset: i64) -> Value {
    let page = if offset != 0 { json!({ "isExpression": true, "value": format!("$(this:page) {} {}", if offset > 0 { "+" } else { "-" }, offset.abs()) }) } else { json!({ "isExpression": false, "value": "0" }) };
    json!({ "id": ids.next(), "type": "action", "definitionId": "set_page", "connectionId": "internal",
        "options": { "surfaceId": { "isExpression": false, "value": "self" }, "page": page } })
}

fn lit_feedback(ids: &mut Ids, bg: u32, expr: &str) -> Value {
    json!({ "id": ids.next(), "type": "feedback", "definitionId": "check_expression", "connectionId": "internal",
        "options": { "expression": { "isExpression": false, "value": expr } },
        "isInverted": { "isExpression": false, "value": false }, "style": { "bgcolor": bg, "color": BLACK } })
}

fn flash_feedback(ids: &mut Ids, bg: u32, expr: &str) -> Value {
    json!({ "id": ids.next(), "type": "feedback", "definitionId": "check_expression", "connectionId": "internal",
        "options": { "expression": { "isExpression": false, "value": expr } },
        "isInverted": { "isExpression": false, "value": false }, "style": { "bgcolor": bg, "color": WHITE } })
}

struct Steps { down: Vec<Value>, up: Vec<Value>, left: Vec<Value>, right: Vec<Value>, hold: u32 }
fn button(text: &str, bg: u32, st: Steps, feedbacks: Vec<Value>, rotary: bool, text_expr: bool) -> Value {
    let mut sets = Map::new();
    // Hold guard: the press runs after `hold` ms held, released earlier does nothing. Companion names that set by its ms.
    if st.hold > 0 { sets.insert("down".into(), json!([])); sets.insert(st.hold.to_string(), json!(st.down)); } else { sets.insert("down".into(), json!(st.down)); }
    sets.insert("up".into(), json!(st.up));
    if rotary { sets.insert("rotate_left".into(), json!(st.left)); sets.insert("rotate_right".into(), json!(st.right)); }
    json!({
        "type": "button", "options": { "stepProgression": "auto", "rotaryActions": rotary },
        "style": { "text": text, "textExpression": text_expr, "size": "auto", "alignment": "center:center", "pngalignment": "center:center", "color": WHITE, "bgcolor": bg, "show_topbar": false, "png64": null },
        "feedbacks": feedbacks,
        "steps": { "0": { "action_sets": Value::Object(sets), "options": { "runWhileHeld": [] } } },
        "localVariables": [],
    })
}
fn steps(down: Vec<Value>, up: Vec<Value>) -> Steps { Steps { down, up, left: vec![], right: vec![], hold: 0 } }

fn connection(base: &str) -> Value {
    json!({ CONNECTION: { "label": CONNECTION, "moduleId": "generic-http", "enabled": true, "sortOrder": 0, "isFirstInit": false, "lastUpgradeIndex": 2,
        "config": { "prefix": base, "proxyAddress": "", "rejectUnauthorized": true, "insecureHTTPParser": false } } })
}

fn grid_size(m: &str, cols: usize, rows: usize) -> Value {
    match m {
        "studio" => json!({ "minColumn": 0, "maxColumn": 17, "minRow": 0, "maxRow": rows - 1 }),
        "plus" => json!({ "minColumn": 0, "maxColumn": cols - 1, "minRow": 0, "maxRow": 3 }),
        _ => json!({ "minColumn": 0, "maxColumn": cols - 1, "minRow": 0, "maxRow": rows - 1 }),
    }
}

fn base_url(o: &Opts) -> String { let b = if o.base.is_empty() { "http://CONTROLLER:8080" } else { &o.base }; b.strip_suffix('/').unwrap_or(b).to_string() }

fn page_content(doc: &Value, deck_id: &str, d: &Value, n: usize, o: &Opts, ids: &mut Ids) -> Result<Value, String> {
    let m = d["model"].as_str().unwrap_or("");
    let (_, cols, rows, dials) = model(m).ok_or_else(|| format!("deck {deck_id}: unknown model"))?;
    let page = d["pages"].get(n).ok_or_else(|| format!("deck {deck_id}: no page {}", n + 1))?;
    let mut controls: BTreeMap<usize, BTreeMap<usize, Value>> = BTreeMap::new();
    for k in 0..cols * rows {
        let Some(key) = page["keys"].get(k.to_string()).filter(|x| !x.is_null()) else { continue };
        let text = key_label(doc, key).to_uppercase();
        let bg = rgb(&key["color"]).unwrap_or(OFF_BG);
        let pos = (k / cols, k % cols + (m == "studio") as usize);
        let kd = key["do"].as_str().unwrap_or("");
        let c = if kd == "page" {
            let sp = set_page(ids, key["page"].as_i64().unwrap_or(0) - n as i64);
            button(&text, bg, steps(vec![sp], vec![]), vec![], false, false)
        } else if kd == "pair" {
            let st = cv(STATE_VAR);
            let r = refresh(ids, o);
            let f1 = lit_feedback(ids, PAIR_OK, &format!("{st}[\"pair_on\"] == 1 && {st}[\"pair_peer_ok\"] == 1"));
            let f2 = lit_feedback(ids, PAIR_DOWN, &format!("{st}[\"pair_on\"] == 1 && {st}[\"pair_peer_ok\"] != 1"));
            let f3 = flash_feedback(ids, ALERT_DIM, &format!("{st}[\"pair_alert\"] == 1 && !({FLASH})"));
            button(&format!("{st}[\"pair_text\"] ?? {}", s(&text)), bg, steps(vec![r], vec![]), vec![f1, f2, f3], false, true)
        } else if kd == "alert" {
            // Any alert: pair trouble, output killed or off. Flashes while on, shows the reason. Press = refresh only.
            let st = cv(STATE_VAR);
            let r = refresh(ids, o);
            let f1 = flash_feedback(ids, PAIR_DOWN, &format!("{st}[\"attn\"] == 1 && {FLASH}"));
            let f2 = flash_feedback(ids, ALERT_DIM, &format!("{st}[\"attn\"] == 1 && !({FLASH})"));
            button(&format!("{st}[\"attn\"] == 1 ? {st}[\"attn_text\"] : \"OK\""), bg, steps(vec![r], vec![]), vec![f1, f2], false, true)
        } else {
            let kq = key_query(key);
            let url = at(o, &format!("/api/deck/press?deck={}&page={n}&key={k}&v={}{}", enc(deck_id), super::deck::layout_rev(d), if kq.is_empty() { String::new() } else { format!("&{kq}") }));
            let press = http_get(ids, &url, o, "");
            let up = refresh(ids, o);
            let fb = match lit_var(key) { Some(v) => vec![lit_feedback(ids, lit_color(kd), &format!("{}[{}] == 1", cv(STATE_VAR), s(&v)))], None => vec![] };
            let mut stp = steps(vec![press], vec![up]);
            stp.hold = key_hold(key);
            button(&text, bg, stp, fb, false, false)
        };
        controls.entry(pos.0).or_default().insert(pos.1, c);
    }
    for i in 0..dials {
        let Some(sp) = d["dials"].get(i).and_then(|x| x.as_str()).filter(|x| !x.is_empty()) else { continue };
        let pos = match m { "studio" => (0, if i > 0 { 17 } else { 0 }), "plus" => (3, i), _ => continue };
        let dial = at(o, &format!("/api/deck/dial?deck={}&dial={i}", enc(deck_id)));
        let name = doc["spaces"][sp]["name"].as_str().filter(|x| !x.is_empty()).unwrap_or(sp).to_uppercase();
        let down = vec![http_get(ids, &format!("{dial}&push=1"), o, "")];
        let up = vec![refresh(ids, o)];
        let left = vec![http_get(ids, &format!("{dial}&step=-1"), o, "")];
        let right = vec![http_get(ids, &format!("{dial}&step=1"), o, "")];
        controls.entry(pos.0).or_default().insert(pos.1, button(&format!("{name}\\nLOOKS"), OFF_BG, Steps { down, up, left, right, hold: 0 }, vec![], true, false));
    }
    let ctl: Map<String, Value> = controls.into_iter().map(|(r, row)| (r.to_string(), Value::Object(row.into_iter().map(|(c, v)| (c.to_string(), v)).collect()))).collect();
    let name = page["name"].as_str().filter(|x| !x.is_empty()).map(String::from).unwrap_or_else(|| format!("{} {}", d["name"].as_str().filter(|x| !x.is_empty()).unwrap_or(deck_id), n + 1));
    Ok(json!({ "name": name.to_uppercase(), "controls": Value::Object(ctl), "gridSize": grid_size(m, cols, rows) }))
}

pub fn page_export(doc: &Value, deck_id: &str, d: &Value, n: usize, o: &Opts) -> Result<Value, String> {
    let mut ids = Ids;
    let page = page_content(doc, deck_id, d, n, o, &mut ids)?;
    Ok(json!({ "version": 12, "type": "page", "companionBuild": o.build, "page": page, "instances": connection(&base_url(o)), "oldPageNumber": n + 1 }))
}

fn poll_triggers(o: &Opts, ids: &mut Ids) -> Value {
    let tid = ids.next();
    let actions = if o.pair.is_some() { pair_poll(ids, o) } else { vec![refresh(ids, o)] };
    let eid = ids.next();
    json!({ tid: { "type": "trigger", "options": { "name": "QLX TALLY POLL", "enabled": true, "sortOrder": 0 }, "actions": actions, "condition": [],
        "events": [{ "id": eid, "type": "interval", "enabled": true, "options": { "seconds": 1 } }], "localVariables": [] } })
}

pub fn poll_export(o: &Opts) -> Value {
    let mut ids = Ids;
    json!({ "version": 12, "type": "trigger_list", "companionBuild": o.build, "triggers": poll_triggers(o, &mut ids), "instances": connection(&base_url(o)) })
}

/// Optional trigger file: jump a surface to an alert page when `attn` goes on, and (if `back` is given) back when it clears.
/// `surface` is Companion's surface id (Surfaces tab), pages are 1-based Companion pages.
pub fn alert_jump_export(o: &Opts, surface: &str, page: u32, back: Option<u32>) -> Value {
    let mut ids = Ids;
    let tid = ids.next();
    let jump = |ids: &mut Ids, p: u32| json!({ "id": ids.next(), "type": "action", "definitionId": "set_page", "connectionId": "internal",
        "options": { "surfaceId": { "isExpression": false, "value": surface }, "page": { "isExpression": false, "value": p.to_string() } } });
    let expr = format!("{}[\"attn\"] == 1", cv(STATE_VAR));
    let cond = json!({ "id": ids.next(), "type": "feedback", "definitionId": "check_expression", "connectionId": "internal",
        "options": { "expression": { "isExpression": false, "value": expr } }, "isInverted": { "isExpression": false, "value": false } });
    let ev = |ids: &mut Ids, t: &str| json!({ "id": ids.next(), "type": t, "enabled": true, "options": {} });
    let mut triggers = Map::new();
    triggers.insert(tid, json!({ "type": "trigger", "options": { "name": "QLX ALERT JUMP", "enabled": true, "sortOrder": 1 },
        "actions": [jump(&mut ids, page)], "condition": [cond.clone()], "events": [ev(&mut ids, "condition_true")], "localVariables": [] }));
    if let Some(b) = back {
        let tid2 = ids.next();
        triggers.insert(tid2, json!({ "type": "trigger", "options": { "name": "QLX ALERT CLEAR", "enabled": true, "sortOrder": 2 },
            "actions": [jump(&mut ids, b)], "condition": [cond], "events": [ev(&mut ids, "condition_false")], "localVariables": [] }));
    }
    json!({ "version": 12, "type": "trigger_list", "companionBuild": o.build, "triggers": Value::Object(triggers), "instances": connection(&base_url(o)) })
}

pub fn deck_export(doc: &Value, deck_id: &str, d: &Value, o: &Opts) -> Result<Value, String> {
    let mut ids = Ids;
    if model(d["model"].as_str().unwrap_or("")).is_none() { return Err(format!("deck {deck_id}: unknown model")); }
    let start = o.start.max(1);
    let mut pages = Map::new();
    for n in 0..d["pages"].as_array().map_or(0, |a| a.len()) { pages.insert((start + n).to_string(), page_content(doc, deck_id, d, n, o, &mut ids)?); }
    if pages.is_empty() { return Err(format!("deck {deck_id}: no pages")); }
    let triggers = poll_triggers(o, &mut ids);
    let mut cvars = Map::new();
    cvars.insert(STATE_VAR.into(), json!({ "description": "QLX /api/companion (key feedback)", "defaultValue": "", "persistCurrentValue": false, "sortOrder": 0 }));
    if o.key { cvars.insert(KEY_VAR.into(), json!({ "description": format!("QLX {KEY_HEADER} value (set on this machine)"), "defaultValue": "", "persistCurrentValue": true, "sortOrder": 1 })); }
    if let Some((a, b)) = &o.pair {
        let mut so = 10;
        let mut v = |name: &str, desc: &str, dv: Value, p: bool| { cvars.insert(name.into(), json!({ "description": desc, "defaultValue": dv, "persistCurrentValue": p, "sortOrder": so })); so += 1; };
        v(URL_VAR, "QLX pair: copy the keys talk to (set by QLX TALLY POLL)", json!(""), false);
        v("qlx_a_url", "QLX pair: copy A base URL", json!(a), true);
        v("qlx_b_url", "QLX pair: copy B base URL", json!(b), true);
        v("qlx_a", "QLX pair: copy A /api/companion", json!(""), false);
        v("qlx_b", "QLX pair: copy B /api/companion", json!(""), false);
        v("qlx_a_n", "QLX pair: copy A last pair_n", json!(-1), false);
        v("qlx_b_n", "QLX pair: copy B last pair_n", json!(-1), false);
        v("qlx_a_miss", "QLX pair: polls since copy A answered", json!(MISS_START), false);
        v("qlx_b_miss", "QLX pair: polls since copy B answered", json!(MISS_START), false);
    }
    Ok(json!({ "version": 12, "type": "full", "companionBuild": o.build, "pages": Value::Object(pages), "triggers": triggers,
        "custom_variables": Value::Object(cvars), "instances": connection(&base_url(o)) }))
}

pub fn file_slug(t: &str) -> String {
    let mut o = String::new();
    for c in t.to_lowercase().chars() { if c.is_ascii_lowercase() || c.is_ascii_digit() { o.push(c) } else if !o.ends_with('-') { o.push('-') } }
    let o = o.trim_matches('-').to_string();
    if o.is_empty() { "deck".into() } else { o }
}

/// JSON.stringify(v, null, 1).
pub fn pretty(v: &Value) -> String {
    use serde::Serialize;
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, serde_json::ser::PrettyFormatter::with_indent(b" "));
    v.serialize(&mut ser).ok();
    String::from_utf8(buf).unwrap_or_default()
}

/// The Companion build sheet (markdown) for one deck.
pub fn sheet(doc: &Value, id: &str, d: &Value, base: &str) -> String {
    let (mname, cols, rows, dials) = model(d["model"].as_str().unwrap_or("")).unwrap_or(("", 0, 0, 0));
    let dname = d["name"].as_str().filter(|x| !x.is_empty()).unwrap_or(id);
    let mut l: Vec<String> = vec![format!("# Companion: {dname} ({mname}, {rows} \u{d7} {cols}{})", if dials > 0 { format!(", {dials} dials") } else { String::new() }), String::new(),
        format!("Each key is a Generic HTTP GET. Keys light from what is live on the controller (whoever fired it): poll `{base}/api/companion` (JSON into custom variables, every 250 to 500 ms) and add a \"Variable: check value = 1\" feedback per key."), String::new()];
    for (n, p) in d["pages"].as_array().cloned().unwrap_or_default().iter().enumerate() {
        l.push(format!("## Page {}: {}", n + 1, p["name"].as_str().unwrap_or("")));
        l.push(String::new());
        l.push("| Row | Key | Label | Press (GET) | Lit when |".into());
        l.push("|---|---|---|---|---|".into());
        for k in 0..cols * rows {
            let Some(key) = p["keys"].get(k.to_string()).filter(|x| !x.is_null()) else { continue };
            let kq = key_query(key);
            let kd = key["do"].as_str().unwrap_or("");
            let press = if kd == "alert" { "none (refresh)".to_string() } else if kd == "page" { format!("Companion: go to page {}", key["page"].as_i64().unwrap_or(-1) + 1) } else { format!("`{base}/api/deck/press?deck={id}&page={n}&key={k}&v={}{}`", super::deck::layout_rev(d), if kq.is_empty() { String::new() } else { format!("&{kq}") }) };
            let lit = match kd {
                "look" | "overlay" | "fx" | "rec" => lit_var(key).unwrap_or_default(),
                "onair" | "blackout" | "safe" => lit_var(key).unwrap_or_default(),
                "fxstop" => format!("{}_fx_running", key["space"].as_str().unwrap_or("")),
                "handover" => "pair_armed".into(),
                "pair" => "pair_peer_ok".into(),
                "output" => "out_killed".into(),
                "alert" => "attn".into(),
                _ => String::new(),
            };
            l.push(format!("| {} | {} | {} | {press} | {} |", k / cols + 1, k % cols + 1, key_label(doc, key).to_uppercase(), if lit.is_empty() { String::new() } else { format!("`$(generic:{lit})` = 1") }));
        }
        l.push(String::new());
    }
    if dials > 0 {
        l.push("## Dials".into()); l.push(String::new());
        l.push("| Dial | Space | Turn left | Turn right | Push | Text |".into());
        l.push("|---|---|---|---|---|---|".into());
        for i in 0..dials {
            let Some(sp) = d["dials"].get(i).and_then(|x| x.as_str()).filter(|x| !x.is_empty()) else { continue };
            let name = doc["spaces"][sp]["name"].as_str().filter(|x| !x.is_empty()).unwrap_or(sp).to_uppercase();
            l.push(format!("| {} | {name} | `{base}/api/deck/dial?deck={id}&dial={i}&step=-1` | `{base}/api/deck/dial?deck={id}&dial={i}&step=1` | `{base}/api/deck/dial?deck={id}&dial={i}&push=1` | `{base}/api/deck/dial?deck={id}&dial={i}` (text) |", i + 1));
        }
        l.push(String::new());
    }
    l.join("\n")
}
