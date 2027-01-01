use std::time::{Duration, Instant};

use crate::hid_util::HidHandle;
use crate::model::ChargeStatus;

use super::{Protocol, Reading, decode_packed_percent, feature_query, interrupt_query, powered};

pub(super) fn parse_blk(protocol: Protocol, report: &[u8]) -> Option<Reading> {
    let [0x55, 0x65, level, state, ..] = report else {
        return None;
    };
    if report.len() != 64 {
        return None;
    }
    let level = *level;
    let state = *state;
    match protocol {
        Protocol::DarkProject if level == 1 && (1..=100).contains(&state) => {
            Some((Some(state), ChargeStatus::Unknown))
        }
        Protocol::Blk | Protocol::XiberiaK05S if state == 0x1A => {
            Some((None, ChargeStatus::Sleeping))
        }
        _ if level > 100 => None,
        Protocol::Xiberia | Protocol::XiberiaK05S if state == 0 && level > 1 => {
            Some((None, ChargeStatus::Charging))
        }
        Protocol::Blk | Protocol::Xiberia | Protocol::XiberiaK05S | Protocol::Aula
            if state == 2 =>
        {
            Some((Some(level), ChargeStatus::Discharging))
        }
        Protocol::Aula if state == 0 && level > 1 => Some((Some(level), powered(level))),
        Protocol::Blk if state == 3 => Some((Some(level), ChargeStatus::Charging)),
        Protocol::Blk | Protocol::XiberiaK05S if state == 4 => {
            Some((Some(level), ChargeStatus::Full))
        }
        _ => None,
    }
}

pub(super) fn read_blk(handle: &HidHandle, protocol: Protocol) -> Option<Reading> {
    let mut query = [0; 64];
    query[..3].copy_from_slice(&[0x55, 0x65, 1]);
    interrupt_query(handle, &query, &mut [0; 64], 550, |report| {
        parse_blk(protocol, report)
    })
}

pub(super) fn parse_maxwell(report: &[u8]) -> Option<u8> {
    let [0x07, new_len, _route, rest @ ..] = report else {
        return None;
    };
    let fresh = rest.get(..usize::from(*new_len))?;
    fresh.windows(9).find_map(|window| match window {
        [5, 0x5D, 5, 0, 0xD6, 0x0C, 0, 0, level @ 0..=100] => Some(*level),
        _ => None,
    })
}

pub(super) fn read_maxwell(handle: &HidHandle, audeze_wired: bool) -> Option<Reading> {
    let mut query = [0; 62];
    query[..9].copy_from_slice(&[6, 7, 0x80, 5, 0x5A, 3, 0, 0xD6, 0x0C]);
    handle.flush_queue();
    if !handle.write_overlapped(&query, 200) {
        return None;
    }
    for _ in 0..8 {
        if !crate::hid_util::sleep_for_poll(60) {
            break;
        }
        let mut reply = [0; 62];
        reply[0] = 7;
        if handle.get_input_report(&mut reply)
            && let Some(percent) = parse_maxwell(&reply)
        {
            let status = if audeze_wired {
                powered(percent)
            } else {
                ChargeStatus::Unknown
            };
            return Some((Some(percent), status));
        }
    }
    None
}

pub(super) fn retro_value(report: &[u8], command: u8, len: u8) -> Option<u8> {
    let [2, 4, 3, echoed, size, _, _, _, _, _, value, ..] = report else {
        return None;
    };
    (*echoed == command && *size == len && report.len() == 64).then_some(*value)
}

pub(super) fn read_retro87(handle: &HidHandle, receiver: bool) -> Option<Reading> {
    let query = |command, size| {
        let mut request = [0; 64];
        request[..3].copy_from_slice(&[0x81, 4, command]);
        interrupt_query(handle, &request, &mut [0; 64], 300, |report| {
            retro_value(report, command, size)
        })
    };
    if receiver {
        match query(0x0B, 1)? {
            0 => return Some((None, ChargeStatus::Disconnected)),
            1 => {}
            _ => return None,
        }
    }
    let level = query(0x0A, 6)?;
    (level <= 100).then_some((Some(level), ChargeStatus::Unknown))
}

pub(super) fn parse_gamesir(report: &[u8]) -> Option<Reading> {
    let [6, size, 0x0A, 1, ..] = report else {
        return None;
    };
    if report.len() != 64 || !(14..=63).contains(size) {
        return None;
    }
    Some(match report[13] {
        0xFF => (None, ChargeStatus::Charging),
        value => (Some(value.min(100)), ChargeStatus::Discharging),
    })
}

pub(super) fn read_gamesir(handle: &HidHandle) -> Option<Reading> {
    let mut query = [0; 32];
    query[..4].copy_from_slice(&[7, 3, 0x0A, 1]);
    interrupt_query(handle, &query, &mut [0; 64], 400, parse_gamesir)
}

pub(in crate::providers) fn parse_royuan(report: &[u8]) -> Option<Reading> {
    let [0, response, percent @ 1..=100, _, _, _, 1, ..] = report else {
        return None;
    };
    (*response != 0).then_some((Some(*percent), ChargeStatus::Unknown))
}

pub(super) fn read_royuan(path: &[u16], handle: &HidHandle) -> Option<Reading> {
    let mut query = [0; 65];
    query[1] = 0xF7;
    query[8] = 8;
    let report = feature_query(handle, query, 20)?;
    let parsed = parse_royuan(&report);
    if parsed.is_none() {
        let hex: Vec<String> = report.iter().take(10).map(|b| format!("{b:02X}")).collect();
        crate::diagnostics::protocol_result(path, || format!("Royuan rx={}", hex.join(" ")));
    }
    parsed
}

pub(super) fn read_pulse_explore(handle: &HidHandle, feature_len: u16) -> Option<Reading> {
    let mut report = vec![0; usize::from(feature_len)];
    for report_id in [0x82, 0xA0, 0xB0] {
        report.fill(0);
        report[0] = report_id;
        if !handle.get_feature(&mut report) || report[0] != report_id {
            return None;
        }
    }
    let sides = report[55];
    let level = [sides & 0x0F, sides >> 4]
        .into_iter()
        .filter(|level| *level > 0)
        .min()?;
    Some((
        Some((u16::from(level) * 100 / 15) as u8),
        ChargeStatus::Unknown,
    ))
}

pub(super) fn read_fractal(handle: &HidHandle, receiver: bool) -> Option<Reading> {
    let query = |recipient| {
        let mut request = [0; 64];
        request[..3].copy_from_slice(&[2, recipient, 0x21]);
        interrupt_query(handle, &request, &mut [0; 64], 850, |reply| {
            if !reply.starts_with(&[2, recipient, 0x21]) {
                return None;
            }
            Some((*reply.get(4)?, *reply.get(15)?, *reply.get(23)?))
        })
    };
    if receiver && query(0x11)?.0 != 1 {
        return Some((None, ChargeStatus::Disconnected));
    }
    let (_, percent, powered_state) = query(0xF1)?;
    if percent > 100 || powered_state > 1 {
        return None;
    }
    Some((
        Some(percent),
        if powered_state == 1 {
            powered(percent)
        } else {
            ChargeStatus::Discharging
        },
    ))
}

pub(super) fn parse_cherry(report: &[u8]) -> Option<Reading> {
    let [4, _, _, 0x1A, _, _, _, _, percent @ 0..=100, charge, ..] = report else {
        return None;
    };
    Some((
        Some(*percent),
        if *charge != 0 {
            powered(*percent)
        } else {
            ChargeStatus::Discharging
        },
    ))
}

pub(super) fn read_cherry(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 64];
    request[..8].copy_from_slice(&[4, 0x72, 0, 0x1A, 3, 0, 0, 0x55]);
    interrupt_query(handle, &request, &mut [0; 64], 950, parse_cherry)
}

pub(super) fn parse_rainy75(report: &[u8]) -> Option<Reading> {
    if report.len() != 64 || !report.starts_with(&[4, 0, 0, 0x1A, 6, 0, 0, 0]) || report[9] > 1 {
        return None;
    }
    parse_cherry(report)
}

pub(super) fn read_rainy75(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 64];
    request[..5].copy_from_slice(&[4, 0, 0, 0x1A, 6]);
    // The receiver only answers during short recurring radio windows (#22).
    let deadline = Instant::now() + Duration::from_millis(5400);
    while Instant::now() < deadline {
        if crate::hid_util::poll_stopped() {
            break;
        }
        if let Some(reading) = interrupt_query(handle, &request, &mut [0; 64], 150, parse_rainy75) {
            return Some(reading);
        }
        if !crate::hid_util::sleep_for_poll(20) {
            break;
        }
    }
    None
}

pub(super) fn parse_zhuaudio(report: &[u8]) -> Option<Reading> {
    if report.len() < 14
        || !report.starts_with(&[0xCE, 0xEA, 0x80, 0x00, 0x08, 0x00, 0xFF])
        || !matches!(report[7], 0x08 | 0x0A)
        || report[8] != 0x04
        || report[9] != 0x07
        || report[13] != 0xAA
    {
        return None;
    }
    decode_packed_percent(report[10])
}

pub(super) fn read_zhuaudio(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0u8; 64];
    request[..12].copy_from_slice(&[
        0xCD, 0xEE, 0x80, 0x00, 0x06, 0x00, 0xFF, 0x08, 0x02, 0xFE, 0x07, 0xAA,
    ]);
    interrupt_query(handle, &request, &mut [0; 64], 800, parse_zhuaudio)
}
