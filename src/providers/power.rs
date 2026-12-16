use std::collections::HashSet;
use std::mem::zeroed;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct SystemPowerStatus {
    pub ac_line_status: u8,
    pub battery_flag: u8,
    pub battery_life_percent: u8,
    pub system_status_flag: u8,
    pub battery_life_time: u32,
    pub battery_full_life_time: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemPowerStatus(lp_system_power_status: *mut SystemPowerStatus) -> i32;
}

/// Parse Windows `SYSTEM_POWER_STATUS` into `(percent, ChargeStatus)`.
/// Returns `None` on desktop PCs with no system battery (`battery_flag & 128 != 0` or `255`).
pub(crate) fn parse_system_power_status(sps: &SystemPowerStatus) -> Option<(u8, ChargeStatus)> {
    if (sps.battery_flag & 128) != 0 || sps.battery_flag == 255 || sps.battery_life_percent > 100 {
        return None;
    }
    let pct = sps.battery_life_percent;
    let charging_flag = (sps.battery_flag & 8) != 0;
    let status = if sps.ac_line_status == 1 {
        if pct >= 100 && !charging_flag {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else if charging_flag {
        ChargeStatus::Charging
    } else {
        ChargeStatus::Discharging
    };
    Some((pct, status))
}

/// Parse standard USB HID Power Device Class (`UsagePage 0x0084`) battery feature reports.
pub(crate) fn parse_ups_feature_reply(report_id: u8, buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    if buf.len() < 2 || buf.iter().all(|&b| b == 0) {
        return None;
    }
    let pct = if buf[0] == report_id {
        *buf.get(1)?
    } else {
        buf[0]
    };
    if pct > 100 {
        return None;
    }
    let status = if buf.len() >= 3 {
        let flags = buf[2];
        if (flags & 0x04) != 0 {
            ChargeStatus::Discharging
        } else if (flags & 0x01) != 0 {
            if pct >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        } else if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Discharging
        }
    } else if pct >= 100 {
        ChargeStatus::Full
    } else {
        ChargeStatus::Discharging
    };
    Some((pct, status))
}

pub fn poll_power(hid_devices: &[HidDeviceEntry], query_laptop: bool) -> Vec<DeviceBattery> {
    let mut out = Vec::new();

    unsafe {
        let mut sps: SystemPowerStatus = zeroed();
        if query_laptop
            && GetSystemPowerStatus(&mut sps) != 0
            && let Some((pct, status)) = parse_system_power_status(&sps)
        {
            out.push(DeviceBattery {
                id: "sys:laptop".to_string(),
                name: "System Battery".to_string(),
                kind: DeviceKind::Laptop,
                connection: ConnectionType::Internal,
                percent: Some(pct),
                status,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            });
        }
    }

    let mut seen_ups: HashSet<&str> = HashSet::new();
    for entry in hid_devices {
        if entry.usage_page != 0x0084 || entry.feature_len < 2 {
            continue;
        }
        if seen_ups.contains(entry.physical_key()) {
            continue;
        }
        let Some(handle) = HidHandle::open_feature(&entry.path) else {
            continue;
        };
        let len = (entry.feature_len as usize).clamp(2, 65);
        for &report_id in &[0x0Cu8, 0x08u8, 0x0Du8] {
            let mut buf = vec![0u8; len];
            buf[0] = report_id;
            if handle.get_feature(&mut buf)
                && let Some((pct, status)) = parse_ups_feature_reply(report_id, &buf)
            {
                let name = if entry.product.trim().is_empty() {
                    "USB UPS".to_string()
                } else {
                    entry.product.trim().to_string()
                };
                seen_ups.insert(entry.physical_key());
                out.push(DeviceBattery {
                    id: entry.stable_id(format!("ups:{:04x}:{:04x}", entry.vid, entry.pid)),
                    name,
                    kind: DeviceKind::Ups,
                    connection: ConnectionType::Usb,
                    percent: Some(pct),
                    status,
                    container_id: entry.container_id.clone(),
                    eta_minutes: None,
                    since_charge_mins: None,
                    battery_parts: None,
                    history_points: Vec::new(),
                    last_seen: Instant::now(),
                });
                break;
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_desktop_without_battery() {
        let sps = SystemPowerStatus {
            ac_line_status: 1,
            battery_flag: 128,
            battery_life_percent: 255,
            system_status_flag: 0,
            battery_life_time: u32::MAX,
            battery_full_life_time: u32::MAX,
        };
        assert_eq!(parse_system_power_status(&sps), None);
    }

    #[test]
    fn parses_laptop_discharging_charging_and_full() {
        let disch = SystemPowerStatus {
            ac_line_status: 0,
            battery_flag: 1,
            battery_life_percent: 64,
            system_status_flag: 0,
            battery_life_time: 7200,
            battery_full_life_time: 14400,
        };
        assert_eq!(
            parse_system_power_status(&disch),
            Some((64, ChargeStatus::Discharging))
        );

        let chg = SystemPowerStatus {
            ac_line_status: 1,
            battery_flag: 9,
            battery_life_percent: 72,
            ..disch
        };
        assert_eq!(
            parse_system_power_status(&chg),
            Some((72, ChargeStatus::Charging))
        );

        let full = SystemPowerStatus {
            ac_line_status: 1,
            battery_flag: 1,
            battery_life_percent: 100,
            ..disch
        };
        assert_eq!(
            parse_system_power_status(&full),
            Some((100, ChargeStatus::Full))
        );
    }

    #[test]
    fn parses_usb_ups_hid_feature_report() {
        assert_eq!(
            parse_ups_feature_reply(0x0C, &[0x0C, 92, 0x01]),
            Some((92, ChargeStatus::Charging))
        );
        assert_eq!(
            parse_ups_feature_reply(0x0C, &[0x0C, 78, 0x04]),
            Some((78, ChargeStatus::Discharging))
        );
        assert_eq!(parse_ups_feature_reply(0x0C, &[0x0C, 255, 0x00]), None);
    }
}
