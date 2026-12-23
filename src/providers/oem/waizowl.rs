//! OGM Pro V2 status query from Waizowl's Owlnest WebHID protocol (#48).
//! Windows prefixes each 64-byte unnumbered frame with a zero report ID.

use super::{ChargeStatus, HidDeviceEntry, HidHandle, Reading, interrupt_query, powered};

fn request(receiver: bool) -> [u8; 65] {
    let mut bytes = [0; 65];
    bytes[1..5].copy_from_slice(&[if receiver { 0x41 } else { 0x01 }, 0, 0x81, 1]);
    bytes[64] = bytes[1..64]
        .iter()
        .fold(0xA1u8, |sum, byte| sum.wrapping_sub(*byte));
    bytes
}

fn parse(report: &[u8], target: u8) -> Option<Reading> {
    let [0, source, 0, 0x8C, 1, 0, power, level @ 0..=100, ..] = report else {
        return None;
    };
    if report.len() != 65 || *source != target {
        return None;
    }
    // The power bit was observed set on USB. Don't infer it from the PID.
    let status = match power {
        0 => ChargeStatus::Discharging,
        1 => powered(*level),
        _ => ChargeStatus::Unknown,
    };
    Some((Some(*level), status))
}

pub(super) fn read(dev: &HidDeviceEntry, handle: &HidHandle, receiver: bool) -> Option<Reading> {
    let query = request(receiver);
    let mut header = None;
    let result = interrupt_query(handle, &query, &mut [0; 65], 500, |report| {
        if let [0, source, 0, code, 1, state, power, level, ..] = report
            && *source == query[1]
        {
            header = Some((*code, *state, *power, *level));
        }
        parse(report, query[1])
    });
    crate::diagnostics::protocol_result(&dev.path, || match header {
        Some((code, state, power, level)) => {
            format!("OGM Pro V2 reply={code:02X} state={state:02X} power={power:02X} level={level}")
        }
        None => "OGM Pro V2 no matching status reply".into(),
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ConnectionType, DeviceKind};
    use crate::providers::oem::{claims_collection, poll_with, profile};

    fn collection(receiver: bool) -> HidDeviceEntry {
        let (pid, name) = if receiver {
            (0x0728, "OGM 8K")
        } else {
            (0x07A0, "OGM V2")
        };
        HidDeviceEntry {
            path: Vec::new(),
            path_str: format!(r"\\?\hid#vid_1915&pid_{pid:04x}&mi_03#test"),
            vid: 0x1915,
            pid,
            usage_page: 0xFF0A,
            usage: 1,
            input_len: 65,
            output_len: 65,
            feature_len: 0,
            product: name.into(),
            container_id: None,
        }
    }

    #[test]
    fn only_ogm_status_collections_are_claimed() {
        for receiver in [true, false] {
            let entry = collection(receiver);
            let spec = profile(&entry).unwrap();
            assert_eq!(spec.kind, DeviceKind::Mouse);
            assert_eq!(
                spec.connection,
                if receiver {
                    ConnectionType::Wireless24G
                } else {
                    ConnectionType::Usb
                }
            );
            for other in [
                HidDeviceEntry {
                    pid: 0x0727,
                    ..entry.clone()
                },
                HidDeviceEntry {
                    product: "Cloud".into(),
                    ..entry.clone()
                },
                HidDeviceEntry {
                    path_str: "mi_02&col01".into(),
                    ..entry.clone()
                },
                HidDeviceEntry {
                    usage_page: 1,
                    usage: 2,
                    ..entry.clone()
                },
                HidDeviceEntry {
                    usage: 2,
                    ..entry.clone()
                },
                HidDeviceEntry {
                    input_len: 64,
                    ..entry.clone()
                },
                HidDeviceEntry {
                    output_len: 64,
                    ..entry.clone()
                },
                HidDeviceEntry {
                    feature_len: 65,
                    ..entry
                },
            ] {
                assert!(!claims_collection(&other));
            }
        }
    }

    #[test]
    fn status_queries_include_report_id_padding_and_checksum() {
        for (receiver, target, checksum) in [(true, 0x41, 0xDE), (false, 1, 0x1E)] {
            let bytes = request(receiver);
            assert_eq!(&bytes[..5], &[0, target, 0, 0x81, 1]);
            assert!(bytes[5..64].iter().all(|&x| x == 0));
            assert_eq!(bytes[64], checksum);
        }
    }

    #[test]
    fn status_reply_uses_the_matching_route_and_percentage() {
        let mut frame = [0; 65];
        frame[..8].copy_from_slice(&[0, 0x41, 0, 0x8C, 1, 0, 0, 99]);
        assert_eq!(
            parse(&frame, 0x41),
            Some((Some(99), ChargeStatus::Discharging))
        );
        assert_eq!(parse(&frame, 1), None);
        assert_eq!(parse(&frame[..64], 0x41), None);
        assert_eq!(parse(&request(true), 0x41), None);
        for (i, invalid) in [
            (0, 1),
            (1, 0x1F),
            (3, 0x81),
            (4, 3),
            (5, 2),
            (7, 101),
            (7, 255),
        ] {
            let mut bad = frame;
            bad[i] = invalid;
            assert_eq!(parse(&bad, 0x41), None);
        }
        frame[..8].copy_from_slice(&[0, 1, 0, 0x8C, 1, 0, 1, 100]);
        assert_eq!(parse(&frame, 1), Some((Some(100), ChargeStatus::Full)));
        frame[7] = 43;
        assert_eq!(parse(&frame, 1), Some((Some(43), ChargeStatus::Charging)));
        frame[6] = 9;
        assert_eq!(parse(&frame, 1), Some((Some(43), ChargeStatus::Unknown)));
    }

    #[test]
    fn silent_dongle_does_not_shadow_wired_mouse_or_create_a_second_card() {
        for entries in [
            [collection(true), collection(false)],
            [collection(false), collection(true)],
        ] {
            let devices = poll_with(&entries, |_, spec, _| {
                let query = request(spec.connection == ConnectionType::Wireless24G);
                if query[1] == 0x41 {
                    return None;
                }
                let mut reply = [0; 65];
                reply[..8].copy_from_slice(&[0, 1, 0, 0x8C, 1, 0, 1, 85]);
                Some((
                    spec.name,
                    parse(&reply, query[1])?,
                    std::time::Instant::now(),
                ))
            });
            assert_eq!(devices.len(), 1);
            assert_eq!(devices[0].connection, ConnectionType::Usb);
            assert_eq!(devices[0].percent, Some(85));
        }
    }
}
