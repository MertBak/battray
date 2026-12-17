use std::collections::HashSet;
use std::time::Instant;

use super::oem::interrupt_query;
use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

type Reading = (Option<u8>, ChargeStatus, ConnectionType);

fn eight_bit_do_name(pid: u16) -> Option<&'static str> {
    Some(match pid {
        0x310B | 0x6012 | 0x6013 => "8BitDo Ultimate 2 Wireless",
        0x202E | 0x202F => "8BitDo Ultimate 3-mode",
        0x301A | 0x301B | 0x310A => "8BitDo Ultimate 2C Wireless",
        0x3012 | 0x3013 | 0x3109 => "8BitDo Ultimate 2.4G",
        0x6007 => "8BitDo Ultimate Bluetooth",
        0x6009 => "8BitDo Pro 3",
        0x6003 | 0x6006 => "8BitDo Pro 2",
        0x6001 | 0x6101 => "8BitDo SN30 Pro",
        0x6000 | 0x6100 => "8BitDo SF30 Pro",
        0x3106 => "8BitDo Wireless Controller",
        _ => return None,
    })
}

fn decode_8bitdo_input(report: &[u8], minimum: usize) -> Option<(u8, ChargeStatus)> {
    if report.len() < minimum || !matches!(report[0], 1 | 4) {
        return None;
    }
    let value = report[14];
    let level = value & 0x7F;
    let status = if value & 0x80 == 0 {
        ChargeStatus::Discharging
    } else if level == 100 {
        ChargeStatus::Full
    } else {
        ChargeStatus::Charging
    };
    (level <= 100).then_some((level, status))
}

/// The GameSir G7 Pro 8K family answers on its `FFF0:0040` GameSir Connect collection
/// (issue #13, HaloBattery's G7ProCE table): the pad never sends the status report on its
/// own, so the read-only "read current profile" request `0F 0B` is written and the
/// `0x12` input report arrives with the charge state in byte 35 and the level in byte 36.
/// XInput and Windows.Gaming.Input both answer this family with a constant full battery.
fn gamesir_g7_pro_name(pid: u16) -> Option<&'static str> {
    matches!(
        pid,
        0x1035 | 0x10B7 | 0x10B9 | 0x10C5..=0x10CE | 0x10FD | 0x10FE
    )
    .then_some("GameSir G7 Pro 8K")
}

fn parse_g7_pro_report(report: &[u8]) -> Option<(u8, bool)> {
    if report.len() != 64 || report[0] != 0x12 || report[36] > 100 {
        return None;
    }
    // An unpaired receiver can stream the report id followed entirely by zeros.
    if report[1..].iter().all(|&byte| byte == 0) {
        return None;
    }
    Some((report[36], report[35] & 1 != 0))
}

fn read_g7_pro(device: &HidDeviceEntry) -> Option<Reading> {
    if (device.usage_page, device.usage) != (0xFFF0, 0x0040)
        || (device.input_len, device.output_len) != (64, 64)
    {
        return None;
    }
    let connection = match device.pid {
        0x10C5 | 0x10B7 | 0x10C7 | 0x10C9 | 0x10CB | 0x10CD | 0x10FD => ConnectionType::Usb,
        _ => ConnectionType::Wireless24G,
    };
    let handle = HidHandle::open_rw_overlapped(&device.path)?;
    let mut request = [0; 64];
    request[..2].copy_from_slice(&[0x0F, 0x0B]);
    interrupt_query(&handle, &request, &mut [0; 64], 400, |report| {
        parse_g7_pro_report(report).map(|(percent, charging)| {
            let status = if charging {
                if percent == 100 {
                    ChargeStatus::Full
                } else {
                    ChargeStatus::Charging
                }
            } else {
                ChargeStatus::Discharging
            };
            (Some(percent), status, connection)
        })
    })
}

/// The GameSir Cyclone 2 on its 2.4 GHz dongle (issue #14, confirmed against BatteryDeck
/// and GameSir Connect) shares the `FFF0:0040` Connect collection with the G7 Pro 8K family
/// but streams its status after the heartbeat `0F F2` instead: charge state in byte 35
/// (0 discharging, 2 full, other charging) and the level in byte 36.
fn parse_cyclone2_report(report: &[u8]) -> Option<(u8, ChargeStatus)> {
    if report.len() != 64 || report[0] != 0x12 || report[36] > 100 {
        return None;
    }
    // The pad keeps streaming while idle: only reject a report whose stick block is empty,
    // so an unpaired dongle's all-zero frame never reads as 0 %.
    if report[1..5].iter().all(|&byte| byte == 0) {
        return None;
    }
    let status = match report[35] {
        0 => ChargeStatus::Discharging,
        2 => ChargeStatus::Full,
        _ => ChargeStatus::Charging,
    };
    Some((report[36], status))
}

fn read_cyclone2(device: &HidDeviceEntry) -> Option<Reading> {
    if (device.usage_page, device.usage) != (0xFFF0, 0x0040)
        || (device.input_len, device.output_len) != (64, 64)
    {
        return None;
    }
    let handle = HidHandle::open_rw_overlapped(&device.path)?;
    let mut heartbeat = [0; 64];
    heartbeat[..2].copy_from_slice(&[0x0F, 0xF2]);
    interrupt_query(&handle, &heartbeat, &mut [0; 64], 400, |report| {
        parse_cyclone2_report(report)
            .map(|(percent, status)| (Some(percent), status, ConnectionType::Wireless24G))
    })
}

fn vendor_8bitdo_value(report: &[u8], command: u8, count: u8) -> Option<u8> {
    let [2, 4, 4, 0, echo, 1, size, ..] = report else {
        return None;
    };
    if report.len() != 64 || *echo != command || *size != count {
        return None;
    }
    Some(report[18])
}

fn read_8bitdo(device: &HidDeviceEntry) -> Option<Reading> {
    let bluetooth = crate::diagnostics::interface_name(&device.path_str).ends_with("bt");
    if (device.usage_page, device.usage) == (1, 5) {
        let min = if device.pid == 0x6012 { 34 } else { 15 };
        if !(min..=128).contains(&usize::from(device.input_len)) {
            return None;
        }
        let handle = HidHandle::open_read(&device.path, true)?;
        let mut buffer = vec![0; usize::from(device.input_len)];
        let deadline = Instant::now() + std::time::Duration::from_millis(430);
        let (percent, status) =
            super::oem::read_interrupt(&handle, &mut buffer, deadline, |reply| {
                decode_8bitdo_input(reply, min)
            })?;
        let connection = if bluetooth {
            ConnectionType::Bluetooth
        } else if device.pid == 0x3106 {
            ConnectionType::Usb
        } else {
            ConnectionType::Wireless24G
        };
        return Some((Some(percent), status, connection));
    }

    if device.pid != 0x310B
        || device.usage != 1
        || !matches!(device.usage_page, 0xFF7A | 0xFFA0)
        || (device.input_len, device.output_len) != (64, 64)
    {
        return None;
    }
    let handle = HidHandle::open_rw_overlapped(&device.path)?;
    let query = |command, count| {
        let mut request = [0; 64];
        request[..4].copy_from_slice(&[0x81, 4, command, 1]);
        if command == 0x21 {
            request[6] = 6;
        }
        interrupt_query(&handle, &request, &mut [0; 64], 380, |reply| {
            vendor_8bitdo_value(reply, command, count)
        })
    };
    let percent = match query(0x20, 1)? {
        0 => {
            return Some((
                None,
                ChargeStatus::Disconnected,
                ConnectionType::Wireless24G,
            ));
        }
        1 => query(0x21, 6)?,
        _ => return None,
    };
    (percent > 0 && percent <= 100).then_some((
        Some(percent),
        ChargeStatus::Unknown,
        ConnectionType::Wireless24G,
    ))
}

fn flydigi_payload(report: &[u8], command: u8) -> Option<&[u8]> {
    let payload = match report {
        [0 | 4, 0x5A, 0xA5, ..] => &report[1..],
        _ => report,
    };
    payload
        .starts_with(&[0x5A, 0xA5, command])
        .then_some(payload)
}

fn parse_flydigi(payload: &[u8], pid: u16, modern: bool) -> Option<Reading> {
    if payload.len() < 12 {
        return None;
    }
    let model = payload[5];
    let max = match (pid, model) {
        (0x2401, 130) | (0x2501, 128 | 129 | 133..=135) => 5,
        (0x2502, 149 | 150 | 152) => 10,
        _ => return None,
    };
    let level = payload[11] & 0x0F;
    let connection = match (modern, payload[6]) {
        (true, 1) | (false, 2) => ConnectionType::Wireless24G,
        (true, 0) | (false, 1) => ConnectionType::Usb,
        _ => return None,
    };
    if level > max {
        return None;
    }
    let status = match payload[11] >> 4 {
        0 => ChargeStatus::Discharging,
        1 => ChargeStatus::Charging,
        2 => return Some((Some(100), ChargeStatus::Full, connection)),
        _ => return None,
    };
    Some((Some(level * (100 / max)), status, connection))
}

fn read_flydigi(dev: &HidDeviceEntry) -> Option<Reading> {
    if (dev.usage_page, dev.usage) != (0xFFA0, 1)
        || !(12..=128).contains(&dev.input_len)
        || !(6..=128).contains(&dev.output_len)
    {
        return None;
    }
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let id = if dev.pid == 0x2501 { 3 } else { 0 };
    let mut request = vec![0; usize::from(dev.output_len)];
    let mut reply = vec![0; usize::from(dev.input_len)];
    request[..6].copy_from_slice(&[id, 0x5A, 0xA5, 7, 0, 0]);
    let modern = interrupt_query(&handle, &request, &mut reply, 400, |frame| {
        Some(flydigi_payload(frame, 7)?.get(3..5)? == [1, 0])
    })
    .unwrap_or(false);
    request[3..5].copy_from_slice(&[1, 2]);
    interrupt_query(&handle, &request, &mut reply, 650, |frame| {
        parse_flydigi(flydigi_payload(frame, 1)?, dev.pid, modern)
    })
}

pub(super) fn poll(entries: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut seen = HashSet::new();
    let mut devices = Vec::new();
    for dev in entries {
        let (name, read) = match (dev.vid, dev.pid) {
            (0x3537, 0x100B) => (
                "GameSir Cyclone 2",
                read_cyclone2 as fn(&HidDeviceEntry) -> Option<Reading>,
            ),
            (0x3537, pid) => {
                let Some(name) = gamesir_g7_pro_name(pid) else {
                    continue;
                };
                (name, read_g7_pro as fn(&HidDeviceEntry) -> Option<Reading>)
            }
            (0x2DC8, pid) if !dev.product.to_ascii_lowercase().contains("retro 87") => {
                let Some(name) = eight_bit_do_name(pid) else {
                    continue;
                };
                (name, read_8bitdo as fn(&HidDeviceEntry) -> Option<Reading>)
            }
            (0x37D7, 0x2401) => (
                "Flydigi Vader 5 Pro",
                read_flydigi as fn(&HidDeviceEntry) -> Option<Reading>,
            ),
            (0x37D7, 0x2501) => (
                "Flydigi Apex 5",
                read_flydigi as fn(&HidDeviceEntry) -> Option<Reading>,
            ),
            (0x37D7, 0x2502) => (
                "Flydigi Apex 6",
                read_flydigi as fn(&HidDeviceEntry) -> Option<Reading>,
            ),
            _ => continue,
        };
        if seen.contains(dev.physical_key()) {
            continue;
        }
        let Some((percent, status, connection)) = read(dev) else {
            continue;
        };
        seen.insert(dev.physical_key());
        devices.push(DeviceBattery {
            id: dev.stable_id(format!("controller:{:04x}:{:04x}", dev.vid, dev.pid)),
            name: name.into(),
            kind: DeviceKind::Gamepad,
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
    devices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyclone2_decodes_status_and_rejects_the_unpaired_frame() {
        let mut report = [0; 64];
        report[0] = 0x12;
        report[1..5].fill(0x80);
        report[35] = 0;
        report[36] = 35;
        assert_eq!(
            parse_cyclone2_report(&report),
            Some((35, ChargeStatus::Discharging))
        );
        report[35] = 2;
        report[36] = 100;
        assert_eq!(
            parse_cyclone2_report(&report),
            Some((100, ChargeStatus::Full))
        );
        report[35] = 1;
        report[36] = 72;
        assert_eq!(
            parse_cyclone2_report(&report),
            Some((72, ChargeStatus::Charging))
        );
        report[36] = 101;
        assert_eq!(parse_cyclone2_report(&report), None);
        report[36] = 50;
        report[0] = 0;
        assert_eq!(parse_cyclone2_report(&report), None);
        report[0] = 0x12;
        report[1..5].fill(0);
        assert_eq!(parse_cyclone2_report(&report), None);
    }

    #[test]
    fn ultimate_two_requires_new_firmware_length() {
        let mut packet = [0; 34];
        packet[0] = 4;
        packet[14] = 0x80 | 76;
        assert_eq!(
            decode_8bitdo_input(&packet, 34),
            Some((76, ChargeStatus::Charging))
        );
        assert_eq!(decode_8bitdo_input(&packet[..15], 34), None);
        assert_eq!(
            decode_8bitdo_input(&packet[..15], 15),
            Some((76, ChargeStatus::Charging))
        );
    }

    #[test]
    fn reads_g7_pro_charge_and_rejects_placeholders() {
        // Captured from the G7 Pro 8K family on the `FFF0:0040` collection after `0F 0B`.
        let mut report = [0; 64];
        report[0] = 0x12;
        report[35] = 0x01;
        report[36] = 60;
        assert_eq!(parse_g7_pro_report(&report), Some((60, true)));
        report[35] = 0;
        assert_eq!(parse_g7_pro_report(&report), Some((60, false)));
        report[36] = 101;
        assert_eq!(parse_g7_pro_report(&report), None);
        report[36] = 77;
        report[0] = 0x10;
        assert_eq!(parse_g7_pro_report(&report), None);
        report[0] = 0x13;
        assert_eq!(parse_g7_pro_report(&report), None);
        report[0] = 0x12;
        report[36] = 0;
        assert_eq!(parse_g7_pro_report(&report), None);
    }

    #[test]
    fn g7_pro_ids_map_to_the_family() {
        assert_eq!(gamesir_g7_pro_name(0x10B9), Some("GameSir G7 Pro 8K"));
        assert_eq!(gamesir_g7_pro_name(0x10C5), Some("GameSir G7 Pro 8K"));
        assert_eq!(gamesir_g7_pro_name(0x1035), Some("GameSir G7 Pro 8K"));
        assert_eq!(gamesir_g7_pro_name(0x10B8), None);
        assert_eq!(gamesir_g7_pro_name(0x100E), None);
    }

    #[test]
    fn flydigi_validates_model_and_maps_dual_resolution() {
        let mut packet = [4, 0x5A, 0xA5, 1, 0, 0, 130, 1, 0, 0, 0, 0, 0x14];
        let response = flydigi_payload(&packet, 1).unwrap();
        assert_eq!(
            parse_flydigi(response, 0x2401, true),
            Some((
                Some(80),
                ChargeStatus::Charging,
                ConnectionType::Wireless24G
            ))
        );
        assert_eq!(parse_flydigi(response, 0x2501, true), None);
        packet[6] = 149;
        assert_eq!(
            parse_flydigi(flydigi_payload(&packet, 1).unwrap(), 0x2502, true),
            Some((
                Some(40),
                ChargeStatus::Charging,
                ConnectionType::Wireless24G
            ))
        );
    }
}
