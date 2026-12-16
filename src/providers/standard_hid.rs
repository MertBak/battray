use std::collections::HashSet;
use std::mem::zeroed;
use std::time::Instant;

use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDP_CAPS, HIDP_REPORT_TYPE, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidD_FreePreparsedData,
    HidP_Feature, HidP_GetCaps, HidP_GetSpecificValueCaps, HidP_GetUsageValue, HidP_Input,
    PHIDP_PREPARSED_DATA,
};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const BATTERY_USAGES: [(u16, u16); 2] = [(0x06, 0x20), (0x85, 0x64)];

struct Descriptor(PHIDP_PREPARSED_DATA);

impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe { HidD_FreePreparsedData(self.0) };
    }
}

fn scale_value(raw: u32, min: i32, max: i32, battery_system_page: bool) -> Option<u8> {
    if min != 0 || max <= 0 || max > i32::from(u16::MAX) || raw > max as u32 {
        return None;
    }
    if battery_system_page {
        // RelativeStateOfCharge is already a percentage, including when the
        // HID logical range reserves values above 100.
        return (raw <= 100).then_some(raw as u8);
    }
    Some(((raw * 100 + max as u32 / 2) / max as u32) as u8)
}

fn read_standard(device: &HidDeviceEntry) -> Option<u8> {
    let metadata = HidHandle::open_metadata(&device.path)?;
    let descriptor = Descriptor(metadata.preparsed_data()?);
    let mut caps: HIDP_CAPS = unsafe { zeroed() };
    if unsafe { HidP_GetCaps(descriptor.0, &mut caps) } != HIDP_STATUS_SUCCESS {
        return None;
    }

    for (report_type, len, fields) in [
        (
            HidP_Feature,
            caps.FeatureReportByteLength,
            caps.NumberFeatureValueCaps,
        ),
        (
            HidP_Input,
            caps.InputReportByteLength,
            caps.NumberInputValueCaps,
        ),
    ] {
        if fields == 0 || !(2..=4096).contains(&len) {
            continue;
        }

        for (page, usage) in BATTERY_USAGES {
            let mut values = vec![unsafe { zeroed::<HIDP_VALUE_CAPS>() }; usize::from(fields)];
            let mut count = fields;
            if unsafe {
                HidP_GetSpecificValueCaps(
                    report_type,
                    page,
                    0,
                    usage,
                    values.as_mut_ptr(),
                    &mut count,
                    descriptor.0,
                )
            } != HIDP_STATUS_SUCCESS
            {
                continue;
            }
            let values = &values[..usize::from(count).min(values.len())];
            let mut report = vec![0; len as usize];
            if report_type == HidP_Feature {
                let handle = HidHandle::open_feature(&device.path)?;
                let mut seen = HashSet::new();
                for value in values {
                    if !seen.insert(value.ReportID) {
                        continue;
                    }
                    report.fill(0);
                    report[0] = value.ReportID;
                    if handle.get_feature(&mut report)
                        && let Some(percent) =
                            parse_value(&descriptor, report_type, values, (page, usage), &report)
                    {
                        return Some(percent);
                    }
                }
            } else if let Some(reader) = HidHandle::open_read(&device.path, true) {
                // One passive read only. A quiet mouse must not hold up the
                // polling worker or consume several consecutive timeouts.
                if let Some(read) = reader.read_overlapped(&mut report, 80)
                    && let Some(percent) = parse_value(
                        &descriptor,
                        report_type,
                        values,
                        (page, usage),
                        &report[..read],
                    )
                {
                    return Some(percent);
                }
            }
        }
    }
    None
}

fn parse_value(
    descriptor: &Descriptor,
    report_type: HIDP_REPORT_TYPE,
    fields: &[HIDP_VALUE_CAPS],
    (page, usage): (u16, u16),
    report: &[u8],
) -> Option<u8> {
    let id = *report.first()?;
    fields
        .iter()
        .filter(|field| field.ReportID == id && field.IsAbsolute != 0)
        .find_map(|field| {
            let mut value = 0;
            let status = unsafe {
                HidP_GetUsageValue(
                    report_type,
                    page,
                    field.LinkCollection,
                    usage,
                    &mut value,
                    descriptor.0,
                    report.as_ptr(),
                    report.len() as u32,
                )
            };
            if status != HIDP_STATUS_SUCCESS {
                return None;
            }
            scale_value(value, field.LogicalMin, field.LogicalMax, page == 0x85)
        })
}

fn collection_kind(device: &HidDeviceEntry) -> Option<DeviceKind> {
    match (device.usage_page, device.usage) {
        (1, 2) => Some(DeviceKind::Mouse),
        (1, 4 | 5) => Some(DeviceKind::Gamepad),
        (1, 6) => Some(DeviceKind::Keyboard),
        (0x0B, 5) => Some(DeviceKind::Headset),
        _ => None,
    }
}

pub fn poll(devices: &[HidDeviceEntry], existing: &[DeviceBattery]) -> Vec<DeviceBattery> {
    let mut claimed: HashSet<String> = existing
        .iter()
        .filter(|dev| !dev.id.starts_with("bt:") || dev.percent.is_some())
        .filter_map(|dev| {
            dev.id
                .rsplit_once('@')
                .map(|(_, id)| id.to_string())
                .or_else(|| {
                    dev.container_id.as_deref().map(|container| {
                        format!("{:016x}", crate::hid_util::physical_id_hash(container))
                    })
                })
        })
        .collect();
    let mut result = Vec::new();
    for device in devices {
        // Dedicated UPS support remains behind the user's system-power setting.
        if matches!(device.usage_page, 0x0D | 0x84 | 0x85)
            || device.product.trim().is_empty()
            || device.input_len < 2 && device.feature_len < 2
        {
            continue;
        }
        let instance = format!(
            "{:016x}",
            crate::hid_util::physical_id_hash(device.physical_key())
        );
        if claimed.contains(&instance) {
            continue;
        }
        let Some(percent) = read_standard(device) else {
            continue;
        };
        claimed.insert(instance);
        let kind = collection_kind(device)
            .or_else(|| {
                devices
                    .iter()
                    .filter(|entry| entry.physical_key() == device.physical_key())
                    .find_map(collection_kind)
            })
            .unwrap_or(DeviceKind::Bluetooth);
        let connection = if crate::diagnostics::interface_name(&device.path_str).ends_with("bt") {
            ConnectionType::Bluetooth
        } else if device.product.to_ascii_lowercase().contains("receiver")
            || device.product.to_ascii_lowercase().contains("dongle")
        {
            ConnectionType::Wireless24G
        } else {
            ConnectionType::Usb
        };
        result.push(DeviceBattery {
            id: device.stable_id(format!("standard:{:04x}:{:04x}", device.vid, device.pid)),
            name: device.product.clone(),
            kind,
            connection,
            percent: Some(percent),
            status: ChargeStatus::Unknown,
            container_id: device.container_id.clone(),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strength_is_normalized_but_relative_charge_is_a_percentage() {
        assert_eq!(scale_value(128, 0, 255, false), Some(50));
        assert_eq!(scale_value(255, 0, 255, false), Some(100));
        assert_eq!(scale_value(60, 0, 255, true), Some(60));
        assert_eq!(scale_value(255, 0, 255, true), None);
        assert_eq!(scale_value(256, 0, 255, false), None);
        assert_eq!(scale_value(0, 0, 0, false), None);
    }
}
