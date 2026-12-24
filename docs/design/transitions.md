# Transitions: what releases when

Built in Rust (`engine.rs` `release_layers`); the panel has no controls for the new settings yet. Rules per space. Current behaviour read from `engine.rs` (`fire`, `release`, `_talent`, `_reset`), Dec 17.

## Now

| Event | Overlays | FX | Talent |
|---|---|---|---|
| TAKE look (`fire`), BACK | stay | all end with the look's fade (`!!` cuts) | stay |
| RELEASE (space home) | released | released | stay |
| RESET STATE | released | released | stay |
| Assign talent to a position | n/a | n/a | replaces that position's person (already) |
| Show reload / restart | dropped if missing from show | same | restored from saved state |

Manual (programmer) values clear on TAKE unless the space is `keep`.

## Rules (proposed)

1. **Primary look change releases overlays and FX.** TAKE, GO, GOTO, BACK and a cue-list cue that changes the base look. Released with their own release times. Applies to the space of the new look only.
2. **Talent assignments release on a primary look change.** All positions in that space return to NONE.
3. **One person per position.** Assigning a person to a position replaces the old one (done). Proposed: assigning a person already on another position in the same space moves them (clears the old position).
4. **Also release talent on:** RELEASE, RESET STATE, ON AIR off for that space, PANIC.
5. **Not released:** masters, SAFE, BLACKOUT, ON AIR, the work light.
6. Each release logs one line: `TAKE NIGHT · RELEASED 2 OVL 1 FX 3 TALENT`.

## Decided (AC, Dec 17)

1. **Survive flag.** Overlays carry `survive` (default off). A flagged item is not released by a look change. No show item needs it today.
2. **Surface hit after an automation take wins.** A hit from a control surface after an automation take is kept, and is not undone by that take. It may be a manual correction of an automation error. Switch `MANUAL AFTER AUTO` (default on), under SYSTEM settings (it changes behaviour for every operator). Take source is logged: `AUTO` (RossTalk, GPIO, trigger) or `SURFACE` (panel, deck, OSC).
3. **Release at the start of the fade.** Overlays, FX and talent fade out with the look's fade, from its first frame, so they leave smoothly. A look with no fade releases at once.
4. **Re-take of the live look releases.** It is a return to zero for that look: overlays, FX and talent clear.
5. **Talent timeout 1 hour.** A talent assignment clears 60 min after it was set. User setting `TALENT TIMEOUT` (SETTINGS > USER > PREFERENCES), default 60 min, 0 = off.

Still open: exact meaning of switch OFF in 2 (proposed: a surface hit within 2 s after an automation take is treated like any earlier item and released by the next look change as usual, with no special priority).

## Built (Dec 17)

- A TAKE or BACK releases overlays, talent and stop-on-take effects (a re-take or BACK to empty: every effect) for that space from the first frame. Overlays and FX fade out over the look's fade (command fade, else the look's intensity time, else the space's); no fade = at once. Talent trims, and MANUAL where the take clears it, are part of what the look fades from (RELEASE: the programmer too). Re-taking the live look releases everything, flagged or not.
- `survive: true` on an overlay keeps it. Set from the PLAYBACK tile menu (SURVIVE LOOK CHANGE) or `fields` with `set: { survive: true }`.
- Recordings (2026-12-22) end the same way effects do: every look change ends them with the look's fade, `!!` cuts.
- Effects (2026-12-22): every look change (TAKE, BACK, RELEASE) ends every effect with the look's fade; `!!` cuts them. Overlays do not.
- RELEASE, ON AIR off and PANIC (SAFE on) also clear talent. RESET STATE keeps talent (unchanged).
- Settings, `<show>.settings.json`, Setup PIN to change: `talentTimeout` (min, 0 = off, default 60; shown on USER > PREFERENCES and SYSTEM > MACHINE) and `manualAfterAuto` (default on; SYSTEM > MACHINE > LOOK CHANGE).
- Source: RossTalk and closure inputs are AUTO; everything else, OSC included, is SURFACE. Each log entry carries `src`.
- TAKE message: `TAKE NIGHT · RELEASED 2 OVL 1 FX 3 TALENT`.
