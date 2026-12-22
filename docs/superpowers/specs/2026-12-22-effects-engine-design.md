# QLX effects engine: design

Status: draft for AC's approval. 2026-12-22.

## Intent

QLX's effects are a work in progress. Replace them with one effect system that takes the good ideas from DMX Core 100: named generators with their own sliders, and a graph that shows what an effect will do before it reaches the rig. QLX stays a broadcast controller driven by automation.

## Goals

- One effect system in place of today's two: show FX (wave, chase, random) and FX bus recipes (pulse, wash, chase).
- Ready-made generators usable on a set: Fire, Flicker, Lightning, TV.
- A graph that redraws as sliders move and matches the real output.
- Operators and automation start and stop effects the way they do now.
- The A/B pair draws the same frame.

## Not goals

- Effects driven by sound, beat, tempo tracking or an incoming signal. An effect runs on its own speed or timing. Triggers only start, stop and re-rate it.
- Keeping existing effects. They may be discarded (AC, 2026-12-22).
- Recording, snapshots, outgoing events and wired DMX. Each is a separate later piece of work.
- Scripted or plugin generators.

## Anti-goals (failure even if it works)

- The graph shows one thing and the lights do another.
- An effect change breaks looks, overlays, TAKE, or a Stream Deck or RossTalk trigger.
- Fire or Lightning differs between the two machines of a pair, or jumps when the rate changes or the follower takes over.

## Constraints

- Phase stays clock-anchored, never counted from frames. Random values come from a hash of seed, fixture and cycle.
- Written from DMX Core's visible behaviour and public documentation only. No decompiling; no copied code or assets.
- Nothing changes on anything on air. On-air runs from `qlx-dev` until cutover.
- Effects no longer match `qlx-dev`. Its effect parity tests are replaced by the new engine's own tests.

## Approaches considered

| Approach | Gives | Costs |
|---|---|---|
| A. Graph on today's effects | Live graph, smallest change | No new generators; two systems remain |
| B. Add generators to today's engine | Graph and generators, existing shows unchanged | Keeps two systems and their differences |
| **C. New engine (picked)** | One model for every effect | Largest change; old effects are dropped |

AC picked C: existing effects do not need to be kept, which removes most of the reason to prefer B.

`RATE FX` sets speed for every generator; for Lightning that is how often it strikes.

## Design

### An effect

Saved in the show under `effects`, edited in one place, undoable:

| Field | Meaning |
|---|---|
| `name`, `number`, `space` | As other show objects |
| `generator` | One of the list below |
| `settings` | That generator's sliders |
| `targets` | Ordered groups or fixtures. The order drives spread |
| `spread`, `order` | Phase offset across the targets |
| `in`, `out`, `duration` | Fade in, fade out, stop by itself (empty loops) |
| `priority`, `merge` | Stacking; HTP or LTP |
| `exclusive`, `stopOnTake`, `survive` | As today |

Targets are saved with the effect, as today. Running one effect on whatever is selected is not in this version.

### Generators

| Generator | Sliders | Changes |
|---|---|---|
| Wave | parameter, shape, low/high or size, speed | one parameter |
| Chase | steps (levels, colour or palettes), crossfade, direction, speed | what the steps hold |
| Random | parameter, low/high or size, smoothing, speed | one parameter |
| Fire | amount, speed, warmth shift | intensity; colour optionally |
| Flicker | amount, speed, how often it dips | intensity |
| Lightning | strikes per minute, flashes per strike, decay, peak | intensity |
| TV | amount, scene length, colour amount | intensity; colour optionally |

Pulse becomes Wave on intensity. Wash becomes Wave on hue, or Chase. Fixtures lacking a parameter are skipped for it. Intensity-only generators keep the fixture's own colour.

### One calculation

Each generator is a pure function in Rust: settings, seed, fixture position and time in; values out. The output loop and the graph both call it. The browser does no effect arithmetic.

- `POST /api/fx/preview` takes an unsaved effect and returns sampled values for a time window. It changes nothing and sends no DMX.
- The panel draws level against time as a graph, with a colour strip under it when the effect changes colour. A marker sweeps while previewing.
- The graph shows up to four of the targets, so spread is visible.

### Running

One list of running effects per space replaces the show FX list and the FX bus list. The FX grand master (`FXGM`) scales all of them. TEST in the editor runs the saved effect on stage, as it does now.

### Controls

`TAKE FX`, `RELEASE FX`, `STOP ALL FX`, `RATE FX`, `RECORD FX` and `FXGM` keep their words. `BUS name` stays as an alias of `TAKE FX` / `RELEASE FX`, so existing triggers and keys work when an effect has the same name. Stream Deck, Companion export, kiosk and phone pages list the new effects.

### Old show data

A show that still has `fx` or `effectsBus` loads. Those sections are ignored with a warning and left in the file as they are; nothing reads them. Looks, overlays, groups and palettes are untouched. The sample show and demos get new effects.

## Testing

- Each generator: same inputs give the same output; output stays within range; rate change does not jump.
- Preview samples equal the engine's frame values at the same times.
- Two copies of the pair draw the same frame for each generator.
- Command parser corpus updated for the changed effect lines.
- Browser check of the editor and graph. Real fixtures are needed to judge whether Fire, TV and Lightning look right.

## Build order

1. Generator interface, with Wave, Chase and Random.
2. Preview route and graph editor.
3. Running list, commands and triggers moved over; old code removed.
4. Fire, Flicker, Lightning, TV, one at a time.

## Left to the builder

Module layout, sample rate and window of the preview, slider ranges and defaults, graph styling within QLX's design system, and the exact noise recipe for each generator.
