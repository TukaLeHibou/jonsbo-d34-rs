#!/bin/sh
# Installs Jonsbo D34 Mon RS from this folder and starts the service. Run as root: sudo ./install.sh
set -eu
cd "$(dirname "$0")"
[ "$(id -u)" -eq 0 ] || { echo "Run as root: sudo $0" >&2; exit 1; }
command -v systemctl >/dev/null || { echo "systemd is required" >&2; exit 1; }
install -Dm755 jonsbo-d34-rs /usr/bin/jonsbo-d34-rs
install -Dm644 jonsbo-d34-rs.service /etc/systemd/system/jonsbo-d34-rs.service
# Keep existing settings on upgrade.
[ -e /etc/jonsbo-d34-rs.conf ] || install -Dm644 jonsbo-d34-rs.conf /etc/jonsbo-d34-rs.conf
systemctl daemon-reload
systemctl enable jonsbo-d34-rs.service
systemctl restart jonsbo-d34-rs.service
echo "Installed. Status: systemctl status jonsbo-d34-rs   Sensors: jonsbo-d34-rs probe   Settings: /etc/jonsbo-d34-rs.conf"
