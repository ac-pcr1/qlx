# Recordings and snapshots Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Save a captured sACN stream as a named recording and fire it on air like a look.
**Architecture:** A recording layer in the look engine: settings in the show doc, levels in files beside the show, play
state in the runtime record. The engine mixes recorded universes over its own frames.
**Tech Stack:** Rust (`studio-lx`, `qlx-cli`), the panel in `public/`, Playwright screen test.
**Spec:** `docs/superpowers/specs/2026-12-22-recordings-design.md`

## Global Constraints
- Branch `feature/recordings`, stacked on `feature/fx-engine`.
- `cargo build -p studio-lx --locked` after any `public/` change (the panel is embedded).
- `qlx_cli.wasm` is built in the `rust:1.97.0` Linux container.
- Clean room: DMX Core behaviour only as documented, never its code.
- BLACKOUT and WORK LIGHTS win over a recording; GM dims its intensity; one recording per space.

## Review Focus
- A recording file missing or damaged: the look shows, an error is logged, nothing panics.
- `out` before `in`, or past the end: clamped; never an empty or negative loop.
- Deleting or editing a recording while it plays: stops cleanly or picks up the new settings.
- A universe the space does not use: never sent.
- Restart or failover mid-play: resumes at the right time, not from the start.

---

### Task 1: Recording settings and level data
**Files:** Create `crates/studio-lx/src/look/recordings.rs` (+ `recordings_tests.rs`); modify `show.rs`, `mod.rs`.
**Produces:** `RecordingDef { name, space, number: Option<f64>, in_s, out_s: Option<f64>, looping, fade_in, fade_out }`
in `Show.recordings`; `Data { base, events, duration_ms }` with `Data::at(ms) -> BTreeMap<u16,[u8;512]>`;
`Library { dir }` with `save(id, &capture)`, `get(id) -> Option<Arc<Data>>`, `remove(id)`.
- [ ] Test: a timeline and a snapshot capture saved then read back give the recorded levels at 0, mid and end.
- [ ] Test: a STEP capture is refused; a damaged file reads as `None`.
- [ ] Test: show compile reports unknown space; clamps `out` to after `in`.
- [ ] Implement, run `cargo test -p studio-lx --locked recordings`, commit.

### Task 2: The engine layer
**Files:** `engine.rs`, `resolve.rs` (`SpaceRuntime.play: Option<PlayInst { id, at, rel: Option<(f64,f64)> }>`),
`runtime_json.rs`, tests in `recordings_tests.rs`.
**Consumes:** Task 1. **Produces:** command `{ "op": "rec", "rec": id|"all", "space"?, "on": bool, "cut"? }`;
status `st.rec = { rec, ms, level }`.
- [ ] Tests: replaces only the space's own universes; fade in half way mixes; trim; loop wraps; once releases at `out`
  with fade out; second recording replaces; firing the running one does nothing.
- [ ] Tests: `fire`/`back`/`release` end it over the look fade, `cutFx` cuts; blackout and safe show the engine frame;
  GM 50 halves recorded intensity channels only.
- [ ] Test: two engines from one runtime record draw the same frame.
- [ ] Implement, run the suite, commit.

### Task 3: Command line
**Files:** `crates/qlx-cli/src/{parse.rs,print.rs}`, `public/lib/cli/qlx_cli.wasm`, `docs/CLI.md`.
- [ ] Tests: `TAKE REC 5`, `TAKE REC intro`, `RELEASE REC`, `RELEASE REC intro!!` give the `rec` commands and echo
  back the same words; corpus unchanged.
- [ ] Implement; rebuild wasm in the container; `tools/wasm-browser-test.mjs`; commit.

### Task 4: Server: save, edit, pair copy
**Files:** `server.rs`, `edit.rs`/`program.rs` (show edit op), `server_tests.rs`.
**Produces:** `POST /api/capture { op: "save", id, name, space }`; command `{ "op": "recording", "id", "recording": {…}|null }`
(undoable show edit, as `effect`); `GET /api/peer/…` data fetch used by a follower after it copies the show.
- [ ] Tests: save creates entry and file; deleting the capture keeps the recording; edit, undo; deleting a playing
  recording stops it.
- [ ] Test: a follower that copies a show with a recording ends up with its data file.
- [ ] Implement, commit.

### Task 5: Stream Deck and Companion
**Files:** `deck.rs`, `companion_export.rs`, `server_tests.rs`.
- [ ] Test: key `{ "do": "rec", "id" }` fires, lights `rec_<id>`, second press releases; export lights from it.
- [ ] Implement, commit.

### Task 6: Panel
**Files:** `public/look/{run.js,phone.js,look.css,app.js}`, new `public/look/recordings.js`, the sACN page's REC panel,
`tools/panel-smoke.mjs`.
- [ ] Screen check first: SAVE AS RECORDING, edit number and loop, RECORDINGS tab on RUN fires it, KILL stops it, TAKE
  ends it, SNAPSHOT on RUN creates a look.
- [ ] Implement, screenshot RUN and the RECORDINGS page, commit.

### Task 7: Docs
- [ ] CHANGELOG, `docs/CLI.md`, `docs/design/capture.md`, `docs/design/transitions.md`; full checks; push; draft PR
  with base `feature/fx-engine`.
