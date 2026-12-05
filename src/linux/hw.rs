//! Sensors on Linux, all from files the kernel already exposes (no driver, no library):
//! - CPU temperature: hwmon k10temp / zenpower (AMD) or coretemp (Intel)
//! - GPU temperature: hwmon amdgpu / radeon / nouveau / xe / i915, and NVIDIA's own nvidia-smi
//! - CPU usage: /proc/stat; CPU clock: cpufreq's scaling_cur_freq.
//!
//! Keys and titles follow the Windows build where the sensor is the same, so settings read alike.

use crate::sensors::{Metric, Sensor};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

struct Temp {
    metric: Metric,
    key: String,
    title: String,
    device: String,
    /// tempN_input, in millidegrees Celsius.
    path: PathBuf,
}

#[derive(Default, Clone, Copy)]
struct CpuTimes {
    busy: u64,
    total: u64,
}

pub struct Hardware {
    temps: Vec<Temp>,
    /// "CCD1".. sensors to derive max / average from (AMD with several CCDs).
    ccd_keys: Vec<String>,
    /// Per-core temperatures (Intel) to derive the hottest from.
    core_keys: Vec<String>,
    cpu_name: String,
    clocks: Vec<(usize, PathBuf)>,
    stat: Vec<CpuTimes>,
    nvidia: Option<Nvidia>,
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn cpu_model() -> String {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    info.lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_else(|| "CPU".into())
}

/// The tempN_input files of one hwmon directory with their label (tempN_label, or "tempN").
fn temp_inputs(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(n) = name.strip_prefix("temp").and_then(|r| r.strip_suffix("_input")) else { continue };
        let label = read(&dir.join(format!("temp{n}_label"))).unwrap_or_else(|| format!("temp{n}"));
        out.push((label, e.path()));
    }
    // temp1, temp2.. temp10 in numeric order.
    out.sort_by_key(|(_, p)| p.file_name().and_then(|f| f.to_str()).and_then(|f| f[4..f.len() - 6].parse::<u32>().ok()).unwrap_or(0));
    out
}

/// PCI address of an hwmon's device ("0000:03:00.0"), for stable GPU keys.
fn pci_address(dir: &Path) -> String {
    std::fs::canonicalize(dir.join("device")).ok().and_then(|p| p.file_name().map(|f| f.to_string_lossy().to_string())).unwrap_or_default()
}

impl Hardware {
    pub fn discover(nvidia_interval_ms: u64) -> Hardware {
        let cpu_name = cpu_model();
        let mut cpu_temps = Vec::new();
        let mut gpus: Vec<(u64, Vec<Temp>)> = Vec::new();
        let (mut ccd_keys, mut core_keys) = (Vec::new(), Vec::new());

        let mut hwmons: Vec<PathBuf> =
            std::fs::read_dir("/sys/class/hwmon").map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        hwmons.sort();
        for dir in hwmons {
            let name = read(&dir.join("name")).unwrap_or_default();
            match name.as_str() {
                "k10temp" | "zenpower" => {
                    for (label, path) in temp_inputs(&dir) {
                        let (key, title) = match label.as_str() {
                            "Tctl" => ("cpu:tctl-tdie".to_string(), "Core (Tctl/Tdie)".to_string()),
                            "Tdie" => ("cpu:tdie".into(), "Core (Tdie)".into()),
                            l if l.starts_with("Tccd") => {
                                let n = &l[4..];
                                let key = format!("cpu:ccd{n}");
                                ccd_keys.push(key.clone());
                                (key, format!("CCD{n} (Tdie)"))
                            }
                            _ => continue,
                        };
                        cpu_temps.push(Temp { metric: Metric::CpuTemp, key, title, device: cpu_name.clone(), path });
                    }
                }
                "coretemp" => {
                    for (label, path) in temp_inputs(&dir) {
                        let (key, title) = if let Some(p) = label.strip_prefix("Package id ") {
                            let suffix = if p == "0" { String::new() } else { format!(" #{p}") };
                            (format!("cpu:package{}", if p == "0" { "" } else { p }), format!("CPU Package{suffix}"))
                        } else if let Some(c) = label.strip_prefix("Core ") {
                            let n = c.parse::<u32>().map(|n| n + 1).unwrap_or(0);
                            let key = format!("cpu:core{n}:temp");
                            if core_keys.contains(&key) {
                                continue; // second socket: same core numbers, keep the package sensors only
                            }
                            core_keys.push(key.clone());
                            (key, format!("CPU Core #{n}"))
                        } else {
                            continue;
                        };
                        cpu_temps.push(Temp { metric: Metric::CpuTemp, key, title, device: cpu_name.clone(), path });
                    }
                }
                "amdgpu" | "radeon" | "nouveau" | "xe" | "i915" => {
                    let pci = pci_address(&dir);
                    let vram = read(&dir.join("device/mem_info_vram_total")).and_then(|v| v.parse().ok()).unwrap_or(0);
                    let device = format!("{name} {pci}");
                    let temps: Vec<Temp> = temp_inputs(&dir)
                        .into_iter()
                        .map(|(label, path)| Temp {
                            metric: Metric::GpuTemp,
                            key: format!("gpu:{name}:{pci}:{label}"),
                            title: format!("{device} {label}"),
                            device: device.clone(),
                            path,
                        })
                        .collect();
                    if !temps.is_empty() {
                        gpus.push((vram, temps));
                    }
                }
                _ => {}
            }
        }
        // The card with the most dedicated memory first: an APU's iGPU also reports a temperature.
        gpus.sort_by(|a, b| b.0.cmp(&a.0));
        let mut temps = cpu_temps;
        temps.extend(gpus.into_iter().flat_map(|(_, t)| t));

        let mut clocks: Vec<(usize, PathBuf)> = std::fs::read_dir("/sys/devices/system/cpu")
            .map(|d| {
                d.flatten()
                    .filter_map(|e| {
                        let n = e.file_name().to_string_lossy().strip_prefix("cpu")?.parse::<usize>().ok()?;
                        let f = e.path().join("cpufreq/scaling_cur_freq");
                        f.exists().then_some((n, f))
                    })
                    .collect()
            })
            .unwrap_or_default();
        clocks.sort();

        let mut hw = Hardware { temps, ccd_keys, core_keys, cpu_name, clocks, stat: Vec::new(), nvidia: Nvidia::start(nvidia_interval_ms) };
        hw.stat = read_stat();
        hw
    }

    /// Every sensor with its current value.
    pub fn read(&mut self) -> Vec<Sensor> {
        let mut out = Vec::new();
        let device = self.cpu_name.clone();
        let push = |out: &mut Vec<Sensor>, metric, key: &str, title: &str, device: &str, value: f64| {
            out.push(Sensor { metric, key: key.into(), title: title.into(), device: device.into(), value })
        };

        // Temperatures. NVIDIA cards come first among GPUs (discrete by nature).
        let mut gpu_out = Vec::new();
        if let Some(nv) = &self.nvidia {
            for g in nv.latest() {
                push(&mut gpu_out, Metric::GpuTemp, &format!("gpu:{}#{}", g.name, g.index), &g.name, &g.name, g.temp);
            }
        }
        let mut cpu_out = Vec::new();
        for t in &self.temps {
            let value = read(&t.path).and_then(|v| v.parse::<f64>().ok()).map(|m| m / 1000.0).unwrap_or(f64::NAN);
            let target = if t.metric == Metric::GpuTemp { &mut gpu_out } else { &mut cpu_out };
            push(target, t.metric, &t.key, &t.title, &t.device, value);
        }
        let derived = |keys: &[String], cpu_out: &[Sensor]| -> Vec<f64> {
            cpu_out.iter().filter(|s| keys.contains(&s.key) && !s.value.is_nan()).map(|s| s.value).collect()
        };
        let ccds = derived(&self.ccd_keys, &cpu_out);
        if ccds.len() > 1 {
            let max = ccds.iter().copied().fold(f64::MIN, f64::max);
            let avg = ccds.iter().sum::<f64>() / ccds.len() as f64;
            push(&mut cpu_out, Metric::CpuTemp, "cpu:ccds-max", "CCDs Max (Tdie)", &device, max);
            push(&mut cpu_out, Metric::CpuTemp, "cpu:ccds-avg", "CCDs Average (Tdie)", &device, avg);
        }
        let cores = derived(&self.core_keys, &cpu_out);
        if !cores.is_empty() {
            push(&mut cpu_out, Metric::CpuTemp, "cpu:cores-max-temp", "Core Max", &device, cores.iter().copied().fold(f64::MIN, f64::max));
        }
        out.extend(cpu_out);
        out.extend(gpu_out);

        // Usage since the previous read.
        let now = read_stat();
        if now.len() == self.stat.len() && !now.is_empty() {
            let usage = |a: CpuTimes, b: CpuTimes| {
                let total = b.total.saturating_sub(a.total);
                if total == 0 {
                    f64::NAN
                } else {
                    100.0 * b.busy.saturating_sub(a.busy) as f64 / total as f64
                }
            };
            push(&mut out, Metric::CpuUsage, "cpu:load:total", "CPU Total", &device, usage(self.stat[0], now[0]));
            let core_max = (1..now.len()).map(|i| usage(self.stat[i], now[i])).filter(|v| !v.is_nan()).fold(f64::NAN, f64::max);
            push(&mut out, Metric::CpuUsage, "cpu:load:core-max", "CPU Core Max", &device, core_max);
        }
        self.stat = now;

        // Clocks, in MHz: the fastest core first (the default), then the average, then each CPU.
        let clocks: Vec<(usize, f64)> =
            self.clocks.iter().filter_map(|(n, p)| read(p).and_then(|v| v.parse::<f64>().ok()).map(|khz| (*n, khz / 1000.0))).collect();
        if !clocks.is_empty() {
            let max = clocks.iter().map(|c| c.1).fold(f64::MIN, f64::max);
            let avg = clocks.iter().map(|c| c.1).sum::<f64>() / clocks.len() as f64;
            push(&mut out, Metric::CpuFreq, "cpu:cores:max", "Highest core clock", &device, max);
            push(&mut out, Metric::CpuFreq, "cpu:clock:average", "Average clock", &device, avg);
            for (n, mhz) in clocks {
                push(&mut out, Metric::CpuFreq, &format!("cpu:cpu{n}:clock"), &format!("CPU {n}"), &device, mhz);
            }
        }
        out
    }

    pub fn has_nvidia(&self) -> bool {
        self.nvidia.is_some()
    }
}

/// /proc/stat: the "cpu" line then one per CPU. Busy = everything but idle and iowait.
fn read_stat() -> Vec<CpuTimes> {
    let text = std::fs::read_to_string("/proc/stat").unwrap_or_default();
    text.lines()
        .filter(|l| l.starts_with("cpu"))
        .map(|l| {
            let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
            // user nice system idle iowait irq softirq steal (guest time is already in user).
            let total: u64 = v.iter().take(8).sum();
            let idle = v.get(3).copied().unwrap_or(0) + v.get(4).copied().unwrap_or(0);
            CpuTimes { busy: total.saturating_sub(idle), total }
        })
        .collect()
}

// ---- NVIDIA ----------------------------------------------------------------------------------

#[derive(Clone)]
struct NvGpu {
    index: u32,
    name: String,
    temp: f64,
}

/// NVIDIA's driver doesn't expose hwmon temperatures. nvidia-smi in loop mode (-lms) prints them at a fixed
/// interval from a single long-running process: much cheaper than starting it every time.
struct Nvidia {
    child: Arc<Mutex<Option<Child>>>,
    latest: Arc<Mutex<Vec<NvGpu>>>,
}

const NVIDIA_SMI: [&str; 2] = ["/usr/bin/nvidia-smi", "/usr/local/bin/nvidia-smi"];

fn nvidia_smi() -> Option<&'static str> {
    NVIDIA_SMI.iter().copied().find(|p| Path::new(p).exists())
}

fn parse_nvidia_line(line: &str) -> Option<NvGpu> {
    let mut f = line.split(',').map(str::trim);
    let index = f.next()?.parse().ok()?;
    let name = f.next()?.to_string();
    let temp = f.next()?.parse().unwrap_or(f64::NAN);
    Some(NvGpu { index, name, temp })
}

/// One reading, for --probe (no background process).
pub fn nvidia_once() -> Vec<(u32, String, f64)> {
    let Some(smi) = nvidia_smi() else { return Vec::new() };
    let out =
        Command::new(smi).args(["--query-gpu=index,name,temperature.gpu", "--format=csv,noheader,nounits"]).stderr(Stdio::null()).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    text.lines().filter_map(parse_nvidia_line).map(|g| (g.index, g.name, g.temp)).collect()
}

impl Nvidia {
    fn start(interval_ms: u64) -> Option<Nvidia> {
        let smi = nvidia_smi()?;
        // Only when a card answers: the tool can be there without a working driver.
        if nvidia_once().is_empty() {
            return None;
        }
        let nv = Nvidia { child: Arc::new(Mutex::new(None)), latest: Arc::new(Mutex::new(Vec::new())) };
        let (child_slot, latest) = (nv.child.clone(), nv.latest.clone());
        let interval = interval_ms.max(500).to_string();
        std::thread::spawn(move || loop {
            if crate::linux::sys::stop_requested() {
                return;
            }
            let spawned = Command::new(smi)
                .args(["--query-gpu=index,name,temperature.gpu", "--format=csv,noheader,nounits", "-lms", &interval])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(mut child) = spawned {
                let stdout = child.stdout.take();
                *child_slot.lock().unwrap() = Some(child);
                if let Some(out) = stdout {
                    // One line per GPU per interval; a GPU index that comes back replaces its old entry.
                    for line in BufReader::new(out).lines().map_while(Result::ok) {
                        if let Some(g) = parse_nvidia_line(&line) {
                            let mut l = latest.lock().unwrap();
                            match l.iter_mut().find(|x| x.index == g.index) {
                                Some(x) => *x = g,
                                None => {
                                    l.push(g);
                                    l.sort_by_key(|x| x.index);
                                }
                            }
                        }
                    }
                }
                if let Some(mut c) = child_slot.lock().unwrap().take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            // The tool exited (driver update, GPU reset): its values are stale. Try again in a while.
            for g in latest.lock().unwrap().iter_mut() {
                g.temp = f64::NAN;
            }
            std::thread::sleep(std::time::Duration::from_secs(10));
        });
        Some(nv)
    }

    fn latest(&self) -> Vec<NvGpu> {
        self.latest.lock().unwrap().clone()
    }
}

impl Drop for Nvidia {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_lines() {
        let g = parse_nvidia_line("0, NVIDIA GeForce RTX 5080, 47").unwrap();
        assert_eq!((g.index, g.name.as_str(), g.temp), (0, "NVIDIA GeForce RTX 5080", 47.0));
        assert!(parse_nvidia_line("garbage").is_none());
        assert!(parse_nvidia_line("1, Tesla, [N/A]").unwrap().temp.is_nan());
    }
}
