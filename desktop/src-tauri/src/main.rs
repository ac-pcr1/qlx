// QLX desktop shell — native window (WKWebView / WebView2) around the local look server.
// Spawns the engine (the `studio-lx` binary, installed as `qlx-engine` next to this app, or QLX_ENGINE) as a child,
// then loads the panel. The engine's show lives in the app data folder (seeded from `sample-show.qlx.json` next to
// the app, or QLX_SHOW to use another file), never in the install folder.
// Or, with a server set (Dec 15), opens the panel of a QLX on the network (the failover pair at .140) and starts
// no engine here: `QLX.exe --server=http://10.0.0.140:8080` (kept for later starts), `--server=local` (back to
// this PC), `--choose-server` (the CONNECT page), or QLX_SERVER for one run. Kept in <app config>/server.json.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

mod close_policy;

use tauri::webview::{DownloadEvent, NewWindowResponse};
use tauri::{AppHandle, LogicalSize, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

struct EngineState(Mutex<Option<Child>>);
// Set only by STOP ENGINE: the engine is killed at exit. Any other exit leaves it running (output stays up).
static STOP_ENGINE_AT_EXIT: AtomicBool = AtomicBool::new(false);
// A close dialog is open: further close requests are ignored.
static CLOSE_DIALOG_OPEN: AtomicBool = AtomicBool::new(false);
// What the CONNECT page shows: the server in use or tried, and why it is showing (no answer, bad address).
#[derive(Default, Clone, serde::Serialize)]
struct ServerInfo {
  server: Option<String>,
  error: Option<String>,
  // The last network server that answered, kept even after THIS PC is chosen: the CONNECT page prefills it.
  last: Option<String>,
  // This PC has an engine to start (so THIS PC will work).
  local: bool,
  version: &'static str,
}
struct ServerState(Mutex<ServerInfo>);

const SERVER_FILE: &str = "server.json";
const CONNECT_PAGE: &str = "server.html";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

const DEFAULT_PORT: u16 = 8080;
const SHOW_FILE: &str = "show.qlx.json";
const SAMPLE_SHOW: &str = "sample-show.qlx.json";
const SHELL_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAIN_WINDOW: &str = "main";
// Window floor (logical px). Matches tauri.conf.json minWidth / minHeight; lowered to the monitor's work area
// when the monitor is smaller (1366x768 at 125 % is 1093x614 logical).
const MIN_W: f64 = 1280.0;
const MIN_H: f64 = 720.0;
// QLX_ZOOM: optional WebView zoom override (0.5 to 3.0) for a WebView2 / WKWebView that renders too small.
const ZOOM_RANGE: (f64, f64) = (0.5, 3.0);
// Only web links leave the app; file:, javascript: and the like are dropped.
const BROWSER_SCHEMES: [&str; 2] = ["http", "https"];

// The webview drops target="_blank" links (Help > PRINT CHEAT SHEET) unless the shell handles them.
fn open_in_browser(url: &url::Url) {
  if !BROWSER_SCHEMES.contains(&url.scheme()) {
    return;
  }
  #[cfg(target_os = "windows")]
  let result = Command::new("explorer").arg(url.as_str()).spawn();
  #[cfg(target_os = "macos")]
  let result = Command::new("open").arg(url.as_str()).spawn();
  #[cfg(not(any(target_os = "windows", target_os = "macos")))]
  let result = Command::new("xdg-open").arg(url.as_str()).spawn();
  if let Err(e) = result {
    eprintln!("QLX: could not open {url} in the browser: {e}");
  }
}

// A finished download (CSV, JSON export) is shown selected in Explorer / Finder.
fn reveal_in_file_manager(path: &Path) {
  #[cfg(target_os = "windows")]
  let result = {
    use std::os::windows::process::CommandExt;
    Command::new("explorer")
      .raw_arg(format!("/select,\"{}\"", path.display()))
      .spawn()
  };
  #[cfg(target_os = "macos")]
  let result = Command::new("open").arg("-R").arg(path).spawn();
  #[cfg(not(any(target_os = "windows", target_os = "macos")))]
  let result = match path.parent() {
    Some(dir) => Command::new("xdg-open").arg(dir).spawn(),
    None => return,
  };
  if let Err(e) = result {
    eprintln!("QLX: could not show {}: {e}", path.display());
  }
}

// Data folder override: --data=<dir>, QLX_DATA, or the first line of qlx-data.txt next to this exe (a relative path
// is taken from the exe's folder). Set: the show, server.json and the WebView profile live there instead of the user's
// AppData. The portable zip ships qlx-data.txt = ".\\data"; an all-users install can point it at a shared folder.
const DATA_FILE: &str = "qlx-data.txt";

fn data_override_from(arg: Option<String>, env: Option<String>, exe_dir: Option<&Path>) -> Option<PathBuf> {
  let pick = |s: String| Some(s.trim().to_string()).filter(|s| !s.is_empty());
  if let Some(v) = arg.and_then(pick) {
    return Some(PathBuf::from(v));
  }
  if let Some(v) = env.and_then(pick) {
    return Some(PathBuf::from(v));
  }
  let dir = exe_dir?;
  let text = std::fs::read_to_string(dir.join(DATA_FILE)).ok()?;
  let line = text.trim_start_matches('\u{feff}').lines().next().map(|l| l.trim().to_string()).filter(|l| !l.is_empty())?;
  let p = PathBuf::from(line);
  Some(if p.is_absolute() { p } else { dir.join(p) })
}

fn data_override() -> Option<PathBuf> {
  let args: Vec<String> = std::env::args().collect();
  let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf()));
  data_override_from(arg_value(&args, "--data"), std::env::var("QLX_DATA").ok(), exe_dir.as_deref())
}

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
  match data_override() {
    Some(d) => Ok(d),
    None => app.path().app_data_dir().map_err(|e| format!("No app data folder: {e}")),
  }
}

fn config_dir(app: &AppHandle) -> Option<PathBuf> {
  data_override().or_else(|| app.path().app_config_dir().ok())
}

fn engine_candidates(app: &AppHandle) -> Vec<PathBuf> {
  let mut out = Vec::new();
  if let Ok(p) = std::env::var("QLX_ENGINE") {
    out.push(PathBuf::from(p));
  }
  if let Ok(exe) = std::env::current_exe() {
    if let Some(dir) = exe.parent() {
      // Prefer the sibling engine shipped next to this shell. QLX.exe is this shell, never the engine.
      out.push(dir.join("qlx-engine.exe"));
      out.push(dir.join("qlx-engine"));
      // Dev: a cargo build of the engine in the repo's target folder (desktop/src-tauri/target/<profile> -> ../../../../target).
      for t in ["debug", "release"] {
        out.push(dir.join(format!("../../../../target/{t}/studio-lx.exe")));
        out.push(dir.join(format!("../../../../target/{t}/studio-lx")));
      }
    }
  }
  if let Ok(res) = app.path().resource_dir() {
    out.push(res.join("qlx-engine.exe"));
    out.push(res.join("qlx-engine"));
  }
  out
}

fn resolve_engine(app: &AppHandle) -> Result<PathBuf, String> {
  for p in engine_candidates(app) {
    if p.is_file() {
      return Ok(p);
    }
  }
  Err(
    "QLX engine not found. Place qlx-engine next to this app, or set QLX_ENGINE to the studio-lx binary."
      .into(),
  )
}

fn http_get(port: u16, path: &str, tries: u32) -> Option<String> {
  http_get_host("127.0.0.1", port, path, tries)
}

fn http_get_host(host: &str, port: u16, path: &str, tries: u32) -> Option<String> {
  http_fetch(host, port, path, tries).map(|(_, body)| body)
}

// GET returning (status code, body). A gateway error page (502, 503, 504) comes back as its status, not as a QLX.
fn http_fetch(host: &str, port: u16, path: &str, tries: u32) -> Option<(u16, String)> {
  let req = format!("GET {path} HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n");
  for _ in 0..tries {
    let conn = (host, port)
      .to_socket_addrs()
      .ok()
      .and_then(|a| a.into_iter().find_map(|a| TcpStream::connect_timeout(&a, CONNECT_TIMEOUT).ok()));
    if let Some(mut s) = conn {
      let _ = s.set_read_timeout(Some(Duration::from_millis(1500)));
      let _ = s.set_write_timeout(Some(Duration::from_millis(400)));
      if s.write_all(req.as_bytes()).is_ok() {
        let mut buf = Vec::new();
        if s.read_to_end(&mut buf).is_ok() {
          let raw = String::from_utf8_lossy(&buf);
          let status = raw.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0);
          if let Some(idx) = raw.find("\r\n\r\n") {
            return Some((status, raw[idx + 4..].to_string()));
          }
          if let Some(idx) = raw.find("\n\n") {
            return Some((status, raw[idx + 2..].to_string()));
          }
        }
      }
    }
    thread::sleep(Duration::from_millis(250));
  }
  None
}

fn wait_for_http(port: u16, tries: u32) -> bool {
  http_get(port, "/api/look", tries).is_some()
}

fn about_version(port: u16) -> Option<String> {
  let body = http_get(port, "/api/about", 4)?;
  let v: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
  v.get("version")
    .and_then(|x| x.as_str())
    .map(|s| s.to_string())
}

fn attach_or_reject_existing(port: u16) -> Result<bool, String> {
  if !wait_for_http(port, 2) {
    return Ok(false);
  }
  match about_version(port) {
    Some(ver) if ver == SHELL_VERSION => Ok(true),
    Some(ver) => Err(format!(
      "Another QLX (version {ver}) is already answering on http://127.0.0.1:{port}/. \
Quit that process (or free the port), then start this shell again. \
This shell expects version {SHELL_VERSION}."
    )),
    None => Err(format!(
      "Something is already answering on http://127.0.0.1:{port}/ but it is not a matching QLX engine. \
Quit whatever owns that port, then start this shell again."
    )),
  }
}

// The show file the local engine runs: QLX_SHOW, else <app data>/show.qlx.json, seeded from the sample show shipped
// next to the app on first start. The engine needs an existing file; it never writes into the install folder.
fn resolve_show(app: &AppHandle) -> Result<PathBuf, String> {
  if let Some(p) = std::env::var_os("QLX_SHOW").filter(|p| !p.is_empty()) {
    return Ok(PathBuf::from(p));
  }
  let dir = data_dir(app)?;
  let show = dir.join(SHOW_FILE);
  if show.is_file() {
    return Ok(show);
  }
  let mut seeds: Vec<PathBuf> = Vec::new();
  if let Ok(exe) = std::env::current_exe() {
    if let Some(d) = exe.parent() {
      seeds.push(d.join(SAMPLE_SHOW));
      seeds.push(d.join("../../../../test/fixtures").join(SAMPLE_SHOW)); // dev: repo checkout
    }
  }
  if let Ok(res) = app.path().resource_dir() {
    seeds.push(res.join(SAMPLE_SHOW));
  }
  let seed = seeds.into_iter().find(|p| p.is_file()).ok_or_else(|| {
    format!("No show to start with: {SAMPLE_SHOW} is not next to this app. Set QLX_SHOW to a show file.")
  })?;
  std::fs::create_dir_all(&dir).map_err(|e| format!("Can't create {}: {e}", dir.display()))?;
  std::fs::copy(&seed, &show).map_err(|e| format!("Can't copy {} to {}: {e}", seed.display(), show.display()))?;
  Ok(show)
}

fn spawn_engine(path: &Path, show: &Path, port: u16) -> Result<Child, String> {
  let mut cmd = Command::new(path);
  cmd
    .arg(format!("--show={}", show.display()))
    .arg(format!("--port={port}"))
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
  #[cfg(target_os = "windows")]
  {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashes up for the engine
  }
  cmd.spawn().map_err(|e| format!("Could not start engine {}: {e}", path.display()))
}

// ---- close confirm (Dec 17) ----

fn engine_port() -> u16 {
  std::env::var("QLX_PORT").ok().and_then(|s| s.parse().ok()).unwrap_or(DEFAULT_PORT)
}

// This shell started the engine (not a network server, not an engine it attached to).
fn owns_engine(app: &AppHandle) -> bool {
  app.try_state::<EngineState>().map_or(false, |s| s.0.lock().map_or(false, |g| g.is_some()))
}

fn label_of(r: MessageDialogResult) -> String {
  match r {
    MessageDialogResult::Custom(s) => s,
    MessageDialogResult::Yes => "YES".into(),
    MessageDialogResult::No => "NO".into(),
    MessageDialogResult::Ok => "OK".into(),
    MessageDialogResult::Cancel => "CANCEL".into(),
  }
}

fn stop_and_exit(app: &AppHandle) {
  STOP_ENGINE_AT_EXIT.store(true, Ordering::SeqCst);
  app.exit(0);
}

// Window X (or quit) with an engine this shell started: CLOSE WINDOW leaves the engine running, STOP ENGINE stops it
// (second confirm when anything is live or the state can't be read), CANCEL stays. Dialog buttons are native.
fn confirm_close(app: &AppHandle) {
  if CLOSE_DIALOG_OPEN.swap(true, Ordering::SeqCst) {
    return;
  }
  let a = app.clone();
  app
    .dialog()
    .message(close_policy::ASK)
    .title(close_policy::TITLE)
    .buttons(MessageDialogButtons::YesNoCancelCustom(
      close_policy::CLOSE_WINDOW.into(),
      close_policy::STOP_ENGINE.into(),
      close_policy::CANCEL.into(),
    ))
    .show_with_result(move |r| match close_policy::choice_from(&label_of(r)) {
      close_policy::Choice::CloseWindow => a.exit(0),
      close_policy::Choice::Cancel => CLOSE_DIALOG_OPEN.store(false, Ordering::SeqCst),
      close_policy::Choice::StopEngine => {
        // /api/look is read off the dialog thread's callback; a dead engine answers nothing (state unknown).
        let b = a.clone();
        thread::spawn(move || {
          let body = http_get(engine_port(), "/api/look", 2);
          match close_policy::stop_warning(body.and_then(|t| close_policy::live_reasons(&t))) {
            None => stop_and_exit(&b),
            Some(warn) => {
              let c = b.clone();
              b.dialog()
                .message(warn)
                .title(close_policy::STOP_ENGINE)
                .buttons(MessageDialogButtons::OkCancelCustom(
                  close_policy::STOP_ENGINE.into(),
                  close_policy::CANCEL.into(),
                ))
                .show_with_result(move |r| {
                  let l = label_of(r);
                  if l == close_policy::STOP_ENGINE || l == "OK" {
                    stop_and_exit(&c);
                  } else {
                    CLOSE_DIALOG_OPEN.store(false, Ordering::SeqCst);
                  }
                });
            }
          }
        });
      }
    });
}

// Window floor that fits the monitor: never larger than its work area.
fn min_size_for(work_w: f64, work_h: f64) -> (f64, f64) {
  let w = if work_w > 0.0 { MIN_W.min(work_w) } else { MIN_W };
  let h = if work_h > 0.0 { MIN_H.min(work_h) } else { MIN_H };
  (w, h)
}

// QLX_ZOOM=1.25 -> Some(1.25). Blank, unparsable or out of range -> None (no zoom change).
fn zoom_from(raw: Option<&str>) -> Option<f64> {
  let z: f64 = raw?.trim().parse().ok()?;
  (z.is_finite() && z >= ZOOM_RANGE.0 && z <= ZOOM_RANGE.1).then_some(z)
}

// Size, position and maximized state are restored by tauri-plugin-window-state. With no saved state (first
// run), the window opens maximized. The minimum size is clamped to the monitor so the window always fits.
fn apply_window_guardrails(win: &WebviewWindow, first_run: bool) {
  let scale = win.scale_factor().unwrap_or(1.0);
  if let Ok(Some(monitor)) = win.current_monitor() {
    let area = monitor.work_area();
    let ms = monitor.scale_factor();
    let (w, h) = min_size_for(area.size.width as f64 / ms, area.size.height as f64 / ms);
    if let Err(e) = win.set_min_size(Some(LogicalSize::new(w, h))) {
      eprintln!("QLX: could not set the minimum window size: {e}");
    }
  }
  if first_run {
    if let Err(e) = win.maximize() {
      eprintln!("QLX: could not maximize the window: {e}");
    }
  }
  let zoom = zoom_from(std::env::var("QLX_ZOOM").ok().as_deref());
  eprintln!("QLX: window scale factor {scale}, webview zoom {}", zoom.map_or("default".into(), |z| z.to_string()));
  if let Some(z) = zoom {
    if let Err(e) = win.set_zoom(z) {
      eprintln!("QLX: could not set webview zoom {z}: {e}");
    }
  }
}


// ---- remote server (Dec 15) ----

// A server address as typed: "10.0.0.140:8080", "http://qlx-b:8080/", "https://..." -> "http://10.0.0.140:8080/".
// Blank or "local" -> None (this PC's own engine).
fn normalize_server(raw: &str) -> Result<Option<String>, String> {
  let t = raw.trim();
  if t.is_empty() || t.eq_ignore_ascii_case("local") {
    return Ok(None);
  }
  let with_scheme = if t.contains("://") { t.to_string() } else { format!("http://{t}") };
  let u: url::Url = with_scheme.parse().map_err(|_| format!("NOT AN ADDRESS: {t}"))?;
  if !BROWSER_SCHEMES.contains(&u.scheme()) {
    return Err(format!("USE http:// OR https://: {t}"));
  }
  let host = u.host_str().filter(|h| !h.is_empty()).ok_or_else(|| format!("NO HOST: {t}"))?;
  let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
  let host = if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
  Ok(Some(format!("{}://{host}{port}/", u.scheme())))
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
  let eq = format!("{name}=");
  let mut it = args.iter();
  while let Some(a) = it.next() {
    if let Some(v) = a.strip_prefix(&eq) {
      return Some(v.to_string());
    }
    if a == name {
      return it.next().cloned().or(Some(String::new()));
    }
  }
  None
}

fn read_saved_server(dir: &Path) -> Option<String> {
  let raw = std::fs::read_to_string(dir.join(SERVER_FILE)).ok()?;
  let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
  normalize_server(v.get("server")?.as_str()?).ok().flatten()
}

fn read_last_server(dir: &Path) -> Option<String> {
  let raw = std::fs::read_to_string(dir.join(SERVER_FILE)).ok()?;
  let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
  normalize_server(v.get("last")?.as_str()?).ok().flatten()
}

// Keeps the choice, and the last network server that was chosen (a later THIS PC leaves `last` as it was).
fn save_server(dir: &Path, server: Option<&str>) -> Result<(), String> {
  std::fs::create_dir_all(dir).map_err(|e| format!("CAN'T SAVE THE SERVER: {e}"))?;
  let last = server.map(String::from).or_else(|| read_last_server(dir));
  let body = serde_json::json!({ "server": server.unwrap_or("local"), "last": last });
  std::fs::write(dir.join(SERVER_FILE), format!("{body:#}\n")).map_err(|e| format!("CAN'T SAVE THE SERVER: {e}"))
}

// Something answers on the server's host and port (a TCP connect, any of its addresses, 3 s each).
fn server_answers(server: &str) -> bool {
  let Ok(u) = server.parse::<url::Url>() else { return false };
  let (Some(host), Some(port)) = (u.host_str(), u.port_or_known_default()) else { return false };
  let host = host.trim_start_matches('[').trim_end_matches(']');
  match (host, port).to_socket_addrs() {
    Ok(addrs) => addrs.into_iter().any(|a| TcpStream::connect_timeout(&a, CONNECT_TIMEOUT).is_ok()),
    Err(_) => false,
  }
}

// TEST: the server's QLX version, so the panel can show it against this app's. An https server only gets the
// TCP check (its certificate isn't trusted by the webview until the QLX CA is installed, and neither by this).
fn probe_server(server: &str) -> Result<String, String> {
  if !server_answers(server) {
    return Err(format!("NO ANSWER FROM {server}"));
  }
  let u: url::Url = server.parse().map_err(|_| format!("NOT AN ADDRESS: {server}"))?;
  if u.scheme() != "http" {
    return Ok("ANSWERS".into());
  }
  let host = u.host_str().unwrap_or_default().trim_start_matches('[').trim_end_matches(']').to_string();
  let port = u.port_or_known_default().unwrap_or(DEFAULT_PORT);
  let (status, body) = http_fetch(&host, port, "/api/about", 2).ok_or_else(|| format!("NOT A QLX: {server}"))?;
  if !(200..300).contains(&status) {
    return Err(format!("ERROR {status} FROM {server}"));
  }
  let v: serde_json::Value = serde_json::from_str(body.trim()).map_err(|_| format!("NOT A QLX: {server}"))?;
  v.get("version").and_then(|x| x.as_str()).map(|s| s.to_string()).ok_or_else(|| format!("NOT A QLX: {server}"))
}

// TEST without keeping: "10.0.0.140:8080" -> the server's version. Blank or "local" -> this PC's own engine.
#[tauri::command]
async fn test_server(server: String) -> Result<String, String> {
  match normalize_server(&server)? {
    Some(url) => probe_server(&url),
    None => about_version(DEFAULT_PORT).ok_or_else(|| "THIS PC'S ENGINE DOESN'T ANSWER".to_string()),
  }
}

#[tauri::command]
fn server_info(state: tauri::State<ServerState>) -> ServerInfo {
  state.0.lock().map(|s| s.clone()).unwrap_or_default()
}

// SAVE FILE: the OS save dialog; the page picks nothing but the suggested name and the text. The file is written here
// (this PC), never by the page, so only a place the person chose gets a file. Returns the full path written, or None
// when the dialog is cancelled. Local pages only (capabilities/default.json), not a server on the network.
#[tauri::command]
async fn save_file(app: AppHandle, name: String, body: String) -> Result<Option<String>, String> {
  let name = Path::new(&name).file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
  let mut dialog = app.dialog().file().set_file_name(&name);
  if let Some(dir) = app.path().document_dir().ok() {
    dialog = dialog.set_directory(dir);
  }
  if let Some(ext) = Path::new(&name).extension().and_then(|e| e.to_str()) {
    dialog = dialog.add_filter(ext.to_uppercase(), &[ext]);
  }
  let Some(picked) = dialog.blocking_save_file() else { return Ok(None) };
  let path = picked.into_path().map_err(|e| e.to_string())?;
  std::fs::write(&path, body).map_err(|e| format!("{}: {e}", path.display()))?;
  Ok(Some(path.display().to_string()))
}

// KIOSK: the window full screen with no frame, and back. Window only; nothing is kept, so the next start opens
// normally unless it is started with --kiosk (or QLX_KIOSK=1).
fn kiosk_requested(args: &[String], env: Option<&str>) -> bool {
  args.iter().skip(1).any(|a| a == "--kiosk") || matches!(env.map(str::trim), Some("1") | Some("true"))
}

#[tauri::command]
fn kiosk_state(app: AppHandle) -> bool {
  app.get_webview_window(MAIN_WINDOW).and_then(|w| w.is_fullscreen().ok()).unwrap_or(false)
}

#[tauri::command]
fn set_kiosk(app: AppHandle, on: bool) -> Result<bool, String> {
  let win = app.get_webview_window(MAIN_WINDOW).ok_or("NO WINDOW")?;
  win.set_fullscreen(on).map_err(|e| e.to_string())?;
  Ok(on)
}

// CONNECT: check it answers like a QLX, keep it, and start again on it. "local" goes back to this PC's engine.
#[tauri::command]
async fn connect_server(app: AppHandle, server: String) -> Result<(), String> {
  let target = normalize_server(&server)?;
  if let Some(url) = &target {
    // Refuse a server that isn't a QLX. A different version is the caller's call: the panel shows both versions
    // and asks before it gets here.
    probe_server(url)?;
  }
  let dir = config_dir(&app).ok_or("No config folder")?;
  save_server(&dir, target.as_deref())?;
  app.restart();
}

// CHANGE SERVER: from the recovery overlay (or anywhere) to the CONNECT page.
#[tauri::command]
fn choose_server(app: AppHandle) -> Result<(), String> {
  let win = app.get_webview_window(MAIN_WINDOW).ok_or("NO WINDOW")?;
  #[cfg(target_os = "windows")]
  let base = "http://tauri.localhost/";
  #[cfg(not(target_os = "windows"))]
  let base = "tauri://localhost/";
  let url: url::Url = format!("{base}{CONNECT_PAGE}").parse().map_err(|e: url::ParseError| e.to_string())?;
  win.navigate(url).map_err(|e| e.to_string())
}

// The recovery overlay, drawn over whatever the window shows (the panel, or the server's raw 502 page). Idempotent.
fn overlay_js(addr: &str, why: &str, local: bool) -> String {
  let (a, w) = (serde_json::to_string(addr).unwrap(), serde_json::to_string(why).unwrap());
  format!(
    r#"(function(){{var A={a},W={w},L={local};var d=document.getElementById('qlx-down');
if(d){{d.querySelector('.why').textContent=W;return;}}
var T=window.__TAURI_INTERNALS__;d=document.createElement('div');d.id='qlx-down';
d.style.cssText='position:fixed;inset:0;z-index:2147483647;background:#0b0f14;color:#e8eef7;font-family:Segoe UI,system-ui,sans-serif;display:grid;place-items:center';
d.innerHTML='<div style="width:min(560px,92%)"><div style="font-size:1.3rem;letter-spacing:.1em;font-weight:600">SERVER DOWN</div><div class="addr" style="margin-top:.6rem;opacity:.7"></div><div class="why" style="margin:.8rem 0 1.2rem;color:#ff8a7a"></div><div style="display:flex;gap:.6rem;flex-wrap:wrap"></div></div>';
d.querySelector('.addr').textContent=A;d.querySelector('.why').textContent=W;
var row=d.querySelector('div div:last-child');
function B(t,big,f){{var b=document.createElement('button');b.textContent=t;b.style.cssText='font:inherit;font-weight:600;letter-spacing:.08em;padding:.8rem 1.2rem;border-radius:4px;border:1px solid #2a3542;background:'+(big?'#2b6fd6':'#1b2430')+';color:inherit;cursor:pointer;'+(big?'font-size:1.25rem;padding:1rem 1.6rem;flex:1 1 100%':'');b.onclick=f;row.appendChild(b);return b;}}
var u=B(L?'USE THIS PC':'NO ENGINE ON THIS PC',true,function(){{T.invoke('connect_server',{{server:'local'}}).catch(function(e){{d.querySelector('.why').textContent=String(e);}});}});if(!L)u.disabled=true;
B('RETRY',false,function(){{d.querySelector('.why').textContent='CHECKING…';T.invoke('test_server',{{server:A}}).then(function(){{location.reload();}},function(e){{d.querySelector('.why').textContent=String(e);}});}});
B('CHANGE SERVER',false,function(){{T.invoke('choose_server');}});
document.documentElement.appendChild(d);}})();"#
  )
}

const OVERLAY_OFF_JS: &str = "var d=document.getElementById('qlx-down');if(d){d.remove();location.reload();}";
const WATCH_EVERY: Duration = Duration::from_secs(4);
const WATCH_FAILS: u32 = 2;

// While the window shows a network server: if it stops answering like a QLX (goes away, or a gateway starts
// returning 502/503/504), cover the window with the recovery overlay; when it answers again, remove it and reload.
fn spawn_watchdog(app: AppHandle, server: String) {
  thread::spawn(move || {
    let mut fails = 0u32;
    let mut shown = false;
    loop {
      thread::sleep(WATCH_EVERY);
      let Some(win) = app.get_webview_window(MAIN_WINDOW) else { return };
      match probe_server(&server) {
        Ok(_) => {
          fails = 0;
          if shown {
            shown = false;
            let _ = win.eval(OVERLAY_OFF_JS);
          }
        }
        Err(why) => {
          fails += 1;
          if fails >= WATCH_FAILS {
            shown = true;
            let local = app.state::<ServerState>().0.lock().map(|s| s.local).unwrap_or(false);
            let _ = win.eval(&overlay_js(server.trim_end_matches('/'), &why, local));
          }
        }
      }
    }
  });
}

fn main() {
  tauri::Builder::default()
    .plugin(tauri_plugin_dialog::init())
    .on_window_event(|window, event| {
      if let WindowEvent::CloseRequested { api, .. } = event {
        let app = window.app_handle();
        if window.label() == MAIN_WINDOW && owns_engine(app) {
          api.prevent_close();
          confirm_close(app);
        }
      }
    })
    .plugin(
      tauri_plugin_window_state::Builder::default()
        .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
        .build(),
    )
    .plugin(tauri_plugin_dialog::init())
    .manage(EngineState(Mutex::new(None)))
    .manage(ServerState(Mutex::new(ServerInfo { version: SHELL_VERSION, ..Default::default() })))
    .invoke_handler(tauri::generate_handler![server_info, connect_server, test_server, choose_server, save_file, kiosk_state, set_kiosk])
    .setup(|app| {
      let handle = app.handle().clone();
      let port: u16 = std::env::var("QLX_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_PORT);

      // Which server: --server=<url> (kept), QLX_SERVER (this run only), else the kept one, else this PC.
      let args: Vec<String> = std::env::args().collect();
      let config_dir = config_dir(&handle);
      let mut problem: Option<String> = None;
      if let Some(v) = arg_value(&args, "--server") {
        match normalize_server(&v) {
          Ok(t) => {
            if let Some(dir) = &config_dir {
              if let Err(e) = save_server(dir, t.as_deref()) {
                problem = Some(e);
              }
            }
          }
          Err(e) => problem = Some(e),
        }
      }
      let remote = match std::env::var("QLX_SERVER").ok().filter(|s| !s.trim().is_empty()) {
        Some(v) => normalize_server(&v).unwrap_or_else(|e| {
          problem = Some(e);
          None
        }),
        None => config_dir.as_deref().and_then(read_saved_server),
      };
      let mut connect_page = args.iter().any(|a| a == "--choose-server") || problem.is_some();
      if let Some(url) = &remote {
        // Not just a TCP connect: a machine that accepts the connection but isn't a QLX would leave a blank window.
        if !connect_page {
          if let Err(e) = probe_server(url) {
            problem = Some(e);
            connect_page = true;
          }
        }
      }
      if let Ok(mut s) = handle.state::<ServerState>().0.lock() {
        s.server = remote.clone();
        s.error = problem.clone();
        s.last = config_dir.as_deref().and_then(read_last_server).or_else(|| remote.clone());
        s.local = resolve_engine(&handle).is_ok();
      }

      // Attach only when an already-running engine matches this shell's version.
      // Otherwise always prefer spawning the sibling qlx-engine next to this app.
      // A network server (or the CONNECT page) starts no engine here.
      let attached = remote.is_some() || connect_page || attach_or_reject_existing(port)?;
      if !attached {
        let engine = resolve_engine(&handle)?;
        let show = resolve_show(&handle)?;
        let child = spawn_engine(&engine, &show, port)?;
        *handle.state::<EngineState>().0.lock().unwrap() = Some(child);
        if !wait_for_http(port, 80) {
          return Err(
            format!("QLX engine started but did not answer on http://127.0.0.1:{port}/").into(),
          );
        }
        if let Some(ver) = about_version(port) {
          if ver != SHELL_VERSION {
            return Err(
              format!(
                "The engine reported version {ver}, but this shell is {SHELL_VERSION}."
              )
              .into(),
            );
          }
        }
      }

      let url: url::Url = match &remote {
        Some(r) => r.parse()?,
        None => format!("http://127.0.0.1:{port}/").parse()?,
      };
      // The main window is "create": false in tauri.conf.json so the link and download handlers can be attached here.
      let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN_WINDOW)
        .ok_or("tauri.conf.json has no main window")?
        .clone();
      if connect_page {
        config.url = WebviewUrl::App(PathBuf::from(CONNECT_PAGE));
      }
      let downloads_dir = app.path().download_dir().ok();
      // No saved window state yet: first run on this machine (or the state file was removed).
      let first_run = app
        .path()
        .app_config_dir()
        .map(|dir| !dir.join(app.handle().filename()).exists())
        .unwrap_or(true);
      let mut builder = WebviewWindowBuilder::from_config(app, &config)?;
      if let Some(d) = data_override() {
        builder = builder.data_directory(d.join("webview"));
      }
      let win = builder
        .on_new_window(|target, _features| {
          open_in_browser(&target);
          NewWindowResponse::Deny
        })
        .on_download(move |_webview, event| {
          match event {
            DownloadEvent::Requested { destination, .. } => {
              if !destination.is_absolute() {
                if let (Some(dir), Some(name)) = (&downloads_dir, destination.file_name()) {
                  *destination = dir.join(name);
                }
              }
            }
            DownloadEvent::Finished { path: Some(path), success: true, .. } => {
              reveal_in_file_manager(&path);
            }
            _ => {}
          }
          true
        })
        .build()?;
      apply_window_guardrails(&win, first_run);
      if kiosk_requested(&args, std::env::var("QLX_KIOSK").ok().as_deref()) {
        if let Err(e) = win.set_fullscreen(true) {
          eprintln!("QLX: could not enter kiosk mode: {e}");
        }
      }
      if !connect_page {
        win.navigate(url)?;
        if let Some(r) = &remote {
          spawn_watchdog(handle.clone(), r.clone());
        }
      }
      Ok(())
    })
    .build(tauri::generate_context!())
    .expect("QLX desktop failed to start")
    .run(|app, event| {
      // Quit without a window close (Cmd+Q, last window gone): same confirm. Explicit app.exit(code) passes through.
      if let RunEvent::ExitRequested { api, code: None, .. } = &event {
        if owns_engine(app) {
          api.prevent_exit();
          confirm_close(app);
        }
      }
      if let RunEvent::Exit = event {
        if !STOP_ENGINE_AT_EXIT.load(Ordering::SeqCst) {
          return; // engine keeps running; the next start attaches to it
        }
        if let Some(state) = app.try_state::<EngineState>() {
          if let Ok(mut guard) = state.0.lock() {
            if let Some(mut child) = guard.take() {
              let _ = child.kill();
              let _ = child.wait();
            }
          }
        }
      }
    });
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn min_size_is_1280_by_720_on_a_large_monitor() {
    assert_eq!(min_size_for(2560.0, 1400.0), (1280.0, 720.0));
  }

  #[test]
  fn min_size_fits_a_small_monitor() {
    assert_eq!(min_size_for(1093.0, 614.0), (1093.0, 614.0));
    assert_eq!(min_size_for(0.0, 0.0), (1280.0, 720.0));
  }

  #[test]
  fn zoom_accepts_only_a_sane_factor() {
    assert_eq!(zoom_from(Some("1.25")), Some(1.25));
    assert_eq!(zoom_from(Some(" 2 ")), Some(2.0));
    for bad in [None, Some(""), Some("abc"), Some("0.2"), Some("4"), Some("NaN")] {
      assert_eq!(zoom_from(bad), None, "{bad:?}");
    }
  }

  #[test]
  fn server_addresses_are_normalized() {
    assert_eq!(normalize_server("10.0.0.140:8080").unwrap(), Some("http://10.0.0.140:8080/".into()));
    assert_eq!(normalize_server(" http://qlx-b:8080/look/ ").unwrap(), Some("http://qlx-b:8080/".into()));
    assert_eq!(normalize_server("https://qlx.example").unwrap(), Some("https://qlx.example/".into()));
    assert_eq!(normalize_server("local").unwrap(), None);
    assert_eq!(normalize_server("").unwrap(), None);
    assert!(normalize_server("file:///c:/x").is_err());
    assert!(normalize_server("http://").is_err());
  }

  #[test]
  fn kiosk_flag_and_env() {
    let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(kiosk_requested(&a(&["QLX", "--kiosk"]), None));
    assert!(kiosk_requested(&a(&["QLX"]), Some("1")));
    assert!(!kiosk_requested(&a(&["QLX", "--server=local"]), None));
    assert!(!kiosk_requested(&a(&["QLX"]), Some("0")));
  }

  #[test]
  fn server_args_take_both_forms() {
    let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(arg_value(&a(&["QLX", "--server=10.0.0.140:8080"]), "--server"), Some("10.0.0.140:8080".into()));
    assert_eq!(arg_value(&a(&["QLX", "--server", "local"]), "--server"), Some("local".into()));
    assert_eq!(arg_value(&a(&["QLX"]), "--server"), None);
  }

  #[test]
  fn an_unreachable_server_fails_the_test() {
    // port 1 on loopback: nothing listens
    let e = probe_server("http://127.0.0.1:1/").unwrap_err();
    assert!(e.starts_with("NO ANSWER FROM"), "{e}");
  }

  #[test]
  fn a_listener_that_is_not_a_qlx_fails_the_test() {
    // Accepts the connection, answers HTML: the old TCP-only check passed this and left a blank window.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    thread::spawn(move || {
      for s in l.incoming().flatten().take(4) {
        let mut s = s;
        let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\n<html>router</html>");
      }
    });
    let e = probe_server(&format!("http://127.0.0.1:{port}/")).unwrap_err();
    assert!(e.starts_with("NOT A QLX"), "{e}");
  }

  #[test]
  fn a_silent_listener_fails_without_hanging() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let t = std::time::Instant::now();
    let e = probe_server(&format!("http://127.0.0.1:{port}/")).unwrap_err();
    assert!(e.starts_with("NOT A QLX"), "{e}");
    assert!(t.elapsed() < Duration::from_secs(8), "{:?}", t.elapsed());
    drop(l);
  }

  #[test]
  fn a_qlx_answer_gives_its_version() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    thread::spawn(move || {
      for s in l.incoming().flatten().take(4) {
        let mut s = s;
        let mut b = [0u8; 512];
        let _ = s.read(&mut b);
        let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\n{\"version\":\"9.9.9\"}");
      }
    });
    assert_eq!(probe_server(&format!("http://127.0.0.1:{port}/")).unwrap(), "9.9.9");
  }

  fn canned(reply: &'static [u8]) -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    thread::spawn(move || {
      for s in l.incoming().flatten().take(4) {
        let mut s = s;
        let mut b = [0u8; 512];
        let _ = s.read(&mut b);
        let _ = s.write_all(reply);
      }
    });
    port
  }

  #[test]
  fn a_gateway_error_page_is_an_error_with_its_code() {
    for (reply, code) in [
      (&b"HTTP/1.1 502 Bad Gateway\r\n\r\n<h1>Server Error 502</h1>"[..], "502"),
      (&b"HTTP/1.1 503 Service Unavailable\r\n\r\n<h1>503</h1>"[..], "503"),
      (&b"HTTP/1.1 504 Gateway Timeout\r\n\r\n<h1>504</h1>"[..], "504"),
    ] {
      let port = canned(Box::leak(reply.to_vec().into_boxed_slice()));
      let e = probe_server(&format!("http://127.0.0.1:{port}/")).unwrap_err();
      assert!(e.starts_with(&format!("ERROR {code} FROM")), "{e}");
    }
  }

  #[test]
  fn a_502_that_carries_json_is_still_an_error() {
    let port = canned(b"HTTP/1.1 502 Bad Gateway\r\n\r\n{\"version\":\"0.7.0\"}");
    assert!(probe_server(&format!("http://127.0.0.1:{port}/")).unwrap_err().starts_with("ERROR 502"));
  }

  #[test]
  fn the_overlay_carries_the_address_and_reason_safely() {
    let js = overlay_js("http://x:1", "ERROR 502 FROM \"x\"</script>", true);
    assert!(js.contains("qlx-down") && js.contains("USE THIS PC") && js.contains("CHANGE SERVER") && js.contains("RETRY"));
    assert!(js.contains(r#"ERROR 502 FROM \"x\"#), "quotes are escaped");
  }

  #[test]
  fn a_kept_server_round_trips() {
    let dir = std::env::temp_dir().join(format!("qlx-shell-test-{}", std::process::id()));
    save_server(&dir, Some("http://10.0.0.140:8080/")).unwrap();
    assert_eq!(read_saved_server(&dir), Some("http://10.0.0.140:8080/".into()));
    save_server(&dir, None).unwrap();
    assert_eq!(read_saved_server(&dir), None, "local");
    assert_eq!(read_last_server(&dir), Some("http://10.0.0.140:8080/".into()), "THIS PC keeps the last server");
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn data_folder_override_order() {
    let dir = std::env::temp_dir().join(format!("qlx-data-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(data_override_from(None, None, Some(&dir)), None, "no file, no override");
    std::fs::write(dir.join(DATA_FILE), "\u{feff}.\\data\r\n").unwrap();
    assert_eq!(data_override_from(None, None, Some(&dir)), Some(dir.join(".\\data")), "relative to the exe folder");
    std::fs::write(dir.join(DATA_FILE), "\n").unwrap();
    assert_eq!(data_override_from(None, None, Some(&dir)), None, "blank file");
    std::fs::write(dir.join(DATA_FILE), "D:\\shared").unwrap();
    assert_eq!(data_override_from(None, Some("E:\\env".into()), Some(&dir)), Some(PathBuf::from("E:\\env")), "env beats file");
    assert_eq!(data_override_from(Some("F:\\arg".into()), Some("E:\\env".into()), Some(&dir)), Some(PathBuf::from("F:\\arg")), "arg beats env");
    let _ = std::fs::remove_dir_all(&dir);
  }
}
