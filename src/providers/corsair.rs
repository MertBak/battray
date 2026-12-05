use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const CORSAIR_VID: u16 = 0x1B1C;

/// Corsair Void / Void Pro / Void Elite / HS70 / HS70 Pro wireless headsets.
const CORSAIR_VOID_PIDS: &[u16] = &[
    0x0A14, 0x0A16, 0x0A17, 0x0A1A, 0x0A1D, 0x0A2B, 0x0A38, 0x0A4F, 0x0A51, 0x0A52, 0x0A55, 0x0A56,
    0x0A75, 0x1B1C, 0x1B23, 0x1B27, 0x1B29, 0x1B2A,
];

/// Parse the 5-byte Corsair Void battery packet (`[0x64, 0x00, level|mic_flag, 0xB1, status]`).
fn parse_corsair_void_packet(resp: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    if resp.len() < 5 {
        return None;
    }
    let status_byte = resp[4];
    if status_byte == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let level = (resp[2] & 0x7F).min(100);
    let status = match status_byte {
        4 | 5 => {
            if level >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        1 | 2 => ChargeStatus::Discharging,
        _ => return None,
    };
    Some((Some(level), status))
}

fn poll_corsair_void(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let out_len = (dev.output_len as usize).max(2);
    let in_len = (dev.input_len as usize).max(5);

    let mut req = vec![0u8; out_len];
    req[0] = 0xC9;
    req[1] = 0x64;
    if !handle.write_overlapped(&req, 300) {
        return None;
    }

    let mut resp = vec![0u8; in_len];
    for _ in 0..4 {
        let n = handle.read_overlapped(&mut resp, 350)?;
        if n >= 5 && resp[0] == 0x64 {
            return parse_corsair_void_packet(&resp[..n]);
        }
    }
    None
}

pub fn poll_corsair(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen_pids = HashSet::new();

    for dev in hid_devices {
        if dev.vid != CORSAIR_VID || !CORSAIR_VOID_PIDS.contains(&dev.pid) {
            continue;
        }
        if dev.usage_page != 0xFFC5 || dev.usage != 0x0001 {
            continue;
        }
        if !seen_pids.insert(dev.pid) {
            continue;
        }

        if let Some((percent, status)) = poll_corsair_void(dev) {
            let name = if !dev.product.is_empty() {
                dev.product.clone()
            } else {
                format!("Corsair Wireless Headset ({:04X})", dev.pid)
            };
            out.push(DeviceBattery {
                id: format!("corsair:{:04x}", dev.pid),
                name,
                kind: DeviceKind::Headset,
                connection: ConnectionType::Wireless24G,
                percent,
                status,
                container_id: dev.container_id.clone(),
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
    fn parse_corsair_void_discharging_with_mic_flag() {
        // Bit 7 (0x80) is mic-up flag, low 7 bits = 68%
        let pkt = [0x64, 0x00, 0x80 | 68, 0xB1, 0x01];
        assert_eq!(
            parse_corsair_void_packet(&pkt),
            Some((Some(68), ChargeStatus::Discharging))
        );
    }

    #[test]
    fn parse_corsair_void_charging_and_offline() {
        let chg = [0x64, 0x00, 45, 0xB1, 0x04];
        assert_eq!(
            parse_corsair_void_packet(&chg),
            Some((Some(45), ChargeStatus::Charging))
        );
        let full = [0x64, 0x00, 100, 0xB1, 0x05];
        assert_eq!(
            parse_corsair_void_packet(&full),
            Some((Some(100), ChargeStatus::Full))
        );
        let off = [0x64, 0x00, 0, 0xB1, 0x00];
        assert_eq!(
            parse_corsair_void_packet(&off),
            Some((None, ChargeStatus::Sleeping))
        );
    }
}
