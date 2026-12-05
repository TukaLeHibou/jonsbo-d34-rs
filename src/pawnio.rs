//! PawnIO (https://pawnio.eu): a signed kernel driver that runs small signed modules giving access to
//! MSRs and the AMD SMN bus. Talked to directly through its device, as LibreHardwareMonitor does:
//! no PawnIOLib.dll needed, so a half-installed PawnIO (driver without the library) still works.
//!
//! Modules embedded here are the official signed builds from github.com/namazso/PawnIO.Modules (LGPL-2.1).

use crate::win::{self, wide, Handle};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

pub const AMD_FAMILY_17: &[u8] = include_bytes!("../vendor/pawnio-modules/AMDFamily17.bin");
pub const INTEL_MSR: &[u8] = include_bytes!("../vendor/pawnio-modules/IntelMSR.bin");

const DEVICE_TYPE: u32 = 41394 << 16;
const IOCTL_LOAD_BINARY: u32 = DEVICE_TYPE | (0x821 << 2);
const IOCTL_EXECUTE: u32 = DEVICE_TYPE | (0x841 << 2);
const FN_NAME_LENGTH: usize = 32;

/// True when the driver service is registered (it may still fail to run).
pub fn installed() -> bool {
    win::hklm_key_exists(r"SYSTEM\CurrentControlSet\Services\PawnIO")
}

/// One loaded module (each module needs its own handle).
pub struct Module {
    handle: Handle,
}

impl Module {
    pub fn load(blob: &[u8]) -> Option<Module> {
        let path = wide(r"\\?\GLOBALROOT\Device\PawnIO");
        let handle = Handle::new(unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        })?;
        let ok = unsafe {
            DeviceIoControl(handle.raw(), IOCTL_LOAD_BINARY, blob.as_ptr().cast(), blob.len() as u32, null_mut(), 0, null_mut(), null_mut())
        } != 0;
        ok.then_some(Module { handle })
    }

    /// Runs one of the module's functions; None when the call fails.
    pub fn execute(&self, name: &str, input: &[u64], out_len: usize) -> Option<Vec<u64>> {
        let mut inbuf = vec![0u8; FN_NAME_LENGTH + input.len() * 8];
        let n = name.len().min(FN_NAME_LENGTH - 1);
        inbuf[..n].copy_from_slice(&name.as_bytes()[..n]);
        for (i, v) in input.iter().enumerate() {
            inbuf[FN_NAME_LENGTH + i * 8..FN_NAME_LENGTH + i * 8 + 8].copy_from_slice(&v.to_le_bytes());
        }
        let mut out = vec![0u64; out_len];
        let mut read = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                self.handle.raw(),
                IOCTL_EXECUTE,
                inbuf.as_ptr().cast(),
                inbuf.len() as u32,
                out.as_mut_ptr().cast(),
                (out_len * 8) as u32,
                &mut read,
                null_mut(),
            )
        } != 0;
        if !ok || (read as usize) < out_len * 8 {
            return None;
        }
        Some(out)
    }

    pub fn read_msr(&self, msr: u32) -> Option<u64> {
        self.execute("ioctl_read_msr", &[msr as u64], 1).map(|o| o[0])
    }

    pub fn read_smn(&self, offset: u32) -> Option<u32> {
        self.execute("ioctl_read_smn", &[offset as u64], 1).map(|o| o[0] as u32)
    }
}

/// The "\BaseNamedObjects\Access_PCI" mutex other monitoring tools take around PCI config accesses
/// (SMN reads go through PCI config space): taken for each batch of SMN reads.
pub struct PciMutex(Option<Handle>);

impl PciMutex {
    pub fn open() -> PciMutex {
        let name = wide("Global\\Access_PCI");
        let mut h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if h.is_null() {
            h = unsafe { OpenMutexW(SYNCHRONIZE, 0, name.as_ptr()) };
        }
        PciMutex(Handle::new(h))
    }

    /// Runs `f` while holding the mutex; None if it couldn't be taken within 10 ms.
    pub fn with<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        let Some(h) = &self.0 else { return Some(f()) };
        let r = unsafe { WaitForSingleObject(h.raw(), 10) };
        if r != WAIT_OBJECT_0 && r != WAIT_ABANDONED {
            return None;
        }
        let v = f();
        unsafe { ReleaseMutex(h.raw()) };
        Some(v)
    }
}
