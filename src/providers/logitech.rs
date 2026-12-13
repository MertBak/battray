use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const LOGITECH_VID: u16 = 0x046D;

fn hidpp_exchange(
    handle: &HidHandle,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
    feat_idx: u8,
    func_sw: u8,
    params: &[u8],
) -> Option<Vec<u8>> {
    let mut req = vec![0u8; report_len];
    req[0] = report_id;
    req[1] = dev_idx;
    req[2] = feat_idx;
    req[3] = func_sw;
    for (i, &p) in params.iter().enumerate() {
        if 4 + i < req.len() {
            req[4 + i] = p;
        }
    }
    if !handle.write_overlapped(&req, 150) {
        return None;
    }

    let mut resp = vec![0u8; report_len.max(20)];
    for _ in 0..4 {
        let n = handle.read_overlapped(&mut resp, 150)?;
        if n < 6 {
            continue;
        }
        // Ignore error packets (0x8F / 0xFF) unless it's for our dev_idx
        if resp[1] == dev_idx {
            if resp[2] == 0x8F || resp[2] == 0xFF {
                return None;
            }
            if resp[2] == feat_idx && (resp[3] & 0xF0) == (func_sw & 0xF0) {
                return Some(resp);
            }
        }
    }
    None
}

fn find_feature(
    handle: &HidHandle,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
    feature_id: u16,
) -> Option<u8> {
    let resp = hidpp_exchange(
        handle,
        report_id,
        report_len,
        dev_idx,
        0x00, // IRoot
        0x0A, // getFeature (func 0, sw 0xA)
        &[(feature_id >> 8) as u8, (feature_id & 0xFF) as u8],
    )?;
    let idx = resp[4];
    if idx == 0 { None } else { Some(idx) }
}

fn read_hidpp_battery(
    handle: &HidHandle,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
) -> Option<(u8, ChargeStatus)> {
    // 1. Unified Battery (0x1004) - modern G Pro X Superlight / MX / Bolt devices
    if let Some(fidx) = find_feature(handle, report_id, report_len, dev_idx, 0x1004)
        && let Some(r) = hidpp_exchange(handle, report_id, report_len, dev_idx, fidx, 0x1A, &[])
    {
        let pct = r[4].min(100);
        let status = match r[6] {
            1 | 2 => ChargeStatus::Charging,
            3 => ChargeStatus::Full,
            _ => ChargeStatus::Discharging,
        };
        if pct > 0 || matches!(status, ChargeStatus::Charging | ChargeStatus::Full) {
            return Some((pct, status));
        }
    }

    // 2. Battery Status (0x1000)
    if let Some(fidx) = find_feature(handle, report_id, report_len, dev_idx, 0x1000)
        && let Some(r) = hidpp_exchange(handle, report_id, report_len, dev_idx, fidx, 0x0A, &[])
    {
        let pct = r[4].min(100);
        let status = match r[6] {
            1 | 2 => ChargeStatus::Charging,
            3 => ChargeStatus::Full,
            _ => ChargeStatus::Discharging,
        };
        if pct > 0 || matches!(status, ChargeStatus::Charging | ChargeStatus::Full) {
            return Some((pct, status));
        }
    }

    // 3. Battery Voltage (0x1001) - G Pro Wireless / G305 / G502 Lightspeed
    if let Some(fidx) = find_feature(handle, report_id, report_len, dev_idx, 0x1001)
        && let Some(r) = hidpp_exchange(handle, report_id, report_len, dev_idx, fidx, 0x0A, &[])
    {
        let mv = u16::from_be_bytes([r[4], r[5]]);
        let flags = r[6];
        if (3000..=4500).contains(&mv) {
            let pct = voltage_to_percent(mv);
            let status = if (flags & 0x80) != 0 {
                if (flags & 0x07) == 2 || pct >= 100 {
                    ChargeStatus::Full
                } else {
                    ChargeStatus::Charging
                }
            } else {
                ChargeStatus::Discharging
            };
            return Some((pct, status));
        }
    }

    None
}

fn voltage_to_percent(mv: u16) -> u8 {
    const TABLE: &[(u16, u8)] = &[
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3811, 50),
        (3778, 40),
        (3751, 30),
        (3717, 20),
        (3671, 10),
        (3500, 0),
    ];
    if mv >= TABLE[0].0 {
        return 100;
    }
    for w in TABLE.windows(2) {
        let (v_hi, p_hi) = w[0];
        let (v_lo, p_lo) = w[1];
        if mv >= v_lo {
            let num = (mv - v_lo) as u32 * (p_hi - p_lo) as u32;
            let den = (v_hi - v_lo) as u32;
            return p_lo + (num / den) as u8;
        }
    }
    0
}

fn guess_logi_kind(name: &str) -> DeviceKind {
    let l = name.to_ascii_lowercase();
    if l.contains("superlight") || l.contains("mouse") {
        DeviceKind::Mouse
    } else if l.contains("headset")
        || l.contains("g733")
        || l.contains("g435")
        || l.contains("g533")
        || l.contains("g535")
        || l.contains("g933")
        || l.contains("g935")
        || l.contains("pro x")
        || l.contains("astro")
        || l.contains("zone")
    {
        DeviceKind::Headset
    } else if l.contains("keyboard")
        || l.contains("mx keys")
        || l.contains("g915")
        || l.contains("k380")
    {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Mouse
    }
}

/// Direct HID++ 20-byte headset voltage fallback for G533 (`0x0A66`), G535 (`0x0AC4`),
/// G933/G935/G733/G Pro X Wireless when standard `IRoot` feature lookup does not reply.
fn read_legacy_headset_battery(handle: &HidHandle, pid: u16) -> Option<(u8, ChargeStatus)> {
    let (feat_idx, func_sw) = match pid {
        0x0A66 => (0x07u8, 0x1Du8), // G533
        0x0AC4 => (0x05u8, 0x0Du8), // G535
        0x0A5B | 0x0A89 | 0x0A87 | 0x0AB5 | 0x0AAA | 0x0AF7 | 0x0B1A | 0x0B1F => (0x08u8, 0x0Au8),
        _ => return None,
    };
    let r = hidpp_exchange(handle, 0x11, 20, 0xFF, feat_idx, func_sw, &[])?;
    let mv = u16::from_be_bytes([r[4], r[5]]);
    if !(3000..=4500).contains(&mv) {
        return None;
    }
    let pct = voltage_to_percent(mv);
    let status = match r[6] {
        3 => ChargeStatus::Charging,
        7 => ChargeStatus::Full,
        _ => ChargeStatus::Discharging,
    };
    Some((pct, status))
}

pub fn poll_logitech(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for dev in hid_devices {
        if dev.vid != LOGITECH_VID {
            continue;
        }
        let allowed_up = dev.usage_page == 0xFF00
            || dev.usage_page == 0xFF43
            || (dev.pid == 0x0AC4 && dev.usage_page == 0x000C);
        if !allowed_up {
            continue;
        }
        // Prefer long HID++ reports (20 bytes, report ID 0x11)
        let (report_id, report_len) = if dev.output_len == 20 && dev.input_len == 20 {
            (0x11u8, 20usize)
        } else if dev.output_len == 7 && dev.input_len == 7 {
            (0x10u8, 7usize)
        } else {
            continue;
        };

        let key = (dev.pid, dev.container_id.clone());
        if !seen.insert(key) {
            continue;
        }

        let Some(handle) = HidHandle::open_rw_overlapped(&dev.path) else {
            continue;
        };

        let name = if !dev.product.is_empty() {
            dev.product.clone()
        } else {
            format!("Logitech ({:04X})", dev.pid)
        };
        let mut found_any = false;

        // Try direct (0xFF) first, then receiver slots 1..=2
        for &dev_idx in &[0xFFu8, 1, 2] {
            if let Some((pct, status)) = read_hidpp_battery(&handle, report_id, report_len, dev_idx)
            {
                found_any = true;
                out.push(DeviceBattery {
                    id: format!("logitech:{:04x}:{}", dev.pid, dev_idx),
                    kind: guess_logi_kind(&name),
                    name: name.clone(),
                    connection: ConnectionType::Wireless24G,
                    percent: Some(pct),
                    status,
                    container_id: dev.container_id.clone(),
                    eta_minutes: None,
                    since_charge_mins: None,
                    history_points: Vec::new(),
                    last_seen: Instant::now(),
                });
                if dev_idx == 0xFF {
                    break;
                }
            }
        }

        if !found_any
            && report_len == 20
            && let Some((pct, status)) = read_legacy_headset_battery(&handle, dev.pid)
        {
            out.push(DeviceBattery {
                id: format!("logitech:{:04x}:hs", dev.pid),
                kind: DeviceKind::Headset,
                name,
                connection: ConnectionType::Wireless24G,
                percent: Some(pct),
                status,
                container_id: dev.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            });
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voltage_curve_endpoints_and_midpoint() {
        assert_eq!(voltage_to_percent(4200), 100);
        assert_eq!(voltage_to_percent(3811), 50);
        assert_eq!(voltage_to_percent(3400), 0);
    }

    #[test]
    fn classifies_logitech_headsets_and_keyboards() {
        assert_eq!(
            guess_logi_kind("Logitech G535 Wireless"),
            DeviceKind::Headset
        );
        assert_eq!(guess_logi_kind("PRO X 2 LIGHTSPEED"), DeviceKind::Headset);
        assert_eq!(guess_logi_kind("MX Keys S"), DeviceKind::Keyboard);
        assert_eq!(guess_logi_kind("PRO X SUPERLIGHT 2"), DeviceKind::Mouse);
    }
}
