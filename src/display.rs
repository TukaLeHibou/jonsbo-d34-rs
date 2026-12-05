//! The JONSBO case screen: a plain HID device (VID 0x5131, PID 0x2007) that takes 64-byte output reports.
//! Talks to it through the standard Windows HID stack, no vendor USB library needed.

use crate::monitor::Snapshot;
use crate::win::{self, Handle};
use std::ptr::null_mut;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::IO::*;

const DEVICE_ID: &str = "vid_5131&pid_2007";
const RETRY_MS: u64 = 3000;

struct Device {
    handle: Handle,
    report: Vec<u8>,
    done: Handle,
}

#[derive(Default)]
pub struct CaseDisplay {
    devices: Vec<Device>,
    next_attempt: u64,
    opened: bool,
}

impl CaseDisplay {
    pub fn is_connected(&self) -> bool {
        !self.devices.is_empty()
    }

    /// Sends a 64-byte payload to every connected screen; reconnects at most every 3 s when one is missing.
    pub fn send(&mut self, payload: &[u8]) -> bool {
        if !self.opened {
            let now = win::tick_ms();
            if now < self.next_attempt {
                return false;
            }
            self.next_attempt = now + RETRY_MS;
            self.open();
            // Nothing there yet: try again once the interval is over, without enumerating on every packet.
            self.opened = !self.devices.is_empty();
        }

        let mut sent = false;
        let mut i = self.devices.len();
        while i > 0 {
            i -= 1;
            if write(&mut self.devices[i], payload) {
                sent = true;
            } else {
                self.devices.remove(i);
                // A screen that just worked is usually back at once (USB hiccup, resume): don't wait 3 s.
                // Remembering the failure is also what brings it back when other screens are still working.
                self.opened = false;
                self.next_attempt = 0;
            }
        }
        sent
    }

    fn open(&mut self) {
        unsafe {
            let mut hid = std::mem::zeroed();
            HidD_GetHidGuid(&mut hid);
            let set = SetupDiGetClassDevsW(&hid, std::ptr::null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
            if set as isize == -1 {
                return;
            }
            let mut data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            // SP_DEVICE_INTERFACE_DETAIL_DATA_W: cbSize (u32) then the path; buffer of u32 for alignment.
            let mut detail = vec![0u32; 1024];
            let mut index = 0;
            while SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &hid, index, &mut data) != 0 {
                index += 1;
                detail[0] = 8; // sizeof(SP_DEVICE_INTERFACE_DETAIL_DATA_W) on x64
                if SetupDiGetDeviceInterfaceDetailW(set, &data, detail.as_mut_ptr().cast(), 4096, null_mut(), null_mut()) == 0 {
                    continue;
                }
                let path_ptr = (detail.as_ptr() as *const u8).add(4) as *const u16;
                let mut len = 0;
                while *path_ptr.add(len) != 0 {
                    len += 1;
                }
                let path = std::slice::from_raw_parts(path_ptr, len + 1);
                if !String::from_utf16_lossy(&path[..len]).to_ascii_lowercase().contains(DEVICE_ID) {
                    continue;
                }
                let Some(handle) = Handle::new(CreateFileW(
                    path.as_ptr(),
                    GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    null_mut(),
                )) else {
                    continue;
                };
                let length = output_report_length(&handle);
                if length < 2 {
                    continue;
                }
                let Some(done) = Handle::new(CreateEventW(std::ptr::null(), 1, 0, std::ptr::null())) else { continue };
                self.devices.push(Device { handle, report: vec![0; length], done });
            }
            SetupDiDestroyDeviceInfoList(set);
        }
    }
}

fn output_report_length(handle: &Handle) -> usize {
    unsafe {
        let mut data = 0;
        if HidD_GetPreparsedData(handle.raw(), &mut data) == 0 {
            return 0;
        }
        let mut caps: HIDP_CAPS = std::mem::zeroed();
        let ok = HidP_GetCaps(data, &mut caps) == HIDP_STATUS_SUCCESS;
        HidD_FreePreparsedData(data);
        if ok {
            caps.OutputReportByteLength as usize
        } else {
            0
        }
    }
}

fn write(d: &mut Device, payload: &[u8]) -> bool {
    // report[0] is the report ID (0: the device doesn't use IDs).
    d.report.fill(0);
    let n = payload.len().min(d.report.len() - 1);
    d.report[1..1 + n].copy_from_slice(&payload[..n]);
    unsafe {
        ResetEvent(d.done.raw());
        let mut ov: OVERLAPPED = std::mem::zeroed();
        ov.hEvent = d.done.raw();
        if WriteFile(d.handle.raw(), d.report.as_ptr(), d.report.len() as u32, null_mut(), &mut ov) != 0 {
            return true;
        }
        if GetLastError() != ERROR_IO_PENDING {
            return false;
        }
        let mut transferred = 0;
        if WaitForSingleObject(d.done.raw(), 500) != WAIT_OBJECT_0 {
            CancelIoEx(d.handle.raw(), &ov);
            GetOverlappedResult(d.handle.raw(), &ov, &mut transferred, 1);
            return false;
        }
        GetOverlappedResult(d.handle.raw(), &ov, &mut transferred, 0) != 0
    }
}

impl Drop for CaseDisplay {
    fn drop(&mut self) {
        self.devices.clear();
    }
}

// ---- Protocol -------------------------------------------------------------------------------

/// Data packet: [0x00, 0x01, 0x02, v0..v32]. The D34 shows the clock (v22..v29), CPU temp (v0, v1, unit v2),
/// CPU usage (v3), CPU clock in MHz split into hundreds/remainder (v6, v7) and GPU temp (v10, v11, unit v12).
/// Fields it doesn't show (power, voltage, fans, RAM) are left at zero.
pub fn build_packet(d: &mut [u8; 64], s: &Snapshot, t: &SYSTEMTIME, fahrenheit: bool) {
    d.fill(0);
    d[1] = 1;
    d[2] = 2;
    let v = &mut d[3..];
    put_temp(v, 0, s.cpu_temp, fahrenheit);
    v[3] = byte(s.cpu_usage.round());
    if !s.cpu_freq_mhz.is_nan() {
        let mhz = s.cpu_freq_mhz as i64;
        v[6] = byte((mhz / 100) as f64);
        v[7] = byte((mhz % 100) as f64);
    }
    put_temp(v, 10, s.gpu_temp, fahrenheit);
    v[22] = byte((t.wYear / 100) as f64);
    v[23] = byte((t.wYear % 100) as f64);
    v[24] = t.wMonth as u8;
    v[25] = t.wDay as u8;
    v[26] = t.wHour as u8;
    v[27] = t.wMinute as u8;
    v[28] = t.wSecond as u8;
    v[29] = t.wDayOfWeek as u8;
}

/// The command the vendor app sends on exit (screen goes to its idle state).
pub fn build_off_packet(d: &mut [u8; 64]) {
    d.fill(0);
    d[1] = 0x0F;
}

fn put_temp(v: &mut [u8], at: usize, celsius: f64, fahrenheit: bool) {
    v[at + 2] = fahrenheit as u8;
    if celsius.is_nan() {
        return;
    }
    let t = if fahrenheit { celsius * 1.8 + 32.0 } else { celsius };
    let whole = t.floor();
    v[at] = byte(whole);
    v[at + 1] = byte(((t - whole) * 100.0).round().min(99.0));
}

fn byte(x: f64) -> u8 {
    if x.is_nan() {
        0
    } else {
        x.clamp(0.0, 255.0) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap() -> Snapshot {
        Snapshot { cpu_temp: 61.25, gpu_temp: 45.5, cpu_usage: 12.6, cpu_freq_mhz: 4851.0, ..Snapshot::starting() }
    }

    #[test]
    fn packet_layout_matches_the_vendor_protocol() {
        let mut p = [0u8; 64];
        let t = SYSTEMTIME { wYear: 2026, wMonth: 12, wDayOfWeek: 6, wDay: 5, wHour: 17, wMinute: 42, wSecond: 9, wMilliseconds: 0 };
        build_packet(&mut p, &snap(), &t, false);
        assert_eq!(&p[..3], &[0, 1, 2]);
        let v = &p[3..];
        assert_eq!((v[0], v[1], v[2]), (61, 25, 0));
        assert_eq!(v[3], 13);
        assert_eq!((v[6], v[7]), (48, 51));
        assert_eq!((v[10], v[11], v[12]), (45, 50, 0));
        assert_eq!(&v[22..30], &[20, 26, 12, 5, 17, 42, 9, 6]);
    }

    #[test]
    fn fahrenheit_and_missing_values() {
        let mut p = [0u8; 64];
        let s = Snapshot { cpu_temp: 100.0, gpu_temp: f64::NAN, ..snap() };
        build_packet(&mut p, &s, &unsafe { std::mem::zeroed() }, true);
        let v = &p[3..];
        assert_eq!((v[0], v[1], v[2]), (212, 0, 1));
        assert_eq!((v[10], v[11], v[12]), (0, 0, 1));
    }

    #[test]
    fn off_packet() {
        let mut p = [0xAAu8; 64];
        build_off_packet(&mut p);
        assert_eq!(p[1], 0x0F);
        assert!(p.iter().enumerate().all(|(i, b)| i == 1 || *b == 0));
    }
}
