//! `jonsbo-d34-rs.exe --probe file.txt`: lists the sensors this PC offers, the defaults that would be picked,
//! and what a once-per-second update costs. No screen I/O; useful when someone reports "wrong value" or "--".
//! The report is written as the run goes on, so a crash still leaves a file to send.

use crate::cpu::Cpu;
use crate::gpu::{self, Gpus};
use crate::pawnio;
use crate::sensors::{self, Sensor, METRICS};
use std::io::Write;
use std::time::Instant;

pub fn run(path: &str) -> i32 {
    let mut f = match std::fs::File::create(path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("--probe: cannot write \"{path}\": {e}");
            return 2;
        }
    };
    let _ = f.write_all(b"\xEF\xBB\xBF"); // UTF-8 BOM: Notepad and PowerShell 5 read the ° right
    let mut log = |s: String| {
        let _ = writeln!(f, "{s}");
    };
    log(format!("{} {}", crate::APP_NAME, env!("CARGO_PKG_VERSION")));
    log(mem("start"));

    let t = Instant::now();
    let mut cpu = Cpu::open();
    let gpus = Gpus::open();
    log(format!(
        "open: {} ms, PawnIO service: {}, cpu: {} | family {:#x} model {:#x} | error: {:?}",
        t.elapsed().as_millis(),
        pawnio::installed(),
        cpu.id.name,
        cpu.id.family,
        cpu.id.model,
        cpu.error
    ));
    for a in &gpus.adapters {
        log(format!("== GPU (D3DKMT) {}: {:.1} °C", a.name, gpu::read(a.handle)));
    }
    log(mem("after open"));

    // Two reads: load and per-core clocks are differences between samples.
    let mut all: Vec<Sensor> = Vec::new();
    cpu.update(&mut all);
    std::thread::sleep(std::time::Duration::from_secs(1));
    all.clear();
    cpu.update(&mut all);
    gpus.sensors(&mut all);
    for s in &all {
        log(format!("  {:<9} {:<26} {:>10.2}   {}", format!("{:?}", s.metric), s.title, s.value, s.key));
    }
    for m in METRICS {
        let d = sensors::resolve(&all, m, "");
        log(format!(
            "{:?}: {} options, default = {} = {:.1}",
            m,
            all.iter().filter(|s| s.metric == m).count(),
            d.map(|s| s.title.as_str()).unwrap_or("-"),
            d.map(|s| s.value).unwrap_or(f64::NAN)
        ));
    }

    let start = Instant::now();
    let cpu_start = thread_cpu_ms();
    for i in 0..10 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let t = Instant::now();
        all.clear();
        cpu.update(&mut all);
        gpus.sensors(&mut all);
        let v: Vec<f64> = METRICS.iter().map(|m| sensors::resolve(&all, *m, "").map(|s| s.value).unwrap_or(f64::NAN)).collect();
        log(format!(
            "tick {i}: wall {:.1} ms | cpuT={:.1} gpuT={:.1} cpuU={:.1} cpuF={:.0}",
            t.elapsed().as_secs_f64() * 1000.0,
            v[0],
            v[1],
            v[2],
            v[3]
        ));
    }
    let secs = start.elapsed().as_secs_f64();
    let cpu_ms = thread_cpu_ms() - cpu_start;
    // Thread CPU time advances in scheduler ticks (~15.6 ms), far coarser than one update.
    log(if cpu_ms <= 0.0 {
        format!("cpu: below the 15.6 ms thread-timer resolution over {secs:.0} s, so under {:.2} % of one core", 15.6 / secs / 10.0)
    } else {
        format!("cpu: {cpu_ms:.0} ms over {secs:.0} s = {:.2} % of one core", cpu_ms / secs / 10.0)
    });
    log(mem("end"));
    0
}

fn mem(step: &str) -> String {
    use windows_sys::Win32::System::ProcessStatus::*;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        GetProcessMemoryInfo(GetCurrentProcess(), (&mut c as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), c.cb);
        format!("mem {step}: private {:.1} MB, ws {:.1} MB", c.PrivateUsage as f64 / 1048576.0, c.WorkingSetSize as f64 / 1048576.0)
    }
}

fn thread_cpu_ms() -> f64 {
    use windows_sys::Win32::System::Threading::*;
    unsafe {
        let (mut a, mut b, mut k, mut u) = (std::mem::zeroed(), std::mem::zeroed(), std::mem::zeroed(), std::mem::zeroed());
        GetThreadTimes(GetCurrentThread(), &mut a, &mut b, &mut k, &mut u);
        let ticks = |t: windows_sys::Win32::Foundation::FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64;
        (ticks(k) + ticks(u)) / 10_000.0
    }
}
