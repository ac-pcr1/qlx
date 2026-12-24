# PATCH editor: reassign profile, fit check

SETTINGS > SHOW > PATCH. Pure logic: `public/lib/patchfit.js`. Check: `node tools/patchfit-test.mjs`.

## Layout

- Left: fixture list. Checkbox column, ALL / NONE on the find row. Row click selects one; Ctrl/Shift click or the box adds to the selection.
- Right: one inspector. FIT box first, then IDENTITY / TYPE / PLACEMENT / OUTPUT / MAP. One fixture selected: the fixture form. Two or more: the BULK form.
- Map, universe tabs, address bar, legend and NATIVE PATCH REVIEW unchanged.

## One fixture: change PROFILE or MODE

Live FIT box at the top of the form, from the form values (nothing saved yet):

| Case | FIT line | Choices |
|---|---|---|
| Fits | `U2/005–012 FITS` | none |
| Overlap | `OVERLAPS 12 (U2/005–006), 13 (U2/008)` | NEXT FREE U2/013, EDIT ADDRESS, DISCARD |
| Past 512 | `RUNS PAST 512 (ENDS 515)` | NEXT FREE, EDIT ADDRESS, DISCARD |
| Universe not in space | `UNIVERSE 9 NOT IN SPACE` | EDIT ADDRESS, DISCARD |
| No gap in the space | `NO ROOM IN SPACE FOR 8 CH` | EDIT ADDRESS, DISCARD |
| Also address collides | `ALSO U3/101: OVERLAPS 20` | NEXT FREE moves the primary and each also address that collides |
| Mode drops parameters | `NOT MAPPED AFTER: RED GREEN BLUE. SET BY 3 LOOKS, 1 OVERLAY` | none; SAVE asks once |

- NEXT FREE searches from the current address to 512, then 1 up to it, then the space's other universes in order. It never leaves the fixture's space. It fills the form; it saves nothing.
- DISCARD resets the form to the saved fixture.
- SAVE is refused with the first problem while any remain. The show file never holds an overlap, so there is no keep-and-flag choice; the server refuses it whole.
- Dropped parameters: looks, overlays, presets, home and safe keep their values; the engine ignores a parameter the fixture lacks. SAVE shows a confirm with the counts. Switching back restores them.
- New field ALSO (`2/101 3/20`) edits the extra addresses.

## Several fixtures: BULK

- Pick PROFILE and MODE. Policy: MOVE IF NEEDED (default) or KEEP ADDRESSES.
- Selected fixtures are lifted off the map and put back in address order. One that still fits stays. One that does not takes the next free gap (policy MOVE) or blocks (policy KEEP). Unselected fixtures never move.
- Preview table: ID, was, now, `KEEP` / `MOVED` / `NO ROOM` / `OVERLAP` / `PAST 512`, parameters dropped.
- SAVE is offered when a profile is picked and no row is blocked. One `fixtures` section write: all or none. DISCARD clears the selection.

## Wiring

- Selections and drafts post `PATCH ...` feedback lines to the command bar like the rest of the page.
- Every control is a button or select; no hover needed (Raritan KVM). Leaving an edited form asks DISCARD / KEEP EDITING / SAVE.

## Not covered

- Looks that name a group are not scanned for dropped parameters (groups pass values to members; the member ignores them).
- Recordings and FX are not scanned.
