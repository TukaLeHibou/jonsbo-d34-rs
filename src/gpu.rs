//! GPU temperature straight from Windows (WDDM 2.4+): the same D3DKMT query Task Manager uses.
//! Works for NVIDIA, AMD and Intel GPUs without vendor libraries or drivers of our own.
//! Adapters that report no temperature (most older integrated GPUs) are skipped.

use crate::sensors::{Metric, Sensor};

#[derive(Clone)]
pub struct Adapter {
    pub handle: u32,
    pub name: String,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AdapterInfo {
    handle: u32,
    luid_low: u32,
    luid_high: i32,
    num_sources: u32,
    precise_present: i32,
}

#[repr(C)]
struct EnumAdapters2 {
    count: u32,
    adapters: *mut AdapterInfo,
}

#[repr(C)]
struct QueryAdapterInfo {
    adapter: u32,
    kind: i32,
    data: *mut core::ffi::c_void,
    size: u32,
}

/// D3DKMT_ADAPTER_PERFDATA: 64 bytes, temperature (deci-°C) at offset 56.
#[repr(C, align(8))]
struct PerfData {
    bytes: [u8; 64],
}

#[repr(C)]
struct CloseAdapter {
    adapter: u32,
}

windows_targets::link!("gdi32.dll" "system" fn D3DKMTEnumAdapters2(p: *mut EnumAdapters2) -> i32);
windows_targets::link!("gdi32.dll" "system" fn D3DKMTQueryAdapterInfo(p: *mut QueryAdapterInfo) -> i32);
windows_targets::link!("gdi32.dll" "system" fn D3DKMTCloseAdapter(p: *mut CloseAdapter) -> i32);

const KMTQAITYPE_GETSEGMENTSIZE: i32 = 3;
const KMTQAITYPE_ADAPTERREGISTRYINFO: i32 = 8;
const KMTQAITYPE_ADAPTERPERFDATA: i32 = 62;

pub struct Gpus {
    all_handles: Vec<u32>,
    /// Discrete adapters that report a temperature.
    pub adapters: Vec<Adapter>,
}

impl Gpus {
    pub fn open() -> Gpus {
        let mut g = Gpus { all_handles: Vec::new(), adapters: Vec::new() };
        unsafe {
            let mut e = EnumAdapters2 { count: 0, adapters: std::ptr::null_mut() };
            if D3DKMTEnumAdapters2(&mut e) != 0 || e.count == 0 {
                return g;
            }
            let mut infos = vec![AdapterInfo::default(); e.count as usize];
            e.adapters = infos.as_mut_ptr();
            if D3DKMTEnumAdapters2(&mut e) != 0 {
                return g;
            }
            let mut found = Vec::new();
            for info in &infos[..e.count as usize] {
                g.all_handles.push(info.handle);
                if read(info.handle).is_nan() {
                    continue;
                }
                found.push((dedicated_memory(info.handle), Adapter { handle: info.handle, name: name(info.handle) }));
            }
            // Ryzen 7000+ and recent Intel iGPUs report a temperature too: the card with the most dedicated
            // memory comes first, so it is the default rather than the integrated GPU.
            found.sort_by(|a, b| b.0.cmp(&a.0));
            g.adapters = found.into_iter().map(|f| f.1).collect();
        }
        g
    }

    /// One sensor per adapter. Keys use the name (plus a counter for identical cards): stable across runs.
    pub fn sensors(&self, out: &mut Vec<Sensor>) {
        for (i, a) in self.adapters.iter().enumerate() {
            let n = self.adapters[..i].iter().filter(|x| x.name == a.name).count();
            out.push(Sensor {
                metric: Metric::GpuTemp,
                key: format!("gpu:{}#{}", a.name, n),
                title: a.name.clone(),
                device: String::new(),
                value: read(a.handle),
            });
        }
    }
}

/// D3DKMT_SEGMENTSIZEINFO.DedicatedVideoMemorySize: VRAM for a card, a small carve-out (or 0) for an iGPU.
fn dedicated_memory(adapter: u32) -> u64 {
    let mut info = [0u64; 3];
    let mut q = QueryAdapterInfo { adapter, kind: KMTQAITYPE_GETSEGMENTSIZE, data: info.as_mut_ptr().cast(), size: 24 };
    if unsafe { D3DKMTQueryAdapterInfo(&mut q) } != 0 {
        return 0;
    }
    info[0]
}

impl Drop for Gpus {
    fn drop(&mut self) {
        for &h in &self.all_handles {
            let mut c = CloseAdapter { adapter: h };
            unsafe { D3DKMTCloseAdapter(&mut c) };
        }
    }
}

/// °C, or NaN when the adapter doesn't report a temperature.
pub fn read(adapter: u32) -> f64 {
    let mut perf = PerfData { bytes: [0; 64] };
    let mut q = QueryAdapterInfo { adapter, kind: KMTQAITYPE_ADAPTERPERFDATA, data: perf.bytes.as_mut_ptr().cast(), size: 64 };
    if unsafe { D3DKMTQueryAdapterInfo(&mut q) } != 0 {
        return f64::NAN;
    }
    let t = u32::from_le_bytes(perf.bytes[56..60].try_into().unwrap());
    if t == 0 {
        f64::NAN
    } else {
        t as f64 / 10.0
    }
}

fn name(adapter: u32) -> String {
    // D3DKMT_ADAPTERREGISTRYINFO: 4 × WCHAR[260], the first is the adapter string.
    let mut info = vec![0u16; 260 * 4];
    let mut q =
        QueryAdapterInfo { adapter, kind: KMTQAITYPE_ADAPTERREGISTRYINFO, data: info.as_mut_ptr().cast(), size: (info.len() * 2) as u32 };
    if unsafe { D3DKMTQueryAdapterInfo(&mut q) } != 0 {
        return "GPU".into();
    }
    let len = info.iter().position(|&c| c == 0).unwrap_or(260).min(260);
    let s = String::from_utf16_lossy(&info[..len]);
    if s.trim().is_empty() {
        "GPU".into()
    } else {
        s.trim().to_string()
    }
}
