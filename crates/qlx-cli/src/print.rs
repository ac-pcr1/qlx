//! Print a command as the canonical line (port of `src/look/cli/print.js`). The echo, the history and the log show
//! this text, and `parse(print(cmd))` gives the same command back.
use crate::targets::parse_target;
use crate::util::{is_int, js_num, js_str};
use serde_json::Value;

/// `ctx`: the bar's `space` and `mode`.
pub struct PCtx<'a> { pub space: Option<&'a str>, pub mode: &'a str }

pub fn fmt(n: f64) -> String {
    let r = if n.abs() < 1.0 { (n * 1e5).round() / 1e5 } else { (n * 1000.0).round() / 1000.0 };
    js_num(r)
}
fn fv(v: &Value) -> String { fmt(v.as_f64().unwrap_or(f64::NAN)) }
pub fn time_text(t: &Value) -> String {
    if t.is_object() { format!("{}/{}", if t["up"].is_null() { String::new() } else { fv(&t["up"]) }, if t["down"].is_null() { String::new() } else { fv(&t["down"]) }) } else { fv(t) }
}
/// `/^(?:\d+(?:\.\d*)?|\.\d+)$/`
fn numeric_id(s: &str) -> bool { crate::util::is_num(s) }
pub fn library_number_text(n: &Value) -> String { js_str(n) }

pub fn print_targets(show: &Value, targets: &[String]) -> String {
    targets.iter().enumerate().map(|(i, s)| {
        let t = parse_target(s);
        let word = crate::targets::target_text(show, s.strip_prefix('-').unwrap_or(s));
        if t.map_or(false, |t| t.neg) { format!("- {word}") } else if i > 0 { format!("+ {word}") } else { word }
    }).collect::<Vec<_>>().join(" ")
}

fn section_of(kind: &str) -> Option<&'static str> { match kind { "look" => Some("looks"), "overlay" => Some("overlays"), "fx" => Some("fx"), _ => None } }

/// LOOK 2shot, OVERLAY goal, GROUP 7, CP 5, PALETTE warm-key. `number` and `palette` come from a command that
/// records something new.
pub fn object_text(show: &Value, kind: &str, id: &str, number: Option<&Value>, palette: Option<&str>) -> String {
    if let Some(sec) = section_of(kind) {
        let n = number.filter(|n| !n.is_null()).cloned().or_else(|| if numeric_id(id) { show[sec][id]["number"].clone().into() } else { None }).filter(|n| !n.is_null());
        return format!("{} {}", kind.to_uppercase(), n.map_or(id.to_string(), |n| library_number_text(&n)));
    }
    if kind == "group" {
        let n = number.filter(|n| !n.is_null()).cloned().unwrap_or_else(|| show["groups"][id]["number"].clone());
        return format!("GROUP {}", if n.is_null() { id.to_string() } else { js_str(&n) });
    }
    let p = &show["presets"][id];
    let n = number.filter(|n| !n.is_null()).cloned().unwrap_or_else(|| p["number"].clone());
    let k = palette.map(String::from).or_else(|| p["palette"].as_str().map(String::from)).unwrap_or_else(|| "all".into());
    if !n.is_null() { return format!("{} {}", match k.as_str() { "color" => "CP", "intensity" => "IP", _ => "PR" }, js_str(&n)); }
    format!("PALETTE {id}")
}
fn preset_ref(show: &Value, id: &str) -> String { object_text(show, "preset", id, None, None) }
fn s(v: &Value) -> &str { v.as_str().unwrap_or("") }

fn value_text(show: &Value, p: &str, v: &Value) -> String {
    let word = if p == "intensity" { "AT".to_string() } else { p.to_uppercase() };
    if let Some(n) = v.as_f64() {
        if p == "intensity" && n == 100.0 { return "FULL".into(); }
        if p == "intensity" && n == 0.0 { return "OUT".into(); }
        return format!("{word} {}", fmt(n));
    }
    if !v["relPercent"].is_null() {
        let rp = v["relPercent"].as_f64().unwrap_or(0.0);
        if v["scaleOf"] == true { return format!("{word} / {}", fmt(rp + 100.0)); }
        return format!("{word} {}{}%", if rp < 0.0 { "-" } else { "+" }, js_num(rp.abs()));
    }
    if !v["rel"].is_null() { let r = v["rel"].as_f64().unwrap_or(0.0); return format!("{word} {}{}", if r < 0.0 { "-" } else { "+" }, fmt(r.abs())); }
    format!("{word} {}", preset_ref(show, s(&v["preset"])))
}

fn layer_of(ctx: &PCtx) -> &'static str { if ctx.mode == "run" { "manual" } else { "programmer" } }
fn layer_word(layer: &str, ctx: &PCtx) -> String { if layer == layer_of(ctx) { String::new() } else { format!("{} ", layer.to_uppercase()) } }
fn strs(v: &Value) -> Vec<String> { v.as_array().map(|a| a.iter().map(|x| js_str(x)).collect()).unwrap_or_default() }

pub fn print_command(show: &Value, cmd: &Value, ctx: &PCtx) -> String {
    let sp = s(&cmd["space"]);
    let pre = if !sp.is_empty() && sp != "all" && ctx.space.map_or(false, |c| !c.is_empty() && sp != c) { format!("SPACE {sp} ") } else { String::new() };
    let all = if sp == "all" { " ALL" } else { "" };
    let num_pre = |id: &str| if numeric_id(id) { pre.clone() } else { String::new() };
    let op = s(&cmd["op"]);
    let on_false = cmd["on"] == false;
    let cut_fx = if cmd["cutFx"] == true { "!!" } else { "" };
    match op {
        "fire" => format!("{}TAKE {}{}{cut_fx}", num_pre(s(&cmd["look"])), object_text(show, "look", s(&cmd["look"]), None, None), if cmd["fade"].is_null() { String::new() } else { format!(" TIME {}", fv(&cmd["fade"])) }),
        "overlay" => format!("{}{} {}", num_pre(s(&cmd["overlay"])), if on_false { "RELEASE" } else { "TAKE" }, object_text(show, "overlay", s(&cmd["overlay"]), None, None)),
        "rec" => {
            let id = s(&cmd["rec"]);
            let n = &show["recordings"][id]["number"];
            let what = if id == "all" { String::new() } else { format!(" {}", if n.is_null() { id.to_string() } else { library_number_text(n) }) };
            format!("{pre}{} REC{what}{}", if on_false { "RELEASE" } else { "TAKE" }, if cmd["cut"] == true { "!!" } else { "" })
        }
        "release" => format!("{pre}RELEASE{all}{cut_fx}"),
        "fx" => {
            let bang = if cmd["cut"].as_bool().unwrap_or(false) { if sp == "all" { "!!" } else { "!" } } else { "" };
            if s(&cmd["fx"]) == "all" {
                if cmd["stopAll"].as_bool().unwrap_or(false) || sp == "all" { return format!("STOP ALL FX{bang}"); }
                return format!("{pre}RELEASE FX{bang}");
            }
            format!("{}{} {}{}", num_pre(s(&cmd["fx"])), if on_false { "RELEASE" } else { "TAKE" }, object_text(show, "fx", s(&cmd["fx"]), None, None), if on_false { bang } else { "" })
        }
        "fxrate" => format!("{}RATE {} {}", num_pre(s(&cmd["fx"])), object_text(show, "fx", s(&cmd["fx"]), None, None), rate_text(&cmd["rate"])),
        "bus" => {
            if s(&cmd["recipe"]) == "all" { return format!("{pre}BUS{} OFF{}", if sp == "all" { " ALL" } else { "" }, if cmd["cut"].as_bool().unwrap_or(false) { "!" } else { "" }); }
            let r = &show["effectsBus"]["recipes"][s(&cmd["recipe"])];
            let name = r["name"].as_str().filter(|x| !x.is_empty()).unwrap_or(s(&cmd["recipe"]));
            format!("{pre}BUS {}{}{}", name.to_uppercase(), if on_false { " OFF" } else { "" }, if cmd["level"].is_null() { String::new() } else { format!(" LEVEL {}", fv(&cmd["level"])) })
        }
        "fxgm" | "gm" => format!("{pre}{}{all} {}{}", if op == "gm" { "GM" } else { "FXGM" }, if cmd["level"].as_f64() == Some(100.0) { "FULL".to_string() } else { fv(&cmd["level"]) }, if cmd["time"].is_null() { String::new() } else { format!(" TIME {}", fv(&cmd["time"])) }),
        "buskill" => format!("{pre}KILL BUS {}", js_str(&cmd["id"])),
        "back" => format!("{pre}BACK{all}{}{cut_fx}", if cmd["fade"].is_null() { String::new() } else { format!(" TIME {}", fv(&cmd["fade"])) }),
        "panic" => format!("{pre}SAFE{all}{}", if on_false { " OFF" } else { "" }),
        "blackout" => format!("{pre}BLACKOUT{all}{}", if on_false { " OFF" } else { "" }),
        "onair" => format!("{pre}ONAIR{all}{}", if cmd["on"].as_bool().unwrap_or(false) { "" } else { " OFF" }),
        "talent" => {
            let cli = |t: &str| crate::util::name_key(t).to_uppercase();
            let pos = &show["spaces"][sp]["talentPositions"][s(&cmd["position"])];
            let person = js_str(&cmd["person"]);
            let who = if cmd["person"].is_null() || person.to_uppercase() == "NONE" { "NONE".to_string() } else {
                let p = &show["talent"][&person];
                let t = p["short"].as_str().filter(|x| !x.is_empty()).or(p["name"].as_str().filter(|x| !x.is_empty())).unwrap_or(&person);
                cli(t)
            };
            let pn = pos["name"].as_str().filter(|x| !x.is_empty()).unwrap_or(s(&cmd["position"]));
            format!("{pre}TALENT {} {who}", cli(pn))
        }
        "position" => {
            let id = s(&cmd["position"]);
            let known = show["spaces"][sp]["talentPositions"][id]["name"].as_str().filter(|x| !x.is_empty()).unwrap_or(id);
            if cmd["remove"] == true { return format!("{pre}DELETE POSITION {}", known.to_uppercase()); }
            let name = if id.is_empty() { s(&cmd["name"]) } else { known };
            let roles: String = ["key", "fill", "back", "side"].iter().filter_map(|r| cmd.get(*r).map(|v| {
                let g = v.as_str().filter(|g| !g.is_empty());
                let text = g.map_or("NONE".to_string(), |g| show["groups"][g]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(g).to_uppercase());
                format!(" {} {text}", r.to_uppercase())
            })).collect();
            match cmd["name"].as_str() {
                Some(new) if !id.is_empty() => format!("{pre}LABEL POSITION {} {new}", name.to_uppercase()),
                _ => format!("{pre}POSITION {}{roles}", name.to_uppercase()),
            }
        }
        "positionimport" => format!("{pre}IMPORT POSITIONS FROM {}{}", cmd["from"].as_str().map_or("FILE".to_string(), |f| f.to_uppercase()),
            cmd["fromSpace"].as_str().filter(|x| !x.is_empty()).map_or(String::new(), |x| format!(" SPACE {}", x.to_uppercase()))),
        "set" => {
            let targets = strs(&cmd["targets"]);
            let mut parts = vec![print_targets(show, &targets)];
            let mut vals: Vec<(&String, &Value)> = cmd["values"].as_object().map(|o| o.iter().collect()).unwrap_or_default();
            vals.sort_by_key(|(k, _)| if k.as_str() == "intensity" { 0 } else { 1 });
            let x_num = cmd["values"]["x"].is_number();
            let y_num = cmd["values"]["y"].is_number();
            for (p, v) in vals {
                if p == "y" && v.is_number() && x_num { continue; }
                parts.push(if p == "x" && v.is_number() && y_num { format!("XY {} {}", fv(v), fv(&cmd["values"]["y"])) } else { value_text(show, p, v) });
            }
            for id in strs(&cmd["presets"]) { parts.push(preset_ref(show, &id)); }
            if !cmd["time"].is_null() { parts.push(format!("TIME {}", time_text(&cmd["time"]))); }
            format!("{pre}{}{}", layer_word(s(&cmd["layer"]), ctx), parts.join(" "))
        }
        "clear" => {
            let t = strs(&cmd["targets"]);
            if !t.is_empty() { return format!("{pre}{}{} AT{}", layer_word(s(&cmd["layer"]), ctx), print_targets(show, &t), if cmd["time"].is_null() { String::new() } else { format!(" TIME {}", time_text(&cmd["time"])) }); }
            format!("{pre}CLEAR{}{all}", if s(&cmd["layer"]) == layer_of(ctx) { String::new() } else { format!(" {}", s(&cmd["layer"]).to_uppercase()) })
        }
        "parked" => format!("{pre}{} PROGRAMMER{all}", if s(&cmd["action"]) == "discard" { "DISCARD" } else { "RESTORE" }),
        "reset" => "RESET STATE".into(),
        "devnote" => format!("NOTE {}", s(&cmd["text"])),
        "output" => match s(&cmd["action"]) {
            "kill" => format!("OUTPUT KILL{}", if s(&cmd["how"]) == "terminate" { " TERMINATE" } else { "" }),
            x => format!("OUTPUT {}", x.to_uppercase()),
        },
        "pairtest" => format!("TEST FAILOVER{}", if cmd["holdMs"].is_null() { String::new() } else { format!(" {}", js_num(cmd["holdMs"].as_f64().unwrap_or(0.0) / 1000.0)) }),
        "record" => {
            let t = strs(&cmd["targets"]);
            let sel = if t.is_empty() { String::new() } else { format!("{} ", print_targets(show, &t)) };
            let verb = if s(&cmd["mode"]) == "update" { "UPDATE" } else { "RECORD" };
            if s(&cmd["kind"]) == "safe" { return format!("{pre}{sel}{verb} SAFE{}", if cmd["replace"].as_bool().unwrap_or(false) { " REPLACE" } else { "" }); }
            let mut mods: Vec<String> = vec![];
            for k in ["type", "param"] { if let Some(x) = cmd[k].as_str().filter(|x| !x.is_empty()) { mods.push(x.to_uppercase()); } }
            if cmd["replace"].as_bool().unwrap_or(false) { mods.push("REPLACE".into()); }
            if cmd["stage"].as_bool().unwrap_or(false) { mods.push("STAGE".into()); }
            match s(&cmd["presets"]) { "preset" => mods.push("PALETTE".into()), "look" => mods.push("ONLY".into()), _ => {} }
            format!("{pre}{sel}{verb} {}{}{}", object_text(show, s(&cmd["kind"]), s(&cmd["id"]), Some(&cmd["number"]), cmd["palette"].as_str()), if mods.is_empty() { String::new() } else { format!(" {}", mods.join(" ")) },
                if cmd["name"].as_str().map_or(false, |n| !n.is_empty()) { format!(" LABEL {}", s(&cmd["name"])) } else { String::new() })
        }
        "home" => format!("{pre}HOME {} {} {}", if cmd["fixture"].is_null() { format!("PROFILE {}", s(&cmd["profile"])) } else { format!("FIX {}", js_str(&cmd["fixture"])) }, js_str(&cmd["param"]).to_uppercase(), if cmd["value"].is_null() { "DEFAULT".to_string() } else { fv(&cmd["value"]) }),
        "lookchannel" => {
            let target = format!("{pre}{}", object_text(show, s(&cmd["kind"]), s(&cmd["id"]), None, None));
            if let Some(c) = cmd["changes"].as_array() { return format!("RE-RECORD {target} \u{b7} {} CH", c.len()); }
            format!("{target} CHANNEL {} {}", js_str(&cmd["fixture"]), if cmd["level"].is_null() { "REMOVE".to_string() } else { format!("AT {}", library_number_text(&cmd["level"])) })
        }
        "lookchannels" => format!("{pre}{} \u{b7} SET {} CHANNELS{}", object_text(show, s(&cmd["kind"]), s(&cmd["id"]), None, None), cmd["fixtures"].as_array().map_or(0, |a| a.len()), if cmd["level"].is_number() { format!(" AT {}%", library_number_text(&cmd["level"])) } else { String::new() }),
        "palvalue" => {
            let base = object_text(show, "preset", s(&cmd["id"]), None, None);
            if let Some(set) = cmd["set"].as_object() { return format!("{base} {} FIXTURES {}", set.len(), if cmd["gel"].as_str().map_or(false, |g| !g.is_empty()) { format!("GEL {}", s(&cmd["gel"])) } else { "COLOUR".into() }); }
            let fx = cmd["fixtures"].as_array().cloned().unwrap_or_default();
            let who = if fx.len() == 1 { let id = js_str(&fx[0]); let l = &show["fixtures"][&id]["label"]; format!("FIX {}", if l.is_null() { id } else { js_str(l) }) } else { format!("{} FIXTURES", fx.len()) };
            let what = if s(&cmd["param"]) == "*" { "REMOVED".to_string() } else { format!("{} {}", s(&cmd["param"]).to_uppercase(), if cmd["value"].is_null() { "TAKEN OUT".to_string() } else { fv(&cmd["value"]) }) };
            format!("{base} {who} {what}")
        }
        "delete" => format!("DELETE {}", object_text(show, s(&cmd["kind"]), s(&cmd["id"]), None, None)),
        "copy" => format!("COPY {} TO {}{}", object_text(show, s(&cmd["kind"]), s(&cmd["id"]), None, None), if cmd["number"].is_null() { js_str(&cmd["to"]) } else { library_number_text(&cmd["number"]) }, if cmd["replace"].as_bool().unwrap_or(false) { " REPLACE" } else { "" }),
        "move" => format!("MOVE {} TO {}{}", object_text(show, s(&cmd["kind"]), s(&cmd["id"]), None, None), library_number_text(&cmd["number"]), if cmd["replace"].as_bool().unwrap_or(false) { " REPLACE" } else { "" }),
        "undo" => "UNDO".into(),
        "redo" => "REDO".into(),
        "label" => format!("LABEL {} {}", object_text(show, s(&cmd["kind"]), s(&cmd["id"]), None, None), js_str(&cmd["name"])),
        "convert" => format!("{} AS {}", object_text(show, s(&cmd["kind"]), s(&cmd["id"]), None, None), s(&cmd["to"]).to_uppercase()),
        "place" => {
            let pos = cmd["positions"].as_object().cloned().unwrap_or_default();
            let ids: Vec<&String> = pos.keys().collect();
            let vals: Vec<&Value> = pos.values().collect();
            if ids.len() == 1 && vals[0].is_object() { return format!("{} PLACE {} {}", print_targets(show, &[format!("fix:{}", ids[0])]), fv(&vals[0]["x"]), fv(&vals[0]["y"])); }
            if !ids.is_empty() && ids.len() <= 40 && vals.iter().all(|v| v.is_null()) { return format!("{} PLACE OFF", print_targets(show, &ids.iter().map(|f| format!("fix:{f}")).collect::<Vec<_>>())); }
            format!("PLACE {} FIXTURE{}", ids.len(), if ids.len() == 1 { "" } else { "S" })
        }
        "recipe" => format!("{} RECIPE {}", if cmd["recipe"].is_null() { "DELETE" } else { "SAVE" }, js_str(&cmd["id"])),
        "config" => {
            let key = if cmd["key"].is_null() { String::new() } else {
                let k = match &cmd["key"] { Value::Array(a) => a.iter().map(js_str).collect::<Vec<_>>().join(" "), o => js_str(o) };
                format!(" {}", k.to_uppercase())
            };
            format!("SETUP {}{key}{}", js_str(&cmd["section"]).to_uppercase(), if cmd["value"].is_null() && cmd.get("value").is_some() { " DELETE" } else { "" })
        }
        "fields" => format!("{} {}", object_text(show, s(&cmd["kind"]), s(&cmd["id"]), None, None), if s(&cmd["kind"]) == "fx" { fx_fields_text(show, &cmd["set"]) } else { fields_text(&cmd["set"]) }).trim().to_string(),
        _ => cmd.to_string(),
    }
}

fn rate_text(r: &Value) -> String {
    if r.is_null() { "RESET".into() } else if !r["bpm"].is_null() { format!("BPM {}", fv(&r["bpm"])) } else if !r["period"].is_null() { format!("PERIOD {}", fv(&r["period"])) } else { fv(&r["hz"]) }
}

fn fields_text(set: &Value) -> String {
    let mut out: Vec<String> = vec![];
    let has = |k: &str| set.get(k).is_some();
    if has("timing") {
        let t = &set["timing"];
        if t.is_null() { out.push("TIME".into()); }
        else {
            if !t["intensity"].is_null() { out.push(format!("TIME {}", time_text(&t["intensity"]))); }
            if !t["delay"].is_null() { out.push(format!("DELAY {}", fv(&t["delay"]))); }
        }
    }
    if let Some(tags) = set["tags"].as_array() { out.push(format!("TAG {}", tags.iter().map(js_str).collect::<Vec<_>>().join(" ")).trim().to_string()); }
    if has("archived") { out.push(if set["archived"].as_bool().unwrap_or(false) { "ARCHIVE".into() } else { "UNARCHIVE".into() }); }
    if !set["priority"].is_null() { out.push(format!("PRIORITY {}", js_str(&set["priority"]))); }
    if let Some(m) = set["merge"].as_str().filter(|m| !m.is_empty()) { out.push(m.to_uppercase()); }
    if !set["in"].is_null() { out.push(format!("IN {}", fv(&set["in"]))); }
    if !set["out"].is_null() { out.push(format!("OUT {}", fv(&set["out"]))); }
    if has("exclusive") { out.push(if set["exclusive"].is_null() { "EXCLUSIVE".into() } else { format!("EXCLUSIVE {}", js_str(&set["exclusive"])) }); }
    if has("hit") { if set["hit"].is_null() { out.push("HIT".into()); } else if !set["hit"]["hold"].is_null() { out.push(format!("HIT {}", fv(&set["hit"]["hold"]))); } }
    if let Some(r) = set["retrigger"].as_str().filter(|r| !r.is_empty()) { out.push(format!("RETRIGGER {}", r.to_uppercase())); }
    if !set["name"].is_null() { out.push(format!("LABEL {}", js_str(&set["name"]))); }
    out.join(" ")
}

fn fx_fields_text(show: &Value, set: &Value) -> String {
    let mut out: Vec<String> = vec![];
    if let Some(t) = set["type"].as_str().filter(|x| !x.is_empty()) { out.push(t.to_uppercase()); }
    if let Some(t) = set["param"].as_str().filter(|x| !x.is_empty()) { out.push(format!("PARAM {}", t.to_uppercase())); }
    if let Some(t) = set["shape"].as_str().filter(|x| !x.is_empty()) { out.push(format!("SHAPE {}", t.to_uppercase())); }
    for k in ["low", "high", "size"] { if !set[k].is_null() { out.push(format!("{} {}", k.to_uppercase(), fv(&set[k]))); } }
    if set["rate"].is_object() { out.push(if !set["rate"]["hz"].is_null() { format!("RATE {}", fv(&set["rate"]["hz"])) } else { rate_text(&set["rate"]) }); }
    if !set["spread"].is_null() { out.push(format!("SPREAD {}", fv(&set["spread"]))); }
    if let Some(t) = set["order"].as_str().filter(|x| !x.is_empty()) { out.push(format!("ORDER {}", t.to_uppercase())); }
    if let Some(t) = set["direction"].as_str().filter(|x| !x.is_empty()) { out.push(format!("DIRECTION {}", t.to_uppercase())); }
    for k in ["fade", "smooth", "seed"] { if !set[k].is_null() { out.push(format!("{} {}", k.to_uppercase(), fv(&set[k]))); } }
    if !set["in"].is_null() { out.push(format!("IN {}", fv(&set["in"]))); }
    if !set["out"].is_null() { out.push(format!("OUT {}", fv(&set["out"]))); }
    if !set["priority"].is_null() { out.push(format!("PRIORITY {}", js_str(&set["priority"]))); }
    if set.get("duration").map_or(false, |d| d.is_null()) { out.push("LOOP".into()); }
    else if !set["duration"].is_null() { out.push(format!("DURATION {}", fv(&set["duration"]))); }
    if !set["stopOnTake"].is_null() { out.push(format!("ONTAKE {}", if set["stopOnTake"] == true { "STOP" } else { "KEEP" })); }
    if set.get("exclusive").is_some() { out.push(if set["exclusive"].is_null() { "EXCLUSIVE".into() } else { format!("EXCLUSIVE {}", js_str(&set["exclusive"])) }); }
    if let Some(steps) = set["steps"].as_array() {
        out.push(format!("STEPS {}", steps.iter().map(|st| if let Some(p) = st["preset"].as_str().filter(|x| !x.is_empty()) { preset_ref(show, p) } else if st["intensity"].as_f64() == Some(100.0) { "FULL".into() } else { "OUT".into() }).collect::<Vec<_>>().join(" ")));
    }
    if !set["name"].is_null() { out.push(format!("LABEL {}", js_str(&set["name"]))); }
    out.join(" ")
}

#[allow(dead_code)]
fn _unused(_: &str) -> bool { is_int("") }

/// The bar's summary of a selection, and the line that can be edited back (null when the summary reorders it).
pub fn selection_text(show: &Value, targets: &[String]) -> (String, Option<String>) {
    let original = print_targets(show, targets);
    let plain = !targets.is_empty() && targets.iter().all(|raw| parse_target(raw).map_or(false, |t| !t.neg && (t.typ == "fix" || t.typ == "range")));
    if !plain { return (original.clone(), Some(original)); }
    let (fixtures, errors) = crate::targets::expand_targets(show, None, targets);
    if !errors.is_empty() || fixtures.is_empty() { return (original.clone(), Some(original)); }
    let first_space = show["fixtures"][fixtures[0].as_str()]["space"].as_str();
    let one_space = fixtures.iter().all(|f| show["fixtures"][f.as_str()]["space"].as_str() == first_space);
    let mut canonical = fixtures.clone();
    if one_space { canonical.sort_by(|a, b| crate::targets::channel_id_number(a).unwrap_or(f64::INFINITY).partial_cmp(&crate::targets::channel_id_number(b).unwrap_or(f64::INFINITY)).unwrap_or(std::cmp::Ordering::Equal)); }
    let selection = print_targets(show, &crate::targets::compact_fixture_targets(show, &canonical));
    let input = if canonical == fixtures { Some(selection.clone()) } else { None };
    (selection, input)
}
