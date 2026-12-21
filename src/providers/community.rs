use std::collections::HashSet;
use std::thread;
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const VID_ENDGAME_GEAR: u16 = 0x3367;
const VID_FINALMOUSE: u16 = 0x361D;
const VID_YICHIP_AKKO: u16 = 0x3151;
const VID_KEYCHRON: u16 = 0x3434;
const VID_APPLE_USB: u16 = 0x05AC;
const VID_APPLE_BT: u16 = 0x004C;
const VID_NUPHY: u16 = 0x19F5;
const VID_HARMAN: u16 = 0x0ECB;
const VID_VGN: u16 = 0x391D;
const VID_LOGITECH_ASTRO: u16 = 0x046D;
const VID_JABRA: u16 = 0x0B0E;
const VID_ALIENWARE: u16 = 0x413C;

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

/// Parse Akko / MonsGeek / EPOMAKER (`0x3151`) Yichip/RongYuan feature report.
pub(crate) fn parse_yichip_3151_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    if buf.len() < 6 {
        return None;
    }
    // Skip leading report ID (0x00, 0xF7, or 0x83) if present
    let pkt = if matches!(buf[0], 0x00 | 0xF7 | 0x83) && buf.len() >= 7 {
        &buf[1..]
    } else {
        buf
    };
    if pkt.iter().all(|&b| b == 0) {
        return None;
    }
    let pct = pkt[1];
    if pct > 100 {
        return None;
    }
    let charging = pkt.get(5).copied().unwrap_or(0) == 1;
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

fn parse_keychron_8k_mouse_reply(report: &[u8]) -> Option<u8> {
    let payload = report.strip_prefix(&[0]).unwrap_or(report);
    if !payload.starts_with(&[0xB4, 0x06]) {
        return None;
    }
    payload.get(20).copied().filter(|percent| *percent <= 100)
}

fn keychron_8k_connection(pid: u16) -> Option<ConnectionType> {
    match pid {
        0xD048 | 0xD049 => Some(ConnectionType::Usb),
        0xD028 => Some(ConnectionType::Wireless24G),
        _ => None,
    }
}

fn is_keychron_8k_collection(entry: &HidDeviceEntry) -> bool {
    entry.usage_page == 0xFFC1
        && entry.usage == 1
        && entry.input_len == 64
        && entry.output_len == 64
        && crate::diagnostics::interface_name(&entry.path_str)
            .split('&')
            .any(|component| component == "mi_04")
}

/// Parse Apple Magic Mouse / Keyboard / Trackpad HID feature report (`0x90` or `0x47`).
pub(crate) fn parse_apple_magic_reply(buf: &[u8]) -> Option<u8> {
    if buf.len() >= 3 && buf[0] == 0x90 && buf[2] <= 100 {
        return Some(buf[2]);
    }
    if buf.len() >= 2 && buf[0] == 0x47 && buf[1] <= 100 {
        return Some(buf[1]);
    }
    None
}

/// Parse NuPhy 2.4 GHz wireless keyboard (`0x19F5`) HID feature report.
pub(crate) fn parse_nuphy_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    if buf.len() < 4 || !matches!(buf[0], 0x05 | 0xF7 | 0x83) {
        return None;
    }
    let pct = buf[2];
    if pct > 100 || buf.iter().all(|&b| b == 0) {
        return None;
    }
    let charging = buf.get(3).copied().unwrap_or(0) == 1;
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

/// Parse Keychron 2.4 GHz wireless keyboard (`0x3434` non-mouse) feature/input report.
pub(crate) fn parse_keychron_kb_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    if let Some(res) = parse_keychron_mouse_reply(buf) {
        return Some(res);
    }
    parse_yichip_3151_reply(buf)
}

fn is_keychron_mouse_name(name: &str) -> bool {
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
}

fn poll_endgame_gear(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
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
    thread::sleep(Duration::from_millis(200));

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
                thread::sleep(Duration::from_millis(180));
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

fn poll_finalmouse(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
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

/// The AJAZZ 2.4G 8K receiver (`3151:5007`, shared by the AJ179APEX / AM Infinity 8K AJ-series
/// docks) exposes a vendor feature collection `FFFF:0002`. The AJ-series exchange: a zero-payload
/// `0xF7` status poll brings the receiver's 2.4G telemetry up, then status report `0x05`
/// (`05 00 00 64 01 01 01 02`) carries the level at byte 3. Junk bytes and a zero level are
/// refused rather than shown; no charging flag exists in this exchange (issue #19).
fn poll_ajazz_8k_receiver(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if (entry.usage_page, entry.usage) != (0xFFFF, 0x0002) || entry.feature_len < 8 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(8, 65);

    // Wake poll: zero-payload F7.
    let mut wake = vec![0u8; len];
    wake[0] = 0xF7;
    handle.set_feature(&wake);

    let mut buf = vec![0u8; len];
    buf[0] = 0x05;
    if !handle.get_feature(&mut buf) {
        return None;
    }
    let (pct, status) = parse_ajazz_8k_reply(&buf)?;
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

fn poll_yichip_3151(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.feature_len < 8 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(8, 65);
    for &report_id in &[0xF7u8, 0x83u8] {
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        if handle.get_feature(&mut buf)
            && let Some((pct, status)) = parse_yichip_3151_reply(&buf)
        {
            let name = if entry.product.trim().is_empty() {
                "Akko / MonsGeek Wireless".to_string()
            } else {
                entry.product.trim().to_string()
            };
            return Some(DeviceBattery {
                id: entry.stable_id(format!("yichip:{:04x}", entry.pid)),
                name,
                kind: DeviceKind::Keyboard,
                connection: ConnectionType::Wireless24G,
                percent: Some(pct),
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

fn poll_keychron_mouse(
    entry: &HidDeviceEntry,
    eight_k: Option<ConnectionType>,
) -> Option<DeviceBattery> {
    let handle = HidHandle::open_rw_overlapped(&entry.path)?;
    let mut req = vec![0; usize::from(entry.output_len).max(64)];
    req[..2].copy_from_slice(&[0xB3, 0x06]);
    let mut resp = vec![0; usize::from(entry.input_len).max(64)];
    let (pct, status) = if eight_k.is_some() {
        let pct = super::oem::interrupt_query(
            &handle,
            &req,
            &mut resp,
            500,
            parse_keychron_8k_mouse_reply,
        )?;
        // The 8K battery reply has no verified charging field.
        (pct, ChargeStatus::Unknown)
    } else {
        handle.flush_queue();
        if !handle.write_overlapped(&req, 150) {
            return None;
        }
        let n = handle.read_overlapped(&mut resp, 180)?;
        parse_keychron_mouse_reply(&resp[..n])?
    };
    let name = if entry.product.trim().is_empty() {
        match entry.pid {
            0xD048 => "Keychron M5 8K",
            0xD049 => "Keychron M6 8K",
            0xD028 => "Keychron Ultra-Link 8K",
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

fn poll_apple_magic(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.feature_len < 2 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(4, 65);
    for &report_id in &[0x90u8, 0x47u8] {
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        if handle.get_feature(&mut buf)
            && let Some(pct) = parse_apple_magic_reply(&buf)
        {
            let lower = entry.product.to_ascii_lowercase();
            let kind = if lower.contains("keyboard") {
                DeviceKind::Keyboard
            } else {
                DeviceKind::Mouse
            };
            let name = if entry.product.trim().is_empty() {
                "Apple Magic Device".to_string()
            } else {
                entry.product.trim().to_string()
            };
            return Some(DeviceBattery {
                id: entry.stable_id(format!("apple:{:04x}", entry.pid)),
                name,
                kind,
                connection: ConnectionType::Bluetooth,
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
    }
    None
}

fn poll_nuphy(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.feature_len < 4 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(8, 65);
    for &report_id in &[0x05u8, 0xF7u8, 0x83u8] {
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        if handle.get_feature(&mut buf)
            && let Some((pct, status)) = parse_nuphy_reply(&buf)
        {
            let name = if entry.product.trim().is_empty() {
                "NuPhy Wireless Keyboard".to_string()
            } else {
                entry.product.trim().to_string()
            };
            return Some(DeviceBattery {
                id: entry.stable_id(format!("nuphy:{:04x}", entry.pid)),
                name,
                kind: DeviceKind::Keyboard,
                connection: ConnectionType::Wireless24G,
                percent: Some(pct),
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

fn poll_keychron_kb(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.feature_len < 8 {
        return None;
    }
    let handle = HidHandle::open_feature(&entry.path)?;
    let len = (entry.feature_len as usize).clamp(8, 65);
    for &report_id in &[0xF7u8, 0x83u8] {
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        if handle.get_feature(&mut buf)
            && let Some((pct, status)) = parse_keychron_kb_reply(&buf)
        {
            let name = if entry.product.trim().is_empty() {
                "Keychron Wireless Keyboard".to_string()
            } else {
                entry.product.trim().to_string()
            };
            return Some(DeviceBattery {
                id: entry.stable_id(format!("keychron-kb:{:04x}", entry.pid)),
                name,
                kind: DeviceKind::Keyboard,
                connection: ConnectionType::Wireless24G,
                percent: Some(pct),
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

pub fn poll_community(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let jbl_810_receivers = hid_devices
        .iter()
        .filter(|e| e.vid == VID_HARMAN && e.pid == 0x2069)
        .map(HidDeviceEntry::physical_key)
        .collect::<HashSet<_>>()
        .len();
    let jbl_810_usb_present = hid_devices
        .iter()
        .any(|e| e.vid == VID_HARMAN && e.pid == 0x206A);

    for entry in hid_devices {
        if super::oem::claims_collection(entry) || super::sonix::matches(entry) {
            continue;
        }
        if seen.contains(entry.physical_key()) {
            continue;
        }
        let dev = match entry.vid {
            VID_ENDGAME_GEAR if matches!(entry.usage_page, 0xFF01 | 0xFF02) => {
                poll_endgame_gear(entry)
            }
            VID_FINALMOUSE if entry.usage_page == 0xFF00 && entry.usage == 0x0001 => {
                poll_finalmouse(entry)
            }
            VID_YICHIP_AKKO if entry.usage_page == 0xFFFF => {
                if entry.pid == 0x5007 {
                    poll_ajazz_8k_receiver(entry)
                } else {
                    poll_yichip_3151(entry)
                }
            }
            VID_KEYCHRON => match keychron_8k_connection(entry.pid) {
                Some(connection) if is_keychron_8k_collection(entry) => {
                    poll_keychron_mouse(entry, Some(connection))
                }
                Some(_) => None,
                None if entry.usage_page >= 0xFF00 => {
                    if is_keychron_mouse_name(&entry.product) {
                        poll_keychron_mouse(entry, None)
                    } else {
                        poll_keychron_kb(entry)
                    }
                }
                None => None,
            },
            VID_APPLE_USB | VID_APPLE_BT
                if entry.usage_page >= 0xFF00 || entry.feature_len >= 2 =>
            {
                poll_apple_magic(entry)
            }
            VID_NUPHY if entry.usage_page >= 0xFF00 => poll_nuphy(entry),
            VID_HARMAN => poll_jbl_quantum(entry, jbl_810_receivers == 1 && jbl_810_usb_present),
            VID_VGN => poll_vgn_dragonfly_turbo(entry),
            VID_LOGITECH_ASTRO => poll_astro_a50_x(entry),
            VID_JABRA => poll_jabra_gn(entry),
            VID_ALIENWARE => poll_alienware_aw920h(entry),
            _ => None,
        };
        if let Some(d) = dev {
            seen.insert(entry.physical_key());
            out.push(d);
        }
    }

    out
}

pub(crate) fn parse_jbl_910_report(buf: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    if buf.len() < 2 {
        return None;
    }
    match buf[0] {
        0x08 if buf[1] <= 100 => Some((Some(buf[1]), ChargeStatus::Unknown)),
        0x09 if buf[1] == 0x00 => Some((None, ChargeStatus::Sleeping)),
        _ => None,
    }
}

fn poll_jbl_quantum(entry: &HidDeviceEntry, jbl_810_charging: bool) -> Option<DeviceBattery> {
    let iface = crate::diagnostics::interface_name(&entry.path_str);
    let (name, is_hidv1, charging_hint) = match entry.pid {
        0x206B
            if iface.starts_with("mi_03")
                && (entry.usage_page, entry.usage) == (0x0001, 0x0000) =>
        {
            ("JBL Quantum 350 Wireless", true, false)
        }
        0x2115
            if iface.starts_with("mi_05")
                && (entry.usage_page, entry.usage) == (0x0001, 0x0001) =>
        {
            ("JBL Quantum 360 Wireless", true, false)
        }
        0x205C if iface.starts_with("mi_05") => ("JBL Quantum 610 Wireless", true, false),
        0x2069 if iface.starts_with("mi_05") => {
            ("JBL Quantum 810 Wireless", true, jbl_810_charging)
        }
        0x2088 if (entry.usage_page, entry.usage) == (0xFF13, 0x0001) => {
            ("JBL Quantum 910 Wireless", false, false)
        }
        _ => return None,
    };

    let (percent, status) = if is_hidv1 {
        if entry.feature_len < 2 {
            return None;
        }
        let handle = HidHandle::open_feature(&entry.path)?;
        let len = (entry.feature_len as usize).clamp(2, 64);
        let mut link = vec![0u8; len];
        link[0] = 0x68;
        if handle.get_feature(&mut link) && link[1] == 0 {
            (None, ChargeStatus::Sleeping)
        } else {
            let mut bat = vec![0u8; len];
            bat[0] = 0x49;
            if !handle.get_feature(&mut bat) || bat[1] > 100 {
                return None;
            }
            let pct = bat[1];
            let st = if charging_hint {
                if pct >= 100 {
                    ChargeStatus::Full
                } else {
                    ChargeStatus::Charging
                }
            } else {
                ChargeStatus::Unknown
            };
            (Some(pct), st)
        }
    } else {
        let handle = HidHandle::open_read(&entry.path, true)?;
        let mut buf = vec![0u8; (entry.input_len as usize).clamp(2, 64)];
        let n = handle.read_overlapped(&mut buf, 220)?;
        parse_jbl_910_report(&buf[..n])?
    };

    Some(DeviceBattery {
        id: entry.stable_id(format!("jbl:{:04x}", entry.pid)),
        name: name.to_owned(),
        kind: DeviceKind::Headset,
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

fn poll_vgn_dragonfly_turbo(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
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

pub(crate) fn parse_astro_a50_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    let pkt = if buf.first() == Some(&0x00) && buf.len() >= 10 {
        &buf[1..]
    } else {
        buf
    };
    if pkt.len() < 9 || pkt[0] != 0x02 || pkt[1] != 0x0C || pkt[3] != 0x00 || pkt[4] != 0x06 {
        return None;
    }
    let pct = pkt[6];
    if pct > 100 {
        return None;
    }
    let status = if pkt[8] != 0 {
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

fn poll_astro_a50_x(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    let name = match entry.pid {
        0x0B0B => "ASTRO A50 X",
        0x0B1C => "ASTRO A50 Gen 5",
        _ => return None,
    };
    if (entry.usage_page, entry.usage) != (0xFF32, 0x0074)
        || entry.input_len < 64
        || entry.output_len < 64
    {
        return None;
    }
    let handle = HidHandle::open_rw_overlapped(&entry.path)?;
    handle.flush_queue();
    let mut req = vec![0u8; usize::from(entry.output_len)];
    req[..6].copy_from_slice(&[0x02, 0x0C, 0x03, 0x00, 0x06, 0x0C]);
    if !handle.write_overlapped(&req, 200) {
        return None;
    }
    let mut resp = vec![0u8; usize::from(entry.input_len)];
    for _ in 0..3 {
        let n = handle.read_overlapped(&mut resp, 250)?;
        if let Some((pct, status)) = parse_astro_a50_reply(&resp[..n]) {
            return Some(DeviceBattery {
                id: entry.stable_id(format!("astro:{:04x}", entry.pid)),
                name: name.to_owned(),
                kind: DeviceKind::Headset,
                connection: ConnectionType::Wireless24G,
                percent: Some(pct),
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

pub(crate) fn parse_jabra_gn_reply(buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    let pkt = if buf.first() == Some(&0x00) && buf.len() >= 10 {
        &buf[1..]
    } else {
        buf
    };
    if pkt.len() < 9 || pkt[0] != 0x05 || pkt[5] != 0x12 || pkt[6] != 0x02 {
        return None;
    }
    let flags = pkt[7];
    let pct = pkt[8];
    if pct > 100 {
        return None;
    }
    let status = if flags & 0x01 != 0 {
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

fn poll_jabra_gn(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    let (name, dst, conn) = match entry.pid {
        0x24C7..=0x24CA | 0x24E9 | 0x2E57 => {
            ("Jabra Link 380/390", 0x04u8, ConnectionType::Wireless24G)
        }
        0x2E51 => ("Jabra Link 390", 0x04u8, ConnectionType::Wireless24G),
        0x2548 => ("Jabra Evolve3 75", 0x08u8, ConnectionType::Usb),
        _ => return None,
    };
    if !matches!(
        (entry.usage_page, entry.usage),
        (0xFF00, 0x0005) | (0xFF00, 0x0001)
    ) || entry.input_len < 63
        || entry.output_len < 63
    {
        return None;
    }
    let handle = HidHandle::open_rw_overlapped(&entry.path)?;
    handle.flush_queue();
    let mut req = vec![0u8; usize::from(entry.output_len)];
    req[..7].copy_from_slice(&[0x05, dst, 0x00, 0x01, 0x46, 0x12, 0x02]);
    if !handle.write_overlapped(&req, 200) {
        return None;
    }
    let mut resp = vec![0u8; usize::from(entry.input_len)];
    for _ in 0..4 {
        let n = handle.read_overlapped(&mut resp, 220)?;
        if let Some((pct, status)) = parse_jabra_gn_reply(&resp[..n]) {
            return Some(DeviceBattery {
                id: entry.stable_id(format!("jabra:{:04x}", entry.pid)),
                name: name.to_owned(),
                kind: DeviceKind::Headset,
                connection: conn,
                percent: Some(pct),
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

pub(crate) fn parse_alienware_aw920h_reply(buf: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    let pkt = if buf.first() == Some(&0x00) && buf.len() >= 15 {
        &buf[1..]
    } else {
        buf
    };
    if pkt.len() < 14
        || pkt[0] != 0x07
        || pkt[1] != 0xC0
        || pkt[2] != 0x0A
        || pkt[3] != 0x09
        || pkt[4] != 0x00
    {
        return None;
    }
    let xor = pkt[3..13].iter().fold(0u8, |acc, &b| acc ^ b);
    if xor != pkt[13] {
        return None;
    }
    if pkt[5] == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let pct = if pkt[8] == 1 { pkt[11] } else { pkt[6] };
    if pct == 0 || pct > 100 {
        return None;
    }
    let status = if pkt[7] == 1 {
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

fn poll_alienware_aw920h(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
    if entry.pid != 0xA515
        || (entry.usage_page, entry.usage) != (0xFF13, 0x0001)
        || entry.input_len < 62
        || entry.output_len < 62
    {
        return None;
    }
    let handle = HidHandle::open_rw_overlapped(&entry.path)?;
    handle.flush_queue();
    let mut req = vec![0u8; usize::from(entry.output_len)];
    req[..4].copy_from_slice(&[0x06, 0xC0, 0x0A, 0x00]);
    let mut resp = vec![0u8; usize::from(entry.input_len)];
    for _ in 0..3 {
        if !handle.write_overlapped(&req, 180) {
            return None;
        }
        if let Some(n) = handle.read_overlapped(&mut resp, 200)
            && let Some((percent, status)) = parse_alienware_aw920h_reply(&resp[..n])
        {
            return Some(DeviceBattery {
                id: entry.stable_id(format!("alienware:{:04x}", entry.pid)),
                name: "Alienware AW920H".to_owned(),
                kind: DeviceKind::Headset,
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
    use super::*;

    #[test]
    fn parses_endgame_gear_battery_report() {
        let mut pkt = [0u8; 65];
        pkt[1] = 0xA1;
        pkt[2] = 0x01;
        pkt[17] = 72;
        assert_eq!(parse_endgame_gear_reply(&pkt), Some(72));

        pkt[2] = 0x03; // busy
        assert_eq!(parse_endgame_gear_reply(&pkt), None);
    }

    #[test]
    fn parses_finalmouse_voltage_to_percent() {
        let mut pkt = [0u8; 64];
        pkt[0] = 0x05;
        pkt[1] = 0x04;
        pkt[2] = 0x05;
        pkt[3] = 0x02;
        let mv: u16 = 4196;
        let bytes = mv.to_le_bytes();
        pkt[4] = bytes[0];
        pkt[5] = bytes[1];
        assert_eq!(parse_finalmouse_voltage_reply(&pkt), Some(100));

        let mv_mid: u16 = 3860;
        let bytes_mid = mv_mid.to_le_bytes();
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

        // 100% + charging => Full
        assert!(apply_finalmouse_starlight_x_report(
            &[0x02, 0x05, 0x26, 0x03, 100, mv_bytes[0], mv_bytes[1]],
            &mut state
        ));
        assert_eq!(state.resolve(), Some((Some(100), ChargeStatus::Full)));

        // Link 0 => Sleeping even with stale battery present
        assert!(apply_finalmouse_starlight_x_report(
            &[0x02, 0x03, 0x24, 0x01, 0x00],
            &mut state
        ));
        assert_eq!(state.resolve(), Some((None, ChargeStatus::Sleeping)));

        // Voltage-only fallback (3860 mV => 52%)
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

        // Wrong report ID, truncated payload, and out-of-range values are rejected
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
        assert_eq!(parse_keychron_8k_mouse_reply(&packet), Some(100));
        assert_eq!(parse_keychron_8k_mouse_reply(&packet[..20]), None);
        assert_eq!(
            parse_keychron_8k_mouse_reply(&[&[0], &packet[..]].concat()),
            Some(100)
        );
        packet[20] = 101;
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
        assert_eq!(keychron_8k_connection(0xD047), None);
        entry.path_str = entry.path_str.replace("mi_04", "mi_02");
        assert!(!is_keychron_8k_collection(&entry));
    }

    #[test]
    fn parses_ajazz_8k_receiver_status_report() {
        // Upstream AJ-series capture on 3151:5007: 05 00 00 64 01 01 01 02 -> 100%.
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

        // Zero level (mouse unreachable) and wrong report id are refused.
        assert_eq!(parse_ajazz_8k_reply(&[0x05, 0, 0, 0, 1, 1, 1, 2]), None);
        assert_eq!(parse_ajazz_8k_reply(&[0xF7, 0, 0, 0x64, 1, 1, 1, 2]), None);
        assert_eq!(parse_ajazz_8k_reply(&[0x05, 0, 0]), None);
    }

    #[test]
    fn parses_yichip_3151_and_keychron_mouse_replies() {
        let yichip = [0xF7, 0x01, 84, 0x00, 0x00, 0x00, 0x01];
        assert_eq!(
            parse_yichip_3151_reply(&yichip),
            Some((84, ChargeStatus::Charging))
        );
        assert_eq!(parse_yichip_3151_reply(&[0u8; 8]), None);

        let keychron = [0xB4, 65, 0x00, 0x00];
        assert_eq!(
            parse_keychron_mouse_reply(&keychron),
            Some((65, ChargeStatus::Discharging))
        );
    }

    #[test]
    fn parses_apple_magic_and_nuphy_and_keychron_kb_replies() {
        assert_eq!(parse_apple_magic_reply(&[0x90, 0x00, 77]), Some(77));
        assert_eq!(parse_apple_magic_reply(&[0x47, 42]), Some(42));
        assert_eq!(parse_apple_magic_reply(&[0x90, 0x00, 120]), None);

        assert_eq!(
            parse_nuphy_reply(&[0x05, 0x01, 88, 0x01]),
            Some((88, ChargeStatus::Charging))
        );
        assert_eq!(
            parse_keychron_kb_reply(&[0xF7, 0x01, 61, 0x00, 0x00, 0x00, 0x00]),
            Some((61, ChargeStatus::Discharging))
        );
        assert!(is_keychron_mouse_name("Keychron M3 Mini"));
        assert!(is_keychron_mouse_name("Keychron M5"));
        assert!(!is_keychron_mouse_name("Keychron Q1 HE"));
        assert!(!is_keychron_mouse_name("Keychron K2 Max"));
    }

    #[test]
    fn parses_v218_new_device_protocols() {
        // JBL Quantum 910 passive reports
        assert_eq!(
            parse_jbl_910_report(&[0x08, 95]),
            Some((Some(95), ChargeStatus::Unknown))
        );
        assert_eq!(
            parse_jbl_910_report(&[0x09, 0x00]),
            Some((None, ChargeStatus::Sleeping))
        );

        // VGN Dragonfly Turbo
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

        // ASTRO A50 X / Gen 5
        let mut astro = [0u8; 64];
        astro[..9].copy_from_slice(&[0x02, 0x0C, 0x06, 0x00, 0x06, 0x01, 88, 0x00, 0x01]);
        assert_eq!(
            parse_astro_a50_reply(&astro),
            Some((88, ChargeStatus::Charging))
        );

        // Jabra GN Protocol
        let jabra = [0x05, 0x04, 0x00, 0x01, 0x08, 0x12, 0x02, 0x01, 64];
        assert_eq!(
            parse_jabra_gn_reply(&jabra),
            Some((64, ChargeStatus::Charging))
        );

        // Alienware AW920H with XOR checksum
        let mut aw = [0u8; 62];
        aw[..12].copy_from_slice(&[0x07, 0xC0, 0x0A, 0x09, 0x00, 1, 77, 0, 0, 0, 0, 0]);
        aw[13] = aw[3..13].iter().fold(0u8, |a, &b| a ^ b);
        assert_eq!(
            parse_alienware_aw920h_reply(&aw),
            Some((Some(77), ChargeStatus::Discharging))
        );
        aw[13] ^= 0xFF;
        assert_eq!(parse_alienware_aw920h_reply(&aw), None);
    }
}
