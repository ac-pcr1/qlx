//! Public demo (`QLX_DEMO=1`): a throwaway copy of the sample show, no output and no inputs, and an API that answers
//! only what a visitor needs to run the panel. Anything not listed here is refused, so a new route is closed by default.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Put the show back this long after the last change.
pub const IDLE_RESET_MS: u64 = 30 * 60 * 1000;
static RESET: AtomicBool = AtomicBool::new(false);
static LAST_CHANGE: AtomicU64 = AtomicU64::new(0);

pub fn enabled() -> bool { std::env::var("QLX_DEMO").map_or(false, |v| v == "1") }

/// Setup PIN the demo starts with and returns to at every reset. `QLX_DEMO_PIN` overrides it (4 to 12 characters).
pub const DEFAULT_PIN: &str = "1234";
pub fn start_pin() -> String {
    std::env::var("QLX_DEMO_PIN").ok().filter(|p| (4..=12).contains(&p.chars().count()) && !p.chars().any(|c| c.is_whitespace())).unwrap_or_else(|| DEFAULT_PIN.into())
}

/// Visitors may unlock and lock SETUP and change settings. Settings live in the throwaway folder and go at reset.
pub fn allowed(method: &str, path: &str) -> bool {
    if method == "POST" && matches!(path, "/api/setup/unlock" | "/api/setup/lock" | "/api/setup/pin" | "/api/settings") { return true; }
    match method {
        "GET" | "HEAD" => matches!(path, "/api/look" | "/api/show" | "/api/state" | "/api/health" | "/api/about" | "/api/levels" | "/api/library"
            | "/api/log" | "/api/layers" | "/api/preset" | "/api/preview" | "/api/settings" | "/api/setup/whoami" | "/api/auth/whoami"
            | "/api/companion" | "/api/deck/press" | "/api/deck/dial" | "/api/deck/stale" | "/api/help" | "/api/viewer" | "/api/viewer/room"),
        "POST" => matches!(path, "/api/cmd" | "/api/command" | "/api/parse" | "/api/print" | "/api/demo/reset"),
        _ => false,
    }
}

pub fn changes(method: &str, path: &str) -> bool {
    matches!((method, path), ("POST", "/api/cmd" | "/api/command") | ("GET", "/api/deck/press" | "/api/deck/dial"))
}

fn now_ms() -> u64 { crate::util::now_ms() as u64 }
pub fn touched() { LAST_CHANGE.store(now_ms(), Ordering::SeqCst); }
pub fn request_reset() { RESET.store(true, Ordering::SeqCst); }

/// True once a visitor pressed RESET, or the show was changed and then left alone.
pub fn reset_due() -> bool {
    let last = LAST_CHANGE.load(Ordering::SeqCst);
    RESET.load(Ordering::SeqCst) || (last != 0 && now_ms().saturating_sub(last) >= IDLE_RESET_MS)
}

/// A clean copy of the sample show in its own temporary folder.
pub fn fresh_show() -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("qlx-demo");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("demo.qlx.json");
    std::fs::write(&file, include_str!("../../demo-show.json"))?;
    // The Setup PIN is written fresh, so a reset puts it back.
    let a = super::access::Access::new(dir.join("demo.access.json"), None, 30.0);
    let r = a.unlock(&serde_json::json!(start_pin()), "demo");
    if r["ok"] != true { eprintln!("demo PIN: {}", r["message"]); }
    // The 3D viewer reads `<show>.viewer`: build it from the demo room so the demo opens with a studio, not a bare grid.
    if let Err(e) = write_room_pack(&dir.join("demo.viewer")) { eprintln!("demo room: {e}"); }
    Ok(file)
}

/// The demo room (3 studios) as a viewer pack: `room.json`, `rig.json`, `model.glb`.
fn write_room_pack(dir: &std::path::Path) -> Result<(), String> {
    let room: serde_json::Value = serde_json::from_str(include_str!("../../demo-room.json")).map_err(|e| e.to_string())?;
    let show: serde_json::Value = serde_json::from_str(include_str!("../../demo-show.json")).map_err(|e| e.to_string())?;
    let p = super::room::room_pack(&room, Some(&show)).map_err(|e| e.join("; "))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    super::files::write_json_atomic(&dir.join("room.json"), &room)?;
    super::files::write_json_atomic(&dir.join("rig.json"), &p.rig)?;
    std::fs::write(dir.join("model.glb"), &p.glb).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_opens_setup_and_settings_only() {
        for p in ["/api/setup/unlock", "/api/setup/lock", "/api/setup/pin", "/api/settings"] { assert!(allowed("POST", p), "{p}"); }
        for p in ["/api/paths", "/api/outputs", "/api/backup", "/api/show/open", "/api/auth/login", "/api/locations/save", "/api/pair"] { assert!(!allowed("POST", p), "{p}"); }
    }

    #[test]
    fn reset_puts_the_pin_back() {
        let file = fresh_show().unwrap();
        let acc = file.with_file_name("demo.access.json");
        let a = super::super::access::Access::new(acc.clone(), None, 30.0);
        assert_eq!(a.unlock(&serde_json::json!("1234"), "t")["ok"], true);
        assert_eq!(a.unlock(&serde_json::json!("9999"), "t")["ok"], false);
        assert_eq!(a.pin_change("0000", "5678")["ok"], false);
        assert_eq!(a.pin_change("1234", "56")["ok"], false);
        assert_eq!(a.pin_change("1234", "5678")["ok"], true);
        assert_eq!(a.unlock(&serde_json::json!("1234"), "t2")["ok"], false);
        assert_eq!(a.unlock(&serde_json::json!("5678"), "t")["ok"], true);
        let file = fresh_show().unwrap();
        let a = super::super::access::Access::new(file.with_file_name("demo.access.json"), None, 30.0);
        assert_eq!(a.unlock(&serde_json::json!("1234"), "t")["ok"], true);
    }

    #[test]
    fn demo_show_loads_clean_and_room_matches() {
        let doc: serde_json::Value = serde_json::from_str(include_str!("../../demo-show.json")).unwrap();
        let l = super::super::show::load_show(doc.clone());
        assert!(l.errors.is_empty(), "{:?}", l.errors);
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        assert_eq!(l.show.spaces.len(), 3);
        assert!(l.show.looks.len() >= 15 && l.show.effects.len() >= 12 && l.show.presets.len() >= 10);
        let room: serde_json::Value = serde_json::from_str(include_str!("../../demo-room.json")).unwrap();
        let p = super::super::room::room_pack(&room, Some(&doc)).expect("room");
        assert!(p.problems.is_empty(), "{:?}", p.problems);
        let ids: std::collections::BTreeSet<_> = p.rig["fixtures"].as_object().unwrap().keys().cloned().collect();
        let want: std::collections::BTreeSet<_> = l.show.fixtures.keys().cloned().collect();
        assert_eq!(ids, want);
    }

    #[test]
    fn only_listed_routes_answer() {
        for p in ["/api/paths", "/api/outputs", "/api/rdm/open", "/api/pair", "/api/locations/save", "/api/backup", "/api/show/open", "/api/kiosk/key", "/api/auth/login", "/api/something/new"] {
            assert!(!allowed("POST", p), "{p}");
        }
        for p in ["/api/paths", "/api/locations", "/api/locations/config", "/api/diagnostics/export", "/api/log/export", "/api/native/profile", "/api/backup", "/api/sacn"] {
            assert!(!allowed("GET", p), "{p}");
        }
        assert!(allowed("GET", "/api/look") && allowed("POST", "/api/command") && allowed("POST", "/api/demo/reset"));
    }
}
