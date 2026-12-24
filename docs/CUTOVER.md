# Cutover: qlx-dev (Node) to qlx (Rust only)

Tick each box on the machine named. `[V]` = checked from the cloud (code read or CI). `[?]` = not verifiable from the
cloud; the first run is yours. No Node + Rust mixed pair test (dropped, AC Dec 15): both copies are Rust after cutover.

Machines: STUDIO = studio test PC (3x5 Stream Deck, Companion). A = failover server .140. B = its backup (<B control-room IP>).
NICs (AC Dec 15): every machine is dual-NIC. NIC 1 = control-room/facility network (panel, Companion, peer link by default). NIC 2 = the 10.x ETC lighting network, which carries sACN; addresses may change. `--iface` is always NIC 2's IP; NIC 1 may also carry sACN where needed (B studios, other external devices): set its mode per destination, not blanket OFF.
Rollback target: `ac-pcr1/qlx-dev` main (Node look server), untouched until step 9.

## 0. What is built in Rust (main f330115, Dec 15)

Built on qlx main, checked against Node in code and tests only. Every real-hardware or real-service check is `[?]`.

| Area | State | Check on the real thing |
| --- | --- | --- |
| Pair, handover, TEST/SIMULATE FAILOVER, peer routes | built | `[?]` two real machines (section 4) |
| sACN/Art-Net, per-NIC mode, priority, KILL/RELEASE | built | `[?]` sACNView (section 3) |
| sACN monitor (`/api/sacn`, RIG warnings) | built | `[?]` |
| RossTalk, closures, OSC, TSL 3.1/5.0 out (`--no-tsl` to disable) | built | `[?]` switcher, GPI, a multiviewer |
| HTTPS (rustls, 8443), local CA, `/qlx-ca.crt`, `/sw.js` | built; same `tls` folder format as Node, so a copied folder keeps tablet trust | `[?]` a tablet installs the app and opens `https://` |
| `QLX_STORE` S3 store (`look/store.rs`, same variables and keys as Node) | built | `[?]` a real bucket written by Node |
| Locations: folder, S3, sync folder, autosave | built | `[?]` |
| Importers: station, Eos ASCII/CSV, MA2/3 XML, GDTF, MVR, CSV, OFL | built (MA macros, effects, layouts, executors, timecode and binary `.show` not imported) | `[?]` a real Eos/MA file |
| Native patch/profile (in process) | built | `[?]` PATCH page by hand |
| Viewer (map, pack files), room builder and plan editor | built; pack files byte-identical to Node | `[?]` |
| Kiosks, talent, demos/wizard, state/log/diagnostics export, Companion/deck export, Setup PIN | built | `[?]` |

Deferred (not blockers, AC Dec 15; keep qlx-dev for anything that needs one):

| Item | Meanwhile |
| --- | --- |
| Cloud sign-in on real services (Google Drive, OneDrive, Dropbox): tested only against mock servers; needs client ids (`QLX_GDRIVE_CLIENT_ID/SECRET`, Microsoft app id, Dropbox app key) | use folder or S3 locations, or Node |
| Room editor magic-sheet underlay (Eos `$Patch` only is read) | use Node room editor |
| Eos map-file-only importer extras | use Node |
| Node undo-stack setup subtleties, numeric fixture-id ordering (Rust keeps document order) | check PATCH order after load |
| Frontend tests under `web/test` | none yet |
| LABS section of the app | not part of this checklist |

- [ ] 0.1 Re-run the route diff on the day (`grep` each server's `"GET /api/..."` arms); anything Node has that Rust lacks is listed above or added.
- [ ] 0.2 CI on qlx main is green (`ci.yml`: rust, versions, windows, windows-installer). [V] last seen green on 1342cc6; recheck. Latest main is f330115 and CI there is unchecked.
- [ ] 0.3 `cargo test` locally: `two_copies_pair_forward_hand_over_and_fail_over` is flaky in CI; rerun once, note result. [?]
- [ ] 0.4 Version: Rust says `0.8.0` on `/api/about`; qlx-dev is 0.6.0. Same panel Base URL contract.

## 1. Build and start one Rust copy on STUDIO

```
cargo build --release -p studio-lx          # or the Setup.exe from the CI artifact QLX-windows-setup
studio-lx --show=C:\ProgramData\QLX\data\show.qlx.json --port=8080 --iface=<lighting NIC IP>
```

- [ ] 1.1 Starts; log shows no sACN error (an unopenable sACN socket exits 1 by design).
- [ ] 1.2 `GET /api/health`: `sacn.packets` climbing, no `sacn.disabled`.
- [ ] 1.3 `GET /api/about`: version and commit as expected.
- [ ] 1.4 Panel opens at `http://<studio>:8080/`; every page loads (LOOKS, CUES, GROUPS, PALETTES, SUBS, PLAYBACK, PATCH, OUTPUTS, SETTINGS, STATUS).
- [ ] 1.5 Fire one look from the command bar; stage matches Node on the same show (same look, compare on a fixture).

## 2. Move the real show, station config and Setup PIN into /data

Rust takes one show file; everything else sits beside it as `<show>.<thing>.json`. The Director `station.json` is not used.

| Node (qlx-dev) | Rust (same folder as the show) |
| --- | --- |
| `/data/kgo/show.qlx.json` | `<data>/show.qlx.json` (copy as is) |
| `<show>.access.json` (Setup PIN hash, kiosk keys) | `show.access.json` (show `show.qlx.json` gives base `show`; same hash format, works in both) [V] |
| `<show>.pair.json`, `.settings.json`, `.state.json`, `.log.jsonl`, `.paths.json` | same names beside the show [V] for pair, settings, access |

- [ ] 2.1 Stop the Node copy (never the on-air leader). Copy the show folder from Node `/data/<station>/` (Docker volume `qlx-data`) to the Rust data folder: Windows `C:\ProgramData\QLX\data\`, Linux `/var/lib/qlx/`, Docker `/data`.
- [ ] 2.2 Sibling files are `<show base>.<thing>.json`: if the show file is renamed, rename the siblings with it. Compare the folder listing with Node's. [?] not run against a real Node data folder.
- [ ] 2.3 Start Rust. SETTINGS > SYSTEM > PATHS shows each file at the copied location.
- [ ] 2.4 Setup PIN: unlock with the existing PIN (hash carried in `access.json`). If it fails, start once with `--setup-pin=<PIN>` and change it.
- [ ] 2.5 Kiosk URLs and keys still open (`/kiosk/<id>?key=`). [?]
- [ ] 2.6 OUTPUTS: per-NIC mode ON/BACKUP/OFF carried over; open OUTPUTS and read each NIC.
- [ ] 2.7 Load the show; no overlapping-address error (Node refuses overlaps; Rust may not: eyeball PATCH).

## 3. sACN checks (STUDIO, then A and B)

Run sACNView on the lighting VLAN.

- [ ] 3.1 Standalone copy sends at priority 150 (KGO show priority) on each universe. Leader rule: a copy with no peer leads at 150.
- [ ] 3.2 Per NIC: mode ON sends; BACKUP sends at the standby offset; OFF is silent. Flip each in OUTPUTS and watch sACNView.
- [ ] 3.3 `--iface` set to the lighting NIC IP on every copy with two NICs.
- [ ] 3.4 NIC 1 (facility VLAN): sACN only where intended. Capture UDP 5568 on it: expect nothing, or only the universes meant for B studios or external devices. Anything else: set that NIC OFF or limit it with `--unicast=IP@universes`. Check the standalone-leader rule (150) does not double-send a universe another source already drives on that VLAN.
- [ ] 3.5 Look-for-look compare against Node on the same show and frozen levels: sACNView DMX values equal for 3 looks (one with FX, one with a sub). Golden frames were not yet recorded: record them from Node first. [?]
- [ ] 3.5a sACN monitor (`/api/sacn`) sees the other copy's stream; RIG warning appears when a stream is added at equal priority. [?]
- [ ] 3.6 Nodes set to hold last look on loss of data.

## 4. Rust A/B pair (A and B; no Node in the pair)

Same Rust build and same show file on both. Pair key: `openssl rand -hex 16`.

```
studio-lx --show=<show> --node=A --peer=http://<B IP>:8080 --pair-key=<key> --iface=<A lighting IP>   # on A (.140)
studio-lx --show=<show> --node=B --peer=http://<A .140>:8080       --pair-key=<key> --iface=<B lighting IP>   # on B
```

As a service: set `LX_NODE`, `LX_PEER`, `QLX_PAIR_KEY`, `LX_EXTRA=--iface=...` in `lx.conf` (see `deploy/RUNBOOK.md`) and `Restart-Service QLX`.

- [ ] 4.1 `GET /api/pair` on each: one `leader`, one `follower`, both `peer.ok: true`, `lastOkMsAgo` under a few hundred ms.
- [ ] 4.2 sACNView: leader 150, follower 140 (offset 10).
- [ ] 4.3 A wrong key or a different show is refused and says so on `/api/pair`.
- [ ] 4.4 Handover: FAILOVER page or `POST /api/pair/handover` with the Setup key (or deck HAND OVER, two presses). Roles swap, levels on stage unchanged.
- [ ] 4.5 Kill the leader (stop the service or pull its lighting NIC). Follower leads within 1.5 s, priority 140 to 150, stage unchanged.
- [ ] 4.6 Restart the old leader: it returns as follower and does not take the lead back.
- [ ] 4.7 Both stopped, start one: it leads with the last look (after the 3 s start grace).
- [ ] 4.8 Panel TEST FAILOVER (or `TEST FAILOVER 10`) PASS with LEVELS MATCH, off air only.
- [ ] 4.9 Power-pull on the leader during a rehearsal (RUNBOOK "Not tested yet"). [?]
- [ ] 4.10 Triggers on both copies: RossTalk 7788, closures UDP 7789, OSC 8000; only the leader acts.
- [ ] 4.11 Firewall rules present on A and B (TCP 8080, 7788; UDP 7789, 8000, 5568). Install script adds them on Windows.

## 5. Stream Deck and Companion (STUDIO)

- [ ] 5.1 SETTINGS > DECKS: the 3x5 layout is in the moved show. Keys carry their own action (v0.6.0).
- [ ] 5.2 EXPORT COMPANION · ALL PAGES from the Rust copy. Import into Companion: Full Import, Buttons and Triggers ticked.
- [ ] 5.3 Companion custom variables `qlx_a_url`, `qlx_b_url` = the two panel URLs; `qlx_url` follows the leader within about 3 s.
- [ ] 5.4 Base URL on the Generic HTTP connection (and any hand-made buttons) points at the Rust copy, not the old Node box. Companion key header set if the deploy uses OPA. [?]
- [ ] 5.5 Press each key type: look, cue GO, sub, PAIR STATUS (`A LEAD · B OK`), HAND OVER. Log shows who and what.
- [ ] 5.6 Leader killed: next key press lands on B within about 3 s.
- [ ] 5.7 `GET /api/companion` variables match Node's (pair_*, out_*).

## 6. Docker deploy repointing

Current: `<deploy-host>` rebuilds from GitLab main of qlx-dev (Node `Dockerfile`). New `Dockerfile` in qlx: Rust static binary, panel embedded, data in `/data` (`LX_SHOW=/data/show.qlx.json`, seeds the sample show if missing), `LX_ARGS` for flags, `LX_PORT`.

- [ ] 6.1 `docker build -t qlx . && docker run --rm -p 8080:8080 -v qlx-data:/data qlx`; `/api/health` ok, healthcheck green.
- [ ] 6.2 Copy the real show folder into the volume (2.1). Container user is uid 1000: `chown -R 1000 /data`.
- [ ] 6.3 `LX_STATION` and `stations/` are gone: remove `LX_STATION` from the host's env; add `LX_SHOW` only if not `/data/show.qlx.json`.
- [ ] 6.4 Setup PIN: `QLX_SETUP_PIN` is not read by the Rust code (grep found nothing). Pass `LX_ARGS=--setup-pin=...` or keep `access.json` in the volume; update the host's env accordingly. [V]
- [ ] 6.5 `QLX_STORE` and `STUDIOSHARE_STORE_<NAME>_*` carry over unchanged: set the same variables on the host. The container restores `/data` from the bucket before start and seeds the sample (`--seed`) only if empty. Check a redeploy keeps edits against the real bucket. [?]
- [ ] 6.6 Host networking for sACN/RossTalk/OSC as in `docker-compose.yml` (qlx-dev); copy it into qlx if the deploy uses compose. The qlx repo has none yet.
- [ ] 6.7 GitLab: import `ac-pcr1/qlx` as a new project (<gitlab-host>, from the PC; the cloud cannot reach it). Do NOT flip the deploy's source URL until 7.x passes. Then change the source to the new project's main.
- [ ] 6.8 Deploy rebuild succeeds, panel loads at `<deploy-host>`, data intact. [?]

## 7. GitLab sync (PC, `C:\ac-pcr1\qlx`)

```
git clone https://github.com/ac-pcr1/qlx.git C:\ac-pcr1\qlx      # once
cd C:\ac-pcr1\qlx
git remote add gitlab https://<gitlab-host>/<group>/qlx.git
git push gitlab main --tags
# afterwards, each time:
git pull origin main && git push gitlab main
```

- [ ] 7.1 `git log -1` equal on `origin/main` and `gitlab/main`.
- [ ] 7.2 qlx-dev stays mirrored the same way until retired: `git -C <qlx-dev clone> push gitlab main`.

## 8. Go / no-go

Go only if all of: 1.x, 2.x, 3.1 to 3.4, 4.1 to 4.7, 5.x pass and one full rehearsal show ran on the Rust pair. Section 0 is built, with every `[?]` row run at least once on real hardware or services. The deferred items in section 0 are not blockers.

- [ ] 8.1 Rehearsal: a full rundown on the Rust pair with RossTalk from the switcher, no operator edits.
- [ ] 8.1a Each `[?]` row in section 0 ticked or consciously skipped (write which).
- [ ] 8.2 Decision recorded: date, who. Deferred items per section 0.

## 9. Cutover order (on the day, off air)

1. [ ] Snapshot: copy the Node `/data` volume and the qlx-dev `stations/` to a dated folder.
2. [ ] Stop Node B (follower), install Rust on B, start, check 1.x.
3. [ ] Hand Node A over to Rust B? Not possible (no mixed pair). Instead: pick a quiet window, stop Node A, start Rust A, pair with Rust B (4.1).
4. [ ] Repoint Companion (5.x) and switcher/GPI triggers at the Rust copies.
5. [ ] Repoint the deploy (6.7).
6. [ ] Leave Node installed and stopped on the old box for one week.

## 10. Rollback to qlx-dev

Trigger: any failed 4.x item on air, levels differ from Node, or a deferred item from section 0 is needed on air.

- [ ] 10.1 Stop Rust on both copies (`Stop-Service QLX` sends stream-terminated, nodes switch at once).
- [ ] 10.2 Start Node A, then Node B from the snapshot of 9.1 (or the Rust data folder: show file is the same format; `access.json` and `pair.json` carry back). Pair as in `docs/PAIR.md` section 1 (Node uses its own `pair.json`, set again).
- [ ] 10.3 Companion: re-import the Node export (keep the last Node `.companionconfig` before 5.2) and reset `qlx_a_url`/`qlx_b_url`.
- [ ] 10.4 Deploy: source back to qlx-dev GitLab main; redeploy.
- [ ] 10.5 Check `/api/pair` and sACNView as in 4.1 and 4.2.
- [ ] 10.6 Edits made in Rust after cutover: export the show (`GET /api/show/export`) before step 10.1, import into Node.

## 11. After cutover

- [ ] 11.1 Delete the Node box install after one clean week; tag qlx `v0.6.x`.
- [ ] 11.2 qlx-dev: archive, README pointer to qlx.
- [ ] 11.3 Update memory notes and the Companion/Deck docs to point at qlx.
