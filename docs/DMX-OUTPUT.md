# DMX output: sACN, Art-Net and USB DMX

SETTINGS > SYSTEM > OUTPUTS lists targets. Each is a named row: a protocol, where it goes, which universes. Per machine (`outputs.json`), never in the show, never sent to the pair peer. The mode (ON / BACKUP / OFF) and KILL apply to every row.

| Protocol | Goes to | Universes | Notes |
| --- | --- | --- | --- |
| sACN | one network adapter (or the OS route) | all, or a list | priority per universe or per row; standby offset below the show |
| ART-NET | one network adapter, broadcast on its subnet or one DEST address | all, or a list | ArtDmx, no priority; held while BACKUP or a pair follower |
| USB PRO | a serial port | exactly one | Enttec DMX USB Pro and widgets that speak its API (DMXking ultraDMX Pro) |
| USB OPEN | a serial port | exactly one | Enttec Open DMX and plain USB-serial adapters; best effort |

## sACN

Port 5568, E1.31 data packets, sync packets where a space has a sync address, stream terminated on stop.

- **Universe discovery** (E1.31-2018): every 10 s to 239.255.250.214, one list per network adapter of the universes sent on it, 512 to a page. Multicast also with `--unicast`. Not sent while output is off, killed or held.
- **Sender ID (CID)**: made once per machine and kept in `<data folder>/sacn-cid.json`, so receivers see the same source after a restart. One per pair node letter. Never in the show, never sent to the pair peer or the S3 store; a data folder copied to a machine with another name gets a new ID.

## Art-Net

Port 6454, ArtDmx (OpCode 0x5000), protocol 14. Port-Address is universe minus 1: sACN universe 1 is Art-Net 0:0:0, universe 300 is net 1, sub-net/universe 0x2B. The sequence counter runs 1 to 255 per universe (0 would mean "no sequencing"). Short universes are zero padded to 512. DEST blank = directed broadcast of the adapter's subnet. Art-Net is held with BACKUP and on a pair follower because it carries no priority and a second sender would fight the first.

Tested in CI against a loopback receiver: packet fields, sequence, data equal to the engine's frame, universe filter, BACKUP hold. Not tested against a real node or against ArtPoll (we do not answer ArtPoll; nodes find us by the stream).

## USB DMX

Add with **+ USB DMX**, pick the port, set one universe. The panel lists the ports the OS reports (`COM3`, `/dev/ttyUSB0`); a port that is gone stays on the row as DOWN with the OS error.

- **USB PRO**: 57600 baud, label 6 "send DMX". The widget makes the break and refreshes the line itself, so Q-LX writes when the levels change and once a second as a keep-alive. A frame is 518 bytes, about 90 ms on the wire, so the effective update rate is about 11 changes per second. The writer runs on its own thread and always sends the latest frame; it never slows sACN or Art-Net.
- **USB OPEN**: 250000 baud 8N2, the break is the port's BREAK condition made by the PC (about 30 frames per second). Timing is the operating system's. Use USB PRO where you can.
- A widget keeps repeating the last frame it was given. Q-LX therefore writes zeros when the row is removed, switched off, the mode goes OFF, KILL > STREAM TERMINATED, or the server stops. KILL > STOP SENDING leaves the line as it is, like receivers holding after an sACN stop.
- USB follows Art-Net for BACKUP and pair follower: no priority on the wire, so a standby copy does not drive the line.
- RDM on USB PRO rows: an RDM block under the OUTPUTS table (Setup PIN, off air, not on a follower). OPEN confirms the line is yours, writes zeros and pauses the show on that line, DISCOVER lists fixtures, IDENTIFY, SET ADDRESS / MODE read back what the fixture reports, CLOSE (or leaving the page, or 5 idle minutes) resumes the show. Never on sACN or USB OPEN. Design and status: [design/rdm.md](design/rdm.md). Untested on a real widget.

**Verified:** framing against the Enttec API sheet (byte for byte in unit tests), the worker (coalescing, keep-alive, blackout on close, errors and recovery) and the OUTPUTS rules (one universe, one row per port, no priority / destination / RDM) against a fake serial device.
**Not verified:** any real adapter. First run on hardware: open the port, check the fixture follows, unplug the cable while running (expect errors counting; reopening after a replug is NOT automatic yet: switch the row OFF and ON, or restart), and time a full-universe fade.
