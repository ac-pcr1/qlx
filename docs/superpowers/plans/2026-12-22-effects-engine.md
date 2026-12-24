# Effects Engine Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One effect engine on the QLX effects bus, with Colour Wave and Colour Punch first and a graph that shows what the rig will do.

**Architecture:** New module `crates/studio-lx/src/look/effects/`: each generator is a pure function of settings, fixture position and cycle count. The existing bus runtime (`BusInst`, anchors, fades, FXGM) is the running list. Old bus recipes run through a temporary `Legacy` generator until Task 7 removes them.

**Tech Stack:** Rust (studio-lx, serde_json, indexmap), plain browser JavaScript and SVG for the panel.

**Spec:** `docs/superpowers/specs/2026-12-22-effects-engine-design.md`

## Global Constraints

- Phase stays clock-anchored, never counted from frames. Random values come from `fx::hash01` of seed, fixture index and cycle.
- The browser does no effect arithmetic. Graph data comes from `POST /api/fx/preview`.
- Nothing drives an effect from sound, beat or an incoming signal. Triggers only start, stop and re-rate.
- Written from DMX Core's visible behaviour and public docs only; no copied code or assets.
- Command words `TAKE FX`, `RELEASE FX`, `STOP ALL FX`, `RATE FX`, `RECORD FX`, `FXGM`, `BUS` keep working. `crates/qlx-cli` is not changed.
- Old `fx` / `effectsBus` sections are ignored with a warning and left in the file (from Task 7).
- `cargo test --workspace --locked` and `cargo clippy --workspace --locked` pass with no warnings at every commit. Known flaky: `two_copies_pair_forward_hand_over_and_fail_over`; rerun it alone.
- Push only to `origin` of `C:\repos\QLX-fx` (GitHub), and only when AC asks. Never to the GitLab remote of `C:\repos\QLX`.
- Commit messages end with `Co-Authored-By: Claude Sonnet 5.6 <noreply@anthropic.com>`.

## Review Focus

1. A punch fired while it is still running (the team scores twice) restarts from hit 1, not "ALREADY RUNNING". Test in Task 3.
2. A punch over a dark look is visible: intensity goes to the colour's intensity, default 100. Test in Task 2.
3. Targets that cannot do colour are skipped by colour generators, with no error and no change. Test in Task 2.
4. A show edited while an effect runs (effect deleted, colour list shortened) drops or continues it without a panic. Test in Task 3.
5. A punch or wave whose times add to zero, or with no colours, is refused at save with a message. Test in Task 1.

## File Structure

All paths under `crates/studio-lx/src/look/` unless given in full.

| File | Holds |
|---|---|
| `effects/mod.rs` | `EffectDef`, `Generator`, compile from JSON, apply, release and level timing |
| `effects/mix.rs` | `Colour` and colour blending |
| `effects/colour_wave.rs`, `effects/colour_punch.rs` | One generator each |
| `effects/preview.rs` | Sampling for the graph |
| `effects/pulse.rs`, `chase.rs`, `random.rs`, `fire.rs`, `flicker.rs`, `lightning.rs`, `tv.rs` | One generator each |
| `effects_tests.rs` | Engine tests for all of the above |
| `bus.rs` | Running list only (compile code removed in Task 7) |
| `public/look/fxgraph.js` | Draws preview data as SVG |
| `public/look/recipes.js` | The effect editor |

---

### Task 1: Effect types, colour blending, show compile

**Files:**
- Create: `effects/mod.rs`, `effects/mix.rs`, `effects/colour_wave.rs`, `effects/colour_punch.rs`, `effects_tests.rs`
- Modify: `mod.rs` (register), `show.rs` (compile the `effects` section into `Show.effects`)

**Interfaces:**
- Consumes: `fx::{RateSpec, positions, shape_at}`, `params::lerp_param`.
- Produces:
  - `mix::Colour { hue: f64, sat: f64, intensity: Option<f64> }`
  - `mix::Blend { Straight, Wheel }`, `mix::mix(a: Colour, b: Colour, f: f64, blend: Blend) -> Colour`. `Straight` mixes full-value RGB and returns hue/sat; `Wheel` uses `lerp_param("hue", ..)` and linear sat.
  - `EffectDef { id, name, space: String, number: Option<f64>, generator: Generator, fixtures: Vec<String>, pos: HashMap<String,f64>, spread: f64, order: String, seed: i32, inn: f64, out: f64, duration: Option<f64>, priority: i64, htp: bool, level: f64, exclusive: Option<String>, stop_on_take: bool, clear_bus_on_cue_go: bool, rate: RateSpec }`
  - `enum Generator { ColourWave(ColourWave), ColourPunch(ColourPunch) }` (more variants added later)
  - `ColourWave { colours: Vec<Colour>, blend: Blend, shape: WaveShape /* Smooth, Linear, Step */, reverse: bool }`
  - `ColourPunch { colours: Vec<Colour>, hits: u32, attack: f64, hold: f64, decay: f64, gap: f64 }` with `period() -> f64`
  - `effects::compile(id: &str, raw: &Value, show: &Show, errors: &mut Vec<String>, warnings: &mut Vec<String>) -> Option<EffectDef>`
  - `Show.effects: IndexMap<String, EffectDef>`

Show JSON (`effects.<id>`): `name, number, space, generator ("colour_wave" | "colour_punch"), settings, targets, spread, order, in, out, duration, priority, merge ("htp"|"ltp"), level, seed, exclusive, stopOnTake, clearBusOnCueGo, rate|bpm|period`.
Settings: wave `colours, blend ("straight"|"wheel"), shape ("smooth"|"linear"|"step"), direction ("forward"|"reverse")`; punch `colours, hits, attack, hold, decay, gap`. A colour is `{hue, sat, intensity?}`.
Defaults: wave period 6, blend straight, shape smooth, spread 100, priority 0. Punch hits 3, attack 0.05, hold 0.2, decay 0.6, gap 0.15, spread 0, priority 100, out 0.5, colour intensity 100. A punch's rate is `period: attack+hold+decay+gap`; `rate`/`bpm`/`period` in the file are ignored for it.

- [ ] **Step 1: Write the failing tests** in `effects_tests.rs`

```rust
fn c(hue: f64, sat: f64) -> Colour { Colour { hue, sat, intensity: None } }

#[test]
fn straight_blend_of_blue_and_yellow_passes_through_white() {
    near(mix(c(240.0, 100.0), c(60.0, 100.0), 0.5, Blend::Straight).sat, 0.0, 0.01);
}

#[test]
fn straight_blend_of_red_and_blue_is_magenta() {
    let m = mix(c(0.0, 100.0), c(240.0, 100.0), 0.5, Blend::Straight);
    near(m.hue, 300.0, 0.01);
    near(m.sat, 100.0, 0.01);
}

#[test]
fn wheel_blend_takes_the_short_way() {
    near(mix(c(350.0, 100.0), c(10.0, 100.0), 0.5, Blend::Wheel).hue % 360.0, 0.0, 0.01);
}

#[test]
fn effects_section_compiles_and_refuses_empty_ones() {
    // load_with(effects: Value) -> ShowLoad: the sample doc with `effects` set, through load_show.
    let ok = load_with(json!({ "p": { "name": "P", "space": "interview", "generator": "colour_punch",
        "settings": { "colours": [{ "hue": 30, "sat": 100 }] }, "targets": ["bg-1"] } }));
    assert!(ok.errors.is_empty(), "{:?}", ok.errors);
    assert_eq!(ok.show.effects["p"].priority, 100);
    for settings in [json!({ "colours": [] }),
                     json!({ "colours": [{ "hue": 0, "sat": 100 }], "attack": 0, "hold": 0, "decay": 0, "gap": 0 })] {
        let bad = load_with(json!({ "p": { "space": "interview", "generator": "colour_punch", "settings": settings, "targets": ["bg-1"] } }));
        assert!(bad.errors.iter().any(|e| e.starts_with("Effect p:")), "{:?}", bad.errors);
    }
}
```

- [ ] **Step 2:** `cargo test -p studio-lx --lib effects_` → FAIL (does not compile: `Colour` not found).
- [ ] **Step 3:** Implement the types, `mix` and `compile`. Target expansion and space checks follow the `tf` closure in `show.rs`'s bus section. Errors are prefixed `Effect <id>:`.
- [ ] **Step 4:** `cargo test -p studio-lx --lib effects_` → PASS, and `cargo test --workspace --locked` → PASS.
- [ ] **Step 5:** Commit `feat(effects): effect types, colour blending, show section`.

---

### Task 2: Colour Wave and Colour Punch output

**Files:** Modify: `effects/colour_wave.rs`, `effects/colour_punch.rs`, `effects/mod.rs`. Test: `effects_tests.rs`

**Interfaces:**
- Consumes: Task 1 types; `resolve::{FixState, SpaceState, cm_tag}`.
- Produces:
  - `ColourWave::at(&self, cf: f64) -> Colour`, `cf` = cycles minus `pos * spread/100`; one cycle passes through all colours once and back to the first.
  - `ColourPunch::at(&self, cf: f64) -> Option<(Colour, f64 /* envelope 0..1 */)>`; `None` before the first hit, in the gap, and after `hits`. One cycle = one hit; hit `n` uses `colours[n % len]`.
  - `EffectDef::apply(&self, show: &Show, state: &mut SpaceState, cycles: f64, k: f64)`, `k` = fade × instance level × FXGM.

Apply rules: write only params the fixture has. Wave writes hue and sat, and intensity only if the colour gives one. Punch: intensity = lerp(under, colour intensity, env); hue/sat = `mix(under, colour, env, Straight)`. `htp` makes intensity `max(under, value)`. Then blend with under by `k`, and tag `_cm` as `fx.rs` does.

- [ ] **Step 1: Write the failing tests**

```rust
fn wave() -> ColourWave { ColourWave { colours: vec![c(0.0, 100.0), c(240.0, 100.0)], blend: Blend::Straight, shape: WaveShape::Linear, reverse: false } }
fn punch() -> ColourPunch { ColourPunch { colours: vec![c(30.0, 100.0), c(240.0, 100.0)], hits: 3, attack: 0.1, hold: 0.2, decay: 0.6, gap: 0.1 } }

#[test]
fn wave_quarters() {
    for (cf, hue) in [(0.0, 0.0), (0.25, 300.0), (0.5, 240.0), (0.75, 300.0), (1.0, 0.0)] {
        near(wave().at(cf).hue % 360.0, hue, 0.01);
    }
}

#[test]
fn punch_envelope_and_colours() {
    let p = punch(); // period 1.0 s, so cf is seconds within a hit
    for (cf, env) in [(0.05, 0.5), (0.2, 1.0), (0.6, 0.5), (1.05, 0.5)] { near(p.at(cf).unwrap().1, env, 0.001); }
    assert!(p.at(0.95).is_none() && p.at(-0.1).is_none() && p.at(3.0).is_none());
    near(p.at(1.2).unwrap().0.hue, 240.0, 0.001); // second hit, second colour
    near(p.at(2.2).unwrap().0.hue, 30.0, 0.001);  // third wraps
}

#[test]
fn punch_over_a_dark_look_is_visible() {
    // state: bg-1 intensity 0 sat 0. apply at cycles 0.2, k 1.
    let st = apply_punch_to(&[("intensity", 0.0), ("hue", 0.0), ("sat", 0.0)], 0.2);
    near(st["bg-1"]["intensity"], 100.0, 0.001);
    near(st["bg-1"]["hue"], 30.0, 0.001);
}

#[test]
fn fixtures_without_colour_are_left_alone() {
    // a sample fixture with intensity only, targeted by a wave: its state is unchanged.
}
```
Write `apply_punch_to` and the body of the last test against a sample fixture whose `params` lack `hue`; if the sample has none, add `key-int` (intensity only) to the doc in `load_with`.

- [ ] **Step 2:** `cargo test -p studio-lx --lib effects_` → FAIL.
- [ ] **Step 3:** Implement. Smooth shape eases the segment fraction with `(1 - cos(pi f)) / 2`; Step holds the first colour of the segment.
- [ ] **Step 4:** Same command → PASS.
- [ ] **Step 5:** Commit `feat(effects): colour wave and colour punch output`.

---

### Task 3: Run effects on the bus

**Files:** Modify: `bus.rs`, `engine.rs` (`_bus_on`, `_bus_off`, `_fx_on`, `_fx_off`, `_fx_rate`, `release_layers`, status, `check_trigger`), `runtime_json.rs`, `cli_view.rs`, `summary.rs`, `public/lib/show.js`. Test: `effects_tests.rs`

**Interfaces:**
- Consumes: `EffectDef::apply`.
- Produces:
  - `Generator::Legacy(Box<BusRecipe>)`: every compiled `effectsBus` recipe is also inserted into `Show.effects`, so the bus reads one map.
  - `effects::release_at(def: &EffectDef, inst: &BusInst) -> Option<f64>`: `inst.rel`; else for a punch with `hits > 0`, `anchor.at + (hits + max_pos*spread/100 - anchor.cycles) / anchor.hz * 1000`; else `duration` as `fx_release_at` does.
  - `effects::level(def: &EffectDef, inst: &BusInst, now: f64) -> f64` (the `fx_level` rule). A punch that ends by itself needs no out fade.
  - Ops `{"op":"bus","recipe":id,"on":bool}` and `{"op":"fx","fx":id,"on":bool}` both reach any effect in `Show.effects`; `fxrate` re-anchors it; `fx:"all"` stops all bus entries.
  - `cli_view` and `summary` list every effect under both `fx` and `effectsBus.recipes`; `show.js` does the same with id, name, space and number only. Status keeps `bus` rows and also lists them under `fx` as `{fx, level, hz, run}`.

Release rules: TAKE releases `stopOnTake` entries only; RELEASE and RESET STATE release **every** effect, including kept surface hits and punches. There is no `survive` for effects: omit the field from `EffectDef`, and ignore it if present.

- [ ] **Step 1: Write the failing tests.** `rig_with(effects)` = `day_rig` on the doc from `load_with`.

```rust
#[test]
fn punch_releases_itself_and_leaves_the_look() {
    let (clock, mut e) = rig_with(team_punch()); // hits 3, period 1.0, spread 0, bg-1
    let before = e.space("interview")["bg-1"].clone();
    assert_eq!(e.exec(&json!({ "op": "fx", "space": "interview", "fx": "team-punch", "on": true })).message, "FX TEAM PUNCH ON");
    clock.at(10_200.0); near(val(&e, "bg-1", "intensity"), 100.0, 0.5);
    clock.at(13_100.0); assert_eq!(e.space("interview")["bg-1"], before);
    assert!(e.status(None)["interview"]["bus"].as_array().unwrap().is_empty());
}

#[test]
fn punch_fired_again_restarts() {
    // on at 10_000; on again at 12_500: message "FX TEAM PUNCH ON"; still running at 14_000 (hit 2 of the restart).
}

#[test]
fn punch_over_wave_returns_to_the_wave() {
    // wave + punch on bg-1; at 13_100 bg-1 equals a second rig running only the wave.
}

#[test]
fn rate_change_does_not_jump() {
    // wave running; value at 11_000 before and immediately after { op: "fxrate", rate: { period: 2 } } is equal within 0.01.
}

#[test]
fn two_engines_from_one_runtime_record_draw_the_same() {
    // export_state from rig A mid-punch, import_state into rig B; states equal at +0, +100, +900 ms.
}

#[test]
fn deleting_or_editing_a_running_effect_does_not_panic() {
    // reload with the effect removed: no bus rows; reload with one colour instead of two: still resolves.
}
```
Also add `release_stops_every_effect` (a wave with `"survive": true` and a punch are both gone after RELEASE and its fade).

- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement. `TAKE FX` on an effect already running and not releasing is still ignored for waves; for a punch with `hits > 0` it replaces the instance with a fresh one (`p0 = 0`). Messages for op `fx` keep the `FX <NAME> ...` wording, op `bus` keeps `BUS <NAME> ...`.
- [ ] **Step 4:** `cargo test --workspace --locked` → PASS (existing bus and FX tests unchanged except any that assumed RELEASE leaves bus effects running; update those to the new rule).
- [ ] **Step 5:** Commit `feat(effects): run effects on the bus`.

---

### Task 4: Preview route

**Files:** Create: `effects/preview.rs`. Modify: `server.rs` (route beside `POST /api/capture`), `access.rs` if POST routes need a role entry. Test: `effects_tests.rs`, `server_tests.rs`

**Interfaces:**
- Produces:
  - `preview::preview(show: &Show, def: &EffectDef) -> Preview { window: f64 /* s */, step: f64 /* s */, tracks: Vec<Track { id: String, label: String, samples: Vec<[f64; 3]> /* intensity, hue, sat */ }> }`
  - `POST /api/fx/preview` body `{ "effect": {...} }` → `{ ok: true, window, step, tracks }` or `{ ok: false, message }` with the compile error. Operator role. Changes nothing, sends no DMX.

200 samples. Under state: intensity 30, hue 0, sat 0 (the panel says "OVER A WHITE LOOK AT 30%"). Window: wave one cycle; punch `(hits + max_pos*spread/100) * period`, with 3 hits when `hits` is 0. Up to four tracks spaced evenly through the targets; with no targets, four example positions labelled `1`-`4`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn preview_matches_the_engine() {
    // team_punch on bg-1: for i in [4, 40, 120], start the effect at T on a rig whose bg-1 is the preview's under state,
    // set clock to T + i*step; engine [intensity,hue,sat] equals tracks[0].samples[i] within 0.01.
}

#[test]
fn preview_window_and_tracks() {
    // team_punch: window 3.0, samples.len() 200, tracks.len() 1. Wave on 8 fixtures: tracks.len() 4, window 6.0.
}
```
In `server_tests.rs`, `preview_route_reports_errors_and_changes_nothing`: empty colours → `ok:false`, message starts `Effect`; `GET /api/state` bus list and show seq unchanged after a good call.

- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement by calling `EffectDef::apply` per sample. **Step 4:** Run → PASS. **Step 5:** Commit `feat(effects): preview route`.

---

### Task 5: Editor and graph

**Files:** Create: `public/look/fxgraph.js`. Modify: `public/look/recipes.js`, `public/look/index.html`, `public/look/look.css`, `public/look/sw.js` (cache list, if it names scripts), `server.rs` / `edit.rs` (show op), `tools/panel-smoke.mjs`. Test: `server_tests.rs`

**Interfaces:**
- Consumes: `POST /api/fx/preview`.
- Produces: show op `{ op: 'effect', id, effect | null }` (Programmer role, one UNDO step, refused with the compile message), messages `RECORDED EFFECT X`, `UPDATED EFFECT X`, `DELETED EFFECT X`; `window.QLX.fxGraph(data) -> SVGElement`.

Editor (EDIT · FX): library of effects in the space; NAME, GENERATOR (COLOUR WAVE, COLOUR PUNCH, and LEGACY recipes read-only until Task 7), TARGETS, colour list with the existing wash colour picker (add, remove, reorder), one slider with number box per setting, SPREAD, ORDER, IN, OUT, PRIORITY, ON TAKE, then the graph, then TEST / SAVE / DUPLICATE / DELETE. The graph: intensity line per track, a colour strip per track on the same time axis, window length labelled, redrawn 150 ms after the last change, a sweeping marker while previewing. On a preview error show the message in place of the graph.

- [ ] **Step 1:** Write `server_tests.rs` `effect_op_saves_and_undoes` (save, GET show has `effects.<id>`, UNDO removes it, a bad effect is refused and the file is unchanged). Run → FAIL.
- [ ] **Step 2:** Implement the op. Run → PASS.
- [ ] **Step 3:** Add to `tools/panel-smoke.mjs`: open EDIT · FX, create a COLOUR PUNCH with two colours, expect one `<svg class="fxgraph">` with a path per track, SAVE, reload, effect listed, no console errors. Run `node tools/panel-smoke.mjs` as CI does → FAIL.
- [ ] **Step 4:** Build the editor and `fxgraph.js`. Run → PASS.
- [ ] **Step 5:** Run `cargo run -p studio-lx -- --show=test/fixtures/sample-show.qlx.json --port=8090 --osc=0 --rosstalk=0 --closures=0 --no-sacn`, screenshot the editor with a wave and a punch, and show AC.
- [ ] **Step 6:** Commit `feat(effects): editor with live graph`.

**Demonstration point:** after this task, waves and punches can be shown end to end.

---

### Task 6: Pulse, Chase and Random generators

**Files:** Create: `effects/pulse.rs`, `effects/chase.rs`, `effects/random.rs`. Modify: `effects/mod.rs`, `effects/preview.rs`, `public/look/recipes.js`. Test: `effects_tests.rs`

**Interfaces:**
- Produces: `Generator::{Pulse, Chase, Random}`, names `"pulse"`, `"chase"`, `"random"`.
  - Pulse settings `param, shape, low+high | size`; value math as `fx::map_shape`.
  - Chase settings `steps, fade, direction`; step format and sequencing as `fx.rs` `compile_fx` / `apply_fx_map`.
  - Random settings `param, low+high | size, smooth`; value math as the random branch of `apply_fx_map`.

- [ ] **Step 1:** For each generator write `<name>_matches_old_fx`: compile the same settings as an old `fx` entry and as an effect, run both on the sample rig, assert equal states at 0, 250, 700, 1900 ms. Run → FAIL.
- [ ] **Step 2:** Move the code from `fx.rs` into the three files (copy now; `fx.rs` goes in Task 7). Run → PASS.
- [ ] **Step 3:** Add the three to the editor and preview; extend `preview_window_and_tracks` with window = one cycle for each.
- [ ] **Step 4:** Commit `feat(effects): pulse, chase and random`.

---

### Task 7: Remove show FX and bus recipes

**Files:** Delete: `fx.rs`, `fx_tests.rs`, `public/lib/fx.js`, `public/lib/bus.js`, `public/look/bus-starters.js` (after moving starters). Create: `effects/clock.rs` (`RateSpec`, `FxAnchor`, `rate_hz`, `reanchor`, `cycles`, `hash32`, `hash01`, `positions`, `shape_at`). Modify: `bus.rs`, `show.rs`, `engine.rs`, `resolve.rs`, `readapi.rs`, `runtime_json.rs`, `server.rs`, `program.rs`, `demos.rs`, `deck.rs`, `kiosk.rs`, `files.rs`, `summary.rs`, `cli_view.rs`, `mod.rs`, `public/lib/show.js`, `public/lib/resolve.js`, `public/look/{recipes,edit,run,phone,app,check}.js`, `test/fixtures/sample-show.qlx.json`, `docs/{CLI,OSC,STREAM-DECK,DESIGN,design/transitions}.md`, `CHANGELOG.md`

**Interfaces:**
- Consumes: all generators.
- Produces: `Show.effects` is the only effect map; `rt.fx` and `Show.fx` / `Show.effects_bus` are gone.
  - `RECORD FX name WAVE|CHASE|RANDOM` writes `effects.<id>` with generator `pulse|chase|random` on the selection; `UPDATE`, `DELETE`, `LABEL`, `COPY` and the field words edit `effects`.
  - Load warnings, exact: `"fx" is no longer used and was ignored` and `"effectsBus" is no longer used and was ignored`.

The sample show gets `effects` reusing the ids and names `back-pulse, bg-rainbow, bg-wipe, bg-flicker, win, cyc-pulse, bg-wash, win-bus` (so the 17,000-line parser corpus still holds), plus `team-wave` and `team-punch`.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn old_sections_warn_and_are_left_in_the_file() {
    let l = load_doc(json_with_old_fx_and_bus());
    assert!(l.errors.is_empty());
    assert!(l.warnings.iter().any(|w| w == "\"fx\" is no longer used and was ignored"));
    assert!(l.warnings.iter().any(|w| w == "\"effectsBus\" is no longer used and was ignored"));
    assert!(l.doc.get("fx").is_some() && l.doc.get("effectsBus").is_some());
}
```
And `record_fx_writes_an_effect` in `effects_tests.rs`: `RECORD FX pulse WAVE` on `bg-1` through the command route gives `effects.<id>.generator == "pulse"`.

- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Rewrite the sample and demo starters; then delete the old code and follow the compiler. A trigger naming a missing effect is still an error.
- [ ] **Step 4:** Rewrite the tests in `bus_tests.rs`, `tests.rs` and `server_tests.rs` that build old sections, keeping each behaviour asserted. Delete only tests of removed Node-parity behaviour, and list them in the commit message.
- [ ] **Step 5:** `cargo test --workspace --locked`, `cargo clippy --workspace --locked`, `tools/build-wasm.sh --check`, `node tools/wasm-browser-test.mjs`, `node tools/panel-smoke.mjs` → all PASS.
- [ ] **Step 6:** Commit `refactor(effects): remove show FX and bus recipes`.

---

### Task 8: Fire, Flicker, Lightning, TV

**Files:** Create: `effects/fire.rs`, `flicker.rs`, `lightning.rs`, `tv.rs`. Modify: `effects/mod.rs`, `public/look/recipes.js`, `docs/CLI.md`. Test: `effects_tests.rs`

**Interfaces:** `Generator::{Fire, Flicker, Lightning, Tv}`, each `fn at(&self, seed: i32, index: i32, cf: f64) -> (f64 /* intensity factor 0..1 */, Option<Colour>)`; output intensity = under × factor, except Lightning = lerp(under, peak, factor).

| Generator | Settings (default) | Default period |
|---|---|---|
| fire | amount 60, shift 0 | 1.0 s |
| flicker | amount 40, dips 20 (% of cycles) | 0.15 s |
| lightning | flashes 3, decay 0.12 s, peak 100 | 6 s |
| tv | amount 50, scene 2.5 s, colour 0 | scene length |

- [ ] **Step 1:** One generator at a time. Test `<name>_is_repeatable_and_in_range`: 1,000 samples over 20 cycles are identical on a second call and inside 0..1; two fixture indexes differ somewhere (except Lightning, which strikes together); a zero `amount` (`flashes` for Lightning) gives factor 1 (0 for Lightning).
- [ ] **Step 2:** Run → FAIL. Implement with `hash01` of `[seed, index, cycle]`, interpolating between cycle values so nothing steps at frame rate. Run → PASS.
- [ ] **Step 3:** Add to editor and preview. Commit `feat(effects): <name>`.
- [ ] **Step 4:** After all four, show AC the graphs. How they look on real fixtures needs a person at the rig.
