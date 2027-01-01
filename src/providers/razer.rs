use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle, physical_id_hash};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

#[path = "blackshark_v3.rs"]
mod blackshark_v3;
const RAZER_VID: u16 = 0x1532;
const VIPER_V3_PRO_USB: u16 = 0x00C0;
const VIPER_V3_PRO_RECEIVER: u16 = 0x00C1;
const VIPER_USB_ID: &str = "razer:00c0@";
const VIPER_RECEIVER_ID: &str = "razer:00c1@";

const BLACKSHARK_V3_X_RECEIVER: u16 = 0x057D;
const BLACKSHARK_V3_X_USB: u16 = 0x057C;

const BARRACUDA_V2_PRO_RECEIVER: u16 = 0x0592;
const BARRACUDA_V2_PRO_USB: u16 = 0x0593;
const PROTOCOL40_REPORT_ID: u8 = 0x02;
const PROTOCOL40_TX: u8 = 0x60;
const PROTOCOL40_REPORT_LEN: usize = 64;

fn is_barracuda_v2_pro(entry: &HidDeviceEntry) -> bool {
    entry.vid == RAZER_VID
        && matches!(entry.pid, BARRACUDA_V2_PRO_RECEIVER | BARRACUDA_V2_PRO_USB)
        && matches!(entry.usage_page, 0xFF14 | 0xFF00 | 0xFF82)
        && entry.usage == 0x0001
        && entry.input_len == PROTOCOL40_REPORT_LEN as u16
        && entry.output_len == PROTOCOL40_REPORT_LEN as u16
}

fn protocol40_request(tx: u8, size: u8, class: u8, command: u8) -> [u8; PROTOCOL40_REPORT_LEN] {
    let mut f = [0u8; PROTOCOL40_REPORT_LEN];
    f[0] = PROTOCOL40_REPORT_ID;
    f[1] = 0x00;
    f[2] = tx;
    f[6] = size;
    f[7] = class;
    f[8] = command;
    f[62] = f[3..62].iter().fold(0u8, |crc, &b| crc ^ b);
    f
}

fn protocol40_reply(frame: &[u8], tx: u8, class: u8, command: u8) -> Option<Result<(u8, u8), u8>> {
    if frame.len() < 63
        || frame[0] != PROTOCOL40_REPORT_ID
        || frame[2] != tx
        || frame[7] != class
        || frame[8] != command
    {
        return None;
    }
    if frame[1] != 0x02 {
        return Some(Err(frame[1]));
    }
    let xor_3 = frame[3..62].iter().fold(0u8, |acc, &b| acc ^ b);
    let xor_0 = frame[0..62].iter().fold(0u8, |acc, &b| acc ^ b);
    if frame[62] != xor_3 && frame[62] != xor_0 {
        return None;
    }
    Some(Ok((frame[9], frame[10])))
}

fn protocol40_battery_percent(raw: u8) -> Option<u8> {
    (1..=100).contains(&raw).then_some(raw)
}

fn protocol40_charge_status(percent: u8, charging_raw: Option<u8>) -> ChargeStatus {
    match charging_raw {
        Some(1 | 4 | 5) => {
            if percent >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        Some(2) => {
            if percent >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Discharging
            }
        }
        Some(0) => ChargeStatus::Discharging,
        _ => ChargeStatus::Unknown,
    }
}

fn poll_barracuda_v2_pro(dev: &HidDeviceEntry) -> Option<DeviceBattery> {
    if !is_barracuda_v2_pro(dev) {
        return None;
    }
    let connection = if dev.pid == BARRACUDA_V2_PRO_USB {
        ConnectionType::Usb
    } else {
        ConnectionType::Wireless24G
    };
    let build_device = |percent: Option<u8>, status: ChargeStatus| DeviceBattery {
        id: dev.stable_id(format!("razer:{:04x}", dev.pid)),
        name: "Razer Barracuda V2 Pro".into(),
        kind: DeviceKind::Headset,
        connection,
        percent,
        status,
        container_id: dev.container_id.clone(),
        eta_minutes: None,
        since_charge_mins: None,
        battery_parts: None,
        history_points: Vec::new(),
        last_seen: Instant::now(),
    };

    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();
    let mut rbuf = [0u8; PROTOCOL40_REPORT_LEN];

    type Protocol40Reply = Option<Result<(u8, u8), u8>>;
    let mut query_once =
        |size: u8, class: u8, cmd: u8, timeout_ms: u64| -> (Protocol40Reply, Vec<String>) {
            let req = protocol40_request(PROTOCOL40_TX, size, class, cmd);
            let mut unexpected = Vec::new();
            if !handle.write_overlapped(&req, 300) {
                return (None, unexpected);
            }
            let deadline = Instant::now() + Duration::from_millis(timeout_ms);
            while Instant::now() < deadline && !crate::hid_util::poll_stopped() {
                let rem = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(u128::from(timeout_ms)) as u32;
                let Some(n) = handle.read_overlapped(&mut rbuf, rem.max(1)) else {
                    break;
                };
                if let Some(reply) = protocol40_reply(&rbuf[..n], PROTOCOL40_TX, class, cmd) {
                    match reply {
                        Ok(pair) => return (Some(Ok(pair)), unexpected),
                        Err(0x01) => {
                            if unexpected.len() < 2 {
                                unexpected.push(fmt_hex_prefix(&rbuf[..n], 16));
                            }
                            continue;
                        }
                        Err(status) => {
                            if unexpected.len() < 2 {
                                unexpected.push(fmt_hex_prefix(&rbuf[..n], 16));
                            }
                            return (Some(Err(status)), unexpected);
                        }
                    }
                }
                if unexpected.len() < 2 {
                    unexpected.push(fmt_hex_prefix(&rbuf[..n], 16));
                }
            }
            (None, unexpected)
        };

    // Optional wake/connect command (rzDevice40Headset.connectDevice).
    let (conn_res, conn_rx) = query_once(0, 0x00, 0x87, 300);
    let _ = crate::hid_util::sleep_for_poll(20);

    // Battery query (class 0x07, cmd 0x80).
    let (mut batt_res, mut batt_rx) = query_once(0, 0x07, 0x80, 600);
    if matches!(batt_res, None | Some(Err(0x01))) && crate::hid_util::sleep_for_poll(80) {
        let (retry_res, retry_rx) = query_once(0, 0x07, 0x80, 600);
        batt_res = retry_res;
        if batt_rx.is_empty() {
            batt_rx = retry_rx;
        }
    }

    if let Some(Ok((b9, b10))) = batt_res
        && let Some(pct) = protocol40_battery_percent(b10)
    {
        let (chg_res, _chg_rx) = query_once(2, 0x07, 0x84, 600);
        let chg_raw = match chg_res {
            Some(Ok((_, c))) => Some(c),
            _ => None,
        };
        crate::diagnostics::protocol_result(&dev.path, || {
            format!("BarracudaV2Pro batt={pct}% raw=[{b9:02X} {b10:02X}] chg={chg_raw:?}")
        });
        return Some(build_device(
            Some(pct),
            protocol40_charge_status(pct, chg_raw),
        ));
    }

    crate::diagnostics::protocol_result(&dev.path, || {
        format!(
            "BarracudaV2Pro conn={conn_res:?} conn_rx=[{}] batt={batt_res:?} batt_rx=[{}]",
            conn_rx.join(" | "),
            batt_rx.join(" | ")
        )
    });

    if dev.pid == BARRACUDA_V2_PRO_RECEIVER {
        Some(build_device(None, ChargeStatus::Disconnected))
    } else {
        None
    }
}

struct RazerReport02Spec {
    pid: u16,
    name: &'static str,
    connection: ConnectionType,
    allow_ff00: bool,
    counting_seq: bool,
    strict_chroma: bool,
    cable_charges: bool,
}

const RAZER_REPORT02_SPECS: &[RazerReport02Spec] = &[
    RazerReport02Spec {
        pid: 0x0565,
        name: "Razer BlackShark V2 HyperSpeed",
        connection: ConnectionType::Wireless24G,
        allow_ff00: true,
        counting_seq: true,
        strict_chroma: false,
        cable_charges: false,
    },
    RazerReport02Spec {
        pid: 0x056E,
        name: "Razer BlackShark V2 HyperSpeed",
        connection: ConnectionType::Usb,
        allow_ff00: true,
        counting_seq: true,
        strict_chroma: false,
        cable_charges: false,
    },
    RazerReport02Spec {
        pid: 0x0574,
        name: "Razer Barracuda X Chroma",
        connection: ConnectionType::Wireless24G,
        allow_ff00: false,
        counting_seq: false,
        strict_chroma: true,
        cable_charges: false,
    },
    RazerReport02Spec {
        pid: 0x056C,
        name: "Razer Kraken V4",
        connection: ConnectionType::Wireless24G,
        allow_ff00: false,
        counting_seq: false,
        strict_chroma: false,
        cable_charges: false,
    },
    RazerReport02Spec {
        pid: 0x0568,
        name: "Razer Kraken V4 Pro",
        connection: ConnectionType::Wireless24G,
        allow_ff00: true,
        counting_seq: false,
        strict_chroma: false,
        cable_charges: false,
    },
    RazerReport02Spec {
        pid: 0x0567,
        name: "Razer Kraken V4 Pro",
        connection: ConnectionType::Usb,
        allow_ff00: true,
        counting_seq: false,
        strict_chroma: false,
        cable_charges: true,
    },
    RazerReport02Spec {
        pid: 0x0588,
        name: "Razer Kraken Kitty V3 Pro",
        connection: ConnectionType::Wireless24G,
        allow_ff00: false,
        counting_seq: false,
        strict_chroma: false,
        cable_charges: false,
    },
    RazerReport02Spec {
        pid: 0x0587,
        name: "Razer Kraken Kitty V3 Pro",
        connection: ConnectionType::Usb,
        allow_ff00: false,
        counting_seq: false,
        strict_chroma: false,
        cable_charges: false,
    },
];

const RAZER_R02_ROUTE_HEADSET: u8 = 0x80;
const RAZER_R02_ROUTE_DIRECT: u8 = 0x00;
const RAZER_R02_CMD_BATTERY: u8 = 0x21;
const RAZER_R02_CMD_CHARGING: u8 = 0x2A;
static RAZER_R02_SEQ: AtomicU8 = AtomicU8::new(0);

fn next_razer_r02_tx(counting: bool) -> u8 {
    if counting {
        0x60 | (RAZER_R02_SEQ.fetch_add(1, Ordering::Relaxed) & 0x1F)
    } else {
        0x60
    }
}

fn find_razer_report02_spec(entry: &HidDeviceEntry) -> Option<&'static RazerReport02Spec> {
    if entry.vid != RAZER_VID
        || entry.usage != 0x0001
        || entry.input_len != 64
        || entry.output_len != 64
    {
        return None;
    }
    let spec = RAZER_REPORT02_SPECS.iter().find(|s| s.pid == entry.pid)?;
    let page_ok = entry.usage_page == 0xFF14 || (spec.allow_ff00 && entry.usage_page == 0xFF00);
    page_ok.then_some(spec)
}

fn razer_report02_request(tx: u8, route: u8, cmd: u8) -> [u8; 64] {
    let mut f = [0u8; 64];
    f[0] = 0x02;
    f[2] = tx;
    f[6] = 0x04;
    f[9] = route;
    f[10] = cmd;
    f[62] = f[0..62].iter().fold(0u8, |crc, &b| crc ^ b);
    f
}

fn razer_report02_reply(
    frame: &[u8],
    tx: u8,
    route: u8,
    cmd: u8,
    strict_chroma: bool,
) -> Option<Result<u8, u8>> {
    if frame.len() < 64
        || frame[0] != 0x02
        || frame[2] != tx
        || frame[10] != cmd
        || frame[11] != 0x01
    {
        return None;
    }
    let route_ok = frame[9] == route
        || (route == RAZER_R02_ROUTE_DIRECT && frame[9] == RAZER_R02_ROUTE_HEADSET);
    if !route_ok {
        return None;
    }
    let xor_1 = frame[1..62].iter().fold(0u8, |acc, &b| acc ^ b);
    let xor_0 = xor_1 ^ frame[0];
    if frame[62] != xor_1 && frame[62] != xor_0 {
        return None;
    }
    if frame[1] != 0x02 {
        return Some(Err(frame[1]));
    }
    if strict_chroma {
        if frame[3] != 0
            || frame[4] != 0
            || frame[5] != 0
            || frame[6] != 0x05
            || frame[7] != 0
            || frame[8] != 0x80
            || frame[9] != 0x80
            || frame[12] != 0x01
        {
            return None;
        }
    } else if frame[12] < 1 || frame[6].checked_sub(4) != Some(frame[12]) {
        return None;
    }
    Some(Ok(frame[13]))
}

fn razer_report02_status(percent: u8, charging: Option<u8>, cable_charges: bool) -> ChargeStatus {
    match charging {
        Some(c) if c != 0 && c != 0xFF => {
            if percent >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        Some(0) => ChargeStatus::Discharging,
        None if cable_charges => {
            if percent >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        _ => ChargeStatus::Unknown,
    }
}

fn poll_razer_report02(dev: &HidDeviceEntry, spec: &RazerReport02Spec) -> Option<DeviceBattery> {
    let build_device = |percent: Option<u8>, status: ChargeStatus| DeviceBattery {
        id: dev.stable_id(format!("razer:{:04x}", dev.pid)),
        name: spec.name.into(),
        kind: DeviceKind::Headset,
        connection: spec.connection,
        percent,
        status,
        container_id: dev.container_id.clone(),
        eta_minutes: None,
        since_charge_mins: None,
        battery_parts: None,
        history_points: Vec::new(),
        last_seen: Instant::now(),
    };

    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();
    let route = if spec.connection == ConnectionType::Usb {
        RAZER_R02_ROUTE_DIRECT
    } else {
        RAZER_R02_ROUTE_HEADSET
    };
    let mut rbuf = [0u8; 64];

    let mut query = |cmd: u8| -> (Option<Result<u8, u8>>, Vec<String>) {
        let mut unexpected = Vec::new();
        for attempt in 0..2 {
            if crate::hid_util::poll_stopped() {
                break;
            }
            if attempt > 0 && !crate::hid_util::sleep_for_poll(50) {
                break;
            }
            let tx = next_razer_r02_tx(spec.counting_seq);
            let req = razer_report02_request(tx, route, cmd);
            if !handle.write_overlapped(&req, 300) {
                return (None, unexpected);
            }
            let deadline = Instant::now() + Duration::from_millis(650);
            let mut retry_busy = false;
            while Instant::now() < deadline && !crate::hid_util::poll_stopped() {
                let rem = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(650) as u32;
                let Some(n) = handle.read_overlapped(&mut rbuf, rem.max(1)) else {
                    break;
                };
                if let Some(res) =
                    razer_report02_reply(&rbuf[..n], tx, route, cmd, spec.strict_chroma)
                {
                    match res {
                        Ok(val) => return (Some(Ok(val)), unexpected),
                        Err(0x01 | 0x03) => {
                            if unexpected.len() < 2 {
                                unexpected.push(fmt_hex_prefix(&rbuf[..n], 16));
                            }
                            retry_busy = true;
                            break;
                        }
                        Err(st) => {
                            if unexpected.len() < 2 {
                                unexpected.push(fmt_hex_prefix(&rbuf[..n], 16));
                            }
                            return (Some(Err(st)), unexpected);
                        }
                    }
                }
                if unexpected.len() < 2 {
                    unexpected.push(fmt_hex_prefix(&rbuf[..n], 16));
                }
            }
            if !retry_busy {
                return (None, unexpected);
            }
        }
        (None, unexpected)
    };

    let (batt_res, batt_rx) = query(RAZER_R02_CMD_BATTERY);
    if let Some(Ok(pct)) = batt_res
        && pct <= 100
    {
        let (chg_res, _chg_rx) = query(RAZER_R02_CMD_CHARGING);
        let chg = match chg_res {
            Some(Ok(c)) => Some(c),
            _ => None,
        };
        crate::diagnostics::protocol_result(&dev.path, || {
            format!("RazerReport02 {:04X} batt={pct}% chg={chg:?}", dev.pid)
        });
        return Some(build_device(
            Some(pct),
            razer_report02_status(pct, chg, spec.cable_charges),
        ));
    }

    crate::diagnostics::protocol_result(&dev.path, || {
        format!(
            "RazerReport02 {:04X} batt={batt_res:?} rx=[{}]",
            dev.pid,
            batt_rx.join(" | ")
        )
    });

    if spec.connection == ConnectionType::Wireless24G {
        Some(build_device(None, ChargeStatus::Disconnected))
    } else {
        None
    }
}

pub(super) const BARRACUDA_X_2022_YS_TECH: u16 = 0x0550;
pub(super) const BARRACUDA_X_2022_MACRONIX: u16 = 0x0552;
pub(super) const BARRACUDA_REPORT_ID_MACRONIX: u8 = 0x01;
pub(super) const BARRACUDA_REPORT_ID_YS_TECH: u8 = 0x02;
pub(super) const BARRACUDA_REPORT_LEN: usize = 64;
const BARRACUDA_CMD_BATTERY: u8 = 0x21;
const BARRACUDA_CMD_CABLE: u8 = 0x2A;
const BARRACUDA_CMD_VOLTAGE: u8 = 0x31;
const BARRACUDA_CMD_SET_ROUTE: u8 = 0xE1;

pub(super) fn is_barracuda_x_2022(entry: &HidDeviceEntry) -> bool {
    entry.vid == RAZER_VID
        && matches!(
            entry.pid,
            BARRACUDA_X_2022_YS_TECH | BARRACUDA_X_2022_MACRONIX
        )
        && entry.usage_page == 0xFF00
        && entry.input_len >= BARRACUDA_REPORT_LEN as u16
        && entry.output_len >= BARRACUDA_REPORT_LEN as u16
}
const BARRACUDA_MV_CURVE: [u16; 11] = [
    3300, 3680, 3750, 3790, 3830, 3870, 3910, 3960, 4020, 4080, 4150,
];

static BARRACUDA_SEQ: AtomicU8 = AtomicU8::new(0);

fn next_barracuda_seq() -> u8 {
    BARRACUDA_SEQ.fetch_add(1, Ordering::Relaxed) % 127 + 1
}

// Airoha RACE over HID bridge protocol for Razer Barracuda X (2022):
// - YS-Tech bridge (1532:0550, report ID 0x02) with CRC-16/XMODEM and GetInputReport ack ('O'/'F').
// - Macronix bridge (1532:0552, report ID 0x01) with [01 40] app-mode handshake, no CRC.
fn crc16_xmodem(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

pub(super) fn barracuda_chunk(report: &[u8], report_id: u8) -> &[u8] {
    if report_id == BARRACUDA_REPORT_ID_YS_TECH
        && report.len() >= 2
        && report[0] == BARRACUDA_REPORT_ID_YS_TECH
    {
        let n = usize::from(report[1]).min(report.len() - 2);
        &report[2..2 + n]
    } else if report_id == BARRACUDA_REPORT_ID_MACRONIX
        && report.len() >= 3
        && report[0] == BARRACUDA_REPORT_ID_MACRONIX
        && report[1] == 0x80
    {
        let n = usize::from(report[2]).min(report.len() - 3);
        &report[3..3 + n]
    } else {
        &[]
    }
}

#[derive(Default)]
pub(super) struct BarracudaFrames {
    buf: Vec<u8>,
}

impl BarracudaFrames {
    pub(super) fn feed(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            let Some(start) = self.buf.windows(2).position(|w| w == [0x50, 0x49]) else {
                let keep_prefix = self.buf.last() == Some(&0x50);
                self.buf.clear();
                if keep_prefix {
                    self.buf.push(0x50);
                }
                break;
            };
            if start > 0 {
                self.buf.drain(..start);
            }
            if self.buf.len() < 10 {
                break;
            }
            let payload_len = usize::from(self.buf[8]) | (usize::from(self.buf[9]) << 8);
            if payload_len > 512 {
                self.buf.drain(..1);
                continue;
            }
            let total = 10 + payload_len;
            if self.buf.len() < total {
                break;
            }
            out.push(self.buf[..total].to_vec());
            self.buf.drain(..total);
        }
        out
    }
}

fn fmt_hex_prefix(data: &[u8], max_bytes: usize) -> String {
    let n = data.len().min(max_bytes);
    let mut s = String::with_capacity(n * 3);
    for (i, b) in data[..n].iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02X}");
    }
    s
}

fn barracuda_mv_to_percent(mv: u16) -> Option<u8> {
    if !(2500..=4500).contains(&mv) {
        return None;
    }
    if mv <= BARRACUDA_MV_CURVE[0] {
        return Some(0);
    }
    for i in 1..BARRACUDA_MV_CURVE.len() {
        if mv < BARRACUDA_MV_CURVE[i] {
            let lo = u32::from(BARRACUDA_MV_CURVE[i - 1]);
            let hi = u32::from(BARRACUDA_MV_CURVE[i]);
            let pct = ((i - 1) as u32) * 10 + (u32::from(mv) - lo) * 10 / (hi - lo);
            return Some(pct.min(100) as u8);
        }
    }
    Some(100)
}

fn barracuda_parse_voltage_mv(frame: &[u8], seq: u8) -> Option<u16> {
    if frame.len() < 15
        || frame[2] != 0x01
        || frame[10] != 0x06
        || frame[11] != (0x80 | seq)
        || frame[12] != 0x00
    {
        return None;
    }
    let mv = u16::from_le_bytes([frame[13], frame[14]]);
    (2500..=4500).contains(&mv).then_some(mv)
}

fn barracuda_is_ack(frame: &[u8], family: u8, seq: u8) -> Option<u8> {
    if frame.len() < 13 || frame[2] != 0x01 || frame[10] != family || frame[11] != (0x80 | seq) {
        return None;
    }
    Some(frame[12])
}

pub(super) fn barracuda_parse_link_reply(frame: &[u8], cmd: u8) -> Option<u8> {
    if frame.len() < 12 || frame[2] != 0x0E || frame[8] != 2 || frame[9] != 0 || frame[10] != cmd {
        return None;
    }
    Some(frame[11])
}

fn barracuda_build_report_with_crc(
    report_id: u8,
    out_len: usize,
    payload: &[u8],
    with_crc: bool,
) -> Option<Vec<u8>> {
    let len = out_len.max(BARRACUDA_REPORT_LEN);
    let mut frame = vec![0u8; len];
    if with_crc {
        if 5 + payload.len() > BARRACUDA_REPORT_LEN || payload.len() > usize::from(u8::MAX) {
            return None;
        }
        frame[0] = report_id;
        frame[1] = 0x80;
        frame[2] = payload.len() as u8;
        frame[5..5 + payload.len()].copy_from_slice(payload);
        let crc = crc16_xmodem(&frame[..BARRACUDA_REPORT_LEN]);
        frame[3] = (crc & 0xFF) as u8;
        frame[4] = (crc >> 8) as u8;
    } else {
        if 3 + payload.len() > len || payload.len() > usize::from(u8::MAX) {
            return None;
        }
        frame[0] = report_id;
        frame[1] = 0x80;
        frame[2] = payload.len() as u8;
        frame[3..3 + payload.len()].copy_from_slice(payload);
    }
    Some(frame)
}

#[cfg(test)]
fn barracuda_build_report(report_id: u8, out_len: usize, payload: &[u8]) -> Option<Vec<u8>> {
    barracuda_build_report_with_crc(
        report_id,
        out_len,
        payload,
        report_id == BARRACUDA_REPORT_ID_YS_TECH,
    )
}

fn barracuda_parse_get_value(frame: &[u8], cmd: u8) -> Option<u8> {
    if frame.len() < 14
        || frame[2] != 0x08
        || frame[10] != cmd
        || (frame[11] != 0x01 && frame[11] != 0x02)
        || frame[12] < 1
        || frame.len() < 13 + usize::from(frame[12])
    {
        return None;
    }
    Some(frame[13])
}

fn barracuda_status_from(
    percent: Option<u8>,
    charging: Option<bool>,
    volt_mv: Option<u16>,
) -> ChargeStatus {
    match charging {
        Some(true) if percent == Some(100) => ChargeStatus::Full,
        Some(true) => ChargeStatus::Charging,
        Some(false) => ChargeStatus::Discharging,
        None if volt_mv.is_some_and(|mv| mv >= 4180) => ChargeStatus::Charging,
        None => ChargeStatus::Unknown,
    }
}

fn poll_barracuda_x_2022(
    dev: &HidDeviceEntry,
    stream: Option<&super::wake_events::BarracudaStream>,
) -> Option<DeviceBattery> {
    if !is_barracuda_x_2022(dev) {
        return None;
    }

    let build_device = |percent: Option<u8>, status: ChargeStatus| DeviceBattery {
        id: dev.stable_id(format!("razer:{:04x}", dev.pid)),
        name: "Razer Barracuda X (2022)".into(),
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

    // Fast passive path: trust live listener events without timer expiry so a
    // dongle that emits unsolicited reports never gets overwritten with Disconnected.
    if let Some(st) = stream {
        let snap = st.snapshot();
        if snap.linked == Some(false) {
            crate::diagnostics::listener_result(&dev.path, || {
                "Barracuda listener: unlinked (0x20=0)".into()
            });
            return Some(build_device(None, ChargeStatus::Disconnected));
        }
        if snap.linked == Some(true) && !snap.needs_refresh {
            if snap.passive {
                crate::diagnostics::listener_result(&dev.path, || {
                    format!(
                        "Barracuda listener (passive): {:?}% charging={:?}",
                        snap.percent, snap.charging
                    )
                });
                return Some(build_device(
                    snap.percent,
                    barracuda_status_from(snap.percent, snap.charging, None),
                ));
            }
            if snap.percent.is_some()
                && snap
                    .updated_at
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(360))
            {
                crate::diagnostics::listener_result(&dev.path, || {
                    format!(
                        "Barracuda listener: {:?}% charging={:?}",
                        snap.percent, snap.charging
                    )
                });
                return Some(build_device(
                    snap.percent,
                    barracuda_status_from(snap.percent, snap.charging, None),
                ));
            }
        }
        if snap.needs_refresh {
            st.clear_refresh();
        }
    }

    let handle = HidHandle::open_rw_overlapped(&dev.path)?;

    let report_id = if dev.pid == BARRACUDA_X_2022_MACRONIX {
        BARRACUDA_REPORT_ID_MACRONIX
    } else {
        BARRACUDA_REPORT_ID_YS_TECH
    };
    if report_id == BARRACUDA_REPORT_ID_YS_TECH {
        handle.flush_queue();
    }
    let out_len = dev.output_len as usize;
    let in_len = dev.input_len as usize;
    let mut frames = BarracudaFrames::default();
    let mut rbuf = vec![0u8; in_len];

    // Macronix app-mode handshake (try twice, missing reply is non-fatal).
    if report_id == BARRACUDA_REPORT_ID_MACRONIX {
        let mut hs = vec![0u8; out_len.max(BARRACUDA_REPORT_LEN)];
        hs[0] = BARRACUDA_REPORT_ID_MACRONIX;
        hs[1] = 0x40;
        let mut hs_reply: Option<String> = None;
        let mut hs_ok = false;
        for _ in 0..2 {
            if crate::hid_util::poll_stopped() {
                break;
            }
            let _ = handle.write_overlapped(&hs, 300);
            let deadline = Instant::now() + Duration::from_millis(300);
            while Instant::now() < deadline && !crate::hid_util::poll_stopped() {
                let rem = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(300) as u32;
                let Some(n) = handle.read_overlapped(&mut rbuf, rem.max(1)) else {
                    break;
                };
                hs_reply = Some(fmt_hex_prefix(&rbuf[..n], 8));
                if n >= 4 && rbuf[0] == BARRACUDA_REPORT_ID_MACRONIX && rbuf[1] == 0x40 {
                    hs_ok = true;
                    break;
                }
            }
            if hs_ok {
                break;
            }
        }
        crate::diagnostics::protocol_result(&dev.path, || {
            format!("Barracuda hs={}", hs_reply.as_deref().unwrap_or("timeout"))
        });
        let _ = crate::hid_util::sleep_for_poll(20);
    }

    let send_cmd = |use_crc: bool, payload: &[u8]| -> bool {
        let Some(frame) = barracuda_build_report_with_crc(report_id, out_len, payload, use_crc)
        else {
            return false;
        };
        if !use_crc {
            return handle.write_overlapped(&frame, 300);
        }
        let mut ack = vec![0u8; in_len];
        for attempt in 0..5 {
            if crate::hid_util::poll_stopped() {
                return false;
            }
            if attempt > 0 && !crate::hid_util::sleep_for_poll(50) {
                return false;
            }
            if !handle.write_overlapped(&frame, 300) {
                return false;
            }
            ack.fill(0);
            ack[0] = report_id;
            if !handle.get_input_report(&mut ack) {
                return false;
            }
            match ack.get(1).copied() {
                Some(b'O') => return true,
                Some(b'F') => continue,
                _ => return false,
            }
        }
        false
    };

    let mut exchange = |use_crc: bool,
                        group: u8,
                        body: &[u8],
                        timeout_ms: u64,
                        matcher: &dyn Fn(&[u8], u8) -> bool|
     -> (Option<Vec<u8>>, u8, Vec<String>, bool) {
        let seq = next_barracuda_seq();
        let mut payload = Vec::with_capacity(4 + body.len());
        payload.extend_from_slice(&[0x50, 0x41, group, seq]);
        payload.extend_from_slice(body);
        if !send_cmd(use_crc, &payload) {
            return (None, seq, Vec::new(), false);
        }
        let mut unexpected = Vec::new();
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline && !crate::hid_util::poll_stopped() {
            let rem = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(1000) as u32;
            let read_started = Instant::now();
            let Some(n) = handle.read_overlapped(&mut rbuf, rem.max(1)) else {
                if read_started.elapsed() < Duration::from_millis(15) {
                    break;
                }
                continue;
            };
            if n >= 3 && rbuf[0] == report_id && rbuf[1] == 0xFE {
                if unexpected.len() < 2 {
                    unexpected.push(fmt_hex_prefix(&rbuf[..n], 16));
                }
                return (None, seq, unexpected, true);
            }
            let chunk = barracuda_chunk(&rbuf[..n], report_id);
            let mut matched = None;
            for f in frames.feed(chunk) {
                if f.len() >= 12 && matcher(&f, seq) {
                    matched = Some(f);
                    break;
                }
            }
            if matched.is_some() {
                return (matched, seq, unexpected, false);
            }
            if unexpected.len() < 2 {
                unexpected.push(fmt_hex_prefix(&rbuf[..n], 16));
            }
        }
        (None, seq, unexpected, false)
    };

    // Only YS-Tech (0x0550) uses CRC-16/XMODEM framing; Macronix (0x0552) is plain 01 80.
    let use_crc = report_id == BARRACUDA_REPORT_ID_YS_TECH;
    let route_timeout_ms = if use_crc { 800 } else { 600 };
    let (mut remote_reply, mut remote_seq, _, mut bridge_error) = exchange(
        use_crc,
        0x0E,
        &[0x02, BARRACUDA_CMD_SET_ROUTE, 0x01],
        route_timeout_ms,
        &|f, seq| {
            barracuda_is_ack(f, 0x0E, seq) == Some(0)
                || barracuda_parse_link_reply(f, BARRACUDA_CMD_SET_ROUTE) == Some(1)
        },
    );
    if !use_crc && bridge_error && crate::hid_util::sleep_for_poll(50) {
        let (retry_reply, retry_seq, _, retry_be) = exchange(
            use_crc,
            0x0E,
            &[0x02, BARRACUDA_CMD_SET_ROUTE, 0x01],
            route_timeout_ms,
            &|f, seq| {
                barracuda_is_ack(f, 0x0E, seq) == Some(0)
                    || barracuda_parse_link_reply(f, BARRACUDA_CMD_SET_ROUTE) == Some(1)
            },
        );
        remote_reply = retry_reply;
        remote_seq = retry_seq;
        bridge_error = retry_be;
    }
    let remote_acked = remote_reply.as_deref().is_some_and(|f| {
        barracuda_is_ack(f, 0x0E, remote_seq) == Some(0)
            || barracuda_parse_link_reply(f, BARRACUDA_CMD_SET_ROUTE) == Some(1)
    });

    if use_crc && !remote_acked {
        return Some(build_device(None, ChargeStatus::Disconnected));
    }
    if !remote_acked && !bridge_error {
        // Some Macronix firmware does not ACK E1 01; wait briefly and still try direct reads.
        let _ = crate::hid_util::sleep_for_poll(50);
    }

    let mut pct: Option<u8> = None;
    let mut volt_mv: Option<u16> = None;
    let mut cable: Option<u8> = None;

    if !bridge_error {
        let (pct_reply, _, pct_rx, be) = exchange(
            use_crc,
            0x08,
            &[0x03, BARRACUDA_CMD_BATTERY, 0x00, 0x00],
            900,
            &|f, _| barracuda_parse_get_value(f, BARRACUDA_CMD_BATTERY).is_some(),
        );
        bridge_error |= be;
        pct = pct_reply
            .as_deref()
            .and_then(|f| barracuda_parse_get_value(f, BARRACUDA_CMD_BATTERY))
            .filter(|&p| p <= 100);
        if pct.is_none() && !pct_rx.is_empty() {
            crate::diagnostics::protocol_result(&dev.path, || {
                format!("Barracuda batt_rx={}", pct_rx.join(" | "))
            });
        }

        if pct.is_none() && !bridge_error {
            // Fallback: family 0x06 GET_BATTERY (0x31) voltage in mV.
            let _ = crate::hid_util::sleep_for_poll(30);
            let (v_reply, v_seq, volt_rx, be) = exchange(
                use_crc,
                0x06,
                &[0x01, 0x00, BARRACUDA_CMD_VOLTAGE],
                900,
                &|f, seq| barracuda_parse_voltage_mv(f, seq).is_some(),
            );
            bridge_error |= be;
            volt_mv = v_reply
                .as_deref()
                .and_then(|f| barracuda_parse_voltage_mv(f, v_seq));
            pct = volt_mv.and_then(barracuda_mv_to_percent);
            if pct.is_none() && !volt_rx.is_empty() {
                crate::diagnostics::protocol_result(&dev.path, || {
                    format!("Barracuda volt_rx={}", volt_rx.join(" | "))
                });
            }
        }

        if pct.is_some() && !bridge_error {
            let (c_reply, _, _, be) = exchange(
                use_crc,
                0x08,
                &[0x03, BARRACUDA_CMD_CABLE, 0x00, 0x00],
                900,
                &|f, _| barracuda_parse_get_value(f, BARRACUDA_CMD_CABLE).is_some(),
            );
            bridge_error |= be;
            cable = c_reply.and_then(|f| barracuda_parse_get_value(&f, BARRACUDA_CMD_CABLE));
        }
    }

    // Always exit remote mode; if we got a live reading and the first E1 00 didn't ACK, retry once.
    let (exit_reply, _, _, _) = exchange(
        use_crc,
        0x0E,
        &[0x02, BARRACUDA_CMD_SET_ROUTE, 0x00],
        500,
        &|f, seq| {
            barracuda_is_ack(f, 0x0E, seq) == Some(0)
                || barracuda_parse_link_reply(f, BARRACUDA_CMD_SET_ROUTE) == Some(0)
        },
    );
    if pct.is_some() && exit_reply.is_none() && !bridge_error {
        let _ = crate::hid_util::sleep_for_poll(30);
        let _ = exchange(
            use_crc,
            0x0E,
            &[0x02, BARRACUDA_CMD_SET_ROUTE, 0x00],
            400,
            &|f, seq| {
                barracuda_is_ack(f, 0x0E, seq) == Some(0)
                    || barracuda_parse_link_reply(f, BARRACUDA_CMD_SET_ROUTE) == Some(0)
            },
        );
    }

    crate::diagnostics::protocol_result(&dev.path, || match (pct, volt_mv) {
        (Some(p), Some(mv)) => format!("Barracuda volt={mv}mV -> {p}% cable={cable:?}"),
        (Some(p), None) => format!("Barracuda batt={p}% cable={cable:?}"),
        (None, _) if bridge_error => "Barracuda batt=none (bridge_err)".into(),
        (None, _) => "Barracuda batt=none".into(),
    });

    if let Some(percent) = pct {
        let chg = cable
            .map(|c| c == 1)
            .or_else(|| volt_mv.filter(|&mv| mv >= 4180).map(|_| true));
        if let Some(st) = stream {
            st.record_poll(percent, chg, Instant::now());
        }
        return Some(build_device(
            Some(percent),
            barracuda_status_from(Some(percent), chg, volt_mv),
        ));
    }

    // Active poll timed out: re-check the listener and preserve any known connected state.
    if let Some(st) = stream {
        let snap = st.snapshot();
        if snap.linked == Some(false) {
            return Some(build_device(None, ChargeStatus::Disconnected));
        }
        if snap.linked == Some(true) || snap.percent.is_some() || snap.charging.is_some() {
            return Some(build_device(
                snap.percent,
                barracuda_status_from(snap.percent, snap.charging, None),
            ));
        }
    }

    Some(build_device(None, ChargeStatus::Disconnected))
}

// Synapse capture documentation: https://github.com/everyoneexe/blackshark-linux/blob/main/PROTOCOL.md
fn blackshark_request(tx: u8, command: u8) -> [u8; 64] {
    let mut report = [0; 64];
    report[0] = 7;
    report[2] = tx;
    report[6] = 2;
    report[7] = 7;
    report[8] = command;
    report[62] = report[3..=60].iter().fold(0, |crc, byte| crc ^ byte);
    report
}

fn blackshark_value(report: &[u8; 64], tx: u8, command: u8) -> Option<u8> {
    if report[0] != 7
        || report[1] != 2
        || report[2] != tx
        || report[6] < 2
        || report[7..9] != [7, command]
    {
        return None;
    }
    let value = report[10];
    match command {
        0x80 if value <= 100 => Some(value),
        0x84 if value <= 1 => Some(value),
        _ => None,
    }
}

fn blackshark_query(
    wireless: bool,
    tx: u8,
    command: u8,
    mut exchange: impl FnMut(&[u8; 64]) -> Option<[u8; 64]>,
) -> Option<u8> {
    let request = blackshark_request(tx, command);
    for attempt in 0..3 {
        // Stagger retries when the tray and a separate --probe share the receiver.
        if crate::hid_util::poll_stopped()
            || (wireless
                && attempt > 0
                && !crate::hid_util::sleep_for_poll(25 + u64::from(std::process::id() % 31)))
        {
            return None;
        }
        let Some(reply) = exchange(&request) else {
            if wireless {
                continue;
            }
            return None;
        };
        if let Some(value) = blackshark_value(&reply, tx, command) {
            return Some(value);
        }
        // Another client can replace the feature report between SetFeature and
        // GetFeature. Never use its value or retry a matching explicit error.
        let matches_query = reply[0] == 7 && reply[2] == tx && reply[7..9] == [7, command];
        if reply[1] != 1 && (!wireless || (matches_query && reply[1] >= 3)) {
            break;
        }
    }
    None
}

fn poll_blackshark_v3_x(dev: &HidDeviceEntry) -> Option<DeviceBattery> {
    if dev.usage_page != 0xFF82 || dev.usage != 1 || dev.feature_len != 64 {
        return None;
    }
    let handle = HidHandle::open_feature(&dev.path)?;
    let wireless = dev.pid == BLACKSHARK_V3_X_RECEIVER;
    let exchange = |request: &[u8; 64]| {
        if !handle.set_feature(request) || !crate::hid_util::sleep_for_poll(165) {
            return None;
        }
        let mut reply = [0; 64];
        reply[0] = 7;
        handle.get_feature(&mut reply).then_some(reply)
    };
    let percent = blackshark_query(wireless, 0, 0x80, exchange)?;
    let status = match blackshark_query(wireless, 1, 0x84, exchange) {
        Some(1) if percent == 100 => ChargeStatus::Full,
        Some(1) => ChargeStatus::Charging,
        Some(0) => ChargeStatus::Discharging,
        _ => ChargeStatus::Unknown,
    };
    Some(DeviceBattery {
        id: dev.stable_id(format!("razer:{:04x}", dev.pid)),
        name: "Razer BlackShark V3 X".into(),
        kind: DeviceKind::Headset,
        connection: if dev.pid == BLACKSHARK_V3_X_USB {
            ConnectionType::Usb
        } else {
            ConnectionType::Wireless24G
        },
        percent: Some(percent),
        status,
        container_id: dev.container_id.clone(),
        eta_minutes: None,
        since_charge_mins: None,
        battery_parts: None,
        history_points: Vec::new(),
        last_seen: Instant::now(),
    })
}

struct RazerSpec {
    pid: u16,
    name: &'static str,
    tx_id: u8,
    connection: ConnectionType,
}

const RAZER_HEADSET_PIDS: &[(u16, &str, u8)] = &[
    (0x051A, "Razer Nari", 0xFF),
    (0x051C, "Razer Nari Ultimate", 0xFF),
    (0x051E, "Razer Nari Essential", 0xFF),
    (0x0528, "Razer BlackShark V2 Pro", 0xFF),
    (0x0534, "Razer Kraken V3 Pro", 0xFF),
    (0x053A, "Razer Kaira Pro", 0xFF),
    (0x0541, "Razer Barracuda Pro", 0xFF),
    (0x0546, "Razer Barracuda X", 0xFF),
    (0x0555, "Razer BlackShark V2 Pro (2023)", 0xFF),
    (0x0558, "Razer Kraken V4 Pro", 0xFF),
];

fn guess_razer_kind(pid: u16, name: &str) -> DeviceKind {
    if RAZER_HEADSET_PIDS.iter().any(|&(p, _, _)| p == pid) {
        return DeviceKind::Headset;
    }
    let l = name.to_ascii_lowercase();
    if l.contains("blackshark")
        || l.contains("barracuda")
        || l.contains("kraken")
        || l.contains("nari")
        || l.contains("kaira")
        || l.contains("headset")
    {
        DeviceKind::Headset
    } else if l.contains("blackwidow")
        || l.contains("deathstalker")
        || l.contains("ornata")
        || l.contains("huntsman")
        || l.contains("cynosa")
        || l.contains("keyboard")
    {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Mouse
    }
}

const KNOWN_RAZER_DEVICES: &[RazerSpec] = &[
    // DeathAdder V4 Pro
    RazerSpec {
        pid: 0x00CC,
        name: "Razer DeathAdder V4 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00CD,
        name: "Razer DeathAdder V4 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Basilisk V3 Pro 35K
    RazerSpec {
        pid: 0x00C4,
        name: "Razer Basilisk V3 Pro 35K",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00C5,
        name: "Razer Basilisk V3 Pro 35K",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper V3 Pro
    RazerSpec {
        pid: VIPER_V3_PRO_USB,
        name: "Razer Viper V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: VIPER_V3_PRO_RECEIVER,
        name: "Razer Viper V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper V3 HyperSpeed
    RazerSpec {
        pid: 0x00B8,
        name: "Razer Viper V3 HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper V2 Pro
    RazerSpec {
        pid: 0x00A5,
        name: "Razer Viper V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00A6,
        name: "Razer Viper V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // DeathAdder V3 Pro
    RazerSpec {
        pid: 0x00B6,
        name: "Razer DeathAdder V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00B7,
        name: "Razer DeathAdder V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // DeathAdder V3 HyperSpeed
    RazerSpec {
        pid: 0x00C2,
        name: "Razer DeathAdder V3 HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00C3,
        name: "Razer DeathAdder V3 HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // HyperPolling Wireless Dongle (shared across Viper V2 Pro / DA V3 Pro / Basilisk V3 Pro / Cobra Pro)
    RazerSpec {
        pid: 0x00B3,
        name: "Razer HyperPolling Wireless",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Basilisk V3 Pro
    RazerSpec {
        pid: 0x00AA,
        name: "Razer Basilisk V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00AB,
        name: "Razer Basilisk V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Cobra Pro
    RazerSpec {
        pid: 0x00AF,
        name: "Razer Cobra Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00B0,
        name: "Razer Cobra Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper Mini Signature Edition
    RazerSpec {
        pid: 0x00AC,
        name: "Razer Viper Mini SE",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00AD,
        name: "Razer Viper Mini SE",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Naga V2 Pro / HyperSpeed
    RazerSpec {
        pid: 0x00A7,
        name: "Razer Naga V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00A8,
        name: "Razer Naga V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    RazerSpec {
        pid: 0x00B4,
        name: "Razer Naga V2 HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper Ultimate
    RazerSpec {
        pid: 0x007A,
        name: "Razer Viper Ultimate",
        tx_id: 0x3F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x007B,
        name: "Razer Viper Ultimate",
        tx_id: 0x3F,
        connection: ConnectionType::Wireless24G,
    },
    // Basilisk Ultimate / X HyperSpeed
    RazerSpec {
        pid: 0x0086,
        name: "Razer Basilisk Ultimate",
        tx_id: 0x3F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x0088,
        name: "Razer Basilisk Ultimate",
        tx_id: 0x3F,
        connection: ConnectionType::Wireless24G,
    },
    RazerSpec {
        pid: 0x0083,
        name: "Razer Basilisk X HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // DeathAdder V2 Pro
    RazerSpec {
        pid: 0x007C,
        name: "Razer DeathAdder V2 Pro",
        tx_id: 0x3F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x007D,
        name: "Razer DeathAdder V2 Pro",
        tx_id: 0x3F,
        connection: ConnectionType::Wireless24G,
    },
    // Orochi V2
    RazerSpec {
        pid: 0x0094,
        name: "Razer Orochi V2",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Pro Click / Pro Click Mini
    RazerSpec {
        pid: 0x0077,
        name: "Razer Pro Click",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    RazerSpec {
        pid: 0x009A,
        name: "Razer Pro Click Mini",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Basilisk V3 X HyperSpeed / DeathAdder V2 X HyperSpeed
    RazerSpec {
        pid: 0x00B9,
        name: "Razer Basilisk V3 X HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    RazerSpec {
        pid: 0x009C,
        name: "Razer DeathAdder V2 X HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // BlackWidow V3 Pro / V3 Mini HyperSpeed
    RazerSpec {
        pid: 0x025A,
        name: "Razer BlackWidow V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x025C,
        name: "Razer BlackWidow V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    RazerSpec {
        pid: 0x0258,
        name: "Razer BlackWidow V3 Mini HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x0271,
        name: "Razer BlackWidow V3 Mini HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // DeathStalker V2 Pro / TKL
    RazerSpec {
        pid: 0x0292,
        name: "Razer DeathStalker V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x0290,
        name: "Razer DeathStalker V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    RazerSpec {
        pid: 0x0296,
        name: "Razer DeathStalker V2 Pro TKL",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
];

fn razer_feature_response(
    handle: &HidHandle,
    tx_id: u8,
    class: u8,
    command: u8,
    size: u8,
) -> Option<[u8; 91]> {
    let mut pkt = [0u8; 91];
    pkt[0] = 0x00; // Report ID
    pkt[1] = 0x00; // Status: new command
    pkt[2] = tx_id;
    pkt[6] = size;
    pkt[7] = class;
    pkt[8] = command;

    let mut crc = 0u8;
    for &b in &pkt[3..89] {
        crc ^= b;
    }
    pkt[89] = crc;

    if !handle.set_feature(&pkt) {
        return None;
    }

    // Razer HyperPolling wireless dongles need ~150-180ms to relay to mouse and receive response
    if !crate::hid_util::sleep_for_poll(165) {
        return None;
    }

    let mut resp = [0u8; 91];
    resp[0] = 0x00;
    if !handle.get_feature(&mut resp) {
        return None;
    }

    Some(resp)
}

fn interpret_razer_battery(
    status_code: u8,
    raw_batt: u8,
    charging: bool,
    is_known_wireless: bool,
) -> Option<(Option<u8>, ChargeStatus)> {
    if status_code != 0x02 || (raw_batt == 0 && !charging) {
        // Only emit Sleeping for known wireless PIDs; wired/unknown Razer peripherals
        // (e.g. Razer Ornata V2 1532:025D) answer 0x05/0x04/0 and have no battery.
        return is_known_wireless.then_some((None, ChargeStatus::Sleeping));
    }
    let pct = (((raw_batt as u32) * 100 + 127) / 255).min(100) as u8;
    let st = if charging {
        if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Discharging
    };
    Some((Some(pct), st))
}

fn razer_query(handle: &HidHandle, tx_id: u8, cmd_id: u8) -> Option<(u8, u8)> {
    let resp = razer_feature_response(handle, tx_id, 0x07, cmd_id, 2)?;
    let status = resp[1];
    if status == 0x02 && resp[7] == 0x07 && resp[8] == cmd_id {
        Some((status, resp[10]))
    } else if status == 0x01 || status == 0x04 || status == 0x05 {
        // Busy / timeout / device asleep
        Some((status, 0))
    } else {
        None
    }
}

fn viper_serial_hash(response: &[u8; 91], tx: u8) -> Option<u64> {
    if response[1] != 0x02 || response[2] != tx || response[7..9] != [0, 0x82] {
        return None;
    }
    let size = usize::from(response[6]).min(22);
    let serial = std::str::from_utf8(&response[9..9 + size]).ok()?;
    let serial = serial.split('\0').next()?.trim();
    if serial.len() < 8
        || !serial.bytes().all(|b| b.is_ascii_alphanumeric())
        || !serial.bytes().any(|b| b.is_ascii_alphabetic())
        || !serial.bytes().any(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some(physical_id_hash(&serial.to_ascii_uppercase()))
}

struct ViperSerial {
    hash: Option<u64>,
    next_query: Instant,
}

#[derive(Default)]
pub(super) struct ViperV3ProIdentity {
    serials: HashMap<String, ViperSerial>,
    non_battery_keys: HashSet<String>,
    blackshark_v3: blackshark_v3::Readers,
}

impl ViperV3ProIdentity {
    pub(super) fn retain_blackshark(&mut self, devices: &[HidDeviceEntry]) {
        self.blackshark_v3.retain(devices);
    }

    pub(super) fn retain_connected(&mut self, devices: &[HidDeviceEntry]) {
        let present = devices
            .iter()
            .filter(|dev| {
                dev.vid == RAZER_VID && matches!(dev.pid, VIPER_V3_PRO_USB | VIPER_V3_PRO_RECEIVER)
            })
            .map(|dev| dev.stable_id(format!("razer:{:04x}", dev.pid)))
            .collect::<HashSet<_>>();
        self.serials.retain(|id, _| present.contains(id));
        let present_razer_keys: HashSet<&str> = devices
            .iter()
            .filter(|dev| dev.vid == RAZER_VID && dev.feature_len >= 91)
            .map(HidDeviceEntry::physical_key)
            .collect();
        self.non_battery_keys
            .retain(|key| present_razer_keys.contains(key.as_str()));
    }

    pub(super) fn paused_usb(&self, device: &HidDeviceEntry, blocked: &HashSet<&str>) -> bool {
        if blocked.is_empty() || device.vid != RAZER_VID || device.pid != VIPER_V3_PRO_USB {
            return false;
        }
        let id = device.stable_id("razer:00c0".into());
        let Some(serial) = self.serials.get(&id).and_then(|info| info.hash) else {
            return false;
        };
        self.serials.iter().any(|(endpoint, info)| {
            info.hash == Some(serial)
                && endpoint
                    .strip_prefix(VIPER_RECEIVER_ID)
                    .is_some_and(|instance| blocked.contains(format!("hid:{instance}").as_str()))
        })
    }

    fn observe(&mut self, id: &str, handle: &HidHandle, tx: u8) {
        let now = Instant::now();
        if self
            .serials
            .get(id)
            .is_some_and(|serial| serial.next_query > now)
        {
            return;
        }
        let hash = razer_feature_response(handle, tx, 0, 0x82, 22)
            .and_then(|response| viper_serial_hash(&response, tx));
        let serial = self.serials.entry(id.to_owned()).or_insert(ViperSerial {
            hash: None,
            next_query: now,
        });
        serial.hash = hash.or(serial.hash);
        serial.next_query = now + Duration::from_secs(if hash.is_some() { 300 } else { 60 });
    }

    pub(super) fn reconcile(&mut self, devices: &mut Vec<DeviceBattery>) -> Vec<(String, String)> {
        let wired = devices
            .iter()
            .filter(|d| d.id.starts_with(VIPER_USB_ID))
            .map(|d| d.id.clone())
            .collect::<Vec<_>>();
        let receivers = devices
            .iter()
            .filter(|d| d.id.starts_with(VIPER_RECEIVER_ID))
            .map(|d| d.id.clone())
            .collect::<Vec<_>>();
        let serial = |id: &str| self.serials.get(id).and_then(|info| info.hash);

        let mut migrations = Vec::new();
        for device in devices
            .iter_mut()
            .filter(|d| d.id.starts_with(VIPER_USB_ID))
        {
            let Some(hash) = serial(&device.id) else {
                continue;
            };
            let mut matches = receivers.iter().filter(|id| serial(id) == Some(hash));
            if let Some(receiver) = matches.next()
                && matches.next().is_none()
                && wired.iter().filter(|id| serial(id) == Some(hash)).count() == 1
                && let Some(old) = device.id.strip_prefix(VIPER_USB_ID)
                && let Some(new) = receiver.strip_prefix(VIPER_RECEIVER_ID)
            {
                let old_id = format!("hid:{old}");
                let new_id = format!("hid:{new}");
                device.id = format!("{VIPER_USB_ID}{new}");
                if old_id != new_id {
                    migrations.push((old_id, new_id));
                }
            }
        }

        if let ([usb], [receiver]) = (wired.as_slice(), receivers.as_slice())
            && (serial(usb).is_none() || serial(receiver).is_none())
            && devices.iter().any(|d| {
                &d.id == usb
                    && d.percent.is_some()
                    && matches!(d.status, ChargeStatus::Charging | ChargeStatus::Full)
            })
        {
            // An asleep receiver might not return its mouse serial on cold start.
            // Temporarily hide its stale row; only matching serials merge identities.
            devices.retain(|d| &d.id != receiver || d.status != ChargeStatus::Sleeping);
        }
        migrations
    }
}

pub(super) fn poll_razer(
    hid_devices: &[HidDeviceEntry],
    viper: &mut ViperV3ProIdentity,
    watchers: &super::wake_events::Watchers,
) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut resolved = HashSet::new();
    let mut sleeping = HashMap::new();
    let mut failed_unknown: Vec<String> = Vec::new();

    for dev in hid_devices {
        if dev.vid != RAZER_VID || resolved.contains(dev.physical_key()) {
            continue;
        }
        if blackshark_v3::matches_device(dev) {
            if let Some(device) = viper.blackshark_v3.poll(dev) {
                resolved.insert(dev.physical_key());
                out.push(device);
            }
            continue;
        }
        if matches!(dev.pid, BLACKSHARK_V3_X_RECEIVER | BLACKSHARK_V3_X_USB) {
            if let Some(device) = poll_blackshark_v3_x(dev) {
                resolved.insert(dev.physical_key());
                out.push(device);
            }
            continue;
        }
        if matches!(
            dev.pid,
            BARRACUDA_X_2022_YS_TECH | BARRACUDA_X_2022_MACRONIX
        ) {
            if let Some(device) = poll_barracuda_x_2022(dev, watchers.barracuda_stream(dev)) {
                resolved.insert(dev.physical_key());
                out.push(device);
            }
            continue;
        }
        if matches!(dev.pid, BARRACUDA_V2_PRO_RECEIVER | BARRACUDA_V2_PRO_USB) {
            if let Some(device) = poll_barracuda_v2_pro(dev) {
                resolved.insert(dev.physical_key());
                out.push(device);
            }
            continue;
        }
        if RAZER_REPORT02_SPECS.iter().any(|s| s.pid == dev.pid) {
            if let Some(spec) = find_razer_report02_spec(dev) {
                if dev.usage_page == 0xFF00
                    && hid_devices.iter().any(|other| {
                        other.physical_key() == dev.physical_key()
                            && other.vid == dev.vid
                            && other.pid == dev.pid
                            && other.usage_page == 0xFF14
                            && other.usage == 0x0001
                            && other.input_len == 64
                            && other.output_len == 64
                    })
                {
                    continue;
                }
                if let Some(device) = poll_razer_report02(dev, spec) {
                    resolved.insert(dev.physical_key());
                    out.push(device);
                }
            }
            continue;
        }
        if dev.feature_len < 91 {
            continue;
        }

        let spec = KNOWN_RAZER_DEVICES.iter().find(|s| s.pid == dev.pid);
        let headset_spec = RAZER_HEADSET_PIDS.iter().find(|&&(p, _, _)| p == dev.pid);
        let is_known_wireless = spec.is_some() || headset_spec.is_some();
        if !is_known_wireless && viper.non_battery_keys.contains(dev.physical_key()) {
            continue;
        }
        let name = if !dev.product.is_empty() {
            dev.product.clone()
        } else if let Some(s) = spec {
            s.name.to_string()
        } else if let Some(&(_, hname, _)) = headset_spec {
            hname.to_string()
        } else {
            format!("Razer Wireless ({:04X})", dev.pid)
        };
        let kind = guess_razer_kind(dev.pid, &name);
        let connection = spec
            .map(|s| s.connection)
            .unwrap_or(ConnectionType::Wireless24G);

        let tx_candidates: &[u8] = if let Some(s) = spec {
            match s.tx_id {
                0x1F => &[0x1F],
                0x3F => &[0x3F],
                _ => &[0xFF],
            }
        } else if headset_spec.is_some() {
            &[0xFF, 0x1F]
        } else {
            &[0x1F, 0x3F, 0xFF]
        };

        let Some(handle) = HidHandle::open_feature(&dev.path) else {
            continue;
        };

        let mut batt_result: Option<(u8, u8)> = None;
        let mut working_tx = tx_candidates[0];
        for &tx in tx_candidates {
            // Razer receivers can answer status 0x04 (idle) or 0x01 (busy) on a single probe
            // even while the device is awake — one retry usually gets a real level
            // (upstream #703 saw a receiver answer 04 to an awake keyboard until a restart).
            for attempt in 0..3u32 {
                if crate::hid_util::poll_stopped() {
                    break;
                }
                let Some((status, val)) = razer_query(&handle, tx, 0x80) else {
                    break;
                };
                batt_result = Some((status, val));
                working_tx = tx;
                if status == 0x02 || status == 0x05 {
                    break;
                }
                if attempt + 1 < 3 && !crate::hid_util::sleep_for_poll(120) {
                    break;
                }
            }
            if batt_result.is_some_and(|(status, _)| status == 0x02) {
                break;
            }
        }

        let Some((status_code, raw_batt)) = batt_result else {
            // If it's a known wireless device dongle that didn't respond, report as sleeping
            if is_known_wireless {
                sleeping.entry(dev.physical_key()).or_insert(DeviceBattery {
                    id: dev.stable_id(format!("razer:{:04x}", dev.pid)),
                    name,
                    kind,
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
            } else if !crate::hid_util::poll_stopped() {
                failed_unknown.push(dev.physical_key().to_owned());
            }
            continue;
        };

        let charging = if status_code == 0x02 {
            razer_query(&handle, working_tx, 0x84)
                .map(|(st, v)| st == 0x02 && v == 1)
                .unwrap_or(false)
        } else {
            false
        };

        let Some((percent, charge_status)) =
            interpret_razer_battery(status_code, raw_batt, charging, is_known_wireless)
        else {
            if !is_known_wireless && !crate::hid_util::poll_stopped() {
                failed_unknown.push(dev.physical_key().to_owned());
            }
            continue;
        };

        let id = dev.stable_id(format!("razer:{:04x}", dev.pid));
        if status_code == 0x02 && matches!(dev.pid, VIPER_V3_PRO_USB | VIPER_V3_PRO_RECEIVER) {
            viper.observe(&id, &handle, working_tx);
        }
        let device = DeviceBattery {
            id,
            name,
            kind,
            connection,
            percent,
            status: charge_status,
            container_id: dev.container_id.clone(),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        if charge_status == ChargeStatus::Sleeping {
            sleeping.entry(dev.physical_key()).or_insert(device);
        } else {
            resolved.insert(dev.physical_key());
            sleeping.remove(dev.physical_key());
            out.push(device);
        }
    }
    for key in failed_unknown {
        if !resolved.contains(key.as_str()) {
            viper.non_battery_keys.insert(key);
        }
    }
    out.extend(sleeping.into_values());

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn barracuda_x_2022_ack_and_e3_skips_ack() {
        let ack_ok = [
            0x50, 0x49, 0x01, 0xC0, 0x59, 0x31, 0x29, 0x01, 0x03, 0x00, 0x0E, 0x84, 0x00,
        ];
        assert_eq!(barracuda_is_ack(&ack_ok, 0x0E, 4), Some(0));
        assert_eq!(barracuda_is_ack(&ack_ok, 0x0E, 5), None);
        assert_eq!(barracuda_is_ack(&ack_ok, 0x06, 4), None);

        let mut ack_err = ack_ok;
        ack_err[12] = 0x02;
        assert_eq!(barracuda_is_ack(&ack_err, 0x0E, 4), Some(2));

        let e3_data = [
            0x50, 0x49, 0x0E, 0xF5, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0xE3, 0x01,
        ];
        assert_eq!(barracuda_is_ack(&e3_data, 0x0E, 4), None);

        // ACK followed by E3 DATA in one Macronix report: filter skips ACK and reads Some(1).
        let mut report = vec![
            BARRACUDA_REPORT_ID_MACRONIX,
            0x80,
            (ack_ok.len() + e3_data.len()) as u8,
        ];
        report.extend_from_slice(&ack_ok);
        report.extend_from_slice(&e3_data);
        let mut frames = BarracudaFrames::default();
        let parsed = frames.feed(barracuda_chunk(&report, BARRACUDA_REPORT_ID_MACRONIX));
        let e3_val = parsed
            .iter()
            .find_map(|f| barracuda_parse_link_reply(f, 0xE3));
        assert_eq!(e3_val, Some(1));
    }

    #[test]
    fn barracuda_x_2022_voltage_link_and_crc_on_id_01() {
        // Voltage curve bounds and linear interpolation.
        assert_eq!(barracuda_mv_to_percent(2499), None);
        assert_eq!(barracuda_mv_to_percent(4501), None);
        assert_eq!(barracuda_mv_to_percent(3300), Some(0));
        assert_eq!(barracuda_mv_to_percent(3830), Some(40));
        assert_eq!(barracuda_mv_to_percent(3975), Some(72));
        assert_eq!(barracuda_mv_to_percent(4150), Some(100));
        assert_eq!(barracuda_mv_to_percent(4200), Some(100));

        // Family 0x06 GET_BATTERY (0x31) ACK: fa 0e 00 00 = 3834 mV.
        let v_frame = [
            0x50, 0x49, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x06, 0x85, 0x00, 0xFA,
            0x0E, 0x00, 0x00,
        ];
        assert_eq!(barracuda_parse_voltage_mv(&v_frame, 5), Some(3834));
        assert_eq!(barracuda_parse_voltage_mv(&v_frame, 6), None);
        let mut v_err = v_frame;
        v_err[12] = 0x01;
        assert_eq!(barracuda_parse_voltage_mv(&v_err, 5), None);

        // E3 link reply frames.
        let e3_on = [
            0x50, 0x49, 0x0E, 0xF5, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0xE3, 0x01,
        ];
        let mut e3_off = e3_on;
        e3_off[11] = 0x00;
        assert_eq!(barracuda_parse_link_reply(&e3_on, 0xE3), Some(1));
        assert_eq!(barracuda_parse_link_reply(&e3_off, 0xE3), Some(0));
        assert_eq!(barracuda_parse_link_reply(&e3_on, 0xE1), None);

        // CRC-16/XMODEM framing on report ID 0x01.
        let payload = [0x50, 0x41, 0x0E, 0x01, 0x02, 0xE1, 0x01];
        let mx_crc =
            barracuda_build_report_with_crc(BARRACUDA_REPORT_ID_MACRONIX, 64, &payload, true)
                .unwrap();
        assert_eq!(&mx_crc[..3], &[0x01, 0x80, 7]);
        assert_eq!(&mx_crc[5..12], &payload);
        let mut check = mx_crc.clone();
        check[3] = 0;
        check[4] = 0;
        let expected_crc = crc16_xmodem(&check);
        assert_eq!(mx_crc[3], (expected_crc & 0xFF) as u8);
        assert_eq!(mx_crc[4], (expected_crc >> 8) as u8);
    }

    #[test]
    fn barracuda_x_2022_crc_and_report_builders() {
        assert_eq!(crc16_xmodem(b"123456789"), 0x31C3);

        let payload = [0x50, 0x41, 0x08, 0x01, 0x03, 0x21, 0x00, 0x00];
        let mx = barracuda_build_report(BARRACUDA_REPORT_ID_MACRONIX, 64, &payload).unwrap();
        assert_eq!(mx.len(), 64);
        assert_eq!(&mx[..3], &[0x01, 0x80, 8]);
        assert_eq!(&mx[3..11], &payload);

        let ys = barracuda_build_report(BARRACUDA_REPORT_ID_YS_TECH, 64, &payload).unwrap();
        assert_eq!(ys.len(), 64);
        assert_eq!(&ys[..3], &[0x02, 0x80, 8]);
        assert_eq!(&ys[5..13], &payload);
        let mut check = ys.clone();
        check[3] = 0;
        check[4] = 0;
        let expected_crc = crc16_xmodem(&check);
        assert_eq!(ys[3], (expected_crc & 0xFF) as u8);
        assert_eq!(ys[4], (expected_crc >> 8) as u8);
    }

    #[test]
    fn barracuda_x_2022_frames_and_reply_parsing() {
        // YS-Tech: unsolicited ack + battery reply (0x26 = 38%) in one report.
        let ack = [
            0x50, 0x49, 0x01, 0xC0, 0x59, 0x31, 0x29, 0x01, 0x03, 0x00, 0x0E, 0x84, 0x00,
        ];
        let reply = [
            0x50, 0x49, 0x08, 0xFA, 0xB8, 0xCE, 0x17, 0x01, 0x04, 0x00, 0x21, 0x01, 0x01, 0x26,
        ];
        let mut ys_report = vec![BARRACUDA_REPORT_ID_YS_TECH, (ack.len() + reply.len()) as u8];
        ys_report.extend_from_slice(&ack);
        ys_report.extend_from_slice(&reply);
        let mut frames = BarracudaFrames::default();
        let parsed = frames.feed(barracuda_chunk(&ys_report, BARRACUDA_REPORT_ID_YS_TECH));
        assert_eq!(parsed.len(), 2);
        assert_eq!(barracuda_parse_get_value(&parsed[0], 0x21), None);
        assert_eq!(barracuda_parse_get_value(&parsed[1], 0x21), Some(0x26));
        assert_eq!(barracuda_parse_get_value(&parsed[1], 0x2A), None);

        // Macronix: cable reply split across two [01, 80, len, ...] reports, plus unrelated report.
        let cable = [
            0x50, 0x49, 0x08, 0xF7, 0x0D, 0x32, 0x69, 0x00, 0x04, 0x00, 0x2A, 0x01, 0x01, 0x01,
        ];
        let mut r1 = vec![BARRACUDA_REPORT_ID_MACRONIX, 0x80, 6];
        r1.extend_from_slice(&cable[..6]);
        let mut r2 = vec![BARRACUDA_REPORT_ID_MACRONIX, 0x80, 8];
        r2.extend_from_slice(&cable[6..]);
        let mut mx_frames = BarracudaFrames::default();
        assert!(
            mx_frames
                .feed(barracuda_chunk(
                    &[0x02, 0x00, 0x02, 0x00],
                    BARRACUDA_REPORT_ID_MACRONIX
                ))
                .is_empty()
        );
        assert!(
            mx_frames
                .feed(barracuda_chunk(&r1, BARRACUDA_REPORT_ID_MACRONIX))
                .is_empty()
        );
        let got = mx_frames.feed(barracuda_chunk(&r2, BARRACUDA_REPORT_ID_MACRONIX));
        assert_eq!(got, vec![cable.to_vec()]);
        assert_eq!(barracuda_parse_get_value(&got[0], 0x2A), Some(1));

        // Accept unsolicited events (op == 0x02) as well so live passive reports
        // arriving during an active exchange are decoded instead of dropped.
        let mut event = cable;
        event[11] = 0x02;
        assert_eq!(barracuda_parse_get_value(&event, 0x2A), Some(1));

        // Reject unrelated ops (e.g. op == 0x00 GET request).
        event[11] = 0x00;
        assert_eq!(barracuda_parse_get_value(&event, 0x2A), None);

        assert_eq!(
            barracuda_status_from(Some(100), Some(true), None),
            ChargeStatus::Full
        );
        assert_eq!(
            barracuda_status_from(Some(57), Some(true), None),
            ChargeStatus::Charging
        );
        assert_eq!(
            barracuda_status_from(None, Some(true), None),
            ChargeStatus::Charging
        );
        assert_eq!(
            barracuda_status_from(Some(57), Some(false), None),
            ChargeStatus::Discharging
        );
        assert_eq!(
            barracuda_status_from(None, None, Some(4200)),
            ChargeStatus::Charging
        );
        assert_eq!(
            barracuda_status_from(None, None, None),
            ChargeStatus::Unknown
        );
    }

    #[test]
    fn blackshark_v3_x_reports() {
        let mut report = blackshark_request(3, 0x80);
        assert_eq!(&report[..11], &[7, 0, 3, 0, 0, 0, 2, 7, 0x80, 0, 0]);
        assert_eq!(report[62], 0x85);
        report[1] = 2;
        for level in [0, 92, 100] {
            report[10] = level;
            assert_eq!(blackshark_value(&report, 3, 0x80), Some(level));
        }
        report[10] = 255;
        assert_eq!(blackshark_value(&report, 3, 0x80), None);
        report[10] = 50;
        assert_eq!(blackshark_value(&report, 4, 0x80), None);
        assert_eq!(blackshark_value(&report, 3, 0x84), None);
        report[1] = 1;
        assert_eq!(blackshark_value(&report, 3, 0x80), None);
        let mut report = blackshark_request(4, 0x84);
        report[1] = 2;
        report[10] = 1;
        assert_eq!(blackshark_value(&report, 4, 0x84), Some(1));
        report[10] = 2;
        assert_eq!(blackshark_value(&report, 4, 0x84), None);
    }

    #[test]
    fn blackshark_receiver_recovers_after_unrelated_reply_and_io_failure() {
        for (tx, command, value) in [(0, 0x80, 56), (1, 0x84, 0)] {
            let mut valid = blackshark_request(tx, command);
            valid[1] = 2;
            valid[10] = value;
            let mut other = valid;
            other[2] = 9;
            other[10] = 1;
            let mut replies = [Some(other), None, Some(valid)].into_iter();
            let result = blackshark_query(true, tx, command, |request| {
                assert_eq!(*request, blackshark_request(tx, command));
                replies.next().unwrap()
            });
            assert_eq!(result, Some(value));
            assert_eq!(replies.len(), 0);
        }
    }

    #[test]
    fn blackshark_retries_are_bounded_and_usb_only_retries_busy() {
        for (wireless, status, cmd, expected) in [
            (true, 2, 0x80, 3), // unrelated battery reply during a charge query
            (true, 3, 0x84, 1), // matching error
            (false, 2, 0x80, 1),
            (false, 1, 0x84, 3),
        ] {
            let mut reply = blackshark_request(1, cmd);
            reply[1] = status;
            let mut attempts = 0;
            let result = blackshark_query(wireless, 1, 0x84, |_| {
                attempts += 1;
                Some(reply)
            });
            assert_eq!(result, None);
            assert_eq!(attempts, expected);
        }
    }

    #[test]
    fn razer_raw_battery_scales_to_percent() {
        let scale = |raw: u8| (((raw as u32) * 100 + 127) / 255).min(100) as u8;
        assert_eq!(scale(0), 0);
        assert_eq!(scale(0x12), 7); // 18 / 255 ≈ 7%
        assert_eq!(scale(128), 50);
        assert_eq!(scale(255), 100);
    }

    #[test]
    fn razer_feature_packet_checksum() {
        let mut pkt = [0u8; 91];
        pkt[2] = 0x1F;
        pkt[6] = 0x02;
        pkt[7] = 0x07;
        pkt[8] = 0x80;
        let mut crc = 0u8;
        for &b in &pkt[3..89] {
            crc ^= b;
        }
        assert_eq!(crc, 0x02 ^ 0x07 ^ 0x80);
    }

    fn viper_fixture(id: &str, status: ChargeStatus, percent: Option<u8>) -> DeviceBattery {
        let usb = id.starts_with(VIPER_USB_ID);
        DeviceBattery {
            id: id.into(),
            name: "Razer Viper V3 Pro".into(),
            kind: DeviceKind::Mouse,
            connection: if usb {
                ConnectionType::Usb
            } else {
                ConnectionType::Wireless24G
            },
            percent,
            status,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        }
    }

    #[test]
    fn viper_cold_start_hides_only_the_sleeping_receiver_during_usb_charging() {
        let radio = viper_fixture("razer:00c1@a", ChargeStatus::Sleeping, None);
        let usb = viper_fixture("razer:00c0@b", ChargeStatus::Charging, Some(38));
        let mut tracker = ViperV3ProIdentity::default();

        let mut charging = vec![radio.clone(), usb.clone()];
        assert!(tracker.reconcile(&mut charging).is_empty());
        assert_eq!(charging.len(), 1);
        assert_eq!(charging[0].id, usb.id);
        assert_eq!(charging[0].status, ChargeStatus::Charging);

        let mut on_battery = vec![radio.clone()];
        tracker.reconcile(&mut on_battery);
        assert_eq!(on_battery.len(), 1);
        assert_eq!(on_battery[0].id, radio.id);

        let mut different_receiver = radio.clone();
        "razer:00c1@c".clone_into(&mut different_receiver.id);
        let mut ambiguous = vec![radio.clone(), different_receiver, usb.clone()];
        tracker.reconcile(&mut ambiguous);
        assert_eq!(ambiguous.len(), 3);

        let mut awake_receiver = radio;
        awake_receiver.status = ChargeStatus::Discharging;
        let mut both_awake = vec![awake_receiver, usb];
        tracker.reconcile(&mut both_awake);
        assert_eq!(both_awake.len(), 2);
    }

    #[test]
    fn matching_viper_serials_keep_the_wireless_identity_and_show_usb_charging() {
        use super::super::{assign_physical_ids, deduplicate_physical_devices};
        let radio = viper_fixture("razer:00c1@a", ChargeStatus::Sleeping, None);
        let usb = viper_fixture("razer:00c0@b", ChargeStatus::Charging, Some(38));
        let mut tracker = ViperV3ProIdentity::default();
        for endpoint in [&radio, &usb] {
            tracker.serials.insert(
                endpoint.id.clone(),
                ViperSerial {
                    hash: Some(123),
                    next_query: Instant::now(),
                },
            );
        }
        let mut charging = vec![radio.clone(), usb.clone()];
        assert_eq!(
            tracker.reconcile(&mut charging),
            vec![("hid:b".into(), "hid:a".into())]
        );
        assign_physical_ids(&mut charging);
        let cards = deduplicate_physical_devices(charging);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].id, "hid:a");
        assert_eq!(cards[0].connection, ConnectionType::Usb);
        assert_eq!(cards[0].status, ChargeStatus::Charging);
        assert_eq!(cards[0].percent, Some(38));

        tracker.serials.get_mut(&usb.id).unwrap().hash = Some(456);
        let mut different_devices = vec![radio, usb];
        assert!(tracker.reconcile(&mut different_devices).is_empty());
        assert_eq!(different_devices.len(), 2);
    }

    #[test]
    fn viper_serial_requires_a_matching_successful_response() {
        let mut response = [0u8; 91];
        response[1] = 0x02;
        response[2] = 0x1F;
        response[6] = 22;
        response[8] = 0x82;
        response[9..19].copy_from_slice(b"PM24ABCDE1");
        assert_eq!(
            viper_serial_hash(&response, 0x1F),
            Some(physical_id_hash("PM24ABCDE1"))
        );
        assert_eq!(viper_serial_hash(&response, 0xFF), None);
        response[1] = 5;
        assert_eq!(viper_serial_hash(&response, 0x1F), None);
    }

    #[test]
    fn classifies_wireless_razer_keyboards_and_mice() {
        assert_eq!(
            guess_razer_kind(0x0290, "Razer DeathStalker V2 Pro"),
            DeviceKind::Keyboard
        );
        assert_eq!(
            guess_razer_kind(0x025C, "Razer BlackWidow V3 Pro"),
            DeviceKind::Keyboard
        );
        assert_eq!(
            guess_razer_kind(0x00B9, "Razer Basilisk V3 X HyperSpeed"),
            DeviceKind::Mouse
        );
    }

    #[test]
    fn unknown_wired_razer_device_without_battery_is_ignored() {
        assert_eq!(interpret_razer_battery(0x05, 0, false, false), None);
        assert_eq!(interpret_razer_battery(0x04, 0, false, false), None);
        assert_eq!(interpret_razer_battery(0x02, 0, false, false), None);
        assert_eq!(
            interpret_razer_battery(0x04, 0, false, true),
            Some((None, ChargeStatus::Sleeping))
        );
        assert_eq!(
            interpret_razer_battery(0x02, 128, false, false),
            Some((Some(50), ChargeStatus::Discharging))
        );
        assert_eq!(
            guess_razer_kind(0x025D, "Razer Ornata V2"),
            DeviceKind::Keyboard
        );
    }

    #[test]
    fn barracuda_v2_pro_collection_filter() {
        let make = |pid, usage_page, usage, input_len, output_len, feature_len| HidDeviceEntry {
            path: Vec::new(),
            path_str: String::new(),
            vid: RAZER_VID,
            pid,
            usage_page,
            usage,
            input_len,
            output_len,
            feature_len,
            product: "Barracuda V2 Pro HID".into(),
            container_id: None,
        };

        assert!(is_barracuda_v2_pro(&make(0x0592, 0xFF14, 1, 64, 64, 0)));
        assert!(is_barracuda_v2_pro(&make(0x0593, 0xFF14, 1, 64, 64, 0)));
        assert!(!is_barracuda_v2_pro(&make(0x0592, 0xFF13, 1, 62, 62, 0)));
        assert!(!is_barracuda_v2_pro(&make(0x0592, 0x000B, 5, 2, 2, 0)));
        assert!(!is_barracuda_v2_pro(&make(0x0592, 0x000C, 1, 2, 0, 0)));
    }

    #[test]
    fn barracuda_v2_pro_protocol40_frames_and_replies() {
        let conn = protocol40_request(PROTOCOL40_TX, 0, 0x00, 0x87);
        assert_eq!(&conn[..9], &[2, 0, 0x60, 0, 0, 0, 0, 0x00, 0x87]);
        assert_eq!(conn[62], 0x87);

        let batt = protocol40_request(PROTOCOL40_TX, 0, 0x07, 0x80);
        assert_eq!(&batt[..9], &[2, 0, 0x60, 0, 0, 0, 0, 0x07, 0x80]);
        assert_eq!(batt[62], 0x87);

        let chg = protocol40_request(PROTOCOL40_TX, 2, 0x07, 0x84);
        assert_eq!(&chg[..9], &[2, 0, 0x60, 0, 0, 0, 2, 0x07, 0x84]);
        assert_eq!(chg[62], 0x81);

        let mut reply = batt;
        reply[1] = 0x02;
        reply[9] = 0x00;
        reply[10] = 73;
        reply[62] = reply[3..62].iter().fold(0u8, |crc, &b| crc ^ b);
        assert_eq!(
            protocol40_reply(&reply, PROTOCOL40_TX, 0x07, 0x80),
            Some(Ok((0x00, 73)))
        );
        assert_eq!(protocol40_battery_percent(73), Some(73));

        reply[9] = 73;
        reply[62] = reply[3..62].iter().fold(0u8, |crc, &b| crc ^ b);
        assert_eq!(
            protocol40_reply(&reply, PROTOCOL40_TX, 0x07, 0x80),
            Some(Ok((73, 73)))
        );

        assert_eq!(protocol40_battery_percent(0), None);
        assert_eq!(protocol40_battery_percent(0xFF), None);

        // XOR over 0..62 fallback is also accepted.
        reply[62] = reply[0..62].iter().fold(0u8, |crc, &b| crc ^ b);
        assert_eq!(
            protocol40_reply(&reply, PROTOCOL40_TX, 0x07, 0x80),
            Some(Ok((73, 73)))
        );

        // Bad checksum rejected.
        reply[62] ^= 0xFF;
        assert_eq!(protocol40_reply(&reply, PROTOCOL40_TX, 0x07, 0x80), None);

        // Non-success status reported as Err.
        reply[1] = 0x01;
        assert_eq!(
            protocol40_reply(&reply, PROTOCOL40_TX, 0x07, 0x80),
            Some(Err(0x01))
        );

        // Charging status decoding.
        assert_eq!(
            protocol40_charge_status(50, Some(0)),
            ChargeStatus::Discharging
        );
        assert_eq!(
            protocol40_charge_status(50, Some(1)),
            ChargeStatus::Charging
        );
        assert_eq!(
            protocol40_charge_status(50, Some(2)),
            ChargeStatus::Discharging
        );
        assert_eq!(protocol40_charge_status(100, Some(2)), ChargeStatus::Full);
        assert_eq!(
            protocol40_charge_status(50, Some(4)),
            ChargeStatus::Charging
        );
        assert_eq!(protocol40_charge_status(100, Some(4)), ChargeStatus::Full);
        assert_eq!(
            protocol40_charge_status(50, Some(5)),
            ChargeStatus::Charging
        );
        assert_eq!(protocol40_charge_status(50, Some(6)), ChargeStatus::Unknown);
        assert_eq!(protocol40_charge_status(50, None), ChargeStatus::Unknown);
    }

    #[test]
    fn razer_report02_collection_and_spec_matching() {
        let make = |pid, usage_page, usage, input_len, output_len| HidDeviceEntry {
            path: Vec::new(),
            path_str: String::new(),
            vid: RAZER_VID,
            pid,
            usage_page,
            usage,
            input_len,
            output_len,
            feature_len: 0,
            product: String::new(),
            container_id: None,
        };

        assert!(find_razer_report02_spec(&make(0x0565, 0xFF14, 1, 64, 64)).is_some());
        assert!(find_razer_report02_spec(&make(0x0565, 0xFF00, 1, 64, 64)).is_some());
        assert!(find_razer_report02_spec(&make(0x056E, 0xFF14, 1, 64, 64)).is_some());
        assert!(find_razer_report02_spec(&make(0x056E, 0xFF00, 1, 64, 64)).is_some());

        assert!(find_razer_report02_spec(&make(0x0574, 0xFF14, 1, 64, 64)).is_some());
        assert!(find_razer_report02_spec(&make(0x0574, 0xFF00, 1, 64, 64)).is_none());
        assert!(find_razer_report02_spec(&make(0x0574, 0xFF13, 1, 62, 62)).is_none());

        assert!(find_razer_report02_spec(&make(0x0568, 0xFF00, 1, 64, 64)).is_some());
        assert!(find_razer_report02_spec(&make(0x0567, 0xFF14, 1, 64, 64)).is_some());
        assert!(find_razer_report02_spec(&make(0x056C, 0xFF14, 1, 64, 64)).is_some());
        assert!(find_razer_report02_spec(&make(0x0588, 0xFF14, 1, 64, 64)).is_some());
        assert!(find_razer_report02_spec(&make(0x0587, 0xFF14, 1, 64, 64)).is_some());
    }

    #[test]
    fn razer_report02_frames_replies_and_status() {
        let req = razer_report02_request(0x60, RAZER_R02_ROUTE_HEADSET, RAZER_R02_CMD_BATTERY);
        assert_eq!(&req[..11], &[2, 0, 0x60, 0, 0, 0, 4, 0, 0, 0x80, 0x21]);
        assert_eq!(req[62], req[0..62].iter().fold(0u8, |crc, &b| crc ^ b));

        let tx1 = next_razer_r02_tx(true);
        let tx2 = next_razer_r02_tx(true);
        assert_eq!(tx1 & 0xE0, 0x60);
        assert_eq!(tx2 & 0xE0, 0x60);
        assert_ne!(tx1, tx2);
        assert_eq!(next_razer_r02_tx(false), 0x60);

        // Valid strict Chroma reply (xor over 1..62).
        let mut chroma = [0u8; 64];
        chroma[..14].copy_from_slice(&[2, 2, 0x60, 0, 0, 0, 5, 0, 0x80, 0x80, 0x21, 1, 1, 88]);
        chroma[62] = chroma[1..62].iter().fold(0u8, |crc, &b| crc ^ b);
        assert_eq!(
            razer_report02_reply(&chroma, 0x60, 0x80, 0x21, true),
            Some(Ok(88))
        );

        // Wrong f[8] rejected in strict Chroma mode.
        let mut bad_chroma = chroma;
        bad_chroma[8] = 0x00;
        bad_chroma[62] = bad_chroma[1..62].iter().fold(0u8, |crc, &b| crc ^ b);
        assert_eq!(
            razer_report02_reply(&bad_chroma, 0x60, 0x80, 0x21, true),
            None
        );

        // Wrong f[12] rejected in strict Chroma mode.
        let mut bad_chroma_len = chroma;
        bad_chroma_len[12] = 0x02;
        bad_chroma_len[62] = bad_chroma_len[1..62].iter().fold(0u8, |crc, &b| crc ^ b);
        assert_eq!(
            razer_report02_reply(&bad_chroma_len, 0x60, 0x80, 0x21, true),
            None
        );

        // Wired route 0x00 accepts reply route 0x80 and xor over 0..62.
        let mut wired_reply = chroma;
        wired_reply[62] = wired_reply[0..62].iter().fold(0u8, |crc, &b| crc ^ b);
        assert_eq!(
            razer_report02_reply(&wired_reply, 0x60, 0x00, 0x21, false),
            Some(Ok(88))
        );

        // Busy statuses reported as Err.
        for busy in [0x01, 0x03] {
            let mut b = chroma;
            b[1] = busy;
            b[62] = b[1..62].iter().fold(0u8, |crc, &b| crc ^ b);
            assert_eq!(
                razer_report02_reply(&b, 0x60, 0x80, 0x21, false),
                Some(Err(busy))
            );
        }

        // Offline 0xFF value passed back as Ok(0xFF) so caller filters <= 100.
        let mut offline = chroma;
        offline[13] = 0xFF;
        offline[62] = offline[1..62].iter().fold(0u8, |crc, &b| crc ^ b);
        assert_eq!(
            razer_report02_reply(&offline, 0x60, 0x80, 0x21, false),
            Some(Ok(0xFF))
        );

        // Status mapping, including Kraken V4 Pro USB cable_charges fallback.
        assert_eq!(
            razer_report02_status(50, Some(0), false),
            ChargeStatus::Discharging
        );
        assert_eq!(
            razer_report02_status(50, Some(1), false),
            ChargeStatus::Charging
        );
        assert_eq!(
            razer_report02_status(100, Some(1), false),
            ChargeStatus::Full
        );
        assert_eq!(
            razer_report02_status(50, Some(0xFF), false),
            ChargeStatus::Unknown
        );
        assert_eq!(
            razer_report02_status(50, None, false),
            ChargeStatus::Unknown
        );
        assert_eq!(
            razer_report02_status(50, None, true),
            ChargeStatus::Charging
        );
        assert_eq!(razer_report02_status(100, None, true), ChargeStatus::Full);
    }
}
