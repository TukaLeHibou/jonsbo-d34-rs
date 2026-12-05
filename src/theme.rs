//! The two color themes (ARGB), the same as the original app.

pub struct Theme {
    pub background: u32,
    pub text: u32,
    pub label: u32,
    pub ghost: u32,
    pub dim: u32,
    pub rule: u32,
    pub border: u32,
    pub hover: u32,
    pub warm: u32,
    pub hot: u32,
    pub bar_off: u32,
    pub ok: u32,
    pub bad: u32,
    pub accent: u32,
}

const fn c(rgb: u32) -> u32 {
    0xFF00_0000 | rgb
}

pub const DARK: Theme = Theme {
    background: c(0x0D0F10),
    text: c(0xEEF7FA),
    label: c(0xCFD8DC),
    ghost: c(0x1A1F22),
    dim: c(0x7D8B90),
    rule: c(0xAEB9BD),
    border: c(0x2A3033),
    hover: c(0x171C1F),
    warm: c(0xFF9A2E),
    hot: c(0xFF5A4A),
    bar_off: c(0x262B2E),
    ok: c(0x3CCF7A),
    bad: c(0xE5534B),
    accent: c(0xFFB15C),
};

pub const LIGHT: Theme = Theme {
    background: c(0xF3F5F6),
    text: c(0x0E1214),
    label: c(0x3C474C),
    ghost: c(0xE0E5E7),
    dim: c(0x6A777C),
    rule: c(0x3C474C),
    border: c(0xD3D9DC),
    hover: c(0xE7EBED),
    warm: c(0xF07F12),
    hot: c(0xE0402F),
    bar_off: c(0xD7DDE0),
    ok: c(0x1F9D57),
    bad: c(0xC93C33),
    accent: c(0xD9730D),
};

pub fn get(dark: bool) -> &'static Theme {
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

/// Native popup menus follow the app theme (uxtheme's SetPreferredAppMode / FlushMenuThemes, the same
/// undocumented calls Explorer and most Win32 apps use; silently skipped where they don't exist).
pub fn apply_menu_theme(dark: bool) {
    use windows_sys::Win32::System::LibraryLoader::*;
    unsafe {
        let name = crate::win::wide("uxtheme.dll");
        let lib = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if lib.is_null() {
            return;
        }
        // Ordinal 135: SetPreferredAppMode (Windows 10 1903+); 2 = force dark, 3 = force light.
        if let Some(f) = GetProcAddress(lib, 135usize as *const u8) {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set(if dark { 2 } else { 3 });
        }
        // Ordinal 136: FlushMenuThemes.
        if let Some(f) = GetProcAddress(lib, 136usize as *const u8) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(f);
            flush();
        }
    }
}
