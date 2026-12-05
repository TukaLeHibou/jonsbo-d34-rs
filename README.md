# Jonsbo D34 Mon RS

Small Windows tray app that drives the screen of the **JONSBO D34** case: clock, CPU temperature, CPU load,
CPU clock and GPU temperature. A Rust port of [Jonsbo D34 Mon](https://github.com/perseval-BLR/JonsboD34Mon),
a replacement for JONSBO's own *PC Monitor All*.

- One ~0.5 MB exe, no runtime to install, a few MB of RAM.
- No sensor library: CPU sensors are read through the signed [PawnIO](https://pawnio.eu) driver with the
  official signed modules, GPU temperature straight from Windows (the query Task Manager uses).
- Window drawn as the case screen itself (frame, glass panel, same layout), silver or dark frame, English / French / Russian, °C / °F,
  sensor refresh rate from 250 ms to 5 s (tray submenu or window button),
  sensor picker per value, autostart without UAC prompt, portable mode.

## Install

1. Download the `.msi` for your language from [Releases](../../releases) (or the portable `.zip`).
2. Run it. The file isn't code-signed, so SmartScreen warns: *More info* > *Run anyway*.
   Windows then asks for admin rights: the setup also installs PawnIO if it is missing.
3. That's it: the app sits in the tray, and *Autostart* in its window starts it with Windows.

Check the download against `SHA256SUMS.txt` on the release page:
`Get-FileHash .\JonsboD34MonRS.1.0.0.en.msi -Algorithm SHA256`.

Requirements:

- Windows 10 or 11, 64-bit
- a JONSBO D34 with its screen plugged into an internal USB header
- JONSBO's *PC Monitor All* uninstalled (two apps would fight over the screen)
- for the CPU temperature and clock: AMD Ryzen / Threadripper (Zen 1 to Zen 5) or Intel Core.
  Other CPUs still get load, the Windows clock and the GPU temperature.

## Sensors

| Value | Options |
|---|---|
| CPU temp. | AMD: `Core (Tctl/Tdie)` (default), per-CCD `CCDn (Tdie)`, CCDs max/average. Intel: `CPU Package` (default), per-core, core max |
| GPU temp. | each discrete GPU that reports a temperature (NVIDIA, AMD, Intel) |
| CPU usage | `CPU Total` (default), `CPU Core Max` |
| CPU freq. | highest core clock (default), per core, Windows' average |

`Core (Tctl/Tdie)` is the sensor the BIOS fan curves follow on Ryzen.

Troubleshooting: `jonsbo-d34-rs.exe --probe probe.txt` (from an admin prompt) writes every sensor it finds,
the defaults it would pick and the cost of a refresh. Errors go to `%APPDATA%\JonsboD34MonRS\error.log`.

## Build

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

The script downloads a pinned, checksum-verified standalone Rust toolchain and PawnIO setup into `.toolchain\`
and builds everything from there: nothing is installed on the PC. The MSI needs a .NET SDK 8+ on the PC
(WiX 5 runs through it; its packages also stay in `.toolchain\`). `-SkipInstaller` builds the exe and the
portable zip only. Output goes to `dist\`.

## License

MIT, see [LICENSE](LICENSE). Third-party parts: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
Not affiliated with JONSBO.
