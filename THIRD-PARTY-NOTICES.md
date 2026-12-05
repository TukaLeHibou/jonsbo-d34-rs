# Third-party notices

Jonsbo D34 Mon RS itself is MIT-licensed (see [LICENSE](LICENSE)). It is a Rust port of
[Jonsbo D34 Mon](https://github.com/perseval-BLR/JonsboD34Mon) (MIT), and uses or ships the components below,
each under its own license. Their source code is available at the links given.

| Component | Used for | License | Source |
|---|---|---|---|
| [PawnIO](https://pawnio.eu) 2.2.0 - `PawnIO_setup.exe`, unmodified official signed release | kernel driver giving access to CPU sensors; installed by our setup if missing | GPL-2.0 | github.com/namazso/PawnIO, releases: github.com/namazso/PawnIO.Setup |
| PawnIO modules 0.2.12 - `AMDFamily17.bin`, `IntelMSR.bin`, unmodified official signed builds, embedded in the exe | the sensor reads PawnIO runs (AMD SMN/MSR, Intel MSR) | LGPL-2.1 (see `vendor/pawnio-modules/COPYING`) | github.com/namazso/PawnIO.Modules |
| [DSEG7 Classic](https://github.com/keshikan/DSEG) font, embedded in the exe | seven-segment digits in the window | SIL Open Font License 1.1 | github.com/keshikan/DSEG |
| [windows-sys / windows-targets](https://github.com/microsoft/windows-rs) | Windows API bindings | MIT or Apache-2.0 | github.com/microsoft/windows-rs |
| Rust standard library | runtime | MIT or Apache-2.0 | github.com/rust-lang/rust |
| [WiX Toolset](https://wixtoolset.org) 5 | building the installer (not shipped as a program) | MS-RL | github.com/wixtoolset/wix |

The CPU temperature and clock formulas follow [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)
(MPL-2.0) and the Linux `k10temp` driver; no code from them is included.

PawnIO is installed as a separate product (it has its own entry in *Apps and features*) and is not
removed when Jonsbo D34 Mon RS is uninstalled, because other monitoring tools may rely on it.

The screen protocol comes from the original Jonsbo D34 Mon, which worked it out for interoperability
from JONSBO's PC Monitor All. No JONSBO or HWiNFO code or binaries are included.
