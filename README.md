<div align="center">

# Jonsbo D34 Mon RS

**Drives the little screen of the JONSBO D34 case. Light, quiet, and without JONSBO's bloated app.**

[![Release](https://img.shields.io/github/v/release/TukaLeHibou/jonsbo-d34-rs?label=release)](../../releases/latest)
![Windows 10/11 x64](https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0078D4)
![Linux x86_64](https://img.shields.io/badge/Linux-x86__64-FCC624?logo=linux&logoColor=black)
![Rust](https://img.shields.io/badge/made%20with-Rust-B7410E)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

<img src="docs/window.png" alt="The app window: a copy of the case screen showing time, CPU temperature, GPU temperature, CPU usage and CPU clock" width="250">

</div>

The D34's front screen shows the time, CPU temperature, GPU temperature, CPU load and CPU clock, but only
while an app on the PC feeds it. JONSBO's own *PC Monitor All* does that for 15 to 19 % of a CPU core,
72 MB of RAM and a handle leak, and Windows Defender flags it.
This is a lightweight replacement written in Rust, with no .NET and no sensor library.
It runs on **Windows** (tray app with a window) and **Linux** (a small systemd service, [see below](#linux)).

> 💡 **Inspired by [perseval-BLR/JonsboD34Mon](https://github.com/perseval-BLR/JonsboD34Mon)** by
> [@perseval-BLR](https://github.com/perseval-BLR), the C# app that first freed the D34 from PC Monitor All
> and worked out the screen's protocol. This project is a Rust port of it: go give it a ⭐ too.

## Why it's nice

|                        | PC Monitor All (JONSBO) | Jonsbo D34 Mon RS |
|------------------------|-------------------------|-------------------|
| CPU use                | 15–19 % of a core       | **~0.15 %** of a core |
| Memory                 | 72 MB                   | **~9 MB** private, ~3 MB in RAM |
| Handles                | 44,000+, growing ~5/s   | ~255, stable |
| Size                   | 10+ MB                  | **one 0.5 MB exe** |
| Runtime to install     | .NET Framework          | none |

*Measured on a Ryzen 7 7800X3D + RTX 5080, refresh at 1 s, window closed.*

- 🖥️ **The window is the case screen**: same layout, same seven-segment digits, a glass panel in a silver
  (or dark) frame. What you see is what the case shows.
- 🌡️ **Real sensors**: CPU temperature and clock come through the signed [PawnIO](https://pawnio.eu) driver and
  its official modules (AMD Zen 1–5, Intel Core). GPU temperature comes straight from Windows, through the same
  query Task Manager uses (NVIDIA, AMD, Intel).
- 🎛️ **Pick your sensor** for each value: click it. Tctl/Tdie, a CCD, the hottest core, the fastest core...
- ⏱️ **Refresh rate** from 250 ms to 5 s, from the window or the tray menu.
- 🌍 English, French, Russian · °C / °F · dark or light frame.
- 🚀 **Autostart without a UAC prompt** (through a scheduled task), and a **portable** mode if you'd rather not install.

## Install on Windows

1. Grab the `.msi` for your language from the [latest release](../../releases/latest)
   (or the portable `.zip`).
2. Run it. The file isn't code-signed, so SmartScreen complains: *More info* > *Run anyway*.
   Windows then asks for admin rights, because the setup also installs PawnIO if it's missing.
3. Done: the app sits in the tray. Click its icon to open the window, and turn on *Autostart*.

Check your download against `SHA256SUMS.txt` on the release page:

```powershell
Get-FileHash .\JonsboD34MonRS.1.1.1.en.msi -Algorithm SHA256
```

You need:

- Windows 10 or 11, 64-bit
- a JONSBO D34 with its screen plugged into an internal USB header
- JONSBO's *PC Monitor All* uninstalled (two apps would fight over the screen)
- for CPU temperature and clock: AMD Ryzen / Threadripper (Zen 1 to Zen 5) or Intel Core.
  Other CPUs still get the load, the Windows clock and the GPU temperature.

## Using it on Windows

- **Click** the tray icon to open the window. **Right-click** it for the quick menu (screen on/off, °F, refresh rate, quit).
- **Click a value** in the window to choose which sensor feeds it.
- **Drag** the window by any empty spot on the panel. The **–** button sends it back to the tray.
- **Screen** turns the case screen off and on. **Quit** stops the app and blanks the screen.

| Value | Sensors |
|---|---|
| CPU temp. | AMD: `Core (Tctl/Tdie)` (default), each `CCDn (Tdie)`, CCD max / average. Intel: `CPU Package` (default), each core, core max |
| GPU temp. | each GPU that reports a temperature. The default is the one with the most dedicated memory, so not the iGPU |
| CPU usage | `CPU Total` (default), `CPU Core Max` |
| CPU freq. | fastest core (default), each core, Windows' average |

On Ryzen, `Core (Tctl/Tdie)` is the sensor the BIOS fan curves follow.

## Linux

On Linux it's a small **systemd service** with no window: one static binary (x86_64, any distribution),
**~0.1 % of a core and under 1 MB of RAM**. No library, no driver to add: everything comes from the kernel.

| Value | Where it comes from |
|---|---|
| CPU temp. | hwmon `k10temp` / `zenpower` (AMD: Tctl, each CCD, CCD max / average) or `coretemp` (Intel: package, each core, core max) |
| GPU temp. | hwmon `amdgpu` / `radeon` / `nouveau` / `xe` / `i915`; NVIDIA (proprietary driver) through `nvidia-smi`, kept running in its own loop mode |
| CPU usage | `/proc/stat`: total or busiest core |
| CPU freq. | cpufreq: fastest core (default), average, or each CPU |

**Debian, Ubuntu, Mint, Pop!_OS...**: download `jonsbo-d34-rs_1.1.1_amd64.deb` from the
[latest release](../../releases/latest), then:

```sh
sudo apt install ./jonsbo-d34-rs_1.1.1_amd64.deb
```

**Any other distribution with systemd** (Fedora, Arch, openSUSE, and immutable ones like Bazzite, Silverblue
or SteamOS, where the binary goes to `/usr/local/bin`): take the `.tar.gz`, then:

```sh
tar -xzf jonsbo-d34-rs-1.1.1-linux-x86_64.tar.gz
sudo ./jonsbo-d34-rs-1.1.1-linux-x86_64/install.sh      # uninstall.sh [--purge] removes it
```

The service starts right away and at every boot. Then:

```sh
jonsbo-d34-rs probe                  # every sensor with its key and value, * = shown on the screen
sudoedit /etc/jonsbo-d34-rs.conf     # sensors, °F, refresh rate: applied within a second, no restart
journalctl -u jonsbo-d34-rs          # log: screen connected / disconnected
```

```ini
# /etc/jonsbo-d34-rs.conf
# A sensor key from 'probe' for each value; empty = automatic.
CpuTemp=cpu:ccd1
GpuTemp=
CpuUsage=
CpuFreq=
Fahrenheit=0
# 0 = screen off, the service keeps running.
ScreenOn=1
# 250 to 10000 ms.
RefreshMs=1000
```

The service runs as root, because the screen's `/dev/hidrawN` belongs to root, but systemd's sandboxing takes away
every capability, the network and write access to the system. Stopping it blanks the screen.

> Tested on Debian 13 (sensors, service, packages). Driving a real D34 screen from Linux hasn't been tested yet:
> if you try it, please open an [issue](../../issues) to say whether it works.

## Something wrong?

On Windows, from an admin prompt, `jonsbo-d34-rs.exe --probe probe.txt` writes every sensor it finds, the defaults
it would pick and how long a refresh takes. Errors go to `%APPDATA%\JonsboD34MonRS\error.log`.
On Linux, use `jonsbo-d34-rs probe` and `journalctl -u jonsbo-d34-rs`.
Open an [issue](../../issues) with that output and your CPU / GPU model.

## Build it yourself

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

The script downloads a pinned, checksum-verified standalone Rust toolchain and the PawnIO setup into
`.toolchain\`, and builds everything from there. **Nothing gets installed on your PC**: deleting `.toolchain\`
removes it all. The MSI needs a .NET SDK 8+ to run WiX 5, whose packages also stay in `.toolchain\`.
The Linux build comes from the same script, on the same Windows PC: a static musl binary, linked by Rust's own
`rust-lld`, then packed as `.deb` and `.tar.gz` by Windows' built-in `tar`. No Linux machine or toolchain needed.
`-SkipInstaller` skips the MSI, `-SkipLinux` the Linux packages. Output lands in `dist\`.

## Credits and license

MIT, see [LICENSE](LICENSE). Thanks to the authors of [Jonsbo D34 Mon](https://github.com/perseval-BLR/JonsboD34Mon),
who worked out the screen's protocol, to [PawnIO](https://pawnio.eu) for the signed driver and modules (LGPL), and to
[DSEG](https://github.com/keshikan/DSEG) for the seven-segment font (OFL).
Details are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Not affiliated with JONSBO.
