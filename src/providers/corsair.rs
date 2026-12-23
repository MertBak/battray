use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const CORSAIR_VID: u16 = 0x1B1C;
const CORSAIR_BRAGI_USAGE_PAGE: u16 = 0xFF42;
const BRAGI_MAGIC: u8 = 0x08;
const BRAGI_GET: u8 = 0x02;
const BRAGI_PROP_BATTERY_LEVEL: u8 = 0x0F;
const BRAGI_PROP_BATTERY_STATUS: u8 = 0x10;
const BRAGI_PROP_SUBDEVICE_BITFIELD: u8 = 0x36;

/// Corsair Void / Void Pro / Void Elite / HS70 / HS70 Pro wireless headsets.
const CORSAIR_VOID_PIDS: &[u16] = &[
    0x0A14, 0x0A16, 0x0A17, 0x0A1A, 0x0A1D, 0x0A2B, 0x0A38, 0x0A4F, 0x0A51, 0x0A52, 0x0A55, 0x0A56,
    0x0A75, 0x1B1C, 0x1B23, 0x1B27, 0x1B29, 0x1B2A,
];

struct CorsairMouseSpec {
    pid: u16,
    name: &'static str,
    is_dongle: bool,
}

/// Corsair Bragi & Slipstream wireless mice (2.4 GHz dongles & USB wired charging).
const CORSAIR_BRAGI_MICE: &[CorsairMouseSpec] = &[
    CorsairMouseSpec {
        pid: 0x1BA6,
        name: "Corsair Slipstream Wireless Mouse",
        is_dongle: true,
    },
    CorsairMouseSpec {
        pid: 0x1B81,
        name: "Corsair Dark Core RGB Pro",
        is_dongle: true,
    },
    CorsairMouseSpec {
        pid: 0x1B80,
        name: "Corsair Dark Core RGB Pro",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1B7F,
        name: "Corsair Dark Core RGB Pro SE",
        is_dongle: true,
    },
    CorsairMouseSpec {
        pid: 0x1B7E,
        name: "Corsair Dark Core RGB Pro SE",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1B66,
        name: "Corsair Ironclaw RGB Wireless",
        is_dongle: true,
    },
    CorsairMouseSpec {
        pid: 0x1B4C,
        name: "Corsair Ironclaw RGB Wireless",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1B65,
        name: "Corsair Harpoon RGB Wireless",
        is_dongle: true,
    },
    CorsairMouseSpec {
        pid: 0x1B5E,
        name: "Corsair Harpoon RGB Wireless",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1B96,
        name: "Corsair Katar Pro Wireless",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1B99,
        name: "Corsair Sabre RGB Pro Wireless",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1BB5,
        name: "Corsair M65 RGB Ultra Wireless",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1BD4,
        name: "Corsair Darkstar Wireless",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1BDB,
        name: "Corsair Nightsabre Wireless",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1BE3,
        name: "Corsair Scimitar Elite Wireless",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1BF0,
        name: "Corsair M75 Air Wireless",
        is_dongle: false,
    },
    CorsairMouseSpec {
        pid: 0x1BF4,
        name: "Corsair M75 Wireless",
        is_dongle: false,
    },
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

fn headset_name(pid: u16, product: &str) -> String {
    let product = product.trim();
    if !product.is_empty() && !product.eq_ignore_ascii_case("Hid Interface") {
        product.to_owned()
    } else if pid == 0x0A55 {
        "Corsair VOID RGB ELITE Wireless".into()
    } else {
        format!("Corsair Wireless Headset ({pid:04X})")
    }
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
            crate::diagnostics::protocol_result(&dev.path, || {
                format!(
                    "Corsair headset level={} state=0x{:02X}",
                    resp[2] & 0x7F,
                    resp[4]
                )
            });
            return parse_corsair_void_packet(&resp[..n]);
        }
    }
    None
}

fn parse_bragi_property_reply(resp: &[u8]) -> Option<u32> {
    // Windows ReadFile prepends report ID 0x00 on unnumbered collections; handle both offsets.
    let body = if resp.len() >= 7 && resp[0] == 0x00 && resp[2] == BRAGI_GET {
        &resp[1..]
    } else if resp.len() >= 6 && resp[1] == BRAGI_GET {
        resp
    } else {
        return None;
    };

    // body[2] is the Bragi error code (0 == success)
    if body[2] != 0 {
        return None;
    }
    Some((body[3] as u32) | ((body[4] as u32) << 8) | ((body[5] as u32) << 16))
}

fn bragi_decode_battery(
    raw_level: u32,
    raw_status: Option<u32>,
) -> Option<(Option<u8>, ChargeStatus)> {
    if raw_level > 1000 {
        return None;
    }
    let pct = (((raw_level + 5) / 10).min(100)) as u8;
    let status = match raw_status {
        Some(1) => {
            if pct >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        Some(3) => ChargeStatus::Full,
        _ => ChargeStatus::Discharging,
    };
    Some((Some(pct), status))
}

fn bragi_get_property(
    handle: &HidHandle,
    out_len: usize,
    in_len: usize,
    target_magic: u8,
    prop: u8,
) -> Option<u32> {
    let mut req = vec![0u8; out_len];
    if out_len >= 65 {
        req[0] = 0x00;
        req[1] = target_magic;
        req[2] = BRAGI_GET;
        req[3] = prop;
    } else {
        req[0] = target_magic;
        req[1] = BRAGI_GET;
        req[2] = prop;
    }

    if !handle.write_overlapped(&req, 250) {
        return None;
    }

    let mut resp = vec![0u8; in_len];
    for _ in 0..4 {
        let Some(n) = handle.read_overlapped(&mut resp, 250) else {
            break;
        };
        if let Some(val) = parse_bragi_property_reply(&resp[..n]) {
            return Some(val);
        }
    }
    None
}

fn poll_corsair_bragi_mouse(
    dev: &HidDeviceEntry,
    is_dongle: bool,
) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let out_len = dev.output_len as usize;
    let in_len = dev.input_len as usize;
    if out_len < 64 || in_len < 64 {
        return None;
    }

    let mut targets: Vec<u8> = Vec::new();
    if is_dongle {
        if let Some(mask) = bragi_get_property(
            &handle,
            out_len,
            in_len,
            BRAGI_MAGIC,
            BRAGI_PROP_SUBDEVICE_BITFIELD,
        ) {
            for sub_id in 1u8..=6u8 {
                if (mask & (1u32 << sub_id)) != 0 {
                    targets.push(BRAGI_MAGIC | sub_id);
                }
            }
        }
        if targets.is_empty() {
            targets.push(BRAGI_MAGIC | 1);
        }
    } else {
        targets.push(BRAGI_MAGIC);
    }

    for magic in targets {
        if let Some(level) =
            bragi_get_property(&handle, out_len, in_len, magic, BRAGI_PROP_BATTERY_LEVEL)
        {
            let status =
                bragi_get_property(&handle, out_len, in_len, magic, BRAGI_PROP_BATTERY_STATUS);
            if let Some(decoded) = bragi_decode_battery(level, status) {
                return Some(decoded);
            }
        }
    }

    if is_dongle {
        Some((None, ChargeStatus::Sleeping))
    } else {
        None
    }
}

pub fn poll_corsair(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen_pids = HashSet::new();
    let mut resolved_mouse_pids = HashSet::new();
    let mut sleeping_mice: Vec<(&str, DeviceBattery)> = Vec::new();

    for dev in hid_devices {
        if dev.vid != CORSAIR_VID {
            continue;
        }

        // Corsair Void / HS70 wireless headsets (UsagePage 0xFFC5)
        if CORSAIR_VOID_PIDS.contains(&dev.pid) {
            if dev.usage_page != 0xFFC5 || dev.usage != 0x0001 {
                continue;
            }
            if seen_pids.contains(dev.physical_key()) {
                continue;
            }
            if let Some((percent, status)) = poll_corsair_void(dev) {
                seen_pids.insert(dev.physical_key());
                let name = headset_name(dev.pid, &dev.product);
                out.push(DeviceBattery {
                    id: dev.stable_id(format!("corsair:{:04x}", dev.pid)),
                    name,
                    kind: DeviceKind::Headset,
                    connection: ConnectionType::Wireless24G,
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
            continue;
        }

        // Corsair Bragi & Slipstream wireless mice (UsagePage 0xFF42)
        if let Some(mspec) = CORSAIR_BRAGI_MICE.iter().find(|m| m.pid == dev.pid) {
            if resolved_mouse_pids.contains(dev.physical_key()) {
                continue;
            }
            if dev.usage_page != CORSAIR_BRAGI_USAGE_PAGE
                || dev.output_len < 64
                || dev.input_len < 64
            {
                continue;
            }

            let name = if !dev.product.is_empty() && dev.pid != 0x1BA6 {
                dev.product.clone()
            } else {
                mspec.name.to_string()
            };
            let connection = if mspec.is_dongle {
                ConnectionType::Wireless24G
            } else {
                ConnectionType::Usb
            };

            if let Some((percent, status)) = poll_corsair_bragi_mouse(dev, mspec.is_dongle) {
                if percent.is_some() {
                    resolved_mouse_pids.insert(dev.physical_key());
                    out.push(DeviceBattery {
                        id: dev.stable_id(format!("corsair:{:04x}", dev.pid)),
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
                } else if mspec.is_dongle
                    && !sleeping_mice
                        .iter()
                        .any(|(pid, _)| *pid == dev.physical_key())
                {
                    sleeping_mice.push((
                        dev.physical_key(),
                        DeviceBattery {
                            id: dev.stable_id(format!("corsair:{:04x}", dev.pid)),
                            name,
                            kind: DeviceKind::Mouse,
                            connection,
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
            }
        }
    }

    for (pid, dev) in sleeping_mice {
        if !resolved_mouse_pids.contains(&pid) {
            out.push(dev);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headset_names_replace_placeholder_products_only() {
        assert_eq!(
            headset_name(0x0A55, "Hid Interface"),
            "Corsair VOID RGB ELITE Wireless"
        );
        assert_eq!(headset_name(0x0A55, "Custom Headset"), "Custom Headset");
        assert_eq!(
            headset_name(0x0A14, "HID interface"),
            "Corsair Wireless Headset (0A14)"
        );
    }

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

    #[test]
    fn parse_corsair_bragi_battery_level_and_status() {
        // Raw 950 (0x03B6) -> 95%
        let pkt = [0x00, 0x09, BRAGI_GET, 0x00, 0xB6, 0x03, 0x00];
        let raw = parse_bragi_property_reply(&pkt).unwrap();
        assert_eq!(raw, 950);
        assert_eq!(
            bragi_decode_battery(raw, Some(2)),
            Some((Some(95), ChargeStatus::Discharging))
        );
        assert_eq!(
            bragi_decode_battery(raw, Some(1)),
            Some((Some(95), ChargeStatus::Charging))
        );
        assert_eq!(
            bragi_decode_battery(1000, Some(1)),
            Some((Some(100), ChargeStatus::Full))
        );
    }

    #[test]
    fn parse_corsair_bragi_error_rejected() {
        let err_pkt = [0x00, 0x09, BRAGI_GET, 0x05, 0x00, 0x00, 0x00];
        assert_eq!(parse_bragi_property_reply(&err_pkt), None);
    }
}
