use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const STEELSERIES_VID: u16 = 0x1038;

#[derive(Clone, Copy)]
enum SsProtocol {
    /// Arctis Nova 4 / 4P / 4X (`1038:12F2/12F4/12F6`): MI_03 (UP 0xFFC0), cmd [0x00, 0xB0].
    /// Supports Gen-1 discrete 0..=4 steps (25% increments) at r[3] with state at r[4],
    /// as well as Nova 5 (percentage at r[4], charging at r[5]) or direct percentage firmware.
    Nova4Adaptive,
    /// Nova 3X / 5 / 5X reports have an extra state byte before the percentage.
    Nova5Layout,
    /// Nova 7 Gen 2 / Jan 2026+ firmware: MI_03 (UP 0xFFC0), cmd [0x00, 0xB0], direct 0..=100% at r[3], status at r[4]
    NovaPercentage,
    /// Original Nova 7 / 7X / 7P: MI_03 (UP 0xFFC0), cmd [0x00, 0xB0], discrete 0..=4 at r[3], status at r[4]
    NovaDiscrete,
    /// Nova Pro Wireless base stations use numbered reports and eight battery steps.
    NovaProWireless,
    /// Arctis Nova Pro Omni GameHub (`1038:2290`): MI_03 (UP 0xFFC0), cmd [0x01, 0xB0].
    NovaProOmni,
    /// Legacy Arctis 7 / 9 / 1 Wireless: UP 0xFF43, cmd [0x06, 0x18], direct % at r[3]
    LegacyArctis,
}

struct SsSpec {
    pid: u16,
    name: &'static str,
    proto: SsProtocol,
}

const KNOWN_STEELSERIES: &[SsSpec] = &[
    // Arctis Nova 7 Gen 2 & percentage firmware variants
    SsSpec {
        pid: 0x227E,
        name: "Arctis Nova 7 Gen 2",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22A1,
        name: "Arctis Nova 7",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x2258,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x229E,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22AD,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22A9,
        name: "Arctis Nova 7 Diablo IV",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22A5,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22A7,
        name: "Arctis Nova 7P",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22AB,
        name: "Arctis Nova 7",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x12E0,
        name: "Arctis Nova Pro Wireless",
        proto: SsProtocol::NovaProWireless,
    },
    SsSpec {
        pid: 0x12E5,
        name: "Arctis Nova Pro Wireless X",
        proto: SsProtocol::NovaProWireless,
    },
    SsSpec {
        pid: 0x225D,
        name: "Arctis Nova Pro Wireless X",
        proto: SsProtocol::NovaProWireless,
    },
    SsSpec {
        pid: 0x2290,
        name: "Arctis Nova Pro Omni",
        proto: SsProtocol::NovaProOmni,
    },
    // #58: Arctis Nova 4 / 4P / 4X wireless receivers
    SsSpec {
        pid: 0x12F2,
        name: "Arctis Nova 4",
        proto: SsProtocol::Nova4Adaptive,
    },
    SsSpec {
        pid: 0x12F4,
        name: "Arctis Nova 4P",
        proto: SsProtocol::Nova4Adaptive,
    },
    SsSpec {
        pid: 0x12F6,
        name: "Arctis Nova 4X",
        proto: SsProtocol::Nova4Adaptive,
    },
    // #50: the Nova 3X shares the Nova 5 status layout. The online state
    // and the next device field precede the percentage (Windows byte 4).
    SsSpec {
        pid: 0x226D,
        name: "Arctis Nova 3X Wireless",
        proto: SsProtocol::Nova5Layout,
    },
    // #85: Arctis Nova 5 headset when plugged in via USB (mi_00, Nova 5 B0 layout)
    SsSpec {
        pid: 0x2230,
        name: "Arctis Nova 5",
        proto: SsProtocol::Nova5Layout,
    },
    // Arctis Nova 5 series
    SsSpec {
        pid: 0x2232,
        name: "Arctis Nova 5",
        proto: SsProtocol::Nova5Layout,
    },
    SsSpec {
        pid: 0x2253,
        name: "Arctis Nova 5X",
        proto: SsProtocol::Nova5Layout,
    },
    SsSpec {
        pid: 0x22A3,
        name: "Arctis Nova 5P",
        proto: SsProtocol::NovaPercentage,
    },
    // Original Arctis Nova 7 (discrete 0-4)
    SsSpec {
        pid: 0x2202,
        name: "Arctis Nova 7",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x2206,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x220A,
        name: "Arctis Nova 7P",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x223A,
        name: "Arctis Nova 7 Diablo IV",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x227A,
        name: "Arctis Nova 7 WoW",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x22A4,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaDiscrete,
    },
    // Legacy Arctis Wireless
    SsSpec {
        pid: 0x1260,
        name: "Arctis 7",
        proto: SsProtocol::LegacyArctis,
    },
    SsSpec {
        pid: 0x12AD,
        name: "Arctis 7 (2019)",
        proto: SsProtocol::LegacyArctis,
    },
    SsSpec {
        pid: 0x12B3,
        name: "Arctis 1 Wireless",
        proto: SsProtocol::LegacyArctis,
    },
    SsSpec {
        pid: 0x12C2,
        name: "Arctis 9 Wireless",
        proto: SsProtocol::LegacyArctis,
    },
    SsSpec {
        pid: 0x12D7,
        name: "Arctis 7+",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x220E,
        name: "Arctis 7+ P",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x2212,
        name: "Arctis 7P+",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x2216,
        name: "Arctis 7X+",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x2236,
        name: "Arctis 7+ Destiny 2",
        proto: SsProtocol::NovaDiscrete,
    },
];

fn parse_nova_status_packet(resp: &[u8], discrete: bool) -> Option<(Option<u8>, ChargeStatus)> {
    if resp.len() < 5 || resp[1] != 0xB0 {
        return None;
    }
    let raw_level = resp[3];
    let state_byte = resp[4];

    if state_byte == 0x00 {
        return Some((None, ChargeStatus::Sleeping));
    }

    let pct = if discrete {
        (raw_level.min(4) as u16 * 25) as u8
    } else {
        raw_level.min(100)
    };

    let status = match state_byte {
        0x01 | 0x02 => {
            if pct >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        _ => ChargeStatus::Discharging,
    };

    Some((Some(pct), status))
}

fn parse_nova4_status_packet(report: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    let payload = report.strip_prefix(&[0]).unwrap_or(report);
    if payload.len() < 5 || payload[0] != 0xB0 {
        return None;
    }
    let (b2, b3, b4, b5) = (payload[1], payload[2], payload[3], payload[4]);
    if b2 == 0x02 && b4 == 0x00 {
        return Some((None, ChargeStatus::Disconnected));
    }
    if b4 == 0x00 && b5 == 0x00 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let status_from = |state: u8, pct: u8| match state {
        1 | 2 if pct >= 100 => ChargeStatus::Full,
        1 | 2 => ChargeStatus::Charging,
        _ => ChargeStatus::Discharging,
    };
    if b3 <= 4 && (5..=100).contains(&b4) && matches!(b5, 0..=3) {
        // Nova 5 / 3X layout: percentage at b4, charging state at b5
        return Some((Some(b4), status_from(b5, b4)));
    }
    if (5..=100).contains(&b3) && b4 <= 3 {
        // Direct percentage firmware: percentage at b3, state at b4
        return Some((Some(b3), status_from(b4, b3)));
    }
    if b3 <= 4 && b4 <= 3 {
        if b4 == 0 {
            return Some((None, ChargeStatus::Sleeping));
        }
        // Gen-1 discrete 0..=4 steps (25% increments) at b3, state at b4
        let pct = b3 * 25;
        return Some((Some(pct), status_from(b4, pct)));
    }
    None
}

fn parse_nova5_status_packet(report: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    // Windows returns the unnumbered HID report with its leading zero.
    let payload = report.strip_prefix(&[0]).unwrap_or(report);
    if payload.len() < 16 || payload[0] != 0xB0 {
        return None;
    }
    if payload[1] == 0x02 {
        return Some((None, ChargeStatus::Disconnected));
    }
    let percent = payload[3];
    if percent > 100 {
        return None;
    }
    let status = match (payload[4], percent) {
        (1, 100) => ChargeStatus::Full,
        (1, _) => ChargeStatus::Charging,
        _ => ChargeStatus::Discharging,
    };
    Some((Some(percent), status))
}

// #52: report ID 06 is part of the base station's 64-byte Windows report.
// The adjacent FF00 collection carries asynchronous notifications (ID 07).
const NOVA_PRO_STATUS: [u8; 64] = {
    let mut request = [0; 64];
    request[0] = 0x06;
    request[1] = 0xB0;
    request
};

fn parse_nova_pro_wireless(report: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    if report.len() < 16 || !report.starts_with(&NOVA_PRO_STATUS[..2]) {
        return None;
    }
    if report[15] == 1 {
        return Some((None, ChargeStatus::Sleeping));
    }
    // Byte 7 belongs to the spare battery in the dock, even when the headset is off.
    let level = report[6];
    if level > 8 {
        return None;
    }
    let status = match report[15] {
        2 if level == 8 => ChargeStatus::Full,
        2 => ChargeStatus::Charging,
        8 => ChargeStatus::Discharging,
        _ => return None,
    };
    let percent = (u16::from(level) * 100 / 8) as u8;
    Some((Some(percent), status))
}

fn poll_nova_pro_wireless(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let mut fields = None;
    let reading =
        super::oem::interrupt_query(&handle, &NOVA_PRO_STATUS, &mut [0; 64], 500, |report| {
            if report.len() >= 16 && report.starts_with(&NOVA_PRO_STATUS[..2]) {
                fields = Some((report[6], report[15]));
            }
            parse_nova_pro_wireless(report)
        });
    crate::diagnostics::protocol_result(&dev.path, || match fields {
        Some((level, state)) => format!("Nova Pro 06 B0 level={level} state=0x{state:02X}"),
        None => "Nova Pro 06 B0: no matching status reply".into(),
    });
    reading
}

fn parse_nova_pro_omni_reply(resp: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    let pkt = if resp.first() == Some(&0x00) && resp.len() >= 17 {
        &resp[1..]
    } else {
        resp
    };
    if pkt.len() < 16 || pkt[0] != 0x01 || pkt[1] != 0xB0 {
        return None;
    }
    if pkt[14] != 0x08 || pkt[15] == 0x01 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let raw_pct = pkt[6];
    if raw_pct > 100 {
        return None;
    }
    let pct = if raw_pct == 99 { 100 } else { raw_pct };
    let status = if pkt[15] == 0x02 {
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

fn poll_nova_pro_omni(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let out_len = (dev.output_len as usize).max(64);
    let in_len = (dev.input_len as usize).max(64);
    handle.flush_queue();
    let mut req = vec![0u8; out_len];
    req[0] = 0x01;
    req[1] = 0xB0;
    if !handle.write_overlapped(&req, 350) {
        return None;
    }
    let mut resp = vec![0u8; in_len];
    for _ in 0..4 {
        let n = handle.read_overlapped(&mut resp, 350)?;
        if let Some(parsed) = parse_nova_pro_omni_reply(&resp[..n]) {
            return Some(parsed);
        }
    }
    None
}

fn parse_nova_reply(packet: &[u8], proto: SsProtocol) -> Option<(Option<u8>, ChargeStatus)> {
    match proto {
        SsProtocol::Nova4Adaptive => parse_nova4_status_packet(packet),
        SsProtocol::Nova5Layout => parse_nova5_status_packet(packet),
        SsProtocol::NovaPercentage => parse_nova_status_packet(packet, false),
        SsProtocol::NovaDiscrete => parse_nova_status_packet(packet, true),
        _ => None,
    }
}

fn poll_nova(dev: &HidDeviceEntry, proto: SsProtocol) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let out_len = if dev.output_len >= 64 {
        usize::from(dev.output_len)
    } else {
        65
    };
    let in_len = if dev.input_len >= 64 {
        usize::from(dev.input_len)
    } else {
        65
    };

    // Drain any pending async notifications without blocking
    let mut drain = vec![0u8; in_len];
    for _ in 0..4 {
        if handle.read_overlapped(&mut drain, 15).is_none() {
            break;
        }
    }

    let mut req = vec![0u8; out_len];
    req[0] = 0x00; // Windows HID Report ID
    req[1] = 0xB0; // Device status query
    if !handle.write_overlapped(&req, 350) {
        return None;
    }

    let mut seen_b0: Option<[u8; 4]> = None;
    let mut result = None;
    let mut resp = vec![0u8; in_len];
    for _ in 0..6 {
        let Some(n) = handle.read_overlapped(&mut resp, 350) else {
            break;
        };
        let packet = &resp[..n];
        let payload = packet.strip_prefix(&[0]).unwrap_or(packet);
        if seen_b0.is_none() && payload.len() >= 5 && payload[0] == 0xB0 {
            seen_b0 = Some([payload[1], payload[2], payload[3], payload[4]]);
        }
        if let Some(parsed) = parse_nova_reply(packet, proto) {
            result = Some(parsed);
            break;
        }
    }

    crate::diagnostics::protocol_result(&dev.path, || match seen_b0 {
        Some([b2, b3, b4, b5]) => {
            format!("Nova B0 b2=0x{b2:02X} b3=0x{b3:02X} b4=0x{b4:02X} b5=0x{b5:02X}")
        }
        None => "Nova B0: no matching status reply".into(),
    });

    result
}

fn poll_legacy(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let out_len = (dev.output_len as usize).max(32);
    let in_len = (dev.input_len as usize).max(32);

    let mut req = vec![0u8; out_len];
    req[0] = 0x06;
    req[1] = 0x18;
    if !handle.write_overlapped(&req, 300) {
        return None;
    }

    let mut resp = vec![0u8; in_len];
    let n = handle.read_overlapped(&mut resp, 350)?;
    if n < 4 {
        return None;
    }
    let pct = resp[3].min(100);
    if pct == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    Some((Some(pct), ChargeStatus::Discharging))
}

#[derive(Clone, Copy)]
enum SsMouseProtocol {
    /// Aerox 3/5/9 Wireless & Prime / Prime Mini Wireless:
    /// `0xD2` (2.4 GHz) or `0x92` (USB wired) on `mi_03`; bit 7 = charging, `(val & 0x7F - 1) * 5%`
    Quantum20 { cmd: u8 },
    /// Rival 3 Wireless / Gen 2 (`mi_03`) & Rival 650 Wireless (`mi_00`):
    /// `[0xAA, 0x01]`; level `0..=100` at data[0], charging flag at data[2]
    RivalLegacy,
}

struct SsMouseSpec {
    pid: u16,
    name: &'static str,
    endpoint: &'static str,
    connection: ConnectionType,
    proto: SsMouseProtocol,
}

const KNOWN_STEELSERIES_MICE: &[SsMouseSpec] = &[
    // Aerox 3 Wireless
    SsMouseSpec {
        pid: 0x1838,
        name: "SteelSeries Aerox 3 Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::Quantum20 { cmd: 0xD2 },
    },
    SsMouseSpec {
        pid: 0x183A,
        name: "SteelSeries Aerox 3 Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::Quantum20 { cmd: 0x92 },
    },
    SsMouseSpec {
        pid: 0x1878,
        name: "SteelSeries Aerox 3 Wireless CS2",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::Quantum20 { cmd: 0xD2 },
    },
    SsMouseSpec {
        pid: 0x187A,
        name: "SteelSeries Aerox 3 Wireless CS2",
        endpoint: "mi_03",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::Quantum20 { cmd: 0x92 },
    },
    // Aerox 5 Wireless
    SsMouseSpec {
        pid: 0x1852,
        name: "SteelSeries Aerox 5 Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::Quantum20 { cmd: 0xD2 },
    },
    SsMouseSpec {
        pid: 0x1854,
        name: "SteelSeries Aerox 5 Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::Quantum20 { cmd: 0x92 },
    },
    SsMouseSpec {
        pid: 0x185C,
        name: "SteelSeries Aerox 5 Wireless Destiny 2",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::Quantum20 { cmd: 0xD2 },
    },
    SsMouseSpec {
        pid: 0x185E,
        name: "SteelSeries Aerox 5 Wireless Destiny 2",
        endpoint: "mi_03",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::Quantum20 { cmd: 0x92 },
    },
    SsMouseSpec {
        pid: 0x1860,
        name: "SteelSeries Aerox 5 Wireless Diablo IV",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::Quantum20 { cmd: 0xD2 },
    },
    SsMouseSpec {
        pid: 0x1862,
        name: "SteelSeries Aerox 5 Wireless Diablo IV",
        endpoint: "mi_03",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::Quantum20 { cmd: 0x92 },
    },
    // Aerox 9 Wireless
    SsMouseSpec {
        pid: 0x1858,
        name: "SteelSeries Aerox 9 Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::Quantum20 { cmd: 0xD2 },
    },
    SsMouseSpec {
        pid: 0x185A,
        name: "SteelSeries Aerox 9 Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::Quantum20 { cmd: 0x92 },
    },
    SsMouseSpec {
        pid: 0x1874,
        name: "SteelSeries Aerox 9 Wireless WoW",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::Quantum20 { cmd: 0xD2 },
    },
    SsMouseSpec {
        pid: 0x1876,
        name: "SteelSeries Aerox 9 Wireless WoW",
        endpoint: "mi_03",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::Quantum20 { cmd: 0x92 },
    },
    // Prime Wireless & Prime Mini Wireless
    SsMouseSpec {
        pid: 0x1840,
        name: "SteelSeries Prime Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::Quantum20 { cmd: 0xD2 },
    },
    SsMouseSpec {
        pid: 0x1842,
        name: "SteelSeries Prime Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::Quantum20 { cmd: 0x92 },
    },
    SsMouseSpec {
        pid: 0x1848,
        name: "SteelSeries Prime Mini Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::Quantum20 { cmd: 0xD2 },
    },
    SsMouseSpec {
        pid: 0x184A,
        name: "SteelSeries Prime Mini Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::Quantum20 { cmd: 0x92 },
    },
    // Rival 3 Wireless & Rival 650 Wireless
    SsMouseSpec {
        pid: 0x1830,
        name: "SteelSeries Rival 3 Wireless",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::RivalLegacy,
    },
    SsMouseSpec {
        pid: 0x1872,
        name: "SteelSeries Rival 3 Wireless Gen 2",
        endpoint: "mi_03",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::RivalLegacy,
    },
    SsMouseSpec {
        pid: 0x1726,
        name: "SteelSeries Rival 650 Wireless",
        endpoint: "mi_00",
        connection: ConnectionType::Wireless24G,
        proto: SsMouseProtocol::RivalLegacy,
    },
    SsMouseSpec {
        pid: 0x172B,
        name: "SteelSeries Rival 650 Wireless",
        endpoint: "mi_00",
        connection: ConnectionType::Usb,
        proto: SsMouseProtocol::RivalLegacy,
    },
];

fn parse_quantum_mouse_packet(resp: &[u8], expected_cmd: u8) -> Option<(Option<u8>, ChargeStatus)> {
    let raw_byte = if resp.len() >= 3 && resp[0] == 0x00 && resp[1] == expected_cmd {
        resp[2]
    } else if resp.len() >= 2 && resp[0] == expected_cmd {
        resp[1]
    } else {
        return None;
    };

    let charging = (raw_byte & 0x80) != 0;
    let step = raw_byte & 0x7F;
    if step == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    if step > 21 {
        return None;
    }

    let pct = ((step - 1) * 5).min(100);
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

fn parse_rival_mouse_packet(resp: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    let (level, charging) = if resp.len() >= 4 && resp[0] == 0x00 {
        (resp[1], resp[3] != 0)
    } else if resp.len() >= 3 {
        (resp[0], resp[2] != 0)
    } else {
        return None;
    };

    if level > 100 {
        return None;
    }
    if level == 0 && !charging {
        return Some((None, ChargeStatus::Sleeping));
    }
    let status = if charging {
        if level >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Discharging
    };
    Some((Some(level), status))
}

fn poll_steelseries_mouse(
    dev: &HidDeviceEntry,
    proto: SsMouseProtocol,
) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let out_len = dev.output_len as usize;
    let in_len = dev.input_len as usize;
    if out_len < 3 || in_len < 3 {
        return None;
    }

    let mut req = vec![0u8; out_len];
    match proto {
        SsMouseProtocol::Quantum20 { cmd } => {
            req[0] = 0x00;
            req[1] = cmd;
        }
        SsMouseProtocol::RivalLegacy => {
            req[0] = 0x00;
            req[1] = 0xAA;
            req[2] = 0x01;
        }
    }

    if !handle.write_overlapped(&req, 300) {
        return None;
    }

    let mut resp = vec![0u8; in_len];
    for _ in 0..5 {
        let Some(n) = handle.read_overlapped(&mut resp, 300) else {
            break;
        };
        let parsed = match proto {
            SsMouseProtocol::Quantum20 { cmd } => parse_quantum_mouse_packet(&resp[..n], cmd),
            SsMouseProtocol::RivalLegacy => parse_rival_mouse_packet(&resp[..n]),
        };
        if let Some(res) = parsed {
            return Some(res);
        }
    }

    None
}

pub fn poll_steelseries(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen_pids = HashSet::new();
    let mut resolved_mouse_pids = HashSet::new();
    let mut sleeping_mice: Vec<(&str, DeviceBattery)> = Vec::new();

    for dev in hid_devices {
        if dev.vid != STEELSERIES_VID {
            continue;
        }

        // SteelSeries wireless mice (Aerox 3/5/9, Prime, Rival 3/650)
        if let Some(mspec) = KNOWN_STEELSERIES_MICE.iter().find(|m| m.pid == dev.pid) {
            if resolved_mouse_pids.contains(dev.physical_key()) {
                continue;
            }
            let path_lower = dev.path_str.to_ascii_lowercase();
            if !path_lower.contains(mspec.endpoint) || dev.output_len < 32 || dev.input_len < 32 {
                continue;
            }
            let name = if !dev.product.is_empty() {
                dev.product.clone()
            } else {
                mspec.name.to_string()
            };
            match poll_steelseries_mouse(dev, mspec.proto) {
                Some((percent, status)) => {
                    resolved_mouse_pids.insert(dev.physical_key());
                    out.push(DeviceBattery {
                        id: dev.stable_id(format!("steelseries:{:04x}", dev.pid)),
                        name,
                        kind: DeviceKind::Mouse,
                        connection: mspec.connection,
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
                None if mspec.connection == ConnectionType::Wireless24G
                    && !sleeping_mice
                        .iter()
                        .any(|(pid, _)| *pid == dev.physical_key()) =>
                {
                    sleeping_mice.push((
                        dev.physical_key(),
                        DeviceBattery {
                            id: dev.stable_id(format!("steelseries:{:04x}", dev.pid)),
                            name,
                            kind: DeviceKind::Mouse,
                            connection: mspec.connection,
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
                None => {}
            }
            continue;
        }

        let Some((proto, spec)) = headset_protocol(dev) else {
            continue;
        };

        if seen_pids.contains(dev.physical_key()) {
            continue;
        }

        let name = if !dev.product.is_empty() {
            dev.product.clone()
        } else if let Some(s) = spec {
            s.name.to_string()
        } else {
            format!("SteelSeries Headset ({:04X})", dev.pid)
        };

        let result = match proto {
            SsProtocol::Nova4Adaptive
            | SsProtocol::Nova5Layout
            | SsProtocol::NovaPercentage
            | SsProtocol::NovaDiscrete => poll_nova(dev, proto),
            SsProtocol::NovaProWireless => poll_nova_pro_wireless(dev),
            SsProtocol::NovaProOmni => poll_nova_pro_omni(dev),
            SsProtocol::LegacyArctis => poll_legacy(dev),
        };

        if let Some((percent, status)) = result {
            seen_pids.insert(dev.physical_key());
            out.push(DeviceBattery {
                id: dev.stable_id(format!("steelseries:{:04x}", dev.pid)),
                name,
                kind: DeviceKind::Headset,
                connection: if is_wired_headset_pid(dev.pid) {
                    ConnectionType::Usb
                } else {
                    ConnectionType::Wireless24G
                },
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
    }

    for (pid, dev) in sleeping_mice {
        if !resolved_mouse_pids.contains(&pid) {
            out.push(dev);
        }
    }

    dedup_wired_headsets(&mut out);

    out
}

fn is_wired_headset_pid(pid: u16) -> bool {
    pid == 0x2230
}

fn canonical_headset_name(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower
        .strip_prefix("steelseries ")
        .unwrap_or(&lower)
        .trim()
        .to_string()
}

/// When a SteelSeries headset is plugged in over USB while its 2.4 GHz dongle is
/// still attached (e.g. Arctis Nova 5 `1038:2230` + `1038:2232`), keep the single
/// wireless receiver card (preserving stable ID & history) and prefer the live
/// USB reading if the receiver is inactive or missing a percentage.
fn dedup_wired_headsets(devices: &mut Vec<DeviceBattery>) {
    let mut to_remove = Vec::new();
    let len = devices.len();
    for i in 0..len {
        if devices[i].kind != DeviceKind::Headset || devices[i].connection != ConnectionType::Usb {
            continue;
        }
        let target_name = canonical_headset_name(&devices[i].name);
        let Some(wl_idx) = (0..len).find(|&j| {
            j != i
                && devices[j].kind == DeviceKind::Headset
                && devices[j].connection == ConnectionType::Wireless24G
                && canonical_headset_name(&devices[j].name) == target_name
        }) else {
            continue;
        };
        let usb_pct = devices[i].percent;
        let usb_status = devices[i].status;
        if (devices[wl_idx].is_inactive() || devices[wl_idx].percent.is_none()) && usb_pct.is_some()
        {
            devices[wl_idx].percent = usb_pct;
            devices[wl_idx].status = usb_status;
        }
        to_remove.push(i);
    }
    for idx in to_remove.into_iter().rev() {
        devices.remove(idx);
    }
}

fn headset_protocol(dev: &HidDeviceEntry) -> Option<(SsProtocol, Option<&'static SsSpec>)> {
    if dev.vid != STEELSERIES_VID {
        return None;
    }
    let spec = KNOWN_STEELSERIES.iter().find(|s| s.pid == dev.pid);
    let Some(model) = spec else {
        return (dev.usage_page == 0xFFC0
            && dev.usage == 1
            && dev.input_len >= 64
            && dev.output_len >= 64)
            .then_some((SsProtocol::NovaPercentage, None));
    };
    let matches = match model.proto {
        SsProtocol::NovaProWireless => {
            (dev.usage_page, dev.usage) == (0xFFC0, 1)
                && (dev.input_len, dev.output_len) == (64, 64)
                && crate::diagnostics::interface_name(&dev.path_str)
                    .split('&')
                    .any(|part| part == "mi_04")
        }
        SsProtocol::LegacyArctis => dev.usage_page == 0xFF43,
        SsProtocol::Nova4Adaptive | SsProtocol::Nova5Layout | SsProtocol::NovaProOmni => {
            let expected_iface = if is_wired_headset_pid(dev.pid) {
                "mi_00"
            } else {
                "mi_03"
            };
            dev.usage_page == 0xFFC0
                && (dev.usage == 1 || matches!(model.proto, SsProtocol::NovaProOmni))
                && crate::diagnostics::interface_name(&dev.path_str)
                    .split('&')
                    .any(|part| part == expected_iface)
        }
        SsProtocol::NovaPercentage | SsProtocol::NovaDiscrete => {
            dev.usage_page == 0xFFC0 && dev.usage == 1
        }
    };
    matches.then_some((model.proto, spec))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nova_pro_base(pid: u16) -> HidDeviceEntry {
        HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_1038&pid_12e5&mi_04&col01#test".into(),
            vid: STEELSERIES_VID,
            pid,
            usage_page: 0xFFC0,
            usage: 1,
            input_len: 64,
            output_len: 64,
            feature_len: 1024,
            product: "Arctis Nova Pro Wireless X".into(),
            container_id: None,
        }
    }

    #[test]
    fn nova_pro_wireless_uses_numbered_64_byte_status_request() {
        for pid in [0x12E5, 0x12E0, 0x225D] {
            let dev = nova_pro_base(pid);
            assert!(matches!(
                headset_protocol(&dev),
                Some((SsProtocol::NovaProWireless, _))
            ));
            assert_eq!(NOVA_PRO_STATUS.len(), usize::from(dev.output_len));
        }
        assert_eq!(&NOVA_PRO_STATUS[..2], &[0x06, 0xB0]);
        assert!(NOVA_PRO_STATUS[2..].iter().all(|&byte| byte == 0));
        assert!(matches!(
            headset_protocol(&nova3x_receiver()),
            Some((SsProtocol::Nova5Layout, _))
        ));
    }

    #[test]
    fn nova_pro_wireless_reads_headset_eighths_independently_of_dock_and_bluetooth() {
        let mut packet = [0; 64];
        packet[..8].copy_from_slice(&[6, 0xB0, 0, 3, 1, 0, 0, 8]);
        packet[15] = 8;
        for (raw, pct) in [0, 12, 25, 37, 50, 62, 75, 87, 100].into_iter().enumerate() {
            packet[6] = raw as u8;
            assert_eq!(
                parse_nova_pro_wireless(&packet),
                Some((Some(pct), ChargeStatus::Discharging))
            );
        }
        packet[15] = 2;
        assert_eq!(
            parse_nova_pro_wireless(&packet),
            Some((Some(100), ChargeStatus::Full))
        );
        packet[6] = 6;
        assert_eq!(
            parse_nova_pro_wireless(&packet),
            Some((Some(75), ChargeStatus::Charging))
        );
        packet[15] = 1;
        packet[6] = 0xFF;
        assert_eq!(
            parse_nova_pro_wireless(&packet),
            Some((None, ChargeStatus::Sleeping))
        );
    }

    #[test]
    fn nova_pro_wireless_ignores_notifications_other_commands_and_invalid_levels() {
        let mut packet = [0; 64];
        packet[..2].copy_from_slice(&[6, 0xB0]);
        packet[6] = 4;
        packet[15] = 8;
        assert_eq!(parse_nova_pro_wireless(&packet[..15]), None);
        for (index, invalid) in [(0, 0), (0, 1), (0, 7), (1, 0x20), (6, 9), (6, 255), (15, 0)] {
            let mut other = packet;
            other[index] = invalid;
            assert_eq!(parse_nova_pro_wireless(&other), None);
        }
        assert_eq!(parse_nova_pro_wireless(&NOVA_PRO_STATUS), None);
    }

    #[test]
    fn nova_pro_wireless_requires_the_command_collection_issue_52() {
        let mut dev = nova_pro_base(0x12E5);
        assert!(headset_protocol(&dev).is_some());
        dev.output_len = 65;
        assert!(headset_protocol(&dev).is_none());
        dev.output_len = 64;
        dev.input_len = 16;
        assert!(headset_protocol(&dev).is_none());
        dev.input_len = 64;
        dev.path_str = "mi_04&col02".into();
        dev.usage_page = 0xFF00;
        assert!(headset_protocol(&dev).is_none());
        dev.usage_page = 0xFFC0;
        dev.path_str = "mi_03".into();
        assert!(headset_protocol(&dev).is_none());
        dev.path_str = "mi_04&col01".into();
        dev.usage = 2;
        assert!(headset_protocol(&dev).is_none());
    }

    fn nova3x_receiver() -> HidDeviceEntry {
        HidDeviceEntry {
            path: vec![],
            path_str: "mi_03".into(),
            vid: 0x1038,
            pid: 0x226D,
            usage_page: 0xFFC0,
            usage: 1,
            input_len: 65,
            output_len: 65,
            feature_len: 1025,
            product: "Arctis Nova 3X Wireless".into(),
            container_id: None,
        }
    }

    #[test]
    fn nova3x_level_is_independent_of_the_status_byte_issue_50() {
        let (proto, _) = headset_protocol(&nova3x_receiver()).unwrap();
        let mut packet = [0; 65];
        packet[..6].copy_from_slice(&[0, 0xB0, 3, 3, 100, 3]);
        for (level, power, status) in [
            (100, 3, ChargeStatus::Discharging),
            (100, 1, ChargeStatus::Full),
            (73, 1, ChargeStatus::Charging),
            (3, 3, ChargeStatus::Discharging),
            (0, 3, ChargeStatus::Discharging),
        ] {
            packet[4] = level;
            packet[5] = power;
            assert_eq!(
                parse_nova_reply(&packet, proto),
                Some((Some(level), status))
            );
            assert_eq!(
                parse_nova_reply(&packet[1..], proto),
                Some((Some(level), status))
            );
        }
        packet[4] = 101;
        assert_eq!(parse_nova_reply(&packet, proto), None);
        packet[2] = 2;
        assert_eq!(
            parse_nova_reply(&packet, proto),
            Some((None, ChargeStatus::Disconnected))
        );
    }

    #[test]
    fn nova4_matches_only_mi03_status_interface() {
        for pid in [0x12F2u16, 0x12F4, 0x12F6] {
            let mut dev = HidDeviceEntry {
                path: vec![],
                path_str: format!(r"\\?\hid#vid_1038&pid_{pid:04x}&mi_03#test"),
                vid: STEELSERIES_VID,
                pid,
                usage_page: 0xFFC0,
                usage: 1,
                input_len: 65,
                output_len: 65,
                feature_len: 515,
                product: "Arctis Nova 4".into(),
                container_id: None,
            };
            assert!(matches!(
                headset_protocol(&dev),
                Some((SsProtocol::Nova4Adaptive, _))
            ));
            dev.path_str = format!(r"\\?\hid#vid_1038&pid_{pid:04x}&mi_05#test");
            dev.usage_page = 0xFF00;
            assert!(headset_protocol(&dev).is_none());
            dev.path_str = format!(r"\\?\hid#vid_1038&pid_{pid:04x}&mi_04#test");
            dev.usage_page = 0x000C;
            assert!(headset_protocol(&dev).is_none());
        }
    }

    #[test]
    fn nova4_parses_discrete_bars_nova5_layout_and_direct_percentage() {
        // Issue #58: Gen-1 discrete 0..=4 steps (byte 3 = 3 means 75%, not 3%)
        assert_eq!(
            parse_nova4_status_packet(&[0, 0xB0, 3, 3, 3, 0]),
            Some((Some(75), ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_nova4_status_packet(&[0, 0xB0, 3, 4, 1, 0]),
            Some((Some(100), ChargeStatus::Full))
        );
        assert_eq!(
            parse_nova4_status_packet(&[0, 0xB0, 3, 2, 1, 0]),
            Some((Some(50), ChargeStatus::Charging))
        );
        assert_eq!(
            parse_nova4_status_packet(&[0, 0xB0, 0, 0, 0, 0]),
            Some((None, ChargeStatus::Sleeping))
        );
        // Nova 5 / 3X layout
        assert_eq!(
            parse_nova4_status_packet(&[0, 0xB0, 3, 3, 87, 3]),
            Some((Some(87), ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_nova4_status_packet(&[0, 0xB0, 3, 3, 87, 1]),
            Some((Some(87), ChargeStatus::Charging))
        );
        assert_eq!(
            parse_nova4_status_packet(&[0, 0xB0, 2, 0, 0, 0]),
            Some((None, ChargeStatus::Disconnected))
        );
        // Direct percentage firmware
        assert_eq!(
            parse_nova4_status_packet(&[0, 0xB0, 3, 62, 3, 0]),
            Some((Some(62), ChargeStatus::Discharging))
        );
    }

    #[test]
    fn nova3x_only_uses_the_receiver_status_interface() {
        let mut dev = nova3x_receiver();
        assert!(headset_protocol(&dev).is_some());
        dev.path_str = "mi_05".into();
        assert!(headset_protocol(&dev).is_none());
        dev.usage_page = 0xFF00;
        assert!(headset_protocol(&dev).is_none());
        dev.usage_page = 0x000C;
        dev.path_str = "mi_04".into();
        assert!(headset_protocol(&dev).is_none());
    }

    #[test]
    fn nova5_reads_the_percent_after_the_raw_report_prefix() {
        let mut raw = [0; 17];
        raw[..6].copy_from_slice(&[0, 0xB0, 3, 2, 99, 3]);
        assert_eq!(
            parse_nova5_status_packet(&raw),
            Some((Some(99), ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_nova5_status_packet(&raw[1..]),
            Some((Some(99), ChargeStatus::Discharging))
        );
        raw[5] = 1;
        assert_eq!(
            parse_nova5_status_packet(&raw),
            Some((Some(99), ChargeStatus::Charging))
        );
        raw[4] = 100;
        assert_eq!(
            parse_nova5_status_packet(&raw),
            Some((Some(100), ChargeStatus::Full))
        );
        raw[4] = 101;
        assert_eq!(parse_nova5_status_packet(&raw), None);
        raw[2] = 2;
        assert_eq!(
            parse_nova5_status_packet(&raw),
            Some((None, ChargeStatus::Disconnected))
        );
        assert_eq!(parse_nova5_status_packet(&raw[..16]), None);
        raw[1] = 0xB7;
        assert_eq!(parse_nova5_status_packet(&raw), None);
    }

    #[test]
    fn parse_nova7_gen2_percentage_report() {
        let pkt = [0x00, 0xB0, 0x03, 0x35, 0x03, 0x64, 0x61];
        assert_eq!(
            parse_nova_status_packet(&pkt, false),
            Some((Some(53), ChargeStatus::Discharging))
        );
    }

    #[test]
    fn parse_nova7_charging_and_offline() {
        let chg = [0x00, 0xB0, 0x03, 80, 0x01];
        assert_eq!(
            parse_nova_status_packet(&chg, false),
            Some((Some(80), ChargeStatus::Charging))
        );

        let off = [0x00, 0xB0, 0x00, 0, 0x00];
        assert_eq!(
            parse_nova_status_packet(&off, false),
            Some((None, ChargeStatus::Sleeping))
        );

        let gen1 = [0x00, 0xB0, 0x03, 3, 0x03];
        assert_eq!(
            parse_nova_status_packet(&gen1, true),
            Some((Some(75), ChargeStatus::Discharging))
        );
    }

    #[test]
    fn parses_nova_pro_omni_reply() {
        let mut pkt = [0u8; 64];
        pkt[0] = 0x01;
        pkt[1] = 0xB0;
        pkt[6] = 99;
        pkt[14] = 0x08;
        pkt[15] = 0x00;
        assert_eq!(
            parse_nova_pro_omni_reply(&pkt),
            Some((Some(100), ChargeStatus::Discharging))
        );
        pkt[6] = 64;
        pkt[15] = 0x02;
        assert_eq!(
            parse_nova_pro_omni_reply(&pkt),
            Some((Some(64), ChargeStatus::Charging))
        );
        pkt[15] = 0x01;
        assert_eq!(
            parse_nova_pro_omni_reply(&pkt),
            Some((None, ChargeStatus::Sleeping))
        );
    }

    #[test]
    fn parse_aerox_mouse_battery_and_charging() {
        // Step 15 => (15 - 1) * 5 = 70%, discharging
        let wl = [0x00, 0xD2, 15];
        assert_eq!(
            parse_quantum_mouse_packet(&wl, 0xD2),
            Some((Some(70), ChargeStatus::Discharging))
        );

        // Bit 7 set => charging, step 17 => 80%
        let wired_chg = [0x00, 0x92, 0x80 | 17];
        assert_eq!(
            parse_quantum_mouse_packet(&wired_chg, 0x92),
            Some((Some(80), ChargeStatus::Charging))
        );

        // Step 0 => sleeping
        let off = [0x00, 0xD2, 0];
        assert_eq!(
            parse_quantum_mouse_packet(&off, 0xD2),
            Some((None, ChargeStatus::Sleeping))
        );
    }

    #[test]
    fn parse_rival_wireless_mouse_battery() {
        let pkt = [0x00, 85, 0x00, 0x00];
        assert_eq!(
            parse_rival_mouse_packet(&pkt),
            Some((Some(85), ChargeStatus::Discharging))
        );

        let chg = [0x00, 42, 0x00, 0x01];
        assert_eq!(
            parse_rival_mouse_packet(&chg),
            Some((Some(42), ChargeStatus::Charging))
        );
    }

    #[test]
    fn arctis_7_plus_variants_use_discrete_25_percent_steps() {
        for pid in [0x2212u16, 0x2216, 0x2236] {
            let mut dev = HidDeviceEntry {
                path: Vec::new(),
                path_str: format!(r"\\?\hid#vid_1038&pid_{pid:04x}&mi_03#test"),
                vid: STEELSERIES_VID,
                pid,
                usage_page: 0xFFC0,
                usage: 0x0001,
                input_len: 65,
                output_len: 65,
                feature_len: 515,
                product: "Arctis 7P+".into(),
                container_id: None,
            };
            assert!(matches!(
                headset_protocol(&dev),
                Some((SsProtocol::NovaDiscrete, Some(_)))
            ));
            dev.usage_page = 0xFF00;
            assert!(headset_protocol(&dev).is_none());
            dev.usage_page = 0x000C;
            assert!(headset_protocol(&dev).is_none());
        }

        // Exact reported #88 packet: b2=0x03 b3=0x04 b4=0x03 b5=0x00 -> 100% discharging (was 4%)
        assert_eq!(
            parse_nova_reply(
                &[0x00, 0xB0, 0x03, 0x04, 0x03, 0x00],
                SsProtocol::NovaDiscrete
            ),
            Some((Some(100), ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_nova_reply(
                &[0x00, 0xB0, 0x03, 0x01, 0x03, 0x00],
                SsProtocol::NovaDiscrete
            ),
            Some((Some(25), ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_nova_reply(
                &[0x00, 0xB0, 0x03, 0x03, 0x01, 0x00],
                SsProtocol::NovaDiscrete
            ),
            Some((Some(75), ChargeStatus::Charging))
        );
        assert_eq!(
            parse_nova_reply(
                &[0x00, 0xB0, 0x03, 0x04, 0x01, 0x00],
                SsProtocol::NovaDiscrete
            ),
            Some((Some(100), ChargeStatus::Full))
        );
        assert_eq!(
            parse_nova_reply(
                &[0x00, 0xB0, 0x00, 0x00, 0x00, 0x00],
                SsProtocol::NovaDiscrete
            ),
            Some((None, ChargeStatus::Sleeping))
        );
    }

    #[test]
    fn nova5_wired_2230_uses_mi00_and_nova5_layout() {
        let mut dev = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_1038&pid_2230&mi_00#test".into(),
            vid: STEELSERIES_VID,
            pid: 0x2230,
            usage_page: 0xFFC0,
            usage: 0x0001,
            input_len: 65,
            output_len: 65,
            feature_len: 515,
            product: "SteelSeries Arctis Nova 5".into(),
            container_id: None,
        };
        assert!(matches!(
            headset_protocol(&dev),
            Some((SsProtocol::Nova5Layout, _))
        ));
        dev.path_str = r"\\?\hid#vid_1038&pid_2230&mi_01#test".into();
        assert!(headset_protocol(&dev).is_none());

        // Exact reported #85 packet: b2=0x03 b3=0x03 b4=0x20 (32%) b5=0x01 (Charging)
        let mut pkt = [0u8; 17];
        pkt[..6].copy_from_slice(&[0x00, 0xB0, 0x03, 0x03, 0x20, 0x01]);
        assert_eq!(
            parse_nova_reply(&pkt, SsProtocol::Nova5Layout),
            Some((Some(32), ChargeStatus::Charging))
        );
    }

    #[test]
    fn nova5_wired_and_wireless_deduplicate_to_single_headset() {
        let make =
            |id: &str, name: &str, conn: ConnectionType, pct: Option<u8>, status| DeviceBattery {
                id: id.into(),
                name: name.into(),
                kind: DeviceKind::Headset,
                connection: conn,
                percent: pct,
                status,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            };

        // Case (a): both live -> keep wireless 2232 card
        let mut both_live = vec![
            make(
                "steelseries:2230",
                "SteelSeries Arctis Nova 5",
                ConnectionType::Usb,
                Some(32),
                ChargeStatus::Charging,
            ),
            make(
                "steelseries:2232",
                "Arctis Nova 5",
                ConnectionType::Wireless24G,
                Some(32),
                ChargeStatus::Charging,
            ),
        ];
        dedup_wired_headsets(&mut both_live);
        assert_eq!(both_live.len(), 1);
        assert_eq!(both_live[0].id, "steelseries:2232");
        assert_eq!(both_live[0].connection, ConnectionType::Wireless24G);

        // Case (b): wireless disconnected, wired live -> keep 2232 ID with USB reading
        let mut wl_offline = vec![
            make(
                "steelseries:2230",
                "SteelSeries Arctis Nova 5",
                ConnectionType::Usb,
                Some(32),
                ChargeStatus::Charging,
            ),
            make(
                "steelseries:2232",
                "SteelSeries Arctis Nova 5",
                ConnectionType::Wireless24G,
                None,
                ChargeStatus::Disconnected,
            ),
        ];
        dedup_wired_headsets(&mut wl_offline);
        assert_eq!(wl_offline.len(), 1);
        assert_eq!(wl_offline[0].id, "steelseries:2232");
        assert_eq!(wl_offline[0].percent, Some(32));
        assert_eq!(wl_offline[0].status, ChargeStatus::Charging);

        // Case (c): wired only -> keep USB card
        let mut wired_only = vec![make(
            "steelseries:2230",
            "SteelSeries Arctis Nova 5",
            ConnectionType::Usb,
            Some(50),
            ChargeStatus::Charging,
        )];
        dedup_wired_headsets(&mut wired_only);
        assert_eq!(wired_only.len(), 1);
        assert_eq!(wired_only[0].id, "steelseries:2230");
        assert_eq!(wired_only[0].connection, ConnectionType::Usb);
    }
}
