use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

use super::{RAZER_VID, fmt_hex_prefix};
pub(in crate::providers) const BARRACUDA_X_2022_YS_TECH: u16 = 0x0550;
pub(in crate::providers) const BARRACUDA_X_2022_MACRONIX: u16 = 0x0552;
pub(in crate::providers) const BARRACUDA_REPORT_ID_MACRONIX: u8 = 0x01;
pub(in crate::providers) const BARRACUDA_REPORT_ID_YS_TECH: u8 = 0x02;
const BARRACUDA_REPORT_LEN: usize = 64;
const BARRACUDA_CMD_BATTERY: u8 = 0x21;
const BARRACUDA_CMD_CABLE: u8 = 0x2A;
const BARRACUDA_CMD_VOLTAGE: u8 = 0x31;
const BARRACUDA_CMD_SET_ROUTE: u8 = 0xE1;

pub(in crate::providers) fn is_barracuda_x_2022(entry: &HidDeviceEntry) -> bool {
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

pub(in crate::providers) fn barracuda_chunk(report: &[u8], report_id: u8) -> &[u8] {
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
pub(in crate::providers) struct BarracudaFrames {
    buf: Vec<u8>,
}

impl BarracudaFrames {
    pub(in crate::providers) fn feed(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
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

pub(in crate::providers) fn barracuda_parse_link_reply(frame: &[u8], cmd: u8) -> Option<u8> {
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

pub(super) fn poll_barracuda_x_2022(
    dev: &HidDeviceEntry,
    stream: Option<&super::super::wake_events::BarracudaStream>,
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
}
