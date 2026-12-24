//! Turn a station file's spaces (the old engine's format) into a show file (port of `src/look/import-station.js`).
//!
//!   fixtureTypes -> profiles (one mode, "std"); fixtures [ch, type, u, addr, label] -> fixtures, id = the channel
//!   addresses no fixture covers -> a one-channel dimmer each ("d<u>.<addr>")
//!   groups { u, ch: "1-3,6" } -> groups of the fixtures those addresses belong to
//!   looks on a layer other than the base layer -> overlays (exclusive per layer); other looks -> base looks
//!   workLights group -> the space's safe values; CCT types -> a home palette per space; chases -> chase FX

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use super::profile::{eos_param, norm_mode, Mode};
use crate::util::{js_round, num, to_num, truthy};

const EMITTERS: [&str; 6] = ["red", "green", "blue", "white", "amber", "lime"];

fn array_index(k: &str) -> Option<u64> {
    if k == "0" || (!k.is_empty() && !k.starts_with('0') && k.bytes().all(|c| c.is_ascii_digit())) { k.parse().ok().filter(|n| *n < 4_294_967_295) } else { None }
}
/// `Object.entries` order: whole-number keys first and ascending, then the rest as written.
pub fn js_entries(v: &Value) -> Vec<(String, Value)> {
    let Some(m) = v.as_object() else { return vec![] };
    let (mut nums, rest): (Vec<_>, Vec<_>) = m.iter().map(|(k, v)| (k.clone(), v.clone())).partition(|(k, _)| array_index(k).is_some());
    nums.sort_by_key(|(k, _)| array_index(k).unwrap());
    nums.into_iter().chain(rest).collect()
}
fn jstr(v: &Value) -> String { qlx_cli::util::js_str(v) }
/// `a ?? b` for JSON values.
fn nn<'a>(a: &'a Value, b: &'a Value) -> &'a Value { if a.is_null() { b } else { a } }
fn r_to(v: f64, k: f64) -> f64 { js_round(v * k) / k }

fn fade_timing(f: &Value) -> Option<Value> {
    if f.is_null() { return None; }
    if let Some(n) = f.as_f64().filter(|_| f.is_number()) { return Some(json!({ "intensity": num(n), "color": num(n), "other": num(n) })); }
    let s = jstr(f);
    let t = s.trim_start();
    let b = t.as_bytes();
    let take_num = |i: usize| -> Option<(f64, usize)> {
        let mut j = i;
        while j < b.len() && b[j].is_ascii_digit() { j += 1; }
        if j == i { return None; }
        let mut k = j;
        if k < b.len() && b[k] == b'.' { let mut m = k + 1; while m < b.len() && b[m].is_ascii_digit() { m += 1; } if m > k + 1 { k = m; } }
        t[i..k].parse::<f64>().ok().map(|v| (v, k))
    };
    let (up, mut end) = take_num(0)?;
    let mut down = up;
    let mut p = end;
    while p < b.len() && (b[p] as char).is_whitespace() { p += 1; }
    if p < b.len() && b[p] == b'/' {
        p += 1;
        while p < b.len() && (b[p] as char).is_whitespace() { p += 1; }
        if let Some((d, e)) = take_num(p) { down = d; end = e; }
    }
    let _ = end;
    Some(json!({ "intensity": if up == down { num(up) } else { json!({ "up": num(up), "down": num(down) }) }, "color": num(up.max(down)), "other": num(up.max(down)) }))
}

#[derive(Clone)]
struct Sl { param: String, min: f64, max: f64, bits: u8, fine: Option<u16> }

fn from_percent(s: &Sl, pct: f64) -> f64 { s.min + (pct.max(0.0).min(100.0) / 100.0) * (s.max - s.min) }

/// `parseChannels`: "1-3,6", "1-9/2", a number or a list of them.
pub fn parse_channels(spec: &Value) -> Result<Vec<i64>, String> {
    match spec {
        Value::Array(a) => { let mut o = vec![]; for x in a { o.extend(parse_channels(x)?); } Ok(o) }
        Value::Number(n) => Ok(vec![n.as_f64().unwrap_or(0.0) as i64]),
        v => {
            let s = if v.is_null() { "null".to_string() } else { jstr(v) };
            let mut out = vec![];
            for part in s.split(',') {
                let p = part.trim();
                let bad = || format!("Bad channel list: {part}");
                let (head, step) = match p.split_once('/') { Some((h, s)) => (h, Some(s)), None => (p, None) };
                let (a, b) = match head.split_once('-') { Some((a, b)) => (a, Some(b)), None => (head, None) };
                let dig = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
                if !dig(a) || b.map_or(false, |x| !dig(x)) || step.map_or(false, |x| !dig(x)) { return Err(bad()); }
                let int = |x: &str| x.parse::<i64>().map_err(|_| bad());
                let a = int(a)?;
                let (b, step) = (b.map_or(Ok(a), int)?, step.map_or(Ok(1), int)?);
                if step == 0 { return Err(bad()); }
                let mut c = a;
                while c <= b { if !(1..=512).contains(&c) { return Err(format!("Channel out of range: {c}")); } out.push(c); c += step; }
            }
            Ok(out)
        }
    }
}

fn stem(s: &str) -> String {
    let mut t = s.to_string();
    // /_u\d+$/i
    if let Some(i) = t.to_ascii_lowercase().rfind("_u") { if i + 2 < t.len() && t[i + 2..].bytes().all(|c| c.is_ascii_digit()) { t.truncate(i); } }
    // /\s*\((universe|u)\s*\d+\)\s*$/i
    let tt = t.trim_end().to_string();
    if tt.ends_with(')') {
        if let Some(i) = tt.rfind('(') {
            let inner = tt[i + 1..tt.len() - 1].to_lowercase();
            let rest = inner.strip_prefix("universe").or_else(|| inner.strip_prefix('u'));
            if let Some(r) = rest { let r = r.trim_start(); if !r.is_empty() && r.bytes().all(|c| c.is_ascii_digit()) { t = tt[..i].trim_end().to_string(); } }
        }
    }
    t.trim().to_string()
}

fn mode_of(profile: &Value) -> Option<Mode> { norm_mode(&profile["modes"]["std"], "mode").0 }

pub fn show_from_station(config: &Value, want: Option<&[String]>, name: Option<&str>) -> Result<(Value, Vec<String>), String> {
    let mut report: Vec<String> = vec![];
    let nm = name.map(String::from).unwrap_or_else(|| {
        let n = [&config["station"]["name"], &config["station"]["id"]].iter().find(|v| truthy(v)).map(|v| jstr(v)).unwrap_or_else(|| "Station".into());
        format!("{n} (imported)")
    });
    let src = config["controller"]["sacn"]["sourceName"].as_str().filter(|s| !s.is_empty()).unwrap_or("QLX");
    let mut show = json!({ "qlx": 1, "name": nm, "output": { "rateHz": 40, "sourceName": src, "priority": 150 }, "spaces": {},
        "profiles": { "dimmer": { "name": "Dimmer", "modes": { "std": { "footprint": 1, "slots": [{ "param": "intensity", "ch": 1 }] } } } },
        "fixtures": {}, "groups": {}, "presets": {}, "looks": {}, "overlays": {}, "effects": {}, "triggers": { "gpi": {}, "rosstalk": {}, "closures": {} } });
    let mut kind: HashMap<String, &str> = HashMap::new();
    let mut then_of: HashMap<String, Vec<String>> = HashMap::new();
    let lid = |sid: &str, n: &str| format!("{sid}.{n}");
    let wanted = |id: &str| want.map_or(true, |w| w.iter().any(|x| x == id));

    for s in config["spaces"].as_array().cloned().unwrap_or_default() {
        let sid = jstr(&s["id"]);
        if !wanted(&sid) { continue; }
        let mut universes: Vec<i64> = js_entries(&s["universes"]).iter().map(|(k, _)| to_num(&Value::String(k.clone())) as i64).collect();
        if !s["universe"].is_null() && !universes.contains(&(to_num(&s["universe"]) as i64)) { universes.push(to_num(&s["universe"]) as i64); }
        for (_, g) in js_entries(&s["groups"]) { if !g["u"].is_null() && !universes.contains(&(to_num(&g["u"]) as i64)) { universes.push(to_num(&g["u"]) as i64); } }
        universes.sort();
        let prio = if s["priority"].is_null() { json!(150) } else { s["priority"].clone() };
        let sname = if truthy(&s["name"]) { jstr(&s["name"]) } else { sid.clone() };
        let mut unis = Map::new();
        for u in &universes { unis.insert(u.to_string(), json!({ "priority": prio })); }
        let mut sp = json!({ "name": sname, "universes": unis });
        if universes.len() > 1 { sp["sync"] = json!(universes[0]); }
        sp["fade"] = json!({ "intensity": 3, "color": 3, "other": 3 });
        show["spaces"][&sid] = sp;

        // Profiles and fixtures
        let mut by_addr: HashMap<String, (String, Option<Sl>, bool)> = HashMap::new();
        for (tid, t) in js_entries(&s["fixtureTypes"]) {
            let pid = format!("{sid}.{tid}");
            let (m, errs) = norm_mode(&t, &format!("type {tid}"));
            if !errs.is_empty() || m.is_none() { report.push(format!("Space {sid}: type {tid} ({}) left out: {}", jstr(&t["model"]), errs.first().cloned().unwrap_or_default())); continue; }
            let mut mode = json!({ "footprint": t["footprint"], "params": t["params"] });
            if truthy(&t["cct"]) { mode["cct"] = t["cct"].clone(); }
            if truthy(&t["ranges"]) { mode["ranges"] = t["ranges"].clone(); }
            show["profiles"][&pid] = json!({ "name": if truthy(&t["model"]) { jstr(&t["model"]) } else { tid.clone() }, "modes": { "std": mode } });
            super::quantum::add_modes(&mut show["profiles"][&pid]);
        }
        // closure state shared by the helpers below
        let mut dimmers = 0;
        macro_rules! add_fixture { ($id:expr, $profile:expr, $u:expr, $a:expr, $label:expr) => {{
            let (id, profile, u, a, label): (String, String, i64, i64, Option<String>) = ($id, $profile, $u, $a, $label);
            let mode = mode_of(&show["profiles"][&profile]).ok_or_else(|| format!("profile {profile} has no usable mode"))?;
            let mut ok = true;
            for i in 0..mode.footprint as i64 { if let Some(o) = by_addr.get(&format!("{u}/{}", a + i)) { report.push(format!("Space {sid}: fixture {id} at {u}/{a} overlaps {}; left out", o.0)); ok = false; break; } }
            if ok {
                show["fixtures"][&id] = json!({ "label": label.filter(|l| !l.is_empty()).unwrap_or_else(|| id.clone()), "profile": profile, "mode": "std", "space": sid, "universe": u, "address": a });
                for sl in &mode.slots {
                    let info = Sl { param: sl.param.clone(), min: sl.min, max: sl.max, bits: sl.bits, fine: sl.fine };
                    by_addr.insert(format!("{u}/{}", a + sl.ch as i64 - 1), (id.clone(), Some(info.clone()), true));
                    if sl.bits == 16 { if let Some(f) = sl.fine { by_addr.insert(format!("{u}/{}", a + f as i64 - 1), (id.clone(), Some(info), false)); } }
                }
                for i in 0..mode.footprint as i64 { by_addr.entry(format!("{u}/{}", a + i)).or_insert((id.clone(), None, true)); }
            }
            ok
        }}; }
        for f in s["fixtures"].as_array().cloned().unwrap_or_default() {
            let (ch, ty, u, a, label) = (&f[0], &f[1], &f[2], &f[3], &f[4]);
            let pid = format!("{sid}.{}", jstr(ty));
            if show["profiles"].get(&pid).is_none() { report.push(format!("Space {sid}: fixture {} has no usable type {}; left out", jstr(ch), jstr(ty))); continue; }
            let uk = (to_num(u) as i64).to_string();
            if show["spaces"][&sid]["universes"].get(&uk).is_none() { show["spaces"][&sid]["universes"][&uk] = json!({ "priority": prio }); }
            add_fixture!(jstr(ch), pid, to_num(u) as i64, to_num(a) as i64, if truthy(label) { Some(jstr(label)) } else { None });
        }
        // Any address a group or look names that no fixture covers becomes a dimmer.
        macro_rules! ensure { ($key:expr) => {{
            let key: String = $key;
            if !by_addr.contains_key(&key) {
                let mut it = key.split('/').map(|x| x.parse::<i64>().unwrap_or(0));
                let (u, a) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
                let uk = u.to_string();
                if show["spaces"][&sid]["universes"].get(&uk).is_none() { show["spaces"][&sid]["universes"][&uk] = json!({ "priority": prio }); }
                add_fixture!(format!("d{u}.{a}"), "dimmer".to_string(), u, a, None);
                dimmers += 1;
            }
            by_addr.get(&key).map(|e| e.0.clone())
        }}; }
        let default_u = if !s["universe"].is_null() { to_num(&s["universe"]) as i64 } else { universes.first().copied().unwrap_or(0) };
        let group_addrs = |g: &Value| -> Result<Vec<String>, String> {
            let u = if !g["u"].is_null() { to_num(&g["u"]) as i64 } else { default_u };
            Ok(parse_channels(&g["ch"])?.into_iter().map(|c| format!("{u}/{c}")).collect())
        };
        let mut gref: HashMap<String, String> = HashMap::new();
        let gid_of = |gref: &HashMap<String, String>, g: &str| gref.get(g).cloned().unwrap_or_else(|| format!("{sid}.{g}"));
        // groups keep their Eos number; station groups that share one come back together as one
        enum K { Num(f64), Name }
        let mut by_eos: Vec<(K, Vec<String>)> = vec![];
        for (gid, g) in js_entries(&s["groups"]) {
            let n = g["eos"].as_f64().filter(|n| g["eos"].is_number() && *n > 0.0);
            match n {
                None => by_eos.push((K::Name, vec![gid])),
                Some(n) => match by_eos.iter_mut().find(|(k, _)| matches!(k, K::Num(x) if *x == n)) { Some(e) => e.1.push(gid), None => by_eos.push((K::Num(n), vec![gid])) },
            }
        }
        for (n, gids) in &by_eos {
            let eos = match n { K::Num(x) => Some(*x), _ => None };
            let first = &s["groups"][&gids[0]];
            let mut gid = gids[0].clone();
            let mut name = if truthy(&first["label"]) { jstr(&first["label"]) } else { gids[0].clone() };
            if gids.len() > 1 {
                let st = stem(&gids[0]);
                gid = if !st.is_empty() && s["groups"].get(&st).is_none() && show["groups"].get(&format!("{sid}.{st}")).is_none() && gids.iter().all(|x| stem(x) == st) { st } else { gids[0].clone() };
                let ls = stem(&if truthy(&first["label"]) { jstr(&first["label"]) } else { gids[0].clone() });
                if !ls.is_empty() { name = ls; }
                report.push(format!("Space {sid}: groups {} share Eos group {}; merged as {sid}.{gid}", gids.join(", "), eos.map_or("null".into(), |e| qlx_cli::util::js_num(e))));
            }
            let mut members: Vec<String> = vec![];
            for x in gids { for k in group_addrs(&s["groups"][x])? { if let Some(id) = ensure!(k) { if !members.contains(&id) { members.push(id); } } } }
            let mut g = json!({ "name": name });
            if let Some(e) = eos { g["number"] = num(e); }
            g["members"] = json!(members);
            show["groups"][&format!("{sid}.{gid}")] = g;
            for x in gids { gref.insert(x.clone(), format!("{sid}.{gid}")); }
        }
        for (_, l) in js_entries(&s["looks"]) { for (k, _) in js_entries(&l["channels"]) { ensure!(k); } }
        for (_, c) in js_entries(&s["chases"]) { for st in c["steps"].as_array().into_iter().flatten() { for (k, _) in js_entries(&st["channels"]) { ensure!(k); } } }
        if dimmers > 0 { report.push(format!("Space {sid}: {dimmers} address{} with no fixture became one-channel dimmers", if dimmers > 1 { "es" } else { "" })); }

        // Home palette: each variable-CCT fixture type rests at a white setpoint
        {
            let white = if s["cct"]["default"].is_null() { 5600.0 } else { to_num(&s["cct"]["default"]) };
            let mut profs = Map::new();
            let mut values = Map::new();
            let mut pids: Vec<String> = vec![];
            for (_, f) in js_entries(&show["fixtures"]) { if f["space"] == sid.as_str() { let p = jstr(&f["profile"]); if !pids.contains(&p) { pids.push(p); } } }
            for pid in pids { if let Some(m) = mode_of(&show["profiles"][&pid]) { if m.bicolour.is_some() || m.slots.iter().any(|x| x.param == "cct") { profs.insert(pid, json!({ "cct": num(white) })); } } }
            if truthy(&s["cct"]) && show["groups"].get(&gid_of(&gref, &jstr(&s["cct"]["group"]))).is_some() {
                let c = &s["cct"];
                let (mn, mx) = (if c["min"].is_null() { 2700.0 } else { to_num(&c["min"]) }, if c["max"].is_null() { 6500.0 } else { to_num(&c["max"]) });
                let pct = (white - mn) / (mx - mn) * 100.0;
                values.insert(gid_of(&gref, &jstr(&c["group"])), json!({ "intensity": num(r_to(pct, 100.0)) }));
                report.push(format!("Space {sid}: CCT master channels rest at {} K through the home palette (no CCT master command yet)", qlx_cli::util::js_num(white)));
            }
            if !profs.is_empty() || !values.is_empty() {
                let mut p = json!({ "name": format!("{sname} home") });
                if !profs.is_empty() { p["profiles"] = Value::Object(profs.clone()); }
                if !values.is_empty() { p["values"] = Value::Object(values); }
                show["presets"][&format!("{sid}.home")] = p;
                show["spaces"][&sid]["homePalette"] = json!(format!("{sid}.home"));
                if !profs.is_empty() { report.push(format!("Space {sid}: home palette {sid}.home rests {} CCT fixture type(s) at {} K; put measured setpoints there", profs.len(), qlx_cli::util::js_num(white))); }
            }
        }

        // Eos palettes
        {
            let kinds = [("cp", "color"), ("ip", "intensity"), ("pr", "all")];
            let mut n = 0;
            let values_for = |show: &Value, pid: &str, o: &Value| -> Value {
                let slots: Vec<Sl> = match norm_mode(&show["profiles"][pid]["modes"]["std"], "mode").0 { Some(m) => m.slots.iter().map(|x| Sl { param: x.param.clone(), min: x.min, max: x.max, bits: x.bits, fine: x.fine }).collect(), None => vec![] };
                let mut out = Map::new();
                for (name, pct) in js_entries(o) {
                    if !pct.is_number() { continue; }
                    let pct = pct.as_f64().unwrap();
                    if name == "_level" { out.insert("intensity".into(), num(r_to(pct, 10.0))); continue; }
                    let p = eos_param(&name);
                    if let Some(slot) = slots.iter().find(|x| x.param == p) { out.insert(p, num(r_to(from_percent(slot, pct), 1000.0))); }
                    else if p == "intensity" { out.insert("intensity".into(), num(r_to(pct, 10.0))); }
                }
                Value::Object(out)
            };
            for (k, list) in js_entries(&s["palettes"]) {
                let Some((_, pal)) = kinds.iter().find(|(a, _)| *a == k) else { continue };
                for (numk, p) in js_entries(&list) {
                    let mut values = Map::new();
                    let mut profs = Map::new();
                    for (chan, o) in js_entries(&p["byFixture"]) {
                        let Some(f) = show["fixtures"].get(&chan).filter(|f| !f.is_null()) else { continue };
                        let v = values_for(&show, &jstr(&f["profile"]), &o);
                        if v.as_object().map_or(false, |m| !m.is_empty()) { values.insert(chan, v); }
                    }
                    for (tid, o) in js_entries(&p["byType"]) {
                        let pid = format!("{sid}.{tid}");
                        if show["profiles"].get(&pid).is_none() { continue; }
                        let v = values_for(&show, &pid, &o);
                        if v.as_object().map_or(false, |m| !m.is_empty()) { profs.insert(pid, v); }
                    }
                    if values.is_empty() && profs.is_empty() { continue; }
                    let nv = to_num(&Value::String(numk.clone()));
                    let whole = nv.fract() == 0.0 && nv > 0.0;
                    let mut pr = json!({ "name": if truthy(&p["label"]) { jstr(&p["label"]) } else { format!("{} {numk}", k.to_uppercase()) }, "palette": pal });
                    if whole { pr["number"] = num(nv); }
                    if !values.is_empty() { pr["values"] = Value::Object(values); }
                    if !profs.is_empty() { pr["profiles"] = Value::Object(profs); }
                    show["presets"][&format!("{sid}.{k}{}", numk.replacen('.', "_", 1))] = pr;
                    n += 1;
                }
            }
            if n > 0 { report.push(format!("Space {sid}: {n} Eos palette{} carried over (CP colour, IP intensity, PR all)", if n > 1 { "s" } else { "" })); }
        }

        // Safe: the work lights group at full.
        let wl = s["workLights"]["group"].clone();
        if truthy(&wl) && show["groups"].get(&gid_of(&gref, &jstr(&wl))).is_some() {
            let mut safe = Map::new();
            safe.insert(gid_of(&gref, &jstr(&wl)), json!({ "intensity": 100 }));
            show["spaces"][&sid]["safe"] = Value::Object(safe);
        }

        // Looks: the first look's layer holds base looks; other layers become overlays.
        let looks = js_entries(&s["looks"]);
        let base_layer: Value = looks.iter().find(|(_, l)| truthy(&l["base"])).map(|(_, l)| l["layer"].clone()).filter(|v| !v.is_null())
            .or_else(|| looks.first().map(|(_, l)| l["layer"].clone()).filter(|v| !v.is_null())).unwrap_or(Value::Null);
        let wl_s = if truthy(&wl) { Some(jstr(&wl)) } else { None };
        for (n, l) in &looks {
            let mut set = to_set(&show, &mut report, &by_addr, &gref, &sid, wl_s.as_deref(), &l["channels"], &l["groups"], &format!("look {n}"));
            if s["workLights"]["inLooks"] == "off" && show["groups"].get(&gid_of(&gref, &jstr(&wl))).is_some() {
                let wg = gid_of(&gref, &jstr(&wl));
                let members: Vec<String> = show["groups"][&wg]["members"].as_array().into_iter().flatten().map(jstr).collect();
                for f in members {
                    if let Some(e) = set.get_mut(&f).and_then(|e| e.as_object_mut()) {
                        e.shift_remove("intensity");
                        if e.is_empty() { set.shift_remove(&f); }
                    }
                }
                set.insert(wg, json!({ "intensity": 0 }));
            }
            let set = Value::Object(set);
            let is_work = l["layer"] == "work" || n == "work";
            let timing = fade_timing(&l["fade"]);
            if is_work {
                if show["spaces"][&sid].get("safe").is_none() && set.as_object().map_or(false, |m| !m.is_empty()) {
                    show["spaces"][&sid]["safe"] = set.clone();
                    report.push(format!("Space {sid}: look {n} became the SAFE (work light) values; SAFE now lifts them over the look that is up instead of replacing it"));
                }
                kind.insert(lid(&sid, n), "safe");
                continue;
            }
            let lname = if truthy(&l["label"]) { jstr(&l["label"]) } else { n.clone() };
            let layer_set = truthy(&l["layer"]);
            if layer_set && !base_layer.is_null() && truthy(&base_layer) && l["layer"] != base_layer && !truthy(&l["base"]) {
                let ti = timing.as_ref().map(|t| t["intensity"].clone()).unwrap_or(Value::Null);
                let up = if ti.is_object() { nn(&ti["up"], &ti).clone() } else { ti.clone() };
                let down = if ti.is_object() { nn(&ti["down"], &ti).clone() } else { ti.clone() };
                let z = json!(0);
                show["overlays"][&lid(&sid, n)] = json!({ "name": lname, "space": sid, "priority": 1, "in": nn(&up, &z), "out": nn(&down, &z),
                    "exclusive": format!("{sid}.{}", jstr(&l["layer"])), "set": set });
                kind.insert(lid(&sid, n), "overlay");
            } else {
                let mut lk = json!({ "name": lname, "space": sid });
                if let Some(t) = timing { lk["timing"] = t; }
                lk["set"] = set;
                show["looks"][&lid(&sid, n)] = lk;
                kind.insert(lid(&sid, n), "look");
                if layer_set && l["layer"] != base_layer { report.push(format!("Space {sid}: look {n} (layer {}) is a base look now; check it", jstr(&l["layer"]))); }
                if !truthy(&l["base"]) && !l["layer"].is_null() && l["layer"] == base_layer && Some(n) != looks.first().map(|x| &x.0) {
                    report.push(format!("Space {sid}: look {n} was layered on top; as a base look it now sends what it does not set home"));
                }
            }
            if let Some(t) = l["then"].as_array() { then_of.insert(lid(&sid, n), t.iter().map(|x| lid(&sid, &jstr(x))).collect()); }
        }
        // Chases (the "hits" bank) become chase FX
        let chases = js_entries(&s["chases"]);
        for (n, c) in &chases {
            let steps_in = c["steps"].as_array().cloned().unwrap_or_default();
            if n.starts_with('_') || steps_in.is_empty() { continue; }
            let mut steps: Vec<Value> = vec![];
            for (i, st) in steps_in.iter().enumerate() {
                let (fd, hd) = (to_num(nn(&st["fade"], &json!(0))), to_num(nn(&st["hold"], &json!(0))));
                let mut len = fd + hd;
                if len == 0.0 || len.is_nan() { len = 0.1; }
                let set = to_set(&show, &mut report, &by_addr, &gref, &sid, wl_s.as_deref(), &st["channels"], &st["groups"], &format!("chase {n} step {}", i + 1));
                let mut o = json!({ "set": Value::Object(set), "weight": num(r_to(len, 1000.0)) });
                if fd != 0.0 && !fd.is_nan() { o["fade"] = num(js_round(fd / len * 1000.0) / 10.0); }
                steps.push(o);
            }
            steps.retain(|st| st["set"].as_object().map_or(false, |m| !m.is_empty()));
            if steps.is_empty() { report.push(format!("Space {sid}: chase {n} has no levels; left out")); continue; }
            let period: f64 = steps.iter().map(|st| to_num(&st["weight"])).sum();
            let mut fx = json!({ "name": if truthy(&c["label"]) { jstr(&c["label"]) } else { n.clone() }, "space": sid, "generator": "chase", "exclusive": format!("{sid}.chases"),
                "settings": { "steps": steps }, "period": num(r_to(period, 1000.0)) });
            if !truthy(&c["loop"]) { fx["duration"] = nn(&c["runSec"], &json!(20)).clone(); }
            fx["out"] = nn(&c["returnFadeSec"], &json!(0)).clone();
            show["effects"][&lid(&sid, n)] = fx;
        }
        if chases.iter().any(|(k, _)| !k.starts_with('_')) { report.push(format!("Space {sid}: chases became chase effects; a look taken while one runs now leaves it running")); }
    }

    // Triggers
    let t = config["triggers"].clone();
    for sect in ["gpi", "rosstalk", "closures"] {
        for (k, a) in js_entries(&t[sect]) {
            if k.starts_with('_') { continue; }
            let c = cmd_for(&a, &format!("Trigger {sect} \"{k}\""), want, &show, &kind, &then_of, &mut report);
            let Some(c) = c else { continue };
            if sect == "closures" && truthy(&a["onOpen"]) {
                if let Some(o) = cmd_for(&a["onOpen"], &format!("Trigger closures \"{k}\" (open)"), want, &show, &kind, &then_of, &mut report) {
                    let v = if c.is_array() { c } else { let mut c = c; c["onOpen"] = o; c };
                    show["triggers"]["closures"][&k] = v;
                    continue;
                }
            }
            show["triggers"][sect][&k] = c;
        }
    }
    let ncc = t["cc"].as_object().map_or(0, |m| m.len());
    if ncc > 0 { report.push(format!("{ncc} Companion CC trigger(s) not carried (use RossTalk or GPI for now)")); }
    Ok((show, report))
}

/// Station levels (DMX percent per address, and group levels) as a show-file set block.
#[allow(clippy::too_many_arguments)]
fn to_set(show: &Value, report: &mut Vec<String>, by_addr: &HashMap<String, (String, Option<Sl>, bool)>, gref: &HashMap<String, String>, sid: &str, wl: Option<&str>,
          channels: &Value, groups: &Value, where_: &str) -> Map<String, Value> {
    let mut set: Map<String, Value> = Map::new();
    for (k, pct) in js_entries(channels) {
        let Some(at) = by_addr.get(&k) else { continue };
        let Some(slot) = &at.1 else { continue };
        if !at.2 { continue; }
        let mut p = to_num(&pct);
        if slot.bits == 16 {
            let u = k.split('/').next().unwrap_or("");
            let fine_key = format!("{u}/{}", to_num(&show["fixtures"][&at.0]["address"]) as i64 + slot.fine.unwrap_or(1) as i64 - 1);
            let c = js_round(p * 2.55) as i64;
            let f = js_round(if channels.get(&fine_key).map_or(true, |v| v.is_null()) { 0.0 } else { to_num(&channels[&fine_key]) } * 2.55) as i64;
            p = (((c << 8) + f) as f64) / 655.35;
        }
        let e = set.entry(at.0.clone()).or_insert_with(|| json!({}));
        e[&slot.param] = num(r_to(from_percent(slot, p), 1000.0));
    }
    // raw DMX: a unit with no dimmer channel shows its emitters as stored, so it sits at full virtual intensity
    let ids: Vec<String> = set.keys().cloned().collect();
    for id in ids {
        let slots = mode_of(&show["profiles"][jstr(&show["fixtures"][&id]["profile"])]).map(|m| m.slots).unwrap_or_default();
        let ps = set.get_mut(&id).unwrap();
        if !slots.iter().any(|x| x.param == "intensity") && EMITTERS.iter().any(|p| !ps[*p].is_null()) && ps["intensity"].is_null() { ps["intensity"] = json!(100); }
    }
    for (g, pct) in js_entries(groups) {
        let gk = gref.get(&g).cloned().unwrap_or_else(|| format!("{sid}.{g}"));
        if show["groups"].get(&gk).is_none() { report.push(format!("Space {sid}, {where_}: group {g} unknown; left out")); continue; }
        if wl == Some(g.as_str()) { continue; }
        if let Some(cur) = set.get(&gk) {
            if cur["intensity"] != pct {
                let cs = if cur["intensity"].is_null() { "undefined".to_string() } else { jstr(&cur["intensity"]) };
                report.push(format!("Space {sid}, {where_}: merged group {gk} was at {cs} and {} per universe; kept {}", jstr(&pct), jstr(&pct)));
            }
        }
        set.insert(gk, json!({ "intensity": pct }));
    }
    set
}

#[allow(clippy::too_many_arguments)]
fn cmd_for(a: &Value, where_: &str, want: Option<&[String]>, show: &Value, kind: &HashMap<String, &str>, then_of: &HashMap<String, Vec<String>>, report: &mut Vec<String>) -> Option<Value> {
    let o = a.as_object()?;
    let inw = |x: &Value| want.map_or(true, |w| w.iter().any(|y| *y == jstr(x)));
    let lid = |sp: &Value, n: &Value| format!("{}.{}", jstr(sp), jstr(n));
    if truthy(&a["panic"]) { return if want.is_some() && a["panic"] != "all" && !inw(&a["panic"]) { None } else { Some(json!({ "op": "panic", "space": a["panic"] })) }; }
    if truthy(&a["release"]) { return if want.is_some() && a["release"] != "all" && !inw(&a["release"]) { None } else { Some(json!({ "op": "release", "space": a["release"] })) }; }
    if truthy(&a["space"]) && want.is_some() && !inw(&a["space"]) { return None; }
    if truthy(&a["space"]) && truthy(&a["look"]) {
        let id = lid(&a["space"], &a["look"]);
        match kind.get(&id).copied() {
            Some("overlay") => return Some(json!({ "op": "overlay", "space": a["space"], "overlay": id, "on": true })),
            Some("safe") => return Some(json!({ "op": "panic", "space": a["space"] })),
            Some("look") => {}
            _ => { report.push(format!("{where_}: look {} not imported", jstr(&a["look"]))); return None; }
        }
        let then: Vec<Value> = then_of.get(&id).into_iter().flatten().filter(|t| kind.get(*t).copied() == Some("overlay"))
            .map(|t| json!({ "op": "overlay", "space": a["space"], "overlay": t, "on": true })).collect();
        let fire = json!({ "op": "fire", "space": a["space"], "look": id });
        return Some(if then.is_empty() { fire } else { let mut v = vec![fire]; v.extend(then); Value::Array(v) });
    }
    if truthy(&a["space"]) && truthy(&a["chase"]) {
        let id = lid(&a["space"], &a["chase"]);
        if show["effects"].get(&id).is_none() { report.push(format!("{where_}: chase {} not imported", jstr(&a["chase"]))); return None; }
        return Some(json!({ "op": "fx", "space": a["space"], "fx": id, "on": true }));
    }
    if truthy(&a["space"]) && truthy(&a["stopChase"]) { return Some(json!({ "op": "fx", "space": a["space"], "fx": "all", "on": false })); }
    report.push(format!("{where_}: {} not carried yet", if o.contains_key("onair") { "on-air flag" } else { "action" }));
    None
}
