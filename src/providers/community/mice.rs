use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

/// Parse Endgame Gear (`0x3367`) feature report response (`A1 01 ... [battery_byte at offset 16]`).
pub(crate) fn parse_endgame_gear_reply(buf: &[u8]) -> Option<u8> {
    let start = if buf.first() == Some(&0x00) { 1 } else { 0 };
    let pkt = buf.get(start..)?;
    if pkt.len() <= 16 || pkt[0] != 0xA1 || pkt[1] != 0x01 {
        return None;
    }
    let pct = pkt[16];
    (pct <= 100).then_some(pct)
}

/// Convert millivolts (3500..=4200 mV) to 0..=100% using a piecewise Li-Ion discharge curve.
pub(crate) fn mv_to_percent(mv: u16) -> u8 {
    const CURVE: &[(u16, u8)] = &[
        (4150, 100),
        (4050, 88),
        (3950, 72),
        (3860, 52),
        (3780, 32),
        (3700, 15),
        (3550, 3),
        (3500, 0),
    ];
    if mv >= CURVE[0].0 {
        return 100;
    }
    if mv <= CURVE[CURVE.len() - 1].0 {
        return 0;
    }
    for w in CURVE.windows(2) {
        let (v_hi, p_hi) = w[0];
        let (v_lo, p_lo) = w[1];
        if mv >= v_lo {
            let num = (mv - v_lo) as u32 * (p_hi - p_lo) as u32;
            let den = (v_hi - v_lo) as u32;
            return p_lo + (num / den) as u8;
        }
    }
    0
}

/// Parse Finalmouse ULX (`0x361D`) voltage reply containing `[0x05, 0x04, 0x05, 0x02, lo, hi]`.
pub(crate) fn parse_finalmouse_voltage_reply(buf: &[u8]) -> Option<u8> {
    let start = if buf.first() == Some(&0x00) { 1 } else { 0 };
    let pkt = buf.get(start..)?;
    let pos = pkt.windows(4).position(|w| w == [0x05, 0x04, 0x05, 0x02])?;
    let lo = *pkt.get(pos + 4)?;
    let hi = *pkt.get(pos + 5)?;
    let mv = u16::from_le_bytes([lo, hi]);
    if !(3200..=4400).contains(&mv) {
        return None;
    }
    Some(mv_to_percent(mv))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct StarlightXState {
    pub percent: Option<u8>,
    pub mv: Option<u16>,
    pub charging: Option<bool>,
    pub linked: Option<bool>,
}

impl StarlightXState {
    pub(crate) fn has_battery(&self) -> bool {
        self.percent.is_some() || self.mv.is_some()
    }

    pub(crate) fn resolve(&self) -> Option<(Option<u8>, ChargeStatus)> {
        if self.linked == Some(false) {
            return Some((None, ChargeStatus::Sleeping));
        }
        let pct = match (self.percent, self.mv) {
            (Some(p @ 1..=u8::MAX), _) => Some(p),
            (_, Some(mv)) => Some(mv_to_percent(mv)),
            (Some(0), None) => Some(0),
            (None, None) => None,
        }?;
        let status = match self.charging {
            Some(true) if pct >= 100 => ChargeStatus::Full,
            Some(true) => ChargeStatus::Charging,
            _ => ChargeStatus::Discharging,
        };
        Some((Some(pct), status))
    }
}

/// Apply one Finalmouse Starlight X (`361D:0300`/`0301`) input report `0x02`
/// (`[0x02, 2 + n, cmd, n, payload...]`) to the accumulated burst state.
pub(crate) fn apply_finalmouse_starlight_x_report(buf: &[u8], state: &mut StarlightXState) -> bool {
    if buf.len() < 4 || buf[0] != 0x02 {
        return false;
    }
    let total_len = buf[1] as usize;
    let cmd = buf[2];
    let payload_len = buf[3] as usize;
    if total_len < 2 + payload_len || 4 + payload_len > buf.len() {
        return false;
    }
    let payload = &buf[4..4 + payload_len];
    match cmd {
        0x26 => {
            let mut updated = false;
            if let Some(&pct) = payload.first()
                && pct <= 100
            {
                state.percent = Some(pct);
                updated = true;
            }
            if payload.len() >= 3 {
                let mv = u16::from_le_bytes([payload[1], payload[2]]);
                if (3200..=4400).contains(&mv) {
                    state.mv = Some(mv);
                    updated = true;
                }
            }
            updated
        }
        0x25 => {
            if let Some(&flag) = payload.first() {
                state.charging = Some(flag != 0);
                true
            } else {
                false
            }
        }
        0x24 => {
            if let Some(&flag) = payload.first() {
                state.linked = Some(flag != 0);
                true
            } else {
                false
            }
        }
        0x05 => {
            if payload.len() >= 2 {
                let mv = u16::from_le_bytes([payload[0], payload[1]]);
                if (3200..=4400).contains(&mv) {
                    state.mv = Some(mv);
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

/// Parse Keychron M-series (`0x3434`) wireless mouse battery reply (`0xB4`).
pub(crate) fn parse_keychron_mouse_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    let start = if buf.first() == Some(&0x00) { 1 } else { 0 };
    let pkt = buf.get(start..)?;
    if pkt.len() < 4 || pkt[0] != 0xB4 {
        return None;
    }
    let pct = pkt[1];
    if pct > 100 {
        return None;
    }
    let charging = pkt[2] == 1;
    let status = if charging {
        if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Discharging
    };
    Some((pct, status))
}

fn parse_keychron_8k_mouse_reply(report: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    let payload = report.strip_prefix(&[0]).unwrap_or(report);
    if !payload.starts_with(&[0xB4, 0x06]) {
        return None;
    }
    let raw = *payload.get(20)?;
    let pct = raw & 0x7F;
    let charging = (raw & 0x80) != 0;
    if pct > 100 || (charging && pct == 0) {
        return None;
    }
    if raw == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let status = if charging {
        if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Unknown
    };
    Some((Some(pct), status))
}

pub(super) fn keychron_8k_connection(pid: u16) -> Option<ConnectionType> {
    match pid {
        0xD048 | 0xD049 | 0xD09D => Some(ConnectionType::Usb),
        0xD028 | 0xD05A => Some(ConnectionType::Wireless24G),
        _ => None,
    }
}

pub(super) fn is_keychron_8k_collection(entry: &HidDeviceEntry) -> bool {
    if entry.usage_page != 0xFFC1
        || entry.usage != 1
        || entry.input_len != 64
        || entry.output_len != 64
    {
        return false;
    }
    let iface = crate::diagnostics::interface_name(&entry.path_str);
    let allow_mi01 = matches!(entry.pid, 0xD05A | 0xD09D);
    iface
        .split('&')
        .any(|component| component == "mi_04" || (allow_mi01 && component == "mi_01"))
}

pub(super) fn is_keychron_mouse_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.contains("mouse")
        || l.contains("m1")
        || l.contains("m2")
        || l.contains("m3")
        || l.contains("m4")
        || l.contains("m5")
        || l.contains("m6")
        || l.contains("m7")
        || l.contains("lemokey")
        || l.contains("turbolink")
        || l.contains("ultra-link")
}

pub(super) fn poll_endgame_gear(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.feature_len < 17 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(64, 65);
    let mut req = vec![0u8; len];
    let has_rep_id = len >= 65;
    let off = usize::from(has_rep_id);
    req[off] = 0xA1;
    req[off + 1] = 0xB4;
    if !handle.set_feature(&req) {
        return None;
    }
    if !crate::hid_util::sleep_for_poll(200) {
        return None;
    }

    let mut resp = vec![0u8; len];
    for attempt in 0..2 {
        if handle.get_feature(&mut resp) {
            if let Some(pct) = parse_endgame_gear_reply(&resp) {
                let name = if entry.product.trim().is_empty() {
                    "Endgame Gear Wireless Mouse".to_string()
                } else {
                    entry.product.trim().to_string()
                };
                return Some(DeviceBattery {
                    id: entry.stable_id(format!("endgame:{:04x}", entry.pid)),
                    name,
                    kind: DeviceKind::Mouse,
                    connection: ConnectionType::Wireless24G,
                    percent: Some(pct),
                    status: ChargeStatus::Discharging,
                    container_id: entry.container_id.clone(),
                    eta_minutes: None,
                    since_charge_mins: None,
                    battery_parts: None,
                    history_points: Vec::new(),
                    last_seen: Instant::now(),
                });
            }
            // Retry once if status byte was 0x03 (busy)
            let s_idx = usize::from(resp.first() == Some(&0x00)) + 1;
            if attempt == 0 && resp.get(s_idx) == Some(&0x03) {
                if !crate::hid_util::sleep_for_poll(180) {
                    break;
                }
                continue;
            }
        }
        break;
    }
    None
}

fn poll_finalmouse_starlight_x(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    let handle = HidHandle::open_rw_overlapped(&entry.path)?;
    handle.flush_queue();
    let out_len = (entry.output_len as usize).max(64);
    let mut req1 = vec![0u8; out_len];
    req1[..4].copy_from_slice(&[0x01, 0x02, 0xB9, 0x00]);
    let w1 = handle.write_overlapped(&req1, 150);

    let mut req2 = vec![0u8; out_len];
    req2[..4].copy_from_slice(&[0x01, 0x02, 0xE0, 0x00]);
    let w2 = handle.write_overlapped(&req2, 150);

    if !w1 && !w2 {
        return None;
    }

    let mut deadline = Instant::now() + Duration::from_millis(1000);
    let mut shortened = false;
    let mut state = StarlightXState::default();
    let mut resp = vec![0u8; (entry.input_len as usize).max(64)];

    while Instant::now() < deadline {
        let rem = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(250) as u32;
        if rem == 0 {
            break;
        }
        let t0 = Instant::now();
        match handle.read_overlapped(&mut resp, rem) {
            Some(n) => {
                apply_finalmouse_starlight_x_report(&resp[..n], &mut state);
                if !shortened && state.has_battery() {
                    shortened = true;
                    deadline = deadline.min(Instant::now() + Duration::from_millis(150));
                }
            }
            None => {
                if shortened
                    || state.linked == Some(false)
                    || t0.elapsed() < Duration::from_millis(15)
                {
                    break;
                }
            }
        }
    }

    let (percent, status) = state.resolve()?;
    let name = if entry.product.trim().is_empty() {
        "Finalmouse StarlightX".to_string()
    } else {
        entry.product.trim().to_string()
    };
    Some(DeviceBattery {
        id: entry.stable_id(format!("finalmouse:{:04x}", entry.pid)),
        name,
        kind: DeviceKind::Mouse,
        connection: ConnectionType::Wireless24G,
        percent,
        status,
        container_id: entry.container_id.clone(),
        eta_minutes: None,
        since_charge_mins: None,
        battery_parts: None,
        history_points: Vec::new(),
        last_seen: Instant::now(),
    })
}

pub(super) fn poll_finalmouse(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if matches!(entry.pid, 0x0310 | 0x0311) {
        return None;
    }
    if matches!(entry.pid, 0x0300 | 0x0301) {
        return poll_finalmouse_starlight_x(entry);
    }
    let handle = HidHandle::open_rw_overlapped(&entry.path)?;
    handle.flush_queue();
    let out_len = (entry.output_len as usize).max(64);
    let mut wrote = false;
    if entry.output_len == 64 {
        let mut req = vec![0u8; out_len];
        req[..4].copy_from_slice(&[0x04, 0x02, 0x85, 0x00]);
        wrote = handle.write_overlapped(&req, 150);
    }
    if !wrote {
        let mut req = vec![0u8; out_len];
        req[0] = 0x00;
        req[1] = 0x05;
        req[2] = 0x04;
        if !handle.write_overlapped(&req, 150) {
            return None;
        }
    }
    let mut resp = vec![0u8; (entry.input_len as usize).max(64)];
    let n = handle.read_overlapped(&mut resp, 180)?;
    let pct = parse_finalmouse_voltage_reply(&resp[..n])?;
    let is_wired = entry.pid == 0x0102 || entry.product.to_ascii_lowercase().contains("wired");
    let name = if entry.product.trim().is_empty() {
        "Finalmouse UltralightX".to_string()
    } else {
        entry.product.trim().to_string()
    };
    Some(DeviceBattery {
        id: entry.stable_id(format!("finalmouse:{:04x}", entry.pid)),
        name,
        kind: DeviceKind::Mouse,
        connection: if is_wired {
            ConnectionType::Usb
        } else {
            ConnectionType::Wireless24G
        },
        percent: Some(pct),
        status: if is_wired {
            ChargeStatus::Charging
        } else {
            ChargeStatus::Discharging
        },
        container_id: entry.container_id.clone(),
        eta_minutes: None,
        since_charge_mins: None,
        battery_parts: None,
        history_points: Vec::new(),
        last_seen: Instant::now(),
    })
}

/// The AJAZZ 2.4G 8K receiver (`3151:5007` / `3151:402D`, shared by the AJ179APEX / AM Infinity 8K
/// AJ-series docks) exposes a vendor feature collection `FFFF:0002`.
pub(super) fn poll_ajazz_8k_receiver(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if (entry.usage_page, entry.usage) != (0xFFFF, 0x0002) || entry.feature_len < 8 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(8, 65);

    let mut wake = vec![0u8; len];
    wake[0] = 0xF7;
    handle.set_feature(&wake);

    let mut last_raw: Option<Vec<u8>> = None;
    let mut reading = None;
    let mut buf = vec![0u8; len];
    buf[0] = 0x05;
    if handle.get_feature(&mut buf) {
        reading = parse_ajazz_8k_reply(&buf);
        if reading.is_none() {
            last_raw = Some(buf.iter().take(10).copied().collect());
        }
    }
    if reading.is_none() && len == 65 {
        let mut query = [0u8; 65];
        query[1] = 0xF7;
        query[8] = 8;
        if handle.set_feature(&query) && crate::hid_util::sleep_for_poll(20) {
            let mut reply = [0u8; 65];
            if handle.get_feature(&mut reply) {
                reading = super::super::oem::parse_royuan(&reply)
                    .and_then(|(pct, status)| pct.map(|p| (p, status)));
                if reading.is_none() && last_raw.is_none() {
                    last_raw = Some(reply.iter().take(10).copied().collect());
                }
            }
        }
    }
    let Some((pct, status)) = reading else {
        if let Some(raw) = last_raw {
            let hex: Vec<String> = raw.iter().map(|b| format!("{b:02X}")).collect();
            crate::diagnostics::protocol_result(&entry.path, || {
                format!("AJAZZ 8K rx={}", hex.join(" "))
            });
        }
        return None;
    };
    let name = if entry.product.trim().is_empty() {
        "AJAZZ Wireless Mouse".to_string()
    } else {
        entry.product.trim().to_string()
    };
    Some(DeviceBattery {
        id: entry.stable_id(format!("ajazz8k:{:04x}", entry.pid)),
        name,
        kind: DeviceKind::Mouse,
        connection: ConnectionType::Wireless24G,
        percent: Some(pct),
        status,
        container_id: entry.container_id.clone(),
        eta_minutes: None,
        since_charge_mins: None,
        battery_parts: None,
        history_points: Vec::new(),
        last_seen: Instant::now(),
    })
}

fn parse_ajazz_8k_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    if buf.len() < 8 || buf[0] != 0x05 {
        return None;
    }
    let pct = buf[3];
    if (1..=100).contains(&pct) {
        Some((pct, ChargeStatus::Unknown))
    } else {
        None
    }
}

pub(super) fn poll_keychron_mouse(
    entry: &HidDeviceEntry,
    eight_k: Option<ConnectionType>,
) -> Option<DeviceBattery> {
    let handle = HidHandle::open_rw_overlapped(&entry.path)?;
    let mut req = vec![0; usize::from(entry.output_len).max(64)];
    req[..2].copy_from_slice(&[0xB3, 0x06]);
    let mut resp = vec![0; usize::from(entry.input_len).max(64)];
    let (percent, status) = if eight_k.is_some() {
        super::super::oem::interrupt_query(
            &handle,
            &req,
            &mut resp,
            500,
            parse_keychron_8k_mouse_reply,
        )?
    } else {
        handle.flush_queue();
        if !handle.write_overlapped(&req, 150) {
            return None;
        }
        let n = handle.read_overlapped(&mut resp, 180)?;
        let (pct, st) = parse_keychron_mouse_reply(&resp[..n])?;
        (Some(pct), st)
    };
    let name = if entry.product.trim().is_empty() {
        match entry.pid {
            0xD048 => "Keychron M5 8K",
            0xD049 => "Keychron M6 8K",
            0xD028 => "Keychron Ultra-Link 8K",
            0xD05A => "Keychron TurboLink 8K",
            0xD09D => "Keychron G6 HE 8K",
            _ => "Keychron Wireless Mouse",
        }
        .to_owned()
    } else {
        entry.product.trim().to_string()
    };
    Some(DeviceBattery {
        id: entry.stable_id(format!("keychron:{:04x}", entry.pid)),
        name,
        kind: DeviceKind::Mouse,
        connection: eight_k.unwrap_or(ConnectionType::Wireless24G),
        percent,
        status,
        container_id: entry.container_id.clone(),
        eta_minutes: None,
        since_charge_mins: None,
        battery_parts: None,
        history_points: Vec::new(),
        last_seen: Instant::now(),
    })
}

pub(crate) fn parse_vgn_turbo_reply(buf: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    let pkt = if buf.first() == Some(&0x00) && buf.len() >= 22 {
        &buf[1..]
    } else {
        buf
    };
    if pkt.len() < 21 || pkt[0] != 0xB4 || pkt[1] != 0x06 {
        return None;
    }
    let val = pkt[20] & 0x7F;
    if val == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    (val <= 100).then_some((Some(val), ChargeStatus::Unknown))
}

pub(super) fn poll_vgn_dragonfly_turbo(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if !matches!(
        entry.pid,
        0x1A20..=0x1A23 | 0x1A35 | 0x1A36 | 0x1A3B | 0x1A3C | 0x1A3E
    ) || (entry.usage_page, entry.usage) != (0xFFC1, 0x0001)
        || entry.input_len != 64
        || entry.output_len != 64
    {
        return None;
    }
    let handle = HidHandle::open_rw_overlapped(&entry.path)?;
    handle.flush_queue();
    let mut req = [0u8; 64];
    req[0] = 0xB3;
    req[1] = 0x06;
    if !handle.write_overlapped(&req, 180) {
        return None;
    }
    let mut resp = [0u8; 64];
    for _ in 0..3 {
        let n = handle.read_overlapped(&mut resp, 220)?;
        if let Some((percent, status)) = parse_vgn_turbo_reply(&resp[..n]) {
            let name = if entry.product.trim().is_empty() {
                "VGN Dragonfly Turbo".to_owned()
            } else {
                entry.product.trim().to_owned()
            };
            return Some(DeviceBattery {
                id: entry.stable_id(format!("vgn:{:04x}", entry.pid)),
                name,
                kind: DeviceKind::Mouse,
                connection: ConnectionType::Wireless24G,
                percent,
                status,
                container_id: entry.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::VID_KEYCHRON;
    use super::*;

    #[test]
    fn parses_endgame_gear_battery_report() {
        let mut pkt = [0u8; 65];
        pkt[1] = 0xA1;
        pkt[2] = 0x01;
        pkt[17] = 72;
        assert_eq!(parse_endgame_gear_reply(&pkt), Some(72));

        pkt[2] = 0x03;
        assert_eq!(parse_endgame_gear_reply(&pkt), None);
    }

    #[test]
    fn parses_finalmouse_voltage_to_percent() {
        let mut pkt = [0u8; 64];
        pkt[0] = 0x05;
        pkt[1] = 0x04;
        pkt[2] = 0x05;
        pkt[3] = 0x02;
        let bytes = 4196u16.to_le_bytes();
        pkt[4] = bytes[0];
        pkt[5] = bytes[1];
        assert_eq!(parse_finalmouse_voltage_reply(&pkt), Some(100));

        let bytes_mid = 3860u16.to_le_bytes();
        pkt[4] = bytes_mid[0];
        pkt[5] = bytes_mid[1];
        assert_eq!(parse_finalmouse_voltage_reply(&pkt), Some(52));
    }

    #[test]
    fn parses_finalmouse_starlight_x_status_burst() {
        let mut state = StarlightXState::default();
        let mv_bytes = 4050u16.to_le_bytes();
        assert!(apply_finalmouse_starlight_x_report(
            &[0x02, 0x05, 0x26, 0x03, 82, mv_bytes[0], mv_bytes[1]],
            &mut state
        ));
        assert!(apply_finalmouse_starlight_x_report(
            &[0x02, 0x03, 0x25, 0x01, 0x01],
            &mut state
        ));
        assert!(apply_finalmouse_starlight_x_report(
            &[0x02, 0x03, 0x24, 0x01, 0x01],
            &mut state
        ));
        assert_eq!(state.resolve(), Some((Some(82), ChargeStatus::Charging)));

        assert!(apply_finalmouse_starlight_x_report(
            &[0x02, 0x05, 0x26, 0x03, 100, mv_bytes[0], mv_bytes[1]],
            &mut state
        ));
        assert_eq!(state.resolve(), Some((Some(100), ChargeStatus::Full)));

        assert!(apply_finalmouse_starlight_x_report(
            &[0x02, 0x03, 0x24, 0x01, 0x00],
            &mut state
        ));
        assert_eq!(state.resolve(), Some((None, ChargeStatus::Sleeping)));

        let mut volt_state = StarlightXState::default();
        let mv_mid = 3860u16.to_le_bytes();
        assert!(apply_finalmouse_starlight_x_report(
            &[0x02, 0x04, 0x05, 0x02, mv_mid[0], mv_mid[1]],
            &mut volt_state
        ));
        assert_eq!(
            volt_state.resolve(),
            Some((Some(52), ChargeStatus::Discharging))
        );

        let mut bad_state = StarlightXState::default();
        assert!(!apply_finalmouse_starlight_x_report(
            &[0x05, 0x05, 0x26, 0x03, 82, 0x00, 0x10],
            &mut bad_state
        ));
        assert!(!apply_finalmouse_starlight_x_report(
            &[0x02, 0x05, 0x26, 0x03, 82],
            &mut bad_state
        ));
        assert!(!apply_finalmouse_starlight_x_report(
            &[0x02, 0x03, 0x26, 0x01, 101],
            &mut bad_state
        ));
        assert!(!apply_finalmouse_starlight_x_report(
            &[0x02, 0x04, 0x05, 0x02, 0x00, 0x05],
            &mut bad_state
        ));
        assert_eq!(bad_state.resolve(), None);
    }

    #[test]
    fn keychron_8k_reads_the_battery_byte_instead_of_the_command_echo() {
        let mut packet = [0; 21];
        packet[..2].copy_from_slice(&[0xB4, 0x06]);
        packet[20] = 100;
        assert_eq!(
            parse_keychron_8k_mouse_reply(&packet),
            Some((Some(100), ChargeStatus::Unknown))
        );
        assert_eq!(parse_keychron_8k_mouse_reply(&packet[..20]), None);
        assert_eq!(
            parse_keychron_8k_mouse_reply(&[&[0], &packet[..]].concat()),
            Some((Some(100), ChargeStatus::Unknown))
        );
        packet[20] = 0x80 | 73;
        assert_eq!(
            parse_keychron_8k_mouse_reply(&packet),
            Some((Some(73), ChargeStatus::Charging))
        );
        packet[20] = 0x80 | 100;
        assert_eq!(
            parse_keychron_8k_mouse_reply(&packet),
            Some((Some(100), ChargeStatus::Full))
        );
        packet[20] = 0;
        assert_eq!(
            parse_keychron_8k_mouse_reply(&packet),
            Some((None, ChargeStatus::Sleeping))
        );
        packet[20] = 0x80;
        assert_eq!(parse_keychron_8k_mouse_reply(&packet), None);
        packet[20] = 101;
        assert_eq!(parse_keychron_8k_mouse_reply(&packet), None);
        packet[20] = 0x80 | 101;
        assert_eq!(parse_keychron_8k_mouse_reply(&packet), None);
        packet[20] = 50;
        packet[1] = 0x07;
        assert_eq!(parse_keychron_8k_mouse_reply(&packet), None);
    }

    #[test]
    fn keychron_8k_uses_only_the_status_interface_and_distinguishes_usb() {
        let mut entry = HidDeviceEntry {
            path: vec![0],
            path_str: r"\\?\hid#vid_3434&pid_d049&mi_04#synthetic".into(),
            vid: VID_KEYCHRON,
            pid: 0xD049,
            usage_page: 0xFFC1,
            usage: 1,
            input_len: 64,
            output_len: 64,
            feature_len: 0,
            product: "Keychron M6 8K".into(),
            container_id: None,
        };
        assert!(is_keychron_8k_collection(&entry));
        assert_eq!(keychron_8k_connection(entry.pid), Some(ConnectionType::Usb));
        assert_eq!(keychron_8k_connection(0xD048), Some(ConnectionType::Usb));
        assert_eq!(
            keychron_8k_connection(0xD028),
            Some(ConnectionType::Wireless24G)
        );
        assert_eq!(
            keychron_8k_connection(0xD05A),
            Some(ConnectionType::Wireless24G)
        );
        assert_eq!(keychron_8k_connection(0xD09D), Some(ConnectionType::Usb));
        assert_eq!(keychron_8k_connection(0xD047), None);
        entry.path_str = entry.path_str.replace("mi_04", "mi_02");
        assert!(!is_keychron_8k_collection(&entry));

        // TurboLink 8K receiver (3434:D05A) exposes 0xFFC1:0x0001 on mi_01.
        entry.pid = 0xD05A;
        entry.product = "Keychron TurboLink 8K".into();
        entry.path_str = r"\\?\hid#vid_3434&pid_d05a&mi_01#synthetic".into();
        assert!(is_keychron_8k_collection(&entry));
        entry.path_str = r"\\?\hid#vid_3434&pid_d05a&mi_02#synthetic".into();
        assert!(!is_keychron_8k_collection(&entry));

        // Wired G6 HE 8K (3434:D09D) accepts mi_01 and mi_04.
        entry.pid = 0xD09D;
        entry.path_str = r"\\?\hid#vid_3434&pid_d09d&mi_01#synthetic".into();
        assert!(is_keychron_8k_collection(&entry));
        entry.path_str = r"\\?\hid#vid_3434&pid_d09d&mi_04#synthetic".into();
        assert!(is_keychron_8k_collection(&entry));
    }

    #[test]
    fn parses_ajazz_8k_receiver_status_report() {
        let full = [0x05, 0x00, 0x00, 0x64, 0x01, 0x01, 0x01, 0x02];
        assert_eq!(
            parse_ajazz_8k_reply(&full),
            Some((100, ChargeStatus::Unknown))
        );
        let half = [0x05, 0x00, 0x00, 0x32, 0x01, 0x01, 0x01, 0x02];
        assert_eq!(
            parse_ajazz_8k_reply(&half),
            Some((50, ChargeStatus::Unknown))
        );
        assert_eq!(parse_ajazz_8k_reply(&[0x05, 0, 0, 0, 1, 1, 1, 2]), None);
        assert_eq!(parse_ajazz_8k_reply(&[0xF7, 0, 0, 0x64, 1, 1, 1, 2]), None);
        assert_eq!(parse_ajazz_8k_reply(&[0x05, 0, 0]), None);

        // Royuan fallback format (report ID 0, status=1, percent=74, linked=1).
        let mut royuan = [0u8; 65];
        royuan[..7].copy_from_slice(&[0x00, 0x01, 74, 0x00, 0x00, 0x00, 0x01]);
        assert_eq!(
            super::super::super::oem::parse_royuan(&royuan),
            Some((Some(74), ChargeStatus::Unknown))
        );
    }

    #[test]
    fn parses_keychron_mouse_and_vgn_turbo_replies() {
        let keychron = [0xB4, 65, 0x00, 0x00];
        assert_eq!(
            parse_keychron_mouse_reply(&keychron),
            Some((65, ChargeStatus::Discharging))
        );
        assert!(is_keychron_mouse_name("Keychron M3 Mini"));
        assert!(is_keychron_mouse_name("Keychron M5"));
        assert!(!is_keychron_mouse_name("Keychron Q1 HE"));
        assert!(!is_keychron_mouse_name("Keychron K2 Max"));

        let mut vgn = [0u8; 64];
        vgn[0] = 0xB4;
        vgn[1] = 0x06;
        vgn[20] = 0x80 | 73;
        assert_eq!(
            parse_vgn_turbo_reply(&vgn),
            Some((Some(73), ChargeStatus::Unknown))
        );
        vgn[20] = 0;
        assert_eq!(
            parse_vgn_turbo_reply(&vgn),
            Some((None, ChargeStatus::Sleeping))
        );
    }
}
