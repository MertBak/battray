use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const SONY_VID: u16 = 0x054C;
const PID_DUALSENSE: u16 = 0x0CE6;
const PID_DUALSENSE_EDGE: u16 = 0x0DF2;
const PID_DUALSHOCK4_V1: u16 = 0x05C4;
const PID_DUALSHOCK4_V2: u16 = 0x09CC;

fn is_bluetooth_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("00001124") || lower.contains("bth")
}

/// Parse `ds_report->status[0]` per Linux `drivers/hid/hid-playstation.c`:
/// - Low nibble (`0..=10`): battery capacity tier (`min(level * 10 + 5, 100)`).
/// - High nibble (`0x0` = discharging, `0x1` = charging, `0x2` = full).
fn parse_dualsense_battery(raw: u8) -> (Option<u8>, ChargeStatus) {
    let level = raw & 0x0F;
    let state = (raw >> 4) & 0x0F;
    let pct = (level.min(10) * 10 + 5).min(100);
    match state {
        0x00 => (Some(pct), ChargeStatus::Discharging),
        0x01 => (Some(pct), ChargeStatus::Charging),
        0x02 => (Some(100), ChargeStatus::Full),
        0x0A | 0x0B | 0x0F => (Some(pct), ChargeStatus::Unknown),
        _ => (Some(pct), ChargeStatus::Unknown),
    }
}

fn parse_ds4_battery(raw: u8) -> (Option<u8>, ChargeStatus) {
    let level = raw & 0x0F;
    let charging = (raw & 0x10) != 0;
    if charging {
        if level >= 11 {
            (Some(100), ChargeStatus::Full)
        } else {
            let pct = (level.min(10) * 10).min(100);
            (Some(pct), ChargeStatus::Charging)
        }
    } else {
        let pct = (level.min(10) * 10 + 5).min(100);
        (Some(pct), ChargeStatus::Discharging)
    }
}

/// Reading read-only Calibration Feature Report `0x05` switches a freshly connected
/// Bluetooth DualSense from Simple Mode (`0x01`, 10 bytes, no battery) into
/// Full Report Mode (`0x31`, 78 bytes, includes live battery & USB cable charging status).
fn enable_dualsense_bt_full_reports(dev: &HidDeviceEntry) {
    let feat_len = (dev.feature_len as usize).max(41);
    if let Some(h) =
        HidHandle::open_feature(&dev.path).or_else(|| HidHandle::open_read(&dev.path, false))
    {
        let mut fbuf = vec![0u8; feat_len];
        fbuf[0] = 0x05;
        let _ = h.get_feature(&mut fbuf);
    }
}

fn read_dualsense_live_packet(
    handle: &HidHandle,
    in_len: usize,
    is_bt: bool,
) -> Option<(Option<u8>, ChargeStatus)> {
    // Flush stale OS HID ring-buffer reports so we read the exact live battery & charging state
    handle.flush_queue();
    let mut buf = vec![0u8; in_len];
    for _ in 0..5 {
        let n = handle.read_overlapped(&mut buf, 180)?;
        if is_bt && buf[0] == 0x31 && n > 54 {
            return Some(parse_dualsense_battery(buf[54]));
        }
        if !is_bt && buf[0] == 0x01 && n > 53 {
            return Some(parse_dualsense_battery(buf[53]));
        }
        // If BT is still emitting simple 0x01 reports, break early so caller can trigger Feature 0x05
        if is_bt && buf[0] == 0x01 {
            return None;
        }
    }
    None
}

fn read_dualsense(dev: &HidDeviceEntry, is_bt: bool) -> Option<(Option<u8>, ChargeStatus)> {
    let in_len = (dev.input_len as usize).max(if is_bt { 78 } else { 64 });

    // Primary path: fresh Interrupt-IN packet via overlapped ReadFile (always live for USB & BT!)
    if let Some(handle) = HidHandle::open_read(&dev.path, true) {
        if let Some(res) = read_dualsense_live_packet(&handle, in_len, is_bt) {
            return Some(res);
        }

        // On Bluetooth, fresh connections start in simple 0x01 mode until Feature 0x05 is read once
        if is_bt {
            enable_dualsense_bt_full_reports(dev);
            if let Some(res) = read_dualsense_live_packet(&handle, in_len, true) {
                return Some(res);
            }
        }
    }

    // Fallback: HidD_GetInputReport (mainly for BT if exclusive read was denied)
    if is_bt
        && let Some(handle) =
            HidHandle::open_read(&dev.path, false).or_else(|| HidHandle::open_feature(&dev.path))
    {
        let mut buf = vec![0u8; in_len];
        buf[0] = 0x31;
        if handle.get_input_report(&mut buf) && buf[0] == 0x31 && buf.len() > 54 {
            return Some(parse_dualsense_battery(buf[54]));
        }
    }

    None
}

fn enable_ds4_bt_full_reports(dev: &HidDeviceEntry) {
    let feat_len = (dev.feature_len as usize).max(37);
    if let Some(h) =
        HidHandle::open_feature(&dev.path).or_else(|| HidHandle::open_read(&dev.path, false))
    {
        let mut fbuf = vec![0u8; feat_len];
        fbuf[0] = 0x02;
        let _ = h.get_feature(&mut fbuf);
    }
}

fn read_ds4(dev: &HidDeviceEntry, is_bt: bool) -> Option<(Option<u8>, ChargeStatus)> {
    let in_len = (dev.input_len as usize).max(if is_bt { 78 } else { 64 });
    let handle = HidHandle::open_read(&dev.path, true)?;
    handle.flush_queue();

    let mut buf = vec![0u8; in_len];
    for attempt in 0..2 {
        if let Some(n) = handle.read_overlapped(&mut buf, 220) {
            if is_bt && buf[0] == 0x11 && n > 32 {
                return Some(parse_ds4_battery(buf[32]));
            }
            if !is_bt && buf[0] == 0x01 && n > 30 {
                return Some(parse_ds4_battery(buf[30]));
            }
        }
        if is_bt && attempt == 0 {
            enable_ds4_bt_full_reports(dev);
            handle.flush_queue();
        }
    }
    None
}

pub(super) fn controller_name(dev: &HidDeviceEntry) -> Option<&'static str> {
    if dev.vid != SONY_VID {
        return None;
    }
    Some(match dev.pid {
        PID_DUALSENSE => "DualSense Wireless Controller",
        PID_DUALSENSE_EDGE => "DualSense Edge",
        PID_DUALSHOCK4_V1 | PID_DUALSHOCK4_V2 => "DualShock 4",
        _ => return None,
    })
}

pub fn poll_sony(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen_paths = HashSet::new();

    for dev in hid_devices {
        // Only target the primary Gamepad HID collection (UsagePage 0x0001, Usage 0x0005)
        if dev.usage_page != 0x0001 || dev.usage != 0x0005 {
            continue;
        }
        let Some(default_name) = controller_name(dev) else {
            continue;
        };
        if !seen_paths.insert(dev.path_str.clone()) {
            continue;
        }

        let is_bt = is_bluetooth_path(&dev.path_str);
        let reading = match dev.pid {
            PID_DUALSENSE | PID_DUALSENSE_EDGE => read_dualsense(dev, is_bt),
            PID_DUALSHOCK4_V1 | PID_DUALSHOCK4_V2 => read_ds4(dev, is_bt),
            _ => None,
        };

        let Some((percent, status)) = reading else {
            continue;
        };

        let name = if !dev.product.is_empty() {
            dev.product.clone()
        } else {
            default_name.to_string()
        };

        out.push(DeviceBattery {
            id: dev.stable_id(format!(
                "sony:{:04x}:{}",
                dev.pid,
                if is_bt { "bt" } else { "usb" }
            )),
            name,
            kind: DeviceKind::Gamepad,
            connection: if is_bt {
                ConnectionType::Bluetooth
            } else {
                ConnectionType::Usb
            },
            percent,
            status,
            container_id: dev.container_id.clone(),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dualsense_battery_decoding() {
        assert_eq!(
            parse_dualsense_battery(0x01),
            (Some(15), ChargeStatus::Discharging)
        );
        assert_eq!(
            parse_dualsense_battery(0x18),
            (Some(85), ChargeStatus::Charging)
        );
        assert_eq!(
            parse_dualsense_battery(0x2A),
            (Some(100), ChargeStatus::Full)
        );
    }

    #[test]
    fn ds4_battery_decoding() {
        assert_eq!(
            parse_ds4_battery(0x05),
            (Some(55), ChargeStatus::Discharging)
        );
        assert_eq!(parse_ds4_battery(0x18), (Some(80), ChargeStatus::Charging));
        assert_eq!(parse_ds4_battery(0x1B), (Some(100), ChargeStatus::Full));
    }
}
