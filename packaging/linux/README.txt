Jonsbo D34 Mon RS for Linux
https://github.com/TukaLeHibou/jonsbo-d34-rs

Feeds the JONSBO D34 case screen (time, CPU/GPU temperature, CPU load and clock) from a systemd service.
One static binary, no dependency. x86_64, any distribution with systemd.

Install:     sudo ./install.sh
Sensors:     jonsbo-d34-rs probe
Settings:    /etc/jonsbo-d34-rs.conf (re-read on change, no restart needed)
Status/log:  systemctl status jonsbo-d34-rs ; journalctl -u jonsbo-d34-rs
Uninstall:   sudo ./uninstall.sh [--purge]

Immutable distributions (Bazzite, Silverblue, SteamOS...): same commands, the binary goes to /usr/local/bin.

Sensors: CPU through the kernel's hwmon drivers (k10temp / zenpower for AMD, coretemp for Intel),
GPU through amdgpu / radeon / nouveau / xe / i915, and NVIDIA through nvidia-smi (proprietary driver).
