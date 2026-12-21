use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

/// Parse Akko / MonsGeek / EPOMAKER (`0x3151`) Yichip/RongYuan feature report.
pub(crate) fn parse_yichip_3151_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    if buf.len() < 6 {
        return None;
    }
    let pkt = if matches!(buf[0], 0x00 | 0xF7 | 0x83) && buf.len() >= 7 {
        &buf[1..]
    } else {
        buf
    };
    if pkt.iter().all(|&b| b == 0) {
        return None;
    }
    let pct = pkt[1];
    if pct > 100 {
        return None;
    }
    let charging = pkt.get(5).copied().unwrap_or(0) == 1;
    let status = if charging {
        if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Discharging
    };
    Some((pct, status))
}

/// Parse Apple Magic Mouse / Keyboard / Trackpad HID feature report (`0x90` or `0x47`).
pub(crate) fn parse_apple_magic_reply(buf: &[u8]) -> Option<u8> {
    if buf.len() >= 3 && buf[0] == 0x90 && buf[2] <= 100 {
        return Some(buf[2]);
    }
    if buf.len() >= 2 && buf[0] == 0x47 && buf[1] <= 100 {
        return Some(buf[1]);
    }
    None
}

/// Parse NuPhy 2.4 GHz wireless keyboard (`0x19F5`) HID feature report.
pub(crate) fn parse_nuphy_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    if buf.len() < 4 || !matches!(buf[0], 0x05 | 0xF7 | 0x83) {
        return None;
    }
    let pct = buf[2];
    if pct > 100 || buf.iter().all(|&b| b == 0) {
        return None;
    }
    let charging = buf.get(3).copied().unwrap_or(0) == 1;
    let status = if charging {
        if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Discharging
    };
    Some((pct, status))
}

/// Parse Keychron 2.4 GHz wireless keyboard (`0x3434` non-mouse) feature/input report.
pub(crate) fn parse_keychron_kb_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    if let Some(res) = super::mice::parse_keychron_mouse_reply(buf) {
        return Some(res);
    }
    parse_yichip_3151_reply(buf)
}

pub(super) fn poll_yichip_3151(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.feature_len < 8 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(8, 65);
    for &report_id in &[0xF7u8, 0x83u8] {
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        if handle.get_feature(&mut buf)
            && let Some((pct, status)) = parse_yichip_3151_reply(&buf)
        {
            let name = if entry.product.trim().is_empty() {
                "Akko / MonsGeek Wireless".to_string()
            } else {
                entry.product.trim().to_string()
            };
            return Some(DeviceBattery {
                id: entry.stable_id(format!("yichip:{:04x}", entry.pid)),
                name,
                kind: DeviceKind::Keyboard,
                connection: ConnectionType::Wireless24G,
                percent: Some(pct),
                status,
                container_id: entry.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            });
        }
    }
    None
}

pub(super) fn poll_apple_magic(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.feature_len < 2 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(4, 65);
    for &report_id in &[0x90u8, 0x47u8] {
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        if handle.get_feature(&mut buf)
            && let Some(pct) = parse_apple_magic_reply(&buf)
        {
            let lower = entry.product.to_ascii_lowercase();
            let kind = if lower.contains("keyboard") {
                DeviceKind::Keyboard
            } else {
                DeviceKind::Mouse
            };
            let name = if entry.product.trim().is_empty() {
                "Apple Magic Device".to_string()
            } else {
                entry.product.trim().to_string()
            };
            return Some(DeviceBattery {
                id: entry.stable_id(format!("apple:{:04x}", entry.pid)),
                name,
                kind,
                connection: if entry.vid == super::VID_APPLE_USB {
                    ConnectionType::Usb
                } else {
                    ConnectionType::Bluetooth
                },
                percent: Some(pct),
                status: ChargeStatus::Discharging,
                container_id: entry.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            });
        }
    }
    None
}

pub(super) fn poll_nuphy(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.feature_len < 4 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(8, 65);
    for &report_id in &[0x05u8, 0xF7u8, 0x83u8] {
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        if handle.get_feature(&mut buf)
            && let Some((pct, status)) = parse_nuphy_reply(&buf)
        {
            let name = if entry.product.trim().is_empty() {
                "NuPhy Wireless Keyboard".to_string()
            } else {
                entry.product.trim().to_string()
            };
            return Some(DeviceBattery {
                id: entry.stable_id(format!("nuphy:{:04x}", entry.pid)),
                name,
                kind: DeviceKind::Keyboard,
                connection: ConnectionType::Wireless24G,
                percent: Some(pct),
                status,
                container_id: entry.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            });
        }
    }
    None
}

pub(super) fn poll_keychron_kb(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.feature_len < 8 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(8, 65);
    for &report_id in &[0xF7u8, 0x83u8] {
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        if handle.get_feature(&mut buf)
            && let Some((pct, status)) = parse_keychron_kb_reply(&buf)
        {
            let name = if entry.product.trim().is_empty() {
                "Keychron Wireless Keyboard".to_string()
            } else {
                entry.product.trim().to_string()
            };
            return Some(DeviceBattery {
                id: entry.stable_id(format!("keychron-kb:{:04x}", entry.pid)),
                name,
                kind: DeviceKind::Keyboard,
                connection: ConnectionType::Wireless24G,
                percent: Some(pct),
                status,
                container_id: entry.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keyboard_and_magic_replies() {
        let yichip = [0xF7, 0x01, 84, 0x00, 0x00, 0x00, 0x01];
        assert_eq!(
            parse_yichip_3151_reply(&yichip),
            Some((84, ChargeStatus::Charging))
        );
        assert_eq!(parse_yichip_3151_reply(&[0u8; 8]), None);

        assert_eq!(parse_apple_magic_reply(&[0x90, 0x00, 77]), Some(77));
        assert_eq!(parse_apple_magic_reply(&[0x47, 42]), Some(42));
        assert_eq!(parse_apple_magic_reply(&[0x90, 0x00, 120]), None);

        assert_eq!(
            parse_nuphy_reply(&[0x05, 0x01, 88, 0x01]),
            Some((88, ChargeStatus::Charging))
        );
        assert_eq!(
            parse_keychron_kb_reply(&[0xF7, 0x01, 61, 0x00, 0x00, 0x00, 0x00]),
            Some((61, ChargeStatus::Discharging))
        );
    }
}
