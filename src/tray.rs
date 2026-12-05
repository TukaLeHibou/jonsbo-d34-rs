//! Tray icon + menu, and the UI thread's message loop. The window is created on demand and freed when closed.

use crate::monitor::{Monitor, Shared};
use crate::settings::{autostart, Settings, REFRESH_CHOICES};
use crate::{strings as L, theme, win, window, APP_NAME};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_TRAY: u32 = WM_APP + 10;
pub const WM_APP_SHOW: u32 = WM_APP + 11;
pub const WM_APP_EXIT: u32 = WM_APP + 12;
const NIN_SELECT: u32 = WM_USER;
const NIN_KEYSELECT: u32 = WM_USER + 1;

const CLASS: &str = "JonsboD34MonRS.Tray";
const ICON_ID: u32 = 1;
const CMD_OPEN: usize = 1;
const CMD_SCREEN: usize = 2;
const CMD_UNIT: usize = 3;
const CMD_EXIT: usize = 4;
const CMD_REFRESH: usize = 100;

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
static MONITOR: Mutex<Option<Monitor>> = Mutex::new(None);
static HWND_TRAY: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

pub fn shared() -> &'static Arc<Shared> {
    SHARED.get().expect("monitor started")
}

pub fn hwnd() -> HWND {
    HWND_TRAY.load(std::sync::atomic::Ordering::SeqCst) as HWND
}

/// The app icon from the exe's resources, small (tray, title) or large (taskbar, Alt+Tab).
pub fn app_icon(small: bool) -> HICON {
    unsafe {
        let (cx, cy) = if small {
            (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON))
        } else {
            (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON))
        };
        LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) as HICON
    }
}

/// Runs the app until "Exit". `show_requested` is raised by a second launch of the exe.
pub fn run(settings: Arc<Settings>, show_requested: win::Handle) {
    let st = settings.get();
    L::set_lang(st.lang);
    theme::apply_menu_theme(st.dark);
    let monitor = Monitor::start(settings.clone());
    let _ = SHARED.set(monitor.shared.clone());
    *MONITOR.lock().unwrap() = Some(monitor);

    window::init();
    unsafe {
        let class = win::wide(CLASS);
        let hinst = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);
        let name = win::wide("TaskbarCreated");
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(name.as_ptr()));
        // A hidden top-level window (not message-only): it gets TaskbarCreated and the session-end messages.
        let title = win::wide(APP_NAME);
        let h =
            CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, null_mut(), null_mut(), hinst, std::ptr::null());
        HWND_TRAY.store(h as isize, std::sync::atomic::Ordering::SeqCst);
        add_icon(h);
    }

    // A second launch asks this one to show its window.
    let event = show_requested.raw() as usize;
    std::thread::spawn(move || {
        let _keep = show_requested;
        loop {
            if unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(event as HANDLE, u32::MAX) } != 0 {
                return;
            }
            unsafe { PostMessageW(hwnd(), WM_APP_SHOW, 0, 0) };
        }
    });

    if st.first_run {
        settings.save();
        window::show();
    } else if st.autostart {
        // The scheduler is the source of truth, not our own record: the exe may have moved (portable copy,
        // installed elsewhere) and the task itself may be gone (uninstall, Task Scheduler cleanup, a system
        // tool). Both are checked in the background: schtasks is a process launch per logon.
        let settings = settings.clone();
        std::thread::spawn(move || {
            let exe = win::exe_path();
            if settings.get().autostart_exe.eq_ignore_ascii_case(&exe) && autostart::exists() {
                return;
            }
            if autostart::set(true).is_ok() {
                settings.update(|d| d.autostart_exe = exe);
            }
        });
    }

    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn icon_data(h: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = h;
    nid.uID = ICON_ID;
    nid
}

fn set_tip(nid: &mut NOTIFYICONDATAW, text: &str) {
    let w: Vec<u16> = text.encode_utf16().take(nid.szTip.len() - 1).collect();
    nid.szTip[..w.len()].copy_from_slice(&w);
    nid.szTip[w.len()] = 0;
}

fn add_icon(h: HWND) {
    unsafe {
        let mut nid = icon_data(h);
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = app_icon(true);
        set_tip(&mut nid, APP_NAME);
        Shell_NotifyIconW(NIM_ADD, &nid);
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &nid);
    }
}

/// Tooltip is refreshed only when the pointer is over the icon — no periodic UI work.
fn update_tooltip(h: HWND) {
    let s = shared().current();
    let f = shared().settings.get().fahrenheit;
    let unit = if f { "°F" } else { "°C" };
    let t = |c: f64| if c.is_nan() { "--".to_string() } else { format!("{}", (if f { c * 1.8 + 32.0 } else { c }).round() as i64) };
    let mut text = format!("CPU {}{unit} · GPU {}{unit}", t(s.cpu_temp), t(s.gpu_temp));
    if !s.screen_connected {
        text += "\n";
        text += L::screen_not_found();
    }
    let mut nid = icon_data(h);
    nid.uFlags = NIF_TIP | NIF_SHOWTIP;
    set_tip(&mut nid, &text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

fn tray_menu(h: HWND, x: i32, y: i32) {
    let st = shared().settings.get();
    unsafe {
        let menu = CreatePopupMenu();
        let add = |flags: u32, id: usize, text: &str| {
            let w = win::wide(text);
            AppendMenuW(menu, flags, id, w.as_ptr());
        };
        let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
        add(MF_STRING, CMD_OPEN, L::open());
        add(MF_STRING | check(st.screen_on), CMD_SCREEN, L::show_on_screen());
        add(MF_STRING | check(st.fahrenheit), CMD_UNIT, L::fahrenheit());

        let title = win::wide(&format!("{}: {}", L::refresh_rate(), refresh_label(st.refresh_ms)));
        AppendMenuW(menu, MF_POPUP, refresh_menu(st.refresh_ms) as usize, title.as_ptr());

        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, CMD_EXIT, L::exit());
        SetMenuDefaultItem(menu, CMD_OPEN as u32, 0);
        // Required for the menu to close when clicking elsewhere.
        SetForegroundWindow(h);
        let cmd = TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, x, y, h, std::ptr::null()) as usize;
        PostMessageW(h, WM_NULL, 0, 0);
        DestroyMenu(menu); // also destroys the submenu
        let shared = shared();
        match cmd {
            CMD_OPEN => window::show(),
            CMD_SCREEN => {
                shared.settings.update(|d| d.screen_on = !d.screen_on);
                shared.poke();
                window::invalidate();
            }
            CMD_UNIT => {
                shared.settings.update(|d| d.fahrenheit = !d.fahrenheit);
                shared.poke();
                window::invalidate();
            }
            CMD_EXIT => exit(h),
            c => {
                if apply_refresh(c) {
                    window::invalidate();
                }
            }
        }
    }
}

/// The refresh rate choices as a popup menu, the current one marked with a radio dot.
/// Used as the tray submenu and by the window's refresh button.
pub fn refresh_menu(current_ms: u32) -> HMENU {
    unsafe {
        let m = CreatePopupMenu();
        for (i, &ms) in REFRESH_CHOICES.iter().enumerate() {
            let w = win::wide(&refresh_label(ms));
            AppendMenuW(m, MF_STRING, CMD_REFRESH + i, w.as_ptr());
        }
        if let Some(i) = REFRESH_CHOICES.iter().position(|&ms| ms == current_ms) {
            let (first, last) = (CMD_REFRESH as u32, (CMD_REFRESH + REFRESH_CHOICES.len() - 1) as u32);
            CheckMenuRadioItem(m, first, last, first + i as u32, MF_BYCOMMAND);
        }
        m
    }
}

/// Applies a command picked from refresh_menu; false if it wasn't one of its items.
pub fn apply_refresh(cmd: usize) -> bool {
    if !(CMD_REFRESH..CMD_REFRESH + REFRESH_CHOICES.len()).contains(&cmd) {
        return false;
    }
    let ms = REFRESH_CHOICES[cmd - CMD_REFRESH];
    shared().settings.update(|d| d.refresh_ms = ms);
    shared().poke();
    true
}

/// "250 ms", "0,5 s" style labels.
pub fn refresh_label(ms: u32) -> String {
    match ms {
        ms if ms < 500 => format!("{ms} ms"),
        ms if ms % 1000 == 0 => format!("{} s", ms / 1000),
        ms => format!("{} s", ms as f64 / 1000.0).replace('.', L::decimal_separator()),
    }
}

/// Stops everything: the screen gets its "off" packet, the icon goes away, the loop ends.
fn exit(h: HWND) {
    window::close();
    if let Some(mut m) = MONITOR.lock().unwrap().take() {
        m.stop();
    }
    let nid = icon_data(h);
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
        PostQuitMessage(0);
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_APP_TRAY => {
            // NOTIFYICON_VERSION_4: the event is in LOWORD(lParam), the anchor point in wParam.
            let x = (wp & 0xFFFF) as i16 as i32;
            let y = ((wp >> 16) & 0xFFFF) as i16 as i32;
            match (lp & 0xFFFF) as u32 {
                NIN_SELECT | NIN_KEYSELECT => window::show(),
                WM_CONTEXTMENU => tray_menu(h, x, y),
                WM_MOUSEMOVE => update_tooltip(h),
                _ => {}
            }
            0
        }
        WM_APP_SHOW => {
            window::show();
            0
        }
        WM_APP_EXIT => {
            exit(h);
            0
        }
        WM_QUERYENDSESSION => 1,
        // Logoff/shutdown, and also Restart Manager closing us (e.g. an installer updating the exe): exit cleanly.
        WM_ENDSESSION => {
            if wp != 0 {
                exit(h);
            }
            0
        }
        _ if Some(&msg) == TASKBAR_CREATED.get() => {
            // Explorer restarted: the icon has to be added again.
            add_icon(h);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
