//! Stream Deck keys: what a key does, how it reads, when it is lit, and the flat variables Companion polls.
//! Port of `src/look/deck.js` (press/dial/companion parts) and the pair/output text helpers.

use serde_json::{json, Map, Value};

pub const HANDOVER_ARM_MS: u64 = 3000;

/// (name, cols, rows, dials)
pub fn model(m: &str) -> Option<(&'static str, usize, usize, usize)> {
    Some(match m {
        "studio" => ("Stream Deck Studio", 16, 2, 2),
        "xl" => ("Stream Deck XL", 8, 4, 0),
        "mk2" => ("Stream Deck MK.2", 5, 3, 0),
        "plus" => ("Stream Deck +", 4, 2, 4),
        "neo" => ("Stream Deck Neo", 4, 2, 0),
        "mini" => ("Stream Deck Mini", 3, 2, 0),
        _ => return None,
    })
}

fn sect(d: &str) -> Option<&'static str> {
    match d { "look" => Some("looks"), "overlay" => Some("overlays"), "fx" => Some("effects"), "rec" => Some("recordings"), _ => None }
}
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v.get(k).and_then(|x| x.as_str()).unwrap_or("") }

/// A deck from the show document, as the compiled show has it.
pub fn deck_of(doc: &Value, id: &str) -> Option<Value> {
    let d = doc.get("decks")?.get(id)?;
    if !d.is_object() { return None; }
    let name = d.get("name").and_then(|v| v.as_str()).filter(|x| !x.is_empty()).unwrap_or(id);
    let pages: Vec<Value> = d.get("pages").and_then(|v| v.as_array()).map(|a| a.iter().map(|p| json!({
        "name": p.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        "keys": p.get("keys").filter(|k| k.is_object()).cloned().unwrap_or(json!({})),
    })).collect()).unwrap_or_default();
    Some(json!({ "id": id, "name": name, "model": d.get("model").cloned().unwrap_or(Value::Null), "pages": pages,
        "dials": d.get("dials").and_then(|v| v.as_array()).cloned().unwrap_or_default() }))
}

pub fn key_space(doc: &Value, key: &Value) -> Option<String> {
    let d = s(key, "do");
    if let Some(sec) = sect(d) {
        return doc.get(sec)?.get(s(key, "id"))?.get("space")?.as_str().map(String::from);
    }
    key.get("space").and_then(|v| v.as_str()).filter(|x| !x.is_empty()).map(String::from)
}

pub fn key_label(doc: &Value, key: &Value) -> String {
    if key.is_null() { return String::new(); }
    if let Some(l) = key.get("label").filter(|l| l.as_str().map_or(!l.is_null() && **l != json!(0) && **l != json!(false), |t| !t.is_empty())) {
        return l.as_str().map(String::from).unwrap_or_else(|| l.to_string());
    }
    let d = s(key, "do");
    if let Some(sec) = sect(d) {
        let id = s(key, "id");
        return doc.get(sec).and_then(|x| x.get(id)).and_then(|o| o.get("name")).and_then(|n| n.as_str()).filter(|n| !n.is_empty()).unwrap_or(id).to_string();
    }
    match d {
        "page" => return format!("PAGE {}", key.get("page").and_then(|p| p.as_i64()).map_or("NaN".to_string(), |p| (p + 1).to_string())),
        "line" => return s(key, "line").to_string(),
        "handover" => return "HAND OVER".into(),
        "pair" => return "PAIR".into(),
        "output" => return "OUTPUT KILL".into(),
        "alert" => return "ALERT".into(),
        _ => {}
    }
    let sp = s(key, "space");
    let sp = doc.get("spaces").and_then(|x| x.get(sp)).and_then(|x| x.get("name")).and_then(|n| n.as_str()).filter(|n| !n.is_empty()).unwrap_or(sp);
    match d {
        "fxstop" => "STOP ALL FX".into(),
        "release" => format!("{sp} OFF"),
        "onair" => "ON AIR".into(),
        "blackout" => "BLACKOUT".into(),
        "safe" => "SAFE".into(),
        _ => String::new(),
    }
}

pub fn key_live(doc: &Value, status: &Value, key: &Value) -> bool {
    let Some(sp) = key_space(doc, key) else { return false };
    let Some(st) = status.get(&sp) else { return false };
    let has = |list: &str, f: &str| st.get(list).and_then(|l| l.as_array()).map_or(false, |l| l.iter().any(|o| o.get(f) == key.get("id")));
    match s(key, "do") {
        "look" => st.get("look") == key.get("id") && !st["look"].is_null(),
        "overlay" => has("overlays", "overlay"),
        "fx" => has("fx", "fx"),
        "rec" => st["rec"]["rec"] == key["id"] && st["rec"]["out"] != true,
        "fxstop" => st.get("fx").and_then(|l| l.as_array()).map_or(false, |l| !l.is_empty()),
        "onair" => st["onAir"] == true,
        "blackout" => st["blackout"] == true,
        "safe" => st["safe"] == true,
        _ => false,
    }
}

pub fn enc(v: &str) -> String {
    let mut o = String::new();
    for b in v.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { o.push(b as char) } else { o.push_str(&format!("%{b:02X}")) }
    }
    o
}

/// A short hash of what a deck's keys DO (model, and per page and key slot: action, look or space, page jump, command line).
/// Names, colours and notes are left out, so restyling a key doesn't change it. A Companion export is stamped with it (`v=`
/// on every press), so a press from keys made for another layout, or another show, is recognised.
pub fn layout_rev(d: &Value) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut put = |x: &str| { for b in x.bytes().chain(std::iter::once(0x1f)) { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); } };
    put(d.get("model").and_then(|m| m.as_str()).unwrap_or(""));
    for (i, p) in d.get("pages").and_then(|a| a.as_array()).map(|a| a.as_slice()).unwrap_or(&[]).iter().enumerate() {
        put(&format!("#{i}"));
        let mut slots: Vec<(usize, &Value)> = p.get("keys").and_then(|k| k.as_object()).map(|o| o.iter().filter(|(_, v)| !v.is_null()).filter_map(|(k, v)| k.parse().ok().map(|n| (n, v))).collect()).unwrap_or_default();
        slots.sort_by_key(|(n, _)| *n);
        for (n, k) in slots {
            put(&format!("{n}"));
            for f in ["do", "id", "space", "line"] { put(s(k, f)); }
            put(&k.get("page").map(|v| v.to_string()).unwrap_or_default());
        }
    }
    format!("{:08x}", h >> 32 ^ (h & 0xffff_ffff))
}

const QUERY_DOS: [&str; 10] = ["look", "overlay", "fx", "rec", "fxstop", "release", "onair", "blackout", "safe", "output"];

/// Hold time a key has when it sets none: BLACKOUT and OUTPUT KILL ask for a 1 s hold, the rest fire on press.
pub fn hold_default(d: &str) -> u32 { if matches!(d, "blackout" | "output") { 1000 } else { 0 } }

/// Hold-to-fire time in ms: the key's `hold` (200 to 3000, clamped; 0 = fires on press), else the action's default.
pub fn key_hold(key: &Value) -> u32 {
    match key.get("hold").and_then(|h| h.as_f64()) {
        Some(h) if h > 0.0 => (h as u32).clamp(200, 3000),
        Some(_) => 0,
        None => hold_default(s(key, "do")),
    }
}

pub fn key_query(key: &Value) -> String {
    let d = s(key, "do");
    if !QUERY_DOS.contains(&d) { return String::new(); }
    if d == "output" { return "do=output".into(); }
    if sect(d).is_some() { format!("do={}&id={}", enc(d), enc(s(key, "id"))) } else { format!("do={}&kspace={}", enc(d), enc(s(key, "space"))) }
}

/// Ok(Some(key)) for a key the URL describes, Ok(None) when it carries no action, Err(message) when it names nothing here.
pub fn key_from_query(doc: &Value, q: &std::collections::HashMap<String, String>) -> Result<Option<Value>, String> {
    let Some(what) = q.get("do").filter(|w| !w.is_empty()) else { return Ok(None) };
    if !QUERY_DOS.contains(&what.as_str()) { return Err(format!("UNKNOWN KEY ACTION {}", what.to_uppercase().chars().take(20).collect::<String>())); }
    if what == "output" { return Ok(Some(json!({ "do": "output" }))); }
    if let Some(sec) = sect(what) {
        let id = q.get("id").cloned().unwrap_or_default();
        return if doc.get(sec).and_then(|x| x.get(&id)).is_some() { Ok(Some(json!({ "do": what, "id": id }))) }
            else { Err(format!("NO {} {} ON THIS SERVER", what.to_uppercase(), id.to_uppercase().chars().take(40).collect::<String>())) };
    }
    let space = q.get("kspace").cloned().unwrap_or_default();
    if doc.get("spaces").and_then(|x| x.get(&space)).is_some() { Ok(Some(json!({ "do": what, "space": space }))) }
    else { Err(format!("NO SPACE {} ON THIS SERVER", space.to_uppercase().chars().take(40).collect::<String>())) }
}

pub fn key_command(doc: &Value, status: &Value, key: &Value) -> Option<Value> {
    let sp = key_space(doc, key).unwrap_or_default();
    let st = status.get(&sp).cloned().unwrap_or(json!({}));
    let live = key_live(doc, status, key);
    let id = key.get("id").cloned().unwrap_or(Value::Null);
    Some(match s(key, "do") {
        "look" => json!({ "op": "fire", "space": sp, "look": id }),
        "overlay" => json!({ "op": "overlay", "space": sp, "overlay": id, "on": !live }),
        // A counted punch ends by itself, so pressing again is another hit, not a stop.
        "fx" => {
            let e = &doc["effects"][s(key, "id")];
            let one_shot = e["generator"] == "colour_punch" && e["settings"]["hits"].as_u64() != Some(0);
            // A press during the fade-out brings it back, as on RUN.
            let fading = st["bus"].as_array().into_iter().flatten().any(|o| o["recipe"] == id && o["run"]["dir"] == "out");
            json!({ "op": "fx", "space": sp, "fx": id, "on": one_shot || !live || fading })
        }
        "rec" => json!({ "op": "rec", "space": sp, "rec": id, "on": !live }),
        "fxstop" => json!({ "op": "fx", "space": sp, "fx": "all", "on": false }),
        "release" => json!({ "op": "release", "space": sp }),
        "onair" => json!({ "op": "onair", "space": sp, "on": st["onAir"] != true }),
        "blackout" => json!({ "op": "blackout", "space": sp, "on": st["blackout"] != true }),
        "safe" => json!({ "op": "panic", "space": sp, "on": st["safe"] != true }),
        _ => return None,
    })
}

/// 'A LEAD · B OK', 'B FOLLOW · A DOWN', 'NO PAIR'.
pub fn pair_text(st: &Value) -> String {
    if st["paired"] != true { return "NO PAIR".into(); }
    let role = match st["role"].as_str() { Some("leader") => "LEAD", Some("follower") => "FOLLOW", Some("syncing") => "SYNC", _ => "\u{2014}" };
    let other = st["peer"]["node"].as_str().map(String::from).unwrap_or_else(|| if st["node"] == "A" { "B".into() } else { "A".into() });
    format!("{} {role} \u{b7} {other} {}", st["node"].as_str().unwrap_or(""), if st["peer"]["ok"] == true { "OK" } else { "DOWN" })
}

pub fn companion_pair_vars(st: &Value, n: u64, armed: bool) -> Map<String, Value> {
    let paired = st["paired"] == true;
    let mut v = Map::new();
    v.insert("pair_n".into(), json!(n));
    v.insert("pair_on".into(), json!(paired as i32));
    v.insert("pair_node".into(), json!(st["node"].as_str().unwrap_or("")));
    v.insert("pair_role".into(), if paired { json!(st["role"].as_str().unwrap_or("")) } else { json!("single") });
    v.insert("pair_lead".into(), json!((!paired || st["role"] == "leader") as i32));
    v.insert("pair_leader".into(), if paired { json!(st["leader"].as_str().unwrap_or("")) } else { json!(st["node"].as_str().unwrap_or("")) });
    v.insert("pair_peer_ok".into(), json!((paired && st["peer"]["ok"] == true) as i32));
    v.insert("pair_term".into(), if paired { st.get("term").filter(|t| !t.is_null()).cloned().unwrap_or(json!(0)) } else { json!(0) });
    v.insert("pair_armed".into(), json!(armed as i32));
    v.insert("pair_text".into(), json!(pair_text(st)));
    let (code, text, alert) = super::pair_health::pair_health(st);
    v.insert("pair_health".into(), json!(code));
    v.insert("pair_alert".into(), json!(alert as i32));
    v.insert("pair_alert_text".into(), json!(text));
    v
}

/// One line: 'LIVE · A PRIMARY · B SECONDARY · sACN 150 · U 1-4'.
pub fn output_text(st: &Value) -> String {
    let who = if st["paired"] == true {
        let a = if st["primary"].is_object() { format!("{} PRIMARY", st["primary"]["node"].as_str().unwrap_or("")) } else { "NO PRIMARY".into() };
        let b = if st["secondary"].is_object() {
            let x = &st["secondary"];
            format!("{} {}", x["node"].as_str().unwrap_or(""), if x["self"] == true || x["ok"] == true { "SECONDARY" } else { "DOWN" })
        } else { String::new() };
        format!("{a} \u{b7} {b}")
    } else {
        match st["backup"].as_object() { Some(b) => format!("SINGLE \u{b7} {} BACKUP {}", b["name"].as_str().unwrap_or(""), jsn(&b["priority"])), None => "SINGLE".into() }
    };
    let state = st["state"].as_str().unwrap_or("");
    let reason = st["reason"].as_str().unwrap_or("");
    let mut parts = vec![format!("{}{}", st["label"].as_str().unwrap_or(""), if !reason.is_empty() && state != "live" { format!(" ({reason})") } else { String::new() }), who];
    if !st["priority"].is_null() { parts.push(format!("sACN {}", jsn(&st["priority"]))); }
    parts.push(format!("U {}", jsn(&st["universes"])));
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}
fn jsn(v: &Value) -> String { v.as_str().map(String::from).unwrap_or_else(|| v.to_string()) }

/// One word for what a space is doing, highest priority first.
pub fn space_state(sp: &Value) -> &'static str {
    if sp["safe"] == true { "SAFE" }
    else if sp["blackout"] == true { "BLACKOUT" }
    else if sp["fade"].is_object() { "FADE" }
    else if sp["manual"].as_i64().unwrap_or(0) > 0 || sp["programmer"].as_i64().unwrap_or(0) > 0 { "MANUAL" }
    else if sp["onAir"] == true { "ON AIR" }
    else if sp["look"].as_str().map_or(false, |l| !l.is_empty()) { "LOOK" }
    else { "HOME" }
}

/// Attention: 1 when something needs an operator, with the reason: output killed, or `pair_alert`. OUTPUT OFF is not
/// one (a copy set OFF on purpose would flash for good).
/// `st` = the finished variables (pair and output already in).
pub fn attention(v: &Map<String, Value>) -> (bool, String) {
    let g = |k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    if g("out_killed") == json!(1) { return (true, "OUTPUT KILLED".into()); }
    if g("pair_alert") == json!(1) { return (true, g("pair_alert_text").as_str().unwrap_or("PAIR").to_string()); }
    (false, String::new())
}

/// `GET /api/companion`: flat variables, one per thing a button wants to light up.
pub fn companion_vars(doc: &Value, st: &Value) -> Map<String, Value> {
    let mut v = Map::new();
    let list = |s: &Value, k: &str, f: &str| s.get(k).and_then(|l| l.as_array()).map(|l| l.iter().filter_map(|o| o.get(f).and_then(|x| x.as_str())).collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let n = |s: &Value, k: &str| s.get(k).and_then(|x| x.as_array()).map_or(0, |a| a.len());
    let spaces: Vec<String> = doc.get("spaces").and_then(|x| x.as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default();
    for id in &spaces {
        let Some(sp) = st.get(id) else { continue };
        let look = sp["look"].as_str().unwrap_or("");
        v.insert(format!("{id}_look"), json!(look));
        v.insert(format!("{id}_look_name"), json!(if look.is_empty() { "HOME".to_string() } else { doc["looks"][look]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(look).to_string() }));
        v.insert(format!("{id}_onair"), json!((sp["onAir"] == true) as i32));
        v.insert(format!("{id}_safe"), json!((sp["safe"] == true) as i32));
        v.insert(format!("{id}_blackout"), json!((sp["blackout"] == true) as i32));
        v.insert(format!("{id}_gm"), sp["gm"].clone());
        v.insert(format!("{id}_programmer"), sp["programmer"].clone());
        v.insert(format!("{id}_manual"), sp["manual"].clone());
        v.insert(format!("{id}_overlays"), json!(list(sp, "overlays", "overlay")));
        v.insert(format!("{id}_fx"), json!(list(sp, "fx", "fx")));
        v.insert(format!("{id}_fx_running"), json!((n(sp, "fx") > 0) as i32));
        v.insert(format!("{id}_bus"), json!(list(sp, "bus", "recipe")));
        v.insert(format!("{id}_fxgm"), if sp["fxgm"].is_null() { json!(100) } else { sp["fxgm"].clone() });
        v.insert(format!("{id}_fading"), json!(sp["fade"].is_object() as i32));
        v.insert(format!("{id}_fade_ms"), json!(sp["fade"]["left"].as_i64().unwrap_or(0)));
        v.insert(format!("{id}_manual_on"), json!((sp["manual"].as_i64().unwrap_or(0) > 0) as i32));
        v.insert(format!("{id}_prog_on"), json!((sp["programmer"].as_i64().unwrap_or(0) > 0) as i32));
        v.insert(format!("{id}_state"), json!(space_state(sp)));
    }
    let any = |k: &str| spaces.iter().any(|id| st.get(id).map_or(false, |sp| sp[k] == true));
    v.insert("any_onair".into(), json!(any("onAir") as i32));
    v.insert("any_blackout".into(), json!(any("blackout") as i32));
    v.insert("any_safe".into(), json!(any("safe") as i32));
    v.insert("any_fx".into(), json!(spaces.iter().any(|id| st.get(id).map_or(false, |sp| n(sp, "fx") > 0)) as i32));
    v.insert("any_fading".into(), json!(spaces.iter().any(|id| st.get(id).map_or(false, |sp| sp["fade"].is_object())) as i32));
    let on = |sp: &str, k: &str, f: &str, id: &str| st.get(sp).and_then(|x| x.get(k)).and_then(|l| l.as_array()).map_or(false, |l| l.iter().any(|o| o[f] == id));
    if let Some(o) = doc.get("looks").and_then(|x| x.as_object()) {
        for (id, l) in o { v.insert(format!("look_{id}"), json!((st.get(s(l, "space")).map_or(false, |x| x["look"] == id.as_str())) as i32)); }
    }
    if let Some(o) = doc.get("overlays").and_then(|x| x.as_object()) { for (id, l) in o { v.insert(format!("overlay_{id}"), json!(on(s(l, "space"), "overlays", "overlay", id) as i32)); } }
    // `bus_` is the older name for the same effect, kept so existing buttons still light.
    for (id, l) in doc.get("effects").and_then(|x| x.as_object()).into_iter().flatten() {
        let up = json!(on(s(l, "space"), "fx", "fx", id) as i32);
        v.insert(format!("fx_{id}"), up.clone());
        v.insert(format!("bus_{id}"), up);
    }
    for (id, r) in doc.get("recordings").and_then(|x| x.as_object()).into_iter().flatten() {
        let sp = st.get(s(r, "space"));
        let playing = sp.is_some_and(|sp| sp["rec"]["rec"] == id.as_str() && sp["rec"]["out"] != true);
        v.insert(format!("rec_{id}"), json!(playing as i32));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn companion_lights_effects_under_both_names() {
        let doc = json!({ "spaces": { "main": {} }, "effects": { "w": { "space": "main", "number": 1.5 } } });
        let st = json!({ "main": { "fx": [{ "fx": "w" }], "bus": [{ "recipe": "w" }] } });
        let v = companion_vars(&doc, &st);
        assert_eq!((v.get("fx_w"), v.get("bus_w")), (Some(&json!(1)), Some(&json!(1))));
    }
    #[test]
    fn an_effect_key_brings_back_an_effect_that_is_fading_out() {
        let doc = json!({ "effects": { "w": { "space": "main" } } });
        let key = json!({ "do": "fx", "id": "w" });
        let press = |dir: &str| {
            let st = json!({ "main": { "fx": [{ "fx": "w" }], "bus": [{ "recipe": "w", "run": { "dir": dir } }] } });
            key_command(&doc, &st, &key).unwrap()["on"].clone()
        };
        assert_eq!((press("hold"), press("out")), (json!(false), json!(true)));
    }
    #[test]
    fn keys() {
        let doc = json!({ "spaces": { "main": { "name": "Main" } }, "looks": { "main.am": { "name": "AM", "space": "main" } } });
        let st = json!({ "main": { "look": "main.am", "onAir": false, "fx": [], "overlays": [] } });
        let k = json!({ "do": "look", "id": "main.am" });
        assert!(key_live(&doc, &st, &k));
        assert_eq!(key_label(&doc, &k), "AM");
        assert_eq!(key_query(&k), "do=look&id=main.am");
        assert_eq!(key_command(&doc, &st, &json!({ "do": "onair", "space": "main" })).unwrap()["on"], true);
        assert_eq!(pair_text(&json!({ "paired": false })), "NO PAIR");
        let mut d = json!({ "model": "studio", "pages": [{ "name": "A", "keys": { "0": { "do": "look", "id": "x", "name": "ONE", "color": "#fff" } } }] });
        let r = layout_rev(&d);
        d["pages"][0]["keys"]["0"]["name"] = json!("TWO");
        d["pages"][0]["keys"]["0"]["color"] = json!("#000");
        assert_eq!(layout_rev(&d), r, "labels and colours are not layout");
        d["pages"][0]["keys"]["0"]["id"] = json!("y");
        assert_ne!(layout_rev(&d), r);
        let out = json!({ "do": "output" });
        assert_eq!(key_query(&out), "do=output");
        assert_eq!(key_label(&doc, &out), "OUTPUT KILL");
        assert_eq!(key_hold(&json!({ "hold": 50 })), 200);
        assert_eq!(key_hold(&json!({ "hold": 99999 })), 3000);
        assert_eq!(key_hold(&json!({})), 0);
        assert_eq!(key_hold(&json!({ "do": "blackout" })), 1000);
        assert_eq!(key_hold(&json!({ "do": "output", "hold": 0 })), 0);
        assert_eq!(space_state(&json!({ "safe": true, "blackout": true })), "SAFE");
        assert_eq!(space_state(&json!({ "onAir": true, "look": "x" })), "ON AIR");
        assert_eq!(space_state(&json!({})), "HOME");
        let mut vars = Map::new();
        assert_eq!(attention(&vars), (false, String::new()));
        vars.insert("out_killed".into(), json!(1));
        assert_eq!(attention(&vars), (true, "OUTPUT KILLED".into()));
        let q: std::collections::HashMap<String, String> = [("do".to_string(), "output".to_string())].into();
        assert_eq!(key_from_query(&doc, &q), Ok(Some(out)));
    }

    #[test]
    fn a_punch_key_pressed_again_fires_again() {
        let doc = json!({ "effects": { "p": { "space": "main", "generator": "colour_punch", "settings": {} }, "loop": { "space": "main", "generator": "colour_punch", "settings": { "hits": 0 } } } });
        let st = json!({ "main": { "fx": [{ "fx": "p" }, { "fx": "loop" }] } });
        let on = |id: &str| key_command(&doc, &st, &json!({ "do": "fx", "space": "main", "id": id })).unwrap()["on"].clone();
        assert_eq!((on("p"), on("loop")), (json!(true), json!(false)));
    }
}
