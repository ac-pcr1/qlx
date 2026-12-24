//! Scheduled show backups. The show file's `.history` keeps copies at points worth going back to (saves, imports,
//! restores); this adds copies on a clock, in their own folder, with a retention setting and an optional second
//! folder (a network share or a sync folder; the S3 and cloud locations come in through that folder for now).
//! Settings per machine in `<show>.backup.json`. A backup is a plain `.qlx.json` show file, so any copy opens with
//! OPEN SHOW and restores with RESTORE.
//!
//! Naming: `<iso>__<why>.qlx.json`, why = `scheduled` | `manual` | `named-…`. Nothing is written when the show is the
//! same as the newest backup (hash), except BACK UP NOW, which always writes. Retention: the newest `keep`, and none
//! older than `keepDays` (0 = no age limit), but always the newest one. `named` copies are never pruned.

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

use super::files::{doc_hash, stamp_ms, write_json_atomic};
use crate::util::iso;

pub fn defaults() -> Value {
    json!({ "enabled": true, "intervalMin": 60, "keep": 48, "keepDays": 14, "dir": "", "copyTo": "" })
}
const LIMITS: [(&str, i64, i64); 3] = [("intervalMin", 5, 1440), ("keep", 1, 2000), ("keepDays", 0, 3650)];
pub fn limits() -> Value {
    let mut m = Map::new();
    for (k, lo, hi) in LIMITS { m.insert(k.into(), json!([lo, hi])); }
    Value::Object(m)
}

fn abs_dir(s: &str) -> bool { s.is_empty() || Path::new(s).is_absolute() }

/// A stored or edited config, cleaned: bad numbers back to the default, relative folders dropped.
pub fn config(raw: &Value) -> Value {
    let mut out = defaults();
    if let Some(b) = raw.get("enabled").and_then(|v| v.as_bool()) { out["enabled"] = json!(b); }
    for (k, lo, hi) in LIMITS {
        if let Some(v) = raw.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))).filter(|v| v.is_finite() && *v >= lo as f64 && *v <= hi as f64) { out[k] = json!(v.round() as i64); }
    }
    for k in ["dir", "copyTo"] {
        if let Some(s) = raw.get(k).and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| abs_dir(s) && s.len() < 400) { out[k] = json!(s); }
    }
    out
}

pub fn problems(raw: &Value) -> Vec<String> {
    let mut p = vec![];
    for (k, lo, hi) in LIMITS {
        let Some(v) = raw.get(k).filter(|v| !v.is_null() && **v != json!("")) else { continue };
        let n = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
        if !n.map_or(false, |n| n.is_finite() && n >= lo as f64 && n <= hi as f64) { p.push(format!("{}: {lo}-{hi}", k.to_uppercase())); }
    }
    for k in ["dir", "copyTo"] {
        if let Some(s) = raw.get(k).and_then(|v| v.as_str()) { if !abs_dir(s.trim()) { p.push(format!("{}: FULL FOLDER PATH", if k == "dir" { "FOLDER" } else { "COPY TO" })); } }
    }
    let c = config(raw);
    if !c["copyTo"].as_str().unwrap_or("").is_empty() && c["copyTo"] == c["dir"] && c["dir"] != "" { p.push("COPY TO: A DIFFERENT FOLDER".into()); }
    p
}

pub fn edit(cur: &Value, set: &Value) -> Result<Value, Vec<String>> {
    let Some(s) = set.as_object() else { return Err(vec!["NOTHING TO SAVE".into()]) };
    let mut merged = config(cur);
    for (k, v) in s { merged[k] = v.clone(); }
    let p = problems(&merged);
    if !p.is_empty() { return Err(p); }
    Ok(config(&merged))
}

fn slug(why: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for c in why.to_lowercase().chars() { if c.is_ascii_alphanumeric() { s.push(c); dash = false; } else if !dash { s.push('-'); dash = true; } }
    let s: String = s.trim_matches('-').chars().take(40).collect();
    if s.is_empty() { "backup".into() } else { s }
}

pub fn file_ok(f: &str) -> bool {
    !f.is_empty() && f.ends_with(".qlx.json") && f.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
}

/// `<iso>__<why>.qlx.json` with a why this module writes. The folder may hold other shows and the show's own history:
/// those are never listed as backups nor pruned.
fn is_backup(f: &str) -> bool {
    file_ok(f) && stamp_ms(f) > 0.0 && f.split_once("__").map_or(false, |(_, w)| {
        w == "scheduled.qlx.json" || w == "manual.qlx.json" || w.starts_with("named-") || w.ends_with(".named.qlx.json")
    })
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|f| is_backup(f)).collect()).unwrap_or_default();
    v.sort();
    v
}

/// Delete what retention no longer wants. Returns the names removed.
pub fn prune(dir: &Path, keep: usize, keep_days: i64, now: f64) -> Vec<String> {
    let all = files_in(dir);
    let plain: Vec<&String> = all.iter().filter(|f| !f.ends_with(".named.qlx.json")).collect();
    let mut gone = vec![];
    for (i, f) in plain.iter().enumerate() {
        let from_newest = plain.len() - 1 - i;
        if from_newest == 0 { continue; }
        let too_many = from_newest >= keep;
        let too_old = keep_days > 0 && now - stamp_ms(f) > keep_days as f64 * 86_400_000.0;
        if (too_many || too_old) && fs::remove_file(dir.join(f)).is_ok() { gone.push((*f).clone()); }
    }
    gone
}

/// Write one backup of `doc` into `dir` (and `copy_to`). `Ok(None)` = unchanged since the newest backup.
pub fn write(doc: &Value, dir: &Path, copy_to: Option<&Path>, why: &str, force: bool, keep: usize, keep_days: i64, now: f64) -> Result<Option<String>, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let hash = doc_hash(doc);
    let copy = |name: &str| -> Result<(), String> {
        let Some(c) = copy_to else { return Ok(()) };
        fs::create_dir_all(c).map_err(|e| format!("COPY TO {}: {e}", c.display()))?;
        write_json_atomic(&c.join(name), doc).map_err(|e| format!("COPY TO {}: {e}", c.display()))?;
        prune(c, keep, keep_days, now);
        Ok(())
    };
    if !force {
        if let Some(newest) = files_in(dir).into_iter().filter(|f| !f.ends_with(".named.qlx.json")).last() {
            let same = fs::read_to_string(dir.join(&newest)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).map_or(false, |d| doc_hash(&d) == hash);
            if same {
                prune(dir, keep, keep_days, now);
                // The second folder may have been down, or set, since that backup was written.
                if copy_to.map_or(false, |c| !c.join(&newest).is_file()) { copy(&newest)?; }
                return Ok(None);
            }
        }
    }
    let name = format!("{}__{}.qlx.json", iso(now).replace([':', '.'], "-"), slug(why));
    write_json_atomic(&dir.join(&name), doc)?;
    prune(dir, keep, keep_days, now);
    copy(&name)?;
    Ok(Some(name))
}

pub fn list(dir: &Path) -> Value {
    let mut rows: Vec<Value> = files_in(dir).iter().rev().map(|f| {
        let size = fs::metadata(dir.join(f)).map(|m| m.len()).unwrap_or(0);
        let why = f.trim_end_matches(".qlx.json").trim_end_matches(".named").split("__").nth(1).unwrap_or("").replace('-', " ");
        json!({ "file": f, "at": stamp_ms(f), "why": why, "size": size, "named": f.ends_with(".named.qlx.json") })
    }).collect();
    for r in rows.iter_mut() { if r["at"] == json!(0.0) { r["at"] = Value::Null; } }
    Value::Array(rows)
}

pub fn read(dir: &Path, f: &str) -> Option<Value> {
    if !file_ok(f) { return None; }
    fs::read_to_string(dir.join(f)).ok().and_then(|t| serde_json::from_str(&t).ok())
}

pub fn default_dir(base: &str) -> PathBuf { PathBuf::from(format!("{base}.backups")) }

/// Is a scheduled backup due? `last` = ms of the last attempt (0 = none yet this run).
pub fn due(cfg: &Value, last: f64, now: f64) -> bool {
    cfg["enabled"] == true && now - last >= cfg["intervalMin"].as_f64().unwrap_or(60.0) * 60_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("qlx-bk-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); d }
    const H: f64 = 3_600_000.0;
    const T0: f64 = 1_800_000_000_000.0;

    #[test]
    fn config_clean_and_edit() {
        // An absolute path on this OS ("/mnt/..." is relative on Windows and is rightly dropped there).
        let nas = if cfg!(windows) { "C:\\nas\\qlx" } else { "/mnt/nas/qlx" };
        let c = config(&json!({ "intervalMin": 1, "keep": "10", "keepDays": 0, "dir": "rel/path", "copyTo": nas, "enabled": false }));
        assert_eq!((c["intervalMin"].as_i64(), c["keep"].as_i64(), c["keepDays"].as_i64()), (Some(60), Some(10), Some(0)));
        assert_eq!((c["dir"].as_str(), c["copyTo"].as_str(), c["enabled"].as_bool()), (Some(""), Some(nas), Some(false)));
        assert!(edit(&defaults(), &json!({ "keep": 0 })).is_err());
        assert!(edit(&defaults(), &json!({ "dir": "relative" })).is_err());
        assert_eq!(edit(&defaults(), &json!({ "keep": 5 })).unwrap()["keep"], 5);
    }

    #[test]
    fn writes_skips_unchanged_and_prunes_by_count() {
        let d = tmp("count");
        let doc = |n: i64| json!({ "name": "KGO", "n": n });
        assert!(write(&doc(1), &d, None, "scheduled", false, 3, 0, T0).unwrap().is_some());
        assert!(write(&doc(1), &d, None, "scheduled", false, 3, 0, T0 + H).unwrap().is_none(), "unchanged: nothing written");
        assert!(write(&doc(1), &d, None, "manual", true, 3, 0, T0 + 2.0 * H).unwrap().is_some(), "BACK UP NOW forces");
        for i in 2..=6 { write(&doc(i), &d, None, "scheduled", false, 3, 0, T0 + (i as f64 + 2.0) * H).unwrap(); }
        let names = files_in(&d);
        assert_eq!(names.len(), 3, "{names:?}");
        assert_eq!(read(&d, names.last().unwrap()).unwrap()["n"], 6, "newest kept");
        assert!(read(&d, "../etc/passwd").is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn prunes_by_age_but_keeps_newest_and_named() {
        let d = tmp("age");
        write(&json!({ "n": 1 }), &d, None, "scheduled", false, 100, 0, T0).unwrap();
        write(&json!({ "n": 2 }), &d, None, "named-before-show", true, 100, 0, T0 + H).unwrap();
        fs::rename(d.join(files_in(&d).last().unwrap()), d.join(format!("{}__before-show.named.qlx.json", iso(T0 + H).replace([':', '.'], "-")))).unwrap();
        // 30 days later, 14 day limit: the only plain copy is the newest, so it stays; the named one stays
        let gone = prune(&d, 100, 14, T0 + 30.0 * 24.0 * H);
        assert!(gone.is_empty());
        write(&json!({ "n": 3 }), &d, None, "scheduled", false, 100, 14, T0 + 30.0 * 24.0 * H).unwrap();
        let names = files_in(&d);
        assert_eq!(names.len(), 2, "old plain copy pruned, named + new kept: {names:?}");
        assert!(names.iter().any(|n| n.contains(".named.")));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn copy_to_second_folder_and_lists() {
        let (d, c) = (tmp("a"), tmp("b"));
        let n = write(&json!({ "n": 1 }), &d, Some(&c), "scheduled", false, 5, 0, T0).unwrap().unwrap();
        assert!(c.join(&n).is_file());
        let l = list(&d);
        assert_eq!(l[0]["file"], n.as_str());
        assert_eq!(l[0]["why"], "scheduled");
        assert_eq!(l[0]["at"].as_f64(), Some(T0));
        assert!(due(&defaults(), T0, T0 + 61.0 * 60_000.0) && !due(&defaults(), T0, T0 + 59.0 * 60_000.0));
        assert!(!due(&json!({ "enabled": false, "intervalMin": 5 }), 0.0, T0));
        let _ = (fs::remove_dir_all(&d), fs::remove_dir_all(&c));
    }
}
