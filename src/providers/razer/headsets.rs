use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

use super::{RAZER_VID, fmt_hex_prefix};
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

// ---- Avnera Feature 0xFF headsets (BlackShark V2 Pro 2020, Barracuda X 2021, Nari) ----
const AVNERA_HEADSETS: &[(u16, &str, bool)] = &[
    (0x0528, "Razer BlackShark V2 Pro (2020)", false),
    (0x0536, "Razer Barracuda X (2021)", false),
    (0x051C, "Razer Nari", true),
    (0x051A, "Razer Nari Ultimate", true),
    (0x051E, "Razer Nari Essential", true),
];
const AVNERA_REQ: [u8; 9] = [0xFF, 0x0A, 0x00, 0xFD, 0x04, 0x12, 0xF1, 0x02, 0x05];
const AVNERA_FRESH: [u8; 9] = [0xFF, 0x0F, 0x05, 0xFE, 0x12, 0x04, 0x1F, 0x08, 0x05];
const AVNERA_STALE: [u8; 9] = [0xFF, 0x01, 0x00, 0xFE, 0x12, 0x04, 0x1F, 0x08, 0x05];

#[derive(Debug, PartialEq, Eq)]
enum AvneraReading {
    Fresh {
        percent: Option<u8>,
        status: ChargeStatus,
        mv: u16,
    },
    Offline,
    Stale,
}

fn parse_avnera_reply(buf: &[u8], is_nari: bool) -> Option<AvneraReading> {
    if buf.len() >= 15 && buf[..9] == AVNERA_FRESH {
        let mv = u16::from_be_bytes([buf[12], buf[13]]);
        if mv == 0 {
            return Some(AvneraReading::Offline);
        }
        let charging = buf[11] == 0x09 || (is_nari && buf[9] == 0x05);
        let full = buf[11] == 0x06 || (is_nari && buf[9] == 0x06);
        let (percent, status) = if full {
            (Some(100), ChargeStatus::Full)
        } else if charging {
            // Avoid bogus 80% jump some Avnera receivers emit immediately on plug-in.
            (None, ChargeStatus::Charging)
        } else {
            (
                (buf[14] <= 100).then_some(buf[14]),
                ChargeStatus::Discharging,
            )
        };
        Some(AvneraReading::Fresh {
            percent,
            status,
            mv,
        })
    } else if buf.len() >= 9 && buf[..9] == AVNERA_STALE {
        Some(AvneraReading::Stale)
    } else {
        None
    }
}

fn poll_avnera_headset(dev: &HidDeviceEntry, name: &str, is_nari: bool) -> Option<DeviceBattery> {
    if dev.usage_page != 0xFF00 || dev.usage != 0x0001 || dev.feature_len != 64 {
        return None;
    }
    let handle = HidHandle::open_feature(&dev.path)?;
    let mut req = [0u8; 64];
    req[..AVNERA_REQ.len()].copy_from_slice(&AVNERA_REQ);
    if !handle.set_feature(&req) {
        return None;
    }
    let build = |percent: Option<u8>, status: ChargeStatus| DeviceBattery {
        id: dev.stable_id(format!("razer:{:04x}", dev.pid)),
        name: name.to_string(),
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

    let mut reply = [0u8; 64];
    for attempt in 0..5 {
        if !crate::hid_util::sleep_for_poll(100) {
            return None;
        }
        reply.fill(0);
        reply[0] = 0xFF;
        if !handle.get_feature(&mut reply) {
            continue;
        }
        match parse_avnera_reply(&reply, is_nari) {
            Some(AvneraReading::Fresh {
                percent,
                status,
                mv,
            }) => {
                crate::diagnostics::protocol_result(&dev.path, || {
                    format!("Avnera {:04X} {mv}mV {:?} {percent:?}%", dev.pid, status)
                });
                return Some(build(percent, status));
            }
            Some(AvneraReading::Offline) => {
                crate::diagnostics::protocol_result(&dev.path, || {
                    format!("Avnera {:04X} offline (0mV)", dev.pid)
                });
                return Some(build(None, ChargeStatus::Disconnected));
            }
            Some(AvneraReading::Stale) if attempt == 4 => {
                crate::diagnostics::protocol_result(&dev.path, || {
                    format!("Avnera {:04X} stale", dev.pid)
                });
                return Some(build(None, ChargeStatus::Disconnected));
            }
            _ => {}
        }
    }
    None
}

// ---- Airoha PA Bridge headsets (BlackShark V2 Pro 2023, Barracuda Pro) ----
struct PaBridgeSpec {
    pid: u16,
    name: &'static str,
    report_id: u8,
    double_wake: bool,
    remote_wait_ms: u64,
    timeout_ms: u64,
}

const PA_BRIDGE_HEADSETS: &[PaBridgeSpec] = &[
    PaBridgeSpec {
        pid: 0x0555,
        name: "Razer BlackShark V2 Pro (2023)",
        report_id: 0x02,
        double_wake: true,
        remote_wait_ms: 35,
        timeout_ms: 150,
    },
    PaBridgeSpec {
        pid: 0x053A,
        name: "Razer Barracuda Pro",
        report_id: 0x01,
        double_wake: false,
        remote_wait_ms: 50,
        timeout_ms: 300,
    },
];

fn pa_bridge_frame(report_id: u8, kind: u8, body: &[u8]) -> [u8; 64] {
    let (at, seq) = if report_id == 0x02 {
        (5, 0x00)
    } else {
        (3, 0x08)
    };
    let mut f = [0u8; 64];
    f[0] = report_id;
    f[1] = 0x80;
    f[2] = (4 + body.len()) as u8;
    f[at..at + 4].copy_from_slice(&[0x50, 0x41, kind, seq]);
    f[at + 4..at + 4 + body.len()].copy_from_slice(body);
    f
}

fn pa_bridge_value(frame: &[u8], report_id: u8, cmd_id: u8) -> Option<u8> {
    let at = if report_id == 0x02 { 2 } else { 3 };
    if frame.len() <= at + 13
        || frame[0] != report_id
        || (report_id != 0x02 && frame[1] != 0x80)
        || frame[at] != 0x50
        || frame[at + 1] != 0x49
        || frame[at + 10] != cmd_id
        || frame[at + 11] != 0x01
        || frame[at + 12] < 1
    {
        return None;
    }
    Some(frame[at + 13])
}

fn poll_pa_bridge_headset(dev: &HidDeviceEntry, spec: &PaBridgeSpec) -> Option<DeviceBattery> {
    if dev.usage_page != 0xFF00 || dev.input_len != 64 || dev.output_len != 64 {
        return None;
    }
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let send_remote = |on: bool| -> bool {
        let f = pa_bridge_frame(spec.report_id, 0x0E, &[0x02, 0xE1, u8::from(on)]);
        let ok = handle.write_overlapped(&f, 200);
        let _ = crate::hid_util::sleep_for_poll(spec.remote_wait_ms);
        ok
    };

    let mut rbuf = [0u8; 64];
    let mut query = |cmd_id: u8| -> Option<u8> {
        let req = pa_bridge_frame(spec.report_id, 0x08, &[0x03, cmd_id, 0x00, 0x00]);
        for _ in 0..3 {
            if crate::hid_util::poll_stopped() {
                return None;
            }
            if spec.double_wake && !send_remote(true) {
                return None;
            }
            if !handle.write_overlapped(&req, 200) {
                return None;
            }
            let deadline = Instant::now() + Duration::from_millis(spec.timeout_ms);
            while Instant::now() < deadline && !crate::hid_util::poll_stopped() {
                let rem = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(u128::from(spec.timeout_ms)) as u32;
                let Some(n) = handle.read_overlapped(&mut rbuf, rem.max(1)) else {
                    break;
                };
                if let Some(v) = pa_bridge_value(&rbuf[..n], spec.report_id, cmd_id) {
                    return Some(v);
                }
            }
        }
        None
    };

    let result = if send_remote(true) {
        let level = query(0x21).filter(|&v| v <= 100);
        let charging = if level.is_some() { query(0x2A) } else { None };
        (level, charging)
    } else {
        (None, None)
    };
    // Always restore local mode on the receiver before leaving.
    let _ = send_remote(false);

    let (level, charging) = result;
    crate::diagnostics::protocol_result(&dev.path, || {
        format!("PA {:04X} batt={level:?} chg={charging:?}", dev.pid)
    });

    let (percent, status) = match (level, charging) {
        (Some(pct), Some(0)) => (Some(pct), ChargeStatus::Discharging),
        (Some(pct), Some(_)) => (
            Some(pct),
            if pct >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            },
        ),
        (Some(pct), None) => (Some(pct), ChargeStatus::Unknown),
        (None, _) => (None, ChargeStatus::Disconnected),
    };

    Some(DeviceBattery {
        id: dev.stable_id(format!("razer:{:04x}", dev.pid)),
        name: spec.name.to_string(),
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
    })
}

pub(super) fn poll_specialized_headset(
    dev: &HidDeviceEntry,
    hid_devices: &[HidDeviceEntry],
) -> Option<Option<DeviceBattery>> {
    if matches!(dev.pid, BLACKSHARK_V3_X_RECEIVER | BLACKSHARK_V3_X_USB) {
        return Some(poll_blackshark_v3_x(dev));
    }
    if matches!(dev.pid, BARRACUDA_V2_PRO_RECEIVER | BARRACUDA_V2_PRO_USB) {
        return Some(poll_barracuda_v2_pro(dev));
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
                return Some(None);
            }
            return Some(poll_razer_report02(dev, spec));
        }
        return Some(None);
    }
    if let Some(&(_, name, is_nari)) = AVNERA_HEADSETS.iter().find(|&&(p, _, _)| p == dev.pid) {
        return Some(poll_avnera_headset(dev, name, is_nari));
    }
    if let Some(spec) = PA_BRIDGE_HEADSETS.iter().find(|s| s.pid == dev.pid) {
        return Some(poll_pa_bridge_headset(dev, spec));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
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
    #[test]
    fn avnera_headset_reply_parsing() {
        let mut fresh = [0u8; 64];
        fresh[..9].copy_from_slice(&AVNERA_FRESH);
        fresh[11] = 0x01;
        fresh[12..14].copy_from_slice(&3850u16.to_be_bytes());
        fresh[14] = 65;
        assert_eq!(
            parse_avnera_reply(&fresh, false),
            Some(AvneraReading::Fresh {
                percent: Some(65),
                status: ChargeStatus::Discharging,
                mv: 3850,
            })
        );

        // Charging hides the bogus jumped percentage on Avnera receivers.
        fresh[11] = 0x09;
        fresh[14] = 80;
        assert_eq!(
            parse_avnera_reply(&fresh, false),
            Some(AvneraReading::Fresh {
                percent: None,
                status: ChargeStatus::Charging,
                mv: 3850,
            })
        );

        // Full state reports 100% Full.
        fresh[11] = 0x06;
        assert_eq!(
            parse_avnera_reply(&fresh, false),
            Some(AvneraReading::Fresh {
                percent: Some(100),
                status: ChargeStatus::Full,
                mv: 3850,
            })
        );

        // Nari uses byte 9 for charging/full.
        fresh[11] = 0x01;
        fresh[9] = 0x05;
        assert_eq!(
            parse_avnera_reply(&fresh, true),
            Some(AvneraReading::Fresh {
                percent: None,
                status: ChargeStatus::Charging,
                mv: 3850,
            })
        );

        // 0 mV means headset is off.
        fresh[12..14].copy_from_slice(&0u16.to_be_bytes());
        assert_eq!(
            parse_avnera_reply(&fresh, false),
            Some(AvneraReading::Offline)
        );

        // Stale header.
        let mut stale = [0u8; 64];
        stale[..9].copy_from_slice(&AVNERA_STALE);
        assert_eq!(
            parse_avnera_reply(&stale, false),
            Some(AvneraReading::Stale)
        );
    }

    #[test]
    fn pa_bridge_frames_and_replies() {
        let v2_on = pa_bridge_frame(0x02, 0x0E, &[0x02, 0xE1, 0x01]);
        assert_eq!(
            &v2_on[..12],
            &[
                0x02, 0x80, 0x07, 0, 0, 0x50, 0x41, 0x0E, 0, 0x02, 0xE1, 0x01
            ]
        );

        let bp_batt = pa_bridge_frame(0x01, 0x08, &[0x03, 0x21, 0x00, 0x00]);
        assert_eq!(
            &bp_batt[..11],
            &[0x01, 0x80, 0x08, 0x50, 0x41, 0x08, 0x08, 0x03, 0x21, 0, 0]
        );

        let mut v2_reply = [0u8; 64];
        v2_reply[..16].copy_from_slice(&[
            0x02, 0x0E, 0x50, 0x49, 0x08, 0xE6, 0xF7, 0x0E, 0x2D, 0, 0x04, 0, 0x21, 0x01, 0x01, 59,
        ]);
        assert_eq!(pa_bridge_value(&v2_reply, 0x02, 0x21), Some(59));
        assert_eq!(pa_bridge_value(&v2_reply, 0x02, 0x2A), None);

        // Unsolicited push (op == 0x02) must be rejected.
        v2_reply[13] = 0x02;
        assert_eq!(pa_bridge_value(&v2_reply, 0x02, 0x21), None);

        let mut bp_reply = [0u8; 64];
        bp_reply[..17].copy_from_slice(&[
            0x01, 0x80, 0x0E, 0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 0x04, 0, 0x21, 0x01, 0x01, 34,
        ]);
        assert_eq!(pa_bridge_value(&bp_reply, 0x01, 0x21), Some(34));
    }
}
