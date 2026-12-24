# OSC in

UDP, default port 8000 (`--osc=<port>`, `0` = off). Bundles and messages; argument types `i f s d T F N` (booleans and nil included). Both copies of a pair receive; only the leader acts. Every message is logged in the trigger log as `OSC <address> <args>`; a `/qlx/cmd` line as `CLI "<line>"`.

Addresses are case-insensitive. A missing space means ALL, except for `/qlx/cmd`: it uses the space the last `/qlx/cmd` line used (the show's first space after a start), so name it. The selection stays from line to line too. Names are ids: `/qlx/fire` takes `day`, not `Day interview`.

| Address | Arguments | Does |
| --- | --- | --- |
| `/qlx/cmd` | `"<line>"`, or `"<space>" "<line>..."` | types the line into the command bar, RUN mode |
| `/qlx/cmd/edit` | same | same, EDIT mode |
| `/qlx/fire` | `look [fade-seconds]` | take a look |
| `/qlx/overlay` | `name [on]` | overlay on (default) or off |
| `/qlx/fx` | `name [on]` | effect on or off |
| `/qlx/bus` | `recipe [on]` | effect on or off (older address) |
| `/qlx/busoff` | `[space]` | every effect off |
| `/qlx/fxgm` | `space level` | effects grand master |
| `/qlx/gm` | `space level` | grand master |
| `/qlx/release` | `[space]` | release |
| `/qlx/back` | `[space]` | BACK |
| `/qlx/safe` | `[space] [on]` | SAFE (work light) on or off |
| `/qlx/onair` | `[space] [on]` | on-air lockout on or off |

`on` is false for `0`, `off`, `false`, `no`; anything else, or no argument, is true. Unknown addresses and missing arguments are logged as failures, not ignored.

Example from a Companion OSC button: `/qlx/cmd` with `"interview" "TAKE LOOK day"`.

Not built: OSC out (feedback of state to a surface). It was listed as "later" in the control-model design; the working feedback path today is Companion variables (docs/STREAM-DECK.md). If a surface needs OSC feedback, the design is one UDP target per surface (host, port) in SETTINGS and the same state the status bar shows, pushed on change.
