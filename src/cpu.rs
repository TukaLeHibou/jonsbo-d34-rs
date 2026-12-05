//! CPU sensors, without any third-party library:
//! - temperatures and per-core clocks through PawnIO (AMD Zen 1-5 through the SMN bus and MSRs,
//!   Intel Core through its thermal MSRs), with the same formulas as LibreHardwareMonitor and Linux k10temp;
//! - load from the kernel's per-processor times (no driver needed);
//! - the average clock Windows itself reports (no driver needed), as a fallback.

use crate::pawnio::{self, Module, PciMutex};
use crate::sensors::{Metric, Sensor};
use std::ffi::c_void;
use windows_sys::Win32::System::Performance::*;
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vendor {
    Amd,
    Intel,
    Other,
}

#[derive(Clone, Debug)]
pub struct CpuId {
    pub vendor: Vendor,
    pub family: u32,
    pub model: u32,
    pub name: String,
}

pub fn identify() -> CpuId {
    use core::arch::x86_64::__cpuid;
    let v = __cpuid(0);
    let mut vendor_bytes = Vec::new();
    for r in [v.ebx, v.edx, v.ecx] {
        vendor_bytes.extend_from_slice(&r.to_le_bytes());
    }
    let vendor = match &vendor_bytes[..] {
        b"AuthenticAMD" => Vendor::Amd,
        b"GenuineIntel" => Vendor::Intel,
        _ => Vendor::Other,
    };
    let f = __cpuid(1).eax;
    let base_family = (f >> 8) & 0xF;
    let family = if base_family == 0xF { base_family + ((f >> 20) & 0xFF) } else { base_family };
    let model = if base_family == 0xF || base_family == 6 { ((f >> 4) & 0xF) | (((f >> 16) & 0xF) << 4) } else { (f >> 4) & 0xF };
    let mut name = Vec::new();
    if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
        for leaf in 0x8000_0002u32..=0x8000_0004 {
            let r = __cpuid(leaf);
            for x in [r.eax, r.ebx, r.ecx, r.edx] {
                name.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
    let name = String::from_utf8_lossy(&name).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string();
    CpuId { vendor, family, model, name: if name.is_empty() { "CPU".into() } else { name } }
}

/// One physical core: the affinity of its first logical processor, and the mask of all of them.
struct Core {
    group: u16,
    first: usize,
    all: usize,
}

fn cores() -> Vec<Core> {
    let mut len = 0u32;
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len) };
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    if unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, buf.as_mut_ptr().cast(), &mut len) } == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let base = buf.as_ptr() as *const u8;
    let mut offset = 0usize;
    while offset < len as usize {
        let info = unsafe { &*(base.add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX) };
        if info.Relationship == RelationProcessorCore {
            let p = unsafe { &info.Anonymous.Processor };
            let g = p.GroupMask[0];
            if g.Mask != 0 {
                out.push(Core { group: g.Group, first: 1 << g.Mask.trailing_zeros(), all: g.Mask });
            }
        }
        if info.Size == 0 {
            break;
        }
        offset += info.Size as usize;
    }
    out
}

/// Runs `f` on each core in turn (MSRs are per core), then puts the thread back where it was.
fn on_each_core(cores: &[Core], mut f: impl FnMut(usize)) {
    unsafe {
        let thread = GetCurrentThread();
        let mut previous = std::mem::zeroed();
        let mut have_previous = false;
        for (i, c) in cores.iter().enumerate() {
            let mut a: windows_sys::Win32::System::SystemInformation::GROUP_AFFINITY = std::mem::zeroed();
            a.Mask = c.first;
            a.Group = c.group;
            let ok = if have_previous {
                SetThreadGroupAffinity(thread, &a, std::ptr::null_mut())
            } else {
                have_previous = true;
                SetThreadGroupAffinity(thread, &a, &mut previous)
            };
            if ok != 0 {
                f(i);
            }
        }
        if have_previous {
            SetThreadGroupAffinity(thread, &previous, std::ptr::null_mut());
        }
    }
}

// ---- Load -----------------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorTimes {
    idle: i64,
    kernel: i64,
    user: i64,
    dpc: i64,
    interrupt: i64,
    interrupt_count: u32,
}

windows_targets::link!("ntdll.dll" "system" fn NtQuerySystemInformation(class: i32, info: *mut c_void, len: u32, ret: *mut u32) -> i32);

#[derive(Default)]
struct LoadCounter {
    previous: Vec<ProcessorTimes>,
}

impl LoadCounter {
    /// Busy fraction (0-100) per logical processor since the last call; empty on the first call.
    fn sample(&mut self) -> Vec<f64> {
        let mut now = vec![ProcessorTimes::default(); 64];
        let mut ret = 0u32;
        let size = (now.len() * std::mem::size_of::<ProcessorTimes>()) as u32;
        if unsafe { NtQuerySystemInformation(8, now.as_mut_ptr().cast(), size, &mut ret) } != 0 {
            return Vec::new();
        }
        now.truncate(ret as usize / std::mem::size_of::<ProcessorTimes>());
        let loads = if self.previous.len() == now.len() {
            now.iter()
                .zip(&self.previous)
                .map(|(n, p)| {
                    // Kernel time includes idle time.
                    let total = (n.kernel - p.kernel) + (n.user - p.user);
                    let idle = n.idle - p.idle;
                    if total <= 0 {
                        0.0
                    } else {
                        (100.0 * (total - idle) as f64 / total as f64).clamp(0.0, 100.0)
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        self.previous = now;
        loads
    }
}

// ---- Windows' own clock reading -------------------------------------------------------------

/// "% Processor Performance" × "Processor Frequency": the "Speed" Task Manager shows.
struct WindowsClock {
    query: isize,
    perf: isize,
    freq: isize,
}

unsafe impl Send for WindowsClock {}

impl WindowsClock {
    fn open() -> Option<WindowsClock> {
        unsafe {
            let mut query = 0;
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut perf = 0;
            let mut freq = 0;
            let p = crate::win::wide("\\Processor Information(_Total)\\% Processor Performance");
            let f = crate::win::wide("\\Processor Information(_Total)\\Processor Frequency");
            if PdhAddEnglishCounterW(query, p.as_ptr(), 0, &mut perf) != 0 || PdhAddEnglishCounterW(query, f.as_ptr(), 0, &mut freq) != 0 {
                PdhCloseQuery(query);
                return None;
            }
            PdhCollectQueryData(query);
            Some(WindowsClock { query, perf, freq })
        }
    }

    fn read(&self) -> f64 {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return f64::NAN;
            }
            let value = |c: isize| {
                let mut v: PDH_FMT_COUNTERVALUE = std::mem::zeroed();
                if PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut v) == 0 {
                    v.Anonymous.doubleValue
                } else {
                    f64::NAN
                }
            };
            let mhz = value(self.freq) * value(self.perf) / 100.0;
            if mhz > 0.0 {
                mhz
            } else {
                f64::NAN
            }
        }
    }
}

impl Drop for WindowsClock {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

// ---- The CPU --------------------------------------------------------------------------------

pub struct Cpu {
    pub id: CpuId,
    module: Option<Module>,
    pci: PciMutex,
    cores: Vec<Core>,
    tjmax: f64,
    /// Zen 1/+ with a Tctl offset: Tctl and Tdie are shown separately.
    tdie_offset: f64,
    perf_counters: Vec<Option<(u64, u64)>>,
    load: LoadCounter,
    windows_clock: Option<WindowsClock>,
    /// Why there is no CPU temperature: "cpu", "pawnio" or "nocputemp".
    pub error: Option<&'static str>,
}

const AMD_THM_TCON_CUR_TMP: u32 = 0x0005_9800;
const AMD_M70H_CCD1_TEMP: u32 = 0x0005_9954;
const AMD_M61H_CCD1_TEMP: u32 = 0x0005_9b08;
const AMD_F1AH_M00H_CCD1_TEMP: u32 = 0x0005_99F0;
const AMD_CCD_TEMP_VALID: u32 = 0x800;
const AMD_TEMP_RANGE_SEL: u32 = 0x80000;
const AMD_TEMP_TJ_SEL: u32 = 0x30000;
const AMD_HW_PSTATE_STATUS: u32 = 0xC001_0293;
const AMD_MPERF_RO: u32 = 0xC000_00E7;
const AMD_APERF_RO: u32 = 0xC000_00E8;
const INTEL_THERM_STATUS: u32 = 0x19C;
const INTEL_PACKAGE_THERM_STATUS: u32 = 0x1B1;
const INTEL_TEMPERATURE_TARGET: u32 = 0x1A2;
const INTEL_PERF_STATUS: u32 = 0x198;

impl Cpu {
    pub fn open() -> Cpu {
        let id = identify();
        let supported = match id.vendor {
            Vendor::Amd => (0x17..=0x1A).contains(&id.family),
            Vendor::Intel => id.family == 6,
            Vendor::Other => false,
        };
        let module = if !supported {
            None
        } else if id.vendor == Vendor::Amd {
            Module::load(pawnio::AMD_FAMILY_17)
        } else {
            Module::load(pawnio::INTEL_MSR)
        };
        let error = if !supported {
            Some("cpu")
        } else if module.is_none() {
            Some(if pawnio::installed() { "nocputemp" } else { "pawnio" })
        } else {
            None
        };
        let cores = cores();
        let mut cpu = Cpu {
            tdie_offset: amd_tdie_offset(&id),
            id,
            module,
            pci: PciMutex::open(),
            perf_counters: vec![None; cores.len()],
            cores,
            tjmax: 100.0,
            load: LoadCounter::default(),
            windows_clock: WindowsClock::open(),
            error,
        };
        if cpu.id.vendor == Vendor::Intel {
            if let Some(m) = &cpu.module {
                if let Some(v) = m.read_msr(INTEL_TEMPERATURE_TARGET) {
                    let t = ((v >> 16) & 0xFF) as f64;
                    if t > 0.0 {
                        cpu.tjmax = t;
                    }
                }
            }
        }
        cpu.load.sample();
        cpu
    }

    /// Reads every CPU sensor once and appends them to `out`.
    pub fn update(&mut self, out: &mut Vec<Sensor>) {
        let device = self.id.name.clone();
        let mut push = |metric, key: &str, title: &str, value: f64| {
            out.push(Sensor { metric, key: key.into(), title: title.into(), device: device.clone(), value });
        };

        // Temperatures and clocks (PawnIO)
        match (&self.module, self.id.vendor) {
            (Some(m), Vendor::Amd) => {
                let temps = self.pci.with(|| amd_temperatures(m, &self.id)).flatten();
                if let Some((tctl, ccds)) = temps {
                    if self.tdie_offset < 0.0 {
                        push(Metric::CpuTemp, "cpu:tctl", "Core (Tctl)", tctl);
                        push(Metric::CpuTemp, "cpu:tdie", "Core (Tdie)", tctl + self.tdie_offset);
                    } else {
                        push(Metric::CpuTemp, "cpu:tctl-tdie", "Core (Tctl/Tdie)", tctl);
                    }
                    for (i, t) in &ccds {
                        push(Metric::CpuTemp, &format!("cpu:ccd{}", i + 1), &format!("CCD{} (Tdie)", i + 1), *t);
                    }
                    if ccds.len() > 1 {
                        let max = ccds.iter().map(|c| c.1).fold(f64::MIN, f64::max);
                        let avg = ccds.iter().map(|c| c.1).sum::<f64>() / ccds.len() as f64;
                        push(Metric::CpuTemp, "cpu:ccds-max", "CCDs Max (Tdie)", max);
                        push(Metric::CpuTemp, "cpu:ccds-avg", "CCDs Average (Tdie)", avg);
                    }
                }
                let clocks = self.amd_clocks();
                push_clocks(&mut push, &clocks);
            }
            (Some(m), Vendor::Intel) => {
                if let Some(v) = m.read_msr(INTEL_PACKAGE_THERM_STATUS) {
                    if v & 0x8000_0000 != 0 {
                        push(Metric::CpuTemp, "cpu:package", "CPU Package", self.tjmax - ((v >> 16) & 0x7F) as f64);
                    }
                }
                let (temps, clocks) = self.intel_cores();
                let valid: Vec<f64> = temps.iter().flatten().copied().collect();
                if !valid.is_empty() {
                    push(Metric::CpuTemp, "cpu:cores-max-temp", "Core Max", valid.iter().copied().fold(f64::MIN, f64::max));
                }
                for (i, t) in temps.iter().enumerate() {
                    if let Some(t) = t {
                        push(Metric::CpuTemp, &format!("cpu:core{}:temp", i + 1), &format!("CPU Core #{}", i + 1), *t);
                    }
                }
                push_clocks(&mut push, &clocks);
            }
            _ => {}
        }

        if let Some(w) = &self.windows_clock {
            push(Metric::CpuFreq, "cpu:clock:windows", "Average clock (Windows)", w.read());
        }

        // Load
        let loads = self.load.sample();
        if !loads.is_empty() {
            let total = loads.iter().sum::<f64>() / loads.len() as f64;
            push(Metric::CpuUsage, "cpu:load:total", "CPU Total", total);
            let mut core_max = f64::NAN;
            for c in self.cores.iter().filter(|c| c.group == 0) {
                let mine: Vec<f64> = (0..loads.len()).filter(|i| *i < 64 && c.all & (1usize << i) != 0).map(|i| loads[i]).collect();
                if !mine.is_empty() {
                    let avg = mine.iter().sum::<f64>() / mine.len() as f64;
                    if core_max.is_nan() || avg > core_max {
                        core_max = avg;
                    }
                }
            }
            if !core_max.is_nan() {
                push(Metric::CpuUsage, "cpu:load:core-max", "CPU Core Max", core_max);
            }
        }
    }

    /// Per-core clock in MHz (NaN when unreadable): the current P-state, scaled by APERF/MPERF when the
    /// core spent part of the interval below it.
    fn amd_clocks(&mut self) -> Vec<f64> {
        let Some(m) = &self.module else { return Vec::new() };
        let family = self.id.family;
        let mut clocks = vec![f64::NAN; self.cores.len()];
        let counters = &mut self.perf_counters;
        on_each_core(&self.cores, |i| {
            let (Some(pstate), Some(aperf), Some(mperf)) =
                (m.read_msr(AMD_HW_PSTATE_STATUS), m.read_msr(AMD_APERF_RO), m.read_msr(AMD_MPERF_RO))
            else {
                return;
            };
            let mut clock = if family == 0x1A {
                (pstate & 0xFFF) as f64 * 5.0
            } else {
                let dfs = ((pstate >> 8) & 0x3F) as f64;
                let fid = (pstate & 0xFF) as f64;
                if dfs == 0.0 {
                    return;
                }
                fid / dfs * 200.0
            };
            if let Some((pa, pm)) = counters[i] {
                let (da, dm) = (aperf.wrapping_sub(pa), mperf.wrapping_sub(pm));
                if dm > 0 && da < dm {
                    clock *= da as f64 / dm as f64;
                }
            }
            counters[i] = Some((aperf, mperf));
            clocks[i] = clock.round();
        });
        clocks
    }

    fn intel_cores(&mut self) -> (Vec<Option<f64>>, Vec<f64>) {
        let Some(m) = &self.module else { return (Vec::new(), Vec::new()) };
        let tjmax = self.tjmax;
        let mut temps = vec![None; self.cores.len()];
        let mut clocks = vec![f64::NAN; self.cores.len()];
        on_each_core(&self.cores, |i| {
            if let Some(v) = m.read_msr(INTEL_THERM_STATUS) {
                if v & 0x8000_0000 != 0 {
                    temps[i] = Some(tjmax - ((v >> 16) & 0x7F) as f64);
                }
            }
            if let Some(v) = m.read_msr(INTEL_PERF_STATUS) {
                let ratio = ((v >> 8) & 0xFF) as f64;
                if ratio > 0.0 {
                    clocks[i] = ratio * 100.0;
                }
            }
        });
        (temps, clocks)
    }
}

fn push_clocks(push: &mut impl FnMut(Metric, &str, &str, f64), clocks: &[f64]) {
    let valid: Vec<f64> = clocks.iter().copied().filter(|c| !c.is_nan()).collect();
    if valid.is_empty() {
        return;
    }
    push(Metric::CpuFreq, "cpu:cores:max", "Highest core clock", valid.iter().copied().fold(f64::MIN, f64::max));
    for (i, c) in clocks.iter().enumerate() {
        push(Metric::CpuFreq, &format!("cpu:core{}:clock", i + 1), &format!("Core #{}", i + 1), *c);
    }
}

/// Tctl and the present CCDs' temperatures. Called with the PCI mutex held.
fn amd_temperatures(m: &Module, id: &CpuId) -> Option<(f64, Vec<(u32, f64)>)> {
    let raw = m.read_smn(AMD_THM_TCON_CUR_TMP)?;
    // CUR_TEMP [31:21] in 1/8 °C; the 49 °C adjustment is flagged by RANGE_SEL [19] or TJ_SEL [17:16].
    let offset_flag = raw & AMD_TEMP_RANGE_SEL != 0 || raw & AMD_TEMP_TJ_SEL == AMD_TEMP_TJ_SEL;
    let mut tctl = ((raw >> 21) * 125) as f64 * 0.001;
    if offset_flag {
        tctl -= 49.0;
    }

    let turin = id.family == 0x1A && id.model <= 0x2F;
    let (base, count) = if turin {
        (AMD_F1AH_M00H_CCD1_TEMP, 16)
    } else if matches!(id.model, 0x61 | 0x44) {
        (AMD_M61H_CCD1_TEMP, 8) // Raphael (Zen 4), Granite Ridge (Zen 5)
    } else if matches!(id.model, 0x31 | 0x71 | 0x21) {
        (AMD_M70H_CCD1_TEMP, 8) // Threadripper 3000, Zen 2, Zen 3
    } else {
        (0, 0) // Zen and Zen+: no per-CCD sensors
    };
    let mut ccds = Vec::new();
    for i in 0..count {
        let Some(r) = m.read_smn(base + i * 4) else { continue };
        let present = if turin { r & AMD_CCD_TEMP_VALID != 0 } else { r & 0xFFF > 0 };
        let t = (((r & 0xFFF) as i64 * 125) - 305_000) as f64 * 0.001;
        if present && t < 125.0 {
            ccds.push((i, t));
        }
    }
    Some((tctl, ccds))
}

/// Tctl - Tdie offset of early Zen parts (linux/drivers/hwmon/k10temp.c).
fn amd_tdie_offset(id: &CpuId) -> f64 {
    if id.vendor != Vendor::Amd {
        return 0.0;
    }
    let n = &id.name;
    if n.contains("1600X") || n.contains("1700X") || n.contains("1800X") {
        -20.0
    } else if n.contains("Threadripper 19") || n.contains("Threadripper 29") {
        -27.0
    } else if n.contains("2700X") {
        -10.0
    } else {
        0.0
    }
}
