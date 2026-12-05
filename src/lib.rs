//! Jonsbo D34 Mon RS: drives the JONSBO D34 case screen (clock, CPU/GPU temperature, CPU load and clock).
//! Windows: a tray app with a window that mirrors the screen. Linux: a systemd service.

pub mod protocol;
pub mod sensors;

#[cfg(windows)]
pub mod cpu;
#[cfg(windows)]
pub mod display;
#[cfg(windows)]
pub mod gdip;
#[cfg(windows)]
pub mod gpu;
#[cfg(windows)]
pub mod monitor;
#[cfg(windows)]
pub mod pawnio;
#[cfg(windows)]
pub mod probe;
#[cfg(windows)]
pub mod settings;
#[cfg(windows)]
pub mod strings;
#[cfg(windows)]
pub mod theme;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod window;

#[cfg(target_os = "linux")]
pub mod linux;

pub const APP_NAME: &str = "Jonsbo D34 Mon RS";

/// Appends to error.log next to settings.ini; starts over once it passes 256 KB.
#[cfg(windows)]
pub fn log_error(text: &str) {
    let dir = settings::dir();
    let file = dir.join("error.log");
    let _ = std::fs::create_dir_all(dir);
    if std::fs::metadata(&file).map(|m| m.len() > 256 * 1024).unwrap_or(false) {
        let _ = std::fs::remove_file(&file);
    }
    let t = win::local_time();
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} v{}\n{}\n\n",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond,
        env!("CARGO_PKG_VERSION"),
        text
    );
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = f.write_all(line.as_bytes());
    }
}
