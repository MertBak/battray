use crate::diagnostics::{self, IoOutcome, ProbeKey};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    SetupDiGetDevicePropertyW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HidD_FlushQueue, HidD_FreePreparsedData, HidD_GetAttributes,
    HidD_GetFeature, HidD_GetHidGuid, HidD_GetInputReport, HidD_GetPreparsedData,
    HidD_GetProductString, HidD_SetFeature, HidP_GetCaps,
};
use windows_sys::Win32::Devices::Properties::DEVPKEY_Device_ContainerId;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile,
    WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::core::GUID;

#[derive(Debug, Clone)]
pub struct HidDeviceEntry {
    pub path: Vec<u16>, // null-terminated UTF-16
    pub path_str: String,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input_len: u16,
    pub output_len: u16,
    pub feature_len: u16,
    pub product: String,
    pub container_id: Option<String>,
}

impl HidDeviceEntry {
    pub fn physical_key(&self) -> &str {
        self.container_id.as_deref().unwrap_or(&self.path_str)
    }

    pub fn stable_id(&self, model_id: String) -> String {
        format!("{model_id}@{:016x}", physical_id_hash(self.physical_key()))
    }
}

pub fn physical_id_hash(key: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in key.bytes() {
        hash = (hash ^ u64::from(byte.to_ascii_lowercase())).wrapping_mul(0x100000001b3);
    }
    hash
}

pub fn guid_to_string(g: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

fn wide_buf_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

pub fn enumerate_hid_devices() -> Vec<HidDeviceEntry> {
    let mut results = Vec::new();
    unsafe {
        let mut hid_guid: GUID = zeroed();
        HidD_GetHidGuid(&mut hid_guid);

        let dev_info = SetupDiGetClassDevsW(
            &hid_guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == -1isize {
            return results;
        }

        let mut idx = 0u32;
        loop {
            let mut iface_data: SP_DEVICE_INTERFACE_DATA = zeroed();
            iface_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(dev_info, null(), &hid_guid, idx, &mut iface_data) == 0 {
                break;
            }
            idx += 1;

            let mut req_size = 0u32;
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                null_mut(),
                0,
                &mut req_size,
                null_mut(),
            );
            if req_size < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
                continue;
            }

            let mut raw = vec![0u32; (req_size as usize).div_ceil(size_of::<u32>())];
            let detail = raw.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;

            let mut dev_node: SP_DEVINFO_DATA = zeroed();
            dev_node.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;

            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                detail,
                req_size,
                null_mut(),
                &mut dev_node,
            ) == 0
            {
                continue;
            }

            // Extract UTF-16 path starting at offset 4 (after cbSize: u32)
            let path_ptr = (raw.as_ptr() as *const u8).add(4) as *const u16;
            let max_chars = (req_size as usize - 4) / 2;
            let mut path = Vec::with_capacity(max_chars);
            for i in 0..max_chars {
                let ch = *path_ptr.add(i);
                path.push(ch);
                if ch == 0 {
                    break;
                }
            }
            if path.last().copied() != Some(0) {
                path.push(0);
            }
            let path_str = wide_buf_to_string(&path);

            // Open with desired_access = 0 (metadata query only - never blocked by exclusive mice/kbd locks!)
            let handle = CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE {
                continue;
            }

            let mut attrs: HIDD_ATTRIBUTES = zeroed();
            attrs.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
            let ok_attr = HidD_GetAttributes(handle, &mut attrs) != 0;

            let mut caps: HIDP_CAPS = zeroed();
            let mut ppd: isize = 0;
            if HidD_GetPreparsedData(handle, &mut ppd) != 0 {
                HidP_GetCaps(ppd, &mut caps);
                HidD_FreePreparsedData(ppd);
            }

            let mut pbuf = [0u16; 128];
            let product = if HidD_GetProductString(
                handle,
                pbuf.as_mut_ptr() as *mut c_void,
                (pbuf.len() * 2) as u32,
            ) != 0
            {
                wide_buf_to_string(&pbuf)
            } else {
                String::new()
            };

            CloseHandle(handle);

            if !ok_attr {
                continue;
            }

            // Read ContainerId from SP_DEVINFO_DATA for deduplication with Bluetooth PnP
            let mut cid_guid: GUID = zeroed();
            let mut prop_type = 0u32;
            let mut needed = 0u32;
            let container_id = if SetupDiGetDevicePropertyW(
                dev_info,
                &dev_node,
                &DEVPKEY_Device_ContainerId,
                &mut prop_type,
                (&mut cid_guid as *mut GUID) as *mut u8,
                size_of::<GUID>() as u32,
                &mut needed,
                0,
            ) != 0
            {
                Some(guid_to_string(&cid_guid))
            } else {
                None
            };

            results.push(HidDeviceEntry {
                path,
                path_str,
                vid: attrs.VendorID,
                pid: attrs.ProductID,
                usage_page: caps.UsagePage,
                usage: caps.Usage,
                input_len: caps.InputReportByteLength,
                output_len: caps.OutputReportByteLength,
                feature_len: caps.FeatureReportByteLength,
                product,
                container_id,
            });
        }

        SetupDiDestroyDeviceInfoList(dev_info);
    }
    results
}

pub struct HidHandle {
    raw: HANDLE,
    probe: Option<ProbeKey>,
}

impl HidHandle {
    fn opened(path: &[u16], raw: HANDLE) -> Option<Self> {
        let success = raw != INVALID_HANDLE_VALUE;
        let probe = diagnostics::opened(path, success);
        success.then(|| Self { raw, probe })
    }

    fn record_io(&self, outcome: IoOutcome) {
        diagnostics::io(self.probe, outcome);
    }

    pub fn open_feature(path: &[u16]) -> Option<Self> {
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        Self::opened(path, h)
    }

    pub fn open_read(path: &[u16], overlapped: bool) -> Option<Self> {
        let flags = if overlapped { FILE_FLAG_OVERLAPPED } else { 0 };
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                flags,
                null_mut(),
            )
        };
        Self::opened(path, h)
    }

    pub fn open_rw_overlapped(path: &[u16]) -> Option<Self> {
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        Self::opened(path, h)
    }

    pub fn set_feature(&self, buf: &[u8]) -> bool {
        let ok = unsafe {
            HidD_SetFeature(self.raw, buf.as_ptr() as *const c_void, buf.len() as u32) != 0
        };
        self.record_io(if ok {
            IoOutcome::Write
        } else {
            IoOutcome::Error
        });
        ok
    }

    pub fn get_feature(&self, buf: &mut [u8]) -> bool {
        let ok = unsafe {
            HidD_GetFeature(self.raw, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) != 0
        };
        self.record_io(if ok {
            IoOutcome::Read
        } else {
            IoOutcome::Error
        });
        ok
    }

    pub fn get_input_report(&self, buf: &mut [u8]) -> bool {
        let ok = unsafe {
            HidD_GetInputReport(self.raw, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) != 0
        };
        self.record_io(if ok {
            IoOutcome::Read
        } else {
            IoOutcome::Error
        });
        ok
    }

    pub fn flush_queue(&self) -> bool {
        unsafe { HidD_FlushQueue(self.raw) != 0 }
    }

    pub fn write_overlapped(&self, data: &[u8], timeout_ms: u32) -> bool {
        unsafe {
            let ev = CreateEventW(null(), 1, 0, null());
            if ev.is_null() {
                self.record_io(IoOutcome::Error);
                return false;
            }
            let mut ov: OVERLAPPED = zeroed();
            ov.hEvent = ev;
            let mut written = 0u32;
            let mut ok = WriteFile(
                self.raw,
                data.as_ptr(),
                data.len() as u32,
                &mut written,
                &mut ov,
            ) != 0;
            let mut timed_out = false;
            if !ok && GetLastError() == ERROR_IO_PENDING {
                let wait = WaitForSingleObject(ev, timeout_ms);
                if wait == WAIT_OBJECT_0 {
                    ok = GetOverlappedResult(self.raw, &ov, &mut written, 0) != 0;
                } else {
                    timed_out = wait == WAIT_TIMEOUT;
                    CancelIoEx(self.raw, &ov);
                    let mut canceled = 0u32;
                    let _ = GetOverlappedResult(self.raw, &ov, &mut canceled, 1);
                }
            }
            CloseHandle(ev);
            self.record_io(if ok {
                IoOutcome::Write
            } else if timed_out {
                IoOutcome::Timeout
            } else {
                IoOutcome::Error
            });
            ok
        }
    }

    pub fn read_overlapped(&self, buf: &mut [u8], timeout_ms: u32) -> Option<usize> {
        unsafe {
            let ev = CreateEventW(null(), 1, 0, null());
            if ev.is_null() {
                self.record_io(IoOutcome::Error);
                return None;
            }
            let mut ov: OVERLAPPED = zeroed();
            ov.hEvent = ev;
            let mut read = 0u32;
            let mut ok = ReadFile(
                self.raw,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut read,
                &mut ov,
            ) != 0;
            let mut timed_out = false;
            if !ok && GetLastError() == ERROR_IO_PENDING {
                let wait = WaitForSingleObject(ev, timeout_ms);
                if wait == WAIT_OBJECT_0 {
                    ok = GetOverlappedResult(self.raw, &ov, &mut read, 0) != 0;
                } else {
                    timed_out = wait == WAIT_TIMEOUT;
                    CancelIoEx(self.raw, &ov);
                    let mut canceled = 0u32;
                    let _ = GetOverlappedResult(self.raw, &ov, &mut canceled, 1);
                }
            }
            CloseHandle(ev);
            self.record_io(if ok && read > 0 {
                IoOutcome::Read
            } else if timed_out {
                IoOutcome::Timeout
            } else {
                IoOutcome::Error
            });
            if ok && read > 0 {
                Some(read as usize)
            } else {
                None
            }
        }
    }
}

impl Drop for HidHandle {
    fn drop(&mut self) {
        if !self.raw.is_null() && self.raw != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.raw);
            }
        }
    }
}
