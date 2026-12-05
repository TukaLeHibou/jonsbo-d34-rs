//! The window: a live replica of the D34 screen, painted by hand with GDI+ (no images, no controls).
//! It exists only while open; closing it frees everything it allocated.
//! Layout is in logical 96-dpi units and scaled to the monitor's DPI.

use crate::gdip::{self, Font, Gfx, PrivateFamily, Rect};
use crate::monitor::{Snapshot, WM_APP_UPDATED};
use crate::sensors::{Metric, METRICS};
use crate::settings::autostart;
use crate::theme::{self, Theme};
use crate::tray::{self, WM_APP_EXIT};
use crate::{strings as L, win, APP_NAME};
use std::cell::RefCell;
use std::ptr::null_mut;
use std::sync::atomic::Ordering;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
const W: f32 = 300.0;
const H: f32 = 592.0;

// Hit-test ids
const ID_THEME: i32 = 1;
const ID_MINIMIZE: i32 = 2;
const ID_LANGUAGE: i32 = 3;
const ID_QUIT: i32 = 4;
const ID_METRIC: i32 = 10;
const ID_UNIT: i32 = 20;
const ID_AUTOSTART: i32 = 21;
const ID_SCREEN: i32 = 22;
const ID_REFRESH: i32 = 23;
const ID_GEAR: i32 = 30;

/// Focus order: the four values, the toggles, quit, then the header buttons. Gears repeat the values.
const FOCUS_ORDER: [i32; 12] = [
    ID_METRIC,
    ID_METRIC + 1,
    ID_METRIC + 2,
    ID_METRIC + 3,
    ID_UNIT,
    ID_AUTOSTART,
    ID_SCREEN,
    ID_REFRESH,
    ID_QUIT,
    ID_LANGUAGE,
    ID_THEME,
    ID_MINIMIZE,
];

// Segoe Fluent Icons / MDL2 Assets glyphs
const GLYPH_SUN: &str = "\u{E706}";
const GLYPH_MOON: &str = "\u{E708}";
const GLYPH_MINIMIZE: &str = "\u{E921}";
const GLYPH_GEAR: &str = "\u{E713}";
const GLYPH_POWER: &str = "\u{E7E8}";
const GLYPH_REFRESH: &str = "\u{E72C}";

const CLASS: &str = "JonsboD34MonRS.Window";
static SEGMENT_FONT: &[u8] = include_bytes!("../assets/DSEG7Classic-Bold.ttf");

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static SEGMENT: RefCell<Option<PrivateFamily>> = const { RefCell::new(None) };
}

struct Fonts {
    seg_time: Font,
    seg_big: Font,
    seg_mid: Font,
    label: Font,
    small: Font,
    unit: Font,
    pill: Font,
    glyph: Font,
    gear: Font,
}

impl Fonts {
    fn create() -> Option<Fonts> {
        let seg = |px| {
            SEGMENT.with(|s| {
                let mut s = s.borrow_mut();
                if s.is_none() {
                    *s = PrivateFamily::load(SEGMENT_FONT);
                }
                s.as_ref().and_then(|f| f.font(px)).or_else(|| Font::system("Consolas", px))
            })
        };
        let ui = |family: &str, px| Font::system(family, px).or_else(|| Font::system("Segoe UI", px)).or_else(|| Font::system("Arial", px));
        let glyphs =
            |px| Font::system("Segoe Fluent Icons", px).or_else(|| Font::system("Segoe MDL2 Assets", px)).or_else(|| ui("Segoe UI", px));
        Some(Fonts {
            seg_time: seg(34.0)?,
            seg_big: seg(56.0)?,
            seg_mid: seg(28.0)?,
            label: ui("Segoe UI Semibold", 13.0)?,
            small: ui("Segoe UI", 12.0)?,
            unit: ui("Segoe UI Semibold", 13.0)?,
            pill: ui("Segoe UI", 12.0)?,
            glyph: glyphs(12.0)?,
            gear: glyphs(15.0)?,
        })
    }
}

struct State {
    hwnd: HWND,
    fonts: Fonts,
    hits: Vec<(Rect, i32)>,
    hover: i32,
    focus: i32,
    keyboard: bool,
    tracking: bool,
}

pub fn register_class() {
    unsafe {
        let class = win::wide(CLASS);
        let hinst = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hIcon: tray::app_icon(false),
            hIconSm: tray::app_icon(true),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);
    }
}

fn hwnd() -> HWND {
    STATE.with(|s| s.borrow().as_ref().map(|s| s.hwnd).unwrap_or(null_mut()))
}

/// Opens the window above the tray, or brings it back to the front.
pub fn show() {
    let existing = hwnd();
    unsafe {
        if !existing.is_null() {
            if IsIconic(existing) != 0 {
                ShowWindow(existing, SW_RESTORE);
            }
            SetForegroundWindow(existing);
            return;
        }
        let Some(fonts) = Fonts::create() else { return };
        let class = win::wide(CLASS);
        let title = win::wide(APP_NAME);
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        let h = CreateWindowExW(
            WS_EX_APPWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            cursor.x,
            cursor.y,
            10,
            10,
            null_mut(),
            null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        );
        if h.is_null() {
            return;
        }
        STATE.with(|s| {
            *s.borrow_mut() = Some(State { hwnd: h, fonts, hits: Vec::new(), hover: -1, focus: -1, keyboard: false, tracking: false })
        });
        let round: i32 = DWMWCP_ROUND;
        DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&round as *const i32).cast(), 4);

        // DPI is only known once the window exists: size and place it here, above the tray.
        let (w, hh) = size_for(h);
        let area = work_area(h);
        SetWindowPos(h, null_mut(), area.right - w - 12, area.bottom - hh - 12, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
        keep_on_screen(h);
        tray::shared().notify_hwnd.store(h as isize, Ordering::SeqCst);
        ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h);
    }
}

pub fn close() {
    let h = hwnd();
    if !h.is_null() {
        unsafe { DestroyWindow(h) };
    }
}

pub fn invalidate() {
    let h = hwnd();
    if !h.is_null() {
        unsafe { InvalidateRect(h, std::ptr::null(), 0) };
    }
}

fn zoom(h: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(h) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

fn size_for(h: HWND) -> (i32, i32) {
    let z = zoom(h);
    ((W * z).round() as i32, (H * z).round() as i32)
}

fn work_area(h: HWND) -> RECT {
    unsafe {
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        mi.rcWork
    }
}

/// Pulls the window inside the working area (the 592-px card is 888 px at 150 %).
fn keep_on_screen(h: HWND) {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut r);
        let area = work_area(h);
        let (w, hh) = (r.right - r.left, r.bottom - r.top);
        let x = r.left.clamp(area.left, (area.right - w).max(area.left));
        let y = r.top.clamp(area.top, (area.bottom - hh).max(area.top));
        if x != r.left || y != r.top {
            SetWindowPos(h, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(h);
            0
        }
        WM_ERASEBKGND => 1,
        WM_APP_UPDATED => {
            InvalidateRect(h, std::ptr::null(), 0);
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse(lp);
            let changed = with_state(|s| {
                if !s.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: h,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut t);
                    s.tracking = true;
                }
                let id = hit_test(s, h, x, y);
                let changed = id != s.hover;
                s.hover = id;
                changed
            });
            if changed == Some(true) {
                InvalidateRect(h, std::ptr::null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            with_state(|s| {
                s.tracking = false;
                s.hover = -1;
            });
            InvalidateRect(h, std::ptr::null(), 0);
            0
        }
        WM_SETCURSOR => {
            if (lp & 0xFFFF) as u32 == HTCLIENT {
                let hot = with_state(|s| s.hover >= 0).unwrap_or(false);
                SetCursor(LoadCursorW(null_mut(), if hot { IDC_HAND } else { IDC_ARROW }));
                return 1;
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse(lp);
            let id = with_state(|s| {
                s.keyboard = false; // focus ring only while the keyboard is in use, like Windows itself
                hit_test(s, h, x, y)
            })
            .unwrap_or(-1);
            if id == -1 {
                // Drag the window by any empty spot.
                ReleaseCapture();
                SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            } else {
                activate(h, id);
            }
            0
        }
        WM_KEYDOWN => {
            let shift = GetKeyState(VK_SHIFT as i32) < 0;
            match wp as u16 {
                VK_ESCAPE => close(),
                VK_TAB if shift => move_focus(h, -1),
                VK_TAB | VK_DOWN | VK_RIGHT => move_focus(h, 1),
                VK_UP | VK_LEFT => move_focus(h, -1),
                VK_RETURN | VK_SPACE => {
                    if let Some(id) = with_state(|s| (s.focus >= 0).then(|| FOCUS_ORDER[s.focus as usize])).flatten() {
                        activate(h, id);
                    }
                }
                _ => {}
            }
            0
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            let (w, hh) = size_for(h);
            SetWindowPos(h, null_mut(), 0, 0, w, hh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            // Another scale means another size: the fixed-size card can end up past the edge.
            keep_on_screen(h);
            InvalidateRect(h, std::ptr::null(), 0);
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            tray::shared().notify_hwnd.store(0, Ordering::SeqCst);
            STATE.with(|s| *s.borrow_mut() = None);
            // Window resources are gone; give the memory back to the OS.
            win::trim_working_set();
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

fn mouse(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32)
}

fn hit_test(s: &State, h: HWND, x: i32, y: i32) -> i32 {
    let z = zoom(h);
    let (px, py) = (x as f32 / z, y as f32 / z);
    s.hits.iter().find(|(r, _)| r.contains(px, py)).map(|(_, id)| *id).unwrap_or(-1)
}

fn move_focus(h: HWND, step: i32) {
    with_state(|s| {
        s.keyboard = true;
        let n = FOCUS_ORDER.len() as i32;
        s.focus = if s.focus < 0 {
            if step > 0 {
                0
            } else {
                n - 1
            }
        } else {
            (s.focus + step + n) % n
        };
    });
    unsafe { InvalidateRect(h, std::ptr::null(), 0) };
}

fn activate(h: HWND, id: i32) {
    let shared = tray::shared();
    let settings = &shared.settings;
    match id {
        ID_MINIMIZE => {
            close();
            return;
        }
        ID_QUIT => {
            unsafe { PostMessageW(tray::hwnd(), WM_APP_EXIT, 0, 0) };
            return;
        }
        ID_THEME => {
            settings.update(|d| d.dark = !d.dark);
            theme::apply_menu_theme(settings.get().dark);
        }
        ID_LANGUAGE => {
            settings.update(|d| d.lang = (d.lang + 1) % L::COUNT);
            L::set_lang(settings.get().lang);
        }
        ID_UNIT => {
            settings.update(|d| d.fahrenheit = !d.fahrenheit);
            shared.poke();
        }
        ID_SCREEN => {
            settings.update(|d| d.screen_on = !d.screen_on);
            shared.poke();
        }
        ID_AUTOSTART => toggle_autostart(h),
        ID_REFRESH => {
            // The same choices as the tray submenu, opening upwards from the button.
            if let Some(r) = hit_rect(id) {
                let z = zoom(h);
                let mut pt = POINT { x: (r.x * z) as i32, y: (r.y * z) as i32 };
                unsafe {
                    ClientToScreen(h, &mut pt);
                    let menu = tray::refresh_menu(settings.get().refresh_ms);
                    let cmd = TrackPopupMenuEx(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                        pt.x,
                        pt.y,
                        h,
                        std::ptr::null(),
                    );
                    DestroyMenu(menu);
                    tray::apply_refresh(cmd as usize);
                }
            }
        }
        _ if (ID_METRIC..ID_METRIC + 4).contains(&id) => {
            if let Some(r) = hit_rect(id) {
                sensor_menu(h, METRICS[(id - ID_METRIC) as usize], r.x, r.bottom(), false);
            }
        }
        _ if (ID_GEAR..ID_GEAR + 4).contains(&id) => {
            // Opens leftwards from the gear so the (wide) list stays inside the window's screen.
            if let Some(r) = hit_rect(id) {
                sensor_menu(h, METRICS[(id - ID_GEAR) as usize], r.right(), r.bottom(), true);
            }
        }
        _ => {}
    }
    unsafe { InvalidateRect(h, std::ptr::null(), 0) };
}

/// The rectangle a hit-test id had in the last paint, if it was drawn then.
fn hit_rect(id: i32) -> Option<Rect> {
    with_state(|s| s.hits.iter().find(|(_, i)| *i == id).map(|(r, _)| *r)).flatten()
}

fn toggle_autostart(h: HWND) {
    let settings = &tray::shared().settings;
    let want = !settings.get().autostart;
    unsafe { SetCursor(LoadCursorW(null_mut(), IDC_WAIT)) };
    let result = autostart::set(want);
    unsafe { SetCursor(LoadCursorW(null_mut(), IDC_ARROW)) };
    match result {
        Ok(()) => settings.update(|d| {
            d.autostart = want;
            d.autostart_exe = if want { win::exe_path() } else { String::new() };
        }),
        Err(e) => win::message_box(h, &format!("{}\n{}", L::autostart_failed(), e), true),
    }
}

fn sensor_menu(h: HWND, metric: Metric, x: f32, y: f32, left: bool) {
    let shared = tray::shared();
    let st = shared.settings.get();
    let all = shared.sensors();
    let options: Vec<_> = all.iter().flatten().filter(|s| s.metric == metric).cloned().collect();
    let current = shared.selected_key(metric);
    unsafe {
        let menu = CreatePopupMenu();
        let add = |flags: u32, id: usize, text: &str| {
            let w = win::wide(text);
            AppendMenuW(menu, flags, id, w.as_ptr());
        };
        if options.is_empty() {
            add(MF_STRING | MF_GRAYED, 0, if all.is_none() { L::sensors_loading() } else { L::no_sensors() });
        }
        for (i, o) in options.iter().enumerate() {
            let mut title = L::option_title(&o.key, &o.title);
            // Same label on two devices (e.g. two "CPU Total") > add the device name.
            if options.iter().filter(|x| x.title == o.title).count() > 1 && !o.device.is_empty() {
                title += &format!("  ·  {}", o.device);
            }
            let text = format!("{}\t{}", title.replace('&', "&&"), format_option(metric, o.value, st.fahrenheit));
            let checked = if current.as_deref() == Some(o.key.as_str()) { MF_CHECKED } else { MF_UNCHECKED };
            add(MF_STRING | checked, 1000 + i, &text);
        }
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, 999, L::refresh_sensors());

        let z = zoom(h);
        let mut pt = POINT { x: (x * z) as i32, y: (y * z) as i32 };
        ClientToScreen(h, &mut pt);
        let align = if left { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        let cmd = TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_TOPALIGN | align, pt.x, pt.y, h, std::ptr::null()) as usize;
        DestroyMenu(menu);
        if cmd == 999 {
            shared.request_rescan();
        } else if cmd >= 1000 && cmd - 1000 < options.len() {
            let key = options[cmd - 1000].key.clone();
            shared.settings.update(|d| d.sensors[metric as usize] = key);
            shared.poke();
        }
    }
}

fn format_option(m: Metric, v: f64, fahrenheit: bool) -> String {
    if v.is_nan() {
        return "—".into();
    }
    match m {
        Metric::CpuTemp | Metric::GpuTemp => format!("{} {}", temp(v, fahrenheit), unit(fahrenheit)),
        Metric::CpuUsage => format!("{} %", whole(v)),
        Metric::CpuFreq => format!("{:.2} GHz", v / 1000.0),
    }
}

fn unit(fahrenheit: bool) -> &'static str {
    if fahrenheit {
        "°F"
    } else {
        "°C"
    }
}

fn temp(c: f64, fahrenheit: bool) -> String {
    whole(if fahrenheit { c * 1.8 + 32.0 } else { c })
}

fn whole(v: f64) -> String {
    if v.is_nan() {
        "--".into()
    } else {
        format!("{}", v.round() as i64)
    }
}

// ---- Painting -------------------------------------------------------------------------------

fn paint(h: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(h, &mut ps);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(h, &mut rc);
        let (cw, ch) = (rc.right - rc.left, rc.bottom - rc.top);
        // Double buffering: paint into a bitmap, then copy it in one go.
        let mem = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, cw.max(1), ch.max(1));
        let old = SelectObject(mem, bmp);
        // The GDI+ graphics is released at the end of this block, before the copy.
        if let Some(g) = Gfx::from_hdc(mem) {
            with_state(|s| draw(s, &g, h, cw, ch));
        }
        BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
        EndPaint(h, &ps);
    }
}

fn draw(s: &mut State, g: &Gfx, h: HWND, cw: i32, ch: i32) {
    let shared = tray::shared();
    let st = shared.settings.get();
    let t = theme::get(st.dark);
    let snap = shared.current();
    let z = zoom(h);
    g.clear(t.background);
    g.smooth(true);
    g.scale(z);
    s.hits.clear();
    let hover = s.hover;
    let f = &s.fonts;
    let mut hits: Vec<(Rect, i32)> = Vec::new();

    let mut p = Painter { g, t, f, hover, hits: &mut hits, fahrenheit: st.fahrenheit };

    // Header: status, language, theme, close
    let dot = if snap.error.is_some() {
        t.bad
    } else if snap.screen_connected {
        t.ok
    } else {
        t.dim
    };
    g.fill_ellipse(dot, Rect::new(20.0, 20.0, 7.0, 7.0));
    let status = match &snap.error {
        Some(e) => L::error(e),
        None if snap.screen_connected => (if st.screen_on { L::screen_connected() } else { L::screen_off() }).into(),
        None => L::screen_not_found().into(),
    };
    g.text(&f.small, &status, t.dim, 32.0, 15.0);
    p.button(ID_LANGUAGE, Rect::new(W - 92.0, 10.0, 26.0, 26.0), L::language_button(), &f.pill, false, false);
    p.button(ID_THEME, Rect::new(W - 64.0, 10.0, 26.0, 26.0), if st.dark { GLYPH_SUN } else { GLYPH_MOON }, &f.glyph, false, false);
    // Minimize = hide to the tray (the window is freed; sensors and the screen keep running).
    p.button(ID_MINIMIZE, Rect::new(W - 36.0, 10.0, 26.0, 26.0), GLYPH_MINIMIZE, &f.glyph, false, false);

    // TIME
    p.label("TIME", 52.0);
    p.digits(-1, &f.seg_time, Some("88:88"), &format!("{:02}:{:02}", snap.hour, snap.minute), None, 72.0);
    p.rule(130.0);

    // CPU TEMP. with the 10-step bar
    p.label("CPU TEMP.", 146.0);
    p.bar(snap.cpu_temp, 170.0);
    let u = unit(st.fahrenheit);
    p.digits(Metric::CpuTemp as i32, &f.seg_big, None, &temp_or_dash(&snap, snap.cpu_temp, st.fahrenheit), Some(u), 186.0);
    p.rule(268.0);

    p.label("GPU TEMP.", 282.0);
    p.digits(Metric::GpuTemp as i32, &f.seg_mid, None, &temp_or_dash(&snap, snap.gpu_temp, st.fahrenheit), Some(u), 302.0);
    p.label("CPU USAGE", 348.0);
    p.digits(Metric::CpuUsage as i32, &f.seg_mid, None, &whole(snap.cpu_usage), Some("%"), 368.0);
    p.label("CPU FREQ", 414.0);
    let ghz = if snap.cpu_freq_mhz.is_nan() { "-.-".to_string() } else { format!("{:.1}", snap.cpu_freq_mhz / 1000.0) };
    p.digits(Metric::CpuFreq as i32, &f.seg_mid, Some("8.8"), &ghz, Some("GHz"), 434.0);

    // Footer toggles
    g.line(t.border, 1.0, 20.0, 492.0, W - 20.0, 492.0);
    let refresh = tray::refresh_label(st.refresh_ms);
    p.pills(
        508.0,
        &[
            (ID_UNIT, None, u, true),
            (ID_AUTOSTART, None, L::autostart(), st.autostart),
            (ID_SCREEN, None, L::screen(), st.screen_on),
            (ID_REFRESH, Some(GLYPH_REFRESH), &refresh, false),
        ],
    );
    p.quit_button(548.0);

    if s.keyboard && s.focus >= 0 {
        let focused = FOCUS_ORDER[s.focus as usize];
        if let Some((r, _)) = hits.iter().find(|(_, id)| *id == focused) {
            g.draw_round(t.accent, 1.5, r.inflate(2.0), 8.0);
        }
    }
    s.hits = hits;

    g.reset_transform();
    g.smooth(false);
    g.outline(t.border, Rect::new(0.0, 0.0, (cw - 1) as f32, (ch - 1) as f32));
}

fn temp_or_dash(_s: &Snapshot, c: f64, fahrenheit: bool) -> String {
    if c.is_nan() {
        "--".into()
    } else {
        temp(c, fahrenheit)
    }
}

struct Painter<'a> {
    g: &'a Gfx,
    t: &'static Theme,
    f: &'a Fonts,
    hover: i32,
    hits: &'a mut Vec<(Rect, i32)>,
    #[allow(dead_code)]
    fahrenheit: bool,
}

impl Painter<'_> {
    fn label(&mut self, text: &str, y: f32) {
        let (w, _) = self.g.measure(&self.f.label, text);
        self.g.text(&self.f.label, text, self.t.label, (W - w) / 2.0, y);
    }

    fn rule(&mut self, y: f32) {
        self.g.line(self.t.rule, 1.5, 46.0, y, W - 46.0, y);
    }

    fn bar(&mut self, celsius: f64, y: f32) {
        let lit = if celsius.is_nan() { 0 } else { (celsius.clamp(0.0, 100.0) / 10.0).round() as i32 };
        let on = if celsius >= 85.0 { self.t.hot } else { self.t.warm };
        let (size, gap) = (9.0, 4.0);
        let x = (W - (10.0 * size + 9.0 * gap)) / 2.0;
        for i in 0..10 {
            let c = if i < lit { on } else { self.t.bar_off };
            self.g.fill_rect(c, Rect::new(x + i as f32 * (size + gap), y, size, size));
        }
    }

    /// Seven-segment number with "ghost" unlit segments behind it, like the real panel.
    /// metric >= 0: the number is clickable and gets a gear button at the right edge (both open the sensor picker).
    fn digits(&mut self, metric: i32, font: &Font, ghost: Option<&str>, value: &str, unit: Option<&str>, y: f32) {
        let ghost = ghost.map(String::from).unwrap_or_else(|| "8".repeat(value.chars().count().max(2)));
        let (gl, vl) = (ghost.chars().count(), value.chars().count());
        // '!' is a blank of digit width in DSEG fonts: right-aligns the value over the ghost.
        let shown = if vl < gl { format!("{}{}", "!".repeat(gl - vl), value) } else { value.to_string() };
        let (gw, gh) = self.g.measure(font, &ghost);
        let uw = unit.map(|u| self.g.measure(&self.f.unit, u).0 + 6.0).unwrap_or(0.0);
        let x = (W - gw - uw) / 2.0;
        if metric >= 0 {
            let (id, gear_id) = (ID_METRIC + metric, ID_GEAR + metric);
            let hit = Rect::new(x - 12.0, y - 6.0, gw + uw + 24.0, gh + 12.0);
            self.hits.push((hit, id));
            if self.hover == id {
                self.g.fill_round(self.t.hover, hit, 8.0);
            }
            // Framed so it reads as a button; hovering the number also lights up its gear.
            let lit = self.hover == id;
            let f = self.f;
            self.button(gear_id, Rect::new(W - 48.0, y + gh / 2.0 - 14.0, 28.0, 28.0), GLYPH_GEAR, &f.gear, lit, true);
        }
        self.g.text(font, &ghost, self.t.ghost, x, y);
        self.g.text(font, &shown, self.t.text, x, y);
        if let Some(u) = unit {
            self.g.text(&self.f.unit, u, self.t.dim, x + gw + 6.0, y + gh - self.f.unit.height - 1.0);
        }
    }

    fn button(&mut self, id: i32, r: Rect, text: &str, font: &Font, lit: bool, framed: bool) {
        self.hits.push((r, id));
        let hot = self.hover == id;
        if hot {
            self.g.fill_round(self.t.hover, r, 7.0);
        }
        if framed {
            self.g.draw_round(if hot || lit { self.t.accent } else { self.t.border }, 1.0, r, 7.0);
        }
        let (tw, th) = self.g.measure(font, text);
        let color = if hot {
            self.t.text
        } else if lit {
            self.t.accent
        } else if framed {
            self.t.label
        } else {
            self.t.dim
        };
        self.g.text(font, text, color, r.x + (r.w - tw) / 2.0, r.y + (r.h - th) / 2.0);
    }

    /// Separate from the toggles on purpose: this one stops the program (and the case screen).
    fn quit_button(&mut self, y: f32) {
        let (h, gap) = (26.0, 6.0);
        let text = L::quit();
        let (tw, _) = self.g.measure(&self.f.pill, text);
        let (gw, _) = self.g.measure(&self.f.glyph, GLYPH_POWER);
        let w = gw + gap + tw + 24.0;
        let r = Rect::new((W - w) / 2.0, y, w, h);
        self.hits.push((r, ID_QUIT));
        let hot = self.hover == ID_QUIT;
        if hot {
            self.g.fill_round(self.t.hover, r, 7.0);
        }
        self.g.draw_round(if hot { self.t.bad } else { self.t.border }, 1.0, r, 7.0);
        let c = if hot { self.t.bad } else { self.t.dim };
        self.g.text(&self.f.glyph, GLYPH_POWER, c, r.x + 12.0, y + (h - self.f.glyph.height) / 2.0 + 1.0);
        self.g.text(&self.f.pill, text, c, r.x + 12.0 + gw + gap, y + (h - self.f.pill.height) / 2.0 + 1.0);
    }

    /// A row of toggles: (id, optional icon glyph, text, on).
    fn pills(&mut self, y: f32, pills: &[(i32, Option<&str>, &str, bool)]) {
        let (gap, h, icon_gap) = (6.0, 26.0, 4.0);
        let glyph_w = |s: &Self, g: Option<&str>| g.map(|g| s.g.measure(&s.f.glyph, g).0 + icon_gap).unwrap_or(0.0);
        let content: Vec<f32> = pills.iter().map(|p| glyph_w(self, p.1) + self.g.measure(&self.f.pill, p.2).0).collect();
        // Padding shrinks if a long translation would push the row past the edges.
        let free = W - 24.0 - content.iter().sum::<f32>() - gap * (pills.len() - 1) as f32;
        let pad = (free / (2 * pills.len()) as f32).clamp(4.0, 10.0);
        let widths: Vec<f32> = content.iter().map(|c| c + pad * 2.0).collect();
        let mut x = (W - widths.iter().sum::<f32>() - gap * (pills.len() - 1) as f32) / 2.0;
        for (i, &(id, glyph, text, on)) in pills.iter().enumerate() {
            let r = Rect::new(x, y, widths[i], h);
            self.hits.push((r, id));
            if self.hover == id {
                self.g.fill_round(self.t.hover, r, 7.0);
            }
            self.g.draw_round(if on { self.t.accent } else { self.t.border }, 1.0, r, 7.0);
            let color = if on { self.t.accent } else { self.t.dim };
            let mut tx = x + pad;
            if let Some(g) = glyph {
                self.g.text(&self.f.glyph, g, color, tx, y + (h - self.f.glyph.height) / 2.0 + 1.0);
                tx += glyph_w(self, Some(g));
            }
            self.g.text(&self.f.pill, text, color, tx, y + (h - self.f.pill.height) / 2.0 + 1.0);
            x += widths[i] + gap;
        }
    }
}

/// Starts GDI+ and registers the window class; call once on the UI thread.
pub fn init() {
    gdip::startup();
    register_class();
}
