//! GPU temperature straight from Windows (WDDM 2.4+): the same D3DKMT query Task Manager uses.
//! Works for NVIDIA, AMD and Intel discrete GPUs without vendor libraries or drivers of our own.
//! Integrated GPUs usually report no temperature and are skipped.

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
            for info in &infos[..e.count as usize] {
                g.all_handles.push(info.handle);
                if read(info.handle).is_nan() {
                    continue;
                }
                g.adapters.push(Adapter { handle: info.handle, name: name(info.handle) });
            }
        }
        g
    }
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
