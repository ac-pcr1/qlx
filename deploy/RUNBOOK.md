# Q-LX: running the A/B pair as a service

This is the install and operations runbook for running the controller (`studio-lx`) as a service on
two machines that back each other up. The failover logic itself is in the controller ([docs/FAILOVER.md](../docs/FAILOVER.md)). This folder only makes each copy start on boot, restart when it falls over, and keep its settings and data
in the right place.

Think of it as two pilots in one cockpit. Both watch every instrument (both hear every trigger). One flies (the
leader sends sACN at 150). The other mirrors every move five times a second and keeps hands on a second yoke (the
follower sends the same levels at 140). If the flyer stops answering for 1.5 s, the other one takes over without the
lights changing. The service manager is the cabin crew: if a pilot faints (the process crashes), they get them back in
the seat within a couple of seconds, and the returning pilot always sits down as the co-pilot. They never take the
lead back on their own.

## What's here

| File | What it is |
| --- | --- |
| `lx-A.conf.example`, `lx-B.conf.example` | Settings for each copy: show file, A or B, the other copy's address, pair key, extra options |
| `linux/qlx.service` | systemd unit |
| `linux/install.sh` | Installs or upgrades on Linux |
| `windows/install-service.ps1` | Installs or upgrades on Windows (a native Windows service, no wrapper) |
| `windows/uninstall-service.ps1` | Removes the Windows service |

The settings file is the same on both systems: `KEY=value` lines.

| Key | Meaning |
| --- | --- |
| `LX_SHOW` | The show file this copy runs (its state, pair settings and event log live beside it). Same show on both copies. |
| `LX_NODE` | `A` or `B` |
| `LX_PEER` | The other copy's panel URL, for example `http://10.0.0.12:8080` |
| `QLX_PAIR_KEY` | Shared secret for the copy-to-copy link (16 to 128 characters). Same on both. |
| `LX_EXTRA` | Other options. Use `--iface=<this machine's lighting NIC IP>`. |

sACN output that can't open (for example the lighting network card isn't up yet at boot) stops the start with exit
code 1. The service manager then restarts it two seconds later, instead of leaving a copy running that looks healthy
but sends nothing.

## Where things live

| | Linux | Windows |
| --- | --- | --- |
| Program (the binary; the panel is inside it) | `/opt/qlx` | `C:\Program Files\QLX-Service` |
| Settings | `/etc/qlx/lx.conf` | `C:\ProgramData\QLX\lx.conf` |
| Show, state, pair settings, event log | `/var/lib/qlx/` | `C:\ProgramData\QLX\data\` |
| Start-up output and errors | `journalctl -u qlx` | `C:\ProgramData\QLX\logs\qlx.log` |
| Runs as | `qlx` (system user) | `LOCAL SERVICE` |
| Service name | `qlx` | `QLX` |

An upgrade replaces the binary and never touches settings, the show or saved data. A first install seeds the show from
the sample show; replace that file with your show (same name) before going live. Both copies need the same show file:
copy it to the other machine.

The desktop app (Setup.exe) installs per user and is separate from the service.

## Before you install

1. **Two machines, fixed IPs** on the lighting network, for example LX-A `10.0.0.11` and LX-B `10.0.0.12`.
   If a machine has more than one network card, note which IP is on the sACN network: that's `--iface`.
2. **Put the peer link on the lighting network.** `LX_PEER` should be the other copy's address on the same network
   that carries sACN. If the peer link breaks but both copies can still reach the lights, both lead at the same
   priority until the link comes back (then the one with the newer term keeps the lead, and the other copy follows
   it). Sharing the network means a break that splits the copies also splits them from the nodes.
3. **Firewall.** Inbound on each machine:

   | Port | What |
   | --- | --- |
   | TCP 8080 | Panel, API, Companion, and the copy-to-copy link |
   | TCP 7788 | RossTalk from switchers and Companion |
   | UDP 7789 | Contact closures |
   | UDP 8000 | OSC |
   | UDP 5568 | sACN in (seeing the other copy's stream) |

   The Windows install script adds these rules (group "Q-LX Service"). On Linux, open them in your firewall
   (`ufw allow 8080/tcp` and so on).
4. **Same version, same show** on both. The follower replaces its show with the leader's (its own goes to show history), so
   start the copy with the right show first and check it leads before you start the other.
5. **Set the sACN nodes' loss-of-data behaviour to hold last look.** That's what the lights do if both copies stop.
6. **Point every trigger source at both copies**: switcher RossTalk, GPI boxes, Companion.
7. **Pair key**: set the same `QLX_PAIR_KEY` (16 to 128 characters) in `lx.conf` on both. `openssl rand -hex 16` makes one.

## Install on Linux

On each machine, in a checkout of the repo:

```
cargo build --release -p studio-lx
sudo deploy/linux/install.sh A        # on LX-A   (B on LX-B)
sudo nano /etc/qlx/lx.conf            # LX_PEER, QLX_PAIR_KEY, --iface
sudo systemctl start qlx
journalctl -u qlx -f
```

The service is enabled at boot. It restarts 2 s after any exit and never gives up.

## Install on Windows

On each machine, in an elevated PowerShell, in a checkout of the repo:

```
cargo build --release -p studio-lx
.\deploy\windows\install-service.ps1 -Node A        # on LX-A   (-Node B on LX-B)
notepad C:\ProgramData\QLX\lx.conf                  # LX_PEER, QLX_PAIR_KEY, --iface
Start-Service QLX
Get-Content C:\ProgramData\QLX\logs\qlx.log -Tail 20
```

If PowerShell blocks the script, run it once with
`powershell -ExecutionPolicy Bypass -File .\deploy\windows\install-service.ps1 -Node A`.

The service starts automatically at boot, after the network stack, and restarts 2 s after any crash or failed start.
It reads `lx.conf` each time it starts, so after editing it, `Restart-Service QLX`.

To build on one machine and install on another, copy the repo folder with `target\release\studio-lx.exe` in it,
or pass `-Binary <path to studio-lx.exe>`. The release workflow also attaches `studio-lx-windows-x64.zip` (the exe)
to each release.

## Check the pair is healthy

Do this after any install, upgrade or restart.

```
curl -s http://10.0.0.11:8080/api/pair            # Linux
Invoke-RestMethod http://10.0.0.11:8080/api/pair  # Windows
```

Good looks like this: on one copy `"role": "leader"`, on the other `"role": "follower"`, and on both `peer.ok: true`
with a small `lastOkMsAgo` (under a few hundred ms). `/api/health` shows whether sACN is sending (`sacn.packets`
climbing, no `sacn.disabled`).

## Planned work: upgrade, reboot, patching

Always work on the follower. Never stop the leader cold during a show.

1. Find the leader (`/api/pair`). Say it's A.
2. Upgrade or reboot B (the follower). Install with `install.sh` (no letter) or `install-service.ps1` (no `-Node`).
   Wait until B shows `follower` and `peer.ok: true` again.
3. Hand over to B from the panel, or `POST /api/pair/handover` (needs a Setup key: unlock with `POST /api/setup/unlock`, send it as `x-qlx-setup`). The lights don't change. B now leads.
4. Upgrade or reboot A. It comes back as follower.
5. Leave it that way. There's no need to hand back. Either copy leading is normal.

Changing `lx.conf` works the same way. Edit it on the follower, restart the follower, check, hand over, then do the other.

## When things go wrong

| What happens | What the pair does | What you do |
| --- | --- | --- |
| The leader's process crashes | The follower takes over after 1.5 to 2.5 s. The service manager restarts the crashed copy in 2 s, and it rejoins as follower | Look at the log for why. Nothing urgent |
| The leader's machine dies or loses its network | The follower takes over after about 2.5 s; nodes hold the last look until then | Fix the machine. When it's back, check `/api/pair` |
| The follower dies | Nothing changes on the lights | Fix it. Until then there's no backup |
| A copy keeps restarting | Each start fails and is retried every 2 s | Read the log. The usual causes are a bad show file, another program on port 8080, or the `--iface` IP not present on this machine |
| Both show `leader` | The peer link is down but both are up. Both send at the leader priority | Fix the link between them (see "Before you install", step 2). When it heals, one steps back to follower on its own |
| Both copies are stopped | Nodes do their loss-of-data behaviour | Start either one. With no peer answering, it leads alone from the last look it saved |
| A copy came up with the other copy's show | The follower always copies the leader's show | RESTORE the one you want from show history, on the leader |

Stopping a copy on purpose (`systemctl stop qlx`, `Stop-Service QLX`) sends sACN stream-terminated, so the nodes switch
to the other copy's stream at once instead of waiting out the sACN timeout.

## Logs

- The controller's own event log (every look fired, every takeover and its reason) is in the data folder and on the
  panel.
- Start-up lines and errors: `journalctl -u qlx` on Linux. On Windows they go to `logs\qlx.log`, which rolls to
  `qlx.log.1` at 20 MB at the next start. Each start and stop is marked with a `--- service start ---` line.
- Windows also records service crashes and restarts in Event Viewer, under Windows Logs > System, source Service Control Manager.

## Remove

- Linux: `sudo systemctl disable --now qlx && sudo rm /etc/systemd/system/qlx.service && sudo systemctl daemon-reload`.
  Then delete `/opt/qlx`. `/etc/qlx` and `/var/lib/qlx` hold settings and the show, so keep or delete them as you need.
- Windows: `.\deploy\windows\uninstall-service.ps1` keeps `C:\ProgramData\QLX`. Add `-RemoveData` to delete it too.

## Not tested yet

In this repo's move, the service code was checked to compile for Windows, and the stop handling (SIGTERM closes the
server and exits 0) was checked on Linux. Not yet run: the systemd unit, `install.sh`, the Windows service under the
Service Control Manager, the install script, and a failover between two copies of this build. Before relying on it on
air, install both copies on test machines, pull the leader's network cable during a rehearsal and watch the nodes.
Then do the same with the power.
