# Failover: A/B pair

Two copies of the look server, A (primary) and B (backup). The leader sends sACN at the show priority; the follower
copies show and state every poll, sends 10 below (STANDBY offset), and takes over 1.5 s after the leader stops
answering (about 2.5 s when the leader dies without stream terminated and the sACN monitor is on: section 3). Section 7 covers an ETC Eos as the backup, with or without a pair.
Page: SETTINGS > SYSTEM > FAILOVER (`TAB 43`). Service install: [deploy/RUNBOOK.md](../deploy/RUNBOOK.md).

## What is built

| Item | Detail |
| --- | --- |
| Pair | SETTINGS > SYSTEM > FAILOVER: PRIMARY, SECONDARY, FAILOVER state, FORCE FAILOVER (confirm). Under ADVANCED · PAIR SETUP: THIS COPY, PEER ADDRESS, PAIR KEY, FAILOVER, POLL, STANDBY offset, TEST LINK, SAVE · START PAIR, UNPAIR. Per machine in `<show>.pair.json`. |
| Banner | Every page, under the top bar: LIVE / STANDBY / OUTPUT OFF (from what the engine last sent, not the settings), PRIMARY and SECONDARY with addresses, or `PRIMARY QLX (THIS) · UNPAIRED` and `BACKUP EOS 90`; sACN priority sent; universes; RIG (who wins on the wire, from the sACN monitor); first warning. Click: SETTINGS > SYSTEM > FAILOVER. Same on `/status`. |
| Priority | SETTINGS > SYSTEM > OUTPUTS > sACN PRIORITY: show priority per universe (both copies), per-target priority (this machine), OTHER CONSOLE name and priority; LIVE and STANDBY per universe; warnings when either is at or below the other console. |
| OUTPUT panel | Click the LIVE / STANDBY / OUTPUT OFF badge or the status bar, any page or mode. State, SEND ON / BACKUP / OFF, one ON / OFF row per target, KILL OUTPUT / RELEASE, FORCE FAILOVER on a pair. Controls need the Setup PIN (asked in the panel). Each action is a command, shown on the bar. Line: `OUTPUT ON`, `OUTPUT BACKUP`, `OUTPUT OFF`, `OUTPUT KILL [TERMINATE]`, `OUTPUT RELEASE` (OFF, KILL and RELEASE ask first). SETTINGS > SYSTEM > OUTPUTS and FAILOVER keep the detail. |
| KILL | OUTPUT panel or SETTINGS > SYSTEM > OUTPUTS > KILL OUTPUT (Setup PIN, confirm): STOP SENDING (default) or STREAM TERMINATED (3 packets per universe). Pair-wide. RELEASE sends again. Kept over a restart. |
| Restart | State saved every 500 ms to `<show>.state.json` and resumed at start. A copy restarted with no peer leads with its last state after a 3 s start grace. |
| Status page | `/status`: PAIR panel (role, leader, term, takeovers, peer URL, RTT or last OK, failover time, errors). |
| Companion vars | `GET /api/companion` adds `pair_n` (counts up each poll), `pair_on`, `pair_node`, `pair_role` (`leader`/`follower`/`syncing`/`single`), `pair_lead`, `pair_leader`, `pair_peer_ok`, `pair_term`, `pair_armed`, `pair_text` (`A LEAD · B OK`), `pair_health` (`single`/`ok`/`sync`/`alone`/`degraded`/`ignored`), `pair_alert` (0/1), `pair_alert_text` (`A ALONE · B DOWN`), and `out_state` (`LIVE`/`STANDBY`/`OUTPUT OFF`), `out_live`, `out_killed`, `out_priority`, `out_text`. |
| Deck keys | PAIR STATUS (text `pair_text`; green paired + peer OK, red peer down; press refreshes). HAND OVER (press twice within 3 s; first press arms it, amber). Add in SETTINGS > SHOW > DECKS. |
| Companion routing | On a paired copy, EXPORT COMPANION · ALL PAGES and COMPANION TALLY TRIGGER write both copies' addresses. Every key URL is `$(custom:qlx_url)/api/…`. The tally trigger polls A and B once a second and points `qlx_url` at the leader that answers, else at any copy that answers (a follower forwards presses to the leader). |
| Self-pair guard | A peer address that is this machine on this copy's port, or that answers with this copy's instance id, is refused on TEST and SAVE. A pair file pointing at this copy is ignored at start: the copy runs alone and the banner's first line is `PAIR FILE POINTS AT THIS COPY · IGNORED`. SETTINGS > SYSTEM > FAILOVER shows this copy's host, port and ID; TEST shows the peer's. |
| Single copy | `&pair=0` (More menu: `… · THIS COPY ONLY`) writes the old one-host export. |

Companion side (5.1.4, Generic HTTP 3.2.0): no internet access needed. Custom variables `qlx_a_url` and `qlx_b_url`
hold the two addresses; edit them in Companion if an address changes, a later poll keeps them.

## Before the test

1. Two machines on the lighting network, same show, clocks in step (NTP).
2. An sACN monitor on the lighting network (sACNView, or the ETC console's network view), set to universe 1.
3. Companion PC on the same network as both copies.

## 1. Pair

1. On A: SETTINGS > SYSTEM > FAILOVER (Setup PIN) > ADVANCED · PAIR SETUP. THIS COPY A. NEW KEY. COPY KEY.
2. On B: same fold. THIS COPY B. PEER ADDRESS = A's address and port. Paste the key.
3. On A: PEER ADDRESS = B's address and port.
4. TEST LINK on both. Both show OK.
5. SAVE · START PAIR on A, then on B.
6. Check: top of SETTINGS > SYSTEM > FAILOVER on both: PRIMARY A, SECONDARY B, FAILOVER ARMED. Banner on A `LIVE · PRIMARY A (THIS)`,
   on B `STANDBY −10 BELOW SHOW · SECONDARY B (THIS)`. `/status` on each shows the OUTPUT and PAIR panels.
7. sACN monitor: two sources on universe 1, A at the show priority (150 on the KGO show), B at 140.

## 2. Companion

1. On A: SETTINGS > SHOW > DECKS. Add a PAIR STATUS key and a HAND OVER key to the deck. SAVE.
2. EXPORT COMPANION · ALL PAGES. The file name ends `.companionconfig`.
3. Companion: Import / Export > Import > the file > Full Import, Buttons and Triggers ticked.
4. Companion: Variables > Custom: `qlx_a_url` = A's address, `qlx_b_url` = B's. `qlx_url` follows A within 2 s.
5. Check: PAIR key reads `A LEAD · B OK`, green. A look key fires on A; the look shows LIVE on both panels.

If the deck uses the Companion key header (OPA on Launch), set the header value on the Generic HTTP connection.

## 3. Leader loss: pull A's network cable (or quit A)

1. Pull A's lighting network cable, or quit QLX on A.
2. Within 1.5 s after quitting QLX, or about 2.5 s after a pulled cable, a crash or a power cut (B waits until A's sACN
   has timed out, section 8): B's top bar `B LEAD · A DOWN`. sACN monitor: B's priority goes from 140 to 150, A's stream stops. Levels on stage do not change.
3. Within about 3 s: PAIR key on the Stream Deck reads `B LEAD · A DOWN`, red. `qlx_url` = B's address.
4. Fire a look from the deck. It runs on B.
5. `/status` on B: takeovers 1, term up by 1.

Keys pressed in the 2–3 s before Companion switches go to A and are lost. Generic HTTP has no request timeout: with
a pulled cable those requests hang until the OS gives up.

## 4. A back

1. Plug A back in (or start QLX on A).
2. A comes up as follower of B: top bar `A FOLLOW · B OK`, A sends at 140. A does not take the lead back by itself.
3. PAIR key: `B LEAD · A OK`, green. Keys still go to B.

## 5. HAND OVER back to A

1. On the Stream Deck: press HAND OVER. It goes amber, `HAND OVER ARMED · PRESS AGAIN`.
2. Press again within 3 s. A leads: `A LEAD · B OK`. sACN: A at 150, B at 140. Logged in the trigger log as
   `HAND OVER · …`.
3. Within about 3 s, keys go to A again.

From the panel: SETTINGS > SYSTEM > FAILOVER > FORCE FAILOVER → A (Setup PIN, confirm) does the same, from either copy.

## 6. Restart with no peer

1. Fire a look on A. Quit B. Quit A.
2. Start A only. After 3 s A leads with the same look live (from `<show>.state.json`).

Both started together (a power cut): the copy with the newer saved state leads (two copies of the same show, by name), A on a tie or when the shows differ; the other copies its show and
state.

## 7. Eos as backup: sACN handover

QLX primary, an ETC Eos on the same universes as backup. sACN receivers take the highest priority per universe and
merge HTP between equal priorities, so the rule is: QLX above Eos, never equal.

**Priorities**

| | Set where | Example (Eos at 90) | KGO show (Eos at 100) |
| --- | --- | --- | --- |
| QLX live | SETTINGS > SYSTEM > OUTPUTS > sACN PRIORITY, SHOW column (per universe), or a target's PRIORITY | 100 | 150 |
| QLX standby (pair B) | SETTINGS > SYSTEM > FAILOVER > ADVANCED > STANDBY: live − offset | offset 5: 95 | offset 10: 140 |
| Eos | Eos output settings: sACN priority | 90 | 100 |
| OTHER CONSOLE | SETTINGS > SYSTEM > OUTPUTS > OTHER CONSOLE | EOS 90 | EOS 100 |

With OTHER CONSOLE set, the PRIORITY table warns when LIVE or STANDBY is at or below Eos, and the PAIR STANDBY field
shows the largest offset that keeps B above Eos (QLX 100, Eos 90: 9 or less; the default 10 gives a tie). Standby has
to stay above Eos because a QLX copy that quits sends stream terminated: receivers drop it at once and, for the 1.5 s
before B leads, follow the highest source left. B above Eos: B (same levels), nothing changes on stage. B at or below
Eos: Eos takes the rig for that time.

**Test (one QLX, Eos backup)**

1. Eos sending universes 1-4 at 90; QLX off. sACNView: one source, Eos, 90. The rig follows Eos.
2. Start QLX; SETTINGS > SYSTEM > OUTPUTS: OTHER CONSOLE = EOS 90; SHOW priority 100 on 1-4. No warnings.
3. Banner: `LIVE · PRIMARY QLX (THIS) · UNPAIRED · BACKUP EOS 90 · sACN 100 · U 1-4 · RIG QLX`. sACNView: QLX at
   100 and Eos at 90 on each universe; the rig follows QLX.
4. Hand to Eos: SETTINGS > SYSTEM > OUTPUTS > KILL OUTPUT, confirm.
   - STREAM TERMINATED: receivers drop QLX at once; Eos has the rig on the next Eos frame.
   - STOP SENDING (default): receivers hold QLX's last levels until the sACN timeout (2.5 s), then follow Eos. A
     receiver's hold-last-look only applies when no source is left, so with Eos sending it goes to Eos.
   Banner: `OUTPUT OFF · KILLED`, RIG names Eos. sACNView: QLX gone (terminated) or timed out (stop).
5. Pass back to QLX: SETTINGS > SYSTEM > OUTPUTS > RELEASE, confirm. QLX sends at 100 on the next frame and takes the rig: a cut
   to QLX's current look, not a fade. Take the look you want on QLX before RELEASE.
6. Quit QLX: stream terminated, Eos takes at once. Pull QLX's network cable: Eos takes after the 2.5 s timeout.

**Test (QLX pair, Eos backup)**

1. Pair as in section 1. Standby offset 5 (Eos 90) or leave 10 (KGO show, Eos 100). OTHER CONSOLE set on both.
2. sACNView: A live, B standby, Eos below both. Banner on both: PRIMARY A, SECONDARY B.
3. Quit A: B leads within 1.5 s; sACNView never shows Eos winning; nothing changes on stage.
4. Start A: it follows B. FORCE FAILOVER → A (SETTINGS > SYSTEM > FAILOVER, confirm) passes the lead back.
5. KILL on either copy: both stop; Eos takes the rig. B does not take over: A still answers B, so a killed primary
   stays primary. If A then dies, B leads still killed and sends nothing until RELEASE. RELEASE on either copy
   releases both.

"Pass back" is the return of control: Eos to QLX is RELEASE (or starting QLX), B to A is FORCE FAILOVER or HAND OVER.
KILL is for handing the rig to Eos on purpose. It is not on the Stream Deck. It sits in the OUTPUT panel (badge, below) behind the Setup PIN and a confirm.

## 8. Split brain, the witness question, pair alerts

**Is a third-party witness needed?** No. Both copies reach the same fixtures, so the sACN wire is the witness. A copy
that loses the control link checks its sACN monitor before it takes over: if the other copy is still sending at the show
priority (source name `<show source> <letter>`), it stays follower (`wireHold`, banner `LINK TO A DOWN · A ON sACN`) and
takes over only when the other copy leaves the wire. Needs the sACN monitor on (default with sACN out) and both copies
on the same lighting network segment/multicast.

What happens without the wire check (monitor off, multicast blocked): both lose the link, B takes over with a higher
term, A keeps leading, so two senders at the full show priority (HTP merge of two copies of the same state; each copy
still receives every RossTalk line and closure). Tie-break: if the link is down and a copy sees the other leading on the
wire, the higher letter (B) yields to follower; A never yields. When the link returns the existing rule applies (higher
term, then lower letter, wins) and the loser re-copies the winner's state. A standby copy always sends `STANDBY` below
the show priority, so a normal follower is never mistaken for a leader (the check needs priority at or above the show's).
Unit tests: `look::peer::wire_tests` (4 cases: dead peer, link-only cut, double lead, startup).

**Pair health alerts.** `pair_health` is `ok` when paired and the other copy answers; `alone` when this copy leads and the
other is down; `degraded` for a follower whose leader is silent, link down with the peer on the wire, or the show copy
failing; `sync` while starting; `ignored` for a pair file pointing at this copy, or a peer set
with no usable pair key (`PAIR KEY NEEDED · RUNNING ALONE`). Every state except `ok`/`single`/a clean
`sync` has `pair_alert` = 1. The same text shows in the status bar as `⚠ PAIR: …`. Alert output: SETTINGS > SYSTEM >
FAILOVER > ADVANCED > ALERT OUT (host, port, ON text, OFF text; per machine in `<show>.pair.json`). A UDP text line goes
to the host 3 s after trouble starts and 1 s after it clears, repeated every 2 s (default `QLX PAIR ALERT 1` / `0`). A
GPIO or relay box that takes a UDP text command can act on it directly.

Long-run and timing check on real machines: `qlx-soak` ([SOAK.md](SOAK.md)) kills and restarts a copy on a schedule and records sACN independently.

## Not covered

- Dial positions are kept per copy.
- RossTalk, closures and OSC: both copies receive them; only the leader acts.
- Not yet tried on two real machines, a real Companion or a live Eos.
- No crossfade between QLX and Eos: a handover is a cut to the winning source's levels.

## Status in this repo

Ported from `qlx-dev` (`docs/PAIR.md`). The pair code is in `crates/studio-lx/src/look/pair.rs` and `peer.rs`; pair, hand-over and sync routes are ported (`/api/pair`, `/api/pair/handover`, `/api/peer/*`). `TEST FAILOVER [seconds]` (`/api/pair/failtest`: the other copy leads with real output, then hands back; refused while on air) and SIMULATE FAILOVER (`/api/pair/simulate`: in memory, no output) are built, tested in code only. The procedures above have not been run on two machines with this Rust build.
