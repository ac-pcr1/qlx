# DMX capture and record (LABS)

Status: first cut, Dec 15 2026. Needs hardware/stream testing (see end).

## What it is
Record an sACN stream that something else is playing (another console, a playback system) into Q-LX. Fed by
`look/sacn_monitor.rs`. Art-Net input needs a second listener, not built. sACN only for now.

## Modes
- SNAPSHOT: freeze the merged levels of the chosen universes into one cue.
- STEP: start a recording, then each STEP adds the current levels as the next cue. Builds a cue list from a running show.
- TIMELINE: sample at 20 Hz, store only slots that changed, with a time. START and STOP. Capped at 200 000 events.

## What is stored
`<show>.captures.json`. One entry per capture: id, name, mode, at, universes, `merged: true`.
- cues (SNAPSHOT, STEP): `{ n, at, levels: { "<universe>": base64(512) } }`
- TIMELINE: `base` (first full frame per universe) and `events: [[ms, universe, slot 1-512, level]]`
Levels are the monitor's merged result (priority, then HTP at equal priority, per slot), so a recording of two sources
is a recording of what the fixtures saw. Raw channel levels only: no mapping to fixtures yet. Fixtures can be found
afterwards from the patch (the sACN page already outlines them).
Only universes with a live source are recorded. This box's own output is left out (it is what we play, not what we record). Nothing live gives `NOTHING LIVE`.

## Where it shows
- sACN page: REC panel (universe is the selected one or all live), SNAPSHOT / STEP / TIMELINE, STOP, list.
- TOOLS > LABS: CAPTURES list with download (JSON) and delete.
- API: `GET /api/capture[?id=]`, `POST /api/capture { op, ... }`. Operator role.

## Recordings (2026-12-22)
A TIMELINE or SNAPSHOT capture can be kept as a recording and run like a look. Design:
`docs/superpowers/specs/2026-12-22-recordings-design.md`. STEP captures stay with the LABS player.

- SAVE AS RECORDING copies the levels to `<show>.recordings/<id>.json` and adds the settings to the show under `recordings`.
  Deleting the capture afterwards does not touch the recording.
- Settings: name, number, space, `in`, `out` (seconds), `loop`, `fadeIn`, `fadeOut`.
- Playing: it replaces every recorded universe the space uses, unpatched channels included. One per space. A second
  one crossfades over its own fade in. Play once releases itself at OUT; a snapshot holds.
- TAKE, BACK and RELEASE end it with the look's fade (`!!` cuts). BLACKOUT and WORK LIGHTS win over it.
- Pair: the play position travels with the runtime state, and the other copy asks the leader for level files it does
  not have (`POST /api/peer/recording`).
- SNAPSHOT (a look from STAGE) is made from looks, programmer and manual levels. A playing recording is not in it.

## Cue-list player (LABS, `look/player.rs`)
qlx has no cue-list/tracking engine (the Node one was not ported) and looks are fixture-parameter based, so the player is
raw and separate from the look engine.
- LOAD a capture (LABS > PLAYER, or `POST /api/player { op: "load", id }`). Loaded is silent.
- GO: first cue snaps in; later cues fade from what is on the wire over FADE S (default 1 s). Past the last cue: END OF LIST.
- BACK: the cue before in a fixed 1 s. A timeline: BACK stops it.
- TIMELINE: GO starts it from the top; slots change at their recorded times (no loop).
- RELEASE hands everything back to the look engine.
While output is live the player replaces the engine's frame for the universes it holds. Only universes the show owns
are sent; others are held in the player but never leave. A space on SAFE keeps the engine's frame, and strobe slots stay
with the engine unless the show allows strobe (recordings too). Per machine: the peer does not follow, so do not use it on an
A/B pair expecting failover to carry it. Not a tracking list: each cue is a full frame.
Migrating to the full app later means converting raw cues to looks through the patch (needs fixture mapping).

## Not built
- CLI words for capturing (CAPTURE ...; playing a recording is `TAKE REC`): the parser lives in qlx-cli and the WASM build; not touched in this cut.
- Art-Net input and mapping to fixtures.
- Player: no loop, no per-cue fade or follow, no peer sync, not shown in the viewer.
- Never run against a real console or playback system; tested with unit tests and a hand-made packet feed only.

## Future source: live Eos console over OSC (not built)
ETCLabs EosSyncLib (github.com/ETCLabs/EosSyncLib, unofficial, MIT) reads show data live from a running Eos console
over OSC. A small Rust Eos client on Q-LX's existing OSC codec (`look/osc.rs`) could do the same. Idea from AC, Dec 15.
Reference: ETC "Eos Integration via OSC" (Eos 2.6.0), condensed in the project file eos-osc/eos-osc-sync-notes.md.

What the console gives over OSC (TCP 3032, 4-byte size before each packet; String RX/TX on in Show Control Setup):
- Patch (channel, address, intensity address, label, model, gel), groups, subs, palettes, presets, macros, fx.
- Cue lists and cues: labels, up/down/focus/color/beam times and delays, follow/hang/link, parts, notes.
- Events when a cue fires (`/eos/out/event/cue/<list>/<cue>/fire`) and change notifications (`/eos/subscribe 1`).
- UIDs that stay the same across saves, so a re-sync can match items.

What it does not give: the channel levels a cue holds. So recorded levels still come from sACN while the cue plays;
the console supplies the structure around them.

Uses, in order of value:
1. Map recorded raw levels to fixtures through the console's patch (the gap noted above).
2. Cue-triggered STEP: the cue fire event adds the cue (with its Eos number and label) instead of a key press, and
   the cue's timing fills the cue's fade.
3. Live import-from-console option for the Eos importer (patch, groups, palettes, cue lists with labels).

## Snapshot import into the show (built Dec 21)
Goal: a SNAPSHOT (or one STEP cue) becomes a look in the show, so a running console's picture can be taken over.

Flow: sACN page, CAPTURE panel above the slot card (SNAPSHOT / STEP / TIMELINE / STOP and the capture list). IMPORT on a
snapshot or STEP row opens a preview (units, ALL CUES or one cue); IMPORT n LOOKS writes. One look per cue (and per space
if fixtures span spaces), id `cap-<capture>-<n>`, `source: "capture <name> cue <n>"`, tag `captured`. One undo step
(Setup lock required). API: `POST /api/capture/import { id, unit: 255|100|pct, cue?, space?, apply }`; `apply:false` previews.
Code: `look/capture_import.rs`, `look/levels.rs`.

Mapping (levels are merged on the wire: priority, then HTP):
- Address with a patched fixture: slots of that fixture's mode are decoded back to params (intensity, colour, pan/tilt...).
  Inverse of `profile::render_fixture`. 16-bit slots join coarse + fine. Slots with `points` use the nearest point.
  Slots with `fixed` are skipped. Emitter, bicolour and xy modes: decoded to the raw slot params only (no reverse colour
  maths); listed as RAW in the preview.
- Fixture dark (intensity 0, or all emitters 0 with no dimmer slot): left out. Mode without a dimmer slot: intensity = brightest
  emitter, emitters rescaled to it. Bicolour (warm/cool) modes: not decoded, listed as SKIPPED. Non-intensity params at home are left out.
- Address with no patched fixture: dropped, counted and listed in the preview (AC, Dec 21).
- Priority is not imported. The look plays at the show's own priority.
- Universes the show does not own: listed, not imported.

Level units (one Rust converter; the API returns the preview already converted, no JS twin):
- DMX: 0-255 integer.
- 100: 0-100 integer. `n100 = round_half_up(dmx * 100 / 255)`.
- PCT: 0-100 with one decimal. `pct = round_half_up(dmx * 1000 / 255) / 10`.
- Back to DMX: `dmx = round_half_up(v * 255 / 100)`, clamped 0-255. 100 -> 255, 50 -> 128, 1 -> 3.
- Round trip DMX -> 100 -> DMX is lossy (255 steps vs 101). Stored capture levels stay DMX; conversion happens only on
  view and on import. Look values in the show are 0-100 (PCT, as the engine uses). Import always stores PCT; the units
  choice sets display and rounding of the preview only. Hex stays a view option.

Tests: converter edges and every-byte PCT round trip; import round trip through `render_fixture` (dimmer + cct, RGB with no dimmer).

TIMELINE button hidden on the sACN page (Dec 21, AC): not useful for a full show (200 000 event cap is minutes of busy play). Code, API and LABS > PLAYER replay stay.

Not built: bicolour decode, xy/hue colour-model reverse, import of TIMELINE captures, CLI words.
