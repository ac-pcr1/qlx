//! Page jump: TAB n, PAGE name, a bare page name (port of `src/look/cli/pages.js`; the table is data).
use crate::aliases::data;
use serde_json::{json, Value};

fn mode_word(m: &Value) -> Option<String> {
    match m.as_str() { Some("run") => Some("RUN".into()), Some("edit") => Some("EDIT".into()), Some("setup") => Some("SETTINGS".into()), _ => None }
}
fn aliases_of(id: &str) -> Vec<&'static str> {
    match id { "pair" => vec!["PAIR"], "locations" => vec!["LOCATIONS"], "library" => vec!["LIBRARY", "PLAYBACK"], "bus" => vec!["BUS", "EFFECTS"], "settings" => vec!["SETTINGS", "PREFS"], "show" => vec!["FILE"], "config" => vec!["SPACES"], "kiosks" => vec!["DEVICES"], "machine" => vec!["MACHINE", "SERVER"], _ => vec![] }
}
const NOT_BARE: [&str; 3] = ["TALENT", "FX", "LABS"];
pub fn is_page_verb(w: &str) -> bool { w == "TAB" || w == "PAGE" }

fn page_text(p: &Value) -> String {
    [mode_word(&p["mode"]), p["scope"].as_str().map(String::from), p["label"].as_str().map(String::from)].into_iter().flatten().collect::<Vec<_>>().join(" ")
}
fn to_go(p: &Value) -> Value { json!({ "id": p["id"], "mode": p["mode"], "scope": p["scope"], "num": p["num"], "text": page_text(p) }) }
fn group_go(g: &Value) -> Value { json!({ "id": null, "mode": g["mode"], "scope": g["scope"], "num": g["num"], "text": g["name"] }) }

fn matches(w: &[String], levels: &[Option<String>], starts: &dyn Fn(&str, &str) -> bool) -> bool {
    let mut li = 0;
    for (i, word) in w.iter().enumerate() {
        while li < levels.len() && levels[li].as_deref().map_or(true, |l| !starts(word, l)) { li += 1; }
        if li >= levels.len() { return false; }
        if i == w.len() - 1 && li != levels.len() - 1 { return false; }
        li += 1;
    }
    true
}

/// Trailing DIAGNOSTICS tab words: (tab id, words used).
fn diag_tab(w: &[String]) -> Option<(&'static str, usize)> {
    let last = w.last()?.as_str();
    let two = w.len() >= 2 && w[w.len() - 2] == "TRIGGER" && last == "LOG";
    if two { return Some(("log", 2)); }
    match last { "SACN" => Some(("sacn", 1)), "LOG" | "TRIGGER" => Some(("log", 1)), "OVERVIEW" => Some(("overview", 1)), _ => None }
}

pub enum Hit { Go(Value), Back, Fail(String) }

/// `resolvePage`: None when the words are not a page.
pub fn resolve_page(words: &[String], ui: Option<&str>, exact_only: bool) -> Option<Hit> {
    let w: Vec<String> = words.iter().map(|x| x.to_uppercase()).collect();
    // DIAGNOSTICS tabs: PAGE SACN, PAGE LOG, DIAGNOSTICS SACN, PAGE DIAGNOSTICS TRIGGER LOG.
    if let Some((tab, n)) = diag_tab(&w) {
        let head = &w[..w.len() - n];
        let on_diag = if head.is_empty() { !exact_only || tab == "sacn" } else { matches!(resolve_page(head, ui, exact_only), Some(Hit::Go(ref g)) if g["id"] == "diagnostics") };
        if on_diag {
            let label = match tab { "sacn" => "sACN", "log" => "TRIGGER LOG", _ => "OVERVIEW" };
            return Some(Hit::Go(json!({ "id": "diagnostics", "mode": null, "scope": null, "num": null, "tab": tab, "text": format!("DIAGNOSTICS {}", label.to_uppercase()) })));
        }
    }
    if exact_only && w.len() == 1 && NOT_BARE.contains(&w[0].as_str()) { return None; }
    if w.is_empty() || (w.len() == 1 && w[0] == "BACK") { return if exact_only { None } else { Some(Hit::Back) }; }
    let pages = data()["pages"].as_array().unwrap();
    let groups = data()["groups"].as_array().unwrap();
    if w.len() == 1 && crate::util::is_int(&w[0]) {
        if exact_only { return None; }
        let n: i64 = w[0].parse().unwrap_or(-1);
        if let Some(p) = pages.iter().find(|p| p["num"].as_i64() == Some(n)) { return Some(Hit::Go(to_go(p))); }
        if let Some(g) = groups.iter().find(|g| g["num"].as_i64() == Some(n)) { return Some(Hit::Go(group_go(g))); }
        return Some(Hit::Fail(format!("NO PAGE {n}")));
    }
    let starts = move |word: &str, name: &str| if exact_only { name == word } else { name.starts_with(word) };
    struct Cand { go: Value, exact: bool }
    let mut cands: Vec<Cand> = vec![];
    for p in pages {
        let id = p["id"].as_str().unwrap_or("");
        let mut names = vec![p["label"].as_str().unwrap_or("").to_string()];
        names.extend(aliases_of(id).into_iter().map(String::from));
        let hit = names.iter().find(|name| matches(&w, &[mode_word(&p["mode"]), p["scope"].as_str().map(String::from), Some((*name).clone())], &starts));
        if let Some(h) = hit { cands.push(Cand { go: to_go(p), exact: w.last() == Some(h) }); }
    }
    let mut group_hits: Vec<Value> = vec![];
    for g in groups {
        let levels = [mode_word(&g["mode"]), g["scope"].as_str().map(String::from)];
        if g["scope"].is_null() { if w.len() == 1 && starts(&w[0], g["name"].as_str().unwrap_or("")) { group_hits.push(group_go(g)); } }
        else if matches(&w, &levels, &starts) { group_hits.push(group_go(g)); }
    }
    if w.len() == 1 && w[0] == "SETTINGS" { return Some(Hit::Go(json!({ "id": null, "mode": "setup", "scope": null, "num": null, "text": "SETTINGS" }))); }
    if cands.is_empty() && group_hits.is_empty() { return if exact_only { None } else { Some(Hit::Fail(format!("NO PAGE {}", w.join(" ")))) }; }
    let mut pick: Vec<&Cand> = cands.iter().collect();
    let exact: Vec<&Cand> = pick.iter().copied().filter(|c| c.exact).collect();
    if !exact.is_empty() { pick = exact; }
    else if group_hits.len() == 1 && group_hits[0]["text"].as_str() == w.last().map(|s| s.as_str()) { return Some(Hit::Go(group_hits[0].clone())); }
    if pick.len() > 1 {
        if let Some(ui) = ui {
            let here: Vec<&Cand> = pick.iter().copied().filter(|c| c.go["mode"].as_str() == Some(ui)).collect();
            if here.len() == 1 { pick = here; }
        }
    }
    if pick.len() == 1 { return Some(Hit::Go(pick[0].go.clone())); }
    if pick.is_empty() { return Some(if group_hits.len() == 1 { Hit::Go(group_hits[0].clone()) } else { Hit::Fail(format!("NO PAGE {}", w.join(" "))) }); }
    let list = pick.iter().map(|c| format!("{} {}", c.go["num"].as_i64().map(|n| n.to_string()).unwrap_or_else(|| c.go["id"].as_str().unwrap_or("").to_uppercase()), c.go["text"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(" / ");
    Some(Hit::Fail(format!("WHICH ONE: {list}")))
}

/// `pageChoices`: every page a half-typed TAB / PAGE line could still mean, for the bar's chips
/// (`[{ line: "TAB 26", num, text }]`, the current mode's pages first).
pub fn page_choices(words: &[String], ui: Option<&str>) -> Vec<Value> {
    let w: Vec<String> = words.iter().map(|x| x.to_uppercase()).collect();
    let pages = data()["pages"].as_array().unwrap();
    let groups = data()["groups"].as_array().unwrap();
    // (num, text, sort key)
    let mut items: Vec<(i64, String, i64)> = vec![];
    let mut add = |num: Option<i64>, text: String, key: i64| {
        if let Some(n) = num { if !items.iter().any(|i| i.0 == n) { items.push((n, text, key)); } }
    };
    let out = |items: Vec<(i64, String, i64)>| items.into_iter().map(|(n, t, _)| json!({ "line": format!("TAB {n}"), "num": n, "text": t })).collect::<Vec<_>>();
    if w.is_empty() {
        for g in groups { add(g["num"].as_i64(), g["name"].as_str().unwrap_or("").to_string(), 0); }
        return out(items);
    }
    if w.len() == 1 && crate::util::is_int(&w[0]) {
        for g in groups { if g["num"].as_i64().map_or(false, |n| n.to_string().starts_with(&w[0])) { add(g["num"].as_i64(), g["name"].as_str().unwrap_or("").to_string(), 0); } }
        for p in pages { if p["num"].as_i64().map_or(false, |n| n.to_string().starts_with(&w[0])) { add(p["num"].as_i64(), page_text(p), 0); } }
        return out(items);
    }
    let starts = |word: &str, name: &str| name.starts_with(word);
    for p in pages {
        let id = p["id"].as_str().unwrap_or("");
        let mut names = vec![p["label"].as_str().unwrap_or("").to_string()];
        names.extend(aliases_of(id).into_iter().map(String::from));
        let hit = names.iter().find(|name| matches(&w, &[mode_word(&p["mode"]), p["scope"].as_str().map(String::from), Some((*name).clone())], &starts));
        if hit.is_some() { add(p["num"].as_i64(), page_text(p), if p["mode"].as_str() == ui && ui.is_some() { 0 } else { 1 }); }
    }
    for g in groups {
        let name = g["name"].as_str().unwrap_or("");
        if let Some(scope) = g["scope"].as_str() {
            if matches(&w, &[mode_word(&g["mode"]), Some(scope.to_string())], &starts) { add(g["num"].as_i64(), name.to_string(), 1); }
        } else if w.len() == 1 && name.starts_with(&w[0]) { add(g["num"].as_i64(), name.to_string(), 1); }
    }
    items.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(&b.0)));
    out(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn go(w: &[&str], exact: bool) -> Option<Value> {
        match resolve_page(&w.iter().map(|x| x.to_string()).collect::<Vec<_>>(), None, exact) { Some(Hit::Go(g)) => Some(g), _ => None }
    }
    #[test]
    fn edit_looks_keeps_its_old_names() {
        for w in [vec!["22"], vec!["LOOKS"], vec!["EDIT", "LOOKS"], vec!["EDIT", "PLAYBACK"], vec!["LIBRARY"]] {
            assert_eq!(go(&w, false).unwrap_or_else(|| panic!("{w:?}"))["id"], "library", "{w:?}");
        }
        for (ui, id) in [("edit", "library"), ("run", "playback")] {
            let w = vec!["PLAYBACK".to_string()];
            assert!(matches!(resolve_page(&w, Some(ui), true), Some(Hit::Go(ref g)) if g["id"] == id), "{ui}");
        }
    }

    #[test]
    fn diagnostics_tabs() {
        for (w, tab) in [(vec!["SACN"], "sacn"), (vec!["LOG"], "log"), (vec!["TRIGGER", "LOG"], "log"), (vec!["DIAGNOSTICS", "SACN"], "sacn"), (vec!["DIAG", "SACN"], "sacn"), (vec!["DIAGNOSTICS", "TRIGGER", "LOG"], "log"), (vec!["DIAGNOSTICS", "OVERVIEW"], "overview")] {
            let g = go(&w, false).unwrap_or_else(|| panic!("{w:?}"));
            assert_eq!((g["id"].as_str(), g["tab"].as_str()), (Some("diagnostics"), Some(tab)), "{w:?}");
        }
        assert_eq!(go(&["DIAGNOSTICS", "SACN"], true).unwrap()["tab"], "sacn");
        assert_eq!(go(&["SACN"], true).unwrap()["tab"], "sacn");
        assert!(go(&["LOG"], true).is_none());
        assert_eq!(go(&["DIAGNOSTICS"], true).unwrap()["id"], "diagnostics");
        assert!(go(&["RUN", "SACN"], false).is_none());
    }
}
