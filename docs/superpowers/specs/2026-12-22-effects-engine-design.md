# QLX effects engine: design

Status: approved by AC, 2026-12-22. The demonstration centres on Colour Wave and Colour Punch.

## Intent

QLX's effects are a work in progress. The old effects bus becomes the one effects layer, called FX: effects run over the look on air, with their own master, until the look changes. Behind it, build one new engine that takes the good ideas from DMX Core 100: named generators with their own sliders, and a graph that shows what an effect will do before it reaches the rig. QLX stays a broadcast controller driven by automation.

## Goals

- There is one kind of effect and one list of them, FX. The separate show FX (wave, chase, random) goes away; bus recipes (pulse, wash, chase) become effects of the new engine.
- First use: colour waves, and colour punches for special events (a local team's win, the Super Bowl).
- Room for other venues to get different effects by adding generators.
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
- A wave or punch differs between the two machines of a pair, or jumps when the rate changes or the follower takes over.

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

`RATE FX` sets speed for every generator; for a punch that is how fast the hits repeat.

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
| `exclusive` | As today |

`RELEASE` stops every running effect. No effect outlives a released look (AC, 2026-12-22), so `survive` is dropped. A take or BACK ends every effect too, with the look's fade; `!!` cuts them; `stopOnTake` has no effect (AC, 2026-12-22). Overlays leave effects alone.

Colour Wave and Colour Punch colours are hue and saturation or a saved palette (`{ "preset": id }`), each with its own level (default 100). A palette is read per fixture; a fixture it leaves out takes its first colour.

Targets are saved with the effect, as today. Running one effect on whatever is selected is not in this version.

### Generators

First, for the KGO show:

| Generator | Sliders |
|---|---|
| Colour Wave | 2 or more colours, blend (straight across, or round the colour wheel), shape, speed, spread, direction |
| Colour Punch | 1 or more colours, number of hits, attack, hold, decay, time between hits, spread |

**Colour Wave** takes a list of colours, so two team colours can alternate without passing through colours in between. Loops until released.

**Colour Punch** is a hit: it comes up over the look and any running wave, plays its count, and releases to what was underneath without a `RELEASE`. A count of 0 repeats until released. It defaults to a higher priority than a wave.

Also carried over, so nothing the bus does today is lost: Pulse (intensity) and Chase (steps). Fixtures that cannot do colour are left alone by the colour generators.

Also in this build, after the two above and not the focus of the demonstration:

| Generator | Sliders | Changes |
|---|---|---|
| Random | parameter, low/high or size, smoothing, speed | one parameter |
| Fire | amount, speed, colour shift | intensity; colour optionally |
| Flicker | amount, speed, how often it dips | intensity |
| Lightning | flashes per strike, decay, peak, speed | intensity |
| TV | amount, scene length, colour amount | intensity; colour optionally |

Intensity-only generators keep the fixture's own colour.

### One calculation

Each generator is a pure function in Rust: settings, seed, fixture position and time in; values out. The output loop and the graph both call it. The browser does no effect arithmetic.

- `POST /api/fx/preview` takes an unsaved effect and returns sampled values for a time window. It changes nothing and sends no DMX.
- The panel draws level against time as a graph, and, for colour effects, a colour strip per target over the same time window. For a punch the window covers all its hits and the release. A marker sweeps while previewing.
- The graph shows up to four of the targets, so spread is visible.

### Running

Each space holds one list of running effects; the show FX list is removed. The FX grand master (`FXGM`) scales all of them. TEST in the editor runs the saved effect on stage, as it does now.

### Controls

`TAKE FX`, `RELEASE FX`, `STOP ALL FX`, `RATE FX`, `RECORD FX` and `FXGM` keep their words. `BUS name` keeps working, the same as `TAKE FX` / `RELEASE FX`, so existing triggers and keys work when an effect has the same name. Stream Deck, Companion export, kiosk and phone pages list the new effects.

### Old show data

A show that still has `fx` or `effectsBus` loads. Those sections are ignored with a warning and left in the file as they are; nothing reads them. Looks, overlays, groups and palettes are untouched. The sample show and demos get new effects, including one wave and one punch.

## Testing

- Each generator: same inputs give the same output; output stays within range; rate change does not jump.
- A punch releases by itself and leaves the look, and any wave under it, as it was.
- Preview samples equal the engine's frame values at the same times.
- Two copies of the pair draw the same frame for each generator.
- Command parser corpus updated for the changed effect lines.
- Browser check of the editor and graph. Real fixtures are needed to judge how waves and punches look, including on camera.

## Build order

1. Generator interface, with Colour Wave and Colour Punch on the existing bus.
2. Preview route and graph editor.
3. Pulse and Chase moved over, commands and triggers checked, show FX and old code removed.
4. Random, Fire, Flicker, Lightning, TV, one at a time.

## Left to the builder

Module layout, sample rate and window of the preview, slider ranges and defaults, graph styling within QLX's design system, and the exact noise recipe for each generator.
