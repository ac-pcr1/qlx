# Restore and merge by part

Status: built (core, RENAME, auto-include and EXPORT PART). Where the code showed the first draft wrong, this page now says what the code does; see Changed while building.

## Goal

Take the live show and bring in only chosen parts of another show: its patch, its looks, its palettes, and so on. Everything not chosen stays as is. Sources: a HISTORY copy, a BACKUP, or a `.qlx.json` file. The reverse (put the live show's part into an older copy) is SAVE AS after a part restore. EXPORT PART writes chosen parts of the live show to a file.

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

1. PICK SOURCE: HISTORY copy, BACKUP, or a file (upload, or a name in the shows folder). A source is read, never written.
2. PICK PARTS: tick sections. Default none ticked. Each row shows the count in the source and in the live show.
3. MODE per section:
   - REPLACE: the section becomes the source's. Items only in live are removed.
   - MERGE: source items are added or updated. Live-only items stay.
4. SAME ID, DIFFERENT: SOURCE WINS / LIVE WINS / RENAME, per section, then per item.
   - RENAME keeps both. The source item gets a free id (`key-day-2`, or the next free channel number), ` 2` on a name that is taken, and references inside the restored items follow. An item that was identical but points at a renamed one now differs, so it follows its section's choice too.
   - SPACES and TRIGGERS can't be renamed (a space owns its universes, a trigger is a wire input): the live one stays and the preview says so.
   - A restored look, overlay, FX, palette or group whose number is taken gets the next free one. Live numbers never change.
5. BRING WHAT RESTORED ITEMS NEED (on by default, `NODEPS` off): whatever a restored item points at and the live show will not have comes from the source, in any section. A live item of the same id is used as it is, and listed when the source's differs.
6. PREVIEW (no write): per section added / changed / removed (as `import::review`), plus renames, new numbers, what was brought along, missing references, patch overlaps with the first free address, what is up that would go or change, the DMX that would change, and the show checker's verdict.
7. APPLY is refused while the show wouldn't load, a restored channel overlaps, or something that is up, in or running would be removed. If it would move light now, it needs a second yes (APPLY · OUTPUT CHANGES). Then: copy to HISTORY (`before part restore <source>`), one document swap, one Setup undo step `PART RESTORE`, one trigger log line.
8. UNDO is the ordinary UNDO: it steps back the last show edit.

Whole-show open, SAVE AS and EXPORT are unchanged.

## Rules

- Server decides. The preview, overlaps and first free address are all worked out on the server, so the command line and the panel agree.
- `POST /api/part/read {from: history|backup|file, file | data + name}` answers a token for the held source (30 minutes, three at most). `POST /api/part/review {token, parts}` answers the preview. `POST /api/part/apply {token, parts, confirmOutput, expectedShow}` checks again. Setup PIN on all three.
- `parts` = `{ sections: { looks: { mode, conflict } }, items: { looks: { day: "rename" } }, deps }`. Anything not understood is refused.
- A source must be `qlx: 1` and load with no errors. A newer format is refused.
- An edit between the review and APPLY refuses it (`SHOW CHANGED: REVIEW AGAIN`). On a pair, APPLY runs on the leader only.
- Rust only. No Node path. Closed in the public demo.

## CLI

Panel command line (handled by the panel like `SAVE` and `IMPORT`, so not by RossTalk or OSC):

```
RESTORE <PART>[,<PART>] FROM <HISTORY n|BACKUP n|FILE [name]> [MERGE|REPLACE] [KEEP|SOURCE|RENAME] [NODEPS]
RESTORE ADD|DROP|MERGE|REPLACE <PART>
RESTORE KEEP|SOURCE|RENAME <PART> [id]
RESTORE DEPS ON|OFF
EXPORT PART [<PART>,..]
APPLY        (APPLY! skips the question)
CANCEL
PAGE RESTORE
```

`HISTORY 1` is the newest copy, as the panel lists them. `FROM FILE` with no name opens the file chooser. Parts: `SPACES`, `PROFILES`, `PATCH`, `GROUPS`, `PALETTES`, `LOOKS`, `OVERLAYS`, `FX`, `TRIGGERS`, `KIOSKS`, `DECKS`. `RESTORE PROGRAMMER` is unchanged.

## UI

SHOW page, panel RESTORE PART above HISTORY. PART… on each HISTORY and BACKUPS row, PART FROM FILE… in the panel. Picks stay through page changes until APPLY or CANCEL.

## Export Part

`GET /api/part/export?parts=looks,presets` (section ids, Setup PIN) downloads `<show>-part-<parts>.qlx.json`: a show file that holds the chosen parts and what they point at, so it loads by itself. `_part` lists the chosen parts.

- Reading that file ticks those parts. A section that is there only because a part needs it reads NEEDED ONLY and refuses REPLACE, so it can't delete the rest of the live section.
- An old effect (`fx`, `effectsBus`) that a trigger or kiosk still names goes along, and stays a warning.
- Panel: EXPORT PART… on the RESTORE PART panel, PART… in the EXPORT dialog, or `EXPORT PART [<PART>,..]`.

## Changed while building

| First draft | Built | Why |
| --- | --- | --- |
| Reuse `merge_show` | `look/part.rs` does the merge; `import::review` still does the diff | `merge_show` has no section REPLACE and no per-item choice, and it merges spaces field by field |
| Restore without palettes is a warning | It is refused (with NODEPS) | The show checker treats a missing palette as an error. Only deck keys can dangle with a warning |
| Overlaps explained by `patchfit.js` in the panel | Server reports them | The command line has no other way to see them |
| DISCARD / KEEP EDITING on leaving | Picks are kept | That prompt offers SAVE, which here would mean APPLY |
| Audit trail used by IMPORT | Trigger log line | IMPORT writes none |
| Command bar parser | Panel-side lines | Like `SAVE` and `IMPORT`; the committed WebAssembly parser is untouched |
| (not covered) | Refuse to remove what is up; second yes when light would move | Output must keep running |

Not restorable by part: accounts, PIN, pair key, settings files, recordings, talent people, the show's name, location and output settings.

## Approaches

1. **Extend import (chosen).** Add `qlx`-show sources to the existing read / review / apply and `merge_show`; add per-item choices, RENAME, reference check. Least new code, one review path, same undo and snapshot.
2. New separate engine for part restore. Duplicates merge, review and undo. Rejected.
3. Whole-show open then copy parts out by hand. Current workaround. No safety, no diff. Rejected.

## Tests

`crates/studio-lx/src/look/part_tests.rs`: each mode and choice, RENAME references, dependencies, overlaps, refusals, and on a running server: output and the up look unchanged through apply and undo, undo returning the exact prior document, the HISTORY copy, HISTORY / BACKUP / file sources, the Setup PIN. Export: every part loads by itself and reads back.
