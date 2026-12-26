# 3D viewer: scope

Status: option A built (MODEL button, `POST /api/viewer/model`). B and C not started.

## What exists

`/viewer` is a three.js page (three vendored in `public/viewer/vendor/three`, 852 KB, no build step) taken from the KGO 3D studios viewer. It already has:

- Rig from a viewer pack (`model.glb` + `rig.json`) or from fixture `map` on a plain floor.
- Live and STAGE levels, beams, lit set, footcandle pins and map, X-RAY, PACK/PLAIN.
- Room builder (`/viewer/room/editor/`) that writes the pack from a room spec. Spaces, pipes, areas, set pieces, cyc, fixtures.
- Imports that fill the room: Eos ASCII, MVR/GDTF positions.
- Demo mode ships a 3-studio room (`demo-room.json`) built into a pack at start.

## Gaps

| Gap | Effect |
|---|---|
| Models come only from the room builder boxes or a hand-made `model.glb` | No import of a real studio model |
| MVR import takes fixtures and positions, not scene geometry | A Vectorworks/MVR studio loads without its walls and set |
| One page, one app | Not reusable in trackit_v2 or kgoes |
| KGO 3D repo (`ac-pcr1/kgo3D`) is not in this session's GitHub scope | Not compared against its current code; the viewer header says the fixture heads, beam and light model were ported from it |

## Options

| | Path | Cost | Trade |
|---|---|---|---|
| A | Keep this viewer. Add GLB/glTF drop-in as the room (replaces the box room), fixtures still from the show map and rig | Small | Works today for any modelled studio |
| B | A + MVR scene geometry (GeometryFile 3DS/glTF inside the MVR zip) | Medium | One file from Vectorworks gives rig and set |
| C | Package the viewer as an ES module (`mount(el, {levels, rig, room})`) for React hosts | Medium | trackit_v2 and kgoes embed it; QLX page becomes a thin host |
| D | Adopt KGO 3D whole | Large | Brings building, cable, cameras, jib, cue player; QLX does not need them |

## Recommendation

A, then C. A is days not weeks: the loader and pack format are there. C is only worth it once a second app needs 3D; the module boundary is `levels` in, `rig` + `room` in, nothing else. B after A if the studios are modelled in Vectorworks. Not D.

## Option A as built

- MODEL, FT or M, pick a `.glb`. The browser loads it, takes the floor rectangle, and posts the file with `rig.plan`. Server checks GLB header and length, 50 MB cap, Setup PIN. Not available in the demo.
- Fixtures are placed from the show plan map (x, y %) over `plan`; head height from `plan.trim` or the fixture's `map.trim`. No per-fixture rig positions.
- One model holding several studios: the rectangle is the whole model. Edit `plan` in `rig.json` per studio, or use `show`/`hide`/`clip`.
- The old room (`room.json`, box model) is kept in `.prev/`; the room editor link hides.

## What a model can say about itself

Optional, in the GLB: `scenes[0].extras.qlx`. MODEL copies it to the pack's `rig.json`.

| Key | Value |
|---|---|
| `units` | `ft` or `m`. Wins over the FT / M buttons |
| `name` | Shown as the pack name |
| `plan` | `{ min: [x, z], max: [x, z], trim }`, model units: the show's plan map covers this rectangle |
| `camera` | `{ pos, target }`: what FRAME shows |
| `layers`, `xray` | As in `rig.json`: node name prefixes. Without `xray`, X-RAY fades the parts named wall, ceiling, roof or door, else the tall thin parts on the outline |
| `lights` | `{ "<fixture id>": [x, y, z, aim x, aim y, aim z] }`, y up, z down the plan. MODEL writes them to `rig.fixtures`. A light with no position in the show hangs there; one saved in the show wins, and MODEL POSITIONS drops it |

## Editing positions

- `edit.js`: tool, selection, pending changes, undo, SAVE. `positions.js`: show map to feet and back, no page or three.js (`test/viewer-positions.test.mjs`). `tools/viewer-smoke.mjs` runs it all in a browser.
- Saved per fixture as `map { x, y, trim, aim, target }` through `POST /api/viewer/map` (Setup PIN). `target` is `[x %, y %, height ft]` and wins over `aim`.
- Moving a light keeps its aim point. A trim alone writes no aim.
- A pack with `rig.fixtures` and `area` (`{ min: [x, z], max: [x, z] }`, the room's rectangle) works the same way: its positions are where the lights start, edits go to the show.
- A pack with `rig.fixtures` and no `area` (the room editor's) can be picked and read, not changed: those positions belong to the room.
- LIGHT is a picture, not a reading: what lands on each target from every bank is added up and the whole picture steps down past `KEY` (`fc.js`, `holdBack`), so a full rig keeps the set's shape. Footcandles don't use it.
- The map's scale is AUTO (the first of 50, 100, 200, 500, 1000, 2000 FC that holds all but the hottest 2%) or fixed.
- FILTER hides lights by universe and type, in this browser, by show. Dimmers split in two: with a name (a practical, a work light), and with only their number (a hot circuit). It changes the picture and the footcandles, never the output.
- No CLI commands: the page has no command line, and every action has a button.

## Open

1. Which models exist for KGO/other studios: GLB, MVR, Vectorworks only?
2. Is the "framework" the trackit_v2 / kgoes React apps, or the Q-LX panel?
3. Need KGO 3D access (`ac-pcr1/kgo3D`) added to the project to check what to reuse.
