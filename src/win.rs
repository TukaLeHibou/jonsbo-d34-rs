//! Small helpers around raw Win32 calls.

use std::ffi::c_void;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};

/// UTF-16, nul-terminated.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A kernel handle closed on drop. Kernel handles may be used from any thread.
pub struct Handle(pub HANDLE);

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    /// None for null and INVALID_HANDLE_VALUE.
    pub fn new(h: HANDLE) -> Option<Self> {
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(Handle(h))
        }
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub fn tick_ms() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

/// Local wall-clock time, read fresh each call (follows time zone changes without a restart).
pub fn local_time() -> windows_sys::Win32::Foundation::SYSTEMTIME {
    unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    }
}

/// Hands unused pages back to the OS (after start-up and after the window closes).
pub fn trim_working_set() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

pub fn last_error() -> u32 {
    unsafe { windows_sys::Win32::Foundation::GetLastError() }
}

/// HKLM key exists (64-bit view).
pub fn hklm_key_exists(path: &str) -> bool {
    use windows_sys::Win32::System::Registry::*;
    let p = wide(path);
    let mut key: HKEY = std::ptr::null_mut();
    let ok = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, p.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut key) } == 0;
    if ok {
        unsafe { RegCloseKey(key) };
    }
    ok
}

pub fn exe_path() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Shows a message box (owner may be null).
pub fn message_box(owner: *mut c_void, text: &str, warning: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let t = wide(text);
    let c = wide(crate::APP_NAME);
    let icon = if warning { MB_ICONWARNING } else { MB_ICONINFORMATION };
    unsafe { MessageBoxW(owner, t.as_ptr(), c.as_ptr(), MB_OK | icon) };
}
