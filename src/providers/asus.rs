use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const ASUS_VID: u16 = 0x0B05;

#[derive(Clone, Copy)]
enum AsusBatteryFormat {
    /// Modern ASUS ROG/TUF mice: direct percentage 0..=100 at resp[5], charging at resp[10] > 0
    DirectPercent,
    /// Legacy ASUS ROG mice (Chakram, Pugio II, Keris Gen 1, Gladius II Wireless, Impact II Wireless):
    /// discrete 0..=4 at resp[5] -> resp[5] * 25%
    Discrete25,
    /// ROG Strix Carry: discrete 0..=4 at resp[7] -> resp[7] * 25%
    CarryDiscrete25,
}

struct AsusMouseSpec {
    pid: u16,
    name: &'static str,
    endpoint: &'static str,
    report_id: u8,
    connection: ConnectionType,
    format: AsusBatteryFormat,
}

/// Known wired-only ASUS mice without an internal battery (never probe in generic fallback).
const WIRED_ONLY_PIDS: &[u16] = &[
    0x197B, // ROG Gladius III (wired)
    0x195C, // ROG Keris (wired)
    0x1C8F, // ROG Harpe Mini Core
    0x1A24, // ASUS Marshmallow MD200
    0x1898, // TUF Gaming M5 / ROG Gladius II Origin
    0x1877, // ROG Gladius II Origin
    0x18DD, // ROG Gladius II Core
    0x1910, // TUF Gaming M3
    0x1AB5, // TUF Gaming M3 Gen II
    0x19F6, // TUF Gaming M4 Air
    0x1A03, // TUF Gaming M4 Air
    0x189E, // TUF Gaming M5
    0x1958, // ROG Chakram Core
    0x1847, // ROG Strix Impact (wired)
    0x18E1, // ROG Strix Impact II (wired)
    0x190E, // ROG Strix Impact II (wired)
    0x1A88, // ROG Strix Impact III (wired)
    0x1A8F, // ROG Strix Impact III (wired)
];

const KNOWN_ASUS_MICE: &[AsusMouseSpec] = &[
    // ROG Omni Receiver (shared across Gladius III AimPoint, Harpe Ace, Keris AimPoint, Keris II Ace/Origin, Strix Impact III Wireless)
    AsusMouseSpec {
        pid: 0x1ACE,
        name: "ASUS ROG Omni Mouse",
        endpoint: "mi_02&col03",
        report_id: 0x03,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1AD0,
        name: "ROG Harpe II Ace",
        endpoint: "mi_02&col03",
        report_id: 0x03,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    // ROG Harpe Ace series
    AsusMouseSpec {
        pid: 0x1A94,
        name: "ROG Harpe Ace Aim Lab",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1A92,
        name: "ROG Harpe Ace Aim Lab",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1B67,
        name: "ROG Harpe Ace Extreme",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1B63,
        name: "ROG Harpe Ace Mini",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1C69,
        name: "ROG Harpe II Ace",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    // ROG Keris series
    AsusMouseSpec {
        pid: 0x1B16,
        name: "ROG Keris II Ace",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1C0C,
        name: "ROG Keris II Origin",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1D4C,
        name: "ROG Keris II Origin",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1A68,
        name: "ROG Keris Wireless AimPoint",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1A66,
        name: "ROG Keris Wireless AimPoint",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1960,
        name: "ROG Keris Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::Discrete25,
    },
    AsusMouseSpec {
        pid: 0x195E,
        name: "ROG Keris Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::Discrete25,
    },
    AsusMouseSpec {
        pid: 0x1A59,
        name: "ROG Keris Wireless EVA",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::Discrete25,
    },
    AsusMouseSpec {
        pid: 0x1A57,
        name: "ROG Keris Wireless EVA",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::Discrete25,
    },
    // ROG Gladius series
    AsusMouseSpec {
        pid: 0x1A72,
        name: "ROG Gladius III AimPoint",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1A70,
        name: "ROG Gladius III AimPoint",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1B0C,
        name: "ROG Gladius III AimPoint EVA-02",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1B0A,
        name: "ROG Gladius III AimPoint EVA-02",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x197F,
        name: "ROG Gladius III Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x197D,
        name: "ROG Gladius III Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x18A0,
        name: "ROG Gladius II Wireless",
        endpoint: "mi_02",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::Discrete25,
    },
    // ROG Chakram / Spatha / Pugio / Strix
    AsusMouseSpec {
        pid: 0x1A1A,
        name: "ROG Chakram X",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1A18,
        name: "ROG Chakram X",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x18E5,
        name: "ROG Chakram",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::Discrete25,
    },
    AsusMouseSpec {
        pid: 0x18E3,
        name: "ROG Chakram",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::Discrete25,
    },
    AsusMouseSpec {
        pid: 0x1979,
        name: "ROG Spatha X",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1977,
        name: "ROG Spatha X",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1908,
        name: "ROG Pugio II",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::Discrete25,
    },
    AsusMouseSpec {
        pid: 0x1906,
        name: "ROG Pugio II",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::Discrete25,
    },
    AsusMouseSpec {
        pid: 0x1949,
        name: "ROG Strix Impact II Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::Discrete25,
    },
    AsusMouseSpec {
        pid: 0x1947,
        name: "ROG Strix Impact II Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::Discrete25,
    },
    AsusMouseSpec {
        pid: 0x18B4,
        name: "ROG Strix Carry",
        endpoint: "mi_01",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::CarryDiscrete25,
    },
    // TUF Gaming & ProArt / MD wireless mice
    AsusMouseSpec {
        pid: 0x19F4,
        name: "TUF Gaming M4 Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1A8D,
        name: "TUF Gaming M4 Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1AF5,
        name: "TUF Gaming Mini Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1AF3,
        name: "TUF Gaming Mini Wireless",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1C57,
        name: "TUF Gaming Mini Miku",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1C56,
        name: "TUF Gaming Mini Miku",
        endpoint: "mi_00",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1CD3,
        name: "ASUS ProArt MD301",
        endpoint: "mi_03",
        report_id: 0x00,
        connection: ConnectionType::Wireless24G,
        format: AsusBatteryFormat::DirectPercent,
    },
    AsusMouseSpec {
        pid: 0x1CD5,
        name: "ASUS ProArt MD301",
        endpoint: "mi_03",
        report_id: 0x00,
        connection: ConnectionType::Usb,
        format: AsusBatteryFormat::DirectPercent,
    },
];

struct AsusKeyboardSpec {
    pid: u16,
    name: &'static str,
    endpoint: &'static str,
    report_id: u8,
    pct_offset: usize,
    connection: ConnectionType,
}

const KNOWN_ASUS_KEYBOARDS: &[AsusKeyboardSpec] = &[
    // ROG Omni Receiver shared keyboard endpoint
    AsusKeyboardSpec {
        pid: 0x1ACE,
        name: "ASUS ROG Omni Keyboard",
        endpoint: "mi_02&col02",
        report_id: 0x02,
        pct_offset: 6,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x1A85,
        name: "ROG Azoth",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x1A83,
        name: "ROG Azoth",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Usb,
    },
    AsusKeyboardSpec {
        pid: 0x1B3F,
        name: "ROG Azoth Extreme",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x1CEF,
        name: "ROG Azoth Extreme SE",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x1C25,
        name: "ROG Azoth X",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x1C24,
        name: "ROG Azoth X",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Usb,
    },
    AsusKeyboardSpec {
        pid: 0x1AAE,
        name: "ROG Strix Scope II 96 Wireless",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x1B78,
        name: "ROG Strix Scope II 96 RX Wireless",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x1A07,
        name: "ROG Strix Scope RX TKL Wireless",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x1A05,
        name: "ROG Strix Scope RX TKL Wireless",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Usb,
    },
    AsusKeyboardSpec {
        pid: 0x193E,
        name: "ROG Falchion",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 11,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x193C,
        name: "ROG Falchion",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 11,
        connection: ConnectionType::Usb,
    },
    AsusKeyboardSpec {
        pid: 0x1B04,
        name: "ROG Falchion RX",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 11,
        connection: ConnectionType::Wireless24G,
    },
    AsusKeyboardSpec {
        pid: 0x196B,
        name: "ROG Claymore II",
        endpoint: "mi_01",
        report_id: 0x00,
        pct_offset: 6,
        connection: ConnectionType::Wireless24G,
    },
];

fn parse_asus_battery_packet(
    resp: &[u8],
    format: AsusBatteryFormat,
) -> Option<(Option<u8>, ChargeStatus)> {
    if resp.len() < 11 || resp[1] != 0x12 || resp[2] != 0x07 {
        return None;
    }

    let raw_pct = match format {
        AsusBatteryFormat::DirectPercent => resp[5],
        AsusBatteryFormat::Discrete25 => resp[5].saturating_mul(25),
        AsusBatteryFormat::CarryDiscrete25 => resp[7].saturating_mul(25),
    };
    let charging = resp[10] > 0;

    if raw_pct == 0 && !charging {
        return Some((None, ChargeStatus::Sleeping));
    }

    let pct = raw_pct.min(100);
    let status = if charging {
        if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Discharging
    };

    Some((Some(pct), status))
}

fn parse_asus_keyboard_packet(
    resp: &[u8],
    pct_offset: usize,
) -> Option<(Option<u8>, ChargeStatus)> {
    if resp.len() <= pct_offset.max(9) || resp[1] != 0x12 || resp[2] != 0x01 {
        return None;
    }
    let raw_pct = resp[pct_offset];
    let charging = resp[9] == 1;
    if raw_pct == 0 && !charging {
        return Some((None, ChargeStatus::Sleeping));
    }
    let pct = raw_pct.min(100);
    let status = if charging {
        if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Discharging
    };
    Some((Some(pct), status))
}

fn query_asus_keyboard(
    dev: &HidDeviceEntry,
    report_id: u8,
    pct_offset: usize,
) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let out_len = dev.output_len as usize;
    let in_len = dev.input_len as usize;
    if out_len < 12 || in_len < 12 {
        return None;
    }

    let mut req = vec![0u8; out_len];
    req[0] = report_id;
    req[1] = 0x12;
    req[2] = 0x01;

    let mut resp = vec![0u8; in_len];
    for _ in 0..2 {
        if !handle.write_overlapped(&req, 300) {
            return None;
        }
        for _ in 0..5 {
            let Some(n) = handle.read_overlapped(&mut resp, 300) else {
                break;
            };
            if let Some(parsed) = parse_asus_keyboard_packet(&resp[..n], pct_offset) {
                return Some(parsed);
            }
        }
    }
    None
}

fn poll_asus_keyboards(
    hid_devices: &[HidDeviceEntry],
    blocked: &HashSet<&str>,
) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut resolved_pids = HashSet::new();

    for dev in hid_devices {
        if dev.vid != ASUS_VID || resolved_pids.contains(dev.physical_key()) {
            continue;
        }
        if dev.pid == 0x1ACE {
            let kb_id = format!(
                "hid:{:016x}:kb",
                crate::hid_util::physical_id_hash(dev.physical_key())
            );
            if blocked.contains(kb_id.as_str()) {
                continue;
            }
        }
        if dev.output_len < 64 || dev.input_len < 64 {
            continue;
        }
        let path_lower = dev.path_str.to_ascii_lowercase();
        let Some(spec) = KNOWN_ASUS_KEYBOARDS
            .iter()
            .find(|k| k.pid == dev.pid && path_lower.contains(k.endpoint))
        else {
            continue;
        };

        let Some((percent, status)) = query_asus_keyboard(dev, spec.report_id, spec.pct_offset)
        else {
            continue;
        };
        if percent.is_none() && dev.pid == 0x1ACE {
            // Do not show phantom Omni Keyboard on mouse-only Omni Receivers
            continue;
        }

        resolved_pids.insert(dev.physical_key());
        let name = if !dev.product.is_empty() && dev.pid != 0x1ACE {
            dev.product.clone()
        } else {
            spec.name.to_string()
        };
        out.push(DeviceBattery {
            id: dev.stable_id(format!("asus:kb:{:04x}", dev.pid)),
            name,
            kind: DeviceKind::Keyboard,
            connection: spec.connection,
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

fn query_asus_mouse(
    dev: &HidDeviceEntry,
    report_id: u8,
    format: AsusBatteryFormat,
) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    // Win32 HID WriteFile/ReadFile require exact OutputReportByteLength/InputReportByteLength
    // from HidP_GetCaps (64 bytes on Omni/Harpe II/Keris II Origin, 65 bytes on most other models).
    let out_len = dev.output_len as usize;
    let in_len = dev.input_len as usize;
    if out_len < 11 || in_len < 11 {
        return None;
    }

    let mut req = vec![0u8; out_len];
    req[0] = report_id;
    req[1] = 0x12;
    req[2] = 0x07;

    let mut resp = vec![0u8; in_len];
    for _ in 0..2 {
        if !handle.write_overlapped(&req, 300) {
            return None;
        }
        for _ in 0..6 {
            let Some(n) = handle.read_overlapped(&mut resp, 300) else {
                break;
            };
            if let Some(parsed) = parse_asus_battery_packet(&resp[..n], format) {
                return Some(parsed);
            }
        }
    }
    None
}

pub fn poll_asus(hid_devices: &[HidDeviceEntry], blocked: &HashSet<&str>) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut resolved_pids = HashSet::new();
    let mut sleeping_candidates: Vec<(&str, DeviceBattery)> = Vec::new();

    for dev in hid_devices {
        if dev.vid != ASUS_VID || WIRED_ONLY_PIDS.contains(&dev.pid) {
            continue;
        }
        if dev.pid == 0x1ACE {
            let mouse_id = format!(
                "hid:{:016x}",
                crate::hid_util::physical_id_hash(dev.physical_key())
            );
            if blocked.contains(mouse_id.as_str()) {
                continue;
            }
        }
        if KNOWN_ASUS_KEYBOARDS
            .iter()
            .any(|k| k.pid == dev.pid && k.pid != 0x1ACE)
        {
            continue;
        }
        if resolved_pids.contains(dev.physical_key()) {
            continue;
        }
        // ASUS vendor control endpoints use 64/65-byte input & output reports
        if dev.output_len < 64 || dev.input_len < 64 {
            continue;
        }

        let path_lower = dev.path_str.to_ascii_lowercase();
        let spec = KNOWN_ASUS_MICE.iter().find(|s| s.pid == dev.pid);

        let (report_id, format, connection, fallback_name) = match spec {
            Some(s) => {
                if !path_lower.contains(s.endpoint) {
                    continue;
                }
                (s.report_id, s.format, s.connection, Some(s.name))
            }
            None => {
                // Safe generic fallback for unlisted/future ASUS ROG & TUF wireless mice
                if dev.usage_page < 0xFF00 || !path_lower.contains("mi_00") {
                    continue;
                }
                let prod_lower = dev.product.to_ascii_lowercase();
                // Skip ASUS keyboards/headsets/motherboard Aura controllers
                if prod_lower.contains("keyboard")
                    || prod_lower.contains("azoth")
                    || prod_lower.contains("falchion")
                    || prod_lower.contains("scope")
                    || prod_lower.contains("flare")
                    || prod_lower.contains("claymore")
                    || prod_lower.contains("aura")
                    || prod_lower.contains("headset")
                    || prod_lower.contains("delta")
                    || prod_lower.contains("cetra")
                {
                    continue;
                }
                (
                    0x00,
                    AsusBatteryFormat::DirectPercent,
                    ConnectionType::Wireless24G,
                    None,
                )
            }
        };

        let Some((percent, status)) = query_asus_mouse(dev, report_id, format) else {
            // Remember known wireless receiver as sleeping candidate in case no other collection responds
            if let Some(s) = spec
                && s.connection == ConnectionType::Wireless24G
                && !sleeping_candidates
                    .iter()
                    .any(|(pid, _)| *pid == dev.physical_key())
            {
                let name = if !dev.product.is_empty() && dev.pid != 0x1ACE {
                    dev.product.clone()
                } else {
                    s.name.to_string()
                };
                sleeping_candidates.push((
                    dev.physical_key(),
                    DeviceBattery {
                        id: dev.stable_id(format!("asus:{:04x}", dev.pid)),
                        name,
                        kind: DeviceKind::Mouse,
                        connection: s.connection,
                        percent: None,
                        status: ChargeStatus::Sleeping,
                        container_id: dev.container_id.clone(),
                        eta_minutes: None,
                        since_charge_mins: None,
                        battery_parts: None,
                        history_points: Vec::new(),
                        last_seen: Instant::now(),
                    },
                ));
            }
            continue;
        };

        // For generic unlisted ASUS devices, only emit if we actually got a valid battery reading
        if spec.is_none() && percent.is_none() {
            continue;
        }

        resolved_pids.insert(dev.physical_key());

        let name = if !dev.product.is_empty() && dev.pid != 0x1ACE {
            dev.product.clone()
        } else if let Some(n) = fallback_name {
            n.to_string()
        } else {
            format!("ASUS Wireless Mouse ({:04X})", dev.pid)
        };

        out.push(DeviceBattery {
            id: dev.stable_id(format!("asus:{:04x}", dev.pid)),
            name,
            kind: DeviceKind::Mouse,
            connection,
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

    // Add known wireless receivers that did not respond on any matching collection as Sleeping
    for (pid, dev) in sleeping_candidates {
        if !resolved_pids.contains(&pid) {
            out.push(dev);
        }
    }

    // If an ASUS mouse is actively connected via USB cable, suppress a sleeping ROG Omni Receiver entry
    let has_active_usb = out
        .iter()
        .any(|d| d.connection == ConnectionType::Usb && !d.is_sleeping());
    if has_active_usb {
        out.retain(|d| !(d.id.starts_with("asus:1ace@") && d.is_sleeping()));
    }

    out.extend(poll_asus_keyboards(hid_devices, blocked));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_asus_direct_percent_and_charging() {
        let mut pkt = [0u8; 65];
        pkt[1] = 0x12;
        pkt[2] = 0x07;
        pkt[5] = 74;
        pkt[10] = 0;
        assert_eq!(
            parse_asus_battery_packet(&pkt, AsusBatteryFormat::DirectPercent),
            Some((Some(74), ChargeStatus::Discharging))
        );

        pkt[10] = 1;
        assert_eq!(
            parse_asus_battery_packet(&pkt, AsusBatteryFormat::DirectPercent),
            Some((Some(74), ChargeStatus::Charging))
        );

        pkt[5] = 100;
        assert_eq!(
            parse_asus_battery_packet(&pkt, AsusBatteryFormat::DirectPercent),
            Some((Some(100), ChargeStatus::Full))
        );
    }

    #[test]
    fn parse_asus_legacy_discrete_and_sleeping() {
        let mut pkt = [0u8; 65];
        pkt[1] = 0x12;
        pkt[2] = 0x07;
        pkt[5] = 3;
        assert_eq!(
            parse_asus_battery_packet(&pkt, AsusBatteryFormat::Discrete25),
            Some((Some(75), ChargeStatus::Discharging))
        );

        pkt[5] = 0;
        pkt[7] = 2;
        assert_eq!(
            parse_asus_battery_packet(&pkt, AsusBatteryFormat::CarryDiscrete25),
            Some((Some(50), ChargeStatus::Discharging))
        );

        pkt[7] = 0;
        assert_eq!(
            parse_asus_battery_packet(&pkt, AsusBatteryFormat::DirectPercent),
            Some((None, ChargeStatus::Sleeping))
        );
    }

    #[test]
    fn parse_asus_keyboard_packets() {
        let mut azoth = [0u8; 65];
        azoth[1] = 0x12;
        azoth[2] = 0x01;
        azoth[6] = 88;
        azoth[9] = 0;
        assert_eq!(
            parse_asus_keyboard_packet(&azoth, 6),
            Some((Some(88), ChargeStatus::Discharging))
        );

        azoth[9] = 1;
        assert_eq!(
            parse_asus_keyboard_packet(&azoth, 6),
            Some((Some(88), ChargeStatus::Charging))
        );

        let mut falchion = [0u8; 65];
        falchion[1] = 0x12;
        falchion[2] = 0x01;
        falchion[11] = 62;
        assert_eq!(
            parse_asus_keyboard_packet(&falchion, 11),
            Some((Some(62), ChargeStatus::Discharging))
        );
    }
}
