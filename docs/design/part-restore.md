# Restore and merge by part

Status: built (phase 1 and 2). RENAME covers looks, overlays, FX and palettes in MERGE; groups, patch and spaces are SOURCE / LIVE only because other items point at them by member or key, not by one field.

## Goal

Take the live show and bring in only chosen parts of another show: its patch, its looks, its palettes, and so on. Everything not chosen stays as is. Sources: a HISTORY copy, a BACKUP, or a `.qlx.json` file. The reverse (put the live show's part into an older copy) is SAVE AS after a part restore, or EXPORT PART (below).

## What exists

| Piece | Where | Reuse |
| --- | --- | --- |
| Section merge (`merge`, `sync`, `replace`, `new`; `conflict` theirs/mine) | `look/import.rs` `merge_show` | the core of this feature |
| Review: per section added / changed / removed / same, plus show checker verdict | `import::review` | the preview diff |
| Snapshot before apply, `kept` copy, Setup undo step | `import_apply`, `replace_doc_keep` | safety snapshot and undo |
| Patch overlap check | server: `load_show` refuses overlaps. panel: `public/lib/patchfit.js` (`fitCheck`, `planReassign`) | patch merges |
| HISTORY list/read, BACKUPS list/read | `files.rs`, `backup.rs` | sources |
| Import panel with section ticks | `public/look/setup.js` (IMPORT) | UI pattern |

Gaps today:

- A `.qlx.json` dropped on IMPORT is refused ("USE OPEN SHOW"). HISTORY and BACKUPS only restore the whole show.
- `conflict` is fixed to `theirs` in `import_opts`. `mine` exists in `merge_show`, unreachable.
- No per-item choice, no RENAME, no check that a restored look's fixtures or palettes exist.
- No CLI verb.

## Sections

Same ids as `import::SECTIONS`, shown with operator names:

| Section | Doc key | Depends on |
| --- | --- | --- |
| SPACES | `spaces` | none |
| PROFILES | `profiles` | none |
| PATCH | `fixtures` | spaces, profiles |
| GROUPS | `groups` | fixtures |
| PALETTES | `presets` | fixtures or groups |
| LOOKS | `looks` | fixtures, groups, palettes |
| OVERLAYS | `overlays` | same |
| FX | `effects` | same |
| TRIGGERS | `triggers` | looks, overlays, effects |
| KIOSKS | `kiosks` | groups, fixtures, palettes |
| DECKS | `decks` | looks, triggers |

Cue lists and tracking are not in this repo yet. When they land they join as CUE LISTS after LOOKS. "Cues" in this doc means LOOKS (the numbered playback library).

Not restorable by part: accounts, PIN, pair key, settings files (`*.pair.json`, `*.backup.json`). They are not in the show document.

## Flow

1. PICK SOURCE: HISTORY copy, BACKUP, or FILE. A copy is read, never opened.
2. PICK PARTS: tick sections. Default none ticked. Per section a count line: `LOOKS 12 in source, 9 in live`.
3. MODE per section:
   - REPLACE: the section becomes the source's. Items only in live are removed.
   - MERGE: source items are added or updated. Live-only items stay.
4. COLLISIONS (same id in both, different content): REPLACE / KEEP per item, default from a section-wide choice (SOURCE WINS / LIVE WINS). RENAME gives the source item a free id (and next free number for numbered items); references inside the picked sections follow the rename.
5. PREVIEW (no write): per section added / changed / removed / same (ids, as `review` today), plus:
   - patch: an address overlap with the live patch that stays is a show checker error, named in the preview; APPLY is refused. The preview names the first free gap for each refused fixture (same rule as `patchfit.js` `nextFree`)
   - missing references: anything pointing at an id that will not exist after apply is a show checker error (named in the preview); APPLY is refused until the dependency part is ticked too
   - number collisions in LOOKS / OVERLAYS / FX / PALETTES / GROUPS
   - show checker errors and warnings on the result
6. APPLY: blocked while the checker has errors. Order: snapshot live to HISTORY (`before part restore <source>`), apply as one document swap, Setup undo step `PART RESTORE`. Output keeps running; a changed patch re-sends as for any patch edit.
7. UNDO: Setup UNDO steps back one apply. The snapshot stays in HISTORY after restart.

Whole-show open, SAVE AS and EXPORT are unchanged.

## Rules

- Server decides. The panel uses `patchfit.js` only to explain before APPLY, as in the patch editor.
- One `POST /api/part/read {from: history|backup|file, ...}` returns a token for the cached source (expires like an import). `POST /api/part/review {token, parts}` returns the preview. `POST /api/part/apply {token, parts}` re-runs the review on the server and refuses on errors. Setup PIN on all three. Reads and applies go in the audit trail used by IMPORT.
- Source file is validated like OPEN SHOW (size, JSON, `qlx` version, checker). A source newer than this build is refused.
- Source is never written.
- Section order of apply is fixed (table order) so references resolve.
- Rust only. No Node path.

## CLI

Per the project rule every page wires the command bar. SHOW page, one line each, terse:

```
RESTORE <SECTION>[,<SECTION>] FROM <HISTORY n|BACKUP n|FILE name> [MERGE|REPLACE] [KEEP|SOURCE]
```

Without a trailing confirm the line opens the PREVIEW on the SHOW page and posts the counts to the command bar. `APPLY` runs it, `CANCEL` drops it. Sections: `PATCH`, `GROUPS`, `PALETTES`, `LOOKS`, `OVERLAYS`, `FX`, `TRIGGERS`, `KIOSKS`, `DECKS`, `SPACES`, `PROFILES`. `PAGE RESTORE` jumps to the panel.

## UI

SHOW page, new panel RESTORE PART beside HISTORY and BACKUPS. Row action PART… on each HISTORY and BACKUPS row, and PART FROM FILE… in the panel. Terse labels, no tooltips beyond title text. Works with keyboard and over KVM (no hover-only). Leaving with ticks set uses the DISCARD / KEEP EDITING prompt.

## Approaches

1. **Extend import (chosen).** Add `qlx`-show sources to the existing read / review / apply and `merge_show`; add per-item choices, RENAME, reference check. Least new code, one review path, same undo and snapshot.
2. New separate engine for part restore. Duplicates merge, review and undo. Rejected.
3. Whole-show open then copy parts out by hand. Current workaround. No safety, no diff. Rejected.

## Phasing

1. Core: sources (HISTORY, BACKUP, FILE), section ticks, MERGE / REPLACE, REPLACE / KEEP per item, preview with overlaps and missing references, snapshot, undo, panel, CLI, tests.
2. RENAME with reference rewrite, auto-include of dependencies, EXPORT PART (write chosen sections to a `.qlx.json`).

Open choice for AC: whether RENAME and auto-include ship in the first PR or the second.

## Tests

- `merge_show` per section: REPLACE removes live-only, MERGE keeps them, `conflict` live-wins.
- Patch merge with overlap: refused, message names both fixtures and first free gap.
- Groups pointing at a missing fixture: apply refused.
- Apply then undo returns the exact prior document. Snapshot present in HISTORY.
- Source from BACKUP and from FILE with a newer `qlx` version: refused.
- CLI corpus lines parse and post to the command bar.

## As built (phase 2)

- RENAME: MERGE of LOOKS, OVERLAYS, FX, PALETTES. Same id with different content keeps the live item; the source copy comes in as `id-2` (`-3`…), name gets ` (2)`, number is given fresh. Items brought in by the same restore that point at the old id (`look`, `overlay`, `fx`, `preset` fields: triggers, kiosks, decks, looks) are pointed at the new one. Pointers in live items are not touched.
- Needs: `review.needs` lists sections the picked parts point at (table in `part.rs`) that the source has and are not picked. Panel button ADD NEEDED ticks them MERGE / LIVE WINS. CLI `WITH DEPS`.
- EXPORT PART: `GET /api/part/export?parts=` (Setup) returns the live show's chosen sections as a show file; panel SHOW > EXPORT PART…, CLI `EXPORT PART looks patch`.
- Overlap hint: `review.hints` names the first free address for each fixture the checker refused for an overlap.
