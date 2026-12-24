# Q-LX

Lighting controller for broadcast studios (KGO-TV and other facilities). One Rust binary (`studio-lx`) runs the look engine, the HTTP API and the operator panel, and sends DMX over the network. Built for automation playback: the board is driven by triggers, not by an operator at a desk. Editing is rare.

Rust-only successor to [`ac-pcr1/qlx-dev`](https://github.com/ac-pcr1/qlx-dev) (Node plus a Rust parity copy). History stays there; this repo starts fresh. **Until cutover, the deploy and anything on air runs from `qlx-dev` main.** See [Status](#status).

## What it does

- **Triggers in:** RossTalk (UDP 7788), contact closures / GPIO (UDP 7789), OSC (UDP 8000), HTTP. Stream Deck through Bitfocus Companion ([docs/STREAM-DECK.md](docs/STREAM-DECK.md)). Kiosk pages for fixed touch screens.
- **Output:** sACN (E1.31) and Art-Net, one sender per network card, plus USB DMX (Enttec Pro / Open DMX, one universe per adapter), each ON / BACKUP / OFF (SETTINGS > SYSTEM > OUTPUTS). Unicast targets with `--unicast`. See [docs/DMX-OUTPUT.md](docs/DMX-OUTPUT.md).
- **Looks:** layers (looks, overlays and hits, FX, programmer, manual, SAFE, grand master, blackout), timed takes, palettes, groups, talent positions, a small FX engine (wave, chase, random).
- **Command line:** Eos-style, on every page. `TAB 43` jumps to a page, autocomplete on Tab and arrows. See [docs/CLI.md](docs/CLI.md).
- **A/B pair:** two copies run the same show; the follower mirrors the leader and takes over 1.5 s after it stops answering. See [docs/FAILOVER.md](docs/FAILOVER.md).
- **Panel:** RUN (playback, stage), EDIT, SETTINGS. Served by the binary, works in any browser, over a KVM, and in the desktop app.
- **Desktop app:** Tauri shell (WebView2 on Windows, WKWebView on Mac) around the engine, or around a network server ([desktop/README.md](desktop/README.md)).
- **Service:** Windows service and systemd unit for the A/B pair ([deploy/RUNBOOK.md](deploy/RUNBOOK.md)).
- **Docker:** one 18 MB image.

## Build, run, test

Rust 1.75 or later.

```
cargo build --release -p studio-lx
cargo test --workspace
```

Run with a show file (required; the sample is `test/fixtures/sample-show.qlx.json`):

```
cargo run -p studio-lx -- --show=test/fixtures/sample-show.qlx.json
# panel: http://localhost:8080/
```

`public/` is embedded in the binary at build time (`crates/studio-lx/build.rs`). To edit the panel without rebuilding, add `--public=public`.

### Flags

| Flag | Meaning |
|---|---|
| `--show=FILE` | Show file. Required. State and log are written beside it |
| `--port=8080`, `--host=0.0.0.0` | HTTP listener |
| `--public=DIR` | Serve the panel from a folder instead of the embedded copy |
| `--setup-pin=PIN`, `--setup-timeout=MIN` | PIN for SETTINGS changes, and how long an unlock lasts |
| `--rosstalk=7788`, `--closures=7789`, `--osc=8000` | Input UDP ports. `0` turns one off |
| `--node=A\|B`, `--peer=HOST[:PORT]`, `--pair-key=KEY` | Failover pair. Key can also come from `QLX_PAIR_KEY` |
| `--state=FILE`, `--log=FILE`, `--no-log` | Where live state and the trigger log go |
| `--no-sacn` | Don't send DMX (bench and tests) |
| `--unicast=IP[@universes],...`, `--iface=IP` | sACN unicast targets; bind multicast to one NIC |

A stop (SIGTERM, Ctrl+C, Windows service Stop) sends sACN stream-terminated so the other copy takes over at once. If sACN can't open, the process exits 1.

Docker:

```
docker build -t qlx .
docker run --rm -p 8080:8080 -v qlx-data:/data qlx
```

Only HTTP is published. RossTalk, closures, OSC and sACN need `--network host`. Extra flags go in `LX_ARGS`.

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
| `examples/`, `test/fixtures/` | Demo data, fictional test show |
| `docs/` | This documentation |

Show data, station configs, PINs, tokens and installer binaries are not in the repo (`.gitignore`).

## Docs

- [docs/CLI.md](docs/CLI.md): command line, short forms, keys, page numbers
- [docs/STREAM-DECK.md](docs/STREAM-DECK.md): Stream Deck through Companion
- [docs/OSC.md](docs/OSC.md): OSC addresses
- [docs/KIOSK.md](docs/KIOSK.md): kiosk pages, keys, full-screen launch
- [docs/DMX-OUTPUT.md](docs/DMX-OUTPUT.md): sACN, Art-Net and USB DMX output
- [docs/design/rdm.md](docs/design/rdm.md): RDM design (not built)
- [docs/FAILOVER.md](docs/FAILOVER.md): A/B pair, sACN priorities, Eos as backup, test procedure
- [docs/ACCESS.md](docs/ACCESS.md): accounts, roles, authenticator codes, recovery
- [docs/DESIGN.md](docs/DESIGN.md): design notes that still live in `qlx-dev`
- [deploy/RUNBOOK.md](deploy/RUNBOOK.md), [desktop/README.md](desktop/README.md), [tools/installer/windows/README.md](tools/installer/windows/README.md), [tools/installer/mac/README.md](tools/installer/mac/README.md)

## Status

Checked against the code on 2026-12-15. Version 0.8.0.

**Working (tested in CI or against `qlx-dev` on the same show):** HTTPS (local CA on 8443, `/qlx-ca.crt`, `/sw.js`), TSL tally out, the hosted S3 store (`QLX_STORE`), parser and command bar (`/api/cmd`, `/api/parse|print|help`), look engine, layers, show edits with undo, kiosks, talent, sACN and Art-Net output (Art-Net against a loopback receiver), RossTalk / closures / OSC, A/B pair sync and handover, Stream Deck and Companion export, show open / save / history, Windows installer and CI.

**Not built yet:**

- `TEST FAILOVER` and `SIMULATE FAILOVER` (the routes answer `NOT BUILT YET IN THIS COPY`).
- Update check, and the Setup-PIN config edits that depend on it (check SETTINGS pages before relying on one).
- RDM (design only: [docs/design/rdm.md](docs/design/rdm.md)) and OSC out (feedback).
- A `--kiosk` flag on the desktop shell (a browser in kiosk mode does the same, docs/KIOSK.md).
- Importers (Eos, MA) and the old Director UI. They stay in `qlx-dev`.
- Not every `qlx-dev` route is ported. The panel shows an error for the ones that are missing; compare against `qlx-dev` before cutover.

**Partly done:**

- The command line in the browser is the Rust parser as WebAssembly (`public/lib/cli/qlx_cli.wasm`, loaded by `public/lib/cli/wasm.js`); `tools/build-wasm.sh` rebuilds it and CI fails if the committed file is stale. The browser still compiles the show with `public/lib/show.js`; the parser's results are held to Node's on 17,000 lines (`crates/qlx-cli/tests/corpus`, `tools/wasm-browser-test.mjs`).
- The Mac app builds in CI and has not been run on a Mac. No notarization, no universal binary, no login item.

**Not tested on real hardware:** USB DMX output (Enttec Pro and Open DMX: framing and sender tested against a fake serial device only, docs/DMX-OUTPUT.md), Art-Net on a real node, `QLX.exe` window, the Windows service under the real service manager, the systemd unit, failover between two machines, Companion on a real deck, an Eos backup.

Known flaky test: the two-copy pair test (`two_copies_pair_forward_hand_over_and_fail_over`) fails sometimes when tests run in parallel.
