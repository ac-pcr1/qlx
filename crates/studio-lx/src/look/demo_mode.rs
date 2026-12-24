//! Public demo (`QLX_DEMO=1`): a throwaway copy of the sample show, no output and no inputs, and an API that answers
//! only what a visitor needs to run the panel. Anything not listed here is refused, so a new route is closed by default.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Put the show back this long after the last change.
pub const IDLE_RESET_MS: u64 = 30 * 60 * 1000;
static RESET: AtomicBool = AtomicBool::new(false);
static LAST_CHANGE: AtomicU64 = AtomicU64::new(0);

pub fn enabled() -> bool { std::env::var("QLX_DEMO").map_or(false, |v| v == "1") }

pub fn allowed(method: &str, path: &str) -> bool {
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
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_routes_answer() {
        for p in ["/api/setup/unlock", "/api/settings", "/api/paths", "/api/outputs", "/api/rdm/open", "/api/pair", "/api/locations/save", "/api/backup", "/api/show/open", "/api/kiosk/key", "/api/auth/login", "/api/something/new"] {
            assert!(!allowed("POST", p), "{p}");
        }
        for p in ["/api/paths", "/api/locations", "/api/locations/config", "/api/diagnostics/export", "/api/log/export", "/api/native/profile", "/api/backup", "/api/sacn"] {
            assert!(!allowed("GET", p), "{p}");
        }
        assert!(allowed("GET", "/api/look") && allowed("POST", "/api/command") && allowed("POST", "/api/demo/reset"));
    }
}
