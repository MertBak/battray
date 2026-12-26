use crate::diagnostics::{self, IoOutcome, ProbeKey};
use std::cell::{RefCell, UnsafeCell};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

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

thread_local! {
    static POLL_STOP: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

pub fn set_poll_stop(stop: Arc<AtomicBool>) {
    POLL_STOP.with(|slot| *slot.borrow_mut() = Some(stop));
}

pub fn poll_stopped() -> bool {
    POLL_STOP.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|stop| stop.load(Ordering::Relaxed))
    })
}

/// Sleep for up to `ms` milliseconds, returning `false` early if polling has been stopped.
pub fn sleep_for_poll(ms: u64) -> bool {
    if poll_stopped() {
        return false;
    }
    let started = Instant::now();
    let total = std::time::Duration::from_millis(ms);
    loop {
        if poll_stopped() {
            return false;
        }
        let elapsed = started.elapsed();
        if elapsed >= total {
            return true;
        }
        let step = (total - elapsed).min(std::time::Duration::from_millis(20));
        std::thread::sleep(step);
    }
}

fn wait_for_poll_io(event: HANDLE, timeout_ms: u32) -> u32 {
    POLL_STOP.with(|slot| {
        let slot = slot.borrow();
        let Some(stop) = slot.as_ref() else {
            return unsafe { WaitForSingleObject(event, timeout_ms) };
        };
        let started = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) {
                return WAIT_TIMEOUT;
            }
            let remaining = timeout_ms.saturating_sub(started.elapsed().as_millis() as u32);
            let wait = unsafe { WaitForSingleObject(event, remaining.min(50)) };
            if wait != WAIT_TIMEOUT || remaining <= 50 {
                return wait;
            }
        }
    })
}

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

    fn metadata_handle(path: &[u16]) -> HANDLE {
        unsafe {
            CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        }
    }

    pub fn open_feature(path: &[u16]) -> Option<Self> {
        if poll_stopped() {
            return None;
        }
        Self::opened(path, Self::metadata_handle(path))
    }

    pub fn open_metadata(path: &[u16]) -> Option<Self> {
        let raw = Self::metadata_handle(path);
        (raw != INVALID_HANDLE_VALUE).then_some(Self { raw, probe: None })
    }

    pub fn open_read(path: &[u16], overlapped: bool) -> Option<Self> {
        if poll_stopped() {
            return None;
        }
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
        if poll_stopped() {
            return None;
        }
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

    pub fn preparsed_data(&self) -> Option<isize> {
        let mut data = 0;
        (unsafe { HidD_GetPreparsedData(self.raw, &mut data) } != 0).then_some(data)
    }

    pub fn set_feature(&self, buf: &[u8]) -> bool {
        if poll_stopped() {
            return false;
        }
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
        if poll_stopped() {
            return false;
        }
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
        if poll_stopped() {
            return false;
        }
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
        if poll_stopped() {
            return false;
        }
        let result = PendingIo::new(data.to_vec()).and_then(|request| {
            let immediate = unsafe {
                WriteFile(
                    self.raw,
                    request.buffer.as_ptr(),
                    request.buffer.len() as u32,
                    null_mut(),
                    request.overlapped.get(),
                ) != 0
            };
            request.complete(self.raw, immediate, timeout_ms)
        });
        let outcome = match result {
            Ok((_, len)) if len == data.len() => IoOutcome::Write,
            Ok(_) => IoOutcome::Error,
            Err(outcome) => outcome,
        };
        let written = matches!(outcome, IoOutcome::Write);
        self.record_io(outcome);
        written
    }

    pub fn read_event(&self, buf: &mut [u8], timeout_ms: u32) -> Option<usize> {
        match self.read_result(buf, timeout_ms) {
            Ok(len) => Some(len),
            Err(IoOutcome::Timeout) => Some(0),
            Err(_) => None,
        }
    }

    pub fn read_overlapped(&self, buf: &mut [u8], timeout_ms: u32) -> Option<usize> {
        self.read_result(buf, timeout_ms).ok()
    }

    fn read_result(&self, buf: &mut [u8], timeout_ms: u32) -> Result<usize, IoOutcome> {
        if poll_stopped() {
            return Err(IoOutcome::Error);
        }
        let result = PendingIo::new(vec![0; buf.len()]).and_then(|request| {
            let immediate = unsafe {
                ReadFile(
                    self.raw,
                    request.buffer_ptr,
                    request.buffer.len() as u32,
                    null_mut(),
                    request.overlapped.get(),
                ) != 0
            };
            request.complete(self.raw, immediate, timeout_ms)
        });
        match result {
            Ok((request, len)) if len > 0 && len <= buf.len() => {
                buf[..len].copy_from_slice(&request.buffer[..len]);
                self.record_io(IoOutcome::Read);
                Ok(len)
            }
            result => {
                let outcome = result.err().unwrap_or(IoOutcome::Error);
                self.record_io(outcome);
                Err(outcome)
            }
        }
    }
}

const MAX_HID_REQUESTS: usize = 32;
static HID_REQUESTS: AtomicUsize = AtomicUsize::new(0);

struct PendingIo {
    overlapped: UnsafeCell<OVERLAPPED>,
    buffer: Vec<u8>,
    buffer_ptr: *mut u8,
    event: HANDLE,
}

impl PendingIo {
    fn new(mut buffer: Vec<u8>) -> Result<Box<Self>, IoOutcome> {
        let mut active = HID_REQUESTS.load(Ordering::Relaxed);
        loop {
            if active >= MAX_HID_REQUESTS {
                return Err(IoOutcome::Error);
            }
            match HID_REQUESTS.compare_exchange_weak(
                active,
                active + 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(observed) => active = observed,
            }
        }
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        let mut overlapped: OVERLAPPED = unsafe { zeroed() };
        overlapped.hEvent = event;
        let request = Box::new(Self {
            overlapped: UnsafeCell::new(overlapped),
            buffer_ptr: buffer.as_mut_ptr(),
            buffer,
            event,
        });
        if event.is_null() {
            return Err(IoOutcome::Error);
        }
        Ok(request)
    }

    fn complete(
        self: Box<Self>,
        device: HANDLE,
        immediate: bool,
        timeout_ms: u32,
    ) -> Result<(Box<Self>, usize), IoOutcome> {
        unsafe {
            if !immediate {
                if GetLastError() != ERROR_IO_PENDING {
                    return Err(IoOutcome::Error);
                }
                let wait = wait_for_poll_io(self.event, timeout_ms);
                if wait != WAIT_OBJECT_0 {
                    CancelIoEx(device, self.overlapped.get());
                    if WaitForSingleObject(self.event, 25) != WAIT_OBJECT_0 {
                        self.reap_when_signaled();
                        return Err(IoOutcome::Error);
                    }
                    return Err(if wait == WAIT_TIMEOUT {
                        IoOutcome::Timeout
                    } else {
                        IoOutcome::Error
                    });
                }
            }
            let mut transferred = 0;
            if GetOverlappedResult(device, self.overlapped.get(), &mut transferred, 0) == 0 {
                return Err(IoOutcome::Error);
            }
            Ok((self, transferred as usize))
        }
    }

    fn reap_when_signaled(self: Box<Self>) {
        // A driver may still access the allocation after cancellation. Keep it
        // alive until the request's private event signals completion.
        let event = self.event as usize;
        let request = Box::into_raw(self) as usize;
        let _ = std::thread::Builder::new()
            .name("battray-hid-cancel".into())
            .spawn(move || unsafe {
                if WaitForSingleObject(event as HANDLE, u32::MAX) == WAIT_OBJECT_0 {
                    drop(Box::from_raw(request as *mut Self));
                }
            });
        // Thread-creation failure deliberately retains the allocation and its
        // reservation. The cap also bounds requests from unresponsive drivers.
    }
}

impl Drop for PendingIo {
    fn drop(&mut self) {
        if !self.event.is_null() {
            unsafe { CloseHandle(self.event) };
        }
        HID_REQUESTS.fetch_sub(1, Ordering::Relaxed);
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

#[cfg(test)]
mod poll_stop_tests {
    use super::*;

    #[test]
    fn cancellation_is_thread_local_and_interrupts_pending_waits() {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = std::thread::spawn(move || {
            set_poll_stop(worker_stop);
            let event = unsafe { CreateEventW(null(), 1, 0, null()) };
            assert!(!event.is_null());
            let started = Instant::now();
            let result = wait_for_poll_io(event, 5000);
            unsafe { CloseHandle(event) };
            assert_eq!(result, WAIT_TIMEOUT);
            assert!(started.elapsed() < std::time::Duration::from_secs(2));
            assert!(poll_stopped());
        });
        stop.store(true, Ordering::Relaxed);
        worker.join().unwrap();
        assert!(!poll_stopped());
    }
}
