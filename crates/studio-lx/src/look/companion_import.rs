//! Companion import: read a `.companionconfig` (page or full export) and rebuild the deck layout from it.
//! Keys match by the press URL (`/api/deck/press?...&do=look&id=...`) and by page-jump actions; anything else is
//! listed as skipped. Pure: returns a plan and the resulting deck, the caller saves it (config op, same checks).

use super::deck::{key_from_query, key_label, model};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

const OFF_BG: u64 = 0x1b2026;

/// Grid of a Companion page -> model id (what the export writes in `gridSize`).
fn model_of(g: &Value) -> Option<&'static str> {
    let (c, r) = (g["maxColumn"].as_i64()? - g["minColumn"].as_i64().unwrap_or(0) + 1, g["maxRow"].as_i64()? - g["minRow"].as_i64().unwrap_or(0) + 1);
    Some(match (c, r) { (18, _) => "studio", (8, 4) => "xl", (5, 3) => "mk2", (4, 4) => "plus", (4, 2) => "neo", (3, 2) => "mini", _ => return None })
}

fn unq(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' { if let Some(x) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) { o.push(x); i += 3; continue; } }
        o.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

fn query_of(url: &str) -> Option<HashMap<String, String>> {
    let q = url.split("/api/deck/press?").nth(1)?;
    Some(q.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), unq(v))).collect())
}

fn actions_down(c: &Value) -> Vec<&Value> {
    let mut v = vec![];
    if let Some(steps) = c["steps"].as_object() {
        for st in steps.values() {
            if let Some(sets) = st["action_sets"].as_object() {
                // "down", and the press-and-hold sets (named by their ms) that a hold-guarded key fires from.
                for (n, a) in sets { if n == "down" || n.parse::<u32>().is_ok() { if let Some(a) = a.as_array() { v.extend(a.iter()); } } }
            }
        }
    }
    v
}
/// ms of the press-and-hold set that carries the key's press, 0 when it fires on press.
fn hold_of(c: &Value) -> u32 {
    c["steps"].as_object().into_iter().flat_map(|s| s.values()).filter_map(|st| st["action_sets"].as_object()).flat_map(|o| o.iter())
        .filter(|(n, a)| n.parse::<u32>().is_ok() && a.as_array().map_or(false, |a| !a.is_empty())).filter_map(|(n, _)| n.parse::<u32>().ok()).next().unwrap_or(0)
}
fn opt<'a>(a: &'a Value, k: &str) -> &'a Value { &a["options"][k]["value"] }

/// New page index for a page-jump action on companion page `here` (1-based): relative expression or literal page.
fn jump(a: &Value, here: i64) -> Option<i64> {
    let p = &a["options"]["page"];
    let t = p["value"].as_str().map(String::from).or_else(|| p["value"].as_i64().map(|n| n.to_string()))?;
    if p["isExpression"] == true {
        let t: String = t.split_whitespace().collect::<Vec<_>>().join("");
        let r = t.strip_prefix("$(this:page)")?;
        let n: i64 = r.get(1..)?.parse().ok()?;
        return match r.as_bytes().first()? { b'+' => Some(here + n), b'-' => Some(here - n), _ => None };
    }
    let n: i64 = t.trim().parse().ok()?;
    Some(if n == 0 { here } else { n })
}

struct Rep { row: usize, col: usize, text: String, status: &'static str, what: String }

/// `file`: the parsed `.companionconfig`. `deck`: (id, existing deck) to import into, `name`/`model` for a new one.
/// `append`: add the pages after the deck's own. Returns { ok, ... plan ..., deck }.
pub fn plan(doc: &Value, file: &Value, target: Option<&Value>, name: &str, append: bool) -> Value {
    let bad = |m: &str| json!({ "ok": false, "message": m });
    let ty = file["type"].as_str().unwrap_or("");
    let mut pages: Vec<(i64, Value)> = vec![];
    match ty {
        "page" => pages.push((file["oldPageNumber"].as_i64().unwrap_or(1), file["page"].clone())),
        "full" => {
            let Some(o) = file["pages"].as_object() else { return bad("NO PAGES IN FILE") };
            for (k, v) in o { if let Ok(n) = k.parse::<i64>() { pages.push((n, v.clone())); } }
            pages.sort_by_key(|p| p.0);
        }
        "" => return bad("NOT A COMPANION EXPORT"),
        t => return bad(&format!("FILE TYPE {} HAS NO PAGES (PAGE OR FULL EXPORT)", t.to_uppercase().chars().take(20).collect::<String>())),
    }
    if pages.is_empty() || pages.iter().all(|p| !p.1.is_object()) { return bad("NO PAGES IN FILE"); }
    let detected = pages.iter().find_map(|p| model_of(&p.1["gridSize"]));
    let tmodel = target.and_then(|d| d["model"].as_str()).filter(|m| model(m).is_some());
    let Some(mid) = tmodel.or(detected) else { return bad("UNKNOWN KEY GRID: PICK A DECK WITH A MODEL") };
    let (_, cols, rows, dials) = model(mid).unwrap();
    let first = pages[0].0;
    let base = if append { target.and_then(|d| d["pages"].as_array()).map_or(0, |a| a.len() as i64) } else { 0 };
    let mut out_pages: Vec<Value> = vec![];
    let mut report: Vec<Value> = vec![];
    let (mut ok, mut by_pos, mut skipped) = (0usize, 0usize, 0usize);
    let mut notes: Vec<String> = vec![];
    if let (Some(d), Some(t)) = (detected, tmodel) { if d != t { notes.push(format!("FILE GRID IS {}, DECK IS {}: KEYS OFF THE DECK GRID ARE SKIPPED", d.to_uppercase(), t.to_uppercase())); } }
    let gap = pages.windows(2).any(|w| w[1].0 != w[0].0 + 1);
    if gap { notes.push("FILE PAGES ARE NOT CONSECUTIVE: PAGE JUMPS BETWEEN THEM MAY MISS".into()); }
    for (pi, (cn, pg)) in pages.iter().enumerate() {
        let mut keys = Map::new();
        let mut reps: Vec<Rep> = vec![];
        let controls = pg["controls"].as_object().cloned().unwrap_or_default();
        for (rs, rv) in &controls {
            let Some(rv) = rv.as_object() else { continue };
            for (cs, c) in rv {
                let (Ok(r), Ok(cc)) = (rs.parse::<usize>(), cs.parse::<usize>()) else { continue };
                let text = c["style"]["text"].as_str().unwrap_or("").to_string();
                let texp = c["style"]["textExpression"] == true;
                let show = |t: &str| t.replace("\\n", " ").to_uppercase();
                let col = if mid == "studio" { if cc == 0 || cc == 17 { continue } else { cc - 1 } } else { cc };
                if c["type"] != "button" { reps.push(Rep { row: r, col: cc, text: show(&text), status: "skip", what: "NOT A BUTTON".into() }); continue; }
                if r >= rows || col >= cols {
                    if r < rows + (dials > 0) as usize { continue; } // the dial row of a Stream Deck +
                    reps.push(Rep { row: r, col: cc, text: show(&text), status: "skip", what: "OFF DECK GRID".into() }); continue;
                }
                let idx = r * cols + col;
                let acts = actions_down(c);
                let label = |key: &mut Value| {
                    let t = if texp { String::new() } else { text.clone() };
                    let auto_page = key["do"] == "page" && t.to_uppercase().strip_prefix("PAGE ").map_or(false, |n| n.parse::<u32>().is_ok());
                    if !t.is_empty() && !auto_page && t.to_uppercase() != key_label(doc, key).to_uppercase() { key["label"] = json!(t); }
                    if let Some(bg) = c["style"]["bgcolor"].as_u64().filter(|b| *b != OFF_BG && *b <= 0xffffff) { key["color"] = json!(format!("#{bg:06x}")); }
                };
                let mut key: Option<Value> = None;
                let mut status = "skip";
                let what: String;
                if texp && text.contains("attn_text") {
                    key = Some(json!({ "do": "alert" })); status = "ok"; what = "ALERT".into();
                } else if texp && text.contains("pair_text") {
                    key = Some(json!({ "do": "pair" })); status = "ok"; what = "PAIR".into();
                } else if let Some(a) = acts.iter().find(|a| a["definitionId"] == "set_page") {
                    match jump(a, *cn) {
                        Some(n) if n - first >= 0 && n - first < pages.len() as i64 => { key = Some(json!({ "do": "page", "page": base + n - first })); status = "ok"; what = format!("PAGE {}", base + n - first + 1); }
                        Some(n) => what = format!("PAGE JUMP TO {n}: NOT IN FILE"),
                        None => what = "PAGE JUMP: CAN'T READ".into(),
                    }
                } else if let Some(q) = acts.iter().find_map(|a| opt(a, "url").as_str().and_then(query_of)) {
                    match key_from_query(doc, &q) {
                        Ok(Some(k)) => { what = format!("{} {}", k["do"].as_str().unwrap_or("").to_uppercase(), k["id"].as_str().or(k["space"].as_str()).unwrap_or("").to_uppercase()); key = Some(k); status = "ok"; }
                        Ok(None) => {
                            // Older export or a key type the URL doesn't carry: the same deck, page and key in this show.
                            let (d, p, k) = (q.get("deck").cloned().unwrap_or_default(), q.get("page").and_then(|v| v.parse::<usize>().ok()), q.get("key").cloned().unwrap_or_default());
                            let found = p.and_then(|p| doc["decks"][&d]["pages"][p]["keys"].get(&k)).filter(|x| x.is_object()).cloned();
                            match found {
                                Some(k0) => { what = format!("{} (SAME KEY IN DECK {})", k0["do"].as_str().unwrap_or("").to_uppercase(), d.to_uppercase()); key = Some(k0); status = "ref"; }
                                None => what = "NO ACTION IN URL, NO MATCHING KEY IN THIS SHOW".into(),
                            }
                        }
                        Err(m) => what = m,
                    }
                } else {
                    let d = acts.first().and_then(|a| a["definitionId"].as_str()).unwrap_or("");
                    what = if d.is_empty() { "NO ACTION".into() } else { format!("NOT QLX: {}", d.to_uppercase().chars().take(30).collect::<String>()) };
                }
                if let Some(mut k) = key {
                    label(&mut k);
                    // Only what differs from the action's default is kept on the key.
                    let h = hold_of(c);
                    if h != super::deck::hold_default(k["do"].as_str().unwrap_or("")) && k["do"] != "page" { k["hold"] = json!(h); }
                    keys.insert(idx.to_string(), k);
                    if status == "ok" { ok += 1 } else { by_pos += 1 }
                } else { skipped += 1; }
                reps.push(Rep { row: r, col: cc, text: show(&text), status, what });
            }
        }
        reps.sort_by_key(|r| (r.row, r.col));
        let nm = pg["name"].as_str().filter(|x| !x.is_empty()).map(String::from).unwrap_or_else(|| format!("PAGE {}", pi as i64 + base + 1));
        report.push(json!({ "page": cn, "name": nm, "keys": reps.iter().map(|r| json!({ "row": r.row + 1, "col": r.col + 1 - (mid == "studio") as usize, "text": r.text, "status": r.status, "what": r.what })).collect::<Vec<_>>() }));
        out_pages.push(json!({ "name": nm, "keys": Value::Object(keys) }));
    }
    let id_name = if !name.is_empty() { name.to_string() } else { target.and_then(|d| d["name"].as_str()).unwrap_or("IMPORT").to_string() };
    let mut pages_all: Vec<Value> = if append { target.and_then(|d| d["pages"].as_array()).cloned().unwrap_or_default() } else { vec![] };
    pages_all.extend(out_pages);
    let deck = json!({ "name": id_name, "model": mid, "pages": pages_all,
        "dials": target.and_then(|d| d["dials"].as_array()).cloned().unwrap_or_else(|| vec![Value::Null; dials]) });
    notes.push("NOT IN FILE: DIAL SPACES (KEPT), LINE KEYS, KEY TEXT SIZE AND STYLE, LIT FEEDBACK (REBUILT ON EXPORT)".into());
    let pages_n = report.len();
    json!({ "ok": true, "kind": ty, "model": mid, "detected": detected, "pages": report, "deck": deck, "notes": notes,
        "totals": { "pages": pages_n, "matched": ok, "byPosition": by_pos, "skipped": skipped } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::companion_export as ce;

    fn show() -> Value {
        json!({ "spaces": { "main": { "name": "Main" } },
            "looks": { "main.am": { "name": "AM", "space": "main" }, "main.pm": { "name": "PM", "space": "main" } },
            "overlays": { "main.ov": { "name": "OV", "space": "main" } }, "fx": {},
            "decks": { "d": { "name": "D", "model": "mk2", "dials": [], "pages": [
                { "name": "ONE", "keys": { "0": { "do": "look", "id": "main.am" }, "1": { "do": "look", "id": "main.pm", "label": "EVENING", "color": "#336699" }, "2": { "do": "onair", "space": "main" }, "4": { "do": "page", "page": 1 }, "5": { "do": "overlay", "id": "main.ov" } } },
                { "name": "TWO", "keys": { "0": { "do": "release", "space": "main" }, "4": { "do": "page", "page": 0 } } } ] } } })
    }
    fn export(doc: &Value) -> Value {
        let o = ce::Opts { base: "http://x:1".into(), key: false, build: "t".into(), pair: None, start: 3 };
        ce::deck_export(doc, "d", &super::super::deck::deck_of(doc, "d").unwrap(), &o).unwrap()
    }

    #[test]
    fn export_round_trips() {
        let doc = show();
        let p = plan(&doc, &export(&doc), None, "COPY", false);
        assert_eq!(p["ok"], true, "{p}");
        assert_eq!(p["model"], "mk2");
        assert_eq!(p["totals"]["skipped"], 0, "{p}");
        let want = super::super::deck::deck_of(&doc, "d").unwrap();
        assert_eq!(p["deck"]["pages"], want["pages"], "{p}");
    }
    #[test]
    fn append_shifts_page_jumps_and_foreign_keys_skip() {
        let doc = show();
        let mut f = export(&doc);
        f["pages"]["3"]["controls"]["2"]["2"] = json!({ "type": "button", "style": { "text": "X", "bgcolor": 0 }, "steps": { "0": { "action_sets": { "down": [{ "definitionId": "play", "options": {} }] } } } });
        f["pages"]["4"]["controls"]["0"]["0"]["steps"]["0"]["action_sets"]["down"][0]["options"]["url"]["value"] = json!("/api/deck/press?deck=d&page=1&key=0&do=look&id=gone");
        let target = super::super::deck::deck_of(&doc, "d").unwrap();
        let p = plan(&doc, &f, Some(&target), "", true);
        assert_eq!(p["deck"]["pages"].as_array().unwrap().len(), 4);
        assert_eq!(p["deck"]["pages"][2]["keys"]["4"], json!({ "do": "page", "page": 3 }));
        assert_eq!(p["totals"]["skipped"], 2, "{p}");
    }
    #[test]
    fn rejects_other_files() {
        assert_eq!(plan(&show(), &json!({ "type": "trigger_list" }), None, "", false)["ok"], false);
        assert_eq!(plan(&show(), &json!({}), None, "", false)["ok"], false);
    }
}
