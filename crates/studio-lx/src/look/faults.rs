//! What went wrong, kept on disk. The desktop app starts the engine with no console, so a message on stderr alone is
//! lost: faults also go to `qlx-faults.log` beside the show, with the time, for the next look at a freeze.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

static FILE: OnceLock<PathBuf> = OnceLock::new();
static COUNT: AtomicU64 = AtomicU64::new(0);
/// The log starts over (keeping one older file) past this.
const MAX_BYTES: u64 = 512 * 1024;

/// Faults so far in this run (GET /api/health).
pub fn count() -> u64 { COUNT.load(Ordering::Relaxed) }

/// Say it on the console and, once `record` has named a file, write it there.
pub fn note(what: &str) {
    COUNT.fetch_add(1, Ordering::Relaxed);
    // Not eprintln!: that panics when the console has gone away, and this runs inside the panic hook.
    let _ = writeln!(std::io::stderr(), "{what}");
    let Some(file) = FILE.get() else { return };
    if std::fs::metadata(file).map_or(false, |m| m.len() > MAX_BYTES) { let _ = std::fs::rename(file, file.with_extension("log.1")); }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "{} v{} {}", crate::util::iso(crate::util::now_ms()), env!("CARGO_PKG_VERSION"), what.replace(['\r', '\n'], " "));
    }
}

/// Keep faults and panics in `file` from now on (the binary calls this once; tests don't).
pub fn record(file: PathBuf) {
    if FILE.set(file).is_err() { return; }
    std::panic::set_hook(Box::new(|p| note(&format!("PANIC in {}: {p}", std::thread::current().name().unwrap_or("a thread")))));
}
