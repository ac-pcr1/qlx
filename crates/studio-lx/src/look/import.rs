//! QLX IMPORT (port of `src/look/importers.js`): every format becomes a QLX show (or the sections of one it
//! carries), then one review (what is new, changed, removed, and what the show checker says) before anything is
//! applied. Formats: qlx, station, eos, eoscsv, ma2, ma3, csv, gdtf, mvr, ofl.

use serde_json::{json, Map, Value};

use super::zipxml::{parse_xml, unzip, Node};
use crate::util::{num, to_num};

pub const SECTIONS: [&str; 11] = ["spaces", "profiles", "fixtures", "groups", "presets", "looks", "overlays", "effects", "triggers", "kiosks", "decks"];
pub const LIBRARY_SECTIONS: [&str; 3] = ["looks", "overlays", "effects"];

pub fn format_label(f: &str) -> &'static str {
    match f {
        "qlx" => "QLX show", "station" => "Station file", "eos" => "Eos ASCII", "eoscsv" => "Eos CSV export", "ma2" => "grandMA2 XML",
        "ma3" => "grandMA3 XML", "csv" => "CSV patch", "gdtf" => "GDTF fixture type", "mvr" => "MVR scene", "ofl" => "Open Fixture Library", _ => "",
    }
}

#[derive(Clone)]
pub struct Imported {
    pub format: String,
    pub label: String,
    pub show: Value,
    pub report: Vec<String>,
    pub whole: bool,
    pub spaces: Vec<String>,
    pub title: String,
    pub asc: Option<String>,
    pub options: Value,
}
impl Imported {
    pub fn new(show: Value, report: Vec<String>) -> Imported {
        Imported { format: String::new(), label: String::new(), show, report, whole: false, spaces: vec![], title: String::new(), asc: None, options: json!({}) }
    }
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in s.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() { if gap && !out.is_empty() { out.push('_'); } gap = false; out.push(c); } else { gap = true; }
    }
    if out.is_empty() { "x".into() } else { out }
}

pub fn latin1(b: &[u8]) -> String { b.iter().map(|&c| c as char).collect() }
pub fn utf8(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }

fn array_index(k: &str) -> Option<u64> {
    if k == "0" || (!k.is_empty() && !k.starts_with('0') && k.bytes().all(|c| c.is_ascii_digit())) { k.parse().ok().filter(|n| *n < 4_294_967_295) } else { None }
}

/// JavaScript's view of a parsed document: whole-number keys first and ascending in every object, whole floats as
/// integers (so JSON text and comparisons match what Node holds).
pub fn js_normalize(v: Value) -> Value {
    match v {
        Value::Object(m) => {
            let (mut nums, rest): (Vec<_>, Vec<_>) = m.into_iter().partition(|(k, _)| array_index(k).is_some());
            nums.sort_by_key(|(k, _)| array_index(k).unwrap());
            Value::Object(nums.into_iter().chain(rest).map(|(k, v)| (k, js_normalize(v))).collect::<Map<_, _>>())
        }
        Value::Array(a) => Value::Array(a.into_iter().map(js_normalize).collect()),
        Value::Number(n) => match n.as_f64() { Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 9.0e15 => json!(f as i64), _ => Value::Number(n) },
        o => o,
    }
}

fn line_starts(text: &str, pred: impl Fn(&str) -> bool) -> bool { text.split('\n').any(|l| pred(l.trim_start())) }
fn word_end(s: &str, n: usize) -> bool { s.as_bytes().get(n).map_or(true, |c| !(c.is_ascii_alphanumeric() || *c == b'_')) }

// ---------------------------------------------------------------- which format
pub fn detect(name: &str, buf: &[u8]) -> Result<Option<String>, String> {
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    if ext == "gdtf" { return Ok(Some("gdtf".into())); }
    if ext == "mvr" { return Ok(Some("mvr".into())); }
    if ext == "csv" || ext == "tsv" {
        let head = latin1(&buf[..buf.len().min(65536)]);
        let eos = line_starts(&head, |l| l.strip_prefix("START_").map_or(false, |r| ["LEVELS", "TARGETS", "CHANNELS", "FIXTURES", "PATCH"].iter().any(|w| r.starts_with(w) && word_end(r, w.len()))));
        return Ok(Some(if eos { "eoscsv" } else { "csv" }.into()));
    }
    if buf.len() > 1 && buf[0] == 0x50 && buf[1] == 0x4b {
        let z = unzip(buf)?;
        if z.entry("GeneralSceneDescription.xml").is_some() { return Ok(Some("mvr".into())); }
        if z.entry("description.xml").is_some() { return Ok(Some("gdtf".into())); }
        if z.entries.iter().any(|e| { let n = e.name.to_lowercase(); n.ends_with(".esf") || n.ends_with(".dat") || e.name == "showdat.dat" }) {
            return Err("an Eos native show file: export ASCII on the console (File > Export > ASCII) and import that".into());
        }
        return Ok(None);
    }
    let head = latin1(&buf[..buf.len().min(4096)]);
    if head.trim_start().starts_with('{') {
        let j: Value = serde_json::from_slice(buf).map_err(|_| "not valid JSON".to_string())?;
        if !j["qlx"].is_null() { return Ok(Some("qlx".into())); }
        if j["spaces"].is_array() { return Ok(Some("station".into())); }
        if j["availableChannels"].is_object() && j["modes"].is_array() { return Ok(Some("ofl".into())); }
        return Ok(None);
    }
    let ident = line_starts(&head, |l| l.strip_prefix("Ident").map_or(false, |r| r.chars().next().map_or(false, |c| c.is_whitespace())));
    let cue = head.split('\n').any(|l| l.starts_with("Cue") && l[3..].chars().next().map_or(false, |c| c.is_whitespace()));
    if ident || head.contains("$Patch") || head.contains("$ParamType") || cue || ext == "asc" { return Ok(Some("eos".into())); }
    if let Some(ma) = super::ma_xml::detect_ma(name, buf)? { return Ok(Some(ma)); }
    let first = head.split(|c| c == '\n' || c == '\r').next().unwrap_or("");
    if first.contains(|c| c == ',' || c == ';' || c == '\t') { return Ok(Some("csv".into())); }
    Ok(None)
}

pub struct FileIn { pub name: String, pub buf: Vec<u8> }

// ---------------------------------------------------------------- read one file
pub fn read_import(name: &str, buf: &[u8], files: &[FileIn], options: &Value, current: &Value) -> Result<Imported, String> {
    if !files.is_empty() {
        let mut all: Vec<(&str, &[u8])> = vec![(name, buf)];
        all.extend(files.iter().map(|f| (f.name.as_str(), f.buf.as_slice())));
        let mut csv = vec![];
        let mut asc = vec![];
        for (n, b) in &all { match detect(n, b)?.as_deref() { Some("eoscsv") => csv.push((*n, *b)), Some("eos") => asc.push((*n, *b)), _ => {} } }
        if csv.len() != 1 || asc.len() > 1 || csv.len() + asc.len() != all.len() {
            return Err("more than one file: only an Eos CSV export with the same show's ASCII export (.asc) read together".into());
        }
        let mut out = super::eos_csv::read_eos_show(csv[0].1, options, current, csv[0].0, asc.first().copied())?;
        out.format = "eoscsv".into();
        out.label = format!("{}{}", format_label("eoscsv"), if asc.is_empty() { "" } else { " + ASCII" });
        return Ok(out);
    }
    let format = match options["format"].as_str().filter(|s| !s.is_empty()) {
        Some(f) => f.to_string(),
        None => detect(name, buf)?.ok_or_else(|| format!("can't tell what {name} is: QLX show, station file, Eos ASCII, Eos CSV, grandMA2/3 XML, CSV, GDTF, MVR or Open Fixture Library"))?,
    };
    let mut out = match format.as_str() {
        "qlx" => read_qlx(buf)?,
        "station" => read_station(buf)?,
        "eos" => super::eos_ascii::read_eos(buf, options, current)?,
        "eoscsv" => super::eos_csv::read_eos_show(buf, options, current, name, None)?,
        "ma2" | "ma3" => super::ma_xml::read_ma(buf, options, current, &format)?,
        "csv" => read_csv(buf, options, current)?,
        "gdtf" => read_gdtf(buf)?,
        "mvr" => read_mvr(buf, options, current)?,
        "ofl" => read_ofl(buf, name)?,
        f => return Err(format!("unknown format {f}")),
    };
    out.label = format_label(&format).to_string();
    out.format = format;
    out.show = js_normalize(out.show);
    Ok(out)
}

fn read_qlx(buf: &[u8]) -> Result<Imported, String> {
    let show: Value = serde_json::from_slice(buf).map_err(|e| e.to_string())?;
    let name = qlx_cli::util::js_str(&show["name"]);
    let name = if show["name"].is_null() { String::new() } else { name };
    let mut o = Imported::new(show, vec![format!("QLX show \"{name}\"")]);
    o.whole = true;
    Ok(o)
}

fn read_station(buf: &[u8]) -> Result<Imported, String> {
    let config: Value = serde_json::from_slice(buf).map_err(|e| e.to_string())?;
    let (show, report) = super::import_station::show_from_station(&config, None, None)?;
    let mut o = Imported::new(show, report);
    o.whole = true;
    Ok(o)
}

/// The target space: the one asked for, else the first space of the current show, else "main".
pub fn target_space(options: &Value, current: &Value) -> String {
    let ids: Vec<&String> = current["spaces"].as_object().map(|m| m.keys().filter(|k| !k.starts_with('_')).collect()).unwrap_or_default();
    if let Some(s) = options["space"].as_str() {
        let mut ch = s.chars();
        if ch.next().map_or(false, |c| c.is_ascii_alphanumeric()) && ch.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') { return s.to_string(); }
    }
    ids.first().map(|s| s.to_string()).unwrap_or_else(|| "main".into())
}

// ---------------------------------------------------------------- CSV patch
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let first = text.split('\n').next().unwrap_or("").trim_end_matches('\r');
    let count = |c: char| first.matches(c).count();
    let delim = if count('\t') > count(',') { '\t' } else if count(';') > count(',') { ';' } else { ',' };
    let chars: Vec<char> = text.chars().collect();
    let (mut rows, mut row, mut cell, mut q) = (vec![], vec![], String::new(), false);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if q {
            if c == '"' && chars.get(i + 1) == Some(&'"') { cell.push('"'); i += 1; } else if c == '"' { q = false; } else { cell.push(c); }
            i += 1;
            continue;
        }
        if c == '"' { q = true; }
        else if c == delim { row.push(std::mem::take(&mut cell)); }
        else if c == '\n' || c == '\r' {
            if c == '\r' && chars.get(i + 1) == Some(&'\n') { i += 1; }
            row.push(std::mem::take(&mut cell));
            if row.iter().any(|x: &String| !x.trim().is_empty()) { rows.push(std::mem::take(&mut row)); } else { row.clear(); }
        } else { cell.push(c); }
        i += 1;
    }
    row.push(cell);
    if row.iter().any(|x| !x.trim().is_empty()) { rows.push(row); }
    rows.into_iter().map(|r| r.into_iter().map(|x| x.trim().to_string()).collect()).collect()
}

const COLS: [(&str, &[&str]); 9] = [
    ("id", &["channel", "chan", "ch", "id", "fixture", "fixture id", "unit"]),
    ("label", &["label", "name", "text", "purpose", "description"]),
    ("universe", &["universe", "univ", "u"]),
    ("address", &["address", "addr", "dmx", "start", "start address", "dmx address"]),
    ("type", &["type", "profile", "fixture type", "personality", "model", "instrument type"]),
    ("mode", &["mode", "dmx mode"]),
    ("groups", &["group", "groups"]),
    ("x", &["x", "pos x", "position x"]),
    ("y", &["y", "pos y", "position y"]),
];

/// JavaScript `Number(string)`.
fn js_number(s: &str) -> f64 { to_num(&Value::String(s.to_string())) }

/// JavaScript `parseFloat`: the leading number of the string, else NaN.
pub fn parse_float(s: &str) -> f64 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') { i += 1; }
    let ds = i;
    while i < b.len() && b[i].is_ascii_digit() { i += 1; }
    let mut digits = i > ds;
    if i < b.len() && b[i] == b'.' { let j = i + 1; let mut k = j; while k < b.len() && b[k].is_ascii_digit() { k += 1; } if k > j || digits { digits |= k > j; i = k; } }
    if !digits { return f64::NAN; }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut k = i + 1;
        if k < b.len() && (b[k] == b'+' || b[k] == b'-') { k += 1; }
        let es = k;
        while k < b.len() && b[k].is_ascii_digit() { k += 1; }
        if k > es { i = k; }
    }
    t[..i].parse::<f64>().unwrap_or(f64::NAN)
}

fn read_csv(buf: &[u8], options: &Value, current: &Value) -> Result<Imported, String> {
    let text = utf8(buf);
    let rows = parse_csv(text.trim_start_matches('\u{feff}'));
    if rows.len() < 2 { return Err("the CSV needs a header row and at least one fixture".into()); }
    let head: Vec<String> = rows[0].iter().map(|h| h.to_lowercase()).collect();
    let col = |k: &str| -> Option<usize> { COLS.iter().find(|(n, _)| *n == k).and_then(|(_, names)| head.iter().position(|h| names.contains(&h.as_str()))) };
    let Some(addr_col) = col("address") else { return Err(format!("no address column (one of: {})", COLS[3].1.join(", "))) };
    let sid = target_space(options, current);
    let profiles: Map<String, Value> = current["profiles"].as_object().cloned().unwrap_or_default();
    let find_profile = |t: &str| -> Option<String> {
        if t.is_empty() { return None; }
        let lo = t.to_lowercase();
        profiles.keys().find(|id| id.to_lowercase() == lo || profiles[*id]["name"].as_str().unwrap_or("").to_lowercase() == lo || id.to_lowercase().ends_with(&format!(".{lo}"))).cloned()
    };
    let dflt: Option<String> = match options["profile"].as_str() { Some(p) if profiles.contains_key(p) => Some(p.to_string()), _ => if profiles.contains_key("dimmer") { Some("dimmer".into()) } else { None } };
    let mut show = json!({ "spaces": {}, "fixtures": {}, "groups": {}, "profiles": {} });
    if !profiles.contains_key("dimmer") { show["profiles"]["dimmer"] = json!({ "name": "Dimmer", "modes": { "std": { "footprint": 1, "slots": [{ "param": "intensity", "ch": 1 }] } } }); }
    let mut space = current["spaces"][&sid].clone();
    if !space.is_object() { space = json!({ "name": options["spaceName"].as_str().filter(|s| !s.is_empty()).unwrap_or(&sid) }); }
    let mut unis = current["spaces"][&sid]["universes"].as_object().cloned().unwrap_or_default();
    space["universes"] = Value::Object(Map::new());
    let mut report: Vec<String> = vec![];
    let mut unknown: Vec<(String, usize)> = vec![];
    let mut pos: Vec<(String, f64, f64)> = vec![];
    for (k, r) in rows.iter().enumerate().skip(1) {
        let k = k - 1;
        let get = |c: &str| -> String { col(c).and_then(|i| r.get(i)).cloned().unwrap_or_default() };
        let addr_s = r.get(addr_col).cloned().unwrap_or_default();
        let (mut u, mut a): (f64, f64);
        let uni = get("universe");
        u = js_number(&uni);
        let is_pair = {
            let b = addr_s.as_bytes();
            let d1 = b.iter().take_while(|c| c.is_ascii_digit()).count();
            d1 > 0 && d1 < b.len() && matches!(b[d1], b'.' | b'/' | b':') && b.len() > d1 + 1 && b[d1 + 1..].iter().all(|c| c.is_ascii_digit())
        };
        if is_pair { let parts: Vec<&str> = addr_s.split(|c| c == '.' || c == '/' || c == ':').collect(); u = js_number(parts[0]); a = js_number(parts[1]); } else { a = js_number(&addr_s); }
        if (u == 0.0 || u.is_nan()) && a > 512.0 { u = ((a - 1.0) / 512.0).floor() + 1.0; a = ((a - 1.0) % 512.0) + 1.0; }
        if u == 0.0 || u.is_nan() { u = 1.0; }
        if a.fract() != 0.0 || !a.is_finite() || a < 1.0 || a > 512.0 { report.push(format!("Row {}: address \"{}\" is not 1..512; left out", k + 2, addr_s)); continue; }
        let t = get("type");
        let pid = match find_profile(&t) { Some(p) => p, None => {
            if !t.is_empty() { match unknown.iter_mut().find(|(n, _)| *n == t) { Some(e) => e.1 += 1, None => unknown.push((t.clone(), 1)) } }
            dflt.clone().unwrap_or_else(|| "dimmer".into())
        } };
        let prof = profiles.get(&pid).or_else(|| show["profiles"].get(&pid));
        let modes: Vec<String> = match prof.and_then(|p| p["modes"].as_object()) { Some(m) => m.keys().cloned().collect(), None => vec!["std".into()] };
        let want = slug(&get("mode"));
        let mode = modes.iter().find(|m| **m == want).or_else(|| modes.first()).cloned().unwrap_or_default();
        let idraw = { let i = get("id"); if i.is_empty() { let l = slug(&get("label")); if get("label").is_empty() { String::new() } else { l } } else { i } };
        let id = if idraw.is_empty() { format!("f{}", k + 1) } else { idraw }.trim().to_string();
        let ok_id = { let mut ch = id.chars(); ch.next().map_or(false, |c| c.is_ascii_alphanumeric()) && ch.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-') };
        if !ok_id { report.push(format!("Row {}: id \"{}\" can't be used (letters, digits, . _ -); left out", k + 2, id)); continue; }
        if show["fixtures"].get(&id).is_some() { report.push(format!("Row {}: id {} appears twice; the first is kept", k + 2, id)); continue; }
        let ukey = (u as i64).to_string();
        if !unis.contains_key(&ukey) { unis.insert(ukey, json!({ "priority": 150 })); }
        let label = if get("label").is_empty() { id.clone() } else { get("label") };
        let mut f = json!({ "label": label, "profile": pid, "mode": mode, "space": sid, "universe": u as i64, "address": a as i64 });
        let (x, y) = (parse_float(&get("x")), parse_float(&get("y")));
        if x.is_finite() && y.is_finite() { pos.push((id.clone(), x, y)); }
        f["id_"] = Value::Null; f.as_object_mut().unwrap().remove("id_");
        show["fixtures"][&id] = f;
        for g in get("groups").split(|c| c == ';' || c == '|' || c == ',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let gid = format!("{}.{}", sid, slug(g));
            if show["groups"].get(&gid).is_none() {
                let mut base = current["groups"][&gid].clone();
                if !base.is_object() { base = json!({ "name": g }); }
                base["members"] = json!([]);
                show["groups"][&gid] = base;
            }
            show["groups"][&gid]["members"].as_array_mut().unwrap().push(json!(id));
        }
    }
    if !pos.is_empty() { place_on_plan(&pos, &mut show["fixtures"]); }
    for (t, n) in &unknown {
        report.push(format!("Type \"{t}\" ({n} fixture{}) is not in the show's fixture types: patched as {}. Import its GDTF or OFL file first, then the CSV again.", if *n > 1 { "s" } else { "" }, dflt.clone().unwrap_or_else(|| "dimmer".into()).to_uppercase()));
    }
    space["universes"] = Value::Object(unis);
    show["spaces"][&sid] = space;
    report.insert(0, format!("CSV patch: {} fixtures into space {}, {} groups", show["fixtures"].as_object().map_or(0, |m| m.len()), sid.to_uppercase(), show["groups"].as_object().map_or(0, |m| m.len())));
    let mut o = Imported::new(show, report);
    o.spaces = vec![sid.clone()];
    o.options = json!({ "space": sid, "profiles": profiles.keys().collect::<Vec<_>>() });
    Ok(o)
}

/// Positions in any unit (mm, feet, percent) into 4..96 % of the plan, keeping the aspect.
pub fn place_on_plan(pos: &[(String, f64, f64)], fixtures: &mut Value) {
    let xs: Vec<f64> = pos.iter().map(|p| p.1).collect();
    let ys: Vec<f64> = pos.iter().map(|p| p.2).collect();
    let in_pct = xs.iter().all(|v| *v >= 0.0 && *v <= 100.0) && ys.iter().all(|v| *v >= 0.0 && *v <= 100.0);
    let min = |v: &[f64]| v.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = |v: &[f64]| v.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let (x0, x1, y0, y1) = (min(&xs), max(&xs), min(&ys), max(&ys));
    let span = { let s = (x1 - x0).max(y1 - y0); if s == 0.0 || s.is_nan() { 1.0 } else { s } };
    let r1 = |v: f64| crate::util::js_round(v * 10.0) / 10.0;
    for (id, x, y) in pos {
        fixtures[id]["map"] = if in_pct { json!({ "x": num(r1(*x)), "y": num(r1(*y)) }) }
            else { json!({ "x": num(r1(4.0 + 92.0 * (x - x0) / span)), "y": num(r1(4.0 + 92.0 * (y1 - y) / span)) }) };
    }
}

// ---------------------------------------------------------------- fixture types: GDTF, OFL
fn gdtf_param(attr: &str) -> Option<&'static str> {
    Some(match attr.to_lowercase().as_str() {
        "dimmer" => "intensity", "coloradd_r" | "colorrgb_red" => "red", "coloradd_g" | "colorrgb_green" => "green", "coloradd_b" | "colorrgb_blue" => "blue",
        "coloradd_w" | "coloradd_ww" | "coloradd_cw" => "white", "coloradd_a" | "coloradd_ry" => "amber", "coloradd_gy" | "coloradd_l" => "lime",
        "ctc" | "cto" | "colortemperature" => "cct", "tint" => "tint", "hsb_hue" => "hue", "hsb_saturation" => "sat",
        "shutter1strobe" | "strobefrequency" => "strobe", _ => return None,
    })
}
fn dmx_default(d: Option<&str>) -> i64 {
    let s = d.unwrap_or("0/1");
    let mut it = s.split('/').map(js_number);
    let (v, b) = (it.next().unwrap_or(f64::NAN), it.next().unwrap_or(f64::NAN));
    let vi = v as i64;
    let x = if b == 2.0 { vi >> 8 } else if b == 3.0 { vi >> 16 } else if b == 4.0 { vi >> 24 } else { vi };
    if v.is_finite() { x.clamp(0, 255) } else { 0 }
}

pub struct GdtfProfile { pub id: String, pub profile: Value, pub notes: Vec<String> }

pub fn gdtf_profile(xml: &str) -> Result<GdtfProfile, String> {
    let root = parse_xml(xml);
    let ft = root.find("FixtureType").ok_or("no FixtureType in description.xml")?;
    let a = |k: &str| ft.attr(k);
    let or = |x: &'static str, y: &str| if y.is_empty() { x.to_string() } else { y.to_string() };
    let manuf = or("Unknown", a("Manufacturer"));
    let name = [a("LongName"), a("Name"), a("ShortName")].iter().find(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| "Fixture".into());
    let short = [a("ShortName"), a("Name")].iter().find(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| name.clone());
    let id = format!("gdtf.{}.{}", slug(&manuf), slug(&short));
    let mut modes = Map::new();
    let mut notes: Vec<String> = vec![];
    let dmx_modes: Vec<&Node> = ft.find("DMXModes").map(|d| d.find_all("DMXMode")).unwrap_or_default();
    for (n, m) in dmx_modes.iter().enumerate() {
        let mut slots: Vec<Value> = vec![];
        let mut footprint = 0i64;
        for ch in m.find_all("DMXChannel") {
            let brk = if ch.attr("DMXBreak").is_empty() { "1" } else { ch.attr("DMXBreak") };
            if brk != "1" { notes.push(format!("{}: channels on a second DMX break left out", m.attr("Name"))); continue; }
            let offs: Vec<i64> = ch.attr("Offset").split(',').map(js_number).filter(|x| *x > 0.0).map(|x| x as i64).collect();
            if offs.is_empty() { continue; }
            footprint = footprint.max(*offs.iter().max().unwrap());
            let lc = ch.find("LogicalChannel");
            let cf = lc.unwrap_or(ch).find("ChannelFunction");
            let attr = lc.map(|l| l.attr("Attribute")).filter(|s| !s.is_empty()).or_else(|| cf.map(|c| c.attr("Attribute")).filter(|s| !s.is_empty())).unwrap_or("");
            let p = gdtf_param(attr);
            let taken = |slots: &Vec<Value>, p: &str| slots.iter().any(|s| s["param"] == p);
            match p {
                Some(p) if !taken(&slots, p) => {
                    let mut s = json!({ "param": p, "ch": offs[0] });
                    if offs.len() >= 2 { s["bits"] = json!(16); s["fine"] = json!(offs[1]); }
                    if p == "cct" {
                        let (a, b) = (cf.map_or(f64::NAN, |c| js_number(c.attr("PhysicalFrom"))), cf.map_or(f64::NAN, |c| js_number(c.attr("PhysicalTo"))));
                        if a > 500.0 && b > 500.0 { s["min"] = num(a.min(b)); s["max"] = num(a.max(b)); if a > b { s["invert"] = json!(true); } } else { s["min"] = json!(2700); s["max"] = json!(6500); }
                    }
                    slots.push(s);
                }
                _ => {
                    let dflt = ch.attrs.get("Default").map(|s| s.as_str()).or_else(|| lc.and_then(|l| l.attrs.get("Default")).map(|s| s.as_str())).or_else(|| cf.and_then(|c| c.attrs.get("Default")).map(|s| s.as_str()));
                    let nm = format!("x_{}_{}", slug(if attr.is_empty() { "ch" } else { attr }), offs[0]);
                    slots.push(json!({ "param": nm, "ch": offs[0], "fixed": dmx_default(dflt) }));
                    if offs.len() > 1 && offs[1] != 0 { slots.push(json!({ "param": format!("x_{}_{}", slug(if attr.is_empty() { "ch" } else { attr }), offs[1]), "ch": offs[1], "fixed": 0 })); }
                }
            }
        }
        if !slots.is_empty() {
            let key = slug(&if m.attr("Name").is_empty() { format!("mode{}", n + 1) } else { m.attr("Name").to_string() });
            modes.insert(key, json!({ "footprint": footprint, "slots": slots, "label": if m.attr("Name").is_empty() { format!("Mode {}", n + 1) } else { m.attr("Name").to_string() } }));
        }
    }
    if modes.is_empty() { return Err(format!("{name}: no DMX modes with channels")); }
    let mut seen = vec![];
    notes.retain(|n| if seen.contains(n) { false } else { seen.push(n.clone()); true });
    Ok(GdtfProfile { id, profile: json!({ "name": format!("{manuf} {name}").trim(), "modes": modes }), notes })
}

fn modes_text(p: &Value) -> String {
    p["modes"].as_object().map(|m| m.values().map(|m| format!("{} ({} ch)", qlx_cli::util::js_str(&m["label"]), qlx_cli::util::js_str(&m["footprint"]))).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

fn read_gdtf(buf: &[u8]) -> Result<Imported, String> {
    let z = unzip(buf)?;
    let e = z.entry("description.xml").ok_or("no description.xml in the GDTF file")?;
    let g = gdtf_profile(&utf8(&z.read(e)?))?;
    let n = g.profile["modes"].as_object().map_or(0, |m| m.len());
    let mut report = vec![format!("GDTF {}: {} mode(s): {}", qlx_cli::util::js_str(&g.profile["name"]), n, modes_text(&g.profile))];
    report.extend(g.notes);
    let mut profiles = Map::new();
    profiles.insert(g.id, g.profile);
    Ok(Imported::new(json!({ "profiles": profiles }), report))
}

fn ofl_color(c: &str) -> Option<&'static str> {
    Some(match c.to_lowercase().as_str() { "red" => "red", "green" => "green", "blue" => "blue", "white" | "warm white" | "cold white" => "white", "amber" => "amber", "lime" => "lime", _ => return None })
}
fn kelvin(v: &Value) -> Option<f64> {
    let s = if v.is_null() { String::new() } else { qlx_cli::util::js_str(v) };
    let l = s.to_lowercase();
    let k = l.find('k')?;
    let head = l[..k].trim_end();
    let start = head.rfind(|c: char| !(c.is_ascii_digit() || c == '.')).map_or(0, |i| i + 1);
    let n = &head[start..];
    if n.is_empty() { None } else { n.parse::<f64>().ok() }
}

pub fn ofl_profile(j: &Value, file: &str) -> Result<(String, Value), String> {
    let strip = file.strip_suffix(".json").or_else(|| file.strip_suffix(".JSON")).unwrap_or(file);
    let name = j["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(strip).to_string();
    let manuf = j["manufacturerKey"].as_str().filter(|s| !s.is_empty()).or_else(|| j["manufacturer"].as_str().filter(|s| !s.is_empty()))
        .map(String::from).or_else(|| file.find(|c| c == '/' || c == '\\').map(|i| file[..i].to_string())).unwrap_or_else(|| "ofl".into());
    let id = format!("ofl.{}.{}", slug(&manuf), slug(j["shortName"].as_str().filter(|s| !s.is_empty()).unwrap_or(&name)));
    let empty = Map::new();
    let chans = j["availableChannels"].as_object().unwrap_or(&empty);
    let mut fine_of: std::collections::HashMap<String, String> = Default::default();
    for (k, c) in chans { for f in c["fineChannelAliases"].as_array().into_iter().flatten() { if let Some(f) = f.as_str() { fine_of.insert(f.to_string(), k.clone()); } } }
    let mut modes = Map::new();
    for (n, m) in j["modes"].as_array().into_iter().flatten().enumerate() {
        let mut slots: Vec<Value> = vec![];
        let mut at: std::collections::HashMap<String, usize> = Default::default();
        let chs = m["channels"].as_array().cloned().unwrap_or_default();
        for (k, key) in chs.iter().enumerate() {
            let ch = (k + 1) as i64;
            let Some(key) = key.as_str() else { slots.push(json!({ "param": format!("x_ch_{ch}"), "ch": ch, "fixed": 0 })); continue };
            if let Some(base) = fine_of.get(key) {
                if let Some(&si) = at.get(base) { if slots[si].get("fine").is_none() { slots[si]["bits"] = json!(16); slots[si]["fine"] = json!(ch); continue; } }
                slots.push(json!({ "param": format!("x_{}_{}", slug(key), ch), "ch": ch, "fixed": 0 }));
                continue;
            }
            let c = chans.get(key).cloned().unwrap_or(Value::Null);
            let cap = if c["capability"].is_object() { c["capability"].clone() } else { c["capabilities"][0].clone() };
            let p: Option<&str> = match cap["type"].as_str() {
                Some("Intensity") => Some("intensity"),
                Some("ColorIntensity") => ofl_color(cap["color"].as_str().unwrap_or("")),
                Some("ColorTemperature") => Some("cct"),
                Some("ShutterStrobe") if cap["shutterEffect"].as_str().unwrap_or("").to_lowercase().contains("strobe") => Some("strobe"),
                _ => None,
            };
            match p {
                Some(p) if !slots.iter().any(|s| s["param"] == p) => {
                    let mut s = json!({ "param": p, "ch": ch });
                    if p == "cct" {
                        let (a, b) = (kelvin(&cap["colorTemperatureStart"]).filter(|x| *x != 0.0), kelvin(&cap["colorTemperatureEnd"]).filter(|x| *x != 0.0));
                        s["min"] = match (a, b) { (Some(a), Some(b)) => num(a.min(b)), _ => json!(2700) };
                        s["max"] = match (a, b) { (Some(a), Some(b)) => num(a.max(b)), _ => json!(6500) };
                        if let (Some(a), Some(b)) = (a, b) { if a > b { s["invert"] = json!(true); } }
                    }
                    slots.push(s);
                    at.insert(key.to_string(), slots.len() - 1);
                }
                _ => {
                    let d = to_num(&c["defaultValue"]);
                    slots.push(json!({ "param": format!("x_{}_{}", slug(key), ch), "ch": ch, "fixed": if d.is_nan() { 0 } else { d.clamp(0.0, 255.0) as i64 } }));
                }
            }
        }
        if !slots.is_empty() {
            let key = slug(m["shortName"].as_str().filter(|s| !s.is_empty()).or_else(|| m["name"].as_str().filter(|s| !s.is_empty())).map(String::from).unwrap_or_else(|| format!("mode{}", n + 1)).as_str());
            modes.insert(key, json!({ "footprint": chs.len(), "slots": slots, "label": m["name"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| format!("Mode {}", n + 1)) }));
        }
    }
    if modes.is_empty() { return Err(format!("{name}: no modes")); }
    Ok((id, json!({ "name": format!("{} {}", j["manufacturer"].as_str().unwrap_or(""), name).trim(), "modes": modes })))
}

fn read_ofl(buf: &[u8], file: &str) -> Result<Imported, String> {
    let j: Value = serde_json::from_slice(buf).map_err(|e| e.to_string())?;
    let (id, profile) = ofl_profile(&j, file)?;
    let n = profile["modes"].as_object().map_or(0, |m| m.len());
    let report = vec![format!("Open Fixture Library {}: {} mode(s): {}", qlx_cli::util::js_str(&profile["name"]), n, modes_text(&profile))];
    let mut profiles = Map::new();
    profiles.insert(id, profile);
    Ok(Imported::new(json!({ "profiles": profiles }), report))
}

// ---------------------------------------------------------------- MVR scene
fn read_mvr(buf: &[u8], options: &Value, current: &Value) -> Result<Imported, String> {
    let z = unzip(buf)?;
    let e = z.entry("GeneralSceneDescription.xml").ok_or("no GeneralSceneDescription.xml in the MVR file")?;
    let scene = parse_xml(&utf8(&z.read(e)?));
    let sid = target_space(options, current);
    let mut show = json!({ "spaces": {}, "profiles": {}, "fixtures": {} });
    let mut report: Vec<String> = vec![];
    let mut by_file: std::collections::HashMap<String, Option<GdtfProfile>> = Default::default();
    let mut pos: Vec<(String, f64, f64)> = vec![];
    let mut space = current["spaces"][&sid].clone();
    if !space.is_object() { space = json!({ "name": options["spaceName"].as_str().filter(|s| !s.is_empty()).unwrap_or(&sid) }); }
    let mut unis = current["spaces"][&sid]["universes"].as_object().cloned().unwrap_or_default();
    let mut n = 0;
    for f in scene.find_all("Fixture") {
        n += 1;
        let spec = f.kid("GDTFSpec").map(|k| k.text.trim().to_string()).unwrap_or_default();
        if !spec.is_empty() && !by_file.contains_key(&spec) {
            let mut r = None;
            let g = z.entry(&spec).or_else(|| z.entry(&format!("{spec}.gdtf")));
            match g {
                Some(g) => match z.read(g).and_then(|b| { let inner = unzip(&b)?; match inner.entry("description.xml") { Some(d) => Ok(Some(gdtf_profile(&utf8(&inner.read(d)?))?)), None => Ok(None) } }) {
                    Ok(Some(p)) => { show["profiles"][&p.id] = p.profile.clone(); r = Some(p); }
                    Ok(None) => {}
                    Err(e) => report.push(format!("{spec}: {e}")),
                },
                None => report.push(format!("{spec}: not inside the MVR; its fixtures are patched as dimmers")),
            }
            by_file.insert(spec.clone(), r);
        }
        let prof: Option<&GdtfProfile> = if spec.is_empty() { None } else { by_file.get(&spec).and_then(|p| p.as_ref()) };
        let mode_name = f.kid("GDTFMode").map(|k| k.text.trim().to_string()).unwrap_or_default();
        let modes: Vec<String> = match prof { Some(p) => p.profile["modes"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default(), None => vec!["std".into()] };
        let mode = modes.iter().find(|m| **m == slug(&mode_name)).or_else(|| modes.first()).cloned().unwrap_or_default();
        let abs = f.kid("Addresses").map(|a| a.kids("Address")).unwrap_or_default().into_iter()
            .find(|a| (if a.attr("break").is_empty() { "0" } else { a.attr("break") }) == "0").map_or(f64::NAN, |a| js_number(&a.text));
        let fid = f.kid("FixtureID").map(|k| k.text.trim().to_string()).filter(|s| !s.is_empty()).or_else(|| f.kid("UnitNumber").map(|k| k.text.trim().to_string()).filter(|s| !s.is_empty())).unwrap_or_default();
        let ok_id = { let mut ch = fid.chars(); ch.next().map_or(false, |c| c.is_ascii_alphanumeric()) && ch.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-') };
        let fname = f.attr("name").to_string();
        let id = if ok_id && show["fixtures"].get(&fid).is_none() { fid } else { format!("{}_{}", slug(if fname.is_empty() { "fixture" } else { &fname }), n) };
        if !abs.is_finite() || abs < 1.0 { report.push(format!("{}: no DMX address; left out", if fname.is_empty() { &id } else { &fname })); continue; }
        let u = ((abs - 1.0) / 512.0).floor() as i64 + 1;
        let a = ((abs - 1.0) % 512.0) as i64 + 1;
        unis.entry(u.to_string()).or_insert_with(|| json!({ "priority": 150 }));
        if prof.is_none() && show["profiles"].get("dimmer").is_none() && current["profiles"].get("dimmer").map_or(true, |d| d.is_null()) {
            show["profiles"]["dimmer"] = json!({ "name": "Dimmer", "modes": { "std": { "footprint": 1, "slots": [{ "param": "intensity", "ch": 1 }] } } });
        }
        show["fixtures"][&id] = json!({ "label": if fname.is_empty() { id.clone() } else { fname }, "profile": prof.map_or("dimmer".to_string(), |p| p.id.clone()), "mode": mode, "space": sid, "universe": u, "address": a });
        let mt = f.kid("Matrix").map(|k| k.text.clone()).unwrap_or_default();
        if let Some(inner) = mt.trim_end().strip_suffix('}').and_then(|t| t.rfind('{').map(|i| &t[i + 1..])) {
            if !inner.contains('}') {
                let mut it = inner.split(',').map(js_number);
                let (x, y) = (it.next().unwrap_or(f64::NAN), it.next().unwrap_or(f64::NAN));
                if x.is_finite() && y.is_finite() { pos.push((id.clone(), x, y)); }
            }
        }
    }
    if !pos.is_empty() { place_on_plan(&pos, &mut show["fixtures"]); }
    space["universes"] = Value::Object(unis);
    show["spaces"][&sid] = space;
    let nf = show["fixtures"].as_object().map_or(0, |m| m.len());
    let np = show["profiles"].as_object().map_or(0, |m| m.len());
    report.insert(0, format!("MVR scene: {nf} fixtures into space {}, {np} fixture types{}", sid.to_uppercase(), if pos.is_empty() { String::new() } else { format!(", {} placed on the plan", pos.len()) }));
    let mut o = Imported::new(show, report);
    o.spaces = vec![sid.clone()];
    o.options = json!({ "space": sid });
    Ok(o)
}

// ---------------------------------------------------------------- merge and review
fn space_of(sect: &str, id: &str, o: &Value) -> Option<String> {
    match sect {
        "fixtures" | "looks" | "overlays" | "fx" => o["space"].as_str().map(String::from),
        "groups" | "presets" => Some(id.split('.').next().unwrap_or("").to_string()),
        _ => None,
    }
}

pub struct MergeOpts { pub mode: String, pub sections: Vec<String>, pub spaces: Vec<String>, pub show_name: String, pub space_name: String, pub conflict: String }
impl Default for MergeOpts {
    fn default() -> Self { MergeOpts { mode: "merge".into(), sections: SECTIONS.iter().map(|s| s.to_string()).collect(), spaces: vec![], show_name: String::new(), space_name: String::new(), conflict: "theirs".into() } }
}

/// mode: replace (the whole show is the import's), merge (add and update the sections picked), sync (merge, then
/// remove from the imported spaces whatever the import doesn't have), new (a new show made of the import alone).
pub fn merge_show(cur: &Value, imp: &Imported, o: &MergeOpts) -> Value {
    if o.mode == "replace" { return imp.show.clone(); }
    let named = |mut next: Value| -> Value {
        if !o.space_name.is_empty() && o.spaces.len() == 1 && next["spaces"].get(&o.spaces[0]).map_or(false, |s| s.is_object()) && (o.mode == "new" || cur["spaces"].get(&o.spaces[0]).map_or(true, |v| v.is_null())) {
            next["spaces"][&o.spaces[0]]["name"] = json!(o.space_name);
        }
        next
    };
    if o.mode == "new" {
        let title = if !o.show_name.is_empty() { o.show_name.clone() } else if !imp.title.is_empty() { imp.title.clone() } else { imp.show["name"].as_str().filter(|s| !s.is_empty()).unwrap_or("New show").to_string() };
        let output = if imp.show["output"].is_object() { imp.show["output"].clone() } else if cur["output"].is_object() { cur["output"].clone() } else { json!({ "rateHz": 40, "sourceName": "QLX", "priority": 150 }) };
        let mut empty = json!({ "qlx": 1, "name": title, "output": output, "spaces": {}, "profiles": {}, "fixtures": {}, "groups": {}, "presets": {}, "looks": {}, "overlays": {}, "effects": {}, "triggers": { "gpi": {}, "rosstalk": {}, "closures": {} } });
        if imp.show["profiles"].get("dimmer").map_or(true, |d| !truthy(d)) && cur["profiles"].get("dimmer").map_or(false, truthy) { empty["profiles"]["dimmer"] = cur["profiles"]["dimmer"].clone(); }
        let m = MergeOpts { mode: "merge".into(), spaces: o.spaces.clone(), ..Default::default() };
        return named(merge_show(&empty, imp, &m));
    }
    let mut next = cur.clone();
    let src = &imp.show;
    let mine = o.conflict == "mine";
    for sect in &o.sections {
        let sect = sect.as_str();
        let Some(add) = src[sect].as_object() else { continue };
        if !next[sect].is_object() { next[sect] = json!({}); }
        if sect == "spaces" {
            for (id, s) in add {
                if mine && next["spaces"].get(id).map_or(false, truthy) { continue; }
                let mut merged = next["spaces"].get(id).cloned().filter(|v| v.is_object()).unwrap_or(json!({}));
                for (k, v) in s.as_object().into_iter().flatten() { merged[k] = v.clone(); }
                let mut un = next["spaces"][id]["universes"].as_object().cloned().unwrap_or_default();
                for (k, v) in s["universes"].as_object().into_iter().flatten() { un.insert(k.clone(), v.clone()); }
                merged["universes"] = Value::Object(un);
                next["spaces"][id] = merged;
            }
        } else if sect == "triggers" {
            for (kind, t) in add {
                let mut base = next["triggers"].get(kind).and_then(|v| v.as_object()).cloned().unwrap_or_default();
                for (n, v) in t.as_object().into_iter().flatten() {
                    if !(mine && cur["triggers"][kind].get(n).is_some()) { base.insert(n.clone(), v.clone()); }
                }
                next["triggers"][kind] = Value::Object(base);
            }
        } else {
            for (id, v) in add {
                let previous = &cur[sect][id];
                if mine && cur[sect].get(id).is_some() { continue; }
                let mut imported = v.clone();
                if LIBRARY_SECTIONS.contains(&sect) && imported.is_object() && imported["number"].is_null() && !previous["number"].is_null() && previous["space"] == imported["space"] {
                    imported["number"] = previous["number"].clone();
                }
                next[sect][id] = imported;
            }
            if o.mode == "sync" && !o.spaces.is_empty() {
                let drop: Vec<String> = cur[sect].as_object().into_iter().flatten().filter(|(id, v)| !add.contains_key(*id) && space_of(sect, id, v).map_or(false, |s| o.spaces.contains(&s))).map(|(id, _)| id.clone()).collect();
                for id in drop { next[sect].as_object_mut().unwrap().shift_remove(&id); }
            }
        }
    }
    js_normalize(named(next))
}

fn truthy(v: &Value) -> bool { crate::util::truthy(v) }

fn flat(sect: &str, o: &Value) -> Vec<(String, Value)> {
    let Some(m) = o.as_object() else { return vec![] };
    if sect == "triggers" {
        m.iter().flat_map(|(k, t)| t.as_object().into_iter().flatten().map(move |(n, v)| (format!("{k} {n}"), v.clone()))).collect()
    } else { m.iter().map(|(k, v)| (k.clone(), v.clone())).collect() }
}

/// What applying would do: per section, new / changed / removed (ids, first 200 of each) and how many stay the same,
/// then the show checker's verdict on the result.
pub fn review(cur: &Value, next: &Value) -> Value {
    let mut sections = Map::new();
    for sect in SECTIONS {
        let a: std::collections::HashMap<String, Value> = flat(sect, &cur[sect]).into_iter().collect();
        let b = flat(sect, &next[sect]);
        let bset: std::collections::HashSet<&String> = b.iter().map(|(k, _)| k).collect();
        let (mut added, mut changed, mut removed, mut same) = (vec![], vec![], vec![], 0usize);
        for (id, v) in &b {
            if id.starts_with('_') { continue; }
            match a.get(id) { None => added.push(id.clone()), Some(old) => if old.to_string() != v.to_string() { changed.push(id.clone()) } else { same += 1 } }
        }
        for (id, _) in flat(sect, &cur[sect]) { if !id.starts_with('_') && !bset.contains(&id) { removed.push(id); } }
        if !added.is_empty() || !changed.is_empty() || !removed.is_empty() || same > 0 {
            let cut = |v: &Vec<String>| json!(v.iter().take(200).collect::<Vec<_>>());
            sections.insert(sect.to_string(), json!({ "added": cut(&added), "changed": cut(&changed), "removed": cut(&removed), "counts": { "added": added.len(), "changed": changed.len(), "removed": removed.len(), "same": same } }));
        }
    }
    let moved: Vec<String> = next["fixtures"].as_object().into_iter().flatten()
        .filter(|(id, f)| cur["fixtures"].get(*id).map_or(false, |c| !c.is_null() && c["space"] != f["space"]))
        .map(|(id, f)| format!("{id} ({} \u{2192} {})", qlx_cli::util::js_str(&cur["fixtures"][id]["space"]).to_uppercase(), qlx_cli::util::js_str(&f["space"]).to_uppercase())).collect();
    let r = super::show::load_show(next.clone());
    json!({ "sections": sections, "moved": moved.iter().take(200).collect::<Vec<_>>(), "movedCount": moved.len(),
        "errors": r.errors.iter().take(30).collect::<Vec<_>>(), "errorCount": r.errors.len(), "warnings": r.warnings.iter().take(30).collect::<Vec<_>>(), "warningCount": r.warnings.len() })
}
