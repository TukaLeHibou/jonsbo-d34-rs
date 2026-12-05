//! The Linux build: no window, a service (systemd) that reads the sensors and feeds the case screen,
//! set up through /etc/jonsbo-d34-rs.conf.

pub mod config;
pub mod hid;
pub mod hw;
pub mod sys;

use crate::protocol::{self, Reading};
use crate::sensors::{resolve, Metric, Sensor, METRICS};
use std::path::PathBuf;
use std::time::Duration;

/// The screen blanks after about a second without a packet: one every 250 ms, as on Windows.
const SCREEN_TICK_MS: u64 = 250;

const HELP: &str = "\
Jonsbo D34 Mon RS: drives the JONSBO D34 case screen.

Usage: jonsbo-d34-rs [run|probe|off|--version|--help] [--config FILE]

  run       feed the screen until stopped (what the systemd service does; the default)
  probe     list every sensor with its key and value, the defaults, and the screens found
  off       blank the screen (send the 'off' command once) and exit
  --config  settings file, default /etc/jonsbo-d34-rs.conf

Settings (in the config file, reloaded when it changes):
  CpuTemp=, GpuTemp=, CpuUsage=, CpuFreq=   a sensor key from 'probe', empty = automatic
  Fahrenheit=0|1   ScreenOn=0|1   RefreshMs=250..10000 (default 1000)
";

pub fn main() -> i32 {
    let mut args = std::env::args().skip(1);
    let mut command = String::from("run");
    let mut config_path = PathBuf::from(config::DEFAULT_PATH);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" | "-c" => match args.next() {
                Some(p) => config_path = p.into(),
                None => return usage_error("--config needs a file"),
            },
            "--help" | "-h" | "help" => {
                print!("{HELP}");
                return 0;
            }
            "--version" | "-V" | "version" => {
                println!("jonsbo-d34-rs {}", env!("CARGO_PKG_VERSION"));
                return 0;
            }
            "run" | "probe" | "off" => command = a,
            // Same spelling as the Windows build.
            "--probe" => command = "probe".into(),
            other => return usage_error(&format!("unknown argument '{other}'")),
        }
    }
    match command.as_str() {
        "probe" => probe(&config_path),
        "off" => off(),
        _ => run(&config_path),
    }
}

fn usage_error(msg: &str) -> i32 {
    eprintln!("jonsbo-d34-rs: {msg}\n\n{HELP}");
    2
}

/// The value each metric shows: the configured sensor if it exists, otherwise the default one.
fn pick(sensors: &[Sensor], keys: &[String; 4]) -> Reading {
    let get = |m: Metric| resolve(sensors, m, &keys[m as usize]).map(|s| s.value).unwrap_or(f64::NAN);
    Reading {
        cpu_temp: get(Metric::CpuTemp),
        gpu_temp: get(Metric::GpuTemp),
        cpu_usage: get(Metric::CpuUsage),
        cpu_freq_mhz: get(Metric::CpuFreq),
    }
}

fn run(config_path: &std::path::Path) -> i32 {
    sys::catch_stop_signals();
    let mut cfg = config::Watched::new(config_path);
    let mut hw = hw::Hardware::discover(1000);
    let mut screens = hid::Screens::default();
    eprintln!(
        "jonsbo-d34-rs {} started, settings {}{}",
        env!("CARGO_PKG_VERSION"),
        cfg.path().display(),
        if cfg.path().exists() { "" } else { " (missing: defaults)" }
    );

    let mut reading = Reading::NONE;
    let mut next_read = 0u64;
    let mut was_connected = false;
    let mut packet = [0u8; 64];
    while !sys::stop_requested() {
        let now = sys::epoch_ms();
        if cfg.refresh() {
            eprintln!("settings reloaded");
            next_read = 0;
        }
        let c = cfg.config.clone();
        if now >= next_read {
            reading = pick(&hw.read(), &c.sensors);
            // On the interval's boundaries (whole seconds for 1 s), like the Windows build.
            next_read = now - now % c.refresh_ms + c.refresh_ms;
        }
        if c.screen_on {
            protocol::build_packet(&mut packet, &reading, &sys::local_clock(), c.fahrenheit);
        } else {
            protocol::build_off_packet(&mut packet);
        }
        screens.send(&packet, now);
        let connected = screens.is_connected();
        if connected != was_connected {
            if connected {
                let paths: Vec<String> = screens.paths().iter().map(|p| p.display().to_string()).collect();
                eprintln!("case screen connected: {}", paths.join(", "));
            } else {
                eprintln!("case screen disconnected, waiting for it");
            }
            was_connected = connected;
        }
        // Wake just after the next 250 ms boundary so the clock's seconds change on time.
        let now = sys::epoch_ms();
        let wait = SCREEN_TICK_MS - now % SCREEN_TICK_MS + 5;
        std::thread::sleep(Duration::from_millis(wait));
    }

    // Stopped (systemctl stop, shutdown): leave the screen in its idle state rather than frozen.
    protocol::build_off_packet(&mut packet);
    screens.send(&packet, u64::MAX);
    eprintln!("stopped");
    0
}

fn off() -> i32 {
    let mut packet = [0u8; 64];
    protocol::build_off_packet(&mut packet);
    let mut screens = hid::Screens::default();
    if screens.send(&packet, 0) {
        0
    } else {
        eprintln!("no case screen could be opened");
        1
    }
}

fn probe(config_path: &std::path::Path) -> i32 {
    let cfg = config::Watched::new(config_path);
    let started = std::time::Instant::now();
    let mut hw = hw::Hardware::discover(1000);
    let discover_ms = started.elapsed().as_secs_f64() * 1000.0;
    // Usage needs two samples a moment apart.
    std::thread::sleep(Duration::from_millis(500));
    let started = std::time::Instant::now();
    let mut sensors = hw.read();
    let read_ms = started.elapsed().as_secs_f64() * 1000.0;
    if hw.has_nvidia() {
        // The background nvidia-smi needs a moment for its first line; the one-shot query fills in meanwhile.
        for (index, name, temp) in hw::nvidia_once() {
            let key = format!("gpu:{name}#{index}");
            if let Some(s) = sensors.iter_mut().find(|s| s.key == key) {
                s.value = temp;
            } else {
                sensors.insert(
                    sensors.iter().position(|s| s.metric == Metric::GpuTemp).unwrap_or(sensors.len()),
                    Sensor { metric: Metric::GpuTemp, key, title: name.clone(), device: name, value: temp },
                );
            }
        }
    }

    println!("jonsbo-d34-rs {} probe", env!("CARGO_PKG_VERSION"));
    println!("settings: {}{}", cfg.path().display(), if cfg.path().exists() { "" } else { " (missing: defaults)" });
    println!();
    let names = ["CpuTemp (CPU temp.)", "GpuTemp (GPU temp.)", "CpuUsage (CPU usage)", "CpuFreq (CPU clock, MHz)"];
    for m in METRICS {
        println!("{}", names[m as usize]);
        let chosen = resolve(&sensors, m, &cfg.config.sensors[m as usize]).map(|s| s.key.clone());
        let mut any = false;
        for s in sensors.iter().filter(|s| s.metric == m) {
            any = true;
            let mark = if Some(&s.key) == chosen.as_ref() { "*" } else { " " };
            println!("  {mark} {:<30} {:>8.1}   {}", s.key, s.value, s.title);
        }
        if !any {
            println!("    (none found)");
        }
        println!();
    }
    println!("* = what the screen shows with the current settings");
    println!();
    let found = hid::find();
    if found.is_empty() {
        println!("case screen: not found (USB 5131:2007)");
    } else {
        for p in &found {
            let writable = std::fs::OpenOptions::new().write(true).open(p).is_ok();
            println!("case screen: {} ({})", p.display(), if writable { "writable" } else { "no write access: run as root" });
        }
    }
    println!("nvidia-smi: {}", if hw.has_nvidia() { "in use" } else { "not found or no NVIDIA GPU" });
    println!("timing: discovery {discover_ms:.1} ms, one read {read_ms:.2} ms");
    0
}
