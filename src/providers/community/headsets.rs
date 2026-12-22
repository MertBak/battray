use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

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

pub(crate) fn jbl_quantum_model(
    entry: &HidDeviceEntry,
    jbl_810_charging: bool,
) -> Option<(&'static str, bool, bool)> {
    let iface = crate::diagnostics::interface_name(&entry.path_str);
    match entry.pid {
        0x203E
            if iface.starts_with("mi_05")
                && (entry.usage_page, entry.usage) == (0xFF00, 0x0001) =>
        {
            Some(("JBL Quantum 800 Wireless", true, false))
        }
        0x206B
            if iface.starts_with("mi_03")
                && (entry.usage_page, entry.usage) == (0x0001, 0x0000) =>
        {
            Some(("JBL Quantum 350 Wireless", true, false))
        }
        0x2115
            if iface.starts_with("mi_05")
                && (entry.usage_page, entry.usage) == (0x0001, 0x0001) =>
        {
            Some(("JBL Quantum 360 Wireless", true, false))
        }
        0x205C if iface.starts_with("mi_05") => Some(("JBL Quantum 610 Wireless", true, false)),
        0x2069 if iface.starts_with("mi_05") => {
            Some(("JBL Quantum 810 Wireless", true, jbl_810_charging))
        }
        0x2088 if (entry.usage_page, entry.usage) == (0xFF13, 0x0001) => {
            Some(("JBL Quantum 910 Wireless", false, false))
        }
        _ => None,
    }
}

pub(super) fn poll_jbl_quantum(
    entry: &HidDeviceEntry,
    jbl_810_charging: bool,
) -> Option<DeviceBattery> {
    let (name, is_hidv1, charging_hint) = jbl_quantum_model(entry, jbl_810_charging)?;

    let (percent, status) = if is_hidv1 {
        if entry.feature_len < 2 {
            return None;
        }
        let handle = HidHandle::open_feature(&entry.path)?;
        let len = (entry.feature_len as usize).clamp(2, 64);
        let mut link = vec![0u8; len];
        link[0] = 0x68;
        let link_ok = handle.get_feature(&mut link);
        if link_ok && link[1] == 0 {
            (None, ChargeStatus::Sleeping)
        } else {
            let mut bat = vec![0u8; len];
            bat[0] = 0x49;
            let bat_ok = handle.get_feature(&mut bat);
            if !bat_ok || bat[1] > 100 {
                let link_byte = link[1];
                let bat_byte = bat[1];
                crate::diagnostics::protocol_result(&entry.path, || {
                    format!(
                        "jbl hidv1 link_ok={link_ok} link={link_byte:#04x} bat_ok={bat_ok} bat={bat_byte:#04x}"
                    )
                });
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

pub(super) fn poll_astro_a50_x(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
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

pub(super) fn poll_jabra_gn(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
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

pub(super) fn poll_alienware_aw920h(entry: &HidDeviceEntry) -> Option<DeviceBattery> {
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
    fn matches_jbl_quantum_800_vendor_collection_only() {
        let vendor = HidDeviceEntry {
            path: vec![0],
            path_str: r"\\?\hid#vid_0ecb&pid_203e&mi_05&col02#7&12345&0&0001".into(),
            vid: 0x0ECB,
            pid: 0x203E,
            usage_page: 0xFF00,
            usage: 0x0001,
            input_len: 64,
            output_len: 64,
            feature_len: 64,
            product: "Hid Interface".into(),
            container_id: None,
        };
        assert_eq!(
            jbl_quantum_model(&vendor, false),
            Some(("JBL Quantum 800 Wireless", true, false))
        );
        let consumer = HidDeviceEntry {
            path_str: r"\\?\hid#vid_0ecb&pid_203e&mi_05&col01#7&12345&0&0000".into(),
            usage_page: 0x000C,
            usage: 0x0001,
            input_len: 5,
            output_len: 0,
            feature_len: 0,
            ..vendor
        };
        assert_eq!(jbl_quantum_model(&consumer, false), None);
    }

    #[test]
    fn parses_headset_protocols() {
        assert_eq!(
            parse_jbl_910_report(&[0x08, 95]),
            Some((Some(95), ChargeStatus::Unknown))
        );
        assert_eq!(
            parse_jbl_910_report(&[0x09, 0x00]),
            Some((None, ChargeStatus::Sleeping))
        );

        let mut astro = [0u8; 64];
        astro[..9].copy_from_slice(&[0x02, 0x0C, 0x06, 0x00, 0x06, 0x01, 88, 0x00, 0x01]);
        assert_eq!(
            parse_astro_a50_reply(&astro),
            Some((88, ChargeStatus::Charging))
        );

        let jabra = [0x05, 0x04, 0x00, 0x01, 0x08, 0x12, 0x02, 0x01, 64];
        assert_eq!(
            parse_jabra_gn_reply(&jabra),
            Some((64, ChargeStatus::Charging))
        );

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
