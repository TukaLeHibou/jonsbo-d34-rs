//! The case screen through hidraw: find /dev/hidrawN by USB id in sysfs, write 65-byte output reports.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

/// HID_ID in the hidraw device's uevent: bus 0003 (USB), vendor 5131, product 2007.
const HID_ID: &str = "0003:00005131:00002007";
const RETRY_MS: u64 = 3000;

/// The /dev/hidrawN nodes of every D34 screen plugged in.
pub fn find() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/hidraw") else { return found };
    for e in dir.flatten() {
        let uevent = std::fs::read_to_string(e.path().join("device/uevent")).unwrap_or_default();
        if uevent.lines().any(|l| l.trim().eq_ignore_ascii_case(&format!("HID_ID={HID_ID}"))) {
            found.push(PathBuf::from("/dev").join(e.file_name()));
        }
    }
    found.sort();
    found
}

#[derive(Default)]
pub struct Screens {
    open: Vec<(PathBuf, File)>,
    next_attempt: u64,
    /// The last open error, reported once rather than every 3 s.
    pub last_error: Option<String>,
}

impl Screens {
    pub fn is_connected(&self) -> bool {
        !self.open.is_empty()
    }

    /// Sends a 64-byte payload to every screen; (re)opens them at most every 3 s while none is open.
    pub fn send(&mut self, payload: &[u8; 64], now_ms: u64) -> bool {
        if self.open.is_empty() {
            if now_ms < self.next_attempt {
                return false;
            }
            self.next_attempt = now_ms + RETRY_MS;
            self.open_all();
        }
        // Report ID 0 first (the device doesn't use IDs), then the 64 data bytes.
        let mut report = [0u8; 65];
        report[1..].copy_from_slice(payload);
        let before = self.open.len();
        self.open.retain_mut(|(_, f)| f.write_all(&report).is_ok());
        if self.open.len() < before {
            // A screen that just worked is usually back at once (USB hiccup, resume): don't wait 3 s.
            self.next_attempt = 0;
        }
        !self.open.is_empty()
    }

    fn open_all(&mut self) {
        let mut error = None;
        for path in find() {
            match OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(&path) {
                Ok(f) => self.open.push((path, f)),
                Err(e) => error = Some(format!("{}: {e}", path.display())),
            }
        }
        if error != self.last_error {
            if let Some(e) = &error {
                eprintln!("cannot open the case screen, {e} (run as root, or see the udev rule in the README)");
            }
            self.last_error = error;
        }
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.open.iter().map(|(p, _)| p.clone()).collect()
    }
}
