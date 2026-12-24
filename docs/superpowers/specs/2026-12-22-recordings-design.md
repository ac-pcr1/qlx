# Recordings and snapshots (design, approved by AC 2026-12-22)

## Why
Play a moving sequence made elsewhere (another console, a lighting program, a visiting designer) on air as easily as a
look. Snapshots of QLX's own stage are already `RECORD LOOK name STAGE`; they only need a button.

## Goals
- A captured sACN stream can be saved as a **recording**: named, numbered, in a space, trimmed, loop or play once, with
  fade in and fade out.
- Fire it from RUN, the command line (`TAKE REC 5`), Companion and Stream Deck.
- A look TAKE, BACK or RELEASE ends it with the look's fade; `!!` cuts it (the effects rule).
- BLACKOUT and WORK LIGHTS always win. GM dims its intensity.
- It carries on after failover.
- A SNAPSHOT button on RUN that records the stage as a look.

Non-goals: editing recorded levels, audio, timecode, Art-Net or DMX input, step cue lists (they stay in the LABS
player), mapping recordings to fixtures.

Anti-goals: a recording that keeps output through a BLACKOUT or a look take; a backup machine that goes dark because it
lacks the data.

## Approaches
1. Grow the LABS raw player. Smallest, but it sits outside the look engine: it ignores GM and BLACKOUT, takes do not
   end it, and the backup machine knows nothing of it.
2. **A recording layer inside the look engine (chosen).** Takes, GM, BLACKOUT, commands and failover apply because it
   is one more thing the engine plays.
3. Convert recordings into looks and effects through the patch. Editable, but it loses timing and needs fixture
   mapping that does not exist.

## How it behaves
- **Source:** a TIMELINE or SNAPSHOT from the sACN page's REC (already built). SAVE AS RECORDING copies it; deleting
  the capture afterwards does not touch the recording.
- **Stored:** settings in the show file, `recordings.<id>`: `name`, `number`, `space`, `in`, `out` (seconds),
  `loop`, `fadeIn`, `fadeOut`. Levels in `<show>.recordings/<id>.json`, never changed after saving. Trim is applied at
  playback.
- **Output:** while playing it replaces, in its space only, each universe it recorded that the space uses. It fades
  between the engine's levels and its own. Looks and effects keep running underneath.
- **One per space.** Firing another replaces it, fading over the new one's fade in. Firing the running one does nothing.
- **Play once** releases itself, with its fade out, at the out point. **Loop** returns to the in point. A SNAPSHOT
  holds until released.
- **Failover:** what is playing is part of the running state the pair already copies; settings travel with the show.
  The follower fetches any level data it lacks from the leader when it copies the show, before it is needed. A missing
  file plays nothing (the look shows) and logs an error.
- **RUN:** a RECORDINGS tab beside OVERLAYS and FX, KILL beside a running one. The phone page lists what is playing.
- **EDIT:** a RECORDINGS page: name, number, space, in, out, loop, fades, delete.

## Calls made here (change if wrong)
- Playing once releases at the end rather than holding the last frame.
- A recording drives whole universes of its space, including fixtures the show has not patched.
- Firing a recording does not stop running effects; they show again when it ends.

## Testing
Engine tests for the behaviour above, a pair test for failover, a screen test for RUN and EDIT. Not provable here:
a real console as the source, and real fixtures.
