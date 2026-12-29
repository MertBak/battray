use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const HP_HYPERX_VID: u16 = 0x03F0;
const KINGSTON_HYPERX_VID: u16 = 0x0951;

#[derive(Clone, Copy)]
enum HyperXProto {
    /// HyperX Cloud II Wireless (HP 03F0:0696, 03F0:018B; Kingston 0951:1718)
    Cloud2Wireless,
    CloudStinger2Wireless,
    /// HyperX Cloud Alpha Wireless (HP 03F0:098D)
    CloudAlphaWireless,
    /// HyperX Cloud III Wireless (HP 03F0:05B7 / 03F0:0FCC / 03F0:0C9D, usage_page 0xFF13/0xFF90, cmd [0x66, 0x89])
    Cloud3Wireless,
    /// HyperX Cloud III S Wireless (HP 03F0:02CC / 03F0:06BE, usage_page 0x01C0)
    Cloud3SWireless,
    /// HyperX Cloud Alpha 2 Wireless (HP 03F0:08BE, usage_page 0xFF13)
    CloudAlpha2Wireless,
    /// HyperX Cloud Flight Wireless (Kingston 0951:16C4, 0951:1723)
    CloudFlight,
}

struct HyperXSpec {
    vid: u16,
    pid: u16,
    name: &'static str,
    proto: HyperXProto,
}

const KNOWN_HYPERX: &[HyperXSpec] = &[
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x0D93,
        name: "HyperX Cloud Stinger 2 Wireless",
        proto: HyperXProto::CloudStinger2Wireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x0696,
        name: "HyperX Cloud II Wireless",
        proto: HyperXProto::Cloud2Wireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x018B,
        name: "HyperX Cloud II Wireless",
        proto: HyperXProto::Cloud2Wireless,
    },
    HyperXSpec {
        vid: KINGSTON_HYPERX_VID,
        pid: 0x1718,
        name: "HyperX Cloud II Wireless",
        proto: HyperXProto::Cloud2Wireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x098D,
        name: "HyperX Cloud Alpha Wireless",
        proto: HyperXProto::CloudAlphaWireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x05B7,
        name: "HyperX Cloud III Wireless",
        proto: HyperXProto::Cloud3Wireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x0FCC,
        name: "HyperX Cloud III Wireless",
        proto: HyperXProto::Cloud3Wireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x0C9D,
        name: "HyperX Cloud III Wireless",
        proto: HyperXProto::Cloud3Wireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x02CC,
        name: "HyperX Cloud III S Wireless",
        proto: HyperXProto::Cloud3SWireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x06BE,
        name: "HyperX Cloud III S Wireless",
        proto: HyperXProto::Cloud3SWireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x08BE,
        name: "HyperX Cloud Alpha 2 Wireless",
        proto: HyperXProto::CloudAlpha2Wireless,
    },
    HyperXSpec {
        vid: KINGSTON_HYPERX_VID,
        pid: 0x16C4,
        name: "HyperX Cloud Flight Wireless",
        proto: HyperXProto::CloudFlight,
    },
    HyperXSpec {
        vid: KINGSTON_HYPERX_VID,
        pid: 0x1723,
        name: "HyperX Cloud Flight Wireless",
        proto: HyperXProto::CloudFlight,
    },
];

fn parse_cloud2_level(resp: &[u8]) -> Option<u8> {
    if resp.len() >= 8
        && (resp[0] == 0x06 || resp[0] == 0x0B)
        && resp[1] == 0xFF
        && resp[2] == 0xBB
        && resp[3] == 0x02
    {
        Some(resp[7].min(100))
    } else {
        None
    }
}

fn parse_cloud2_charging(resp: &[u8]) -> Option<bool> {
    if resp.len() >= 5
        && (resp[0] == 0x06 || resp[0] == 0x0B)
        && resp[1] == 0xFF
        && resp[2] == 0xBB
        && resp[3] == 0x03
    {
        Some(resp[4] == 1)
    } else {
        None
    }
}

fn cloud2_exchange(handle: &HidHandle, out_len: usize, in_len: usize, cmd: u8) -> Option<Vec<u8>> {
    let mut req = vec![0u8; out_len.max(52)];
    req[0] = 0x06;
    req[1] = 0xFF;
    req[2] = 0xBB;
    req[3] = cmd;
    if !handle.write_overlapped(&req, 250) {
        return None;
    }
    if !crate::hid_util::sleep_for_poll(80) {
        return None;
    }
    let mut resp = vec![0u8; in_len.max(20)];
    let n = handle.read_overlapped(&mut resp, 400)?;
    resp.truncate(n);
    Some(resp)
}

fn poll_cloud2(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let lvl_resp = cloud2_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x02,
    )?;
    let pct = parse_cloud2_level(&lvl_resp)?;
    if pct == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let charging = cloud2_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x03,
    )
    .and_then(|r| parse_cloud2_charging(&r))
    .unwrap_or(false);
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

// Issue #49: the Stinger 2 uses the Cloud II battery command on a 20-byte
// FF90 collection. The reported FF00 collection is a different interface.
fn stinger2_collection(dev: &HidDeviceEntry) -> bool {
    (dev.vid, dev.pid, dev.usage_page, dev.usage) == (HP_HYPERX_VID, 0x0D93, 0xFF90, 0x0303)
        && (dev.input_len, dev.output_len, dev.feature_len) == (20, 20, 0)
}

fn stinger2_request() -> [u8; 20] {
    let mut request = [0; 20];
    request[..4].copy_from_slice(&[0x06, 0xFF, 0xBB, 0x02]);
    request
}

fn stinger2_level(report: &[u8]) -> Option<u8> {
    if report.len() != 20 || report[7] > 100 {
        return None;
    }
    parse_cloud2_level(report).filter(|&level| level != 0)
}

fn poll_stinger2(dev: &HidDeviceEntry) -> Option<u8> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let level = super::oem::interrupt_query(
        &handle,
        &stinger2_request(),
        &mut [0; 20],
        1000,
        stinger2_level,
    );
    crate::diagnostics::protocol_result(&dev.path, || match level {
        Some(level) => format!("Stinger 2 battery={level}%"),
        None => "Stinger 2 no valid battery reply".into(),
    });
    level
}

// Rapid polling has caused audio/link interruptions on this model. Cache both
// successful and failed attempts for one minute, even during manual refreshes.
#[derive(Default)]
pub struct Stinger2Cache(HashMap<Vec<u16>, (Instant, Option<u8>)>);

impl Stinger2Cache {
    pub fn retain_connected(&mut self, devices: &[HidDeviceEntry]) {
        self.0.retain(|path, _| {
            devices
                .iter()
                .any(|dev| stinger2_collection(dev) && dev.path == *path)
        });
    }

    fn poll(
        &mut self,
        dev: &HidDeviceEntry,
        now: Instant,
        query: impl FnOnce() -> Option<u8>,
    ) -> Option<u8> {
        if let Some(&(last, level)) = self.0.get(&dev.path)
            && now.saturating_duration_since(last) < Duration::from_secs(60)
        {
            return level;
        }
        let level = query();
        self.0.insert(dev.path.clone(), (now, level));
        level
    }
}

fn cloud_alpha_exchange(
    handle: &HidHandle,
    out_len: usize,
    in_len: usize,
    subcmd: u8,
) -> Option<Vec<u8>> {
    let mut req = vec![0u8; out_len.max(31)];
    req[0] = 0x21;
    req[1] = 0xBB;
    req[2] = subcmd;
    if !handle.write_overlapped(&req, 250) {
        return None;
    }
    let mut resp = vec![0u8; in_len.max(31)];
    let n = handle.read_overlapped(&mut resp, 450)?;
    resp.truncate(n);
    Some(resp)
}

fn poll_cloud_alpha(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    // 0x03 = connection status (resp[3] == 0x01 means offline)
    let conn = cloud_alpha_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x03,
    )?;
    if conn.len() < 4 || conn[3] == 0x01 {
        return Some((None, ChargeStatus::Sleeping));
    }

    // 0x0C = charging status
    let charging = cloud_alpha_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x0C,
    )
    .is_some_and(|r| r.len() >= 4 && r[3] == 0x01);

    // 0x0B = battery percentage
    let batt = cloud_alpha_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x0B,
    )?;
    if batt.len() < 4 {
        return None;
    }
    let pct = batt[3].min(100);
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

fn cloud3_collection(dev: &HidDeviceEntry) -> bool {
    dev.usage_page >= 0xFF00 && dev.output_len >= 52 && dev.input_len >= 10
}

fn parse_cloud3_reply(resp: &[u8], expected_sub: u8) -> Option<&[u8]> {
    let body = if resp.len() >= 6 && resp[0] == 0x00 && resp[1] == 0x66 {
        &resp[1..]
    } else if resp.len() >= 5 && resp[0] == 0x66 {
        resp
    } else {
        return None;
    };
    if body.len() >= 5 && body[1] == expected_sub {
        Some(body)
    } else {
        None
    }
}

fn parse_cloud3_charging(body: &[u8]) -> ChargeStatus {
    match body.get(2).copied().unwrap_or(0) {
        1 => ChargeStatus::Charging,
        2 => ChargeStatus::Full,
        0 => match body.get(4).copied().unwrap_or(0) {
            1 => ChargeStatus::Charging,
            2 => ChargeStatus::Full,
            _ => ChargeStatus::Discharging,
        },
        _ => ChargeStatus::Discharging,
    }
}

fn format_hex_prefix(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(8)
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn cloud3_query(
    handle: &HidHandle,
    dev_path: &[u16],
    out_len: usize,
    in_len: usize,
    sub: u8,
) -> Option<Vec<u8>> {
    let mut req = vec![0u8; out_len.max(52)];
    req[0] = 0x66;
    req[1] = sub;
    if !handle.write_overlapped(&req, 250) {
        crate::diagnostics::protocol_result(dev_path, || {
            format!("Cloud3 0x{sub:02X}: write failed")
        });
        return None;
    }
    let mut resp = vec![0u8; in_len.max(20)];
    let mut last_hex = None;
    for _ in 0..4 {
        let Some(n) = handle.read_overlapped(&mut resp, 300) else {
            break;
        };
        let slice = &resp[..n];
        last_hex = Some(format_hex_prefix(slice));
        if let Some(body) = parse_cloud3_reply(slice, sub) {
            crate::diagnostics::protocol_result(dev_path, || {
                format!("Cloud3 0x{sub:02X}: {}", format_hex_prefix(body))
            });
            return Some(body.to_vec());
        }
    }
    crate::diagnostics::protocol_result(dev_path, || match last_hex {
        Some(ref hex) => format!("Cloud3 0x{sub:02X}: unmatched ({hex})"),
        None => format!("Cloud3 0x{sub:02X}: timeout"),
    });
    None
}

fn poll_cloud3(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let out_len = dev.output_len as usize;
    let in_len = dev.input_len as usize;
    let batt = cloud3_query(&handle, &dev.path, out_len, in_len, 0x89)?;
    let pct = batt[4];
    if pct == 0 || pct > 100 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let status = match cloud3_query(&handle, &dev.path, out_len, in_len, 0x8A) {
        Some(b) => match parse_cloud3_charging(&b) {
            ChargeStatus::Charging if pct >= 100 => ChargeStatus::Full,
            other => other,
        },
        None => ChargeStatus::Discharging,
    };
    Some((Some(pct), status))
}

fn parse_cloud3s_reply(resp: &[u8], expected_op: u8) -> Option<u8> {
    if resp.len() >= 7
        && resp[0] == 0x0C
        && resp[1] == 0x02
        && resp[2] == 0x03
        && resp[3..5] == [1, 0]
        && resp[5] == expected_op
    {
        Some(resp[6])
    } else {
        None
    }
}

fn cloud3s_control_collection(dev: &HidDeviceEntry) -> bool {
    dev.usage_page == 0x01C0 && dev.usage == 0x0001 && dev.output_len >= 64 && dev.input_len >= 7
}

const CLOUD3S_LINK_STATE: u8 = 0x02;
const CLOUD3S_BATTERY: u8 = 0x06;
const CLOUD3S_CHARGE_STATE: u8 = 0x48;

fn cloud3s_value(resp: &[u8], opcode: u8) -> Option<u8> {
    if opcode == CLOUD3S_LINK_STATE {
        return parse_cloud3s_reply(resp, opcode);
    }
    let event = match opcode {
        CLOUD3S_BATTERY => 0x01,
        CLOUD3S_CHARGE_STATE => 0x0A,
        _ => return parse_cloud3s_reply(resp, opcode),
    };
    if resp.len() >= 6 && resp.starts_with(&[0x0D, 2, 3, 0]) && resp[4] == event {
        Some(resp[5])
    } else {
        parse_cloud3s_reply(resp, opcode)
    }
}

fn cloud3s_read_value(opcode: u8, mut next: impl FnMut() -> Option<u8>) -> Option<u8> {
    let mut offline = None;
    while let Some(value) = next() {
        match opcode {
            CLOUD3S_BATTERY if value <= 100 => return Some(value),
            CLOUD3S_BATTERY if value == 0xFF => offline = Some(value),
            CLOUD3S_CHARGE_STATE if value <= 2 => return Some(value),
            CLOUD3S_LINK_STATE if value <= 2 => return Some(value),
            _ => {}
        }
    }
    offline
}

// Fresh responses and notifications can arrive while another opcode is pending.
#[derive(Default)]
struct Cloud3sTelemetry {
    battery: Option<u8>,
    charge: Option<u8>,
    battery_requested: bool,
}

impl Cloud3sTelemetry {
    fn observe(&mut self, report: &[u8]) {
        if let Some(level @ 0..=100) = cloud3s_value(report, CLOUD3S_BATTERY) {
            self.battery = Some(level);
        }
        if let Some(state @ 0..=2) = cloud3s_value(report, CLOUD3S_CHARGE_STATE) {
            self.charge = Some(state);
        }
    }

    fn can_retry(&mut self, opcode: u8) -> bool {
        match opcode {
            CLOUD3S_BATTERY => !std::mem::replace(&mut self.battery_requested, true),
            CLOUD3S_CHARGE_STATE => true,
            _ => false,
        }
    }

    fn value(&self, opcode: u8) -> Option<u8> {
        match opcode {
            CLOUD3S_BATTERY => self.battery,
            CLOUD3S_CHARGE_STATE => self.charge,
            _ => None,
        }
    }
}

// Prefer a live value over an earlier offline reply.
fn cloud3s_retry(mut attempt: impl FnMut(bool) -> Option<u8>) -> Option<u8> {
    let first = attempt(false);
    if first.is_some_and(|value| value != 0xFF) {
        return first;
    }
    attempt(true).or(first)
}

fn cloud3s_query(
    handle: &HidHandle,
    dev: &HidDeviceEntry,
    opcode: u8,
    telemetry: &mut Cloud3sTelemetry,
) -> Option<u8> {
    if let Some(value) = telemetry.value(opcode) {
        crate::diagnostics::protocol_result(&dev.path, || {
            format!("GET 0x{opcode:02X}: 0x{value:02X} (earlier input report)")
        });
        return Some(value);
    }
    let request = [0x0C, 0x02, 0x03, 0x01, 0x00, opcode];
    let mut output = vec![0u8; usize::from(dev.output_len)];
    output[..request.len()].copy_from_slice(&request);
    let can_retry = telemetry.can_retry(opcode);
    let mut attempt = |retry| {
        if retry && !crate::hid_util::sleep_for_poll(120) {
            return None;
        }
        // The documented protocol uses interrupt output/input reports. Feature
        // requests are ignored and a control GET_INPUT can return stale data.
        if !handle.write_overlapped(&output, 250) {
            crate::diagnostics::protocol_result(&dev.path, || {
                format!("GET 0x{opcode:02X}: write failed")
            });
            return None;
        }
        let timeout = if opcode == CLOUD3S_LINK_STATE {
            500
        } else {
            1500
        };
        let value = cloud3s_wait_reply(
            handle,
            usize::from(dev.input_len),
            opcode,
            timeout,
            telemetry,
        );
        crate::diagnostics::protocol_result(&dev.path, || match value {
            Some(value) => format!("GET 0x{opcode:02X}: 0x{value:02X}"),
            None => format!("GET 0x{opcode:02X}: no matching reply"),
        });
        value
    };
    if can_retry {
        cloud3s_retry(attempt)
    } else {
        attempt(false)
    }
}
fn cloud3s_wait_reply(
    handle: &HidHandle,
    in_len: usize,
    opcode: u8,
    timeout_ms: u64,
    telemetry: &mut Cloud3sTelemetry,
) -> Option<u8> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut resp = vec![0u8; in_len];
    cloud3s_read_value(opcode, || {
        loop {
            let remaining = deadline.checked_duration_since(Instant::now())?;
            let n = handle.read_overlapped(&mut resp, remaining.as_millis().max(1) as u32)?;
            let report = &resp[..n];
            telemetry.observe(report);
            if let Some(value) = cloud3s_value(report, opcode) {
                return Some(value);
            }
        }
    })
}
fn read_cloud3s_battery(
    mut query: impl FnMut(u8) -> Option<u8>,
) -> Option<(Option<u8>, ChargeStatus)> {
    // Most reads need no link query. On a missing or offline battery reply, check
    // the link first and retry if it is linked or its status is unavailable.
    // Protocol: https://github.com/Tomlacko/cloud3s-web-control/blob/main/docs/PROTOCOL.md
    let initial = query(CLOUD3S_BATTERY);
    let pct = if let Some(pct @ 0..=100) = initial {
        pct
    } else {
        let link = query(CLOUD3S_LINK_STATE);
        if matches!(link, Some(0 | 1)) {
            return Some((None, ChargeStatus::Sleeping));
        }
        // A late battery notification may arrive during the link query even
        // when the link response itself times out.
        match query(CLOUD3S_BATTERY) {
            Some(pct @ 0..=100) => pct,
            _ if link == Some(2) => return Some((None, ChargeStatus::Unknown)),
            Some(0xFF) => return Some((None, ChargeStatus::Sleeping)),
            _ if initial == Some(0xFF) => return Some((None, ChargeStatus::Sleeping)),
            _ => return Some((None, ChargeStatus::Unknown)),
        }
    };

    let status = match query(CLOUD3S_CHARGE_STATE) {
        Some(0) => ChargeStatus::Discharging,
        Some(2) => ChargeStatus::Full,
        Some(1) if pct == 100 => ChargeStatus::Full,
        Some(1) => ChargeStatus::Charging,
        _ => ChargeStatus::Unknown,
    };
    Some((Some(pct), status))
}

fn poll_cloud3s(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    // Do not discard notifications queued on the newly opened handle.
    let mut telemetry = Cloud3sTelemetry::default();
    read_cloud3s_battery(|opcode| cloud3s_query(&handle, dev, opcode, &mut telemetry))
}

fn parse_alpha2_reply(resp: &[u8], expected_cmd: u8, expected_sub: u8) -> Option<&[u8]> {
    let body = if resp.len() >= 5 && resp[0] == 0x00 && resp[1] == expected_cmd {
        &resp[1..]
    } else if resp.len() >= 4 && resp[0] == expected_cmd {
        resp
    } else {
        return None;
    };
    if body.len() >= 4 && body[1] == expected_sub {
        Some(body)
    } else {
        None
    }
}

fn alpha2_query(
    handle: &HidHandle,
    out_len: usize,
    in_len: usize,
    cmd: u8,
    sub: u8,
) -> Option<Vec<u8>> {
    let mut req = vec![0u8; out_len];
    if out_len >= 65 {
        req[0] = 0x00;
        req[1] = cmd;
        req[2] = sub;
    } else {
        req[0] = cmd;
        req[1] = sub;
    }
    if !handle.write_overlapped(&req, 250) {
        return None;
    }
    let mut resp = vec![0u8; in_len];
    for _ in 0..4 {
        let Some(n) = handle.read_overlapped(&mut resp, 300) else {
            break;
        };
        if let Some(body) = parse_alpha2_reply(&resp[..n], cmd + 1, sub) {
            return Some(body.to_vec());
        }
    }
    None
}

fn poll_cloud_alpha2(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let out_len = dev.output_len as usize;
    let in_len = dev.input_len as usize;
    if out_len < 64 || in_len < 12 {
        return None;
    }

    let conn = alpha2_query(&handle, out_len, in_len, 0x52, 0x01)?;
    if conn.get(2).copied().unwrap_or(0) == 0x00 {
        return Some((None, ChargeStatus::Sleeping));
    }

    let batt = alpha2_query(&handle, out_len, in_len, 0x50, 0x02)?;
    let pct = *batt.get(2)?;
    if pct > 100 {
        return None;
    }
    let charging = batt.get(3).copied().unwrap_or(0) == 0x01;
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

fn parse_cloud_flight_packet(resp: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    let mv = if resp.len() >= 6 && resp[0] == 0x00 && resp[1] == 0x21 {
        ((resp[4] as u16) << 8) | (resp[5] as u16)
    } else if (resp.len() >= 15 && resp[0] == 0x21) || (resp.len() >= 5 && resp[0] != 0x00) {
        ((resp[3] as u16) << 8) | (resp[4] as u16)
    } else {
        return None;
    };

    if mv == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    if mv > 0x100B {
        return Some((Some(99), ChargeStatus::Charging));
    }
    // Li-Po discharge curve 3300 mV (0%) .. 4100 mV (100%)
    const FLIGHT_CURVE: &[(u16, u8)] = &[
        (3300, 0),
        (3500, 10),
        (3650, 25),
        (3740, 45),
        (3830, 65),
        (3930, 82),
        (4030, 95),
        (4100, 100),
    ];
    let pct = if mv <= FLIGHT_CURVE[0].0 {
        0
    } else if mv >= FLIGHT_CURVE[FLIGHT_CURVE.len() - 1].0 {
        100
    } else {
        let mut out_pct = 50;
        for win in FLIGHT_CURVE.windows(2) {
            let (v0, p0) = win[0];
            let (v1, p1) = win[1];
            if mv <= v1 {
                out_pct = p0 + (((mv - v0) as u32 * (p1 - p0) as u32) / (v1 - v0) as u32) as u8;
                break;
            }
        }
        out_pct
    };
    Some((Some(pct), ChargeStatus::Discharging))
}

fn poll_cloud_flight(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let out_len = dev.output_len as usize;
    let in_len = dev.input_len as usize;
    if out_len < 20 || in_len < 15 {
        return None;
    }

    let mut req = vec![0u8; out_len];
    req[0] = 0x21;
    req[1] = 0xFF;
    req[2] = 0x05;
    if !handle.write_overlapped(&req, 250) {
        return None;
    }

    let mut resp = vec![0u8; in_len];
    let n = handle.read_overlapped(&mut resp, 450)?;
    parse_cloud_flight_packet(&resp[..n])
}

pub fn poll_hyperx(
    hid_devices: &[HidDeviceEntry],
    stinger2: &mut Stinger2Cache,
) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut cloud3s_pending = HashMap::<&str, DeviceBattery>::new();
    let mut seen = HashSet::new();

    for dev in hid_devices {
        let Some(spec) = KNOWN_HYPERX
            .iter()
            .find(|s| s.vid == dev.vid && s.pid == dev.pid)
        else {
            continue;
        };

        match spec.proto {
            HyperXProto::Cloud2Wireless => {
                if dev.usage_page != 0xFF90 || dev.usage != 0x0303 {
                    continue;
                }
            }
            HyperXProto::CloudStinger2Wireless => {
                if !stinger2_collection(dev) {
                    continue;
                }
            }
            HyperXProto::CloudAlphaWireless => {
                if dev.usage_page < 0xFF00 || dev.output_len < 31 || dev.input_len < 31 {
                    continue;
                }
            }
            HyperXProto::Cloud3Wireless => {
                if !cloud3_collection(dev) {
                    continue;
                }
            }
            HyperXProto::Cloud3SWireless => {
                if !cloud3s_control_collection(dev) {
                    continue;
                }
            }
            HyperXProto::CloudAlpha2Wireless => {
                if dev.usage_page != 0xFF13 || dev.usage != 0xFF00 || dev.output_len < 64 {
                    continue;
                }
            }
            HyperXProto::CloudFlight => {
                if dev.usage_page < 0xFF00 || dev.output_len < 20 || dev.input_len < 15 {
                    continue;
                }
            }
        }

        if seen.contains(dev.physical_key()) {
            continue;
        }

        let res = match spec.proto {
            HyperXProto::Cloud2Wireless => poll_cloud2(dev),
            HyperXProto::CloudStinger2Wireless => stinger2
                .poll(dev, Instant::now(), || poll_stinger2(dev))
                .map(|level| (Some(level), ChargeStatus::Unknown)),
            HyperXProto::CloudAlphaWireless => poll_cloud_alpha(dev),
            HyperXProto::Cloud3Wireless => poll_cloud3(dev),
            HyperXProto::Cloud3SWireless => poll_cloud3s(dev),
            HyperXProto::CloudAlpha2Wireless => poll_cloud_alpha2(dev),
            HyperXProto::CloudFlight => poll_cloud_flight(dev),
        };

        if let Some((percent, status)) = res {
            let name = if !dev.product.is_empty() {
                dev.product.clone()
            } else {
                spec.name.to_string()
            };
            let device = DeviceBattery {
                id: dev.stable_id(format!("hyperx:{:04x}:{:04x}", dev.vid, dev.pid)),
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
            };
            if matches!(spec.proto, HyperXProto::Cloud3SWireless) && percent.is_none() {
                cloud3s_pending
                    .entry(dev.physical_key())
                    .and_modify(|old| {
                        if old.status == ChargeStatus::Unknown && status == ChargeStatus::Sleeping {
                            old.status = status;
                        }
                    })
                    .or_insert(device);
            } else {
                seen.insert(dev.physical_key());
                cloud3s_pending.remove(dev.physical_key());
                out.push(device);
            }
        }
    }
    out.extend(cloud3s_pending.into_values());

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stinger2_entry() -> HidDeviceEntry {
        HidDeviceEntry {
            path: vec![1, 0],
            path_str: "mi_03&col03".into(),
            vid: 0x03F0,
            pid: 0x0D93,
            usage_page: 0xFF90,
            usage: 0x0303,
            input_len: 20,
            output_len: 20,
            feature_len: 0,
            product: "HyperX Cloud Stinger 2 Wireless".into(),
            container_id: None,
        }
    }

    #[test]
    fn stinger2_matches_only_reported_20_byte_collection() {
        let entry = stinger2_entry();
        assert!(KNOWN_HYPERX.iter().any(|s| s.pid == entry.pid
            && s.vid == entry.vid
            && matches!(s.proto, HyperXProto::CloudStinger2Wireless)));
        assert!(stinger2_collection(&entry));
        assert!(!stinger2_collection(&HidDeviceEntry {
            usage_page: 0xFF00,
            usage: 1,
            input_len: 64,
            output_len: 64,
            feature_len: 64,
            ..entry.clone()
        }));
        assert!(!stinger2_collection(&HidDeviceEntry {
            output_len: 52,
            ..entry
        }));
        let request = stinger2_request();
        assert_eq!(&request[..4], &[6, 255, 187, 2]);
        assert!(request[4..].iter().all(|&b| b == 0));
    }

    #[test]
    fn stinger2_rejects_unrelated_and_invalid_battery_reports() {
        let mut report = [0; 20];
        report[..8].copy_from_slice(&[0x0B, 0xFF, 0xBB, 2, 0, 0, 0, 73]);
        assert_eq!(stinger2_level(&report), Some(73));
        report[7] = 255;
        assert_eq!(stinger2_level(&report), None);
        report[7] = 0;
        assert_eq!(stinger2_level(&report), None);
        report[7] = 73;
        report[3] = 3;
        assert_eq!(stinger2_level(&report), None);
        assert_eq!(stinger2_level(&report[..7]), None);
    }

    #[test]
    fn stinger2_cooldown_caches_success_and_failure_and_clears_on_unplug() {
        let entry = stinger2_entry();
        let mut cache = Stinger2Cache::default();
        let start = Instant::now();
        assert_eq!(cache.poll(&entry, start, || Some(73)), Some(73));
        let devices = poll_hyperx(std::slice::from_ref(&entry), &mut cache);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].kind, DeviceKind::Headset);
        assert_eq!(devices[0].connection, ConnectionType::Wireless24G);
        assert_eq!(devices[0].percent, Some(73));
        assert_eq!(devices[0].status, ChargeStatus::Unknown);
        assert_eq!(
            cache.poll(&entry, start + Duration::from_secs(59), || panic!(
                "early query"
            )),
            Some(73)
        );
        assert_eq!(
            cache.poll(&entry, start + Duration::from_secs(60), || None),
            None
        );
        assert_eq!(
            cache.poll(&entry, start + Duration::from_secs(61), || panic!(
                "early retry"
            )),
            None
        );
        cache.retain_connected(&[]);
        assert_eq!(
            cache.poll(&entry, start + Duration::from_secs(62), || Some(72)),
            Some(72)
        );
    }

    #[test]
    fn parse_cloud2_wireless_reports() {
        let lvl = [0x06, 0xFF, 0xBB, 0x02, 0x00, 0x0E, 0xF0, 78, 0, 0];
        assert_eq!(parse_cloud2_level(&lvl), Some(78));

        let chg = [0x06, 0xFF, 0xBB, 0x03, 0x01, 0, 0, 0];
        assert_eq!(parse_cloud2_charging(&chg), Some(true));

        let dis = [0x06, 0xFF, 0xBB, 0x03, 0x00, 0, 0, 0];
        assert_eq!(parse_cloud2_charging(&dis), Some(false));
    }

    #[test]
    fn parse_cloud3s_and_alpha2_reports() {
        let c3_batt = [0x66, 0x89, 0x00, 0x00, 72];
        let c3_body = parse_cloud3_reply(&c3_batt, 0x89).unwrap();
        assert_eq!(c3_body[4], 72);

        let c3s_batt = [0x0C, 0x02, 0x03, 0x01, 0x00, 0x06, 84, 0x0F, 0xA0];
        assert_eq!(parse_cloud3s_reply(&c3s_batt, 0x06), Some(84));

        let a2_batt = [0x51, 0x02, 67, 0x01, 0x00, 0x00, 0x80, 0x0E];
        let body = parse_alpha2_reply(&a2_batt, 0x51, 0x02).unwrap();
        assert_eq!(body[2], 67);
        assert_eq!(body[3], 1);
    }

    #[test]
    fn parse_cloud_flight_voltage_and_charging() {
        // 3930 mV (0x0F5A) -> 82%
        let mut pkt = [0u8; 20];
        pkt[0] = 0x21;
        pkt[3] = 0x0F;
        pkt[4] = 0x5A;
        assert_eq!(
            parse_cloud_flight_packet(&pkt),
            Some((Some(82), ChargeStatus::Discharging))
        );

        // > 0x100B (4107 mV) -> Charging
        pkt[3] = 0x10;
        pkt[4] = 0x40;
        assert_eq!(
            parse_cloud_flight_packet(&pkt),
            Some((Some(99), ChargeStatus::Charging))
        );
    }
    #[test]
    fn cloud3s_06be_uses_the_64_byte_control_collection() {
        let mut dev = HidDeviceEntry {
            path: Vec::new(),
            path_str: "mi_03&col05".into(),
            vid: 0x03F0,
            pid: 0x06BE,
            usage_page: 0x01C0,
            usage: 1,
            input_len: 64,
            output_len: 64,
            feature_len: 0,
            product: "HyperX Cloud III S Wireless".into(),
            container_id: None,
        };
        assert!(KNOWN_HYPERX.iter().any(|spec| spec.vid == dev.vid
            && spec.pid == dev.pid
            && matches!(spec.proto, HyperXProto::Cloud3SWireless)));
        assert!(cloud3s_control_collection(&dev));
        for (page, usage, size) in [(0xFF13, 0x01, 62), (0xFFC0, 0x0202, 32)] {
            dev.usage_page = page;
            dev.usage = usage;
            dev.input_len = size;
            dev.output_len = size;
            assert!(!cloud3s_control_collection(&dev));
        }
    }

    #[test]
    fn cloud3s_retries_failed_or_offline_reads_but_not_live_values() {
        for initial in [None, Some(0xFF)] {
            let mut attempts = Vec::new();
            let value = cloud3s_retry(|retry| {
                attempts.push(retry);
                if retry { Some(74) } else { initial }
            });
            assert_eq!(attempts, [false, true]);
            assert_eq!(value, Some(74));
        }
        assert_eq!(
            cloud3s_retry(|retry| {
                assert!(!retry);
                Some(70)
            }),
            Some(70)
        );
        assert_eq!(cloud3s_retry(|retry| (!retry).then_some(0xFF)), Some(0xFF));
    }

    #[test]
    fn cloud3s_battery_does_not_depend_on_link_or_charge_status() {
        let mut calls = Vec::new();
        let battery = read_cloud3s_battery(|op| {
            calls.push(op);
            (op == CLOUD3S_BATTERY).then_some(68)
        });
        assert_eq!(calls, [CLOUD3S_BATTERY, CLOUD3S_CHARGE_STATE]);
        assert_eq!(battery, Some((Some(68), ChargeStatus::Unknown)));

        assert_eq!(
            read_cloud3s_battery(|op| (op == CLOUD3S_BATTERY).then_some(0xFF)),
            Some((None, ChargeStatus::Sleeping))
        );
    }

    #[test]
    fn cloud3s_recovers_battery_after_connected_startup_offline_reply() {
        for initial in [None, Some(0xFF)] {
            let mut replies = [
                (CLOUD3S_BATTERY, initial),
                (CLOUD3S_LINK_STATE, Some(2)),
                (CLOUD3S_BATTERY, Some(67)),
                (CLOUD3S_CHARGE_STATE, Some(0)),
            ]
            .into_iter();
            assert_eq!(
                read_cloud3s_battery(|op| {
                    let (expected, value) = replies.next().unwrap();
                    assert_eq!(op, expected);
                    value
                }),
                Some((Some(67), ChargeStatus::Discharging))
            );
            assert!(replies.next().is_none());
        }
    }

    #[test]
    fn cloud3s_connected_without_percent_is_unknown_but_unlinked_is_sleeping() {
        let mut calls = Vec::new();
        let reading = read_cloud3s_battery(|op| {
            calls.push(op);
            if op == CLOUD3S_LINK_STATE {
                Some(2)
            } else {
                Some(0xFF)
            }
        });
        assert_eq!(
            calls,
            [CLOUD3S_BATTERY, CLOUD3S_LINK_STATE, CLOUD3S_BATTERY]
        );
        assert_eq!(reading, Some((None, ChargeStatus::Unknown)));
        for link in [0, 1] {
            let mut calls = Vec::new();
            let reading = read_cloud3s_battery(|op| {
                calls.push(op);
                (op == CLOUD3S_LINK_STATE).then_some(link)
            });
            assert_eq!(calls, [CLOUD3S_BATTERY, CLOUD3S_LINK_STATE]);
            assert_eq!(reading, Some((None, ChargeStatus::Sleeping)));
        }
    }

    #[test]
    fn cloud3s_limits_recovery_to_one_additional_battery_request() {
        let mut telemetry = Cloud3sTelemetry::default();
        assert!(telemetry.can_retry(CLOUD3S_BATTERY));
        assert!(!telemetry.can_retry(CLOUD3S_LINK_STATE));
        assert!(!telemetry.can_retry(CLOUD3S_BATTERY));
        assert!(telemetry.can_retry(CLOUD3S_CHARGE_STATE));
    }

    #[test]
    fn cloud3s_reuses_late_battery_and_charge_reports_after_link_timeout() {
        let mut telemetry = Cloud3sTelemetry::default();
        let mut calls = Vec::new();
        let reading = read_cloud3s_battery(|op| {
            calls.push(op);
            if op == CLOUD3S_LINK_STATE {
                telemetry.observe(&[0x0D, 2, 3, 0, 1, 79]);
                telemetry.observe(&[0x0C, 2, 3, 1, 0, 0x48, 2]);
                return None;
            }
            telemetry.value(op)
        });
        assert_eq!(reading, Some((Some(79), ChargeStatus::Full)));
        assert_eq!(
            calls,
            [
                CLOUD3S_BATTERY,
                CLOUD3S_LINK_STATE,
                CLOUD3S_BATTERY,
                CLOUD3S_CHARGE_STATE
            ]
        );
        telemetry.observe(&[0x0D, 2, 3, 0, 1, 0xFF]);
        telemetry.observe(&[0x0C, 2, 3, 0, 0, 6, 1]);
        assert_eq!(telemetry.value(CLOUD3S_BATTERY), Some(79));
        assert_eq!(telemetry.value(CLOUD3S_LINK_STATE), None);
    }

    #[test]
    fn cloud3s_link_query_only_accepts_supported_get_reply() {
        assert_eq!(
            cloud3s_value(&[0x0C, 2, 3, 1, 0, 2, 2], CLOUD3S_LINK_STATE),
            Some(2)
        );
        assert_eq!(
            cloud3s_value(&[0x0D, 2, 3, 0, 12, 1], CLOUD3S_LINK_STATE),
            None
        );
        assert_eq!(
            cloud3s_value(&[0x0C, 2, 3, 0, 0, 2, 2], CLOUD3S_LINK_STATE),
            None
        );
        assert_eq!(
            cloud3s_value(&[0x0C, 2, 3, 1, 0, 6, 68], CLOUD3S_LINK_STATE),
            None
        );
        let mut values = [0xFF, 67, 2].into_iter();
        assert_eq!(
            cloud3s_read_value(CLOUD3S_LINK_STATE, || values.next()),
            Some(2)
        );
    }

    #[test]
    fn cloud3s_reads_matching_battery_notifications_among_other_reports() {
        assert_eq!(
            cloud3s_value(&[0x0C, 2, 3, 1, 0, 6, 68], CLOUD3S_BATTERY),
            Some(68)
        );
        assert_eq!(
            cloud3s_value(&[0x0D, 2, 3, 0, 1, 68], CLOUD3S_BATTERY),
            Some(68)
        );
        assert_eq!(
            cloud3s_value(&[0x0D, 2, 3, 0, 0x0A, 1], CLOUD3S_BATTERY),
            None
        );
        assert_eq!(cloud3s_value(&[0x0D, 2, 3, 0, 1], CLOUD3S_BATTERY), None);
    }

    #[test]
    fn unavailable_charge_telemetry_does_not_imply_discharging() {
        let reading = read_cloud3s_battery(|op| (op == CLOUD3S_BATTERY).then_some(8));
        assert_eq!(reading, Some((Some(8), ChargeStatus::Unknown)));
    }

    #[test]
    fn cloud3s_prefers_current_percentage_over_an_earlier_offline_report() {
        let mut incoming = [0xFF, 232, 69].into_iter();
        assert_eq!(
            cloud3s_read_value(CLOUD3S_BATTERY, || incoming.next()),
            Some(69)
        );
        let mut offline = [0xFF].into_iter();
        assert_eq!(
            cloud3s_read_value(CLOUD3S_BATTERY, || offline.next()),
            Some(0xFF)
        );
        let mut charging_events = [0xFF, 2].into_iter();
        assert_eq!(
            cloud3s_read_value(CLOUD3S_CHARGE_STATE, || charging_events.next()),
            Some(2)
        );
        assert_eq!(
            read_cloud3s_battery(|_| None),
            Some((None, ChargeStatus::Unknown))
        );
    }

    #[test]
    fn cloud3_wireless_pids_match_ff13_collection() {
        for pid in [0x05B7, 0x0FCC, 0x0C9D] {
            assert!(
                KNOWN_HYPERX.iter().any(|s| s.vid == HP_HYPERX_VID
                    && s.pid == pid
                    && matches!(s.proto, HyperXProto::Cloud3Wireless)),
                "missing Cloud III Wireless PID 0x{pid:04X}"
            );
        }
        let dev = HidDeviceEntry {
            path: Vec::new(),
            path_str: "mi_03&col01".into(),
            vid: HP_HYPERX_VID,
            pid: 0x0FCC,
            usage_page: 0xFF13,
            usage: 0x0001,
            input_len: 62,
            output_len: 62,
            feature_len: 0,
            product: "HyperX Cloud III Wireless".into(),
            container_id: None,
        };
        assert!(cloud3_collection(&dev));
        for (page, usage, size) in [(0x000B, 0x0005, 2), (0x000C, 0x0001, 2)] {
            assert!(!cloud3_collection(&HidDeviceEntry {
                usage_page: page,
                usage,
                input_len: size,
                output_len: if page == 0x000B { size } else { 0 },
                ..dev.clone()
            }));
        }
    }

    #[test]
    fn parse_cloud3_charging_handles_both_byte_offsets() {
        assert_eq!(
            parse_cloud3_charging(&[0x66, 0x8A, 0, 0, 0]),
            ChargeStatus::Discharging
        );
        assert_eq!(
            parse_cloud3_charging(&[0x66, 0x8A, 1, 0, 0]),
            ChargeStatus::Charging
        );
        assert_eq!(
            parse_cloud3_charging(&[0x66, 0x8A, 2, 0, 0]),
            ChargeStatus::Full
        );
        assert_eq!(
            parse_cloud3_charging(&[0x66, 0x8A, 0, 0, 1]),
            ChargeStatus::Charging
        );
        assert_eq!(
            parse_cloud3_charging(&[0x66, 0x8A, 0, 0, 2]),
            ChargeStatus::Full
        );
    }
}
