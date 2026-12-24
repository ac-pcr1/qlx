# Backups

Three layers, each answers a different question.

| Layer | What | Where | Answers |
| --- | --- | --- | --- |
| UNDO | 50 edit steps, until restart | memory | "I just did the wrong thing" |
| HISTORY | A copy at each point worth going back to (save, open, import, restore, start, big delete), last 100, named versions kept | `<show>.history/`, SHOW page > HISTORY | "Go back to before that import" |
| BACKUPS | A copy on a clock, own retention, optional second folder | `<show>.backups/`, SHOW page > BACKUPS | "The disk died / someone overwrote the show last week" |

## RESTORE PART

HISTORY row, BACKUPS row and SHOW > RESTORE PART… (a file) read a copy without opening it. Tick parts, MERGE or REPLACE each, untick single items, then APPLY. The live show goes to HISTORY first (`before part restore …`); UNDO steps back one apply. A result the show checker refuses (patch overlap, a look or group pointing at something missing) is not applied: tick the part it points at too. KEEP BOTH (RENAME) keeps the live item and brings the source copy in under a free id (looks, overlays, FX, palettes). ADD NEEDED ticks the parts the picked ones point at. SHOW > EXPORT PART… writes chosen parts of the live show to a show file. Design: `docs/design/part-restore.md`. API: `POST /api/part/read`, `/review`, `/apply`, `GET /api/part/export` (Setup).

## BACKUPS

Per machine, in `<show>.backup.json` (SHOW page, Setup PIN to change).

| Setting | Default | Note |
| --- | --- | --- |
| ENABLED | on | first copy one minute after start |
| EVERY | 60 min | 5 to 1440 |
| KEEP | 48 copies | newest N |
| KEEP DAYS | 14 | 0 = no age limit; the newest copy is always kept |
| FOLDER | blank | blank = `<show>.backups/`; a full path otherwise |
| ALSO COPY TO | blank | a second full path (network share, a Google Drive / OneDrive / Dropbox sync folder). Same file names, same retention. |

Nothing is written when the show equals the newest backup. BACK UP NOW always writes. A backup is a plain `.qlx.json`:
OPEN SHOW reads it, RESTORE puts it live and first saves the live show to HISTORY (`before backup restore`). Names:
`<iso>__scheduled.qlx.json`, `__manual`. Copies named `.named.` are never pruned. Only files with these names are listed and
pruned: other shows in the same folder are left alone. A second folder that was down gets the newest copy when it is back. A failed write (folder missing, share
down) shows in the BACKUPS panel and in the trigger log (at most every 10 minutes).

API: `GET /api/backup`, `POST /api/backup {set}` (Setup), `POST /api/backup/now` (Setup), `GET /api/backup/file?file=`,
`POST /api/backup/restore {file}` (Setup). Code: `look/backup.rs`.

Each copy of an A/B pair backs up on its own clock to its own folder (the show is the same on both).

## Not built yet

- **Backup to the S3 / cloud locations** (SETTINGS > SYSTEM > STORAGE). Waits for the S3 location work; today point ALSO
  COPY TO at a sync folder or share. When it lands, a BACKUP TO location setting uses the same file names and retention.
- **Git backup (Phase 3 plan item).** Commit show versions to a git repo so the history is diffable and lives on a
  remote. Plan: a data folder `<data>/show-git/` (a repo); one commit per scheduled backup that changed, message
  `QLX <show> v<rev> <why>`, the show as pretty-printed JSON with sorted keys (small diffs), plus `<show>.pair.json`
  with the key removed; optional `remote` (a URL the machine can already push to, credentials from the machine's own git
  config, never stored by QLX); push after the commit, failure shown in the BACKUPS panel and never blocks the show;
  RESTORE FROM COMMIT lists `git log` and restores a revision. Uses the system `git` binary, not a crate. Decide with
  AC: one repo per show or one per machine, and whether show files with fixture-library data are large enough to need
  splitting.
