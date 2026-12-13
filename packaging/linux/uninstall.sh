#!/bin/sh
# Removes Jonsbo D34 Mon RS (installed by install.sh). Run as root. Add --purge to delete the settings too.
set -eu
[ "$(id -u)" -eq 0 ] || { echo "Run as root: sudo $0" >&2; exit 1; }
systemctl disable --now jonsbo-d34-rs.service 2>/dev/null || true
rm -f /etc/systemd/system/jonsbo-d34-rs.service /usr/local/bin/jonsbo-d34-rs
# Read-only /usr on immutable distributions: the binary is in /usr/local/bin there.
rm -f /usr/bin/jonsbo-d34-rs 2>/dev/null || true
systemctl daemon-reload
[ "${1:-}" = "--purge" ] && rm -f /etc/jonsbo-d34-rs.conf
echo "Removed."
