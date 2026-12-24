# PROGRAMMER WORKFLOW

One line per step. Every button posts the same line you could type. Nothing needs hover. Checked against the Rust server on the sample show, Dec 16 2026.

WORKS = in the build now. PLANNED = designed (docs/design edit-pages, CLI plan), not built.

## 1. Select
| Line | Does | |
|---|---|---|
| `GROUP keys`, `CH 101 THRU 110`, `+ CH 106`, `- CH 105` | build the selection | WORKS |
| `CLEAR` | empties the programmer; the selection stays | WORKS |

## 2. Set values
`AT 70`, `CCT 3200`, `XY x y`, `HUE 40`, any param word. Goes to the PROGRAMMER (stage only while the space is off air). WORKS.

## 3. Apply a palette or preset
| Line | Does |
|---|---|
| `CP 5` / `IP 3` / `PRESET 7` | apply to the selection |
| `PALETTE name` | same, by name (unnumbered) |
| `HUE CP 5` | one parameter from CP 5 |
| `AT CP 5` | same as `CP 5` |

WORKS. Rules:
- A palette applies only to fixtures stored in it. Selection outside it: `NO CP5 IN SELECTION`.
- Nothing selected: `CP 5` opens the palette as the record target (bar shows it). Nothing is applied.
- PALETTES page: tap a row posts its noun. Selection: applies. No selection: opens. PROGRAMMER page: PALETTE… dropdown posts the same noun.
- Detail edits on PALETTES (cell values, colour picker, REMOVE) save direct, not through the line. PLANNED: put them on the line.

## 4. Record
Works from any page. Needs a selection or programmer values; otherwise `NOTHING SELECTED`.

| Line | Records |
|---|---|
| `RECORD LOOK name` (or number) | programmer as a look. `STAGE` records what is on stage |
| `RECORD OVERLAY name`, `RECORD FX name WAVE` | overlay, FX |
| `RECORD GROUP 7` | the selection as group 7 |
| `RECORD CP 5` / `IP 3` / `PRESET 7` | colour, intensity, all parameters |
| `RECORD SAFE` | work lights |

Number or name in use: asks `REPLACE?` once. Answer on the bar, or end the line with `REPLACE` or `!`. `LABEL text` goes last: `RECORD CP 5 LABEL Warm`. WORKS.

## 5. Open, then bare UPDATE / RECORD
`LOOK name` (or `OVERLAY`, `FX`, a palette with nothing selected) opens it. Bar shows it. WORKS.
- `UPDATE` writes the programmer into the open item. Over palette values it asks PALETTE or THIS LOOK ONLY (per docs/CLI.md; only `UPDATE ONLY` checked here). `UPDATE ONLY` keeps the palettes unchanged, `UPDATE PALETTE` changes them.
- `RECORD` bare on an open item asks `REPLACE`.
- `RECORD LOOK` / `RECORD OVERLAY` stores only the programmer (or the stage with `STAGE`). Nothing is copied from the open item.
- `RECORD LOOK` / `RECORD OVERLAY` leaves what it recorded open, so the next `UPDATE` goes there.
- One open item: PLAYBACK, FX, RUN > EDIT and the command line all set it.
- `UPDATE CP 5` updates a palette from the programmer, any page.
- `EDIT` page button = TAB 2. PLANNED: a CUE as the open target, `RECORD LOOK` label on the EDIT record button.

## 6. Looks use palettes
A look stores the palette reference, not the values. `UPDATE CP 5` changes every look that uses it. PALETTES detail shows USED BY: looks, overlays, FX. WORKS. PLANNED: USED BY on the look side and a count on each palette row.

## 7. Play back
| Line | Does | |
|---|---|---|
| `TAKE warm1`, `TAKE LOOK warm1 TIME 3` | jump to a look | WORKS |
| `BACK` | undo the last TAKE | WORKS |
| `GO` | alias of TAKE; alone: `TAKE WHAT` | WORKS |
| `GO` alone advances the cue list; `TAKE CUE 2/5` jumps | | PLANNED |
| `CUE`, `SUB`, tracking, STACK page | | PLANNED: not in this repo yet |

## Not done
- Palette picks on SUBS: there is no SUBS page here yet.
- Applying a palette from PALETTES with a selection that is not in it only toasts the error.
- Palette detail edits bypass the line (section 3).
