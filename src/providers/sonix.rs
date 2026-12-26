use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

fn receiver_interface(vid: u16, pid: u16) -> Option<Option<&'static str>> {
    match (vid, pid) {
        (0x05AC, 0x024F) | (0x0C45, 0xFEFE | 0xFDFD) => Some(Some("mi_03")),
        (0x342D, 0xE411) => Some(Some("mi_01")),
        (0x342D, 0xE489) | (0x388D, 0x0002) => Some(Some("mi_02")),
        (
            0x342D,
            0xE407 | 0xE471 | 0xE479 | 0xE485 | 0xE487 | 0xE49F | 0xE4BC | 0xE4C2 | 0xE4C5 | 0xE51A
            | 0xE537 | 0xEA80,
        )
        | (0x373B, 0x1053 | 0x111F | 0x1151 | 0x1193 | 0x11FF)
        | (0x36B0, 0x2003 | 0x3005 | 0x3035 | 0x30BD | 0x3122)
        | (0x362D, 0xD028 | 0xD030 | 0xD101 | 0xD107)
        | (0x0DB0, 0x0CA0 | 0x8A8F)
        | (0x19F5, 0x3245 | 0x32F5)
        | (0xFFFE, 0x003D | 0x0047)
        | (0x6D66, 0x8572 | 0x8888)
        | (0x388D, 0x0003)
        | (0x55D4, 0x0664) => Some(None),
        _ => None,
    }
}

pub(super) fn matches(entry: &HidDeviceEntry) -> bool {
    (
        entry.usage_page,
        entry.usage,
        entry.input_len,
        entry.output_len,
    ) == (0xFF60, 0x61, 33, 33)
        && receiver_interface(entry.vid, entry.pid).is_some_and(|interface| {
            interface.is_none_or(|want| {
                crate::diagnostics::interface_name(&entry.path_str).starts_with(want)
            })
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SonixReply {
    Percent(u8),
    EmptyZero,
}

fn sonix_checksum(report: &[u8]) -> u8 {
    report[1..32]
        .iter()
        .fold(0u8, |sum, value| sum.wrapping_add(*value))
}

fn parse_battery_query(report: &[u8], flow2: bool) -> Option<SonixReply> {
    let [0, 0x20, 1, 0, percent @ 0..=100, ..] = report else {
        return None;
    };
    if report.len() != 33 {
        return None;
    }
    if flow2 {
        if report[5..10] != [1, b'L', b'F', b'2', 1] || sonix_checksum(report) != report[32] {
            return None;
        }
        return Some(SonixReply::Percent(*percent));
    }
    if *percent == 0 {
        // Some receivers echo a zero-filled status while off or when 0x20 0x01 is unused;
        // return immediately so interrupt_query does not wait out the full 500ms timeout.
        return Some(SonixReply::EmptyZero);
    }
    Some(SonixReply::Percent(*percent))
}

fn flow2_receiver(entry: &HidDeviceEntry, inventory: &[HidDeviceEntry]) -> bool {
    let Some(container) = entry.container_id.as_deref() else {
        return false;
    };
    inventory.iter().any(|other| {
        (other.vid, other.pid, other.usage_page, other.usage) == (entry.vid, entry.pid, 1, 0)
            && other.container_id.as_deref() == Some(container)
            && other.input_len == 64
            && other.output_len == 64
            && other.feature_len == 0
            && crate::diagnostics::interface_name(&other.path_str).starts_with("mi_00")
    })
}

fn format_hex_prefix(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn poll(inventory: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut devices = Vec::new();
    let mut seen = HashSet::new();

    for entry in inventory.iter().filter(|entry| matches(entry)) {
        let flow2 = (entry.vid, entry.pid) == (0x388D, 2);
        if seen.contains(entry.physical_key()) || flow2 && !flow2_receiver(entry, inventory) {
            continue;
        }
        let Some(handle) = HidHandle::open_rw_overlapped(&entry.path) else {
            continue;
        };
        let mut request = [0; 33];
        request[1] = 0x20;
        request[2] = 1;
        request[32] = 0x21;
        let mut first_reply: Option<[u8; 8]> = None;
        let result = super::oem::interrupt_query(&handle, &request, &mut [0; 33], 500, |reply| {
            if first_reply.is_none() && reply.len() >= 8 {
                let mut buf = [0u8; 8];
                buf.copy_from_slice(&reply[..8]);
                first_reply = Some(buf);
            }
            parse_battery_query(reply, flow2)
        });
        crate::diagnostics::protocol_result(&entry.path, || match first_reply {
            Some(bytes) => format!("SONiX 20 01: {}", format_hex_prefix(&bytes)),
            None => "SONiX 20 01: no reply".into(),
        });
        let Some(SonixReply::Percent(percent)) = result else {
            continue;
        };
        seen.insert(entry.physical_key());
        let name = if flow2 {
            "Lofree Flow2 84".into()
        } else if entry.product.trim().is_empty() {
            format!("Wireless Keyboard ({:04X}:{:04X})", entry.vid, entry.pid)
        } else {
            entry.product.clone()
        };
        devices.push(DeviceBattery {
            id: entry.stable_id(format!("sonix:{:04x}:{:04x}", entry.vid, entry.pid)),
            name,
            kind: DeviceKind::Keyboard,
            connection: ConnectionType::Wireless24G,
            percent: Some(percent),
            status: ChargeStatus::Unknown,
            container_id: entry.container_id.clone(),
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
    fn rejects_empty_echoes_and_checks_the_custom_firmware_signature() {
        let mut reply = [0; 33];
        reply[..5].copy_from_slice(&[0, 0x20, 1, 0, 54]);
        assert_eq!(
            parse_battery_query(&reply, false),
            Some(SonixReply::Percent(54))
        );
        assert_eq!(parse_battery_query(&reply, true), None);
        reply[4] = 0;
        assert_eq!(
            parse_battery_query(&reply, false),
            Some(SonixReply::EmptyZero)
        );
        reply[5..10].copy_from_slice(&[1, b'L', b'F', b'2', 1]);
        reply[32] = 0x21u8.wrapping_add(1 + b'L' + b'F' + b'2' + 1);
        assert_eq!(
            parse_battery_query(&reply, true),
            Some(SonixReply::Percent(0))
        );
        reply[32] ^= 1;
        assert_eq!(parse_battery_query(&reply, true), None);
    }

    #[test]
    fn shared_apple_id_requires_the_sonix_collection_and_interface() {
        let mut entry = HidDeviceEntry {
            path: vec![],
            path_str: "hid#vid_05ac&pid_024f&mi_03&col01#test".into(),
            vid: 0x05AC,
            pid: 0x024F,
            usage_page: 0xFF60,
            usage: 0x61,
            input_len: 33,
            output_len: 33,
            feature_len: 0,
            product: String::new(),
            container_id: None,
        };
        assert!(matches(&entry));
        entry.path_str = entry.path_str.replace("mi_03", "mi_01");
        assert!(!matches(&entry));
    }
}
