//! Two background threads, nothing else runs while the window is closed:
//! - Sensors (normal priority): just after each second boundary, reads every CPU and GPU sensor.
//! - Screen (highest priority, does almost nothing): every 250 ms sends the latest values to the case screen.
//!   The screen blanks after ~1 s without a packet, so sending must never wait on a slow sensor read
//!   or be starved by a 100% CPU load.

use crate::cpu::Cpu;
use crate::display::{self, CaseDisplay};
use crate::gpu::{self, Gpus};
use crate::sensors::{self, Metric, Sensor, METRICS};
use crate::settings::Settings;
use crate::{log_error, pawnio, win};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const RESEND_MS: u64 = 250;
const FIRST_READING_TIMEOUT_MS: u64 = 5000;
const MAX_CPU_REOPENS: u32 = 5;
pub const WM_APP_UPDATED: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub cpu_temp: f64,
    pub gpu_temp: f64,
    pub cpu_usage: f64,
    pub cpu_freq_mhz: f64,
    pub hour: u16,
    pub minute: u16,
    pub screen_connected: bool,
    pub error: Option<String>,
}

impl Snapshot {
    pub fn starting() -> Snapshot {
        let t = win::local_time();
        Snapshot {
            cpu_temp: f64::NAN,
            gpu_temp: f64::NAN,
            cpu_usage: f64::NAN,
            cpu_freq_mhz: f64::NAN,
            hour: t.wHour,
            minute: t.wMinute,
            screen_connected: false,
            error: None,
        }
    }
}

/// A wake-up flag a thread can sleep on with a timeout.
#[derive(Default)]
struct Wake {
    set: Mutex<bool>,
    cv: Condvar,
}

impl Wake {
    fn set(&self) {
        *self.set.lock().unwrap() = true;
        self.cv.notify_all();
    }

    /// Sleeps until set or timeout; clears the flag.
    fn wait(&self, ms: u64) {
        let guard = self.set.lock().unwrap();
        let (mut guard, _) = self.cv.wait_timeout_while(guard, Duration::from_millis(ms), |set| !*set).unwrap();
        *guard = false;
    }

    /// Like wait, but leaves the flag set (a one-time event).
    fn wait_once(&self, ms: u64) {
        let guard = self.set.lock().unwrap();
        let _ = self.cv.wait_timeout_while(guard, Duration::from_millis(ms), |set| !*set).unwrap();
    }
}

pub struct Shared {
    pub settings: Arc<Settings>,
    current: Mutex<Snapshot>,
    sensors: Mutex<Option<Vec<Sensor>>>,
    selected: Mutex<[Option<String>; 4]>,
    stop: AtomicBool,
    rescan: AtomicBool,
    screen_connected: AtomicBool,
    sensor_wake: Wake,
    screen_wake: Wake,
    first_reading: Wake,
    /// Window to notify after each tick (0 = none).
    pub notify_hwnd: AtomicIsize,
}

pub struct Monitor {
    pub shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Monitor {
    pub fn start(settings: Arc<Settings>) -> Monitor {
        let shared = Arc::new(Shared {
            settings,
            current: Mutex::new(Snapshot::starting()),
            sensors: Mutex::new(None),
            selected: Mutex::new(Default::default()),
            stop: AtomicBool::new(false),
            rescan: AtomicBool::new(false),
            screen_connected: AtomicBool::new(false),
            sensor_wake: Wake::default(),
            screen_wake: Wake::default(),
            first_reading: Wake::default(),
            notify_hwnd: AtomicIsize::new(0),
        });
        let a = shared.clone();
        let b = shared.clone();
        let threads = vec![
            std::thread::Builder::new().name("Sensors".into()).spawn(move || sensor_loop(&a)).unwrap(),
            std::thread::Builder::new().name("Screen".into()).spawn(move || screen_loop(&b)).unwrap(),
        ];
        Monitor { shared, threads }
    }

    pub fn stop(&mut self) {
        let s = &self.shared;
        if s.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        s.sensor_wake.set();
        s.screen_wake.set();
        s.first_reading.set();
        // The screen thread sends the "off" packet on its way out.
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Shared {
    pub fn current(&self) -> Snapshot {
        self.current.lock().unwrap().clone()
    }

    /// Latest reading of every sensor (None until the first tick).
    pub fn sensors(&self) -> Option<Vec<Sensor>> {
        self.sensors.lock().unwrap().clone()
    }

    pub fn selected_key(&self, m: Metric) -> Option<String> {
        self.selected.lock().unwrap()[m as usize].clone()
    }

    /// Apply changed settings right away instead of on the next second.
    pub fn poke(&self) {
        self.sensor_wake.set();
        self.screen_wake.set();
    }

    /// Looks for GPUs and the CPU driver again (e.g. after a driver update, or PawnIO was just installed).
    pub fn request_rescan(&self) {
        self.rescan.store(true, Ordering::SeqCst);
        self.sensor_wake.set();
    }
}

// ---- Screen thread --------------------------------------------------------------------------

fn screen_loop(s: &Shared) {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let mut display = CaseDisplay::default();
    let mut packet = [0u8; 64];
    let mut last_error = String::new();
    // Don't flash zeros while the sensors are still starting.
    s.first_reading.wait_once(FIRST_READING_TIMEOUT_MS);
    let mut off_sent = false;
    while !s.stop.load(Ordering::SeqCst) {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let st = s.settings.get();
            if st.screen_on {
                display::build_packet(&mut packet, &s.current(), &win::local_time(), st.fahrenheit);
                display.send(&packet);
                off_sent = false;
            } else if !off_sent {
                display::build_off_packet(&mut packet);
                off_sent = display.send(&packet);
            }
            s.screen_connected.store(display.is_connected(), Ordering::SeqCst);
        }));
        if let Err(e) = r {
            log_once(&panic_text(&e), &mut last_error); // a dead thread would leave the screen blank until restart
        }
        let ms = win::local_time().wMilliseconds as u64;
        s.screen_wake.wait(RESEND_MS - ms % RESEND_MS + 5);
    }
    if !off_sent {
        display::build_off_packet(&mut packet);
        display.send(&packet);
    }
}

fn panic_text(e: &Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into())
}

/// Logs an error from a background loop, but not the same one again every tick.
fn log_once(text: &str, last: &mut String) {
    if text != last {
        *last = text.to_string();
        log_error(text);
    }
}

// ---- Sensor thread --------------------------------------------------------------------------

/// Paces attempts to recover a missing value: the first after a grace period, then at a fixed interval.
struct Retry {
    first_ms: u64,
    every_ms: u64,
    at: u64,
}

impl Retry {
    fn new(first_ms: u64, every_ms: u64) -> Retry {
        Retry { first_ms, every_ms, at: 0 }
    }

    /// Called once per tick; true when another attempt is due. Resets as soon as nothing is missing.
    fn due(&mut self, missing: bool) -> bool {
        let now = win::tick_ms();
        if !missing {
            self.at = 0;
        } else if self.at == 0 {
            self.at = now + self.first_ms;
        } else if now >= self.at {
            self.at = now + self.every_ms;
            return true;
        }
        false
    }
}

struct SensorState {
    cpu: Cpu,
    gpus: Gpus,
    gpu_retry: Retry,
    cpu_retry: Retry,
    // After the quick attempts run out, one rare try forever: PawnIO can be installed, started or let through
    // by security software long after we started, and the screen must recover without a restart.
    cpu_slow_retry: Retry,
    cpu_reopens: u32,
}

fn sensor_loop(s: &Shared) {
    let mut st = SensorState {
        cpu: Cpu::open(),
        gpus: Gpus::open(),
        gpu_retry: Retry::new(10_000, 60_000),
        cpu_retry: Retry::new(30_000, 60_000),
        cpu_slow_retry: Retry::new(600_000, 600_000),
        cpu_reopens: 0,
    };
    let mut last_error = String::new();
    while !s.stop.load(Ordering::SeqCst) {
        // A failed tick keeps the last values; the screen thread goes on sending them with the current time.
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tick(s, &mut st)));
        if let Err(e) = r {
            log_once(&panic_text(&e), &mut last_error);
        }
        s.first_reading.set();
        static TRIMMED: AtomicBool = AtomicBool::new(false);
        if !TRIMMED.swap(true, Ordering::SeqCst) {
            win::trim_working_set(); // pages touched only during start-up are handed back once
        }
        // Read just after each second boundary, in step with the clock on the screen.
        let ms = win::local_time().wMilliseconds as u64;
        s.sensor_wake.wait(1000 - ms + 20);
    }
}

fn tick(s: &Shared, st: &mut SensorState) {
    if s.rescan.swap(false, Ordering::SeqCst) {
        st.gpus = Gpus::open();
        st.cpu = Cpu::open();
    }

    let mut all = Vec::new();
    st.cpu.update(&mut all);
    let gpu_names: Vec<String> = st.gpus.adapters.iter().map(|a| a.name.clone()).collect();
    for (i, a) in st.gpus.adapters.iter().enumerate() {
        let n = gpu_names[..i].iter().filter(|x| **x == a.name).count();
        all.push(Sensor {
            metric: Metric::GpuTemp,
            key: format!("gpu:{}#{}", a.name, n),
            title: a.name.clone(),
            device: String::new(),
            value: gpu::read(a.handle),
        });
    }

    let saved = s.settings.get().sensors;
    let mut values = [f64::NAN; 4];
    let mut selected: [Option<String>; 4] = Default::default();
    for m in METRICS {
        if let Some(sensor) = sensors::resolve(&all, m, &saved[m as usize]) {
            values[m as usize] = sensor.value;
            selected[m as usize] = Some(sensor.key.clone());
        }
    }
    let has_cpu_temp = all.iter().any(|x| x.metric == Metric::CpuTemp);
    let t = win::local_time();
    let snapshot = Snapshot {
        cpu_temp: values[0],
        gpu_temp: values[1],
        cpu_usage: values[2],
        cpu_freq_mhz: values[3],
        hour: t.wHour,
        minute: t.wMinute,
        screen_connected: s.screen_connected.load(Ordering::SeqCst),
        error: if has_cpu_temp { None } else { st.cpu.error.map(String::from).or(Some("nocputemp".into())) },
    };
    *s.current.lock().unwrap() = snapshot;
    *s.selected.lock().unwrap() = selected;
    *s.sensors.lock().unwrap() = Some(all);

    let hwnd = s.notify_hwnd.load(Ordering::SeqCst);
    if hwnd != 0 {
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(hwnd as _, WM_APP_UPDATED, 0, 0) };
    }

    // Gets a missing value back without the user pressing "Refresh sensor list" or restarting.
    // After a driver update or a driver reset the adapter handles answer nothing: enumerate the GPUs again.
    if st.gpu_retry.due(values[1].is_nan()) {
        st.gpus = Gpus::open();
    }
    if has_cpu_temp || st.cpu.error == Some("cpu") {
        st.cpu_reopens = 0;
        st.cpu_retry.due(false);
        st.cpu_slow_retry.due(false);
    } else if pawnio::installed() {
        // Five quick attempts a minute apart, then one every ten minutes for as long as we run.
        let due = if st.cpu_reopens < MAX_CPU_REOPENS { st.cpu_retry.due(true) } else { st.cpu_slow_retry.due(true) };
        if due {
            st.cpu_reopens += 1;
            st.cpu = Cpu::open();
        }
    }
}
