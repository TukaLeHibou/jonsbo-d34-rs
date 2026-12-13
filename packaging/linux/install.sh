#!/bin/sh
# Installs Jonsbo D34 Mon RS from this folder and starts the service. Run as root: sudo ./install.sh
set -eu
cd "$(dirname "$0")"
[ "$(id -u)" -eq 0 ] || { echo "Run as root: sudo $0" >&2; exit 1; }
command -v systemctl >/dev/null || { echo "systemd is required" >&2; exit 1; }
# Immutable distributions (Bazzite, Silverblue, SteamOS...) have a read-only /usr: use /usr/local/bin there.
bin=/usr/bin
if touch /usr/bin/.jonsbo-d34-rs-test 2>/dev/null; then
  rm -f /usr/bin/.jonsbo-d34-rs-test
else
  bin=/usr/local/bin
fi
install -Dm755 jonsbo-d34-rs "$bin/jonsbo-d34-rs"
sed "s|/usr/bin/jonsbo-d34-rs|$bin/jonsbo-d34-rs|" jonsbo-d34-rs.service > /etc/systemd/system/jonsbo-d34-rs.service
chmod 644 /etc/systemd/system/jonsbo-d34-rs.service
# Keep existing settings on upgrade.
[ -e /etc/jonsbo-d34-rs.conf ] || install -Dm644 jonsbo-d34-rs.conf /etc/jonsbo-d34-rs.conf
systemctl daemon-reload
systemctl enable jonsbo-d34-rs.service
systemctl restart jonsbo-d34-rs.service
echo "Installed. Status: systemctl status jonsbo-d34-rs   Sensors: jonsbo-d34-rs probe   Settings: /etc/jonsbo-d34-rs.conf"
