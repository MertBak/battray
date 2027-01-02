use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Memory::{
    FILE_MAP_ALL_ACCESS, MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, UnmapViewOfFile, VirtualQuery,
};

use crate::config::AppConfig;
use crate::model::DeviceBattery;
use crate::to_wide;

const RTSS_MAP_NAME: &str = "RTSSSharedMemoryV2";
const RTSS_SIGNATURE: u32 = u32::from_be_bytes(*b"RTSS");
const RTSS_OWNER: &[u8] = b"BatTray";
const RTSS_MIN_VERSION: u32 = 0x0002_0000;
const RTSS_VERSION_EXTENDED: u32 = 0x0002_0007;
const RTSS_VERSION_BUSY_LOCK: u32 = 0x0002_000E;

const HDR_MIN_BYTES: usize = 36;
const HDR_SIGNATURE: usize = 0;
const HDR_VERSION: usize = 4;
const HDR_OSD_ENTRY_SIZE: usize = 20;
const HDR_OSD_ARR_OFFSET: usize = 24;
const HDR_OSD_ARR_SIZE: usize = 28;
const HDR_OSD_FRAME: usize = 32;
const HDR_BUSY: usize = 36;

const ENTRY_OSD_LEN: usize = 256;
const ENTRY_OWNER_OFFSET: usize = 256;
const ENTRY_OWNER_LEN: usize = 256;
const ENTRY_MIN_SIZE: usize = ENTRY_OWNER_OFFSET + ENTRY_OWNER_LEN;
const ENTRY_OSD_EX_OFFSET: usize = 512;
const ENTRY_OSD_EX_LEN: usize = 4096;
const MAX_OSD_SLOTS: usize = 256;
const MAX_NAME_CHARS: usize = 32;

struct RtssMapping {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

impl RtssMapping {
    fn open() -> Option<Self> {
        let name = to_wide(RTSS_MAP_NAME);
        unsafe {
            let handle = OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, name.as_ptr());
            if handle.is_null() {
                return None;
            }
            let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, 0);
            if view.Value.is_null() {
                CloseHandle(handle);
                return None;
            }
            let mut mbi: MEMORY_BASIC_INFORMATION = zeroed();
            if VirtualQuery(
                view.Value as *const c_void,
                &mut mbi,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            ) == 0
                || mbi.RegionSize < HDR_MIN_BYTES
            {
                UnmapViewOfFile(view);
                CloseHandle(handle);
                return None;
            }
            Some(Self {
                handle,
                view,
                len: mbi.RegionSize,
            })
        }
    }

    fn as_mut_bytes(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.view.Value.cast::<u8>(), self.len) }
    }
}

impl Drop for RtssMapping {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.handle);
        }
    }
}

#[derive(Default)]
pub(crate) struct RtssOsd {
    active: bool,
    last_text: Option<String>,
}

impl RtssOsd {
    pub fn publish(&mut self, devices: &[DeviceBattery], cfg: &AppConfig) {
        if devices.is_empty() {
            self.clear();
            return;
        }
        let text = format_osd_text(devices, cfg);
        if self.active && self.last_text.as_deref() == Some(text.as_str()) {
            return;
        }
        let Some(mut map) = RtssMapping::open() else {
            return;
        };
        if write_osd_slot(map.as_mut_bytes(), RTSS_OWNER, &text) {
            self.active = true;
            self.last_text = Some(text);
        }
    }

    pub fn clear(&mut self) {
        if !self.active && self.last_text.is_none() {
            return;
        }
        if let Some(mut map) = RtssMapping::open() {
            let _ = clear_osd_slot(map.as_mut_bytes(), RTSS_OWNER);
        }
        self.active = false;
        self.last_text = None;
    }
}

impl Drop for RtssOsd {
    fn drop(&mut self) {
        self.clear();
    }
}

fn sanitize_osd_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len().min(MAX_NAME_CHARS));
    for ch in name.trim().chars() {
        if out.len() >= MAX_NAME_CHARS {
            break;
        }
        match ch {
            '<' | '>' => out.push(' '),
            c if c.is_ascii_control() => {}
            c if c.is_ascii() => out.push(c),
            _ => out.push('?'),
        }
    }
    let cleaned = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        "Device".to_string()
    } else {
        cleaned
    }
}

pub(crate) fn format_osd_text(devices: &[DeviceBattery], cfg: &AppConfig) -> String {
    let mut lines = Vec::with_capacity(devices.len());
    for dev in devices {
        let name = sanitize_osd_name(&dev.name);
        let low_thresh = cfg
            .device_thresholds
            .get(&dev.id)
            .copied()
            .unwrap_or(cfg.low_battery_threshold);
        let is_low = !dev.is_charging()
            && !dev.is_inactive()
            && matches!(dev.percent, Some(p) if p <= low_thresh);
        let line = if dev.is_inactive() {
            format!("{name} --")
        } else {
            match (dev.percent, is_low, dev.is_charging()) {
                (Some(pct), true, _) => format!("<C=EF4444>{name} {pct}%<C>"),
                (Some(pct), false, true) => format!("<C=38BDF8>{name} {pct}% +<C>"),
                (Some(pct), false, false) => format!("{name} {pct}%"),
                (None, _, true) => format!("<C=38BDF8>{name} +<C>"),
                (None, _, false) => format!("{name} --"),
            }
        };
        lines.push(line);
    }
    lines.join("\n")
}

#[derive(Clone, Copy)]
struct RtssHeader {
    version: u32,
    entry_size: usize,
    arr_offset: usize,
    arr_size: usize,
}

fn read_u32_le(mem: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = mem.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn parse_header(mem: &[u8]) -> Option<RtssHeader> {
    if mem.len() < HDR_MIN_BYTES {
        return None;
    }
    let sig = read_u32_le(mem, HDR_SIGNATURE)?;
    let version = read_u32_le(mem, HDR_VERSION)?;
    if sig != RTSS_SIGNATURE || version < RTSS_MIN_VERSION {
        return None;
    }
    let entry_size = read_u32_le(mem, HDR_OSD_ENTRY_SIZE)? as usize;
    let arr_offset = read_u32_le(mem, HDR_OSD_ARR_OFFSET)? as usize;
    let raw_arr_size = read_u32_le(mem, HDR_OSD_ARR_SIZE)? as usize;
    let arr_size = raw_arr_size.min(MAX_OSD_SLOTS);
    if entry_size < ENTRY_MIN_SIZE || arr_size <= 1 {
        return None;
    }
    let total = arr_offset.checked_add(entry_size.checked_mul(arr_size)?)?;
    if total > mem.len() {
        return None;
    }
    Some(RtssHeader {
        version,
        entry_size,
        arr_offset,
        arr_size,
    })
}

fn owner_matches(owner_field: &[u8], owner: &[u8]) -> bool {
    let end = owner_field
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(owner_field.len());
    &owner_field[..end] == owner
}

fn write_cstr(dst: &mut [u8], src: &[u8]) {
    dst.fill(0);
    if dst.is_empty() {
        return;
    }
    let take = src.len().min(dst.len() - 1);
    dst[..take].copy_from_slice(&src[..take]);
}

fn try_lock_busy(mem: &mut [u8], version: u32) -> bool {
    if version < RTSS_VERSION_BUSY_LOCK || mem.len() < HDR_BUSY + 4 {
        return true;
    }
    let busy_ptr = unsafe { mem.as_mut_ptr().add(HDR_BUSY).cast::<AtomicI32>() };
    let busy = unsafe { &*busy_ptr };
    for _ in 0..64 {
        if (busy.fetch_or(1, Ordering::AcqRel) & 1) == 0 {
            return true;
        }
        std::hint::spin_loop();
    }
    false
}

fn unlock_busy(mem: &mut [u8], version: u32) {
    if version >= RTSS_VERSION_BUSY_LOCK && mem.len() >= HDR_BUSY + 4 {
        let busy_ptr = unsafe { mem.as_mut_ptr().add(HDR_BUSY).cast::<AtomicI32>() };
        unsafe { (*busy_ptr).store(0, Ordering::Release) };
    }
}

fn bump_osd_frame(mem: &mut [u8]) {
    if mem.len() >= HDR_OSD_FRAME + 4 {
        let frame_ptr = unsafe { mem.as_mut_ptr().add(HDR_OSD_FRAME).cast::<AtomicU32>() };
        unsafe { (*frame_ptr).fetch_add(1, Ordering::Release) };
    }
}

fn write_osd_slot(mem: &mut [u8], owner: &[u8], text: &str) -> bool {
    let Some(hdr) = parse_header(mem) else {
        return false;
    };
    if owner.is_empty() || owner.len() >= ENTRY_OWNER_LEN {
        return false;
    }
    if !try_lock_busy(mem, hdr.version) {
        return false;
    }

    let mut written = false;
    let use_ex = hdr.version >= RTSS_VERSION_EXTENDED
        && hdr.entry_size >= ENTRY_OSD_EX_OFFSET + ENTRY_OSD_EX_LEN;
    for pass in 0..2 {
        for i in 1..hdr.arr_size {
            let base = hdr.arr_offset + i * hdr.entry_size;
            let entry = &mut mem[base..base + hdr.entry_size];
            let owner_slice = &entry[ENTRY_OWNER_OFFSET..ENTRY_OWNER_OFFSET + ENTRY_OWNER_LEN];
            let matches = owner_matches(owner_slice, owner);
            let is_empty = owner_slice[0] == 0;
            if (pass == 0 && matches) || (pass == 1 && is_empty) {
                if pass == 1 {
                    write_cstr(
                        &mut entry[ENTRY_OWNER_OFFSET..ENTRY_OWNER_OFFSET + ENTRY_OWNER_LEN],
                        owner,
                    );
                }
                if use_ex {
                    entry[..ENTRY_OSD_LEN].fill(0);
                    write_cstr(
                        &mut entry[ENTRY_OSD_EX_OFFSET..ENTRY_OSD_EX_OFFSET + ENTRY_OSD_EX_LEN],
                        text.as_bytes(),
                    );
                } else {
                    write_cstr(&mut entry[..ENTRY_OSD_LEN], text.as_bytes());
                }
                written = true;
                break;
            }
        }
        if written {
            break;
        }
    }

    unlock_busy(mem, hdr.version);
    if written {
        bump_osd_frame(mem);
    }
    written
}

fn clear_osd_slot(mem: &mut [u8], owner: &[u8]) -> bool {
    let Some(hdr) = parse_header(mem) else {
        return false;
    };
    if !try_lock_busy(mem, hdr.version) {
        return false;
    }
    let mut cleared = false;
    let clear_len = hdr.entry_size.min(ENTRY_OSD_EX_OFFSET + ENTRY_OSD_EX_LEN);
    for i in 1..hdr.arr_size {
        let base = hdr.arr_offset + i * hdr.entry_size;
        let entry = &mut mem[base..base + hdr.entry_size];
        if owner_matches(
            &entry[ENTRY_OWNER_OFFSET..ENTRY_OWNER_OFFSET + ENTRY_OWNER_LEN],
            owner,
        ) {
            entry[..clear_len].fill(0);
            cleared = true;
        }
    }
    unlock_busy(mem, hdr.version);
    if cleared {
        bump_osd_frame(mem);
    }
    cleared
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChargeStatus, ConnectionType, DeviceKind};
    use std::time::Instant;

    fn sample_device(
        id: &str,
        name: &str,
        percent: Option<u8>,
        status: ChargeStatus,
    ) -> DeviceBattery {
        DeviceBattery {
            id: id.into(),
            name: name.into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent,
            status,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        }
    }

    fn make_fake_rtss(version: u32, slots: usize, entry_size: usize) -> Vec<u8> {
        let arr_offset = 64usize;
        let mut mem = vec![0u8; arr_offset + slots * entry_size];
        mem[HDR_SIGNATURE..HDR_SIGNATURE + 4].copy_from_slice(&RTSS_SIGNATURE.to_le_bytes());
        mem[HDR_VERSION..HDR_VERSION + 4].copy_from_slice(&version.to_le_bytes());
        mem[HDR_OSD_ENTRY_SIZE..HDR_OSD_ENTRY_SIZE + 4]
            .copy_from_slice(&(entry_size as u32).to_le_bytes());
        mem[HDR_OSD_ARR_OFFSET..HDR_OSD_ARR_OFFSET + 4]
            .copy_from_slice(&(arr_offset as u32).to_le_bytes());
        mem[HDR_OSD_ARR_SIZE..HDR_OSD_ARR_SIZE + 4].copy_from_slice(&(slots as u32).to_le_bytes());
        mem
    }

    #[test]
    fn format_osd_text_handles_states_thresholds_and_tag_sanitization() {
        let mut cfg = AppConfig {
            low_battery_threshold: 20,
            ..Default::default()
        };
        cfg.device_thresholds.insert("custom".into(), 35);
        let devices = vec![
            sample_device("mouse", "Mouse", Some(78), ChargeStatus::Discharging),
            sample_device("headset", "Headset", Some(52), ChargeStatus::Charging),
            sample_device(
                "custom",
                "<C=00FF00>Pad",
                Some(30),
                ChargeStatus::Discharging,
            ),
            sample_device("sleep", "Keyboard", Some(88), ChargeStatus::Sleeping),
        ];
        let text = format_osd_text(&devices, &cfg);
        assert_eq!(
            text,
            "Mouse 78%\n<C=38BDF8>Headset 52% +<C>\n<C=EF4444>C=00FF00 Pad 30%<C>\nKeyboard --"
        );
    }

    #[test]
    fn write_and_clear_osd_slot_respects_slot0_reuse_and_bounds() {
        let entry_size = ENTRY_OSD_EX_OFFSET + ENTRY_OSD_EX_LEN;
        let mut mem = make_fake_rtss(RTSS_VERSION_BUSY_LOCK, 4, entry_size);
        let slot0_owner = 64 + ENTRY_OWNER_OFFSET;
        mem[slot0_owner..slot0_owner + 5].copy_from_slice(b"After");

        assert!(write_osd_slot(&mut mem, RTSS_OWNER, "Mouse 78%"));
        assert_eq!(read_u32_le(&mem, HDR_OSD_FRAME), Some(1));
        let slot1 = 64 + entry_size;
        assert!(owner_matches(
            &mem[slot1 + ENTRY_OWNER_OFFSET..slot1 + ENTRY_OWNER_OFFSET + ENTRY_OWNER_LEN],
            RTSS_OWNER
        ));
        assert!(mem[slot1 + ENTRY_OSD_EX_OFFSET..slot1 + ENTRY_OSD_EX_OFFSET + 9] == *b"Mouse 78%");

        // Reuse slot 1 on update without occupying slot 2.
        assert!(write_osd_slot(&mut mem, RTSS_OWNER, "Mouse 77%"));
        assert_eq!(read_u32_le(&mem, HDR_OSD_FRAME), Some(2));
        let slot2 = 64 + 2 * entry_size;
        assert_eq!(mem[slot2 + ENTRY_OWNER_OFFSET], 0);
        // Slot 0 untouched.
        assert!(owner_matches(
            &mem[slot0_owner..slot0_owner + ENTRY_OWNER_LEN],
            b"After"
        ));

        // Clear zeroes owner and text and bumps frame.
        assert!(clear_osd_slot(&mut mem, RTSS_OWNER));
        assert_eq!(read_u32_le(&mem, HDR_OSD_FRAME), Some(3));
        assert_eq!(mem[slot1 + ENTRY_OWNER_OFFSET], 0);
        assert_eq!(mem[slot1 + ENTRY_OSD_EX_OFFSET], 0);

        // Reject invalid signature and truncated buffers.
        let mut bad = mem.clone();
        bad[0] = 0;
        assert!(!write_osd_slot(&mut bad, RTSS_OWNER, "Mouse 77%"));
        assert!(!write_osd_slot(&mut mem[..24], RTSS_OWNER, "Mouse 77%"));
    }
}
