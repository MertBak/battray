//! Taskbar Widgets Protocol v1 (`HKCU\Software\TaskbarWidgets\v1`).
//!
//! Pure layout logic plus a dedicated background coordinator that registers
//! `mertbak.battray`, watches registry/process changes, and performs leader
//! space measurements via UI Automation off the UI thread.
//!
//! Spec: <https://github.com/Tsprnay/taskbar-widgets-protocol/blob/main/SPEC.md>

use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::io;
use std::mem::{size_of, transmute_copy, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, FILETIME, GetLastError,
    HANDLE, HWND, RECT, STILL_ACTIVE, SysAllocString, SysFreeString, SysStringLen, WAIT_OBJECT_0,
    WAIT_TIMEOUT, WIN32_ERROR,
};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFO, MONITORINFOEXW,
    MonitorFromWindow,
};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, REG_OPTION_NON_VOLATILE, REG_QWORD, REG_ROUTINE_FLAGS, REG_VALUE_TYPE,
    RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_QWORD, RegCloseKey, RegCreateKeyExW,
    RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegGetValueW, RegNotifyChangeKeyValue,
    RegOpenKeyExW, RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess, GetProcessTimes,
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, SetEvent,
    WaitForMultipleObjects,
};
use windows_sys::Win32::UI::Accessibility::{
    CUIAutomation8, TreeScope_Descendants, UIA_AutomationIdPropertyId,
    UIA_BoundingRectanglePropertyId, UIA_ClassNamePropertyId,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GW_CHILD, GW_HWNDNEXT, GW_OWNER, GWL_EXSTYLE, GetTopWindow, GetWindow,
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    PostMessageW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows_sys::core::{BSTR, GUID, HRESULT};

use crate::taskbar_bar::WM_APP_BAR_PROTOCOL;
use crate::to_wide;

/// BatTray's Taskbar Widgets Protocol v1 identifier.
pub const WIDGET_ID: &str = "mertbak.battray";

/// Registry root under `HKEY_CURRENT_USER`.
pub const ROOT: &str = r"Software\TaskbarWidgets\v1";

/// Longest valid widget id, in bytes.
pub const MAX_ID_LEN: usize = 64;

/// `REG_NOTIFY_THREAD_AGNOSTIC` (Windows 8+).
const REG_NOTIFY_THREAD_AGNOSTIC: u32 = 0x1000_0000;

/// Maximum objects accepted by `WaitForMultipleObjects`.
const MAX_WAIT: usize = 64;

/// How long the leader goes without measuring when nothing appears to change.
const LEADER_REFRESH: Duration = Duration::from_secs(30);

/// Settle re-measure delay after Explorer animates taskbar buttons.
const LEADER_SETTLE: Duration = Duration::from_secs(1);

/// Non-leader tray refresh cadence when only UI Automation finds `SystemTrayIcon`.
const TRAY_REFRESH: Duration = Duration::from_secs(5);

/// Retry delay after a failed UI Automation lookup on a non-leader monitor.
const TRAY_RETRY: Duration = Duration::from_secs(1);

// ---------------------------------------------------------------------------
// Pure layout implementation (SPEC.md sections 3.1, 4.1, 4.2, 6)
// ---------------------------------------------------------------------------

pub mod layout {
    use super::MAX_ID_LEN;

    /// Logical pixels between neighbours and between outer widgets and neighbours.
    pub const GAP: u32 = 4;
    /// Maximum `Want` width a widget can publish.
    pub const MAX_WIDTH: u32 = 600;
    /// Live widgets past this count on one monitor are ignored.
    pub const MAX_LIVE: usize = 64;

    /// Whether `id` matches `^[a-z0-9-]+\.[a-z0-9-]+$` and is at most 64 bytes.
    pub fn is_valid_id(id: &str) -> bool {
        let valid_part = |p: &str| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        match id.split_once('.') {
            Some((author, name)) => {
                id.len() <= MAX_ID_LEN && valid_part(author) && valid_part(name)
            }
            None => false,
        }
    }

    /// Normalizes a monitor device path (or GDI device name) into a protocol registry key name.
    pub fn monitor_key(path: &str) -> String {
        let path = path
            .strip_prefix(r"\\?\")
            .or_else(|| path.strip_prefix(r"\\.\"))
            .unwrap_or(path);
        path.encode_utf16()
            .take(255)
            .map(|u| match u {
                0x5C => '#',
                0x20..=0x7E => (u as u8).to_ascii_lowercase() as char,
                _ => '_',
            })
            .collect()
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Input {
        pub order: Vec<String>,
        pub widgets: Vec<Entry>,
        pub spaces: Vec<(String, u32)>,
        pub reserved: Vec<(String, u32)>,
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Entry {
        pub id: String,
        pub alive: bool,
        pub hidden: Option<u32>,
        pub monitors: Vec<Record>,
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Record {
        pub monitor: String,
        pub want: Option<u32>,
        pub min: Option<u32>,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Slot {
        pub id: String,
        /// Logical pixels from the tray's left edge to the widget's right edge.
        pub offset: u32,
        pub width: u32,
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Layout {
        pub live: Vec<String>,
        pub leader: Option<String>,
        pub slots: Option<Vec<Slot>>,
        pub squeezed: Vec<String>,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Place {
        /// No `Space` yet: fall back to BatTray's own placement.
        Unknown,
        /// Hidden by user, squeezed out, or not registered on this monitor.
        Hidden,
        At(Slot),
    }

    impl Layout {
        pub fn place(&self, id: &str) -> Place {
            if !self.live.iter().any(|l| l == id) {
                return Place::Hidden;
            }
            match &self.slots {
                None => Place::Unknown,
                Some(slots) => slots
                    .iter()
                    .find(|s| s.id == id)
                    .cloned()
                    .map_or(Place::Hidden, Place::At),
            }
        }

        pub fn is_leader(&self, id: &str) -> bool {
            self.leader.as_deref() == Some(id)
        }
    }

    #[derive(Clone, Copy)]
    struct Size<'a> {
        id: &'a str,
        want: u32,
        min: u32,
    }

    pub fn compute(input: &Input, monitor: &str) -> Layout {
        let live = live_widgets(input, monitor);
        let mut layout = Layout {
            live: live.iter().map(|s| s.id.to_string()).collect(),
            leader: live.first().map(|s| s.id.to_string()),
            ..Layout::default()
        };
        let Some(space) = input.spaces.iter().find(|(m, _)| m == monitor).map(|s| s.1) else {
            return layout;
        };
        let reserved = input
            .reserved
            .iter()
            .find(|(m, _)| m == monitor)
            .map_or(0, |r| r.1);
        let free = space.saturating_sub(reserved);
        let mut n = live.len();
        let widths = loop {
            if let Some(w) = fit(&live[..n], free) {
                break w;
            }
            n -= 1;
        };
        let mut offset = reserved.saturating_add(GAP);
        let mut slots = Vec::with_capacity(n);
        for (s, width) in live.iter().zip(widths) {
            slots.push(Slot {
                id: s.id.to_string(),
                offset,
                width,
            });
            offset += width + GAP;
        }
        layout.slots = Some(slots);
        layout.squeezed = live[n..].iter().map(|s| s.id.to_string()).collect();
        layout
    }

    fn live_widgets<'a>(input: &'a Input, monitor: &str) -> Vec<Size<'a>> {
        let size = |e: &'a Entry| -> Option<Size<'a>> {
            if !e.alive || e.hidden == Some(1) || !is_valid_id(&e.id) {
                return None;
            }
            let r = e.monitors.iter().find(|r| r.monitor == monitor)?;
            let want = r.want?.min(MAX_WIDTH);
            if want == 0 {
                return None;
            }
            let min = r.min.unwrap_or(want).clamp(1, want);
            Some(Size {
                id: &e.id,
                want,
                min,
            })
        };
        let entry = |id: &str| input.widgets.iter().find(|e| e.id == id);

        let mut out: Vec<Size> = Vec::new();
        for (i, id) in input.order.iter().enumerate() {
            if input.order[..i].contains(id) {
                continue;
            }
            if let Some(s) = entry(id).and_then(size) {
                out.push(s);
            }
        }
        let mut rest: Vec<Size> = input
            .widgets
            .iter()
            .filter(|e| !input.order.contains(&e.id))
            .filter_map(size)
            .collect();
        rest.sort_by(|a, b| a.id.as_bytes().cmp(b.id.as_bytes()));
        rest.dedup_by(|a, b| a.id == b.id);
        out.extend(rest);
        out.truncate(MAX_LIVE);
        out
    }

    fn fit(sizes: &[Size], space: u32) -> Option<Vec<u32>> {
        if sizes.is_empty() {
            return Some(Vec::new());
        }
        let gaps = u64::from(GAP) * (sizes.len() as u64 + 1);
        let avail = u64::from(space).checked_sub(gaps)?;
        let want: u64 = sizes.iter().map(|s| u64::from(s.want)).sum();
        if want <= avail {
            return Some(sizes.iter().map(|s| s.want).collect());
        }
        let min: u64 = sizes.iter().map(|s| u64::from(s.min)).sum();
        if min > avail {
            return None;
        }
        let deficit = want - avail;
        let flex = want - min;
        let mut cuts: Vec<u64> = sizes
            .iter()
            .map(|s| deficit * u64::from(s.want - s.min) / flex)
            .collect();
        let mut rest = deficit - cuts.iter().sum::<u64>();
        for (s, cut) in sizes.iter().zip(cuts.iter_mut()).rev() {
            if rest == 0 {
                break;
            }
            if u64::from(s.want - s.min) > *cut {
                *cut += 1;
                rest -= 1;
            }
        }
        Some(
            sizes
                .iter()
                .zip(cuts)
                .map(|(s, cut)| s.want - cut as u32)
                .collect(),
        )
    }

    /// Physical `(left, right)` x coordinates of `slot` relative to `tray_left`.
    pub fn to_physical(tray_left: i32, dpi: u32, slot: &Slot) -> (i32, i32) {
        let dpi = if dpi == 0 { 96 } else { dpi };
        let px = |d: u32| ((u64::from(d) * u64::from(dpi) + 48) / 96) as i64;
        let tray = i64::from(tray_left);
        let right = tray - px(slot.offset);
        let left = tray - px(slot.offset + slot.width);
        (left as i32, right as i32)
    }

    /// Floors a physical width in pixels to logical pixels (SPEC 7.2 / 7.3).
    pub fn to_logical(physical: i32, dpi: u32) -> u32 {
        let dpi = if dpi == 0 { 96 } else { dpi };
        (i64::from(physical.max(0)) * 96 / i64::from(dpi)) as u32
    }

    /// Ceils a physical widget width to logical pixels, clamped to `1..=MAX_WIDTH`.
    pub fn to_logical_ceil(physical: i32, dpi: u32) -> u32 {
        let dpi = if dpi == 0 { 96 } else { dpi };
        let logical = (i64::from(physical.max(1)) * 96 + i64::from(dpi) - 1) / i64::from(dpi);
        logical.clamp(1, i64::from(MAX_WIDTH)) as u32
    }
}

// ---------------------------------------------------------------------------
// Win32 registry, liveness, monitor naming & leader UIA measurement
// ---------------------------------------------------------------------------

fn wide_to_string(buf: &[u16]) -> String {
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

fn check(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

struct Handle(HANDLE);

unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

struct Key(HKEY);

unsafe impl Send for Key {}

impl Drop for Key {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { RegCloseKey(self.0) };
        }
    }
}

impl Key {
    fn create(parent: HKEY, path: &str) -> io::Result<Key> {
        let mut key = null_mut();
        let path_w = to_wide(path);
        check(unsafe {
            RegCreateKeyExW(
                parent,
                path_w.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                null(),
                &mut key,
                null_mut(),
            )
        })?;
        Ok(Key(key))
    }

    fn open(&self, path: &str) -> Option<Key> {
        let mut key = null_mut();
        let path_w = to_wide(path);
        let status = unsafe { RegOpenKeyExW(self.0, path_w.as_ptr(), 0, KEY_READ, &mut key) };
        (status == ERROR_SUCCESS && !key.is_null()).then(|| Key(key))
    }

    fn get<T: Default>(&self, sub: &str, name: &str, flags: REG_ROUTINE_FLAGS) -> Option<T> {
        let mut value = T::default();
        let mut size = size_of::<T>() as u32;
        let (sub_w, name_w) = (to_wide(sub), to_wide(name));
        let status = unsafe {
            RegGetValueW(
                self.0,
                sub_w.as_ptr(),
                name_w.as_ptr(),
                flags,
                null_mut(),
                (&mut value as *mut T).cast::<c_void>(),
                &mut size,
            )
        };
        (status == ERROR_SUCCESS).then_some(value)
    }

    fn dword(&self, sub: &str, name: &str) -> Option<u32> {
        self.get(sub, name, RRF_RT_REG_DWORD)
    }

    fn qword(&self, sub: &str, name: &str) -> Option<u64> {
        self.get(sub, name, RRF_RT_REG_QWORD)
    }

    fn set<T>(&self, sub: &str, name: &str, kind: REG_VALUE_TYPE, value: T) -> io::Result<()> {
        let (sub_w, name_w) = (to_wide(sub), to_wide(name));
        check(unsafe {
            RegSetKeyValueW(
                self.0,
                sub_w.as_ptr(),
                name_w.as_ptr(),
                kind,
                (&value as *const T).cast::<c_void>(),
                size_of::<T>() as u32,
            )
        })
    }

    fn multi_sz(&self, name: &str) -> Vec<String> {
        let name_w = to_wide(name);
        let mut size = 0u32;
        unsafe {
            if RegGetValueW(
                self.0,
                null(),
                name_w.as_ptr(),
                RRF_RT_REG_MULTI_SZ,
                null_mut(),
                null_mut(),
                &mut size,
            ) != ERROR_SUCCESS
                || size == 0
            {
                return Vec::new();
            }
            let mut buf = vec![0u16; size as usize / 2 + 1];
            let status = RegGetValueW(
                self.0,
                null(),
                name_w.as_ptr(),
                RRF_RT_REG_MULTI_SZ,
                null_mut(),
                buf.as_mut_ptr().cast::<c_void>(),
                &mut size,
            );
            if status != ERROR_SUCCESS {
                return Vec::new();
            }
            buf.truncate(size as usize / 2);
            buf.split(|c| *c == 0)
                .filter(|s| !s.is_empty())
                .map(String::from_utf16_lossy)
                .collect()
        }
    }

    fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut buf = [0u16; 256];
        for i in 0.. {
            let mut len = buf.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    self.0,
                    i,
                    buf.as_mut_ptr(),
                    &mut len,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if status != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        out
    }
}

fn process_started(process: HANDLE) -> Option<u64> {
    let mut t: [FILETIME; 4] = unsafe { zeroed() };
    let [created, exited, kernel, user] = &mut t;
    let ok = unsafe { GetProcessTimes(process, created, exited, kernel, user) } != 0;
    ok.then(|| u64::from(t[0].dwHighDateTime) << 32 | u64::from(t[0].dwLowDateTime))
}

fn check_alive(pid: u32, start: u64, handles: &mut Vec<Handle>) -> bool {
    unsafe {
        let mut h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        let mut wait = true;
        if h.is_null() && GetLastError() == ERROR_ACCESS_DENIED {
            h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            wait = false;
        }
        if h.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let h = Handle(h);
        let mut code = 0u32;
        let running = GetExitCodeProcess(h.0, &mut code) != 0 && code == STILL_ACTIVE as u32;
        if !running || process_started(h.0) != Some(start) {
            return false;
        }
        if wait && pid != GetCurrentProcessId() {
            handles.push(h);
        }
        true
    }
}

/// Resolves the protocol's stable monitor key name from an `HMONITOR`.
pub fn monitor_name(monitor: HMONITOR) -> String {
    if monitor.is_null() {
        return String::new();
    }
    let mut info: MONITORINFOEXW = unsafe { zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe {
        GetMonitorInfoW(
            monitor,
            (&mut info as *mut MONITORINFOEXW).cast::<MONITORINFO>(),
        )
    } == 0
    {
        return String::new();
    }
    let gdi = wide_to_string(&info.szDevice);
    let path = monitor_device_path(&gdi)
        .filter(|p| !p.is_empty())
        .unwrap_or(gdi);
    layout::monitor_key(&path)
}

fn monitor_device_path(gdi: &str) -> Option<String> {
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != 0 {
            return None;
        }
        let mut paths = vec![zeroed::<DISPLAYCONFIG_PATH_INFO>(); np as usize];
        let mut modes = vec![zeroed::<DISPLAYCONFIG_MODE_INFO>(); nm as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            null_mut(),
        ) != 0
        {
            return None;
        }
        for p in paths.iter().take(np as usize) {
            let mut src: DISPLAYCONFIG_SOURCE_DEVICE_NAME = zeroed();
            src.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: p.sourceInfo.adapterId,
                id: p.sourceInfo.id,
            };
            if DisplayConfigGetDeviceInfo(&mut src.header) != 0
                || wide_to_string(&src.viewGdiDeviceName) != gdi
            {
                continue;
            }
            let mut dst: DISPLAYCONFIG_TARGET_DEVICE_NAME = zeroed();
            dst.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: p.targetInfo.adapterId,
                id: p.targetInfo.id,
            };
            if DisplayConfigGetDeviceInfo(&mut dst.header) == 0 {
                return Some(wide_to_string(&dst.monitorDevicePath));
            }
        }
        None
    }
}

struct Snapshot {
    input: layout::Input,
    processes: Vec<Handle>,
    pids: Vec<u32>,
}

impl Snapshot {
    fn layout(&self, monitor: &str) -> layout::Layout {
        layout::compute(&self.input, monitor)
    }
}

fn read_registry(root: &Key) -> Snapshot {
    let mut input = layout::Input {
        order: root.multi_sz("Order"),
        ..layout::Input::default()
    };
    let mut processes = Vec::new();
    let mut pids = Vec::new();
    if let Some(widgets) = root.open("Widgets") {
        for id in widgets.subkeys() {
            if !layout::is_valid_id(&id) {
                continue;
            }
            let Some(w) = widgets.open(&id) else {
                continue;
            };
            let pid = w.dword("", "Pid");
            let alive = match (pid, w.qword("", "Started")) {
                (Some(pid), Some(start)) => check_alive(pid, start, &mut processes),
                _ => false,
            };
            if alive {
                pids.extend(pid);
            }
            let monitors = w.open("Monitors").map_or_else(Vec::new, |m| {
                m.subkeys()
                    .into_iter()
                    .map(|name| layout::Record {
                        want: m.dword(&name, "Want"),
                        min: m.dword(&name, "Min"),
                        monitor: name,
                    })
                    .collect()
            });
            input.widgets.push(layout::Entry {
                id,
                alive,
                hidden: w.dword("", "Hidden"),
                monitors,
            });
        }
    }
    if let Some(monitors) = root.open("Monitors") {
        for name in monitors.subkeys() {
            if let Some(reserved) = monitors.dword(&name, "Reserved") {
                input.reserved.push((name.clone(), reserved));
            }
            if let Some(space) = monitors.dword(&name, "Space") {
                input.spaces.push((name, space));
            }
        }
    }
    Snapshot {
        input,
        processes,
        pids,
    }
}

fn open_widget_keys(id: &str) -> io::Result<(Key, Key)> {
    let root = Key::create(HKEY_CURRENT_USER, ROOT)?;
    let key = Key::create(root.0, &format!(r"Widgets\{id}"))?;
    Ok((root, key))
}

fn announce_pid(key: &Key, start: u64) -> io::Result<()> {
    key.set("", "Started", REG_QWORD, start)?;
    key.set("", "Pid", REG_DWORD, unsafe { GetCurrentProcessId() })
}

fn write_width(key: &Key, monitor: &str, want: u32, min: u32) -> io::Result<()> {
    let sub = format!(r"Monitors\{monitor}");
    if key.dword(&sub, "Want") == Some(want) && key.dword(&sub, "Min") == Some(min) {
        return Ok(());
    }
    key.set(&sub, "Min", REG_DWORD, min)?;
    key.set(&sub, "Want", REG_DWORD, want)
}

fn write_space(root: &Key, monitor: &str, space: u32, reserved: u32) -> io::Result<bool> {
    let sub = format!(r"Monitors\{monitor}");
    let mut changed = false;
    for (name, value) in [("Reserved", reserved), ("Space", space)] {
        if root.dword(&sub, name) != Some(value) {
            root.set(&sub, name, REG_DWORD, value)?;
            changed = true;
        }
    }
    Ok(changed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Measure {
    tray_left: i32,
    space: u32,
    reserved: u32,
}

fn taskbar_dpi(hwnd: HWND) -> u32 {
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        dpi => dpi,
    }
}

fn taskbar_tray_left(hwnd: HWND) -> Option<i32> {
    let cls = to_wide("TrayNotifyWnd");
    let tray = unsafe { FindWindowExW(hwnd, null_mut(), cls.as_ptr(), null()) };
    if tray.is_null() || unsafe { IsWindowVisible(tray) } == 0 {
        return None;
    }
    let mut r: RECT = unsafe { zeroed() };
    (unsafe { GetWindowRect(tray, &mut r) } != 0).then_some(r.left)
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut v = 0u32;
    let r = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut v).cast(), 4) };
    r == 0 && v != 0
}

fn mix(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^ (x >> 33)
}

fn rect_bits(r: &RECT) -> u64 {
    let lr = u64::from(r.left as u32) << 32 | u64::from(r.right as u32);
    let tb = u64::from(r.top as u32) << 32 | u64::from(r.bottom as u32);
    lr ^ mix(tb)
}

fn measure_reserved(bar: HWND, tray: i32, dpi: u32, live_pids: &[u32]) -> u32 {
    let px = |d: i32| (d * dpi as i32 + 48) / 96;
    let explorer = window_pid(bar);
    let mut b: RECT = unsafe { zeroed() };
    unsafe { GetWindowRect(bar, &mut b) };
    let mut foreign = Vec::new();
    let mut consider = |w: HWND| {
        let pid = window_pid(w);
        let mut r: RECT = unsafe { zeroed() };
        if pid == explorer
            || live_pids.contains(&pid)
            || unsafe { IsWindowVisible(w) } == 0
            || unsafe { GetWindowRect(w, &mut r) } == 0
        {
            return;
        }
        let inside =
            r.left >= b.left && r.right <= b.right && r.top >= b.top && r.bottom <= b.bottom;
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        if inside
            && width >= px(8)
            && height >= px(8)
            && width <= (b.right - b.left) / 3
            && !is_cloaked(w)
        {
            foreign.push(r);
        }
    };
    unsafe {
        let mut w = GetWindow(bar, GW_CHILD);
        while !w.is_null() {
            consider(w);
            w = GetWindow(w, GW_HWNDNEXT);
        }
        let mut w = GetTopWindow(null_mut());
        for _ in 0..1000 {
            if w.is_null() || GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST == 0 {
                break;
            }
            consider(w);
            w = GetWindow(w, GW_HWNDNEXT);
        }
    }
    let mut edge = tray;
    while let Some(left) = foreign
        .iter()
        .filter(|r| r.left < edge && (r.right - edge).abs() <= px(12))
        .map(|r| r.left)
        .min()
    {
        edge = left;
    }
    layout::to_logical(tray - edge, dpi)
}

fn taskbar_fingerprint(bar: HWND, snapshot: &Snapshot) -> u64 {
    let mut b: RECT = unsafe { zeroed() };
    unsafe { GetWindowRect(bar, &mut b) };
    let tray = taskbar_tray_left(bar).or_else(|| uia::tray_rect(bar).map(|r| r.left));
    let mut h = mix(bar as u64);
    for v in [
        rect_bits(&b),
        u64::from(taskbar_dpi(bar)),
        tray.map_or(u64::MAX, |t| u64::from(t as u32)),
    ] {
        h = mix(h ^ v);
    }
    for &pid in &snapshot.pids {
        h = h.wrapping_add(mix(u64::from(pid) | 1 << 40));
    }
    let explorer = window_pid(bar);
    let mut each = |w: HWND, child: bool| {
        if unsafe { IsWindowVisible(w) } == 0 {
            return;
        }
        let ex = unsafe { GetWindowLongW(w, GWL_EXSTYLE) } as u32;
        let mut one = mix(w as u64 ^ u64::from(is_cloaked(w)) << 63);
        let mut counts = false;
        if child || ex & WS_EX_TOPMOST != 0 {
            let pid = window_pid(w);
            let mut r: RECT = unsafe { zeroed() };
            unsafe { GetWindowRect(w, &mut r) };
            let inside =
                r.left >= b.left && r.right <= b.right && r.top >= b.top && r.bottom <= b.bottom;
            if inside && pid != explorer && !snapshot.pids.contains(&pid) {
                one = mix(one ^ rect_bits(&r));
                counts = true;
            }
        }
        if !child
            && ex & WS_EX_TOOLWINDOW == 0
            && (unsafe { GetWindow(w, GW_OWNER) }.is_null() || ex & WS_EX_APPWINDOW != 0)
        {
            let monitor = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONULL) };
            one = mix(one ^ monitor as u64);
            counts = true;
        }
        if counts {
            h = h.wrapping_add(one);
        }
    };
    unsafe {
        let mut w = GetWindow(bar, GW_CHILD);
        while !w.is_null() {
            each(w, true);
            w = GetWindow(w, GW_HWNDNEXT);
        }
        let mut w = GetTopWindow(null_mut());
        for _ in 0..10_000 {
            if w.is_null() {
                break;
            }
            each(w, false);
            w = GetWindow(w, GW_HWNDNEXT);
        }
    }
    h
}

fn measure_taskbar(bar: HWND, snapshot: &Snapshot) -> Option<Measure> {
    let parts = uia::parts(bar)?;
    let mut rc: RECT = unsafe { zeroed() };
    unsafe { GetWindowRect(bar, &mut rc) };
    let dpi = taskbar_dpi(bar);
    let tray_left = taskbar_tray_left(bar)
        .or_else(|| parts.iter().filter(|p| p.tray).map(|p| p.rect.left).min())
        .unwrap_or(rc.right - (8 * dpi as i32 + 48) / 96);
    let apps_right = parts
        .iter()
        .filter(|p| !p.tray && p.rect.left < tray_left)
        .map(|p| p.rect.right)
        .max()
        .unwrap_or(rc.left);
    Some(Measure {
        tray_left,
        space: layout::to_logical(tray_left - apps_right, dpi),
        reserved: measure_reserved(bar, tray_left, dpi, &snapshot.pids),
    })
}

fn should_measure(since: Option<Duration>, changed: bool, again: bool) -> bool {
    match since {
        None => true,
        Some(t) => changed || t >= LEADER_REFRESH || (again && t >= LEADER_SETTLE),
    }
}

#[derive(Default)]
struct Measurer {
    last: Option<Measure>,
    fingerprint: u64,
    at: Option<Instant>,
    again: bool,
}

impl Measurer {
    fn update(&mut self, bar: HWND, snapshot: &Snapshot) -> Option<Measure> {
        let fp = taskbar_fingerprint(bar, snapshot);
        let changed = fp != self.fingerprint;
        if should_measure(self.at.map(|at| at.elapsed()), changed, self.again) {
            let measured = measure_taskbar(bar, snapshot);
            let fp_after = taskbar_fingerprint(bar, snapshot);
            self.fingerprint = fp_after;
            self.again = changed || measured.is_none() || fp_after != fp;
            self.last = measured.or(self.last);
            self.at = Some(Instant::now());
        }
        self.last
    }
}

fn should_search_tray(
    since: Option<Duration>,
    rect_changed: bool,
    has_cached_rect: bool,
    had_tray: bool,
    last_failed: bool,
) -> bool {
    match since {
        None => true,
        Some(t) => {
            rect_changed
                || (had_tray && !has_cached_rect)
                || (last_failed && t >= TRAY_RETRY)
                || t >= TRAY_REFRESH
        }
    }
}

#[derive(Default)]
struct TrayTracker {
    last_left: Option<i32>,
    last_bar_rect: Option<[i32; 4]>,
    last_search: Option<Instant>,
    last_failed: bool,
}

impl TrayTracker {
    fn resolve(&mut self, bar: HWND) -> Option<i32> {
        if let Some(left) = taskbar_tray_left(bar) {
            self.last_left = Some(left);
            self.last_failed = false;
            return Some(left);
        }
        let mut rc: RECT = unsafe { zeroed() };
        let bar_rect = (unsafe { GetWindowRect(bar, &mut rc) } != 0)
            .then_some([rc.left, rc.top, rc.right, rc.bottom]);
        let rect_changed = bar_rect != self.last_bar_rect;
        let cached = uia::tray_rect(bar).map(|r| r.left);
        let since = self.last_search.map(|t| t.elapsed());
        if should_search_tray(
            since,
            rect_changed,
            cached.is_some(),
            self.last_left.is_some(),
            self.last_failed,
        ) {
            match uia::find_tray_left(bar) {
                Some(found) => {
                    self.last_left = found;
                    self.last_failed = false;
                }
                None => {
                    self.last_failed = true;
                }
            }
            self.last_search = Some(Instant::now());
            self.last_bar_rect = bar_rect;
        } else if let Some(left) = cached {
            self.last_left = Some(left);
        }
        self.last_left
    }
}

mod uia {
    //! Minimal COM UI Automation client via vtable slots (`windows-sys` has no COM interfaces).
    use super::*;
    use std::cell::{Cell, RefCell};

    const IID_IUIAUTOMATION: GUID = GUID {
        data1: 0x30cbe57d,
        data2: 0xd9d0,
        data3: 0x452a,
        data4: [0xab, 0x13, 0x7a, 0xc5, 0xac, 0x48, 0x25, 0xee],
    };
    const IID_IUIAUTOMATION2: GUID = GUID {
        data1: 0x34723aff,
        data2: 0x0c9d,
        data3: 0x49d0,
        data4: [0x98, 0x96, 0x7a, 0xb5, 0x2d, 0xf8, 0xcd, 0x8a],
    };

    const TRAY_ICON: &str = "SystemTrayIcon";
    const OBSTACLES: [&str; 4] = [
        "StartButton",
        "SearchButton",
        "TaskViewButton",
        "WidgetsButton",
    ];
    const APP_BUTTON: &str = "Taskbar.TaskListButtonAutomationPeer";
    const TIMEOUT_MS: u32 = 2000;

    pub struct Part {
        pub tray: bool,
        pub rect: RECT,
    }

    pub(super) struct Com(*mut c_void);

    impl Com {
        unsafe fn slot<F>(&self, i: usize) -> F {
            unsafe { transmute_copy(&*(*(self.0 as *const *const usize)).add(i)) }
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if !self.0.is_null() {
                let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    unsafe { self.slot(2) };
                unsafe { release(self.0) };
            }
        }
    }

    pub(super) fn com(hr: HRESULT, p: *mut c_void) -> Option<Com> {
        (hr >= 0 && !p.is_null()).then(|| Com(p))
    }

    #[repr(C)]
    struct Variant {
        vt: u16,
        reserved: [u16; 3],
        value: *mut c_void,
        extra: *mut c_void,
    }

    const VT_BSTR: u16 = 8;

    struct Str(BSTR);

    impl Drop for Str {
        fn drop(&mut self) {
            unsafe { SysFreeString(self.0) };
        }
    }

    struct Apartment(bool);

    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    type Query = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    type SetU32 = unsafe extern "system" fn(*mut c_void, u32) -> HRESULT;
    type FromHandle = unsafe extern "system" fn(*mut c_void, HWND, *mut *mut c_void) -> HRESULT;
    type Make = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
    type PropertyCondition =
        unsafe extern "system" fn(*mut c_void, i32, Variant, *mut *mut c_void) -> HRESULT;
    type OrCondition = unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> HRESULT;
    type AddProperty = unsafe extern "system" fn(*mut c_void, i32) -> HRESULT;
    type FindAll = unsafe extern "system" fn(
        *mut c_void,
        i32,
        *mut c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> HRESULT;
    type Length = unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT;
    type Element = unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> HRESULT;
    type GetStr = unsafe extern "system" fn(*mut c_void, *mut BSTR) -> HRESULT;
    type GetRect = unsafe extern "system" fn(*mut c_void, *mut RECT) -> HRESULT;

    unsafe fn condition(uia: &Com, property: i32, value: &str) -> Option<Com> {
        unsafe {
            let s = Str(SysAllocString(to_wide(value).as_ptr()));
            let v = Variant {
                vt: VT_BSTR,
                reserved: [0; 3],
                value: s.0 as *mut c_void,
                extra: null_mut(),
            };
            let mut out = null_mut();
            let hr = uia.slot::<PropertyCondition>(23)(uia.0, property, v, &mut out);
            com(hr, out)
        }
    }

    struct Client {
        uia: Com,
        cond: Com,
        tray_cond: Com,
        cache: Com,
    }

    thread_local! {
        static APARTMENT: Cell<bool> = const { Cell::new(false) };
        #[allow(clippy::missing_const_for_thread_local)]
        static CLIENT: RefCell<Option<Client>> = const { RefCell::new(None) };
        #[allow(clippy::missing_const_for_thread_local)]
        static TRAYS: RefCell<Vec<(isize, Com)>> = const { RefCell::new(Vec::new()) };
    }

    pub fn shutdown() {
        TRAYS.with(|trays| trays.borrow_mut().clear());
        CLIENT.with(|client| *client.borrow_mut() = None);
        if APARTMENT.with(|a| a.replace(false)) {
            unsafe {
                CoUninitialize();
            }
        }
    }

    unsafe fn client() -> Option<Client> {
        unsafe {
            let apartment = Apartment(CoInitializeEx(null(), COINIT_MULTITHREADED as u32) >= 0);
            let mut p = null_mut();
            let hr = CoCreateInstance(
                &CUIAutomation8,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IUIAUTOMATION,
                &mut p,
            );
            let uia = com(hr, p)?;
            let mut p = null_mut();
            if let Some(u2) = com(uia.slot::<Query>(0)(uia.0, &IID_IUIAUTOMATION2, &mut p), p) {
                u2.slot::<SetU32>(61)(u2.0, TIMEOUT_MS);
                u2.slot::<SetU32>(63)(u2.0, TIMEOUT_MS);
            }
            let tray_cond = condition(&uia, UIA_AutomationIdPropertyId, TRAY_ICON)?;
            let mut cond = condition(&uia, UIA_ClassNamePropertyId, APP_BUTTON)?;
            for id in std::iter::once(TRAY_ICON).chain(OBSTACLES) {
                let one = condition(&uia, UIA_AutomationIdPropertyId, id)?;
                let mut p = null_mut();
                cond = com(uia.slot::<OrCondition>(28)(uia.0, cond.0, one.0, &mut p), p)?;
            }
            let mut p = null_mut();
            let cache = com(uia.slot::<Make>(20)(uia.0, &mut p), p)?;
            for property in [UIA_BoundingRectanglePropertyId, UIA_AutomationIdPropertyId] {
                if cache.slot::<AddProperty>(3)(cache.0, property) < 0 {
                    return None;
                }
            }
            if apartment.0 {
                APARTMENT.with(|a| a.set(true));
                std::mem::forget(apartment);
            }
            Some(Client {
                uia,
                cond,
                tray_cond,
                cache,
            })
        }
    }

    pub fn tray_rect(bar: HWND) -> Option<RECT> {
        TRAYS.with(|trays| {
            let mut trays = trays.borrow_mut();
            let i = trays.iter().position(|(b, _)| *b == bar as isize)?;
            let mut rect: RECT = unsafe { zeroed() };
            let e = &trays[i].1;
            if unsafe { e.slot::<GetRect>(43)(e.0, &mut rect) } < 0 || rect.right <= rect.left {
                trays.swap_remove(i);
                return None;
            }
            Some(rect)
        })
    }

    pub fn find_tray_left(bar: HWND) -> Option<Option<i32>> {
        CLIENT.with(|client| {
            let mut client = client.borrow_mut();
            if client.is_none() {
                *client = unsafe { self::client() };
            }
            let client = client.as_ref()?;
            unsafe { find_tray_only(client, bar) }
        })
    }

    unsafe fn find_tray_only(client: &Client, bar: HWND) -> Option<Option<i32>> {
        let Client {
            uia,
            tray_cond,
            cache,
            ..
        } = client;
        unsafe {
            let mut p = null_mut();
            let root = com(uia.slot::<FromHandle>(6)(uia.0, bar, &mut p), p)?;
            let mut p = null_mut();
            let hr = root.slot::<FindAll>(8)(
                root.0,
                TreeScope_Descendants,
                tray_cond.0,
                cache.0,
                &mut p,
            );
            let all = com(hr, p)?;
            let mut n = 0i32;
            if all.slot::<Length>(3)(all.0, &mut n) < 0 {
                return None;
            }
            let mut leftmost: Option<(i32, Com)> = None;
            for i in 0..n {
                let mut p = null_mut();
                let Some(e) = com(all.slot::<Element>(4)(all.0, i, &mut p), p) else {
                    continue;
                };
                let mut rect: RECT = zeroed();
                if e.slot::<GetRect>(75)(e.0, &mut rect) < 0
                    || rect.right <= rect.left
                    || rect.bottom <= rect.top
                {
                    continue;
                }
                if leftmost.as_ref().is_none_or(|(left, _)| rect.left < *left) {
                    leftmost = Some((rect.left, e));
                }
            }
            let left = leftmost.as_ref().map(|(x, _)| *x);
            TRAYS.with(|trays| {
                let mut trays = trays.borrow_mut();
                trays.retain(|(b, _)| *b != bar as isize && IsWindow(*b as HWND) != 0);
                if let Some((_, e)) = leftmost {
                    trays.push((bar as isize, e));
                }
            });
            Some(left)
        }
    }

    pub fn parts(bar: HWND) -> Option<Vec<Part>> {
        CLIENT.with(|client| {
            let mut client = client.borrow_mut();
            if client.is_none() {
                *client = unsafe { self::client() };
            }
            unsafe { find(client.as_ref()?, bar) }
        })
    }

    unsafe fn find(client: &Client, bar: HWND) -> Option<Vec<Part>> {
        let Client {
            uia, cond, cache, ..
        } = client;
        unsafe {
            let mut p = null_mut();
            let root = com(uia.slot::<FromHandle>(6)(uia.0, bar, &mut p), p)?;
            let mut p = null_mut();
            let hr =
                root.slot::<FindAll>(8)(root.0, TreeScope_Descendants, cond.0, cache.0, &mut p);
            let all = com(hr, p)?;
            let mut n = 0i32;
            if all.slot::<Length>(3)(all.0, &mut n) < 0 {
                return None;
            }
            let mut out = Vec::new();
            let mut leftmost: Option<(i32, Com)> = None;
            for i in 0..n {
                let mut p = null_mut();
                let Some(e) = com(all.slot::<Element>(4)(all.0, i, &mut p), p) else {
                    continue;
                };
                let mut rect: RECT = zeroed();
                let mut id: BSTR = null();
                if e.slot::<GetRect>(75)(e.0, &mut rect) < 0
                    || e.slot::<GetStr>(61)(e.0, &mut id) < 0
                {
                    continue;
                }
                let id = Str(id);
                if rect.right <= rect.left || rect.bottom <= rect.top {
                    continue;
                }
                let tray = !id.0.is_null()
                    && String::from_utf16_lossy(std::slice::from_raw_parts(
                        id.0,
                        SysStringLen(id.0) as usize,
                    )) == TRAY_ICON;
                out.push(Part { tray, rect });
                if tray && leftmost.as_ref().is_none_or(|(left, _)| rect.left < *left) {
                    leftmost = Some((rect.left, e));
                }
            }
            TRAYS.with(|trays| {
                let mut trays = trays.borrow_mut();
                trays.retain(|(b, _)| *b != bar as isize && IsWindow(*b as HWND) != 0);
                if let Some((_, e)) = leftmost {
                    trays.push((bar as isize, e));
                }
            });
            Some(out)
        }
    }
}

// ---------------------------------------------------------------------------
// Background coordinator owned by TaskbarWidget
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesiredMonitor {
    pub hwnd: isize,
    // Wake the coordinator to remeasure shared space when Explorer moves the tray.
    pub tray_left: Option<i32>,
    pub dpi: u32,
    pub want: u32,
    pub min: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorPlacement {
    pub place: layout::Place,
    pub tray_left: Option<i32>,
}

struct SharedState {
    desired: HashMap<String, DesiredMonitor>,
    placements: HashMap<String, MonitorPlacement>,
}

pub struct WidgetsCoordinator {
    stop: AtomicBool,
    stopped: AtomicBool,
    wake_event: isize,
    shared: Mutex<SharedState>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl WidgetsCoordinator {
    pub fn start(owner_hwnd: HWND) -> Option<Arc<Self>> {
        let wake_event = unsafe { CreateEventW(null(), 0, 0, null()) };
        if wake_event.is_null() {
            return None;
        }
        let coord = Arc::new(Self {
            stop: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            wake_event: wake_event as isize,
            shared: Mutex::new(SharedState {
                desired: HashMap::new(),
                placements: HashMap::new(),
            }),
            worker: Mutex::new(None),
        });
        let worker_coord = Arc::clone(&coord);
        let owner_raw = owner_hwnd as usize;
        let handle = thread::Builder::new()
            .name("battray-widgets-protocol".into())
            .spawn(move || run_worker(worker_coord, owner_raw))
            .ok()?;
        if let Ok(mut slot) = coord.worker.lock() {
            *slot = Some(handle);
        }
        Some(coord)
    }

    pub fn sync_monitors(&self, desired: HashMap<String, DesiredMonitor>) {
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        let changed = match self.shared.lock() {
            Ok(mut st) => {
                if st.desired == desired {
                    false
                } else {
                    st.desired = desired;
                    true
                }
            }
            Err(_) => false,
        };
        if changed && !self.stopped.load(Ordering::Acquire) {
            unsafe {
                SetEvent(self.wake_event as HANDLE);
            }
        }
    }

    pub fn placement(&self, monitor: &str) -> Option<MonitorPlacement> {
        self.shared
            .lock()
            .ok()
            .and_then(|st| st.placements.get(monitor).cloned())
    }

    pub fn shutdown(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        self.stop.store(true, Ordering::Release);
        unsafe {
            SetEvent(self.wake_event as HANDLE);
        }
        if let Ok(mut slot) = self.worker.lock()
            && let Some(handle) = slot.take()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for WidgetsCoordinator {
    fn drop(&mut self) {
        self.shutdown();
        unsafe {
            CloseHandle(self.wake_event as HANDLE);
        }
    }
}

fn unregister_widget(key: &Key) {
    if key.dword("", "Pid") == Some(unsafe { GetCurrentProcessId() }) {
        for name in ["Pid", "Started"] {
            let name_w = to_wide(name);
            unsafe { RegDeleteValueW(key.0, name_w.as_ptr()) };
        }
    }
}

fn run_worker(coord: Arc<WidgetsCoordinator>, owner_raw: usize) {
    let Ok((init_root, init_key)) = open_widget_keys(WIDGET_ID) else {
        return;
    };
    let mut keys = Some((init_root, init_key));
    let Some(start_time) = process_started(unsafe { GetCurrentProcess() }) else {
        return;
    };
    if let Some((_, ref widget_key)) = keys {
        let _ = announce_pid(widget_key, start_time);
    }

    let reg_event = unsafe { CreateEventW(null(), 0, 0, null()) };
    if reg_event.is_null() {
        if let Some((_, ref widget_key)) = keys {
            unregister_widget(widget_key);
        }
        return;
    }
    let reg_event = Handle(reg_event);
    let mut armed = false;
    let mut published: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let mut measurers: HashMap<String, Measurer> = HashMap::new();
    let mut tray_trackers: HashMap<String, TrayTracker> = HashMap::new();
    let mut last_placements: HashMap<String, MonitorPlacement> = HashMap::new();

    while !coord.stop.load(Ordering::Acquire) {
        let desired = coord
            .shared
            .lock()
            .map(|st| st.desired.clone())
            .unwrap_or_default();

        // Restore keys if deleted externally. Drop old handles first so Windows
        // clears DELETE_PENDING instead of returning ERROR_KEY_DELETED.
        let needs_reopen = match &keys {
            Some((_, widget_key)) => widget_key.dword("", "Pid").is_none(),
            None => true,
        };
        if needs_reopen {
            keys = None;
            armed = false;
            if let Ok((new_root, new_key)) = open_widget_keys(WIDGET_ID) {
                let _ = announce_pid(&new_key, start_time);
                for (mon, &(want, min)) in &published {
                    let _ = write_width(&new_key, mon, want, min);
                }
                keys = Some((new_root, new_key));
            }
        }

        let Some((ref root, ref widget_key)) = keys else {
            let wake = coord.wake_event as HANDLE;
            let _ = unsafe { WaitForMultipleObjects(1, &wake, 0, 1000) };
            continue;
        };

        // Remove monitors BatTray no longer occupies.
        let removed: Vec<String> = published
            .keys()
            .filter(|m| !desired.contains_key(*m))
            .cloned()
            .collect();
        for mon in removed {
            let sub = to_wide(&format!(r"Monitors\{mon}"));
            let status = unsafe { RegDeleteTreeW(widget_key.0, sub.as_ptr()) };
            if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
                published.remove(&mon);
            }
            measurers.remove(&mon);
            tray_trackers.remove(&mon);
        }

        // Publish updated Want / Min values (only when changed).
        for (mon, info) in &desired {
            let want = info.want.clamp(1, layout::MAX_WIDTH);
            let min = info.min.clamp(1, want);
            if published.get(mon) != Some(&(want, min))
                && write_width(widget_key, mon, want, min).is_ok()
            {
                published.insert(mon.clone(), (want, min));
            }
        }

        // Arm registry watcher before reading so no change is missed.
        if !armed {
            let filter =
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_THREAD_AGNOSTIC;
            let status = unsafe { RegNotifyChangeKeyValue(root.0, 1, filter, reg_event.0, 1) };
            armed = status == ERROR_SUCCESS;
        }

        let mut snapshot = read_registry(root);
        let mut wrote_space = false;
        let mut tray_lefts: HashMap<String, i32> = HashMap::new();

        for (mon, info) in &desired {
            let bar = info.hwnd as HWND;
            if bar.is_null() || unsafe { IsWindow(bar) == 0 } {
                continue;
            }
            if let Some(t) = taskbar_tray_left(bar) {
                tray_lefts.insert(mon.clone(), t);
            }
            let l = snapshot.layout(mon);
            if l.is_leader(WIDGET_ID) {
                tray_trackers.remove(mon);
                let measurer = measurers.entry(mon.clone()).or_default();
                if let Some(measured) = measurer.update(bar, &snapshot) {
                    tray_lefts.insert(mon.clone(), measured.tray_left);
                    if write_space(root, mon, measured.space, measured.reserved).unwrap_or(false) {
                        wrote_space = true;
                    }
                }
            } else {
                measurers.remove(mon);
                if !tray_lefts.contains_key(mon)
                    && let Some(t) = tray_trackers.entry(mon.clone()).or_default().resolve(bar)
                {
                    tray_lefts.insert(mon.clone(), t);
                }
            }
        }

        if wrote_space {
            snapshot = read_registry(root);
        }

        let mut next_placements = HashMap::with_capacity(desired.len());
        for mon in desired.keys() {
            let place = snapshot.layout(mon).place(WIDGET_ID);
            next_placements.insert(
                mon.clone(),
                MonitorPlacement {
                    place,
                    tray_left: tray_lefts.get(mon).copied(),
                },
            );
        }

        let changed = next_placements != last_placements;
        if changed {
            last_placements.clone_from(&next_placements);
            if let Ok(mut st) = coord.shared.lock() {
                st.placements = next_placements;
            }
            if owner_raw != 0 {
                unsafe {
                    PostMessageW(owner_raw as HWND, WM_APP_BAR_PROTOCOL, 0, 0);
                }
            }
        }

        if coord.stop.load(Ordering::Acquire) {
            break;
        }

        let mut handles: Vec<HANDLE> = Vec::with_capacity(2 + snapshot.processes.len());
        handles.push(coord.wake_event as HANDLE);
        handles.push(reg_event.0);
        handles.extend(snapshot.processes.iter().take(MAX_WAIT - 2).map(|h| h.0));
        let result =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, 1000) };
        if result == WAIT_OBJECT_0 + 1 {
            armed = false;
        } else if result == WAIT_TIMEOUT {
            // Periodic wake ensures dead peers / tray shifts are picked up promptly.
        }
    }

    if let Some((_, ref widget_key)) = keys {
        unregister_widget(widget_key);
    }
    uia::shutdown();
}

// ---------------------------------------------------------------------------
// Tests covering SPEC.md and official test-vectors
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::layout::*;
    use super::*;

    const MON: &str = "display#del41a8#5&1c0f2d4b&0&uid4357#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";

    fn entry(id: &str, alive: bool, hidden: Option<u32>, mon: &str, want: u32, min: u32) -> Entry {
        Entry {
            id: id.into(),
            alive,
            hidden,
            monitors: vec![Record {
                monitor: mon.into(),
                want: Some(want),
                min: Some(min),
            }],
        }
    }

    fn slot_tuples(l: &Layout) -> Option<Vec<(&str, u32, u32)>> {
        l.slots.as_ref().map(|s| {
            s.iter()
                .map(|x| (x.id.as_str(), x.offset, x.width))
                .collect()
        })
    }

    #[test]
    fn valid_ids_and_monitor_keys() {
        for id in ["tsprnay.barograph", "mertbak.battray", "a.b", "my-id.v2-1"] {
            assert!(is_valid_id(id), "{id}");
        }
        for id in [
            "",
            "battray",
            "MertBak.battray",
            "a.b.c",
            ".b",
            "a.",
            "a b.c",
            "a_b.c",
        ] {
            assert!(!is_valid_id(id), "{id}");
        }
        assert!(is_valid_id(&format!("a.{}", "b".repeat(62))));
        assert!(!is_valid_id(&format!("a.{}", "b".repeat(63))));

        assert_eq!(
            monitor_key(
                r"\\?\DISPLAY#DEL41A8#5&1c0f2d4b&0&UID4357#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"
            ),
            MON
        );
        assert_eq!(monitor_key(r"\\.\DISPLAY1"), "display1");
        assert_eq!(monitor_key("A\\B\u{e9}\u{1F600}"), "a#b___");
        assert_eq!(monitor_key(&"x".repeat(300)).len(), 255);
    }

    #[test]
    fn vector_fits_and_single_widget() {
        let input = Input {
            order: vec!["tsprnay.barograph".into(), "example.clock".into()],
            widgets: vec![
                entry("tsprnay.barograph", true, None, MON, 160, 48),
                entry("example.clock", true, None, MON, 120, 80),
            ],
            spaces: vec![(MON.into(), 600)],
            reserved: vec![],
        };
        let l = compute(&input, MON);
        assert_eq!(l.leader.as_deref(), Some("tsprnay.barograph"));
        assert_eq!(
            slot_tuples(&l),
            Some(vec![
                ("tsprnay.barograph", 4, 160),
                ("example.clock", 168, 120)
            ])
        );
        assert!(l.squeezed.is_empty());
        assert_eq!(to_physical(2400, 96, &l.slots.unwrap()[0]), (2236, 2396));
    }

    #[test]
    fn vector_no_order_and_not_in_order_sort_bytewise() {
        let input = Input {
            order: vec!["b.second".into()],
            widgets: vec![
                entry("z.last", true, None, MON, 40, 20),
                entry("a.first", true, None, MON, 40, 20),
                entry("b.second", true, None, MON, 40, 20),
            ],
            spaces: vec![(MON.into(), 300)],
            reserved: vec![],
        };
        let l = compute(&input, MON);
        assert_eq!(l.live, vec!["b.second", "a.first", "z.last"]);
        assert_eq!(l.leader.as_deref(), Some("b.second"));
    }

    #[test]
    fn vector_hidden_dead_pid_other_monitor_and_no_space() {
        let input = Input {
            order: vec![
                "a.dead".into(),
                "a.hidden".into(),
                "a.other".into(),
                "a.live".into(),
            ],
            widgets: vec![
                entry("a.dead", false, None, MON, 100, 50),
                entry("a.hidden", true, Some(1), MON, 100, 50),
                entry("a.other", true, None, "other", 100, 50),
                entry("a.live", true, Some(2), MON, 100, 50),
            ],
            spaces: vec![],
            reserved: vec![],
        };
        let l = compute(&input, MON);
        assert_eq!(l.live, vec!["a.live"]);
        assert_eq!(l.leader.as_deref(), Some("a.live"));
        assert_eq!(l.place("a.live"), Place::Unknown);
        assert_eq!(l.place("a.hidden"), Place::Hidden);
    }

    #[test]
    fn vector_invalid_values_and_duplicate_order() {
        let input = Input {
            order: vec!["a.big".into(), "a.big".into(), "Bad.Id".into()],
            widgets: vec![
                Entry {
                    id: "a.big".into(),
                    alive: true,
                    hidden: None,
                    monitors: vec![Record {
                        monitor: MON.into(),
                        want: Some(900),
                        min: Some(0),
                    }],
                },
                Entry {
                    id: "a.clamped".into(),
                    alive: true,
                    hidden: None,
                    monitors: vec![Record {
                        monitor: MON.into(),
                        want: Some(50),
                        min: Some(120),
                    }],
                },
                Entry {
                    id: "a.zero".into(),
                    alive: true,
                    hidden: None,
                    monitors: vec![Record {
                        monitor: MON.into(),
                        want: Some(0),
                        min: Some(10),
                    }],
                },
                entry("Bad.Id", true, None, MON, 40, 20),
            ],
            spaces: vec![(MON.into(), 800)],
            reserved: vec![],
        };
        let l = compute(&input, MON);
        assert_eq!(l.live, vec!["a.big", "a.clamped"]);
        assert_eq!(
            slot_tuples(&l),
            Some(vec![("a.big", 4, 600), ("a.clamped", 608, 50)])
        );
    }

    #[test]
    fn vector_spec_6_5_squeeze_and_shrink_leftover() {
        let input = Input {
            order: vec![
                "tsprnay.barograph".into(),
                "example.clock".into(),
                "example.weather".into(),
            ],
            widgets: vec![
                entry("tsprnay.barograph", true, None, MON, 160, 48),
                entry("example.clock", true, None, MON, 120, 80),
                entry("example.weather", true, None, MON, 100, 90),
            ],
            spaces: vec![(MON.into(), 200)],
            reserved: vec![],
        };
        let l = compute(&input, MON);
        assert_eq!(
            slot_tuples(&l),
            Some(vec![
                ("tsprnay.barograph", 4, 93),
                ("example.clock", 101, 95)
            ])
        );
        assert_eq!(l.squeezed, vec!["example.weather"]);
        assert_eq!(l.place("example.weather"), Place::Hidden);
    }

    #[test]
    fn vector_leftover_skips_min_and_nothing_fits() {
        let input = Input {
            order: vec!["a.flex".into(), "a.fixed".into()],
            widgets: vec![
                entry("a.flex", true, None, MON, 30, 20),
                entry("a.fixed", true, None, MON, 40, 40),
            ],
            spaces: vec![(MON.into(), 12 + 61)],
            reserved: vec![],
        };
        let l = compute(&input, MON);
        assert_eq!(
            slot_tuples(&l),
            Some(vec![("a.flex", 4, 21), ("a.fixed", 29, 40)])
        );

        let tiny = Input {
            spaces: vec![(MON.into(), 10)],
            ..input
        };
        let tl = compute(&tiny, MON);
        assert_eq!(tl.slots, Some(vec![]));
        assert_eq!(tl.squeezed, vec!["a.flex", "a.fixed"]);
    }

    #[test]
    fn vector_reserved_fits_shrink_over_space_and_without_space() {
        let base = Input {
            order: vec!["a.one".into(), "a.two".into()],
            widgets: vec![
                entry("a.one", true, None, MON, 100, 50),
                entry("a.two", true, None, MON, 100, 50),
            ],
            spaces: vec![(MON.into(), 300)],
            reserved: vec![(MON.into(), 50)],
        };
        let l = compute(&base, MON);
        assert_eq!(
            slot_tuples(&l),
            Some(vec![("a.one", 54, 100), ("a.two", 158, 100)])
        );

        let shrink = Input {
            reserved: vec![(MON.into(), 140)],
            ..base.clone()
        };
        let sl = compute(&shrink, MON);
        // free = 160, avail = 160 - 12 = 148, deficit = 52 -> 26 each -> 74 each
        assert_eq!(
            slot_tuples(&sl),
            Some(vec![("a.one", 144, 74), ("a.two", 222, 74)])
        );

        let over = Input {
            reserved: vec![(MON.into(), 400)],
            ..base.clone()
        };
        assert_eq!(compute(&over, MON).slots, Some(vec![]));

        let no_space = Input {
            spaces: vec![],
            ..base
        };
        assert_eq!(compute(&no_space, MON).slots, None);
    }

    #[test]
    fn vector_more_than_64_capped() {
        let widgets: Vec<Entry> = (0..70)
            .map(|i| entry(&format!("example.w{i:02}"), true, None, MON, 10, 10))
            .collect();
        let input = Input {
            order: vec![],
            widgets,
            spaces: vec![(MON.into(), 2000)],
            reserved: vec![],
        };
        let l = compute(&input, MON);
        assert_eq!(l.live.len(), 64);
        assert_eq!(l.slots.as_ref().unwrap().len(), 64);
        assert_eq!(l.live[0], "example.w00");
        assert_eq!(l.live[63], "example.w63");
    }

    #[test]
    fn vector_dpi_physical_edges_meet() {
        // 125% example from SPEC 6.4
        let slot1 = Slot {
            id: "a.one".into(),
            offset: 4,
            width: 37,
        };
        assert_eq!(to_physical(3011, 120, &slot1), (2960, 3006));
        let slot2 = Slot {
            id: "a.two".into(),
            offset: 41,
            width: 25,
        };
        for dpi in [96, 120, 144, 168, 192, 241] {
            assert_eq!(
                to_physical(1000, dpi, &slot1).0,
                to_physical(1000, dpi, &slot2).1
            );
        }
        assert_eq!(to_logical_ceil(100, 96), 100);
        assert_eq!(to_logical_ceil(125, 120), 100);
        assert_eq!(to_logical_ceil(126, 120), 101);
        assert_eq!(to_logical_ceil(5000, 96), 600);
    }

    #[test]
    fn leader_due_schedule() {
        let s = Duration::from_secs;
        assert!(should_measure(None, false, false));
        assert!(!should_measure(Some(s(29)), false, false));
        assert!(should_measure(Some(s(30)), false, false));
        assert!(should_measure(Some(Duration::ZERO), true, false));
        assert!(!should_measure(
            Some(Duration::from_millis(500)),
            false,
            true
        ));
        assert!(should_measure(Some(s(1)), false, true));
    }

    #[test]
    fn non_leader_tray_search_schedule() {
        let s = Duration::from_secs;
        // Initial lookup always runs.
        assert!(should_search_tray(None, false, false, false, false));
        // Cached SystemTrayIcon stays valid until 5s refresh.
        assert!(!should_search_tray(Some(s(1)), false, true, true, false));
        assert!(should_search_tray(Some(s(5)), false, true, true, false));
        // Taskbar rect change triggers immediate lookup.
        assert!(should_search_tray(
            Some(Duration::ZERO),
            true,
            true,
            true,
            false
        ));
        // Vanished cached icon triggers immediate re-lookup.
        assert!(should_search_tray(
            Some(Duration::ZERO),
            false,
            false,
            true,
            false
        ));
        // Monitor with genuinely no tray icons does not spin before 5s refresh.
        assert!(!should_search_tray(Some(s(1)), false, false, false, false));
        assert!(should_search_tray(Some(s(5)), false, false, false, false));
        // Failed UIA lookup retries after 1s.
        assert!(!should_search_tray(
            Some(Duration::from_millis(500)),
            false,
            false,
            false,
            true
        ));
        assert!(should_search_tray(Some(s(1)), false, false, false, true));
    }

    #[test]
    fn com_wrapper_does_not_dereference_on_failure_or_null() {
        assert!(uia::com(-1, null_mut()).is_none());
        assert!(uia::com(0, null_mut()).is_none());
        assert!(uia::com(-1, std::ptr::dangling_mut()).is_none());
    }
}
