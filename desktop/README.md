# QLX desktop shell

A native window (Tauri 2: WebView2 on Windows, WKWebView on Mac) around the QLX look server, so operators get an
application, not "Chrome on localhost".

## What it does

1. Starts the engine, the `studio-lx` binary installed next to the app as `qlx-engine` (or `QLX_ENGINE`), unless a
   network server is set (see below).
2. Waits until `http://127.0.0.1:8080/api/look` answers.
3. Shows the panel inside the window.
4. On close (window X, Cmd+Q) with an engine this shell started: asks CLOSE WINDOW / STOP ENGINE / CANCEL.
   CLOSE WINDOW leaves the engine running and the output up; the next start attaches to it. STOP ENGINE stops it,
   with a second confirm when any space is on air or has output live, or the state can't be read. A network server
   or an engine the shell only attached to: no prompt, closing never stops it. A detached engine is stopped from
   Task Manager or `taskkill /IM qlx-engine.exe`. Not tested on real hardware.

If an engine of the same version is already running on the port, the shell attaches to it. A different version on the
port is refused with a message.

The local engine's show is `show.qlx.json` in the app data folder (Windows: `%APPDATA%\io.wds.qlx.desktop`). The
first start copies `sample-show.qlx.json` (installed next to the app) there. `QLX_SHOW=<file>` runs another show. `--data=<dir>`, `QLX_DATA` or `qlx-data.txt` next to the app moves the show, `server.json` and the WebView profile to that folder (portable and shared installs).
`QLX_PORT` changes the port. Nothing is written into the install folder, so updates and uninstall never touch shows.

## Kiosk

`QLX.exe --kiosk` (or `QLX_KIOSK=1`) opens full screen, no frame. In the panel: corner KIOSK button, Ctrl+Alt+K, F11. Not kept between starts. Commands `kiosk_state`, `set_kiosk` (window only).

## Network server

The app can open a QLX on the network (the failover pair) instead of starting one on this PC. No engine runs here
then; the window is just the panel of that server.

| How | What it does |
|---|---|
| `QLX.exe --server=10.0.0.140:8080` | Opens that server, and keeps it for every later start |
| `QLX.exe --server=local` | Back to this PC's own engine (kept) |
| `QLX.exe --choose-server` (Start menu: **QLX - Choose server**) | The CONNECT page: type an address, CONNECT or THIS PC |
| `QLX_SERVER=http://10.0.0.140:8080` | That server for this run only, nothing kept |

From inside the app: SETTINGS > SYSTEM > SETUP > **SERVER** (`public/look/settings.js`) shows the server in use and
takes an address with CONNECT (checks the server answers like a QLX, shows its version, and only restarts the app after RESTART is pressed; CANCEL keeps nothing), TEST (checks the server answers and shows its version,
keeps nothing) or THIS PC. It works from the network server's own panel too; only the app's `server_info`,
`connect_server` and `test_server` commands are open to it (`src-tauri/capabilities/network-server.json`).

The choice is kept in `server.json` in the app config folder (Windows: `%APPDATA%\io.wds.qlx.desktop`). If the kept
server doesn't answer like a QLX (a TCP connect plus `/api/about`, about 3 s per try) at start, the CONNECT page opens with the error, a big USE THIS PC button and RETRY. CONNECT refuses an address that isn't a QLX (HTTP errors such as 502/503/504 count as not a QLX); a different version only warns. While a network server is open, the shell re-checks it every 4 s; after 2 failures a SERVER DOWN overlay (USE THIS PC, RETRY, CHANGE SERVER) covers the window, and goes away on its own when the server answers again.

**Reset (stuck on a dead server):** `QLX.exe --server=local`, or `QLX.exe --choose-server`, or delete `server.json` in `%APPDATA%\io.wds.qlx.desktop`. `QLX_SERVER` overrides the kept server for one run.
Use the server's `http://` address (port 8080): an HTTPS port has a certificate the webview doesn't trust until the
QLX CA is installed on this PC. A paired server: point at the address that leads, or at either copy.

## Window

- Minimum 1280 x 720 (logical px), lowered to the monitor's work area on a smaller screen.
- Size, position and maximized state are saved on close and restored at start. First run opens maximized. To start
  fresh, delete `.window-state.json` in the app config folder.
- `QLX_ZOOM` (0.5 to 3.0) sets the WebView zoom when Windows display scaling leaves the panel too small.

## Build and run (from the repo root)

```powershell
cargo build --release -p studio-lx
cd desktop
npm ci
npm run tauri -- build --no-bundle      # desktop\src-tauri\target\release\QLX.exe
# Dev run: the shell finds ..\target\{debug,release}\studio-lx.exe and test\fixtures\sample-show.qlx.json itself
npm run tauri dev
```

`desktop/` is its own Cargo workspace (it is excluded from the root one) so `cargo build --workspace` never needs
WebView or GTK libraries. Keep its version equal to `crates/studio-lx` (the shell refuses an engine of another
version; CI checks it).
