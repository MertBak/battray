use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const LOGITECH_VID: u16 = 0x046D;
const HIDPP_ERR_INVALID_PARAM_VALUE: u8 = 0x08;
const HIDPP_ERR_RESOURCE_ERROR: u8 = 0x09;
const HIDPP10_GET_LONG_REGISTER: u8 = 0x83;
const HIDPP10_REG_PAIRING_INFO: u8 = 0xB5;
const LOGI_BOLT_PID: u16 = 0xC548;
const HIDPP_DEFAULT_TIMEOUT_MS: u32 = 250;
const HIDPP_PAIRED_TIMEOUT_MS: u32 = 300;
const HIDPP_RETRY_TIMEOUT_MS: u32 = 350;
const HIDPP_SHORT_DRAIN_MS: u64 = 15;

/// HID++ software IDs are 1..=15. Replies echo the request's software ID,
/// while device notifications use 0, and a reply to an earlier request carries
/// that earlier request's software ID.
const SW_ID_MASK: u8 = 0x0F;

static NEXT_SW_ID: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

fn next_sw_id() -> u8 {
    use std::sync::atomic::Ordering::Relaxed;

    let mut id = NEXT_SW_ID.load(Relaxed);
    loop {
        match NEXT_SW_ID.compare_exchange_weak(id, id % 15 + 1, Relaxed, Relaxed) {
            Ok(_) => return id,
            Err(current) => id = current,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplyMatch {
    /// Reply to this request.
    Reply,
    /// Error reply (HID++ 1.0 0x8F or HID++ 2.0 0xFF) to this request, carrying the error code.
    Error(u8),
    /// Unrelated report: notification, or a late reply to another request.
    Other,
}

/// Classifies an input report against the request that was just sent.
///
/// A reply echoes the device index, feature index and the full
/// function/software-ID byte of its request. Matching only the function nibble
/// would also accept notifications (software ID 0) and late replies to earlier
/// requests, which can carry unrelated payload bytes.
fn classify_reply(
    resp: &[u8],
    n: usize,
    report_id: u8,
    dev_idx: u8,
    feat_idx: u8,
    func_sw: u8,
) -> ReplyMatch {
    // A long HID++ request can receive a short reply, including HID++ 1.0 errors.
    if n < 7 || n > resp.len() || (resp[0] != report_id && !(report_id == 0x11 && resp[0] == 0x10))
    {
        return ReplyMatch::Other;
    }
    // Some Bluetooth devices answer a request addressed to 0xFF with device
    // index 0x00 (and the other way round), as Solaar also accounts for.
    let same_device = resp[1] == dev_idx || (dev_idx == 0xFF && resp[1] == 0x00);
    if !same_device {
        return ReplyMatch::Other;
    }
    if resp[2] == 0x8F || resp[2] == 0xFF {
        // HID++ 2.0 error: byte 3 = requested feature index, byte 4 = requested function/sw, byte 5 = error code.
        // HID++ 1.0 error: byte 3 = requested sub ID, byte 4 = requested address, byte 5 = error code.
        return if resp[3] == feat_idx && resp[4] == func_sw {
            ReplyMatch::Error(resp.get(5).copied().unwrap_or(0))
        } else {
            ReplyMatch::Other
        };
    }
    if resp[2] == feat_idx && resp[3] == func_sw {
        ReplyMatch::Reply
    } else {
        ReplyMatch::Other
    }
}

#[allow(clippy::too_many_arguments)]
fn hidpp_exchange(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
    feat_idx: u8,
    func_sw: u8,
    params: &[u8],
    timeout_ms: u32,
) -> Result<Vec<u8>, Option<u8>> {
    // Rotate the software ID to distinguish recent requests and notifications.
    let func_sw = (func_sw & !SW_ID_MASK) | next_sw_id();
    let mut req = vec![0u8; report_len];
    req[0] = report_id;
    req[1] = dev_idx;
    req[2] = feat_idx;
    req[3] = func_sw;
    for (i, &p) in params.iter().enumerate() {
        if 4 + i < req.len() {
            req[4 + i] = p;
        }
    }
    // Drop reports left over from earlier requests or notifications.
    handle.flush_queue();
    if report_id == 0x11
        && let Some(sh) = short_handle
    {
        sh.flush_queue();
    }
    if !handle.write_overlapped(&req, 150) {
        return Err(None);
    }

    let mut resp = vec![0u8; report_len.max(20)];
    let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
    for _ in 0..24 {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let Some(n) = handle.read_overlapped(&mut resp, remaining.as_millis().max(1) as u32) else {
            break;
        };
        match classify_reply(&resp, n, report_id, dev_idx, feat_idx, func_sw) {
            ReplyMatch::Reply => {
                // Windows pads short reports on collections with a larger input size.
                resp.truncate(if resp[0] == 0x10 { 7 } else { n });
                return Ok(resp);
            }
            ReplyMatch::Error(code) => return Err(Some(code)),
            ReplyMatch::Other => continue,
        }
    }

    // On Windows, 7-byte HID++ 1.0 errors (0x10, e.g. ERR_RESOURCE_ERROR 0x09)
    // triggered by a 20-byte (0x11) request are routed to the sibling short
    // collection (U=0x0001) instead of the long collection (U=0x0002).
    if report_id == 0x11
        && let Some(sh) = short_handle
    {
        let mut short_resp = [0u8; 7];
        let drain_deadline = Instant::now() + Duration::from_millis(HIDPP_SHORT_DRAIN_MS);
        for _ in 0..16 {
            let Some(remaining) = drain_deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let Some(n) = sh.read_overlapped(&mut short_resp, remaining.as_millis().max(1) as u32)
            else {
                break;
            };
            match classify_reply(&short_resp, n, report_id, dev_idx, feat_idx, func_sw) {
                ReplyMatch::Reply => return Ok(short_resp[..7].to_vec()),
                ReplyMatch::Error(code) => return Err(Some(code)),
                ReplyMatch::Other => continue,
            }
        }
    }
    Err(None)
}

fn classify_hidpp10_register_reply(resp: &[u8], n: usize, reg: u8, param0: u8) -> ReplyMatch {
    if n < 7 || n > resp.len() || resp[1] != 0xFF {
        return ReplyMatch::Other;
    }
    if resp[2] == 0x8F && (resp[0] == 0x10 || resp[0] == 0x11) {
        return if resp[3] == HIDPP10_GET_LONG_REGISTER && resp[4] == reg {
            ReplyMatch::Error(resp.get(5).copied().unwrap_or(0))
        } else {
            ReplyMatch::Other
        };
    }
    if n >= 16
        && resp[0] == 0x11
        && resp[2] == HIDPP10_GET_LONG_REGISTER
        && resp[3] == reg
        && resp[4] == param0
    {
        ReplyMatch::Reply
    } else {
        ReplyMatch::Other
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RegisterRead {
    Reply(Vec<u8>),
    Error(u8),
    Timeout,
}

#[allow(clippy::too_many_arguments)]
fn hidpp10_read_long_register_status(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    reg: u8,
    param0: u8,
    param1: u8,
    prefer_short_only: bool,
) -> RegisterRead {
    if report_id != 0x11 || report_len < 20 {
        return RegisterRead::Timeout;
    }
    // Prefer sending the 7-byte (0x10) request on the sibling short collection when
    // available (HID++ 1.0 GET_LONG_REGISTER 0x83 is defined as a short request with
    // a 20-byte reply), falling back to a padded 0x11 request on the long handle.
    let candidates: Vec<(&HidHandle, u8, usize)> = if let Some(sh) = short_handle {
        if prefer_short_only {
            vec![(sh, 0x10, 7)]
        } else {
            vec![(sh, 0x10, 7), (handle, 0x11, report_len)]
        }
    } else {
        vec![(handle, 0x11, report_len)]
    };
    let mut resp = vec![0u8; report_len.max(20)];
    for (tx_handle, req_id, req_len) in candidates {
        let mut req = vec![0u8; req_len];
        req[0] = req_id;
        req[1] = 0xFF;
        req[2] = HIDPP10_GET_LONG_REGISTER;
        req[3] = reg;
        req[4] = param0;
        req[5] = param1;
        handle.flush_queue();
        if let Some(sh) = short_handle {
            sh.flush_queue();
        }
        if !tx_handle.write_overlapped(&req, 80) {
            continue;
        }
        let deadline = Instant::now() + Duration::from_millis(100);
        for _ in 0..16 {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let Some(n) = handle.read_overlapped(&mut resp, remaining.as_millis().max(1) as u32)
            else {
                break;
            };
            match classify_hidpp10_register_reply(&resp, n, reg, param0) {
                ReplyMatch::Reply => {
                    resp.truncate(n);
                    return RegisterRead::Reply(resp);
                }
                ReplyMatch::Error(code) => return RegisterRead::Error(code),
                ReplyMatch::Other => continue,
            }
        }
        if let Some(sh) = short_handle {
            let mut short_resp = [0u8; 7];
            let drain_deadline = Instant::now() + Duration::from_millis(HIDPP_SHORT_DRAIN_MS);
            for _ in 0..16 {
                let Some(remaining) = drain_deadline.checked_duration_since(Instant::now()) else {
                    break;
                };
                let Some(n) =
                    sh.read_overlapped(&mut short_resp, remaining.as_millis().max(1) as u32)
                else {
                    break;
                };
                match classify_hidpp10_register_reply(&short_resp, n, reg, param0) {
                    ReplyMatch::Error(code) => return RegisterRead::Error(code),
                    ReplyMatch::Reply | ReplyMatch::Other => continue,
                }
            }
        }
    }
    RegisterRead::Timeout
}

fn hidpp10_read_long_register(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    reg: u8,
    param0: u8,
    param1: u8,
) -> Option<Vec<u8>> {
    match hidpp10_read_long_register_status(
        handle,
        short_handle,
        report_id,
        report_len,
        reg,
        param0,
        param1,
        false,
    ) {
        RegisterRead::Reply(v) => Some(v),
        RegisterRead::Error(_) | RegisterRead::Timeout => None,
    }
}

fn decode_hidpp10_device_type(code: u8) -> Option<DeviceKind> {
    match code {
        0x01 | 0x03 => Some(DeviceKind::Keyboard),
        0x02 | 0x04 | 0x08..=0x0A => Some(DeviceKind::Mouse),
        0x0B | 0x0C => Some(DeviceKind::Gamepad),
        0x0E => Some(DeviceKind::Headset),
        _ => None,
    }
}

fn parse_unifying_pairing_info(resp: &[u8]) -> Option<DeviceKind> {
    if resp.len() < 12 {
        return None;
    }
    if u16::from_be_bytes([resp[7], resp[8]]) == 0 {
        return None;
    }
    Some(decode_hidpp10_device_type(resp[11]).unwrap_or(DeviceKind::Mouse))
}

fn parse_unifying_device_name(resp: &[u8]) -> Option<String> {
    if resp.len() < 7 {
        return None;
    }
    let len = (resp[5] as usize).min(resp.len().saturating_sub(6)).min(14);
    let mut slice = &resp[6..6 + len];
    if let Some(nul) = slice.iter().position(|&b| b == 0) {
        slice = &slice[..nul];
    }
    let s = String::from_utf8_lossy(slice).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn parse_bolt_pairing_info(resp: &[u8]) -> Option<DeviceKind> {
    if resp.len() < 8 {
        return None;
    }
    if u16::from_le_bytes([resp[6], resp[7]]) == 0 {
        return None;
    }
    Some(decode_hidpp10_device_type(resp[5] & 0x0F).unwrap_or(DeviceKind::Mouse))
}

fn parse_bolt_name_chunk(resp: &[u8]) -> Option<(usize, &[u8])> {
    if resp.len() < 8 {
        return None;
    }
    let total_len = resp[6] as usize;
    let max_chunk = resp.len().saturating_sub(7).min(13);
    let slice = &resp[7..7 + max_chunk];
    let slice = match slice.iter().position(|&b| b == 0) {
        Some(nul) => &slice[..nul],
        None => slice,
    };
    Some((total_len, slice))
}

#[cfg(test)]
fn parse_bolt_device_name(resp: &[u8]) -> Option<String> {
    let (total_len, chunk) = parse_bolt_name_chunk(resp)?;
    let take = total_len.min(chunk.len());
    let s = String::from_utf8_lossy(&chunk[..take]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BoltSlotState {
    Paired {
        name: Option<String>,
        kind: DeviceKind,
    },
    Empty,
    Unknown,
}

/// Classifies a Bolt `0xB5` (`0x50 + slot`) register read.
/// Returns `Some(Some(kind))` when paired, `Some(None)` when confirmed empty
/// (zero WPID or `ERR_INVALID_PARAM_VALUE`), or `None` when uncertain.
fn classify_bolt_slot_register(res: &RegisterRead) -> Option<Option<DeviceKind>> {
    match res {
        RegisterRead::Reply(info) => Some(parse_bolt_pairing_info(info)),
        RegisterRead::Error(HIDPP_ERR_INVALID_PARAM_VALUE) => Some(None),
        RegisterRead::Error(_) | RegisterRead::Timeout => None,
    }
}

fn read_bolt_slot_name(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
    prefer_short_only: bool,
) -> Option<String> {
    let mut name_bytes = Vec::new();
    let mut offset = 1u8;
    for _ in 0..4 {
        let RegisterRead::Reply(resp) = hidpp10_read_long_register_status(
            handle,
            short_handle,
            report_id,
            report_len,
            HIDPP10_REG_PAIRING_INFO,
            0x60 + dev_idx,
            offset,
            prefer_short_only,
        ) else {
            break;
        };
        let Some((total_len, chunk)) = parse_bolt_name_chunk(&resp) else {
            break;
        };
        if chunk.is_empty() {
            break;
        }
        let remaining = total_len.saturating_sub(name_bytes.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        name_bytes.extend_from_slice(&chunk[..take]);
        if name_bytes.len() >= total_len || name_bytes.len() >= 52 {
            break;
        }
        offset = (name_bytes.len() + 1) as u8;
    }
    let name = String::from_utf8_lossy(&name_bytes).trim().to_string();
    (!name.is_empty()).then_some(name)
}

fn discover_bolt_slots(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
) -> [BoltSlotState; 6] {
    let mut slots = std::array::from_fn(|_| BoltSlotState::Unknown);
    let mut short_worked = false;
    for slot in 1u8..=6 {
        let res = hidpp10_read_long_register_status(
            handle,
            short_handle,
            report_id,
            report_len,
            HIDPP10_REG_PAIRING_INFO,
            0x50 + slot,
            0,
            short_worked,
        );
        slots[usize::from(slot - 1)] = match classify_bolt_slot_register(&res) {
            Some(Some(kind)) => {
                if short_handle.is_some() {
                    short_worked = true;
                }
                let name = read_bolt_slot_name(
                    handle,
                    short_handle,
                    report_id,
                    report_len,
                    slot,
                    short_worked,
                );
                BoltSlotState::Paired { name, kind }
            }
            Some(None) => {
                if short_handle.is_some() {
                    short_worked = true;
                }
                BoltSlotState::Empty
            }
            None => BoltSlotState::Unknown,
        };
    }
    slots
}

fn read_receiver_paired_slot(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    pid: u16,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
) -> Option<(Option<String>, DeviceKind)> {
    if !(1..=6).contains(&dev_idx) {
        return None;
    }
    if pid == LOGI_BOLT_PID {
        let info = hidpp10_read_long_register(
            handle,
            short_handle,
            report_id,
            report_len,
            HIDPP10_REG_PAIRING_INFO,
            0x50 + dev_idx,
            0,
        )?;
        let kind = parse_bolt_pairing_info(&info)?;
        let name = read_bolt_slot_name(handle, short_handle, report_id, report_len, dev_idx, false);
        Some((name, kind))
    } else {
        let info = hidpp10_read_long_register(
            handle,
            short_handle,
            report_id,
            report_len,
            HIDPP10_REG_PAIRING_INFO,
            0x20 + (dev_idx - 1),
            0,
        )?;
        let kind = parse_unifying_pairing_info(&info)?;
        let name = hidpp10_read_long_register(
            handle,
            short_handle,
            report_id,
            report_len,
            HIDPP10_REG_PAIRING_INFO,
            0x40 + (dev_idx - 1),
            0,
        )
        .and_then(|r| parse_unifying_device_name(&r));
        Some((name, kind))
    }
}

fn find_feature_result(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
    feature_id: u16,
    timeout_ms: u32,
) -> Result<Option<u8>, Option<u8>> {
    let resp = hidpp_exchange(
        handle,
        short_handle,
        report_id,
        report_len,
        dev_idx,
        0x00, // IRoot
        0x0A, // getFeature (func 0, sw 0xA)
        &[(feature_id >> 8) as u8, (feature_id & 0xFF) as u8],
        timeout_ms,
    )?;
    let idx = resp[4];
    Ok((idx != 0).then_some(idx))
}

fn find_feature(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
    feature_id: u16,
) -> Option<u8> {
    find_feature_result(
        handle,
        short_handle,
        report_id,
        report_len,
        dev_idx,
        feature_id,
        HIDPP_DEFAULT_TIMEOUT_MS,
    )
    .ok()
    .flatten()
}

fn decode_hidpp_battery(percent: u8, state: u8) -> Option<(u8, ChargeStatus)> {
    let status = match state {
        0 if percent != 0 => ChargeStatus::Discharging,
        1 | 2 | 4 => ChargeStatus::Charging,
        3 => ChargeStatus::Full,
        _ => return None,
    };
    (percent <= 100).then_some((percent, status))
}

/// Decodes HID++ 2.0 Unified Battery (`0x1004`) replies, falling back to the
/// coarse `battery_level` bitmask when the exact percentage byte is 0.
fn decode_unified_battery(percent: u8, level_mask: u8, state: u8) -> Option<(u8, ChargeStatus)> {
    if let Some(reading) = decode_hidpp_battery(percent, state) {
        return Some(reading);
    }
    if percent == 0 && state == 0 && level_mask != 0 {
        let coarse = if (level_mask & 0x08) != 0 {
            90
        } else if (level_mask & 0x04) != 0 {
            50
        } else if (level_mask & 0x02) != 0 {
            20
        } else if (level_mask & 0x01) != 0 {
            5
        } else {
            return None;
        };
        return Some((coarse, ChargeStatus::Discharging));
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HidppBatteryProbe {
    Live(u8, ChargeStatus),
    /// Charging, and the device reports only this voltage in millivolts.
    ChargingVoltage(u16),
    Sleeping,
    Absent,
}

fn should_retry_unified_after_probe(
    unified_timed_out: bool,
    known_paired: bool,
    device_responded: bool,
) -> bool {
    unified_timed_out && !known_paired && device_responded
}

fn probe_unified_battery(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
    timeout_ms: u32,
    retry_find_timeout: Option<u32>,
) -> Result<Option<(u8, ChargeStatus)>, Option<u8>> {
    let find_res = match find_feature_result(
        handle,
        short_handle,
        report_id,
        report_len,
        dev_idx,
        0x1004,
        timeout_ms,
    ) {
        Err(None) if let Some(retry_ms) = retry_find_timeout => find_feature_result(
            handle,
            short_handle,
            report_id,
            report_len,
            dev_idx,
            0x1004,
            retry_ms,
        ),
        other => other,
    };
    match find_res {
        Ok(Some(fidx)) => {
            let reply = match hidpp_exchange(
                handle,
                short_handle,
                report_id,
                report_len,
                dev_idx,
                fidx,
                0x1A,
                &[],
                timeout_ms,
            ) {
                Err(None) => hidpp_exchange(
                    handle,
                    short_handle,
                    report_id,
                    report_len,
                    dev_idx,
                    fidx,
                    0x1A,
                    &[],
                    HIDPP_RETRY_TIMEOUT_MS,
                ),
                other => other,
            };
            match reply {
                Ok(r) => Ok(decode_unified_battery(r[4], r[5], r[6])),
                Err(e) => Err(e),
            }
        }
        Ok(None) => Ok(None),
        Err(e) => Err(e),
    }
}

fn probe_hidpp_battery(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
    known_paired: bool,
) -> HidppBatteryProbe {
    let mut saw_resource_error = false;
    let mut note_err = |err: Option<u8>| {
        if err == Some(HIDPP_ERR_RESOURCE_ERROR) {
            saw_resource_error = true;
        }
    };
    let timeout_ms = if known_paired {
        HIDPP_PAIRED_TIMEOUT_MS
    } else {
        HIDPP_DEFAULT_TIMEOUT_MS
    };
    let retry_find = known_paired.then_some(HIDPP_RETRY_TIMEOUT_MS);
    let mut unified_timed_out = false;
    let mut device_responded = false;

    // 1. Unified Battery (0x1004) - modern G Pro X Superlight / G915 X / MX / Bolt devices
    match probe_unified_battery(
        handle,
        short_handle,
        report_id,
        report_len,
        dev_idx,
        timeout_ms,
        retry_find,
    ) {
        Ok(Some((pct, status))) => return HidppBatteryProbe::Live(pct, status),
        Ok(None) => {}
        Err(e) => {
            if e == Some(HIDPP_ERR_RESOURCE_ERROR) && (1..=6).contains(&dev_idx) {
                return HidppBatteryProbe::Sleeping;
            }
            if e.is_none() {
                unified_timed_out = true;
            }
            note_err(e);
        }
    }

    // 2. Battery Status (0x1000)
    match find_feature_result(
        handle,
        short_handle,
        report_id,
        report_len,
        dev_idx,
        0x1000,
        timeout_ms,
    ) {
        Ok(Some(fidx)) => {
            device_responded = true;
            let reply = match hidpp_exchange(
                handle,
                short_handle,
                report_id,
                report_len,
                dev_idx,
                fidx,
                0x0A,
                &[],
                timeout_ms,
            ) {
                Err(None) => hidpp_exchange(
                    handle,
                    short_handle,
                    report_id,
                    report_len,
                    dev_idx,
                    fidx,
                    0x0A,
                    &[],
                    HIDPP_RETRY_TIMEOUT_MS,
                ),
                other => other,
            };
            match reply {
                Ok(r) => {
                    if let Some((pct, status)) = decode_hidpp_battery(r[4], r[6]) {
                        return HidppBatteryProbe::Live(pct, status);
                    }
                }
                Err(e) => note_err(e),
            }
        }
        Ok(None) => {
            device_responded = true;
        }
        Err(e) => note_err(e),
    }

    // 3. Battery Voltage (0x1001) - G Pro Wireless / G305 / G502 Lightspeed
    match find_feature_result(
        handle,
        short_handle,
        report_id,
        report_len,
        dev_idx,
        0x1001,
        timeout_ms,
    ) {
        Ok(Some(fidx)) => {
            device_responded = true;
            let reply = match hidpp_exchange(
                handle,
                short_handle,
                report_id,
                report_len,
                dev_idx,
                fidx,
                0x0A,
                &[],
                timeout_ms,
            ) {
                Err(None) => hidpp_exchange(
                    handle,
                    short_handle,
                    report_id,
                    report_len,
                    dev_idx,
                    fidx,
                    0x0A,
                    &[],
                    HIDPP_RETRY_TIMEOUT_MS,
                ),
                other => other,
            };
            match reply {
                Ok(r) => {
                    let mv = u16::from_be_bytes([r[4], r[5]]);
                    if let Some(probe) = decode_battery_voltage(mv, r[6]) {
                        return probe;
                    }
                }
                Err(e) => note_err(e),
            }
        }
        Ok(None) => {
            device_responded = true;
        }
        Err(e) => note_err(e),
    }

    // A previously unknown device may wake on the first packet and answer 0x1000/0x1001
    // after 0x1004 already timed out. Retry 0x1004 once in that case.
    if should_retry_unified_after_probe(unified_timed_out, known_paired, device_responded) {
        match probe_unified_battery(
            handle,
            short_handle,
            report_id,
            report_len,
            dev_idx,
            HIDPP_RETRY_TIMEOUT_MS,
            None,
        ) {
            Ok(Some((pct, status))) => return HidppBatteryProbe::Live(pct, status),
            Err(Some(HIDPP_ERR_RESOURCE_ERROR)) if (1..=6).contains(&dev_idx) => {
                return HidppBatteryProbe::Sleeping;
            }
            _ => {}
        }
    }

    if saw_resource_error && (1..=6).contains(&dev_idx) {
        HidppBatteryProbe::Sleeping
    } else {
        HidppBatteryProbe::Absent
    }
}

/// Decodes a Battery Voltage (`0x1001`) reply. Flag meanings follow the Linux
/// hid-logitech-hidpp driver: bit 7 is external power, and the low three bits
/// are 0 = charging, 1 = full, 2 = not charging.
fn decode_battery_voltage(mv: u16, flags: u8) -> Option<HidppBatteryProbe> {
    if !(3000..=4500).contains(&mv) {
        return None;
    }
    Some(match (flags & 0x80 != 0, flags & 0x07) {
        (false, _) => HidppBatteryProbe::Live(voltage_to_percent(mv), ChargeStatus::Discharging),
        (true, 1) => HidppBatteryProbe::Live(100, ChargeStatus::Full),
        (true, 2) => HidppBatteryProbe::Live(voltage_to_percent(mv), ChargeStatus::Unknown),
        (true, _) => HidppBatteryProbe::ChargingVoltage(mv),
    })
}

/// Estimates the level while charging, when the voltage is far above its resting
/// value: 4.07 V is 90% at rest but about 37% on the cable. From 4.2 V on the
/// voltage stays flat, so the rest is estimated from the time spent there.
/// A worn battery reads high in the first minutes, as it does in G HUB.
fn charging_percent(mv: u16, at_plateau: Duration) -> u8 {
    const BY_VOLTAGE: &[(u16, u8)] = &[
        (CHARGE_PLATEAU_MV, 67),
        (4172, 62),
        (4125, 52),
        (4085, 42),
        (4048, 32),
        (4007, 22),
        (3942, 12),
        (3859, 7),
        (3271, 2),
    ];
    // Minutes. The level starts moving once the voltage has been stable a while.
    const BY_TIME: &[(u16, u8)] = &[
        (49, 99),
        (35, 95),
        (25, 90),
        (20, 85),
        (15, 80),
        (10, 75),
        (5, 67),
    ];
    if mv < CHARGE_PLATEAU_MV {
        interpolate(BY_VOLTAGE, mv)
    } else {
        let minutes = (at_plateau.as_secs() / 60).min(49) as u16;
        interpolate(BY_TIME, minutes).max(67)
    }
}

/// Reads the factory unit ID, which is the same over USB and through a receiver:
/// DeviceInformation (`0x0003`) for a direct device, or the extended pairing
/// register for a receiver slot, which also works while the device is away.
fn read_unit_id(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
) -> Option<[u8; 4]> {
    let reply = if dev_idx == 0xFF {
        let fidx = find_feature(handle, short_handle, report_id, report_len, dev_idx, 0x0003)?;
        hidpp_exchange(
            handle,
            short_handle,
            report_id,
            report_len,
            dev_idx,
            fidx,
            0x0A,
            &[],
            HIDPP_DEFAULT_TIMEOUT_MS,
        )
        .ok()?
    } else {
        hidpp10_read_long_register(
            handle,
            short_handle,
            report_id,
            report_len,
            HIDPP10_REG_PAIRING_INFO,
            0x30 + (dev_idx - 1),
            0,
        )?
    };
    let id: [u8; 4] = reply.get(5..9)?.try_into().ok()?;
    (id != [0; 4]).then_some(id)
}

const CHARGE_PLATEAU_MV: u16 = 4197;

fn voltage_to_percent(mv: u16) -> u8 {
    const TABLE: &[(u16, u8)] = &[
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3811, 50),
        (3778, 40),
        (3751, 30),
        (3717, 20),
        (3671, 10),
        (3500, 0),
    ];
    interpolate(TABLE, mv)
}

/// `table` is sorted from high to low; values outside it are clamped.
fn interpolate(table: &[(u16, u8)], x: u16) -> u8 {
    if x >= table[0].0 {
        return table[0].1;
    }
    for w in table.windows(2) {
        let (x_hi, p_hi) = w[0];
        let (x_lo, p_lo) = w[1];
        if x >= x_lo {
            let num = (x - x_lo) as u32 * (p_hi - p_lo) as u32;
            return p_lo + (num / (x_hi - x_lo) as u32) as u8;
        }
    }
    table[table.len() - 1].1
}

fn guess_logi_kind(name: &str) -> DeviceKind {
    let l = name.to_ascii_lowercase();
    if l.contains("superlight") || l.contains("mouse") {
        DeviceKind::Mouse
    } else if l.contains("headset")
        || l.contains("g733")
        || l.contains("g435")
        || l.contains("g533")
        || l.contains("g535")
        || l.contains("g933")
        || l.contains("g935")
        || l.contains("pro x")
        || l.contains("astro")
        || l.contains("zone")
    {
        DeviceKind::Headset
    } else if l.contains("keyboard")
        || l.contains("mx keys")
        || l.contains("mx mechanical")
        || l.contains("g915")
        || l.contains("g515")
        || l.contains("g715")
        || l.contains("g613")
        || l.contains("pro x tkl")
        || l.contains("pro x 60")
        || l.contains("k380")
        || l.contains("k780")
        || l.contains("k860")
        || l.contains("pop keys")
        || l.contains("wave keys")
    {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Mouse
    }
}

/// HID++ feature index and function/software byte for the direct-voltage headset query.
/// G533 (`0x0A66`) and G535 (`0x0AC4`) answer on different feature indices; the
/// G633 family (G933/G935/G733/G Pro X Wireless) uses feature `0x08`, function 0.
fn legacy_headset_query(pid: u16) -> Option<(u8, u8)> {
    match pid {
        0x0A66 => Some((0x07, 0x1D)), // G533
        0x0AC4 => Some((0x05, 0x0D)), // G535
        // G733 `0x0AB5`, variant 2 `0x0AFE`, variant 3 `0x0B1F`
        0x0A5B | 0x0A89 | 0x0A87 | 0x0AB5 | 0x0AFE | 0x0AAA | 0x0AF7 | 0x0B1A | 0x0B1F => {
            Some((0x08, 0x0A))
        }
        _ => None,
    }
}

/// Decodes a 20-byte legacy headset voltage reply: big-endian millivolts at bytes 4..6
/// and the charge state byte at index 6 (`0x03` charging, `0x07` full).
fn decode_legacy_headset_battery(resp: &[u8]) -> Option<(u8, ChargeStatus)> {
    if resp.len() < 7 {
        return None;
    }
    let mv = u16::from_be_bytes([resp[4], resp[5]]);
    if !(3000..=4500).contains(&mv) {
        return None;
    }
    let status = match resp[6] {
        3 => ChargeStatus::Charging,
        7 => ChargeStatus::Full,
        _ => ChargeStatus::Discharging,
    };
    Some((voltage_to_percent(mv), status))
}

/// Direct HID++ 20-byte headset voltage fallback for G533 (`0x0A66`), G535 (`0x0AC4`),
/// G933/G935/G733/G Pro X Wireless when standard `IRoot` feature lookup does not reply.
fn read_legacy_headset_battery(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    pid: u16,
) -> Option<(u8, ChargeStatus)> {
    let (feat_idx, func_sw) = legacy_headset_query(pid)?;
    let r = hidpp_exchange(
        handle,
        short_handle,
        0x11,
        20,
        0xFF,
        feat_idx,
        func_sw,
        &[],
        HIDPP_DEFAULT_TIMEOUT_MS,
    )
    .ok()?;
    decode_legacy_headset_battery(&r)
}

fn read_hidpp_device_name_and_kind(
    handle: &HidHandle,
    short_handle: Option<&HidHandle>,
    report_id: u8,
    report_len: usize,
    dev_idx: u8,
) -> (Option<String>, Option<DeviceKind>) {
    if report_len < 20 {
        return (None, None);
    }
    let Some(fidx) = find_feature(handle, short_handle, report_id, report_len, dev_idx, 0x0005)
    else {
        return (None, None);
    };

    let kind = hidpp_exchange(
        handle,
        short_handle,
        report_id,
        report_len,
        dev_idx,
        fidx,
        0x2A,
        &[],
        HIDPP_DEFAULT_TIMEOUT_MS,
    )
    .ok()
    .and_then(|r| match r[4] {
        0 | 2 => Some(DeviceKind::Keyboard),
        3..=5 => Some(DeviceKind::Mouse),
        6 => Some(DeviceKind::Headset),
        7 => Some(DeviceKind::Gamepad),
        _ => None,
    });

    let name = hidpp_exchange(
        handle,
        short_handle,
        report_id,
        report_len,
        dev_idx,
        fidx,
        0x0A,
        &[],
        HIDPP_DEFAULT_TIMEOUT_MS,
    )
    .ok()
    .and_then(|r| {
        let total_len = (r[4] as usize).min(48);
        if total_len == 0 {
            return None;
        }
        let mut bytes = Vec::with_capacity(total_len);
        while bytes.len() < total_len {
            let off = bytes.len() as u8;
            let Ok(chunk) = hidpp_exchange(
                handle,
                short_handle,
                report_id,
                report_len,
                dev_idx,
                fidx,
                0x1A,
                &[off],
                HIDPP_DEFAULT_TIMEOUT_MS,
            ) else {
                break;
            };
            let take = (total_len - bytes.len()).min(chunk.len().saturating_sub(4));
            if take == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[4..4 + take]);
        }
        if let Some(nul) = bytes.iter().position(|&b| b == 0) {
            bytes.truncate(nul);
        }
        let s = String::from_utf8_lossy(&bytes).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    });

    (name, kind)
}

fn select_logitech_collections(
    hid_devices: &[HidDeviceEntry],
) -> Vec<(&HidDeviceEntry, u8, usize)> {
    let mut candidates: Vec<(&HidDeviceEntry, u8, usize)> = hid_devices
        .iter()
        .filter_map(|dev| {
            if dev.vid != LOGITECH_VID {
                return None;
            }
            let allowed_up = dev.usage_page == 0xFF00
                || dev.usage_page == 0xFF43
                || (dev.pid == 0x0AC4 && dev.usage_page == 0x000C);
            if !allowed_up {
                return None;
            }
            if dev.output_len == 20 && dev.input_len == 20 {
                Some((dev, 0x11u8, 20usize))
            } else if dev.output_len == 7 && dev.input_len == 7 {
                Some((dev, 0x10u8, 7usize))
            } else {
                None
            }
        })
        .collect();
    // Always try 20-byte long HID++ reports (0x11) before 7-byte short reports (0x10)
    candidates.sort_by_key(|a| std::cmp::Reverse(a.2));
    candidates
}

/// A Logitech peripheral connected directly over Bluetooth (BLE HID, service
/// 0x1812) is a single device, not a receiver with pairing slots. Solaar
/// recognises the same Bluetooth product-ID ranges (0xB012..=0xB0FF,
/// 0xB317..=0xB3FF). Such devices answer HID++ requests sent to slot
/// indices 1..=6 as well, which would otherwise list one keyboard six times.
fn is_direct_bluetooth_device(dev: &HidDeviceEntry) -> bool {
    crate::diagnostics::interface_name(&dev.path_str).ends_with("bt")
        || matches!(dev.pid, 0xB012..=0xB0FF | 0xB317..=0xB3FF)
}

/// A Logitech mouse or keyboard on its own cable. Receivers use 0xC5xx. Wired
/// devices answer on every slot index, so probing slots 1..=6 while index 0xFF
/// is not ready yet, just after plugging in, would list one mouse six times.
fn is_direct_usb_device(pid: u16) -> bool {
    matches!(pid, 0xC000..=0xC4FF)
}

pub(super) fn bluetooth_slot_migrations(hid_devices: &[HidDeviceEntry]) -> Vec<(String, String)> {
    let physical_ids: HashSet<_> = select_logitech_collections(hid_devices)
        .into_iter()
        .map(|(dev, _, _)| dev)
        .filter(|dev| is_direct_bluetooth_device(dev))
        .map(|dev| crate::hid_util::physical_id_hash(dev.physical_key()))
        .collect();
    physical_ids
        .into_iter()
        .flat_map(|id| {
            ["1", "2", "3", "4", "5", "6", "255", "hs"]
                .into_iter()
                .map(move |slot| (format!("hid:{id:016x}:{slot}"), format!("hid:{id:016x}")))
        })
        .collect()
}

fn resolve_slot_name(base_name: &str, feat_name: Option<String>, dev_idx: u8) -> String {
    if let Some(n) = feat_name {
        return n;
    }
    if dev_idx != 0xFF {
        format!("{} #{}", base_name, dev_idx)
    } else {
        base_name.to_string()
    }
}

fn resolve_live_slot_identity(
    base_name: &str,
    name_idx: u8,
    feat_name: Option<String>,
    feat_kind: Option<DeviceKind>,
    paired: Option<(Option<&str>, DeviceKind)>,
    cached: Option<&CachedLogiSlot>,
) -> (String, DeviceKind) {
    let generic_name = resolve_slot_name(base_name, None, name_idx);
    let cached_name = cached
        .filter(|c| c.name != generic_name)
        .map(|c| c.name.as_str());
    let has_feat_name = feat_name.is_some();
    let paired_name = paired.and_then(|(n, _)| n);
    let slot_name = feat_name
        .or_else(|| paired_name.map(ToOwned::to_owned))
        .or_else(|| cached_name.map(ToOwned::to_owned))
        .unwrap_or(generic_name);
    let kind = feat_kind
        .or_else(|| paired.map(|(_, k)| k))
        .or_else(|| cached.filter(|_| !has_feat_name).map(|c| c.kind))
        .unwrap_or_else(|| guess_logi_kind(&slot_name));
    (slot_name, kind)
}

#[derive(Clone)]
struct CachedLogiSlot {
    id: String,
    name: String,
    kind: DeviceKind,
    connection: ConnectionType,
    container_id: Option<String>,
}

/// Remembers Logitech devices seen on still-connected receivers / BLE links so
/// power-saving keyboards (e.g. G915 X) remain visible as `Sleeping` instead of
/// disappearing when they stop answering HID++ requests.
#[derive(Default)]
pub struct LogitechCache {
    known: HashMap<(String, u8), CachedLogiSlot>,
    units: HashMap<(String, u8), LogiUnit>,
    /// Voltage-only devices on charge, by device ID.
    voltage_charging: HashMap<String, VoltageCharge>,
    /// Last level read at rest, by device ID.
    resting: HashMap<String, u8>,
}

/// Which physical unit a slot belongs to, and how that slot is reported.
struct LogiUnit {
    unit_id: [u8; 4],
    device_id: String,
    container_id: Option<String>,
}

struct VoltageCharge {
    last_seen: Instant,
    plateau_since: Option<Instant>,
    /// The voltage takes some seconds to rise, so the first estimate is too low.
    /// Charging never lowers the level.
    floor: u8,
}

/// A G502 unplugged mid-charge read 100%, 74% after 34 s and 65% after 2 min.
/// shortcut: fixed delay, measure the slope if some model settles slower.
const VOLTAGE_SETTLE: Duration = Duration::from_secs(180);

impl LogitechCache {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// A mouse on its cable is a second USB device next to its receiver slot.
    /// Report it once, under the slot's identity, so its history continues.
    fn merge_wired_with_receiver_slots(
        &self,
        out: &mut Vec<DeviceBattery>,
        charging_mv: &mut HashMap<String, u16>,
    ) {
        for wired in self.units.iter().filter(|((_, slot), _)| *slot == 0xFF) {
            let wired = wired.1;
            let Some((_, slot)) = self
                .units
                .iter()
                .find(|((_, slot), unit)| *slot != 0xFF && unit.unit_id == wired.unit_id)
            else {
                continue;
            };
            if !out
                .iter()
                .any(|d| d.id == wired.device_id && !d.is_inactive())
            {
                out.retain(|d| d.id != wired.device_id);
                continue;
            }
            out.retain(|d| d.id != slot.device_id);
            if let Some(mv) = charging_mv.remove(&wired.device_id) {
                charging_mv.insert(slot.device_id.clone(), mv);
            }
            for dev in out.iter_mut().filter(|d| d.id == wired.device_id) {
                dev.id.clone_from(&slot.device_id);
                dev.container_id.clone_from(&slot.container_id);
                dev.connection = ConnectionType::Usb;
            }
        }
    }

    /// Fills in the estimate while charging, then withholds the percentage after
    /// unplugging until the raised voltage settles.
    fn apply_charging_voltage(
        &mut self,
        out: &mut [DeviceBattery],
        charging_mv: &HashMap<String, u16>,
        now: Instant,
    ) {
        for dev in out {
            if let Some(&mv) = charging_mv.get(&dev.id) {
                // After a long gap this is a new charge, so the old estimate is void.
                if self
                    .voltage_charging
                    .get(&dev.id)
                    .is_some_and(|c| now.duration_since(c.last_seen) >= VOLTAGE_SETTLE * 2)
                {
                    self.voltage_charging.remove(&dev.id);
                }
                let charge = self
                    .voltage_charging
                    .entry(dev.id.clone())
                    .or_insert(VoltageCharge {
                        last_seen: now,
                        plateau_since: None,
                        floor: self.resting.get(&dev.id).copied().unwrap_or(0),
                    });
                charge.last_seen = now;
                let at_plateau = if mv >= CHARGE_PLATEAU_MV {
                    now.duration_since(*charge.plateau_since.get_or_insert(now))
                } else {
                    Duration::ZERO
                };
                charge.floor = charging_percent(mv, at_plateau).max(charge.floor);
                dev.percent = Some(charge.floor);
                continue;
            }
            if dev.status == ChargeStatus::Full {
                self.voltage_charging.remove(&dev.id);
            } else if matches!(
                dev.status,
                ChargeStatus::Discharging | ChargeStatus::Unknown
            ) && let Some(charge) = self.voltage_charging.get(&dev.id)
            {
                if now.duration_since(charge.last_seen) < VOLTAGE_SETTLE {
                    dev.percent = None;
                } else {
                    self.voltage_charging.remove(&dev.id);
                }
            }
            if let Some(pct) = dev.percent {
                self.resting.insert(dev.id.clone(), pct);
            }
        }
    }

    pub fn retain_connected(&mut self, hid_devices: &[HidDeviceEntry]) {
        let active: HashSet<&str> = select_logitech_collections(hid_devices)
            .into_iter()
            .map(|(dev, _, _)| dev.physical_key())
            .collect();
        self.known
            .retain(|(phys_key, _), _| active.contains(phys_key.as_str()));
        self.units
            .retain(|(phys_key, _), _| active.contains(phys_key.as_str()));
    }

    fn sleeping_fallback(
        &self,
        phys_key: &str,
        blocked: &HashSet<&str>,
        emitted: &HashSet<(String, u8)>,
    ) -> Vec<DeviceBattery> {
        let key_hash = crate::hid_util::physical_id_hash(phys_key);
        let now = Instant::now();
        self.known
            .iter()
            .filter(|((pk, slot), _)| {
                pk == phys_key
                    && !emitted.contains(&(pk.clone(), *slot))
                    && !blocked.contains(format!("hid:{key_hash:016x}:{slot}").as_str())
                    && !blocked.contains(format!("hid:{key_hash:016x}").as_str())
            })
            .map(|(_, cached)| DeviceBattery {
                id: cached.id.clone(),
                kind: cached.kind,
                name: cached.name.clone(),
                connection: cached.connection,
                percent: None,
                status: ChargeStatus::Sleeping,
                container_id: cached.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: now,
            })
            .collect()
    }
}

#[cfg(test)]
pub fn poll_logitech(
    hid_devices: &[HidDeviceEntry],
    blocked: &HashSet<&str>,
) -> Vec<DeviceBattery> {
    let mut cache = LogitechCache::default();
    poll_logitech_cached(hid_devices, blocked, &mut cache)
}

pub fn poll_logitech_cached(
    hid_devices: &[HidDeviceEntry],
    blocked: &HashSet<&str>,
    cache: &mut LogitechCache,
) -> Vec<DeviceBattery> {
    cache.retain_connected(hid_devices);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut emitted_slots: HashSet<(String, u8)> = HashSet::new();
    let mut probed_phys_keys: Vec<String> = Vec::new();
    let mut charging_mv: HashMap<String, u16> = HashMap::new();

    let collections = select_logitech_collections(hid_devices);
    let wired_present = collections
        .iter()
        .any(|(dev, _, _)| is_direct_usb_device(dev.pid));
    for (dev, report_id, report_len) in &collections {
        let (report_id, report_len) = (*report_id, *report_len);
        let key = (dev.pid, dev.physical_key());
        if seen.contains(&key) {
            continue;
        }

        let phys_key = dev.physical_key().to_owned();
        if !probed_phys_keys.iter().any(|k| k == &phys_key) {
            probed_phys_keys.push(phys_key.clone());
        }

        let Some(handle) = HidHandle::open_rw_overlapped(&dev.path) else {
            continue;
        };
        let short_handle = collections
            .iter()
            .find(|(other, rid, rlen)| {
                *rid == 0x10 && *rlen == 7 && other.physical_key() == phys_key
            })
            .and_then(|(other, _, _)| HidHandle::open_rw_overlapped(&other.path));

        let base_name = if !dev.product.is_empty() {
            dev.product.clone()
        } else {
            format!("Logitech ({:04X})", dev.pid)
        };
        let mut found_any = false;
        let mut saw_receiver_reply = false;
        let bluetooth = is_direct_bluetooth_device(dev);
        let connection = if bluetooth {
            ConnectionType::Bluetooth
        } else if is_direct_usb_device(dev.pid) {
            ConnectionType::Usb
        } else {
            ConnectionType::Wireless24G
        };
        let key_hash = crate::hid_util::physical_id_hash(&phys_key);

        let is_bolt_receiver = dev.pid == LOGI_BOLT_PID && !bluetooth && report_len == 20;
        let bolt_slots = is_bolt_receiver.then(|| {
            let slots = discover_bolt_slots(&handle, short_handle.as_ref(), report_id, report_len);
            if slots.iter().any(|s| !matches!(s, BoltSlotState::Unknown)) {
                saw_receiver_reply = true;
            }
            crate::diagnostics::protocol_result(&dev.path, || {
                let parts: Vec<String> = slots
                    .iter()
                    .enumerate()
                    .map(|(i, s)| match s {
                        BoltSlotState::Paired { .. } => format!("{}:paired", i + 1),
                        BoltSlotState::Empty => format!("{}:empty", i + 1),
                        BoltSlotState::Unknown => format!("{}:unknown", i + 1),
                    })
                    .collect();
                format!("Bolt 0xB5 {}", parts.join(" "))
            });
            slots
        });

        // Bolt receivers expose only pairing slots 1..=6; other receivers and
        // direct devices try 0xFF first, then slots 1..=6.
        let slot_indices: &[u8] = if is_bolt_receiver {
            &[1, 2, 3, 4, 5, 6]
        } else if is_direct_usb_device(dev.pid) {
            &[0xFF]
        } else {
            &[0xFF, 1, 2, 3, 4, 5, 6]
        };
        for &dev_idx in slot_indices {
            let slot_block_id = format!("hid:{key_hash:016x}:{dev_idx}");
            if blocked.contains(slot_block_id.as_str()) {
                continue;
            }
            let bolt_slot = bolt_slots.as_ref().and_then(|s| {
                (1..=6)
                    .contains(&dev_idx)
                    .then(|| &s[usize::from(dev_idx - 1)])
            });
            if matches!(bolt_slot, Some(BoltSlotState::Empty)) {
                cache.known.remove(&(phys_key.clone(), dev_idx));
                continue;
            }
            let paired_info = match bolt_slot {
                Some(BoltSlotState::Paired { name, kind }) => Some((name.as_deref(), *kind)),
                _ => None,
            };
            let id_idx = if bluetooth { 0xFF } else { dev_idx };
            let known_paired =
                paired_info.is_some() || cache.known.contains_key(&(phys_key.clone(), id_idx));

            let probe = probe_hidpp_battery(
                &handle,
                short_handle.as_ref(),
                report_id,
                report_len,
                dev_idx,
                known_paired,
            );
            if is_bolt_receiver {
                let state = match probe {
                    HidppBatteryProbe::Live(..) | HidppBatteryProbe::ChargingVoltage(_) => "live",
                    HidppBatteryProbe::Sleeping => "sleeping",
                    HidppBatteryProbe::Absent => "absent",
                };
                crate::diagnostics::protocol_result(&dev.path, || {
                    format!("Bolt slot {dev_idx}={state}")
                });
            }
            let unit_key = (phys_key.clone(), dev_idx);
            if !bluetooth
                && !is_bolt_receiver
                // A receiver slot may not answer at all while its mouse is on the cable.
                && (probe != HidppBatteryProbe::Absent || (wired_present && dev_idx != 0xFF))
                && !cache.units.contains_key(&unit_key)
                && let Some(unit_id) = read_unit_id(
                    &handle,
                    short_handle.as_ref(),
                    report_id,
                    report_len,
                    dev_idx,
                )
            {
                let unit = LogiUnit {
                    unit_id,
                    device_id: dev.stable_id(format!("logitech:{:04x}:{id_idx}", dev.pid)),
                    container_id: dev.container_id.clone(),
                };
                cache.units.insert(unit_key, unit);
            }
            match probe {
                HidppBatteryProbe::Live(..) | HidppBatteryProbe::ChargingVoltage(_) => {
                    found_any = true;
                    // Receiver slots and direct Bluetooth devices can report their
                    // own name and type (feature 0x0005). A receiver itself (0xFF)
                    // is not queried, as before.
                    let (feat_name, feat_kind) = if dev_idx != 0xFF || bluetooth {
                        read_hidpp_device_name_and_kind(
                            &handle,
                            short_handle.as_ref(),
                            report_id,
                            report_len,
                            dev_idx,
                        )
                    } else {
                        (None, None)
                    };
                    // A direct Bluetooth device is never a numbered receiver slot.
                    let name_idx = if bluetooth { 0xFF } else { dev_idx };
                    let (slot_name, kind) = resolve_live_slot_identity(
                        &base_name,
                        name_idx,
                        feat_name,
                        feat_kind,
                        paired_info,
                        cache.known.get(&(phys_key.clone(), id_idx)),
                    );
                    let stable_id = dev.stable_id(format!("logitech:{:04x}:{id_idx}", dev.pid));
                    cache.known.insert(
                        (phys_key.clone(), id_idx),
                        CachedLogiSlot {
                            id: stable_id.clone(),
                            name: slot_name.clone(),
                            kind,
                            connection,
                            container_id: dev.container_id.clone(),
                        },
                    );
                    emitted_slots.insert((phys_key.clone(), id_idx));
                    let (pct, status) = match probe {
                        HidppBatteryProbe::Live(pct, status) => (Some(pct), status),
                        HidppBatteryProbe::ChargingVoltage(mv) => {
                            charging_mv.insert(stable_id.clone(), mv);
                            (None, ChargeStatus::Charging)
                        }
                        _ => unreachable!(),
                    };
                    out.push(DeviceBattery {
                        id: stable_id,
                        kind,
                        name: slot_name,
                        connection,
                        percent: pct,
                        status,
                        container_id: dev.container_id.clone(),
                        eta_minutes: None,
                        since_charge_mins: None,
                        battery_parts: None,
                        history_points: Vec::new(),
                        last_seen: Instant::now(),
                    });
                    // A direct Bluetooth device is a single peripheral: stop at the
                    // first index that answered instead of probing slots 1..=6.
                    if dev_idx == 0xFF || bluetooth {
                        break;
                    }
                }
                HidppBatteryProbe::Sleeping => {
                    if let Some(cached) = cache.known.get(&(phys_key.clone(), id_idx)) {
                        found_any = true;
                        saw_receiver_reply = true;
                        emitted_slots.insert((phys_key.clone(), id_idx));
                        out.push(DeviceBattery {
                            id: cached.id.clone(),
                            kind: cached.kind,
                            name: cached.name.clone(),
                            connection: cached.connection,
                            percent: None,
                            status: ChargeStatus::Sleeping,
                            container_id: cached.container_id.clone(),
                            eta_minutes: None,
                            since_charge_mins: None,
                            battery_parts: None,
                            history_points: Vec::new(),
                            last_seen: Instant::now(),
                        });
                        if dev_idx == 0xFF || bluetooth {
                            break;
                        }
                    } else if let Some((paired_name, paired_kind)) = paired_info {
                        found_any = true;
                        saw_receiver_reply = true;
                        let stable_id = dev.stable_id(format!("logitech:{:04x}:{id_idx}", dev.pid));
                        let slot_name = resolve_slot_name(
                            &base_name,
                            paired_name.map(ToOwned::to_owned),
                            id_idx,
                        );
                        cache.known.insert(
                            (phys_key.clone(), id_idx),
                            CachedLogiSlot {
                                id: stable_id.clone(),
                                name: slot_name.clone(),
                                kind: paired_kind,
                                connection,
                                container_id: dev.container_id.clone(),
                            },
                        );
                        emitted_slots.insert((phys_key.clone(), id_idx));
                        out.push(DeviceBattery {
                            id: stable_id,
                            kind: paired_kind,
                            name: slot_name,
                            connection,
                            percent: None,
                            status: ChargeStatus::Sleeping,
                            container_id: dev.container_id.clone(),
                            eta_minutes: None,
                            since_charge_mins: None,
                            battery_parts: None,
                            history_points: Vec::new(),
                            last_seen: Instant::now(),
                        });
                    } else if !bluetooth {
                        saw_receiver_reply = true;
                        if let Some((paired_name, paired_kind)) = read_receiver_paired_slot(
                            &handle,
                            short_handle.as_ref(),
                            dev.pid,
                            report_id,
                            report_len,
                            dev_idx,
                        ) {
                            found_any = true;
                            let stable_id =
                                dev.stable_id(format!("logitech:{:04x}:{id_idx}", dev.pid));
                            let slot_name = resolve_slot_name(&base_name, paired_name, id_idx);
                            cache.known.insert(
                                (phys_key.clone(), id_idx),
                                CachedLogiSlot {
                                    id: stable_id.clone(),
                                    name: slot_name.clone(),
                                    kind: paired_kind,
                                    connection,
                                    container_id: dev.container_id.clone(),
                                },
                            );
                            emitted_slots.insert((phys_key.clone(), id_idx));
                            out.push(DeviceBattery {
                                id: stable_id,
                                kind: paired_kind,
                                name: slot_name,
                                connection,
                                percent: None,
                                status: ChargeStatus::Sleeping,
                                container_id: dev.container_id.clone(),
                                eta_minutes: None,
                                since_charge_mins: None,
                                battery_parts: None,
                                history_points: Vec::new(),
                                last_seen: Instant::now(),
                            });
                        }
                    }
                }
                HidppBatteryProbe::Absent => {
                    if let Some((paired_name, paired_kind)) = paired_info {
                        found_any = true;
                        let (slot_name, kind) = resolve_live_slot_identity(
                            &base_name,
                            id_idx,
                            None,
                            None,
                            Some((paired_name, paired_kind)),
                            cache.known.get(&(phys_key.clone(), id_idx)),
                        );
                        let stable_id = dev.stable_id(format!("logitech:{:04x}:{id_idx}", dev.pid));
                        cache.known.insert(
                            (phys_key.clone(), id_idx),
                            CachedLogiSlot {
                                id: stable_id.clone(),
                                name: slot_name.clone(),
                                kind,
                                connection,
                                container_id: dev.container_id.clone(),
                            },
                        );
                        emitted_slots.insert((phys_key.clone(), id_idx));
                        out.push(DeviceBattery {
                            id: stable_id,
                            kind,
                            name: slot_name,
                            connection,
                            percent: None,
                            status: ChargeStatus::Sleeping,
                            container_id: dev.container_id.clone(),
                            eta_minutes: None,
                            since_charge_mins: None,
                            battery_parts: None,
                            history_points: Vec::new(),
                            last_seen: Instant::now(),
                        });
                    }
                }
            }
        }

        if found_any || saw_receiver_reply {
            seen.insert(key);
        } else if report_len == 20
            && let Some((pct, status)) =
                read_legacy_headset_battery(&handle, short_handle.as_ref(), dev.pid)
        {
            seen.insert(key);
            out.push(DeviceBattery {
                id: dev.stable_id(format!("logitech:{:04x}:hs", dev.pid)),
                kind: DeviceKind::Headset,
                name: base_name,
                connection,
                percent: Some(pct),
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
    for phys_key in probed_phys_keys {
        out.extend(cache.sleeping_fallback(&phys_key, blocked, &emitted_slots));
    }
    cache.merge_wired_with_receiver_slots(&mut out, &mut charging_mv);
    cache.apply_charging_voltage(&mut out, &charging_mv, Instant::now());

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charging_voltage_is_not_read_as_a_resting_level() {
        use HidppBatteryProbe::{ChargingVoltage, Live};
        // Captured from a G502 LIGHTSPEED 15 min after plugging in at 25%.
        assert_eq!(
            decode_battery_voltage(4206, 0x80),
            Some(ChargingVoltage(4206))
        );
        assert_eq!(
            decode_battery_voltage(4190, 0x81),
            Some(Live(100, ChargeStatus::Full))
        );
        assert_eq!(
            decode_battery_voltage(3811, 0x82),
            Some(Live(50, ChargeStatus::Unknown))
        );
        assert_eq!(
            decode_battery_voltage(3811, 0x00),
            Some(Live(50, ChargeStatus::Discharging))
        );
        assert_eq!(decode_battery_voltage(0, 0x80), None);
    }

    #[test]
    fn charging_estimate_rises_and_never_reaches_full() {
        let min = |m: u64| Duration::from_secs(m * 60);
        assert_eq!(charging_percent(3000, min(0)), 2);
        assert_eq!(charging_percent(4066, min(0)), 36);
        assert_eq!(charging_percent(4206, min(0)), 67);
        assert_eq!(charging_percent(4206, min(10)), 75);
        assert_eq!(charging_percent(4206, min(600)), 99);
        let mut last = 0;
        for mv in 3200..4300 {
            let pct = charging_percent(mv, min(0));
            assert!(pct >= last);
            last = pct;
        }
    }

    fn cached_device(
        cache: &mut LogitechCache,
        key: &str,
        slot: u8,
        unit_id: [u8; 4],
        percent: Option<u8>,
        status: ChargeStatus,
    ) -> DeviceBattery {
        let dev = DeviceBattery {
            id: format!("logitech:{key}:{slot}"),
            kind: DeviceKind::Mouse,
            name: "G502".into(),
            connection: ConnectionType::Wireless24G,
            percent,
            status,
            container_id: Some(key.into()),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        cache.known.insert(
            (key.into(), slot),
            CachedLogiSlot {
                id: dev.id.clone(),
                name: dev.name.clone(),
                kind: dev.kind,
                connection: dev.connection,
                container_id: dev.container_id.clone(),
            },
        );
        cache.units.insert(
            (key.into(), slot),
            LogiUnit {
                unit_id,
                device_id: dev.id.clone(),
                container_id: dev.container_id.clone(),
            },
        );
        dev
    }

    #[test]
    fn wired_mouse_replaces_only_its_own_receiver_slot() {
        let mut cache = LogitechCache::default();
        let mut out = vec![
            cached_device(&mut cache, "rx", 1, [1; 4], None, ChargeStatus::Sleeping),
            // Same model, different unit: must stay.
            cached_device(&mut cache, "rx2", 1, [2; 4], None, ChargeStatus::Sleeping),
            cached_device(
                &mut cache,
                "usb",
                0xFF,
                [1; 4],
                None,
                ChargeStatus::Charging,
            ),
        ];
        let mut mv = HashMap::from([("logitech:usb:255".to_string(), 4206)]);
        cache.merge_wired_with_receiver_slots(&mut out, &mut mv);
        assert_eq!(mv, HashMap::from([("logitech:rx:1".to_string(), 4206)]));
        let seen: Vec<_> = out
            .iter()
            .map(|d| (d.id.as_str(), d.status, d.connection))
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "logitech:rx2:1",
                    ChargeStatus::Sleeping,
                    ConnectionType::Wireless24G
                ),
                ("logitech:rx:1", ChargeStatus::Charging, ConnectionType::Usb),
            ]
        );
    }

    #[test]
    fn only_cabled_devices_are_direct_usb() {
        assert!(is_direct_usb_device(0xC08D)); // G502 LIGHTSPEED on its cable
        for receiver_or_dongle in [0xC539, 0xC52B, LOGI_BOLT_PID, 0x0AB5] {
            assert!(!is_direct_usb_device(receiver_or_dongle));
        }
    }

    #[test]
    fn percentage_is_withheld_until_the_voltage_settles() {
        let mut cache = LogitechCache::default();
        let start = Instant::now();
        let mut read = |mv: Option<u16>, percent, status, secs| {
            let mut out = [cached_device(
                &mut LogitechCache::default(),
                "rx",
                1,
                [1; 4],
                percent,
                status,
            )];
            let mv = mv.map(|mv| (out[0].id.clone(), mv)).into_iter().collect();
            cache.apply_charging_voltage(&mut out, &mv, start + Duration::from_secs(secs));
            out[0].percent
        };
        use ChargeStatus::{Charging, Discharging, Full};
        assert_eq!(read(None, Some(25), Discharging, 0), Some(25));
        // Right after plugging in the voltage has not risen yet.
        assert_eq!(read(Some(3800), None, Charging, 5), Some(25));
        assert_eq!(read(Some(4206), None, Charging, 10), Some(67));
        assert_eq!(read(Some(4206), None, Charging, 310), Some(67));
        assert_eq!(read(Some(4206), None, Charging, 610), Some(75));
        assert_eq!(read(None, Some(100), Discharging, 620), None);
        // Plugged back in after a few seconds (4.0 V, captured as 21%).
        assert_eq!(read(Some(4003), None, Charging, 625), Some(75));
        assert_eq!(read(None, Some(100), Discharging, 630), None);
        assert_eq!(read(None, Some(65), Discharging, 815), Some(65));
        // A finished charge needs no delay, and a new one starts over.
        assert_eq!(read(Some(4206), None, Charging, 900), Some(67));
        assert_eq!(read(None, Some(100), Full, 910), Some(100));
        assert_eq!(read(None, Some(99), Discharging, 920), Some(99));
        assert_eq!(read(None, Some(20), Discharging, 9_000), Some(20));
        assert_eq!(read(Some(4206), None, Charging, 9_010), Some(67));
        assert_eq!(read(Some(4206), None, Charging, 9_310), Some(67));
        assert_eq!(read(Some(4206), None, Charging, 9_610), Some(75));
        // Not seen for hours, then plugged in again.
        assert_eq!(read(Some(4048), None, Charging, 20_000), Some(32));
    }

    fn reply(bytes: &[u8]) -> Vec<u8> {
        let mut v = bytes.to_vec();
        v.resize(20, 0);
        v
    }

    #[test]
    fn accepts_only_the_reply_to_this_request() {
        // Unified battery getStatus on feature index 8, function 1, sw 5.
        let ok = reply(&[0x11, 0xFF, 0x08, 0x15, 45, 4, 0]);
        assert_eq!(
            classify_reply(&ok, 20, 0x11, 0xFF, 0x08, 0x15),
            ReplyMatch::Reply
        );
        // Bluetooth device answering 0xFF with device index 0x00.
        let bt = reply(&[0x11, 0x00, 0x08, 0x15, 45, 4, 0]);
        assert_eq!(
            classify_reply(&bt, 20, 0x11, 0xFF, 0x08, 0x15),
            ReplyMatch::Reply
        );
    }

    #[test]
    fn rejects_late_replies_and_notifications() {
        // Late reply to an earlier request with software ID 4: same feature and
        // function, different software ID. Previously accepted, and its payload
        // (e.g. 0x0F) was shown as the battery percentage.
        let stale = reply(&[0x11, 0xFF, 0x08, 0x14, 0x0F, 0x13, 0]);
        assert_eq!(
            classify_reply(&stale, 20, 0x11, 0xFF, 0x08, 0x15),
            ReplyMatch::Other
        );
        // Notification (software ID 0).
        let event = reply(&[0x11, 0xFF, 0x08, 0x10, 60, 4, 0]);
        assert_eq!(
            classify_reply(&event, 20, 0x11, 0xFF, 0x08, 0x15),
            ReplyMatch::Other
        );
        // Unrelated report ID or too short.
        let short_id = reply(&[0x20, 0xFF, 0x08, 0x15, 45]);
        assert_eq!(
            classify_reply(&short_id, 7, 0x11, 0xFF, 0x08, 0x15),
            ReplyMatch::Other
        );
        assert_eq!(
            classify_reply(
                &reply(&[0x11, 0xFF, 0x08, 0x15, 45, 4]),
                5,
                0x11,
                0xFF,
                0x08,
                0x15
            ),
            ReplyMatch::Other
        );
        // Reply for another receiver slot.
        let slot = reply(&[0x11, 0x02, 0x08, 0x15, 45, 4, 0]);
        assert_eq!(
            classify_reply(&slot, 20, 0x11, 0x01, 0x08, 0x15),
            ReplyMatch::Other
        );
    }

    #[test]
    fn stale_root_lookup_is_not_taken_for_this_lookup() {
        // Root getFeature reply for an earlier lookup (sw 3) must not be used
        // as the feature index of the current lookup (sw 4).
        let stale = reply(&[0x11, 0xFF, 0x00, 0x03, 0x07, 0, 0]);
        assert_eq!(
            classify_reply(&stale, 20, 0x11, 0xFF, 0x00, 0x04),
            ReplyMatch::Other
        );
    }

    #[test]
    fn errors_only_count_for_this_request() {
        // HID++ 2.0 error for this request: feature 8, function/sw 0x15.
        let err = reply(&[0x11, 0xFF, 0xFF, 0x08, 0x15, 0x05]);
        assert_eq!(
            classify_reply(&err, 20, 0x11, 0xFF, 0x08, 0x15),
            ReplyMatch::Error(0x05)
        );
        let resource_err = reply(&[0x11, 0x01, 0xFF, 0x00, 0x0A, HIDPP_ERR_RESOURCE_ERROR]);
        assert_eq!(
            classify_reply(&resource_err, 20, 0x11, 0x01, 0x00, 0x0A),
            ReplyMatch::Error(HIDPP_ERR_RESOURCE_ERROR)
        );
        let short = reply(&[0x10, 0xFF, 0x08, 0x15, 45, 4, 0]);
        assert_eq!(
            classify_reply(&short, 7, 0x11, 0xFF, 0x08, 0x15),
            ReplyMatch::Reply
        );
        let legacy = reply(&[0x10, 0xFF, 0x8F, 0x08, 0x15, 0x05]);
        assert_eq!(
            classify_reply(&legacy, 7, 0x11, 0xFF, 0x08, 0x15),
            ReplyMatch::Error(0x05)
        );
        assert_eq!(
            classify_reply(&legacy, 7, 0x11, 0xFF, 0x07, 0x15),
            ReplyMatch::Other
        );
        // HID++ 2.0 error for an earlier request (sw 4) is ignored.
        let old = reply(&[0x11, 0xFF, 0xFF, 0x08, 0x14, 0x05]);
        assert_eq!(
            classify_reply(&old, 20, 0x11, 0xFF, 0x08, 0x15),
            ReplyMatch::Other
        );
    }

    #[test]
    fn software_ids_rotate_within_1_to_15() {
        let ids: Vec<u8> = (0..40).map(|_| next_sw_id()).collect();
        assert!(ids.iter().all(|id| (1..=15).contains(id)));
        for w in ids.windows(2) {
            assert_ne!(w[0], w[1]);
        }
    }

    #[test]
    fn interprets_slow_charge_and_rejects_invalid_hidpp_battery_data() {
        assert_eq!(
            decode_hidpp_battery(48, 4),
            Some((48, ChargeStatus::Charging))
        );
        assert_eq!(decode_hidpp_battery(101, 0), None);
        assert_eq!(decode_hidpp_battery(48, 5), None);
        assert_eq!(decode_hidpp_battery(48, 6), None);
        assert_eq!(
            decode_unified_battery(0, 0x04, 0),
            Some((50, ChargeStatus::Discharging))
        );
        assert_eq!(
            decode_unified_battery(0, 0x08, 0),
            Some((90, ChargeStatus::Discharging))
        );
        assert_eq!(decode_unified_battery(0, 0, 0), None);
    }

    #[test]
    fn cache_retains_sleeping_slots_and_prunes_unplugged_receivers() {
        let rx = entry(0xC548, r"\\?\hid#vid_046d&pid_c548&mi_02#rx1");
        let phys = rx.physical_key().to_owned();
        let mut cache = LogitechCache::default();
        cache.known.insert(
            (phys.clone(), 1),
            CachedLogiSlot {
                id: rx.stable_id("logitech:c548:1".into()),
                name: "G915 X".into(),
                kind: DeviceKind::Keyboard,
                connection: ConnectionType::Wireless24G,
                container_id: None,
            },
        );
        cache.retain_connected(&[rx]);
        let sleeping = cache.sleeping_fallback(&phys, &HashSet::new(), &HashSet::new());
        assert_eq!(sleeping.len(), 1);
        assert_eq!(sleeping[0].name, "G915 X");
        assert_eq!(sleeping[0].status, ChargeStatus::Sleeping);
        assert_eq!(sleeping[0].percent, None);

        // Unplugging the receiver clears the cached slot.
        cache.retain_connected(&[]);
        assert!(cache.known.is_empty());
    }

    #[test]
    fn voltage_curve_endpoints_and_midpoint() {
        assert_eq!(voltage_to_percent(4200), 100);
        assert_eq!(voltage_to_percent(3811), 50);
        assert_eq!(voltage_to_percent(3400), 0);
    }

    #[test]
    fn legacy_headset_query_covers_g733_variant_0afe() {
        // G733 variant 2 (`046D:0AFE`) answers the same feature 0x08 query as 0x0AB5/0x0B1F.
        assert_eq!(legacy_headset_query(0x0AFE), Some((0x08, 0x0A)));
        assert_eq!(legacy_headset_query(0x0AB5), Some((0x08, 0x0A)));
        assert_eq!(legacy_headset_query(0x0B1F), Some((0x08, 0x0A)));
        assert_eq!(legacy_headset_query(0xC54D), None);
    }

    #[test]
    fn decodes_legacy_headset_voltage_reply() {
        // Captured from a G733 (`046D:0AFE`, `FF43:0202`) replying to `11 FF 08 0A ...`:
        // 0x0EF0 = 3824 mV, state 0x01 = discharging.
        let captured = [0x11, 0xFF, 0x08, 0x0A, 0x0E, 0xF0, 0x01, 0x00];
        assert_eq!(
            decode_legacy_headset_battery(&captured),
            Some((52, ChargeStatus::Discharging))
        );
        assert_eq!(
            decode_legacy_headset_battery(&[0x11, 0xFF, 0x08, 0x0A, 0x0F, 0x55, 0x03]),
            Some((70, ChargeStatus::Charging))
        );
        assert_eq!(
            decode_legacy_headset_battery(&[0x11, 0xFF, 0x08, 0x0A, 0x0F, 0x55, 0x07]),
            Some((70, ChargeStatus::Full))
        );
        // Offline, out-of-range voltage and short replies must not become a percentage.
        assert_eq!(
            decode_legacy_headset_battery(&[0x11, 0xFF, 0xFF, 0x08, 0x0A, 0x05, 0x00]),
            None
        );
        assert_eq!(
            decode_legacy_headset_battery(&[0x11, 0xFF, 0x08, 0x0A, 0x0B, 0x00, 0x01]),
            None
        );
        assert_eq!(
            decode_legacy_headset_battery(&[0x11, 0xFF, 0x08, 0x0A, 0x17, 0x70, 0x01]),
            None
        );
        assert_eq!(decode_legacy_headset_battery(&captured[..6]), None);
    }

    #[test]
    fn classifies_logitech_headsets_and_keyboards() {
        assert_eq!(
            guess_logi_kind("Logitech G535 Wireless"),
            DeviceKind::Headset
        );
        assert_eq!(guess_logi_kind("PRO X 2 LIGHTSPEED"), DeviceKind::Headset);
        assert_eq!(guess_logi_kind("MX Keys S"), DeviceKind::Keyboard);
        assert_eq!(guess_logi_kind("PRO X SUPERLIGHT 2"), DeviceKind::Mouse);
    }

    #[test]
    fn prefers_long_20byte_hidpp_collection_over_short_7byte() {
        let short = HidDeviceEntry {
            path: vec![0],
            path_str: "short".into(),
            vid: LOGITECH_VID,
            pid: 0xC548,
            usage_page: 0xFF00,
            usage: 0x0001,
            input_len: 7,
            output_len: 7,
            feature_len: 0,
            product: "USB Receiver".into(),
            container_id: None,
        };
        let long = HidDeviceEntry {
            path_str: "long".into(),
            input_len: 20,
            output_len: 20,
            usage: 0x0002,
            ..short.clone()
        };
        let entries = [short, long];
        let picked = select_logitech_collections(&entries);
        assert_eq!(picked.len(), 2);
        assert_eq!(picked[0].1, 0x11);
        assert_eq!(picked[0].2, 20);
        assert_eq!(picked[1].1, 0x10);
        assert_eq!(picked[1].2, 7);
    }

    fn entry(pid: u16, path: &str) -> HidDeviceEntry {
        HidDeviceEntry {
            path: vec![0],
            path_str: path.into(),
            vid: LOGITECH_VID,
            pid,
            usage_page: 0xFF00,
            usage: 0x0001,
            input_len: 20,
            output_len: 20,
            feature_len: 0,
            product: String::new(),
            container_id: None,
        }
    }

    #[test]
    fn detects_direct_bluetooth_logitech_devices() {
        // MX Keys S (B378) and Signature M650 L (B02A) over BLE HID.
        let keys = entry(
            0xB378,
            r"\\?\hid#{00001812-0000-1000-8000-00805f9b34fb}_dev_vid&02046d_pid&b378_rev&0013_d6d7e7191937&col03#9&35a72a66&0&0002",
        );
        let mouse = entry(
            0xB02A,
            r"\\?\hid#{00001812-0000-1000-8000-00805f9b34fb}_dev_vid&02046d_pid&b02a_rev&0013_de624000d2f7&col02#9&218b4e4&0&0001",
        );
        assert!(is_direct_bluetooth_device(&keys));
        assert!(is_direct_bluetooth_device(&mouse));
        // Bluetooth product-ID ranges also count when the path is unavailable.
        assert!(is_direct_bluetooth_device(&entry(0xB378, "")));
        assert!(is_direct_bluetooth_device(&entry(0xB02A, "")));
    }

    #[test]
    fn receivers_keep_multi_slot_probing() {
        // Bolt (C548) and Unifying (C52B) receivers are not direct devices.
        let bolt = entry(
            0xC548,
            r"\\?\hid#vid_046d&pid_c548&mi_02&col01#7&22225ec&0&0000",
        );
        let unifying = entry(
            0xC52B,
            r"\\?\hid#vid_046d&pid_c52b&mi_02&col01#8&a7470f2&0&0000",
        );
        assert!(!is_direct_bluetooth_device(&bolt));
        assert!(!is_direct_bluetooth_device(&unifying));
        assert!(bluetooth_slot_migrations(&[bolt, unifying]).is_empty());

        let keys = entry(0xB378, "");
        let id = crate::hid_util::physical_id_hash(keys.physical_key());
        let migrations = bluetooth_slot_migrations(&[keys]);
        assert_eq!(migrations.len(), 8);
        assert_eq!(
            migrations[0],
            (format!("hid:{id:016x}:1"), format!("hid:{id:016x}"))
        );
    }

    #[test]
    fn disambiguates_multi_slot_receiver_names() {
        assert_eq!(
            resolve_slot_name("USB Receiver", Some("PRO X SUPERLIGHT".into()), 1),
            "PRO X SUPERLIGHT"
        );
        assert_eq!(
            resolve_slot_name("USB Receiver", None, 1),
            "USB Receiver #1"
        );
        assert_eq!(
            resolve_slot_name("USB Receiver", None, 2),
            "USB Receiver #2"
        );
        assert_eq!(resolve_slot_name("G733", None, 0xFF), "G733");
    }

    #[test]
    fn classifies_hidpp10_long_register_replies_and_errors() {
        let ok = reply(&[
            0x11, 0xFF, 0x83, 0xB5, 0x20, 0x00, 0x00, 0x40, 0x82, 0x00, 0x00, 0x01,
        ]);
        assert_eq!(
            classify_hidpp10_register_reply(&ok, 20, 0xB5, 0x20),
            ReplyMatch::Reply
        );
        assert_eq!(
            classify_hidpp10_register_reply(&ok, 20, 0xB5, 0x21),
            ReplyMatch::Other
        );
        let wrong_dev = reply(&[0x11, 0x01, 0x83, 0xB5, 0x20]);
        assert_eq!(
            classify_hidpp10_register_reply(&wrong_dev, 20, 0xB5, 0x20),
            ReplyMatch::Other
        );
        let err = reply(&[0x10, 0xFF, 0x8F, 0x83, 0xB5, 0x08]);
        assert_eq!(
            classify_hidpp10_register_reply(&err, 7, 0xB5, 0x20),
            ReplyMatch::Error(0x08)
        );
    }

    #[test]
    fn parses_unifying_and_bolt_pairing_info_and_names() {
        let unifying_kb = reply(&[
            0x11, 0xFF, 0x83, 0xB5, 0x20, 0x04, 0x00, 0x40, 0x82, 0x00, 0x00, 0x01,
        ]);
        assert_eq!(
            parse_unifying_pairing_info(&unifying_kb),
            Some(DeviceKind::Keyboard)
        );
        let unifying_empty = reply(&[
            0x11, 0xFF, 0x83, 0xB5, 0x20, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
        ]);
        assert_eq!(parse_unifying_pairing_info(&unifying_empty), None);
        let unifying_name = reply(&[
            0x11, 0xFF, 0x83, 0xB5, 0x40, 6, b'G', b'9', b'1', b'5', b' ', b'X', 0,
        ]);
        assert_eq!(
            parse_unifying_device_name(&unifying_name).as_deref(),
            Some("G915 X")
        );

        let bolt_mouse = reply(&[0x11, 0xFF, 0x83, 0xB5, 0x51, 0x02, 0x34, 0xB0]);
        assert_eq!(
            parse_bolt_pairing_info(&bolt_mouse),
            Some(DeviceKind::Mouse)
        );
        let bolt_empty = reply(&[0x11, 0xFF, 0x83, 0xB5, 0x51, 0x02, 0x00, 0x00]);
        assert_eq!(parse_bolt_pairing_info(&bolt_empty), None);
        let bolt_name = reply(&[
            0x11, 0xFF, 0x83, 0xB5, 0x61, 0x01, 9, b'M', b'X', b' ', b'M', b'a', b's', b't', b'e',
            b'r', 0,
        ]);
        assert_eq!(
            parse_bolt_device_name(&bolt_name).as_deref(),
            Some("MX Master")
        );

        let chunk1 = reply(&[
            0x11, 0xFF, 0x83, 0xB5, 0x61, 0x01, 14, b'M', b'X', b' ', b'A', b'n', b'y', b'w', b'h',
            b'e', b'r', b'e', b' ', b'3',
        ]);
        let chunk2 = reply(&[0x11, 0xFF, 0x83, 0xB5, 0x61, 0x0E, 14, b'S', 0]);
        let mut assembled = Vec::new();
        for resp in [&chunk1, &chunk2] {
            let (total, bytes) = parse_bolt_name_chunk(resp).unwrap();
            let take = bytes.len().min(total.saturating_sub(assembled.len()));
            assembled.extend_from_slice(&bytes[..take]);
        }
        assert_eq!(String::from_utf8(assembled).unwrap(), "MX Anywhere 3S");

        let chunk1 = reply(&[
            0x11, 0xFF, 0x83, 0xB5, 0x62, 0x01, 16, b'S', b'i', b'g', b'n', b'a', b't', b'u', b'r',
            b'e', b' ', b'M', b'6', b'5',
        ]);
        let chunk2 = reply(&[0x11, 0xFF, 0x83, 0xB5, 0x62, 0x0E, 16, b'0', b' ', b'L', 0]);
        let mut assembled = Vec::new();
        for resp in [&chunk1, &chunk2] {
            let (total, bytes) = parse_bolt_name_chunk(resp).unwrap();
            let take = bytes.len().min(total.saturating_sub(assembled.len()));
            assembled.extend_from_slice(&bytes[..take]);
        }
        assert_eq!(String::from_utf8(assembled).unwrap(), "Signature M650 L");
    }

    #[test]
    fn classifies_bolt_slot_register_reads() {
        let paired_kb =
            RegisterRead::Reply(reply(&[0x11, 0xFF, 0x83, 0xB5, 0x51, 0x01, 0x78, 0xB3]));
        assert_eq!(
            classify_bolt_slot_register(&paired_kb),
            Some(Some(DeviceKind::Keyboard))
        );
        let empty_wpid =
            RegisterRead::Reply(reply(&[0x11, 0xFF, 0x83, 0xB5, 0x52, 0x02, 0x00, 0x00]));
        assert_eq!(classify_bolt_slot_register(&empty_wpid), Some(None));
        assert_eq!(
            classify_bolt_slot_register(&RegisterRead::Error(HIDPP_ERR_INVALID_PARAM_VALUE)),
            Some(None)
        );
        assert_eq!(
            classify_bolt_slot_register(&RegisterRead::Error(0x05)),
            None
        );
        assert_eq!(classify_bolt_slot_register(&RegisterRead::Timeout), None);
    }

    #[test]
    fn retries_unified_battery_only_when_unknown_device_responded_later() {
        assert!(should_retry_unified_after_probe(true, false, true));
        assert!(!should_retry_unified_after_probe(false, false, true));
        assert!(!should_retry_unified_after_probe(true, true, true));
        assert!(!should_retry_unified_after_probe(true, false, false));
    }

    #[test]
    fn preserves_slot_identity_when_feature_name_times_out() {
        let cached = CachedLogiSlot {
            id: "logitech:c548:1".into(),
            name: "MX Keys S".into(),
            kind: DeviceKind::Keyboard,
            connection: ConnectionType::Wireless24G,
            container_id: None,
        };
        // Live feature 0x0005 name/kind wins and updates if a new device is paired.
        assert_eq!(
            resolve_live_slot_identity(
                "USB Receiver",
                1,
                Some("MX Master 3S".into()),
                Some(DeviceKind::Mouse),
                Some((Some("MX Keys S"), DeviceKind::Keyboard)),
                Some(&cached),
            ),
            ("MX Master 3S".into(), DeviceKind::Mouse)
        );
        // Bolt 0xB5 paired name/kind used when feature 0x0005 times out.
        assert_eq!(
            resolve_live_slot_identity(
                "USB Receiver",
                1,
                None,
                None,
                Some((Some("MX Anywhere 3S"), DeviceKind::Mouse)),
                Some(&cached),
            ),
            ("MX Anywhere 3S".into(), DeviceKind::Mouse)
        );
        // Cached non-generic name/kind preserved when both feature 0x0005 and 0xB5 are absent.
        assert_eq!(
            resolve_live_slot_identity("USB Receiver", 1, None, None, None, Some(&cached)),
            ("MX Keys S".into(), DeviceKind::Keyboard)
        );
        // Falls back to generic name when nothing richer is known.
        assert_eq!(
            resolve_live_slot_identity("USB Receiver", 2, None, None, None, None),
            ("USB Receiver #2".into(), DeviceKind::Mouse)
        );
    }

    #[test]
    fn logitech_tries_fallback_collection_after_open_failure() {
        let long = HidDeviceEntry {
            path: vec![0],
            path_str: "no-device-long".into(),
            vid: 0x046D,
            pid: 0xC548,
            usage_page: 0xFF00,
            usage: 1,
            input_len: 20,
            output_len: 20,
            feature_len: 0,
            product: "Logi".into(),
            container_id: Some("one-receiver".into()),
        };
        let short = HidDeviceEntry {
            path: vec![u16::from(b'?'), 0],
            path_str: "no-device-short".into(),
            input_len: 7,
            output_len: 7,
            ..long.clone()
        };
        let (_, report) = crate::diagnostics::capture(|| {
            let entries = [short, long];
            crate::diagnostics::inventory(&entries);
            crate::diagnostics::probe("Logitech", || poll_logitech(&entries, &HashSet::new()))
        });
        let s = report.summary();
        assert!(s.contains("in=7 out=7"), "{s}");
    }
}
