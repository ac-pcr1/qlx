# Q-LX

Lighting controller for broadcast studios (KGO-TV and other facilities). One Rust binary (`studio-lx`) runs the look engine, the HTTP API and the operator panel, and sends DMX over the network. Built for automation playback: the board is driven by triggers, not by an operator at a desk. Editing is rare.

Rust-only successor to [`ac-pcr1/qlx-dev`](https://github.com/ac-pcr1/qlx-dev) (Node plus a Rust parity copy). History stays there; this repo starts fresh. **Until cutover, the deploy and anything on air runs from `qlx-dev` main.** See [Status](#status).

## What it does

- **Triggers in:** RossTalk (TCP 7788), contact closures / GPIO (UDP 7789), OSC (UDP 8000), HTTP. Stream Deck through Bitfocus Companion ([docs/STREAM-DECK.md](docs/STREAM-DECK.md)). Kiosk pages for fixed touch screens.
- **Output:** sACN (E1.31) and Art-Net, one sender per network card, plus USB DMX (Enttec Pro / Open DMX, one universe per adapter), each ON / BACKUP / OFF (SETTINGS > SYSTEM > OUTPUTS). Unicast targets with `--unicast`. See [docs/DMX-OUTPUT.md](docs/DMX-OUTPUT.md).
- **Looks:** layers (looks, overlays and hits, FX, programmer, manual, SAFE, grand master, blackout), timed takes, palettes, groups, talent positions, a small FX engine (wave, chase, random).
- **Command line:** Eos-style, on every page. `TAB 43` jumps to a page, autocomplete on Tab and arrows. See [docs/CLI.md](docs/CLI.md).
- **A/B pair:** two copies run the same show; the follower mirrors the leader and takes over 1.5 s after it stops answering. See [docs/FAILOVER.md](docs/FAILOVER.md).
- **Panel:** RUN (playback, stage), EDIT, SETTINGS. Served by the binary, works in any browser, over a KVM, and in the desktop app.
- **Desktop app:** Tauri shell (WebView2 on Windows, WKWebView on Mac) around the engine, or around a network server ([desktop/README.md](desktop/README.md)).
- **Service:** Windows service and systemd unit for the A/B pair ([deploy/RUNBOOK.md](deploy/RUNBOOK.md)).
- **Docker:** one 18 MB image.

## Build, run, test

Rust 1.88 or later (the locked dependencies need it).

```
cargo build --release -p studio-lx
cargo test --workspace
```

Run with a show file (the sample is `test/fixtures/sample-show.qlx.json`):

```
cargo run -p studio-lx -- --show=test/fixtures/sample-show.qlx.json
# panel: http://localhost:8080/
```

`public/` is embedded in the binary at build time (`crates/studio-lx/build.rs`). To edit the panel without rebuilding, add `--public=public`.

### Flags

| Flag | Meaning |
|---|---|
| `--show=FILE` | Show file. State and log are written beside it. Without it: `show.qlx.json` in `--data`, made empty the first time |
| `--data=DIR` | Folder for that show (default `./shows`) |
| `--seed=FILE` | First start with no show file: copy this one there |
| `--library=DIR` | Shows folder for OPEN SHOW and SAVE AS |
| `--port=8080`, `--host=0.0.0.0` | HTTP listener |
| `--public=DIR` | Serve the panel from a folder instead of the embedded copy |
| `--setup-pin=PIN`, `--setup-timeout=MIN` | PIN for SETTINGS changes, and how long an unlock lasts |
| `--recover-access=NAME` | Make NAME an Admin with a new password, print it, exit ([docs/ACCESS.md](docs/ACCESS.md)) |
| `--https-port=8443`, `--no-https`, `--cert=FILE`, `--key=FILE`, `--tls-dir=DIR` | HTTPS listener, its own certificate, and the local CA folder (default `tls` beside the show) |
| `--rosstalk=7788`, `--closures=7789`, `--osc=8000` | Input ports: RossTalk TCP, the others UDP. `0` turns one off |
| `--node=A\|B`, `--peer=HOST[:PORT]`, `--pair-key=KEY` | Failover pair. Key can also come from `QLX_PAIR_KEY` |
| `--state=FILE`, `--log=FILE`, `--no-log` | Where live state and the trigger log go |
| `--no-sacn` | Don't send DMX (bench and tests) |
| `--no-sacn-monitor`, `--no-tsl`, `--no-viewer` | Leave out the sACN receiver, TSL tally out, the 3D viewer |
| `--unicast=IP[@universes],...`, `--iface=IP` | sACN unicast targets; bind multicast to one NIC |

A stop (SIGTERM, Ctrl+C, Windows service Stop) sends sACN stream-terminated so the other copy takes over at once. If sACN can't open, the process exits 1.

Docker:

```
docker build -t qlx .
docker run --rm -p 8080:8080 -v qlx-data:/data qlx
```

Only HTTP is published. RossTalk, closures, OSC and sACN need `--network host`. Extra flags go in `LX_ARGS`.
A first start with no `--show` offers five demo shows, small kit to TV station (`examples/`). `-e QLX_DEMO=1` is the public demo: a throwaway show, no inputs; output shows as on and is seen in DIAGNOSTICS > sACN only (nothing is sent on a network); `/data` and the flags are ignored. The demo asks for no PIN: SETTINGS is open to visitors, and a reset puts everything back.

## Install

| What | How |
|---|---|
| Windows app | Inno Setup installer, built by CI (`tools/installer/windows/`). Per-user, PATH option, upgrades in place |
| Mac app | `tools/installer/mac/build.sh` makes `QLX.app` and a .dmg. Not notarized |
| A/B service | `deploy/` (Linux systemd, Windows service). Runbook: [deploy/RUNBOOK.md](deploy/RUNBOOK.md) |

## Layout

| Path | What |
|---|---|
| `crates/studio-lx` | Look engine, HTTP and WebSocket server, inputs, outputs, pair. Binary `studio-lx` |
| `crates/qlx-cli` | Command-line parser, printer and help. Also built to WASM (`tools/build-wasm.sh`) |
| `crates/qlx-native` | Fixture profile inspection and patch review/apply ([README](crates/qlx-native/README.md)) |
| `public/` | The browser panel: `look/` (panel), `lib/` (shared JS and the WASM parser), `sacn/` (monitor), `viewer/` (3D viewer) |
| `desktop/` | Tauri app, own cargo workspace |
| `deploy/` | A/B service files and runbook |
| `tools/` | Installers, WASM build, parser data generator, parity helpers |
| `examples/`, `test/fixtures/` | Demo shows (built into the program; made-up rigs only), fictional test show |
| `docs/` | This documentation |

Show data, station configs, PINs, tokens and installer binaries are not in the repo (`.gitignore`).

## Docs

- [docs/CLI.md](docs/CLI.md): command line, short forms, keys, page numbers
- [docs/STREAM-DECK.md](docs/STREAM-DECK.md): Stream Deck through Companion
- [docs/OSC.md](docs/OSC.md): OSC addresses
- [docs/KIOSK.md](docs/KIOSK.md): kiosk pages, keys, full-screen launch
- [docs/DMX-OUTPUT.md](docs/DMX-OUTPUT.md): sACN, Art-Net and USB DMX output
- [docs/design/rdm.md](docs/design/rdm.md): RDM on USB PRO (partly built, not tried on hardware)
- [docs/FAILOVER.md](docs/FAILOVER.md): A/B pair, sACN priorities, Eos as backup, test procedure
- [docs/ACCESS.md](docs/ACCESS.md): accounts, roles, authenticator codes, recovery
- [docs/DESIGN.md](docs/DESIGN.md): design notes that still live in `qlx-dev`
- [deploy/RUNBOOK.md](deploy/RUNBOOK.md), [desktop/README.md](desktop/README.md), [tools/installer/windows/README.md](tools/installer/windows/README.md), [tools/installer/mac/README.md](tools/installer/mac/README.md)

## Status

Checked against the code on 2026-12-24. Version 0.8.1.

**Working (tested in CI or against `qlx-dev` on the same show):** HTTPS (local CA on 8443, `/qlx-ca.crt`, `/sw.js`), TSL tally out, the hosted S3 store (`QLX_STORE`), parser and command bar (`/api/cmd`, `/api/parse|print|help`), look engine, layers, show edits with undo, kiosks, talent, sACN and Art-Net output (Art-Net against a loopback receiver), RossTalk / closures / OSC, A/B pair sync and handover, TEST FAILOVER and SIMULATE FAILOVER, importers (Eos ASCII and CSV, MA2/MA3 XML, GDTF, MVR), Stream Deck and Companion export, show open / save / history, Windows installer and CI.

**Not built yet:**

- An update check in the server. ABOUT > CHECK NOW asks GitHub from the browser.
- RDM on Art-Net ([docs/design/rdm.md](docs/design/rdm.md)) and OSC out (feedback).
- A `--kiosk` flag on the desktop shell (a browser in kiosk mode does the same, docs/KIOSK.md).
- The old Director UI. It stays in `qlx-dev`.
- Not every `qlx-dev` route is ported. The panel shows an error for the ones that are missing; compare against `qlx-dev` before cutover.

**Partly done:**

- The command line in the browser is the Rust parser as WebAssembly (`public/lib/cli/qlx_cli.wasm`, loaded by `public/lib/cli/wasm.js`); `tools/build-wasm.sh` rebuilds it and CI fails if the committed file is stale. The browser still compiles the show with `public/lib/show.js`; the parser's results are held to Node's on 17,000 lines (`crates/qlx-cli/tests/corpus`, `tools/wasm-browser-test.mjs`).
- The Mac app builds in CI and has not been run on a Mac. No notarization, no universal binary, no login item.

**Not tested on real hardware:** USB DMX output (Enttec Pro and Open DMX: framing and sender tested against a fake serial device only, docs/DMX-OUTPUT.md), Art-Net on a real node, `QLX.exe` window, the Windows service under the real service manager, the systemd unit, failover between two machines, Companion on a real deck, an Eos backup.

The pair tests start two servers and can still time out on a badly overloaded machine; run them alone with `cargo test -p studio-lx two_copies`.
