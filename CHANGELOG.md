# Changelog

## Unreleased

### FX editor
- **Channel picker** in place of the TARGETS field and USE SELECTION: the space's fixtures as icons, by TYPES (in their groups), GROUPS or on the PLAN. The lens shows what a fixture can do (white, warm and cool, colour); what cannot do the effect is left out and named with the reason. Tap to add or take out, THRU for a run, a heading for all of it, UNDO PICK, CLEAR. Picked icons carry their number in the spread and show the effect's colour as it moves.
- A whole group goes in by its name, so the effect follows the group; taking one channel out leaves the rest as channels. + NEW EFFECT and the templates start on what is selected on the line.
- **Every channel is in the graph.** Up to four are a waveform each. More are a map, one row a channel in the order the spread runs, with one of them open as a waveform above it (◀ ▶, a tap on its row, or `SHOW 214`). It drew four channels of however many.
- Channels an effect does nothing on are marked SKIPPED. They still hold a place in the spread of an effect saved before, so it runs as it did, until CLOSE GAPS. New effects have no gaps.
- SORT: AS PICKED, CHANNEL or STAGE (left to right on the plan), before ORDER.
- On this page, with an effect open, a line that only selects picks its channels (`CH 201 THRU 224`, `+ GROUP 6 - CH 210`) and leaves the selection for MANUAL as it was. Also `TYPE PANEL`, `- SKIPPED`, `SORT STAGE`, `GAPS CLOSED`, `SHOW 214`, `VIEW PLAN`, `UNDO PICK`, `CLEAR CHANNELS` (F1, FX PAGE: CHANNELS).
- 0.8.2 and older open a show with SORT or closed gaps, and run those effects in the order picked, gaps and all.
- Colour effects have the waveform graph intensity effects have. Each thing an effect drives has its own line: INTENSITY, HUE, SAT, CCT, or COLOUR, which climbs through the effect's colours by their number in the list and is filled with the colour at that moment. A colour effect whose levels differ shows INTENSITY too.
- While a saved effect runs, the marker stands where the output is.
- An effect with no targets is drawn on example fixtures, marked as an example that puts out nothing. A pulse, chase or random drew nothing.
- Number fields take only what the engine takes, with the limits read from it. A key, step or slider past a limit does nothing and the range shows beside the field (typing 10 on the end of a SPREAD of 100 gave `spread must be 0..100`); a number that is not finished yet is not sent, and leaving the field puts the last good one back.
- SHAPE's buttons no longer run under the next field.
- COLOUR WAVE uses PULSE's shapes: SINE, TRIANGLE, SQUARE (SMOOTH, LINEAR, STEP before, same output), plus RAMP and SAW. `FX n SHAPE RAMP` sets it from the line. A show that uses RAMP or SAW on a colour wave does not open in 0.8.2 or older.

## 0.8.2 (2026-12-26)

### Demo shows
- Five starter shows, built into the program: small remote, film set, corporate install, TV studio, TV station (3 studios). Every install has them.
- Each starter show has 9 or more effects across its groups (colour waves and punches, chases, pulses, sparkle, fire, flicker, lightning, TV glow), with effect buttons on the kiosk pages of the corporate and TV shows.
- The desktop app's first start offers them (or an empty show) instead of loading the sample show.

### FX editor
- Picking through templates, effects and effect types no longer asks to discard when nothing was changed. A template or new effect can still be saved as it is.
- Back on a saved effect's own type, its settings come back instead of the defaults.
- A real change asks once, and the item you clicked opens after DISCARD.

### Viewer
- Lights can be picked again: a click dropped a footcandle pin whenever FC was on. Pins now drop only with the DROP PIN tool.
- A saved trim or aim stays. It was in the show file, but the viewer was never told and drew the default again.
- Tool bar: SELECT, BOX, MOVE, AIM, DROP PIN, UNDO, REDO, SAVE, DISCARD. MOVE and AIM have X, Y and height handles; with AIM, a click on the set points the picked lights there. Shift, Ctrl or ADD picks several; ALL and SAME TYPE.
- Typed X, Y, TRIM and aim point go to every picked light. SNAP 0.5 or 1 ft. Changes wait in the page until SAVE (Setup PIN), then are one UNDO step.
- Options are grouped (VIEW, LIGHT, FOOTCANDLES, ROOM MODEL) and fold away; folded at first on a small screen. TOP, FRONT and SIDE views.
- Footcandle pins are numbered, read in FC and stand on the floor. PINS shows or hides them; a list has GO TO, MOVE and remove; CLEAR ALL. They stay with their show, space and room, and a click past the floor drops none. Pins from before are cleared.
- The lit set no longer goes solid white with many lights on: the picture holds back as light adds up. EXP still sets it by hand.
- The footcandle map shows the floor through it (SEE THROUGH), and its scale fits the room: AUTO, 100, 200, 500 or 1000 FC. It stopped at 200, in white.
- The viewer draws about a quarter less each frame: shadows are redrawn only when the lights or the model change.
- X-RAY fades only the outside walls of a model that doesn't say which parts to fade. It faded the whole model.
- FILTER hides lights by universe and type (house dimmers), in the viewer only. Dimmers with a name and dimmers with only a number are separate. UNPLACED shows or hides lights with no position. Placing one no longer shifts the others.
- A model or pack can carry its units, floor rectangle, camera, layers and light positions (`docs/design/viewer-3d.md`). Channels with no position in the show hang there and can be moved.
- `fixtures.<id>.map.target` `[x %, y %, height ft]`: the point a light is aimed at. `aim` is still read, and still written for older versions. Moving a light on STAGE keeps its trim and aim.
- A viewer pack that holds none of a space's fixtures (another studio's, in `~/QLX/viewer`) no longer takes over and leaves the set dark: that space draws from the show's plan.
- Hidden viewer controls (PACK/PLAIN, trim/aim) now stay hidden.

### Demo
- Output is on in the public demo: the banner reads LIVE and DIAGNOSTICS > sACN shows the levels. Nothing is sent on any network and the demo listens to none.

## 0.8.1 (2026-12-25)

### Setup
- **OVERRIDE PIN** (SETTINGS > SYSTEM > MACHINE): an optional second PIN that opens SETUP if the Setup PIN is lost. Set from an unlocked Setup, kept as a salted hash beside the Setup PIN (never in the show), same try limit, each use logged. None is built in.

### Left running for days (the panel stopped answering until a restart)
- A connection the engine never answers (after a sleep or a Wi-Fi drop) is given up after 8 s and dialled again. It could sit on NO LINK for good.
- Every request ends. A command with no answer says `NO ANSWER: CHECK BEFORE SENDING AGAIN` after 20 s, and lines queued behind it are not sent late. A show reload with no answer is asked again.
- A fault in one request no longer ends the engine's feed to the panels, or leaves later requests failing, while the output carries on.
- The engine drops a connection that stays silent for 30 s before its request is complete (each held a thread).
- DIAGNOSTICS > OVERVIEW has THIS BROWSER · LINK LOG. The engine writes faults and lock warnings to `qlx-faults.log` beside the show; `/api/health` counts them.

### Demo
- The public demo asks for no PIN: SETTINGS is open to every visitor, and a reset puts the show and settings back. Everything outside the demo's short list of routes stays closed (paths, outputs, backup, show open, accounts, pair).
- CHANGE PIN (SYSTEM > SETUP, `POST /api/setup/pin`): needs the current PIN, 4 to 12 characters; not with `--setup-pin`. Not in the demo.

### Show files
- **RESTORE PART** (SHOW page): bring chosen parts (patch, groups, palettes, looks, overlays, FX, triggers, kiosks, decks, spaces, fixture types) from a HISTORY copy, a BACKUP or a show file into the live show. MERGE or REPLACE; same id, different content: SOURCE WINS, LIVE WINS or RENAME; what restored items need comes with them. Preview first; one UNDO step; a copy goes to HISTORY. Never removes what is up; asks again when light would move.
- **EXPORT PART**: save chosen parts, with what they need, as a show file of their own.
- Command line: `RESTORE <PART> FROM HISTORY|BACKUP|FILE`, `APPLY`, `CANCEL`, `EXPORT PART` (`docs/design/part-restore.md`).

### EDIT layout (design pass)
- PROGRAMMER: GROUPS under the channel grid; the side column runs values, IN PROGRAMMER, RECORD/UPDATE. One CLEAR PROG.
- PALETTES: PREVIEW TO STAGE, UPDATE, LABEL and DELETE are on the palette's detail panel.
- PLAYBACK editor: RE-RECORD and DISCARD under the channels. FX editor: TEST, DUPLICATE, DELETE, SAVE stay in view.
- Long names no longer push TAKE or a row menu out of reach. Muted text has readable contrast.

### Safety and output (review fixes)
- **SAFE now stops every effect** while it is on (a fixture with no work-look value could keep pulsing). Effects resume on release.
- SAFE applies over the LABS player; recordings cannot strobe while strobe is locked.
- A fault in one request no longer stops sACN output.
- TAKE, BACK and RELEASE fade from MANUAL levels and talent trims instead of dropping first.
- A clock set back no longer brings the previous look back. Recording changes no longer flash.
- KILL: STREAM TERMINATED after STOP SENDING works; USB DMX rows no longer stick DOWN; closing RDM leaves a killed or standby line dark.

### Failover (review fixes)
- A stalled, slow or one-way-linked standby no longer takes over from a live leader.
- **Both copies starting together: the newer state leads** (was always A); A on a tie or when the two hold different shows.
- Commands caught by a takeover are kept, or dropped after 3 s, never run late. Show edits and OUTPUT commands on the standby are no longer lost.
- A pair with no usable key now warns.

### Show files (review fixes)
- Backup retention deletes only backups. A missing data folder or a cut-short bucket answer no longer deletes or empties the bucket copy.
- SAVE during an edit, SAVE on a pair copy and SAVE after opening from a location write the right file.
- Malformed or very large imports fail with an error instead of hanging or crashing.

### Network (review fixes)
- Web pages on other sites can no longer run commands (deck GETs, RossTalk port). HTTPS callers cannot name their own address; parallel password tries are limited.
- A stuck panel or slow tally host no longer stalls output; kiosk open during an edit no longer hangs.

### Panel (review fixes)
- Buttons no longer ignore a press during a state update. BLACKOUT, OUTPUT and HELP work after a reconnect.
- A silent link reads NO LINK after 5 s. Typed fields survive another station's edit.
- An overlay's second tap takes it out; a used ID no longer replaces the existing item.

### Command line, install, release (review fixes)
- A typed name with a hyphen or space no longer acts on another item.
- The Linux systemd unit sends sACN with `--iface`. A release pushes its image only after the builds pass.

### Desktop
- KIOSK: corner button, Ctrl+Alt+K (F11 in the app) and `QLX.exe --kiosk` put the window full screen with no frame; EXIT KIOSK is large and always visible.

### Patch
- Changing a fixture's PROFILE or MODE shows a FIT box before SAVE: overlaps (which fixture, which addresses), past 512, universe not in the space, no room.
- NEXT FREE fills the form with the first gap that fits (same universe, then the space's others). EDIT ADDRESS and DISCARD beside it. SAVE is refused while a problem remains.
- Parameters the new mode drops are counted against looks, overlays, presets and home; SAVE confirms.
- ALSO field edits a fixture's extra addresses.
- Tick several fixtures (box, Ctrl/Shift click, ALL) to reassign profile and mode together: preview of WAS / NOW / MOVED, one all-or-nothing save.

### Effects
- Built-in effect templates in every show: colour roll, rainbow, colour wave, colour punch, pulses, chases, fire, flicker, lightning, TV. Read only, not stored in the show file.
- FX page, TEMPLATES list: pick one to open a copy in the current space, set targets, SAVE.

### Recordings
- STAGE and VIEWER show a playing recording. They drew the look under it; the DMX output was right.

### Fixtures
- Cineo Quantum Studio profiles get all 13 personalities' layouts on Eos and station import: HSIK, RGBK, with or without +/-G, 8 and 16-bit, DIM, DIM+CCT. The imported layout stays as is. Slot order other than RGBK +/-G 8-bit and the 16-bit pairing are unverified (docs/FIXTURES.md).

### Recording looks
- `RECORD LOOK` and `RECORD OVERLAY` take a name of several words or with punctuation (`RECORD LOOK Night Wash`). It was rejected as UNRECOGNIZED. The name is kept as typed; the id is a slug.
### Viewer
- MODEL on the viewer page: pick a studio `.glb` (FT or M, up to 50 MB, Setup PIN) and it becomes the room. Fixtures sit on the show's plan map over the model's floor rectangle; TRIM and AIM edits still save. Replaced files go to `.prev/`.
- `rig.json` `plan { min [x, z], max [x, z], trim? }` sets that rectangle; edit it by hand when one model holds several studios. `POST /api/viewer/model`.

### Demo
- Default demo show is a made-up TV station: Studio A (desk, couch, weather wall, cyc, accents), Studio B1 and B2. 57 fixtures, 4 universes, 18 looks, 17 palettes, 6 overlays, 15 FX, GPI/RossTalk/closure triggers, 3 kiosks, 6 talent.
- Demo opens with a 3D room for all three studios in the viewer.

## 0.8.0 (2026-12-24)

### Release
- Release workflow can leave the Mac jobs out: repository variable `RELEASE_SKIP_MAC=1`, or `skip_mac` on a manual run (docs/RELEASE.md).

### sACN
- Universe discovery (E1.31-2018) is sent every 10 s on each sACN adapter.
- The sender ID (CID) stays the same across restarts (`sacn-cid.json` in the data folder, per machine).

### FX editor
- Typing in the effect name no longer drops focus to the command line.
- Picking an option inside an edited form (SPEED unit, select lists) no longer asks DISCARD UNSAVED CHANGES.

### Recordings and snapshots
- SAVE AS RECORDING on the sACN page turns a TIMELINE or SNAPSHOT capture into a recording for one space.
- Each has a name, number, IN and OUT, loop or play once, fade in and fade out (EDIT > RECORDINGS).
- Play it from the RECORDINGS tab on RUN, `TAKE REC n` / `RELEASE REC`, or a deck or Companion key. A look change ends it with the look's fade; `!!` cuts it.
- It replaces the levels of the universes it was recorded on, in its space, over whatever looks and FX are doing there.
- On a backup pair the other copy fetches the levels and carries a playing recording through failover.
- SNAPSHOT on RUN records what is on stage as a new look.

### Effects
- One effects section, `effects`, replaces the show file's `fx` and `effectsBus`. The old sections are ignored with a warning and left in the file.
- New generators: COLOUR WAVE and COLOUR PUNCH. PULSE, CHASE and RANDOM carry over, and FIRE, FLICKER, LIGHTNING and TV are new; those four shape intensity and keep the fixture's colour. Each is edited on the FX page with a live graph.
- Every look change (TAKE, BACK, RELEASE) ends every effect; `!!` cuts them. Stop-on-take and `survive` are gone.
- RUN and the phone show one FX list; FX BUS is gone.
- Colour waves and punches: a level per colour, and colours from saved palettes.
- Effect library numbers keep their decimals.
- FXGM now scales every effect, however it was started.
- An effect stopped by a look change or RELEASE fades with the look, not over its own OUT time.
- A counted colour punch fires again on a second key press. A trigger or kiosk key naming an old effect warns and does nothing.
### Trigger log
- **Trigger log shows timer endings:** when an effect, overlay or recording finishes, or a talent assignment times out, the log gets a row from `timer`.

### Changed
- sACN feedback table: PRI column only shown where live sources on the universe differ in priority.
- sACN page: CAPTURE panel moved above the slot card. IMPORT on a snapshot or STEP capture writes looks (one per cue) through the patch; preview first; units 0-255, 0-100, PCT. Unpatched addresses dropped and listed. See docs/design/capture.md.
- Panel no longer logs a 404 for `/api/demo` on a normal server (fixes the `wasm` browser check).
- Setup rail: FULL or SHORT on every page (toggle on the rail, SYSTEM > PREFS > RAIL, per browser). PATCH no longer folds it alone; SHORT shows an icon and the TAB number.
- Setup unlock: password-manager and browser autofill blocked on PIN, name and code fields; NAME field hidden until an account exists.

### Development
- Command line tests: palette lines, near-miss typos (no panic, message and span valid), every help example fails only for show state.
- DEV NOTES (Cargo feature `dev-tools`, off by default): NOTE button / `NOTE text` saves panel image, state and text to `.dev-notes/inbox`; `/fix-notes` works through them. LABS > DEV NOTES. See docs/DEV-NOTES.md.
- Dockerfile: build arg `CARGO_FEATURES` (default empty). `CARGO_FEATURES=dev-tools` puts DEV NOTES in the image.

### Operator
- Command line: `SACN` (bare), `PAGE SACN`, `PAGE LOG`, `PAGE DIAGNOSTICS [OVERVIEW | SACN | LOG]` open DIAGNOSTICS on that tab. `DIAGNOSTICS SACN` works too.
- Stream Deck: ALERT JUMP trigger file (surface to alert page on `attn`). HOLD guard per key (Companion press-and-hold, default 1 s on BLACKOUT and OUTPUT KILL), ALERT key (flashes on output killed or pair alert), new Companion variables (`<space>_state`, `_fading`, `_fade_ms`, `any_*`, `attn`, `attn_text`). docs/STREAM-DECK.md.
- Command line: `CP`, `IP`, `PR` take a palette name as well as a number (`GROUP keys CP warm`); `PALETTE n` finds the one palette with that number; `NO CP 3 · IP 3 EXISTS` when the number is in another kind.
- Phone: SETTINGS, SHOW FILE and LABS are gone from the TOOLS menu, and setup pages do not open there (links, `PAGE` jumps, bookmarks). A phone has RUN only.
- Clicking off an edited row or form (TRIGGERS, TSL, SPACES, PATCH fixture, KIOSKS, DECK, recipes) asks "Discard unsaved changes?": KEEP EDITING, DISCARD or SAVE (also on leaving a page). An invalid entry that fails SAVE returns to the field. Moving inside the form, to its own SAVE bar, the command line or the top bar does not ask.
- Row editors (TRIGGERS, TSL and other rows with SAVE): SAVE shows only on a row with unsaved edits, marked by an amber edge. The row's ⋯ shows only on the row in focus or under the pointer; right-click still opens it.
- SETTINGS is two pages, SHOW and SYSTEM, each with a left section rail instead of a tab row. SHOW: FILE, SPACES, PATCH, TRIGGERS (+TSL), DEVICES (KIOSKS + DECKS). SYSTEM: SERVER, OUTPUTS, FAILOVER, STORAGE (+PATHS), PREFS. USER scope folded into SYSTEM > PREFS. PATCH folds the rail to two letters. Each rail item has a coloured edge (blues and teals for SHOW, rose and orange for SYSTEM) and its TAB number. Page ids, TAB numbers and PIN rules unchanged; `PAGE FILE | SPACES | DEVICES | SERVER | PREFS` added. Phone layout unchanged. LABS is SYSTEM > TOOLS (REDUNDANCY sim opens from it). DIAGNOSTICS and ABOUT stay header pages.
- OUTPUT panel: the LIVE / STANDBY / OUTPUT OFF badge and the status bar open one panel on any page. State, SEND ON / BACKUP / OFF, per-target ON / OFF, KILL OUTPUT / RELEASE, FORCE FAILOVER. Setup PIN in the panel.
- Command line: `OUTPUT ON | BACKUP | OFF | KILL [TERMINATE] | RELEASE` (Setup PIN; OFF, KILL, RELEASE ask first).

### Fixed
- Lock order between the output banner and output settings (`out_info` held the sender lock while taking the outputs lock; `apply_outputs` takes them the other way round). Could hang requests while an output change ran.

### File operations
- SAVE AS > THIS COMPUTER: FILE DIALOG opens at SAVE (desktop app: native dialog, the app writes the file; browser: file dialog where it has one). It no longer falls back to a download when no place was picked first. BROWSER DOWNLOAD is its own named choice.
- One result line for every file action: full path written, or CANCELLED, or DOWNLOAD STARTED (browser folder unknown).
- EXPORT, backup, report, log, diagnostics and Companion exports use the same save (`public/look/files.js`).
- SHOW FILE: row SAVED renamed SHOWS FOLDER; new row LAST COPY (path, time, edits since). Wording "NOT SAVED AS (NO NAME)" replaced.
- Show info: single-line NOTE is now VERSION (kept in `location.version`; an old `note` shows as VERSION). NOTES unchanged.
- Command line: SAVE, SAVE AS, EXPORT, OPEN SHOW, IMPORT.

## 0.7.0 (2026-12-16)

First tagged release of the Rust-only repo. 0.6.0 was only the engine version number; it was never tagged or published here.

### Operator
- Kiosk EXTENDED mode: allowed groups/channels, intensity, palette, colour on MANUAL; WHITE slider with a per-kiosk Kelvin or warm/cool switch; COLOUR is hue only.
- TAB as a held modifier: hold TAB, type a page number, release to jump. TAB alone still types TAB.
- Phone CONTROL: TAKE and a picked look read NEXT at press time (fixes PICK A LOOK FIRST after a look was picked).
- Stream Deck: presses refused for role are logged; docs explain the View-role cause of keys that light but do not fire.
- Slide toggles for on/off checkboxes. PATCH page scrolls and keeps NATIVE PATCH REVIEW reachable.
- Command line runs as WebAssembly in the panel (JS parser removed).

### Outputs and network
- USB DMX (Enttec Pro, Open DMX) as OUTPUTS targets. RDM over USB Pro: protocol, discovery, `/api/rdm/*` sessions.
- TSL UMD tally out (3.1 and 5.0). sACN monitor. HTTPS with local CA (rustls). RIG warnings show who holds each universe.
- Pair: sACN wire as second heartbeat, `pair_health` alerts (Companion variables, UDP out), TEST/SIMULATE FAILOVER.

### Show data
- Accounts with roles, TOTP, recovery, read-only View role.
- Locations (folder, S3, Google Drive, OneDrive, Dropbox), S3 store restore/mirror, scheduled backups with restore.
- Importers in Rust: Eos ASCII/CSV, grandMA2/3 XML, CSV patch, GDTF, MVR, Open Fixture Library, station file. Native patch/profile routes. Viewer and room builder routes.
- LABS: DMX capture and record; talent people and trims from an Eos export (empty lists and person lists hidden by default).

### Reliability, build, packaging
- Fix panel stuck on CONNECTING (engine lock taken twice in `/api/look` and `/api/state`).
- Startup banner and `/api/health` show the build commit; a lock watchdog makes a hang visible.
- `qlx-soak` soak harness. All Rust warnings cleaned up; CI fails on warnings.
- Windows installer upgrades over a running QLX. Docker build fixed and built in CI. Mac CI jobs time-boxed.
- Release workflow: Windows Setup.exe, Mac arm64/x64 dmg, engine binaries, Docker image, SHA256SUMS.

### Not verified on real hardware
Running QLX.exe and the WebView2 window, the Windows service under SCM, the systemd unit, failover between two builds, USB DMX/RDM on a real widget.
