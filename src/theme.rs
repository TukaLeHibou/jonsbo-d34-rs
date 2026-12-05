//! The two color themes (ARGB) for the window around the case screen; the screen itself keeps its own colors.

pub struct Theme {
    pub background: u32,
    pub text: u32,
    pub dim: u32,
    pub border: u32,
    pub hover: u32,
    /// The silver frame around the case screen: edge, middle, outline.
    pub frame_edge: u32,
    pub frame_light: u32,
    pub frame_shadow: u32,
    pub ok: u32,
    pub bad: u32,
    pub accent: u32,
}

const fn c(rgb: u32) -> u32 {
    0xFF00_0000 | rgb
}

pub const DARK: Theme = Theme {
    background: c(0x17191B),
    text: c(0xEEF7FA),
    dim: c(0x7D8B90),
    border: c(0x33393D),
    hover: c(0x23282B),
    frame_edge: c(0x45484C),
    frame_light: c(0x9DA1A5),
    frame_shadow: c(0x000000),
    ok: c(0x3CCF7A),
    bad: c(0xE5534B),
    accent: c(0xFFB15C),
};

pub const LIGHT: Theme = Theme {
    background: c(0xF3F5F6),
    text: c(0x0E1214),
    dim: c(0x6A777C),
    border: c(0xD3D9DC),
    hover: c(0xE7EBED),
    frame_edge: c(0x878B8F),
    frame_light: c(0xDADDE0),
    frame_shadow: c(0x6A6E72),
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
