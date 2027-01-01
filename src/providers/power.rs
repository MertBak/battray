use std::collections::{HashMap, HashSet};
use std::mem::zeroed;
use std::time::Instant;

use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDP_BUTTON_CAPS, HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidD_FreePreparsedData,
    HidP_Feature, HidP_GetCaps, HidP_GetSpecificButtonCaps, HidP_GetSpecificValueCaps,
    HidP_GetUsageValue, HidP_GetUsages, PHIDP_PREPARSED_DATA,
};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

struct PreparsedGuard(PHIDP_PREPARSED_DATA);

impl Drop for PreparsedGuard {
    fn drop(&mut self) {
        unsafe { HidD_FreePreparsedData(self.0) };
    }
}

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

pub(crate) fn parse_system_eta_minutes(
    sps: &SystemPowerStatus,
    status: ChargeStatus,
) -> Option<u32> {
    if status != ChargeStatus::Discharging {
        return None;
    }
    let secs = sps.battery_life_time;
    if secs == u32::MAX || !(60..=7 * 24 * 3600).contains(&secs) {
        return None;
    }
    Some((secs + 30) / 60)
}

fn scale_ups_percent(raw: u32, logical_min: i32, logical_max: i32) -> Option<u8> {
    if logical_min < 0
        || logical_max <= logical_min
        || raw < logical_min as u32
        || raw > logical_max as u32
    {
        return None;
    }
    if logical_min == 0 && logical_max <= 100 {
        return (raw <= 100).then_some(raw as u8);
    }
    let span = i64::from(logical_max) - i64::from(logical_min);
    let pct = ((i64::from(raw) - i64::from(logical_min)) * 100 + span / 2) / span;
    Some(pct.clamp(0, 100) as u8)
}

fn ups_status_from_flags(
    pct: u8,
    charging: Option<bool>,
    discharging: Option<bool>,
    ac_present: Option<bool>,
) -> ChargeStatus {
    if discharging == Some(true) {
        ChargeStatus::Discharging
    } else if charging == Some(true) || ac_present == Some(true) {
        if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else if ac_present == Some(false) {
        ChargeStatus::Discharging
    } else if pct >= 100 {
        ChargeStatus::Full
    } else {
        ChargeStatus::Unknown
    }
}

fn read_ups_from_descriptor(
    entry: &HidDeviceEntry,
    handle: &HidHandle,
) -> Option<(u8, ChargeStatus)> {
    let descriptor = PreparsedGuard(handle.preparsed_data()?);
    let mut caps: HIDP_CAPS = unsafe { zeroed() };
    if unsafe { HidP_GetCaps(descriptor.0, &mut caps) } != HIDP_STATUS_SUCCESS {
        return None;
    }
    let report_len = caps.FeatureReportByteLength;
    let field_count = caps.NumberFeatureValueCaps;
    let button_count = caps.NumberFeatureButtonCaps;
    if field_count == 0 || !(2..=4096).contains(&report_len) {
        return None;
    }

    let mut report_cache: HashMap<u8, Vec<u8>> = HashMap::new();
    let read_usage =
        |page: u16, usage: u16, cache: &mut HashMap<u8, Vec<u8>>| -> Option<(u32, i32, i32)> {
            let mut values = vec![unsafe { zeroed::<HIDP_VALUE_CAPS>() }; usize::from(field_count)];
            let mut count = field_count;
            if unsafe {
                HidP_GetSpecificValueCaps(
                    HidP_Feature,
                    page,
                    0,
                    usage,
                    values.as_mut_ptr(),
                    &mut count,
                    descriptor.0,
                )
            } != HIDP_STATUS_SUCCESS
            {
                return None;
            }
            let values = &values[..usize::from(count).min(values.len())];
            for cap in values {
                let report = if let Some(buf) = cache.get(&cap.ReportID) {
                    buf.clone()
                } else {
                    let mut buf = vec![0u8; usize::from(report_len)];
                    buf[0] = cap.ReportID;
                    if !handle.get_feature(&mut buf) {
                        continue;
                    }
                    cache.insert(cap.ReportID, buf.clone());
                    buf
                };
                let mut raw = 0u32;
                if unsafe {
                    HidP_GetUsageValue(
                        HidP_Feature,
                        page,
                        cap.LinkCollection,
                        usage,
                        &mut raw,
                        descriptor.0,
                        report.as_ptr(),
                        report.len() as u32,
                    )
                } == HIDP_STATUS_SUCCESS
                {
                    return Some((raw, cap.LogicalMin, cap.LogicalMax));
                }
            }
            None
        };
    let read_button_flag =
        |page: u16, usage: u16, cache: &mut HashMap<u8, Vec<u8>>| -> Option<bool> {
            if button_count == 0 {
                return None;
            }
            let mut buttons =
                vec![unsafe { zeroed::<HIDP_BUTTON_CAPS>() }; usize::from(button_count)];
            let mut count = button_count;
            if unsafe {
                HidP_GetSpecificButtonCaps(
                    HidP_Feature,
                    page,
                    0,
                    usage,
                    buttons.as_mut_ptr(),
                    &mut count,
                    descriptor.0,
                )
            } != HIDP_STATUS_SUCCESS
            {
                return None;
            }
            let buttons = &buttons[..usize::from(count).min(buttons.len())];
            for cap in buttons {
                let mut report = if let Some(buf) = cache.get(&cap.ReportID) {
                    buf.clone()
                } else {
                    let mut buf = vec![0u8; usize::from(report_len)];
                    buf[0] = cap.ReportID;
                    if !handle.get_feature(&mut buf) {
                        continue;
                    }
                    cache.insert(cap.ReportID, buf.clone());
                    buf
                };
                let mut usage_count = 16u32;
                let mut active = [0u16; 16];
                if unsafe {
                    HidP_GetUsages(
                        HidP_Feature,
                        page,
                        cap.LinkCollection,
                        active.as_mut_ptr(),
                        &mut usage_count,
                        descriptor.0,
                        report.as_mut_ptr(),
                        report.len() as u32,
                    )
                } == HIDP_STATUS_SUCCESS
                {
                    let used = (usage_count as usize).min(active.len());
                    return Some(active[..used].contains(&usage));
                }
            }
            None
        };

    let (raw_cap, lmin, lmax) = read_usage(0x0085, 0x0066, &mut report_cache)?;
    let pct = scale_ups_percent(raw_cap, lmin, lmax)?;
    let mut read_flag = |usage: u16| -> Option<bool> {
        read_usage(0x0085, usage, &mut report_cache)
            .or_else(|| read_usage(0x0084, usage, &mut report_cache))
            .map(|(v, _, _)| v != 0)
            .or_else(|| read_button_flag(0x0085, usage, &mut report_cache))
            .or_else(|| read_button_flag(0x0084, usage, &mut report_cache))
    };
    let charging = read_flag(0x0044);
    let discharging = read_flag(0x0045);
    let ac_present = read_flag(0x00D0);

    crate::diagnostics::protocol_result(&entry.path, || {
        format!(
            "UPS desc cap={raw_cap} ({lmin}..={lmax}) -> {pct}% chg={charging:?} dis={discharging:?} ac={ac_present:?}"
        )
    });
    Some((
        pct,
        ups_status_from_flags(pct, charging, discharging, ac_present),
    ))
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
                eta_minutes: parse_system_eta_minutes(&sps, status)
                    .map(crate::model::BatteryEta::Measured),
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
        let ups_name = || {
            if entry.product.trim().is_empty() {
                "USB UPS".to_string()
            } else {
                entry.product.trim().to_string()
            }
        };
        if let Some((pct, status)) = read_ups_from_descriptor(entry, &handle) {
            seen_ups.insert(entry.physical_key());
            out.push(DeviceBattery {
                id: entry.stable_id(format!("ups:{:04x}:{:04x}", entry.vid, entry.pid)),
                name: ups_name(),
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
            continue;
        }
        let len = (entry.feature_len as usize).clamp(2, 65);
        for &report_id in &[0x0Cu8, 0x08u8, 0x0Du8] {
            let mut buf = vec![0u8; len];
            buf[0] = report_id;
            if handle.get_feature(&mut buf)
                && let Some((pct, status)) = parse_ups_feature_reply(report_id, &buf)
            {
                seen_ups.insert(entry.physical_key());
                out.push(DeviceBattery {
                    id: entry.stable_id(format!("ups:{:04x}:{:04x}", entry.vid, entry.pid)),
                    name: ups_name(),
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

    #[test]
    fn parses_laptop_eta_minutes() {
        let base = SystemPowerStatus {
            ac_line_status: 0,
            battery_flag: 1,
            battery_life_percent: 50,
            system_status_flag: 0,
            battery_life_time: 5400,
            battery_full_life_time: u32::MAX,
        };
        assert_eq!(
            parse_system_eta_minutes(&base, ChargeStatus::Discharging),
            Some(90)
        );
        assert_eq!(
            parse_system_eta_minutes(&base, ChargeStatus::Charging),
            None
        );
        assert_eq!(
            parse_system_eta_minutes(
                &SystemPowerStatus {
                    battery_life_time: u32::MAX,
                    ..base
                },
                ChargeStatus::Discharging
            ),
            None
        );
        assert_eq!(
            parse_system_eta_minutes(
                &SystemPowerStatus {
                    battery_life_time: 30,
                    ..base
                },
                ChargeStatus::Discharging
            ),
            None
        );
        assert_eq!(
            parse_system_eta_minutes(
                &SystemPowerStatus {
                    battery_life_time: 8 * 24 * 3600,
                    ..base
                },
                ChargeStatus::Discharging
            ),
            None
        );
    }

    #[test]
    fn scales_ups_percent_and_maps_status_flags() {
        assert_eq!(scale_ups_percent(85, 0, 100), Some(85));
        assert_eq!(scale_ups_percent(105, 0, 100), None);
        assert_eq!(scale_ups_percent(500, 0, 1000), Some(50));
        assert_eq!(scale_ups_percent(127, 0, 255), Some(50));
        assert_eq!(scale_ups_percent(10, 20, 100), None);

        assert_eq!(
            ups_status_from_flags(80, Some(true), Some(true), Some(false)),
            ChargeStatus::Discharging
        );
        assert_eq!(
            ups_status_from_flags(80, Some(true), Some(false), Some(true)),
            ChargeStatus::Charging
        );
        assert_eq!(
            ups_status_from_flags(100, Some(true), Some(false), Some(true)),
            ChargeStatus::Full
        );
        assert_eq!(
            ups_status_from_flags(60, None, None, Some(false)),
            ChargeStatus::Discharging
        );
        assert_eq!(
            ups_status_from_flags(100, None, None, None),
            ChargeStatus::Full
        );
        assert_eq!(
            ups_status_from_flags(50, None, None, None),
            ChargeStatus::Unknown
        );
    }
}
