#!/usr/bin/env bash
# Install or upgrade the Q-LX controller as a systemd service on this machine.
#
#   sudo deploy/linux/install.sh A            # first install of copy A (writes /etc/qlx/lx.conf from lx-A.conf.example)
#   sudo deploy/linux/install.sh B            # first install of copy B
#   sudo deploy/linux/install.sh              # upgrade: new binary, keeps lx.conf and all saved data
#
# Run from a checkout of the repo after `cargo build --release -p studio-lx` (or set LX_BIN to a built binary).
# It does not start the service on a first install: edit /etc/qlx/lx.conf, then `systemctl start qlx`.
# On an upgrade it restarts the service only if it was running. Hand over to the other copy first (see RUNBOOK.md).
set -euo pipefail

NODE="${1:-}"
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${LX_BIN:-$REPO/target/release/studio-lx}"
SAMPLE="${LX_SAMPLE_SHOW:-$REPO/test/fixtures/sample-show.qlx.json}"
DEST=/opt/qlx
DATA=/var/lib/qlx
CONF_DIR=/etc/qlx
CONF="$CONF_DIR/lx.conf"
UNIT=/etc/systemd/system/qlx.service

[[ $EUID -eq 0 ]] || { echo "Run as root (sudo)." >&2; exit 1; }
[[ -x "$BIN" ]] || { echo "No binary at $BIN. Build it: cargo build --release -p studio-lx" >&2; exit 1; }
[[ -z "$NODE" || "$NODE" =~ ^[ABab]$ ]] || { echo "Copy must be A or B, not '$NODE'." >&2; exit 1; }

id qlx >/dev/null 2>&1 || useradd --system --home-dir "$DATA" --no-create-home --shell /usr/sbin/nologin qlx
# USB DMX: serial ports belong to this group on Debian and Ubuntu (other systems: see their serial port group).
if getent group dialout >/dev/null; then usermod -aG dialout qlx; fi

was_running=no
systemctl is-active --quiet qlx && was_running=yes

# Program: the binary only (the panel is inside it). The show and its state live in $DATA and are never touched here.
install -d -m 0755 "$DEST" "$DEST/deploy"
install -m 0755 "$BIN" "$DEST/studio-lx.new" && mv -f "$DEST/studio-lx.new" "$DEST/studio-lx"
cp "$REPO/deploy/RUNBOOK.md" "$REPO/deploy/lx-A.conf.example" "$REPO/deploy/lx-B.conf.example" "$DEST/deploy/"
chmod -R a+rX "$DEST"

install -d -m 0750 -o qlx -g qlx "$DATA"
# Settings: only written on a first install, never overwritten.
install -d -m 0750 -g qlx "$CONF_DIR"
if [[ ! -f "$CONF" ]]; then
  [[ -n "$NODE" ]] || { echo "First install: say which copy this is, e.g. sudo $0 A" >&2; exit 1; }
  install -m 0640 -g qlx "$REPO/deploy/lx-${NODE^^}.conf.example" "$CONF"
  echo "Wrote $CONF from lx-${NODE^^}.conf.example. Edit LX_PEER, QLX_PAIR_KEY and LX_EXTRA (--iface) before starting."
  first=yes
else
  first=no
  [[ -z "$NODE" ]] || grep -q "^LX_NODE=${NODE^^}\$" "$CONF" || echo "Note: $CONF already exists and was kept; it does not say LX_NODE=${NODE^^}." >&2
fi
# The show: seeded from the sample only when the file named in lx.conf is missing. Put your own show there instead.
show="$(sed -n 's/^LX_SHOW=//p' "$CONF" | tail -n1)"
show="${show:-$DATA/show.qlx.json}"
if [[ ! -f "$show" ]]; then
  install -D -m 0640 -o qlx -g qlx "$SAMPLE" "$show"
  echo "Seeded $show from the sample show. Replace it with your show file (same name) before going live."
fi

install -m 0644 "$REPO/deploy/linux/qlx.service" "$UNIT"
systemctl daemon-reload
systemctl enable qlx >/dev/null

if [[ $first == yes ]]; then
  echo "Installed. Next: edit $CONF, open the firewall (RUNBOOK.md), then: systemctl start qlx"
elif [[ $was_running == yes ]]; then
  systemctl restart qlx
  echo "Upgraded and restarted. It rejoins as follower; check: curl -s localhost:8080/api/pair"
else
  echo "Upgraded. Service was not running; start it with: systemctl start qlx"
fi
