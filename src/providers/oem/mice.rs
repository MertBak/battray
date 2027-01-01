use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::ChargeStatus;

use super::{
    Protocol, Reading, decode_packed_percent, feature_query, interrupt_query, powered, profile,
    read_interrupt,
};

pub(super) fn vaxee_value(report: &[u8], command: u8) -> Option<u8> {
    let [0x0E, 0xA5, echoed, _, 1, value, ..] = report else {
        return None;
    };
    (*echoed == command).then_some(*value)
}

pub(super) fn read_vaxee(handle: &HidHandle) -> Option<Reading> {
    let query = |command| {
        let mut request = [0; 64];
        request[..5].copy_from_slice(&[0x0E, 0xA5, command, 1, 1]);
        vaxee_value(&feature_query(handle, request, 100)?, command)
    };
    let level = query(0x0B).or_else(|| query(0x0B)).filter(|v| *v <= 20)? * 5;
    let status = match query(0x10) {
        Some(0) => ChargeStatus::Discharging,
        Some(_) => powered(level),
        None => ChargeStatus::Unknown,
    };
    Some((Some(level), status))
}

pub(super) fn mousepix_value(report: &[u8], sequence: u8) -> Option<u8> {
    let [3, 0x50, 0, size, echo, 1, payload @ ..] = report else {
        return None;
    };
    (*echo == sequence && *size > 0 && usize::from(*size) <= payload.len()).then(|| payload[0])
}

pub(super) fn read_mousepix(handle: &HidHandle, seq: u8, receiver: bool) -> Option<Reading> {
    let query = |command, page| {
        let mut request = [0; 64];
        request[..7].copy_from_slice(&[3, 0, 0x50, 0, seq, command, page]);
        request[1] = request[2..7]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        mousepix_value(&feature_query(handle, request, 45)?, seq)
    };
    if receiver {
        match query(0x47, 0) {
            Some(0) => return Some((None, ChargeStatus::Disconnected)),
            Some(1) => {}
            _ => return None,
        }
    }
    let packed = query(0x4F, 0x81)?;
    decode_packed_percent(packed)
}

pub(in crate::providers) fn sc900_receiver(dev: &HidDeviceEntry) -> bool {
    dev.vid == 0x093A
        && dev.pid == 0x522C
        && matches!(profile(dev).map(|s| s.protocol), Some(Protocol::Sc900Pro))
}

// SC900 Pro status input (#47). Byte 2 carries DPI/rate settings, not the level.
pub(in crate::providers) fn parse_sc900_pro(report: &[u8]) -> Option<Reading> {
    let [0x09, packed, ..] = report else {
        return None;
    };
    if report.len() != 33 || packed & 0x7F == 0 {
        return None;
    }
    decode_packed_percent(*packed)
}

pub(super) fn read_sc900_pro(dev: &HidDeviceEntry) -> Option<Reading> {
    let handle = HidHandle::open_read(&dev.path, true)?;
    let receiver = sc900_receiver(dev);
    // One-shot probes have no background listener. Ask for the same input
    // report using standard HID GET_REPORT before waiting for a passive push.
    if receiver {
        let mut report = [0; 33];
        report[0] = 9;
        if handle.get_input_report(&mut report)
            && let Some(reading) = parse_sc900_pro(&report)
        {
            crate::diagnostics::protocol_result(&dev.path, || {
                format!("SC900 Pro snapshot=09 {:02X} {:02X}", report[1], report[2])
            });
            return Some(reading);
        }
    }
    let mut sample = None;
    let reading = read_interrupt(
        &handle,
        &mut [0; 33],
        Instant::now() + Duration::from_millis(if receiver { 5000 } else { 2200 }),
        |report| {
            if let [0x09, level, settings, ..] = report {
                sample = Some((*level, *settings));
            }
            parse_sc900_pro(report)
        },
    );
    crate::diagnostics::protocol_result(&dev.path, || match sample {
        Some((a, b)) => format!("SC900 Pro input=09 {a:02X} {b:02X}"),
        None => "SC900 Pro no status input".into(),
    });
    reading
}

pub(super) fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |mut crc, &byte| {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let high = crc & 0x8000 != 0;
            crc <<= 1;
            if high {
                crc ^= 0x1021;
            }
        }
        crc
    })
}

pub(super) fn build_darkrim_request(seq: u8, sub: u8, more: u8) -> [u8; 65] {
    let mut request = [0; 65];
    request[1..12].copy_from_slice(&[0xFE, seq, 0x10, 0, sub, 0, more, 2, 0, 1, 0]);
    let crc = crc16(&request[1..12]).to_be_bytes();
    request[12..14].copy_from_slice(&crc);
    request
}

pub(super) fn parse_darkrim_seq(report: &[u8], expected_seq: u8) -> Option<Reading> {
    if report.len() < 12
        || report[0] != 0
        || report[1] != 0xFE
        || report[2] != expected_seq
        || !matches!(report[3], 0x10 | 0x11)
        || !matches!(report[5], 2 | 3)
    {
        return None;
    }
    let payload_len = usize::from(u16::from_le_bytes([report[8], report[9]]));
    if payload_len == 0 || 10 + payload_len + 2 > report.len() {
        return None;
    }
    let expected_crc = u16::from_be_bytes([report[10 + payload_len], report[11 + payload_len]]);
    if crc16(&report[1..10 + payload_len]) != expected_crc {
        return None;
    }
    let payload = &report[10..10 + payload_len];
    let mut i = 0;
    while i + 2 <= payload.len() {
        let t = payload[i];
        let ln = usize::from(payload[i + 1]);
        if i + 2 + ln > payload.len() {
            break;
        }
        if t == 1 && ln >= 1 {
            return decode_packed_percent(payload[i + 2]);
        }
        i += 2 + ln;
    }
    None
}

#[cfg(test)]
pub(super) fn parse_darkrim(report: &[u8]) -> Option<Reading> {
    parse_darkrim_seq(report, 3)
}

pub(super) fn read_darkrim(handle: &HidHandle) -> Option<Reading> {
    let mut input = [0; 65];
    for (seq, sub, more) in [(3u8, 1u8, 1u8), (0, 2, 0)] {
        let request = build_darkrim_request(seq, sub, more);
        if let Some(reading) = interrupt_query(handle, &request, &mut input, 450, |r| {
            parse_darkrim_seq(r, seq)
        }) {
            return Some(reading);
        }
    }
    None
}

pub(super) fn parse_inphic(report: &[u8]) -> Option<(&'static str, Reading)> {
    let [3, model, 0x41, state, level @ 0..=100] = report else {
        return None;
    };
    let name = match model {
        0x73 => "Inphic IN10R MAX",
        0x74 => "Inphic IN10 MAX",
        _ => return None,
    };
    let status = match state {
        1 => ChargeStatus::Discharging,
        2 if *level == 100 => ChargeStatus::Full,
        3 => powered(*level),
        _ => return None,
    };
    Some((name, (Some(*level), status)))
}

pub(super) fn read_inphic(dev: &HidDeviceEntry) -> Option<(&'static str, Reading)> {
    let handle = HidHandle::open_read(&dev.path, true)?;
    let deadline = Instant::now() + Duration::from_millis(8700);
    let mut previous = None;
    read_interrupt(&handle, &mut [0; 5], deadline, |report| {
        let reading = parse_inphic(report)?;
        if reading.1.0 != Some(100) || previous == Some(reading) {
            return Some(reading);
        }
        previous = Some(reading);
        None
    })
}

pub(super) fn parse_attack_shark_x11(report: &[u8]) -> Option<Reading> {
    let [3, 0x55, 0x40, state, level @ 0..=100] = report else {
        return None;
    };
    let status = match state {
        1 => ChargeStatus::Discharging,
        2 => ChargeStatus::Unknown, // External power, but charge completion is not confirmed.
        3 => ChargeStatus::Charging,
        _ => return None,
    };
    Some((Some(*level), status))
}

pub(super) fn parse_attack_shark_x6(report: &[u8]) -> Option<Reading> {
    let [3, 0x10, 0x40, state, level @ 0..=10] = report else {
        return None;
    };
    let percent = *level * 10;
    let status = match state {
        1 => ChargeStatus::Discharging,
        2 => {
            if percent >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Unknown
            }
        }
        3 => ChargeStatus::Charging,
        _ => return None,
    };
    Some((Some(percent), status))
}

pub(super) fn parse_attack_shark(report: &[u8]) -> Option<(&'static str, Reading)> {
    if let Some(reading) = parse_attack_shark_x11(report) {
        return Some(("Attack Shark X11", reading));
    }
    if let Some(reading) = parse_attack_shark_x6(report) {
        return Some(("Attack Shark X6", reading));
    }
    None
}

pub(super) fn read_attack_shark(dev: &HidDeviceEntry) -> Option<(&'static str, Reading)> {
    let handle = HidHandle::open_read(&dev.path, true)?;
    let mut previous = None;
    read_interrupt(
        &handle,
        &mut [0; 5],
        Instant::now() + Duration::from_millis(8700),
        |report| {
            // X11 sends a single false 100% after connection before actual readings.
            let reading = parse_attack_shark(report);
            let confirmed = reading.is_some() && reading == previous;
            previous = reading;
            if confirmed { reading } else { None }
        },
    )
}

pub(super) fn parse_areson(packet: &[u8]) -> Option<Reading> {
    let [9, 4, 0, 0, 0, 2, level @ 0..=10, charge, ..] = packet else {
        return None;
    };
    if packet.len() != 17 || packet.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0x55 {
        return None;
    }
    let percent = level * 10;
    Some((
        Some(percent),
        if *charge == 0 {
            ChargeStatus::Discharging
        } else {
            powered(percent)
        },
    ))
}

pub(super) fn read_areson(dev: &HidDeviceEntry, entries: &[HidDeviceEntry]) -> Option<Reading> {
    let container = dev.container_id.as_deref()?;
    let input = entries.iter().find(|entry| {
        entry.container_id.as_deref() == Some(container)
            && (
                entry.vid,
                entry.pid,
                entry.usage_page,
                entry.usage,
                entry.input_len,
            ) == (dev.vid, dev.pid, 0xFF01, 0, 17)
            && crate::diagnostics::interface_name(&entry.path_str).starts_with("mi_01&col05")
    })?;
    let reader = HidHandle::open_read(&input.path, true)?;
    let writer = HidHandle::open_feature(&dev.path)?;
    let mut query = [0; 17];
    query[..2].copy_from_slice(&[8, 4]);
    query[16] = 0x49;
    reader.flush_queue();
    if !writer.set_feature(&query) {
        return None;
    }
    read_interrupt(
        &reader,
        &mut [0; 17],
        Instant::now() + Duration::from_millis(900),
        parse_areson,
    )
}

pub(super) fn parse_machenike(report: &[u8], receiver: bool) -> Option<Reading> {
    let [
        0x51,
        6,
        _,
        _,
        0x8A,
        0x24,
        0x4E,
        0xFF,
        _,
        _,
        mode,
        level,
        charge,
        ..,
    ] = report
    else {
        return None;
    };
    if report.len() != 21 || mode & 7 != u8::from(receiver) {
        return None;
    }
    if receiver && mode & 8 == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    if *level > 100 || *charge > 1 {
        return None;
    }
    Some((
        Some(*level),
        if *charge == 0 {
            ChargeStatus::Discharging
        } else {
            powered(*level)
        },
    ))
}

pub(super) fn read_machenike(handle: &HidHandle, receiver: bool) -> Option<Reading> {
    let mut query = [0; 21];
    query[..2].copy_from_slice(&[0x51, 6]);
    parse_machenike(&feature_query(handle, query, 10)?, receiver)
}

pub(in crate::providers) fn rapoo_receiver(dev: &HidDeviceEntry) -> bool {
    dev.vid == 0x24AE
        && matches!(dev.pid, 0x1413 | 0x1414 | 0x1417)
        && (dev.usage_page, dev.usage) == (0xFF00, 2)
        && matches!(dev.input_len, 13 | 16 | 19)
        && dev.input_len == dev.output_len
}

pub(in crate::providers) fn parse_rapoo(report: &[u8], receiver: bool) -> Option<Reading> {
    let [7, mode, _, _, _, _, _, state, level @ 0..=100, ..] = report else {
        return None;
    };
    if mode & 0x0F != if receiver { 0 } else { 2 } {
        return None;
    }
    match state {
        1 => Some((Some(*level), ChargeStatus::Discharging)),
        2 if !receiver && *level <= 1 => Some((None, ChargeStatus::Charging)),
        2 => Some((Some(*level), powered(*level))),
        _ => None,
    }
}

pub(super) fn read_rapoo(dev: &HidDeviceEntry, receiver: bool) -> Option<Reading> {
    let handle = HidHandle::open_read(&dev.path, true)?;
    let mut reply = vec![0; usize::from(dev.input_len)];
    read_interrupt(
        &handle,
        &mut reply,
        Instant::now() + Duration::from_millis(400),
        |report| parse_rapoo(report, receiver),
    )
}

pub(super) fn parse_nzxt(report: &[u8]) -> Option<Reading> {
    let reply = report.strip_prefix(&[0]).unwrap_or(report);
    if !reply.starts_with(&[0x4E, 2, 0x97]) || reply.len() < 23 {
        return None;
    }
    let percent = u16::from_le_bytes([reply[17], reply[18]]);
    if percent > 100 {
        return None;
    }
    let percent = percent as u8;
    Some((
        Some(percent),
        if reply[22] & 1 != 0 {
            powered(percent)
        } else {
            ChargeStatus::Discharging
        },
    ))
}

pub(super) fn read_nzxt(dev: &HidDeviceEntry, handle: &HidHandle) -> Option<Reading> {
    let mut request = vec![0; usize::from(dev.output_len)];
    let offset = usize::from(dev.output_len == 65);
    request[offset..offset + 5].copy_from_slice(&[0x4E, 2, 0x81, 0, 0xB0]);
    let mut reply = vec![0; usize::from(dev.input_len)];
    interrupt_query(handle, &request, &mut reply, 550, parse_nzxt)
}

pub(super) fn parse_pulsar_b4(report: &[u8]) -> Option<Reading> {
    let reply = report.strip_prefix(&[0]).unwrap_or(report);
    let [0xB4, level @ 0..=100, _, _, _, 0x40, charging @ 0..=1, ..] = reply else {
        return None;
    };
    Some((
        Some(*level),
        if *charging == 0 {
            ChargeStatus::Discharging
        } else {
            powered(*level)
        },
    ))
}

pub(super) fn read_pulsar_b4(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 65];
    request[1] = 0xB4;
    interrupt_query(handle, &request, &mut [0; 65], 700, parse_pulsar_b4)
}

pub(super) fn read_pulsar_feinmann(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 65];
    request[2..5].copy_from_slice(&[8, 0x81, 1]);
    request[63] = 0x8A;
    if !handle.set_feature(&request) {
        return None;
    }
    for _ in 0..6 {
        if !crate::hid_util::sleep_for_poll(50) {
            return None;
        }
        let mut reply = [0; 65];
        if !handle.get_feature(&mut reply) {
            break;
        }
        if reply[..5] == [0, 1, 8, 0x81, 1] && (1..=100).contains(&reply[7]) {
            return Some((Some(reply[7]), ChargeStatus::Unknown));
        }
    }
    None
}

pub(super) fn parse_hyperx_mouse(report: &[u8], protocol: Protocol) -> Option<Reading> {
    let (percent, state) = match (protocol, report) {
        (Protocol::HasteOriginal, [0, 0x51, _, _, _, pct @ 1..=100, state, ..]) => (*pct, *state),
        (Protocol::Dart, [0, 0x51, 0, 0, 3, pct @ 0..=100, state, ..]) => (*pct, *state),
        (Protocol::Dart, [0, 0x51, 0, 2, 0xEC, ..]) => return Some((None, ChargeStatus::Sleeping)),
        (Protocol::Haste2, [0x51, 2, pct @ 0..=100, state, ..]) => (*pct, *state),
        _ => return None,
    };
    let status = match state {
        0 => ChargeStatus::Discharging,
        1 => powered(percent),
        2 if !matches!(protocol, Protocol::Dart) => ChargeStatus::Full,
        _ => return None,
    };
    Some((Some(percent), status))
}

pub(super) fn read_hyperx_mouse(
    handle: &HidHandle,
    protocol: Protocol,
    receiver: bool,
) -> Option<Reading> {
    if matches!(protocol, Protocol::Haste2) {
        let mut request = [0; 64];
        if receiver {
            request[..2].copy_from_slice(&[0x52, 1]);
            if interrupt_query(handle, &request, &mut [0; 64], 450, |reply| match reply {
                [0x53, 1, link @ 0..=1, ..] => Some(*link),
                _ => None,
            }) == Some(0)
            {
                return Some((None, ChargeStatus::Sleeping));
            }
        }
        request[..2].copy_from_slice(&[0x50, 2]);
        return (0..3).find_map(|_| {
            interrupt_query(handle, &request, &mut [0; 64], 350, |reply| {
                parse_hyperx_mouse(reply, protocol)
            })
        });
    }
    let mut request = [0; 65];
    request[1] = 0x51;
    interrupt_query(handle, &request, &mut [0; 65], 800, |reply| {
        parse_hyperx_mouse(reply, protocol)
    })
}

pub(super) fn read_bitmouse(handle: &HidHandle, zero: bool, receiver: bool) -> Option<Reading> {
    let query = |cmd| {
        let target = u8::from(!zero || receiver);
        let mut request = [0; 64];
        request[..8].copy_from_slice(&[8, 0, 0x72, 2, 0, target, cmd, 1]);
        request[1] = if zero {
            0x7D
        } else {
            request[2..8]
                .iter()
                .fold(0u8, |sum, &byte| sum.wrapping_add(byte))
        };
        interrupt_query(handle, &request, &mut [0; 64], 700, |reply| match reply {
            [8, 0x72, status, _, 0, echo, 1, value, ..]
                if *echo == cmd && (if zero { *status == 0 } else { *status != 0xFF }) =>
            {
                Some(*value)
            }
            _ => None,
        })
    };
    let percent = query(7).filter(|n| *n <= 100)?;
    let charging = match (zero, receiver) {
        (true, true) => None,
        (true, false) => query(8).map(|n| n == 2),
        (false, _) => query(0x0F).filter(|n| *n <= 1).map(|n| n == 1),
    };
    let status = match charging {
        Some(true) => powered(percent),
        Some(false) => ChargeStatus::Discharging,
        None => ChargeStatus::Unknown,
    };
    Some((Some(percent), status))
}

pub(super) fn parse_mchose_ax5(report: &[u8]) -> Option<Reading> {
    if report.len() != 65 || !report.starts_with(&[0x11, 0xF9]) {
        return None;
    }
    let vid = u16::from_le_bytes([!report[2], !report[3]]);
    let pid = u16::from_le_bytes([!report[4], !report[5]]);
    let flags = !report[10];
    let percent = !report[11];
    let charge = !report[12];
    if !matches!(vid, 0x5253 | 0x3837)
        || pid == 0
        || flags & 0x0F != 9
        || percent > 100
        || charge > 1
    {
        return None;
    }
    Some((
        Some(percent),
        if charge == 1 {
            powered(percent)
        } else {
            ChargeStatus::Discharging
        },
    ))
}

pub(super) fn read_mchose_ax5(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 65];
    request[0] = 0x11;
    request[1..21].fill(0xFF);
    request[1] = 0xF9;
    for _ in 0..3 {
        if !handle.set_feature(&request) {
            return None;
        }
        if !crate::hid_util::sleep_for_poll(120) {
            return None;
        }
        let mut reply = [0; 65];
        reply[0] = 0x11;
        if handle.get_feature(&mut reply)
            && let Some(reading) = parse_mchose_ax5(&reply)
        {
            return Some(reading);
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MchoseV3Reply {
    Reading(Reading),
    BusySleeping,
}

pub(super) fn build_mchose_v3_info_query() -> [u8; 64] {
    let mut frame = [0u8; 64];
    // MCHOSE V3 M-frame: [0x4D, version=0x01, flags=0x01 (XOR), len=0, cmd=0x0900 LE, biz=0, seq=0, xor]
    frame[..9].copy_from_slice(&[0x4D, 0x01, 0x01, 0x00, 0x00, 0x09, 0x00, 0x00, 0x08]);
    frame
}

pub(super) fn parse_mchose_v3_info(report: &[u8]) -> Option<MchoseV3Reply> {
    for off in [0usize, 1] {
        if report.len() < off + 8 || report[off] != 0x4D || report[off + 1] != 0x01 {
            continue;
        }
        let declared = report[off + 3] as usize;
        if report.len() < off + 8 + declared {
            continue;
        }
        let cmd = u16::from_le_bytes([report[off + 4], report[off + 5]]);
        if cmd != 0x0900 {
            continue;
        }
        let payload = &report[off + 8..off + 8 + declared];
        if declared < 14 {
            return (payload.first() == Some(&0xFF)).then_some(MchoseV3Reply::BusySleeping);
        }
        let connect = payload[10];
        let charge = payload[11];
        let percent = payload[12];
        if connect == 0 || percent == 0 {
            return Some(MchoseV3Reply::Reading((None, ChargeStatus::Sleeping)));
        }
        if (1..=100).contains(&percent) {
            let status = if charge == 1 {
                powered(percent)
            } else {
                ChargeStatus::Discharging
            };
            return Some(MchoseV3Reply::Reading((Some(percent), status)));
        }
        return None;
    }
    None
}

pub(super) fn read_mchose_v3(dev: &HidDeviceEntry) -> Option<Reading> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let req = build_mchose_v3_info_query();
    let mut saw_busy = false;
    let mut result = None;
    for attempt in 0..3 {
        if attempt > 0 && !crate::hid_util::sleep_for_poll(50) {
            break;
        }
        handle.flush_queue();
        if !handle.write_overlapped(&req, 350) {
            break;
        }
        let mut resp = [0u8; 64];
        let mut retry = false;
        for _ in 0..6 {
            let Some(n) = handle.read_overlapped(&mut resp, 350) else {
                break;
            };
            match parse_mchose_v3_info(&resp[..n]) {
                Some(MchoseV3Reply::Reading(reading)) => {
                    result = Some(reading);
                    break;
                }
                Some(MchoseV3Reply::BusySleeping) => {
                    saw_busy = true;
                    retry = true;
                    break;
                }
                None => continue,
            }
        }
        if result.is_some() || !retry {
            break;
        }
    }
    let reading = result.or_else(|| saw_busy.then_some((None, ChargeStatus::Sleeping)));
    crate::diagnostics::protocol_result(&dev.path, || match reading {
        Some((Some(pct), status)) => format!("MCHOSE V3 4D/0900 {pct}% {status:?}"),
        Some((None, ChargeStatus::Sleeping)) => "MCHOSE V3 4D/0900 sleeping/busy".into(),
        _ => "MCHOSE V3 4D/0900: no matching reply".into(),
    });
    reading
}

pub(super) fn parse_roccat_kone(report: &[u8]) -> Option<Reading> {
    match report {
        [0, 0x90, 0x0A, 4, 0, 0, percent @ 0..=100, ..] => {
            Some((Some(*percent), ChargeStatus::Unknown))
        }
        [0, 0x90, 0x0A, 3, ..] => Some((None, ChargeStatus::Sleeping)),
        _ => None,
    }
}

pub(super) fn read_roccat(handle: &HidHandle, headset: bool) -> Option<Reading> {
    let mut query = [0; 65];
    if headset {
        query[..5].copy_from_slice(&[0, 0x8A, 7, 6, 1]);
        interrupt_query(handle, &query, &mut [0; 65], 1100, |report| match report {
            [0, 0x8A, 0x83, 6, 2, level, _, _, _, _, _, state, ..] => match state {
                0 if *level <= 5 => Some((Some(*level * 20), ChargeStatus::Discharging)),
                1 if *level <= 6 => Some((None, ChargeStatus::Charging)),
                _ => None,
            },
            _ => None,
        })
    } else {
        query[..3].copy_from_slice(&[0, 0x90, 0x0A]);
        interrupt_query(handle, &query, &mut [0; 65], 700, parse_roccat_kone)
    }
}

pub(super) fn parse_raigor(report: &[u8]) -> Option<Reading> {
    let level = match report {
        [0xB5, 5, 0x94, 4, _, _, percent @ 1..=100, _]
        | [0xB5, 0x67, _, _, _, _, _, percent @ 1..=100] => *percent,
        _ => return None,
    };
    Some((Some(level), ChargeStatus::Unknown))
}

pub(super) fn read_atk_nano(handle: &HidHandle) -> Option<Reading> {
    handle.flush_queue();
    if !handle.set_feature(&[0, 0x82, 0, 0, 0, 0, 0, 0, 0]) {
        return None;
    }
    read_interrupt(
        handle,
        &mut [0; 65],
        Instant::now() + Duration::from_millis(700),
        |report| match report {
            [0, 0x82, _, _, _, _, _, _, _, _, 0, ..] => Some((None, ChargeStatus::Sleeping)),
            [0, 0x82, _, _, _, _, _, _, _, value, _, ..] if (value & 0x7F) > 0 => {
                decode_packed_percent(*value)
            }
            _ => None,
        },
    )
}

pub(super) fn cooler_master_model_name(pid: u16, model: u8) -> &'static str {
    match (pid, model) {
        (0x0167, _) | (0x01B7, 0x70) => "Cooler Master MM731",
        (0x0169, _) | (0x01B7, 0x50) => "Cooler Master MM712",
        _ => "Cooler Master Wireless Mouse",
    }
}

pub(super) fn parse_cooler_master(pid: u16, report: &[u8]) -> Option<(&'static str, Reading)> {
    let payload = report.strip_prefix(&[0x00]).unwrap_or(report);
    if payload.len() < 13 || payload[0] != 0x47 || payload[1] != 0x81 || payload[10] > 100 {
        return None;
    }
    let percent = (1..=100).contains(&payload[10]).then_some(payload[10]);
    let charging = payload[11] != 0;
    let status = match (percent, charging) {
        (Some(pct), true) => powered(pct),
        (Some(_), false) => ChargeStatus::Discharging,
        (None, true) => ChargeStatus::Charging,
        (None, false) => ChargeStatus::Sleeping,
    };
    Some((cooler_master_model_name(pid, payload[2]), (percent, status)))
}

pub(super) fn read_cooler_master(
    dev: &HidDeviceEntry,
    handle: &HidHandle,
) -> Option<(&'static str, Reading)> {
    let mut out_buf = vec![0u8; usize::from(dev.output_len).max(4)];
    out_buf[..4].copy_from_slice(&[0x00, 0x46, 0x81, 0x00]);
    let mut in_buf = vec![0u8; usize::from(dev.input_len).max(33)];
    interrupt_query(handle, &out_buf, &mut in_buf, 600, |report| {
        parse_cooler_master(dev.pid, report)
    })
}

pub(super) fn parse_ninjutso_sora_v2(report: &[u8], cable: bool, is_8k: bool) -> Option<Reading> {
    if report.len() < 13 || report[0] != 0x05 || report[1] != 0x15 || report[9] > 100 {
        return None;
    }
    let charging = report[10] != 0;
    let full = report[11] != 0;
    let online = cable || report[12] != 0 || (is_8k && charging);
    if !online {
        return Some((None, ChargeStatus::Sleeping));
    }
    let percent = if report[9] == 0 { 100 } else { report[9] };
    let status = if full || (percent == 100 && (charging || cable)) {
        ChargeStatus::Full
    } else if charging || cable {
        ChargeStatus::Charging
    } else {
        ChargeStatus::Discharging
    };
    Some((Some(percent), status))
}

pub(super) fn read_ninjutso_sora_v2(
    dev: &HidDeviceEntry,
    handle: &HidHandle,
    cable: bool,
) -> Option<Reading> {
    let is_8k = matches!(dev.pid, 0xAE8A | 0xAE8C | 0xAE12 | 0xAE14 | 0xAE16 | 0xAD8C);
    let mut request = [0u8; 32];
    request[0] = 0x05;
    request[1] = 0x15;
    request[4] = 0x01;
    let mut last_raw: Option<[u8; 32]> = None;
    let mut saw_sleeping = false;
    for attempt in 0..4 {
        if attempt > 0 && !crate::hid_util::sleep_for_poll(90) {
            break;
        }
        if !handle.set_feature(&request) {
            break;
        }
        if !crate::hid_util::sleep_for_poll(20) {
            break;
        }
        let mut reply = [0u8; 32];
        reply[0] = 0x05;
        if handle.get_feature(&mut reply) {
            last_raw = Some(reply);
            if let Some(reading) = parse_ninjutso_sora_v2(&reply, cable, is_8k) {
                if reading.1 == ChargeStatus::Sleeping {
                    saw_sleeping = true;
                    continue;
                }
                return Some(reading);
            }
        }
    }
    if saw_sleeping {
        return Some((None, ChargeStatus::Sleeping));
    }
    crate::diagnostics::protocol_result(&dev.path, || match last_raw {
        Some(raw) => {
            let hex: Vec<String> = raw.iter().take(16).map(|b| format!("{b:02X}")).collect();
            format!("Ninjutso Sora V2 rx={}", hex.join(" "))
        }
        None => "Ninjutso Sora V2: no feature reply".into(),
    });
    None
}

pub(super) fn parse_ninjutso_feature06(report: &[u8], cmd: u8) -> Option<u8> {
    (report.len() == 16 && report[0] == 0x06 && report[1] == cmd).then_some(report[8])
}

pub(super) fn query_ninjutso_feature06(handle: &HidHandle, cmd: u8) -> Option<u8> {
    let mut request = [0u8; 16];
    request[0] = 0x06;
    request[1] = cmd;
    request[4] = 0x01;
    if !handle.set_feature(&request) {
        return None;
    }
    for _ in 0..3 {
        if !crate::hid_util::sleep_for_poll(30) {
            return None;
        }
        let mut reply = [0u8; 16];
        reply[0] = 0x06;
        if handle.get_feature(&mut reply)
            && let Some(val) = parse_ninjutso_feature06(&reply, cmd)
        {
            return Some(val);
        }
    }
    None
}

pub(super) fn read_ninjutso_feature06(dev: &HidDeviceEntry, handle: &HidHandle) -> Option<Reading> {
    let is_sora_v3 = matches!(dev.pid, 0xEB02 | 0xE010);
    let is_wired = matches!(dev.pid, 0xE010 | 0xE020);
    if !is_wired && !is_sora_v3 && query_ninjutso_feature06(handle, 0x13)? == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let level =
        query_ninjutso_feature06(handle, 0x12).filter(|&v| v <= 100 && (!is_sora_v3 || v > 0))?;
    let charging = query_ninjutso_feature06(handle, 0x11)? != 0;
    let status = if charging {
        powered(level)
    } else {
        ChargeStatus::Discharging
    };
    Some((Some(level), status))
}
