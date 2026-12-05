//! Jonsbo D34 Mon RS: drives the JONSBO D34 case screen (clock, CPU/GPU temperature, CPU load and clock).
//! Windows: from the tray, with a window that mirrors the screen. Linux: as a systemd service (src/linux).

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
fn main() {
    std::process::exit(jonsbo_d34_rs::linux::main());
}

#[cfg(windows)]
fn main() {
    windows_app::main();
}

#[cfg(windows)]
mod windows_app {
    use jonsbo_d34_rs::{log_error, probe, settings, strings, tray, win};
    use std::sync::Arc;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::Threading::*;

    const INSTANCE_NAME: &str = "Global\\JonsboD34MonRS.Instance";
    const SHOW_NAME: &str = "Local\\JonsboD34MonRS.Show";
    /// The original C# app: both would take turns on the one screen.
    const ORIGINAL_INSTANCE_NAME: &str = "Global\\JonsboD34Mon.Instance";

    pub fn main() {
        let args: Vec<String> = std::env::args().collect();
        if args.len() > 1 && args[1] == "--probe" {
            std::process::exit(probe::run(args.get(2).map(String::as_str).unwrap_or("probe.txt")));
        }

        std::panic::set_hook(Box::new(|info| log_error(&info.to_string())));
        let settings = Arc::new(settings::Settings::load());
        strings::set_lang(settings.get().lang);

        // One instance per PC, not per session: two users' copies would take turns on the one case screen.
        // A second launch in the same session just asks the running one to show its window.
        let name = win::wide(INSTANCE_NAME);
        let instance = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
        let err = win::last_error();
        if instance.is_null() || err == ERROR_ALREADY_EXISTS {
            let show = win::wide(SHOW_NAME);
            let ev = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, show.as_ptr()) };
            if let Some(ev) = win::Handle::new(ev) {
                unsafe { SetEvent(ev.raw()) };
            } else {
                win::message_box(std::ptr::null_mut(), strings::running_for_another_user(), false);
            }
            return;
        }
        let _instance = win::Handle::new(instance);

        let original = win::wide(ORIGINAL_INSTANCE_NAME);
        let other = unsafe {
            OpenMutexW(0x0010_0000 /* SYNCHRONIZE */, 0, original.as_ptr())
        };
        if !other.is_null() || win::last_error() == ERROR_ACCESS_DENIED {
            drop(win::Handle::new(other));
            win::message_box(std::ptr::null_mut(), strings::other_app_running(), true);
            return;
        }

        let show = win::wide(SHOW_NAME);
        let Some(show_requested) = win::Handle::new(unsafe { CreateEventW(std::ptr::null(), 0, 0, show.as_ptr()) }) else { return };
        tray::run(settings, show_requested);
    }
}
