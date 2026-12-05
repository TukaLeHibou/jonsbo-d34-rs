//! The JONSBO case screen: a plain HID device (VID 0x5131, PID 0x2007) that takes 64-byte output reports.
//! Talks to it through the standard Windows HID stack, no vendor USB library needed.

use crate::monitor::Snapshot;
use crate::protocol::{self, Clock, Reading};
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

// ---- Protocol (shared with Linux, in protocol.rs) --------------------------------------------

pub fn build_packet(d: &mut [u8; 64], s: &Snapshot, t: &SYSTEMTIME, fahrenheit: bool) {
    let r = Reading { cpu_temp: s.cpu_temp, gpu_temp: s.gpu_temp, cpu_usage: s.cpu_usage, cpu_freq_mhz: s.cpu_freq_mhz };
    let c = Clock {
        year: t.wYear,
        month: t.wMonth as u8,
        day: t.wDay as u8,
        hour: t.wHour as u8,
        minute: t.wMinute as u8,
        second: t.wSecond as u8,
        weekday: t.wDayOfWeek as u8,
    };
    protocol::build_packet(d, &r, &c, fahrenheit);
}

pub use protocol::build_off_packet;
