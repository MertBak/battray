use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const REPORT_LEN: usize = 8;
// Read-only battery status query documented for the matching Acer PopGo channel.
// https://github.com/ksanjeev284/acer-popgo-companion/blob/main/docs/PROTOCOL_MAP.md
const BATTERY_QUERY: [u8; REPORT_LEN] = [0xB5, 0x01, 0, 0, 0, 0, 0, 0];

fn is_btm010r_receiver(device: &HidDeviceEntry) -> bool {
    // Other vendors reuse this VID/PID, including keyboards and Apple devices.
    device.vid == 0x05AC
        && device.pid == 0x024F
        && device
            .product
            .trim()
            .eq_ignore_ascii_case("Meetion Wireless")
        && device.usage_page == 0xFFB5
        && device.usage == 1
        && device.input_len == REPORT_LEN as u16
        && device.output_len == REPORT_LEN as u16
        && device.feature_len == 0
}

fn parse_battery_report(report: &[u8]) -> Option<u8> {
    match report {
        [0xB5, 0x01, 0x01, percent @ 0..=100, ..] if report.len() == REPORT_LEN => Some(*percent),
        _ => None,
    }
}

fn read_battery(device: &HidDeviceEntry) -> Option<u8> {
    let handle = HidHandle::open_rw_overlapped(&device.path)?;
    handle.flush_queue();
    if !handle.write_overlapped(&BATTERY_QUERY, 150) {
        return None;
    }

    let mut reply = [0; REPORT_LEN];
    for _ in 0..3 {
        let len = handle.read_overlapped(&mut reply, 180)?;
        if let Some(percent) = parse_battery_report(&reply[..len]) {
            return Some(percent);
        }
    }
    None
}

fn poll_receivers(
    entries: &[HidDeviceEntry],
    mut read: impl FnMut(&HidDeviceEntry) -> Option<u8>,
) -> Vec<DeviceBattery> {
    let mut seen = HashSet::new();
    let mut devices = Vec::new();
    for entry in entries.iter().filter(|device| is_btm010r_receiver(device)) {
        if seen.contains(entry.physical_key()) {
            continue;
        }
        let Some(percent) = read(entry) else { continue };
        seen.insert(entry.physical_key());
        devices.push(DeviceBattery {
            id: entry.stable_id("meetion:btm010r".into()),
            name: "Meetion BTM010R".into(),
            kind: DeviceKind::Mouse,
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

pub fn poll_meetion(entries: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    poll_receivers(entries, read_battery)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_only_the_meetion_vendor_collection_from_issue_3() {
        let receiver = HidDeviceEntry {
            path: vec![0],
            path_str: "mi_01&col01".into(),
            vid: 0x05AC,
            pid: 0x024F,
            usage_page: 0xFFB5,
            usage: 1,
            input_len: 8,
            output_len: 8,
            feature_len: 0,
            product: "Meetion Wireless".into(),
            container_id: Some("test-meetion-receiver".into()),
        };
        let other_product = HidDeviceEntry {
            product: "2.4G Wireless Receiver".into(),
            ..receiver.clone()
        };
        let mouse_input = HidDeviceEntry {
            usage_page: 1,
            usage: 2,
            input_len: 7,
            output_len: 0,
            ..receiver.clone()
        };
        let other_protocol = HidDeviceEntry {
            output_len: 64,
            ..receiver.clone()
        };
        let inputs = [
            other_product,
            mouse_input,
            other_protocol,
            receiver.clone(),
            receiver,
        ];
        let mut reads = 0;
        let devices = poll_receivers(&inputs, |entry| {
            assert!(is_btm010r_receiver(entry));
            reads += 1;
            parse_battery_report(&[0xB5, 0x01, 0x01, 41, 0, 0, 0, 0])
        });
        assert_eq!(reads, 1);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "Meetion BTM010R");
        assert_eq!(devices[0].percent, Some(41));
        assert_eq!(devices[0].status, ChargeStatus::Unknown);
        assert!(poll_receivers(&inputs, |_| None).is_empty());
    }

    #[test]
    fn rejects_unrelated_inactive_and_malformed_reports() {
        assert_eq!(parse_battery_report(&[0xB5, 1, 1, 0, 0, 0, 0, 0]), Some(0));
        assert_eq!(
            parse_battery_report(&[0xB5, 1, 1, 100, 0, 0, 0, 0]),
            Some(100)
        );
        for report in [
            [0xB4, 1, 1, 50, 0, 0, 0, 0],
            [0xB5, 4, 1, 50, 0, 0, 0, 0],
            [0xB5, 1, 0, 50, 0, 0, 0, 0],
            [0xB5, 1, 1, 101, 0, 0, 0, 0],
        ] {
            assert_eq!(parse_battery_report(&report), None);
        }
        assert_eq!(parse_battery_report(&[0xB5, 1, 1, 50]), None);
    }
}
