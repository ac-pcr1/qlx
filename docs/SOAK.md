# Soak test

CI cannot test timing or the network. `qlx-soak` (`tools/soak`) runs Q-LX for hours, drives it, watches sACN with a
receiver of its own, kills and restarts a copy, and writes a pass/fail report. Run it on the real machines.

```
cargo build --release -p qlx-soak -p studio-lx
# one machine, two copies of the server (local test, a few minutes to hours)
target/release/qlx-soak --bin=target/release/studio-lx --show=test/fixtures/sample-show.qlx.json --duration=8h --failover-every=30m

# two real machines already running as A and B (the soak PC sits on the lighting network)
qlx-soak --attach=http://lx-a:8080,http://lx-b:8080 --show=KGO.qlx.json --iface=10.10.0.5 --duration=8h \
  --kill-cmd-A='ssh lx-a sudo systemctl stop qlx' --start-cmd-A='ssh lx-a sudo systemctl start qlx' \
  --kill-cmd-B='ssh lx-b sudo systemctl stop qlx' --start-cmd-B='ssh lx-b sudo systemctl start qlx'
```

Exit code 0 = every check passed. Report: `soak-report.md` and `.json` (`--report=NAME`).

## What it does

| Part | Detail |
| --- | --- |
| Pair | Spawn mode starts A and B (ports 18080, 18081; their own data folders under `--workdir`) and waits for one leader and one follower. Attach mode uses copies that already run. |
| Inputs | Every `--input-every` (10 s), to both copies like the rig does: RossTalk (TCP, kept open), contact closure (UDP), OSC `/qlx/gm`, and a Stream Deck press (`/api/deck/press`) at the current leader. Alternates two looks. Defaults fit `test/fixtures/sample-show.qlx.json` (`GPI 1`/`GPI 2`, closure 1, space `interview`, looks `day`/`night`): set `--rosstalk-a/-b`, `--closure`, `--space`, `--look-a/-b` for another show. `--inputs=off` turns it off. |
| sACN receiver | Binds UDP 5568 itself (joins the multicast groups on `--iface`), parses E1.31 off the wire, and trusts nothing the sender says: per source and universe frame rate per second, sequence loss and reordering, priority, sync packets, longest gap, who is live and at what priority, and the merged level (priority, then HTP). |
| Failover | Every `--failover-every` (30 m; 0 = never): pause inputs, find the leader, stop it (odd cycles: kill -9; even: SIGTERM, which sends stream terminated), time how long until the survivor leads (API) and until a source other than the old leader is on the wire at the show priority, compare the merged levels before and after (inputs are paused, so nothing may change), restart the stopped copy and wait for it to come back as follower, check the top priority did not fall. Failover windows are left out of the frame-rate check. |
| Processes | Unexpected exits, failed or slow `/api/health` (limit 2 s), memory of spawned copies (Linux): fails when it grows by half and 50 MB. |

## Checks

1. **sACN frame rate**: every stream within `--rate-lo`..`--rate-hi` (90 to 110 %) of `--expect-hz` (the show's `rateHz`) in every whole second outside failover windows. Needs both copies on the wire.
2. **sACN sequence loss**: lost plus out of order packets at most `--max-loss-pct` (0.1 %).
3. **sACN sync**: a source that advertises a sync address must be sending sync packets.
4. **No two senders at top priority**: time with two live sources sharing the top priority at or above the show priority must be 0. This is the split-brain check. The follower must sit below.
5. **Every universe always has a live source**: no stretch over 1 s with nothing live (a receiver holds 2.5 s).
6. **Failover**: takeover on the API and on the wire within `--takeover-ms` (3000), the restarted copy back as follower within `--rejoin-s` (15), no slot changed across the takeover.
7. **Inputs seen by both copies**: each RossTalk, closure and OSC input moved the `last` stamp in `/api/health` on every live copy; a deck press changed the look on the leader.
8. **Processes**: see above.

## Limits of what it proves

- **One machine, two copies**: spawn mode sends unicast to 127.0.0.1 and turns the copies' own sACN monitors off (unicast to port 5568 on one host reaches only one socket). It tests the engines, inputs, failover and the receiver logic, not the network and not the wire heartbeat (`docs/FAILOVER.md` section 8). For those use attach mode on two machines with multicast (`--iface`).
- **Clock**: the harness reads time on its own machine only. It does not compare the two machines' clocks.
- **A real cable pull**, multicast on the switch (IGMP snooping), the Companion path and a live Eos are not covered. Kill commands stop the process; to test a pulled cable, pull it and read the report's wire events.
- **Show**: the input defaults assume the sample show. A show with other trigger maps needs the options above.
- Unit tests for the receiver analysis are in `tools/soak/src/sacn.rs` (`cargo test -p qlx-soak`); the run itself needs a real server binary and several minutes.
