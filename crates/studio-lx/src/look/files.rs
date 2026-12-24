//! The show on disk: autosave to the show file, SAVE / SAVE AS into the shows folder, and the history of copies
//! (port of the save and history parts of `src/look/server.js`). Same file names and formats as Node, so a data
//! folder works with either server.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Map, Value};
use sha1_smol::Sha1;

use crate::util::{iso, now_ms};

const BURST_MS: f64 = 5000.0;
const KEEP: usize = 100;

pub fn write_json_atomic(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    // A name of its own, so two writes of one file at a time never mix.
    static N: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    fs::write(&tmp, text + "\n").and_then(|_| fs::rename(&tmp, path)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// `My Show.qlx.json` → `my-show`.
pub fn lib_slug(n: &str) -> String {
    let lower = n.trim().to_lowercase();
    let lower = lower.strip_suffix(".qlx.json").unwrap_or(&lower);
    let mut out = String::new();
    let mut dash = false;
    for c in lower.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').chars().take(64).collect()
}

/// `2026-12-15T09-29-47-081Z` → epoch ms.
pub(super) fn stamp_ms(f: &str) -> f64 {
    let s = f.split("__").next().unwrap_or("");
    let p: Vec<&str> = s.split(|c| c == 'T' || c == '-' || c == 'Z').filter(|x| !x.is_empty()).collect();
    if p.len() < 7 {
        return 0.0;
    }
    let n: Vec<i64> = p.iter().take(7).map(|x| x.parse().unwrap_or(0)).collect();
    let (y, m, d) = (n[0], n[1], n[2]);
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    ((days * 86400 + n[3] * 3600 + n[4] * 60 + n[5]) * 1000 + n[6]) as f64
}

fn why_of(f: &str) -> String {
    let b = f.trim_end_matches(".qlx.json").trim_end_matches(".named");
    b.split("__").nth(1).unwrap_or("").to_string()
}

pub(super) fn doc_hash(doc: &Value) -> String {
    Sha1::from(doc.to_string().as_bytes()).digest().to_string()
}

fn same_show(a: &Value, b: &Value) -> bool {
    a.as_str().unwrap_or("").trim().to_lowercase() == b.as_str().unwrap_or("").trim().to_lowercase()
}

struct Rev {
    rev: u64,
    saved: u64,
    name: Option<String>,
    saved_at: Option<String>,
    /// Last SAVE AS copy that left the station (folder, location, this computer): { where, path, at, rev }.
    copy: Option<Value>,
}

pub struct ShowFiles {
    pub show_path: PathBuf,
    hist_dir: std::sync::RwLock<PathBuf>,
    lib_dir: std::sync::RwLock<PathBuf>,
    rev_path: PathBuf,
    rev: Mutex<Rev>,
    info: Mutex<Value>,
    last_doc: Mutex<Option<Value>>,
    /// Held while the show file is written, so an older copy of the show never lands on a newer one.
    writing: Mutex<()>,
}

impl ShowFiles {
    pub fn new(show_path: &Path, base: &str) -> ShowFiles {
        let rev_path = PathBuf::from(format!("{base}.rev.json"));
        let r = read_json(&rev_path).filter(|v| v["rev"].is_u64() && v["saved"].is_u64() && v["rev"].as_u64() >= v["saved"].as_u64());
        let rev = match r {
            Some(v) => Rev { rev: v["rev"].as_u64().unwrap(), saved: v["saved"].as_u64().unwrap(), name: v["name"].as_str().map(String::from), saved_at: v["savedAt"].as_str().map(String::from), copy: v.get("copy").filter(|c| c.is_object()).cloned() },
            None => Rev { rev: 1, saved: 1, name: None, saved_at: None, copy: None },
        };
        let dir = show_path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let lib_dir = if dir.file_name().map_or(false, |n| n == "shows") { dir.clone() } else { dir.join("shows") };
        let at = fs::metadata(show_path).and_then(|m| m.modified()).ok().map(|t| iso(t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)));
        let f = ShowFiles {
            show_path: show_path.to_path_buf(),
            hist_dir: std::sync::RwLock::new(PathBuf::from(format!("{base}.history"))),
            lib_dir: std::sync::RwLock::new(lib_dir),
            rev_path,
            rev: Mutex::new(rev),
            info: Mutex::new(Value::Null),
            last_doc: Mutex::new(None),
            writing: Mutex::new(()),
        };
        *f.info.lock().unwrap() = f.fields(json!({ "at": at, "ok": true, "message": null }));
        f
    }

    pub fn hist(&self) -> PathBuf { self.hist_dir.read().unwrap().clone() }
    pub fn lib(&self) -> PathBuf { self.lib_dir.read().unwrap().clone() }
    pub fn set_hist(&self, p: PathBuf) { *self.hist_dir.write().unwrap() = p; }
    pub fn set_lib(&self, p: PathBuf) { *self.lib_dir.write().unwrap() = p; }

    fn fields(&self, mut base: Value) -> Value {
        let r = self.rev.lock().unwrap();
        let o = base.as_object_mut().unwrap();
        o.insert("rev".into(), json!(r.saved));
        o.insert("pending".into(), json!(r.rev.saturating_sub(r.saved)));
        o.insert("savedAs".into(), json!(r.name));
        o.insert("savedAt".into(), json!(r.saved_at));
        let copy = r.copy.as_ref().map(|c| {
            let mut c = c.clone();
            c["edits"] = json!(r.rev.saturating_sub(c["rev"].as_u64().unwrap_or(r.rev)));
            c
        });
        o.insert("copy".into(), json!(copy));
        base
    }

    fn write_rev(&self) {
        let r = self.rev.lock().unwrap();
        let mut o = json!({ "rev": r.rev, "saved": r.saved });
        if let Some(n) = &r.name { o["name"] = json!(n); }
        if let Some(a) = &r.saved_at { o["savedAt"] = json!(a); }
        if let Some(c) = &r.copy { o["copy"] = c.clone(); }
        let _ = write_json_atomic(&self.rev_path, &o);
    }

    /// At start: remember the show for big-delete detection and keep one copy a session (UNDO doesn't survive a restart).
    pub fn started(&self, doc: &Value) {
        *self.last_doc.lock().unwrap() = Some(doc.clone());
        let empty = ["fixtures", "looks", "presets", "overlays", "effects", "groups", "spaces"].iter().all(|k| doc.get(k).and_then(|v| v.as_object()).map_or(true, |o| o.keys().all(|k| k.starts_with('_'))));
        if !empty {
            self.snapshot(doc, "qlx start", false, None);
        }
    }

    pub fn save_info(&self) -> Value {
        self.info.lock().unwrap().clone()
    }

    pub fn saved_as(&self) -> Option<String> {
        self.rev.lock().unwrap().name.clone()
    }

    /// An edit changed the show: count it, write the show file. The live document must already be `doc`, so a SAVE at the
    /// same moment writes this show too.
    pub fn changed(&self, doc: &Value) {
        let _writing = self.writing.lock().unwrap();
        if let Some(prev) = self.last_doc.lock().unwrap().replace(doc.clone()) {
            if removed_by(&prev, doc) >= 10 {
                self.snapshot(&prev, "before big delete", false, None);
            }
        }
        self.rev.lock().unwrap().rev += 1;
        self.write_rev();
        let info = match write_json_atomic(&self.show_path, doc) {
            Ok(()) => self.fields(json!({ "at": iso(now_ms()), "ok": true, "message": null })),
            Err(e) => {
                let mut i = self.save_info();
                i["ok"] = json!(false);
                i["message"] = json!(format!("NOT SAVED: {e}"));
                i
            }
        };
        *self.info.lock().unwrap() = info;
    }

    /// The show just loaded or replaced is what is on disk: nothing pending, SAVE writes `name` (or only the show file).
    pub fn mark_saved(&self, name: Option<String>) {
        let rev = self.rev.lock().unwrap().rev;
        self.mark_saved_at(rev, name);
    }

    fn mark_saved_at(&self, rev: u64, name: Option<String>) {
        {
            let mut r = self.rev.lock().unwrap();
            r.saved = rev;
            r.name = name;
            r.saved_at = Some(iso(now_ms()));
        }
        self.write_rev();
        let old = self.save_info();
        *self.info.lock().unwrap() = self.fields(old);
    }

    /// SAVE AS wrote a copy elsewhere (the station's own name is unchanged): remember where and when.
    pub fn note_copy(&self, place: &str, path: &str) {
        {
            let mut r = self.rev.lock().unwrap();
            let rev = r.rev;
            r.copy = Some(json!({ "where": place, "path": path, "at": iso(now_ms()), "rev": rev }));
        }
        self.write_rev();
        let old = self.save_info();
        *self.info.lock().unwrap() = self.fields(old);
    }

    pub fn forget_saved_as(&self) {
        let had = self.rev.lock().unwrap().name.take().is_some();
        if had {
            self.write_rev();
            let old = self.save_info();
            *self.info.lock().unwrap() = self.fields(old);
        }
    }

    /// SAVE and SAVE AS. `live` is held only to copy the show: the shows folder can be a slow network share, and edits
    /// (and the output behind them) must not wait for it.
    pub fn save_show_to(&self, live: &Mutex<Value>, name: Option<&str>, why: &str) -> Value {
        let (doc, rev, wrote) = {
            let _writing = self.writing.lock().unwrap();
            let doc = live.lock().unwrap().clone();
            let rev = self.rev.lock().unwrap().rev;
            let wrote = write_json_atomic(&self.show_path, &doc);
            (doc, rev, wrote)
        };
        let doc = &doc;
        let written = wrote.and_then(|_| match name {
            Some(n) => write_json_atomic(&self.lib().join(format!("{n}.qlx.json")), doc),
            None => Ok(()),
        });
        if let Err(e) = written {
            let mut i = self.save_info();
            i["ok"] = json!(false);
            i["message"] = json!(format!("NOT SAVED: {e}"));
            *self.info.lock().unwrap() = i.clone();
            return json!({ "ok": false, "message": i["message"] });
        }
        self.mark_saved_at(rev, name.map(String::from));
        let mut info = self.save_info();
        info["at"] = info["savedAt"].clone();
        *self.info.lock().unwrap() = info.clone();
        let kept = self.snapshot(doc, why, false, None);
        let mut out = info;
        let o = out.as_object_mut().unwrap();
        o.insert("ok".into(), json!(true));
        o.insert("message".into(), json!(name.map_or("SAVED".to_string(), |n| format!("SAVED: {}", n.to_uppercase()))));
        o.insert("file".into(), json!(self.show_path.display().to_string()));
        o.insert("savedTo".into(), json!(name.map_or(self.show_path.clone(), |n| self.lib().join(format!("{n}.qlx.json"))).display().to_string()));
        o.insert("kept".into(), json!(kept));
        out
    }

    // ---- history ----

    fn hist_index_path(&self) -> PathBuf {
        self.hist().join("index.json")
    }

    fn read_hist_index(&self) -> Map<String, Value> {
        read_json(&self.hist_index_path()).and_then(|v| v.as_object().cloned()).unwrap_or_default()
    }

    /// A copy of the show at a point worth going back to. Returns the copy's file name (an existing one when the show
    /// is the same as the newest copy).
    pub fn snapshot(&self, doc: &Value, why: &str, named: bool, show_name: Option<&Value>) -> Option<String> {
        let _ = show_name;
        fs::create_dir_all(&self.hist()).ok()?;
        let mut slug = String::new();
        let mut dash = false;
        for c in why.to_lowercase().chars() {
            if c.is_ascii_alphanumeric() { slug.push(c); dash = false; } else if !dash { slug.push('-'); dash = true; }
        }
        let slug: String = slug.trim_matches('-').chars().take(48).collect();
        let slug = if slug.is_empty() { "copy".to_string() } else { slug };
        let mut idx = self.read_hist_index();
        let hash = doc_hash(doc);
        let mut copies: Vec<String> = fs::read_dir(&self.hist()).ok()?.flatten().map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|x| x.ends_with(".qlx.json") && !x.ends_with(".named.qlx.json")).collect();
        copies.sort();
        if let (Some(newest), false) = (copies.last().cloned(), named) {
            let h = idx.get(&newest).and_then(|r| r["hash"].as_str()).map(String::from).or_else(|| read_json(&self.hist().join(&newest)).map(|d| doc_hash(&d)));
            if h.as_deref() == Some(hash.as_str()) {
                return Some(newest);
            }
            if why_of(&newest) == slug && now_ms() - stamp_ms(&newest) < BURST_MS {
                if !slug.starts_with("saved") {
                    return Some(newest);
                }
                let _ = fs::remove_file(self.hist().join(&newest));
                copies.pop();
                idx.remove(&newest);
            }
        }
        let f = format!("{}__{}{}.qlx.json", iso(now_ms()).replace([':', '.'], "-"), slug, if named { ".named" } else { "" });
        write_json_atomic(&self.hist().join(&f), doc).ok()?;
        if !named {
            copies.push(f.clone());
        }
        let excess = copies.len().saturating_sub(KEEP);
        for old in copies.iter().take(excess) {
            let _ = fs::remove_file(self.hist().join(old));
        }
        idx.insert(f.clone(), json!({ "show": doc.get("name").cloned().unwrap_or(Value::Null), "savedAs": self.saved_as(),
            "showFile": fs::canonicalize(&self.show_path).unwrap_or_else(|_| self.show_path.clone()).display().to_string(), "hash": hash }));
        let have: std::collections::HashSet<String> = fs::read_dir(&self.hist()).ok()?.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        idx.retain(|k, _| have.contains(k));
        let _ = write_json_atomic(&self.hist_index_path(), &Value::Object(idx));
        Some(f)
    }

    /// A history file name that exists (and is a plain file name), or None.
    pub fn hist_file(&self, f: &str) -> Option<String> {
        let ok = !f.is_empty() && f.ends_with(".qlx.json") && f.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-');
        (ok && self.hist().join(f).is_file()).then(|| f.to_string())
    }

    pub fn read_history_file(&self, f: &str) -> Option<Value> {
        read_json(&self.hist().join(f))
    }

    pub fn list_history(&self, live_doc: &Value) -> Value {
        let mut all: Vec<String> = fs::read_dir(&self.hist()).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|x| x.ends_with(".qlx.json")).collect()).unwrap_or_default();
        all.sort();
        all.reverse();
        let idx = self.read_hist_index();
        let dir = fs::canonicalize(&self.hist()).unwrap_or_else(|_| self.hist().clone());
        let cur_show = live_doc.get("name").cloned().unwrap_or(Value::Null);
        let cur_as = json!(self.saved_as());
        let rows: Vec<Value> = all.iter().map(|f| {
            let named = f.ends_with(".named.qlx.json");
            let why = why_of(f).replace('-', " ");
            let size = fs::metadata(self.hist().join(f)).map(|m| m.len()).unwrap_or(0);
            let rec = idx.get(f).filter(|r| r.is_object());
            let show = match rec { Some(r) => r.get("show").cloned().unwrap_or(Value::Null), None => read_json(&self.hist().join(f)).and_then(|d| d.get("name").filter(|n| n.is_string()).cloned()).unwrap_or(Value::Null) };
            let saved_as = rec.and_then(|r| r["savedAs"].as_str()).map_or(Value::Null, |s| json!(s));
            let kind = if named { "version" } else if why == "auto" { "autosave" } else if why == "saved" || why.starts_with("saved ") { "save" } else { "copy" };
            let current = if !saved_as.is_null() && !cur_as.is_null() { same_show(&saved_as, &cur_as) } else { same_show(&show, &cur_show) };
            let mut o = json!({ "file": f, "path": dir.join(f).display().to_string(), "at": stamp_ms(f), "why": why, "kind": kind, "size": size,
                "show": show, "savedAs": saved_as, "showFile": rec.and_then(|r| r.get("showFile")).cloned().unwrap_or(Value::Null), "recorded": rec.is_some(), "current": current });
            if named { o["named"] = json!(true); }
            if o["at"] == json!(0.0) { o["at"] = Value::Null; }
            o
        }).collect();
        Value::Array(rows)
    }

    // ---- shows folder ----

    pub fn lib_file(&self, name: &str) -> Option<PathBuf> {
        let s = lib_slug(name);
        (!s.is_empty()).then(|| self.lib().join(format!("{s}.qlx.json")))
    }

    /// The live show file's own place, when the shows folder is the data folder: never a show to save to by name.
    pub fn is_live(&self, p: &Path) -> bool {
        let abs = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        abs(p) == abs(&self.show_path)
    }

    /// A file of the shows folder by its own name (a show copied in keeps its spaces and capitals), else by the name
    /// typed: the path, and the name SAVE writes back to (none for the live file).
    pub fn lib_pick(&self, file: &str) -> Option<(PathBuf, Option<String>)> {
        let own = file.strip_suffix(".qlx.json").filter(|n| !n.is_empty() && !n.starts_with('.') && !n.contains(['/', '\\', ':']));
        let (path, name) = match own.map(|n| (self.lib().join(file), n.to_string())).filter(|(p, _)| p.is_file()) {
            Some(x) => x,
            None => (self.lib_file(file).filter(|p| p.is_file())?, lib_slug(file)),
        };
        let live = self.is_live(&path);
        Some((path, (!live).then_some(name)))
    }

    pub fn list_library(&self) -> Value {
        let live = fs::canonicalize(&self.show_path).unwrap_or_else(|_| self.show_path.clone());
        let mut rows: Vec<(String, Value)> = fs::read_dir(&self.lib()).map(|r| r.flatten().filter_map(|e| {
            let f = e.file_name().to_string_lossy().to_string();
            if !f.ends_with(".qlx.json") || e.path() == live { return None; }
            let m = e.metadata().ok()?;
            let at = iso(m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64() * 1000.0);
            Some((at.clone(), json!({ "name": f.trim_end_matches(".qlx.json"), "file": f, "at": at, "size": m.len() })))
        }).collect()).unwrap_or_default();
        rows.sort_by(|a, b| b.0.cmp(&a.0));
        Value::Array(rows.into_iter().map(|r| r.1).collect())
    }
}

/// An edit that takes this many fixtures, looks, presets, overlays, FX or groups out of the show is a big delete.
fn removed_by(a: &Value, b: &Value) -> usize {
    ["fixtures", "looks", "presets", "overlays", "effects", "groups"].iter().map(|k| {
        a.get(k).and_then(|v| v.as_object()).map_or(0, |o| o.keys().filter(|id| !b.get(k).and_then(|v| v.as_object()).map_or(false, |n| n.contains_key(*id))).count())
    }).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("qlx-files-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_copy_is_remembered_and_counts_edits_since() {
        let d = tmp("copy");
        let show = d.join("show.qlx.json");
        let f = ShowFiles::new(&show, &d.join("show").display().to_string());
        assert!(f.save_info()["copy"].is_null());
        f.note_copy("THIS COMPUTER", "C:\\Docs\\a.qlx.json");
        let c = f.save_info()["copy"].clone();
        assert_eq!(c["path"], "C:\\Docs\\a.qlx.json");
        assert_eq!(c["edits"], 0);
        assert!(f.save_info()["savedAs"].is_null(), "a copy does not name the station show");
        f.changed(&json!({ "name": "x" }));
        assert_eq!(f.save_info()["copy"]["edits"], 1);
        let g = ShowFiles::new(&show, &d.join("show").display().to_string());
        assert_eq!(g.save_info()["copy"]["path"], "C:\\Docs\\a.qlx.json", "kept over a restart");
    }

    #[test]
    fn slugs_and_stamps() {
        assert_eq!(lib_slug("  My Show!.qlx.json "), "my-show");
        assert_eq!(lib_slug("***"), "");
        assert_eq!(stamp_ms("2026-12-15T09-29-47-081Z__saved.qlx.json"), 1797326987081.0);
    }

    #[test]
    fn edit_save_history_roundtrip() {
        let d = tmp("rt");
        let show = d.join("show.qlx.json");
        let base = format!("{}/show", d.display());
        let f = ShowFiles::new(&show, &base);
        let doc = json!({ "name": "A", "looks": {} });
        f.changed(&doc);
        assert_eq!(f.save_info()["pending"], 1);
        let r = f.save_show_to(&Mutex::new(doc.clone()), Some("alpha"), "saved");
        assert_eq!(r["ok"], true);
        assert_eq!(r["message"], "SAVED: ALPHA");
        assert!(d.join("shows/alpha.qlx.json").is_file());
        assert_eq!(f.save_info()["pending"], 0);
        assert_eq!(f.save_info()["savedAs"], "alpha");
        // the same show again makes no second copy
        let again = f.snapshot(&doc, "saved", false, None);
        assert_eq!(again, r["kept"].as_str().map(String::from));
        let rows = f.list_history(&doc);
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["kind"], "save");
        assert_eq!(rows[0]["current"], true);
        // a restart reads the revision back
        let g = ShowFiles::new(&show, &base);
        assert_eq!(g.saved_as().as_deref(), Some("alpha"));
        // the live file is not listed in the shows folder, other shows are
        let lib = g.list_library();
        assert_eq!(lib[0]["name"], "alpha");
    }
}
