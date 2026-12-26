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
    match pid {
        0x100A => Some("GameSir G7 Pro"),
        0x1035 | 0x10B7 | 0x10B9 | 0x10C5..=0x10CE | 0x10FD | 0x10FE => Some("GameSir G7 Pro 8K"),
        _ => None,
    }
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
    let mut seen: Option<(u8, u8, u8)> = None;
    let mut request = [0; 64];
    request[..2].copy_from_slice(&[0x0F, 0x0B]);
    let mut reading = interrupt_query(&handle, &request, &mut [0; 64], 400, |report| {
        if seen.is_none() && report.len() >= 37 && report[0] == 0x12 {
            seen = Some((report[0], report[35], report[36]));
        }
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
    });
    if reading.is_none() && device.pid == 0x100A {
        let mut heartbeat = [0; 64];
        heartbeat[..2].copy_from_slice(&[0x0F, 0xF2]);
        reading = interrupt_query(&handle, &heartbeat, &mut [0; 64], 400, |report| {
            if seen.is_none() && report.len() >= 37 && report[0] == 0x12 {
                seen = Some((report[0], report[35], report[36]));
            }
            parse_cyclone2_report(report)
                .map(|(percent, status)| (Some(percent), status, connection))
        });
    }
    crate::diagnostics::protocol_result(&device.path, || match seen {
        Some((id, b35, b36)) => format!("GameSir Connect: id=0x{id:02X} b35={b35} b36={b36}"),
        None => "GameSir Connect: no 0x12 reply".into(),
    });
    reading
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

fn mojhon_read_request(out_len: usize, reg: u8) -> Vec<u8> {
    let mut req = vec![0u8; out_len.max(5)];
    let prefix = usize::from(out_len > 64);
    let cks = 0xA5u8.wrapping_add(0x04).wrapping_add(reg);
    req[prefix..prefix + 4].copy_from_slice(&[0xA5, 0x04, reg, cks]);
    req
}

fn parse_mojhon_frame(report: &[u8], expected_reg: u8) -> Option<&[u8]> {
    let frame = if report.first() == Some(&0x00) {
        &report[1..]
    } else {
        report
    };
    if frame.len() < 4 || frame[0] != 0xA5 || frame[2] != expected_reg {
        return None;
    }
    let total_len = usize::from(frame[1]);
    if !(4..=frame.len()).contains(&total_len) {
        return None;
    }
    let sum = frame[..total_len - 1]
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_add(b));
    if sum != frame[total_len - 1] {
        return None;
    }
    Some(&frame[3..total_len - 1])
}

fn parse_mojhon_battery(report: &[u8]) -> Option<(u8, ChargeStatus)> {
    let &[percent @ 0..=100, flag, ..] = parse_mojhon_frame(report, 0x04)? else {
        return None;
    };
    let status = match flag {
        0x00 => ChargeStatus::Discharging,
        0x01 if percent == 100 => ChargeStatus::Full,
        0x01 => ChargeStatus::Charging,
        _ => ChargeStatus::Unknown,
    };
    Some((percent, status))
}

fn parse_mojhon_identity(report: &[u8]) -> Option<(&'static str, bool)> {
    let payload = parse_mojhon_frame(report, 0xE2)?;
    let raw = payload.get(3..)?;
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let id = std::str::from_utf8(&raw[..end]).ok()?.trim();
    match id {
        "C4_SERVER" => Some(("MOJHON Gale 2", false)),
        "C4_DONGLE" => Some(("MOJHON Gale 2", true)),
        _ => None,
    }
}

/// MOJHON / BIGBIG WON (`E2B7:122C`) wireless controller / 2.4G dongle exposes its
/// vendor protocol on `FFAB:0001` (65-byte reports with a leading `0x00` byte on Windows).
/// XInput reports `BATTERY_TYPE_WIRED` (constant full) for this receiver, so we query
/// register `0x04` (battery + charge flag) and `0xE2` (model identity) directly.
fn read_mojhon(dev: &HidDeviceEntry) -> Option<(&'static str, Reading)> {
    if (dev.usage_page, dev.usage) != (0xFFAB, 0x0001)
        || !(64..=65).contains(&dev.input_len)
        || !(64..=65).contains(&dev.output_len)
    {
        return None;
    }
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let mut reply = vec![0u8; usize::from(dev.input_len)];
    let bat_req = mojhon_read_request(usize::from(dev.output_len), 0x04);
    let mut battery = None;
    for _ in 0..2 {
        battery = interrupt_query(&handle, &bat_req, &mut reply, 450, parse_mojhon_battery);
        if battery.is_some() {
            break;
        }
    }
    let id_req = mojhon_read_request(usize::from(dev.output_len), 0xE2);
    let identity = interrupt_query(&handle, &id_req, &mut reply, 250, parse_mojhon_identity);
    let name = identity
        .map(|(n, _)| n)
        .unwrap_or("MOJHON Wireless Controller");
    if let Some((pct, status)) = battery {
        return Some((name, (Some(pct), status, ConnectionType::Wireless24G)));
    }
    if let Some((id_name, true)) = identity {
        return Some((
            id_name,
            (None, ChargeStatus::Sleeping, ConnectionType::Wireless24G),
        ));
    }
    None
}

enum Gamepad {
    Mojhon,
    Named(&'static str, fn(&HidDeviceEntry) -> Option<Reading>),
}

fn profile(dev: &HidDeviceEntry) -> Option<Gamepad> {
    use Gamepad::Named;
    Some(match (dev.vid, dev.pid) {
        (0xE2B7, 0x122C) => Gamepad::Mojhon,
        (0x3537, 0x100B) => Named("GameSir Cyclone 2", read_cyclone2),
        (0x3537, pid) => Named(gamesir_g7_pro_name(pid)?, read_g7_pro),
        (0x2DC8, pid) if !dev.product.to_ascii_lowercase().contains("retro 87") => {
            Named(eight_bit_do_name(pid)?, read_8bitdo)
        }
        (0x37D7, 0x2401) => Named("Flydigi Vader 5 Pro", read_flydigi),
        (0x37D7, 0x2501) => Named("Flydigi Apex 5", read_flydigi),
        (0x37D7, 0x2502) => Named("Flydigi Apex 6", read_flydigi),
        _ => return None,
    })
}

pub(super) fn supports(dev: &HidDeviceEntry) -> bool {
    profile(dev).is_some()
}

pub(super) fn poll(entries: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut seen = HashSet::new();
    let mut devices = Vec::new();
    for dev in entries {
        if seen.contains(dev.physical_key()) {
            continue;
        }
        let reading = match profile(dev) {
            Some(Gamepad::Mojhon) => read_mojhon(dev),
            Some(Gamepad::Named(name, read)) => read(dev).map(|value| (name, value)),
            None => continue,
        };
        let Some((name, (percent, status, connection))) = reading else {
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
    fn gamesir_g7_pro_100a_is_supported_and_named() {
        let dev = HidDeviceEntry {
            path: vec![],
            path_str: r"\\?\hid#vid_3537&pid_100a&mi_01&col04#test".into(),
            vid: 0x3537,
            pid: 0x100A,
            usage_page: 0xFFF0,
            usage: 0x0040,
            input_len: 64,
            output_len: 64,
            feature_len: 0,
            product: "Xbox 360 Controller for Windows".into(),
            container_id: None,
        };
        assert!(supports(&dev));
        assert_eq!(gamesir_g7_pro_name(0x100A), Some("GameSir G7 Pro"));

        let mut report = [0u8; 64];
        report[0] = 0x12;
        report[1] = 0x80;
        report[35] = 0;
        report[36] = 68;
        assert_eq!(parse_g7_pro_report(&report), Some((68, false)));
        assert_eq!(
            parse_cyclone2_report(&report),
            Some((68, ChargeStatus::Discharging))
        );
    }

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

    #[test]
    fn mojhon_decodes_battery_and_identity_frames() {
        let bat_req = mojhon_read_request(65, 0x04);
        assert_eq!(&bat_req[..5], &[0x00, 0xA5, 0x04, 0x04, 0xAD]);
        let id_req = mojhon_read_request(65, 0xE2);
        assert_eq!(&id_req[..5], &[0x00, 0xA5, 0x04, 0xE2, 0x8B]);

        assert_eq!(
            parse_mojhon_battery(&[0x00, 0xA5, 0x06, 0x04, 0x12, 0x00, 0xC1]),
            Some((18, ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_mojhon_battery(&[0x00, 0xA5, 0x06, 0x04, 0x24, 0x01, 0xD4]),
            Some((36, ChargeStatus::Charging))
        );
        assert_eq!(
            parse_mojhon_battery(&[0x00, 0xA5, 0x06, 0x04, 0x64, 0x01, 0x14]),
            Some((100, ChargeStatus::Full))
        );
        // Corrupted checksum, wrong register, out-of-range percentage
        assert_eq!(
            parse_mojhon_battery(&[0x00, 0xA5, 0x06, 0x04, 0x24, 0x01, 0xD5]),
            None
        );
        assert_eq!(
            parse_mojhon_battery(&[0x00, 0xA5, 0x06, 0x0B, 0x24, 0x01, 0xDB]),
            None
        );
        assert_eq!(
            parse_mojhon_battery(&[0x00, 0xA5, 0x06, 0x04, 101, 0x00, 0x14]),
            None
        );

        let build_id = |name: &[u8]| {
            let total = (6 + name.len() + 1) as u8;
            let mut frame = vec![0x00, 0xA5, total, 0xE2, 0x58, 0x52, 0x00];
            frame.extend_from_slice(name);
            let sum = frame[1..].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
            frame.push(sum);
            frame
        };
        assert_eq!(
            parse_mojhon_identity(&build_id(b"C4_SERVER")),
            Some(("MOJHON Gale 2", false))
        );
        assert_eq!(
            parse_mojhon_identity(&build_id(b"C4_DONGLE")),
            Some(("MOJHON Gale 2", true))
        );
    }
}
