//! Experimental read-only battery prober for unknown wireless HID peripherals.
//! Disabled by default; enabled via `probe_unknown_devices=1` (Settings -> System).
//! Uses strict usage-page/report-length gating and a 10-minute negative backoff cache
//! so non-responding devices are never hammered.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const BACKOFF: Duration = Duration::from_secs(600);

static NEGATIVE_CACHE: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

fn is_backed_off(key: &str, now: Instant) -> bool {
    let lock = NEGATIVE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(guard) = lock.lock() else {
        return false;
    };
    guard.get(key).is_some_and(|&until| now < until)
}

fn mark_backoff(key: String, now: Instant) {
    let lock = NEGATIVE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = lock.lock() {
        guard.retain(|_, until| *until > now);
        guard.insert(key, now + BACKOFF);
    }
}

/// 1. CompX (`FF02:0002`, 17..=20-byte reports): `[08, 04, ..., 0x49]` -> `0x55` checksum.
pub(crate) fn parse_compx_probe_reply(report: &[u8]) -> Option<(u8, ChargeStatus)> {
    let pkt = if report.first() == Some(&0x00) && report.len() >= 17 {
        &report[1..]
    } else {
        report
    };
    if pkt.len() < 16 || pkt[0] != 0x08 || pkt[1] != 0x04 {
        return None;
    }
    let check_len = pkt.len().min(17);
    let sum = pkt[..check_len]
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_add(b));
    if sum != 0x55 {
        return None;
    }
    let pct = pkt[6];
    if pct == 0 || pct > 100 {
        return None;
    }
    let status = match pkt[7] {
        1 if pct >= 100 => ChargeStatus::Full,
        1 => ChargeStatus::Charging,
        _ => ChargeStatus::Discharging,
    };
    Some((pct, status))
}

/// 2. Aurora feature-65 (`FFFF:0002`, `feat=65`): `[0, 0, 0, 2, 2, 0, 0x83]`.
pub(crate) fn parse_aurora_probe_reply(report: &[u8]) -> Option<(u8, ChargeStatus)> {
    let pkt = if report.first() == Some(&0x00) && report.len() >= 9 {
        &report[1..]
    } else {
        report
    };
    if pkt.len() < 8 || pkt[0] != 0xA1 || pkt[5] != 0x83 {
        return None;
    }
    let chg = pkt[6];
    let pct = pkt[7];
    if pct == 0 || pct > 100 {
        return None;
    }
    let status = match chg {
        1 => ChargeStatus::Charging,
        2 => ChargeStatus::Full,
        _ => ChargeStatus::Discharging,
    };
    Some((pct, status))
}

/// 3. BLK headset family (`FF90:0001`, 64-byte reports): `[0x55, 0x65, 1]` -> `[0x55, 0x65, pct, state]`.
pub(crate) fn parse_blk_probe_reply(report: &[u8]) -> Option<(u8, ChargeStatus)> {
    let pkt = if report.first() == Some(&0x00) && report.len() >= 5 {
        &report[1..]
    } else {
        report
    };
    if pkt.len() < 4 || pkt[0] != 0x55 || pkt[1] != 0x65 {
        return None;
    }
    let pct = pkt[2];
    if pct == 0 || pct > 100 {
        return None;
    }
    let status = match pkt[3] {
        0x1A => return None,
        1 | 3 => ChargeStatus::Charging,
        4 if pct >= 100 => ChargeStatus::Full,
        0 | 2 => ChargeStatus::Discharging,
        _ => return None,
    };
    Some((pct, status))
}

/// 4. Airoha RACE headset (`FF13:0001`, 62-byte reports): `[06 07 80 05 5A 03 00 D6 0C 00]`.
pub(crate) fn parse_airoha_race_probe_reply(report: &[u8]) -> Option<(u8, ChargeStatus)> {
    const PATTERN: [u8; 8] = [0x05, 0x5D, 0x05, 0x00, 0xD6, 0x0C, 0x00, 0x00];
    let pos = report.windows(PATTERN.len()).position(|w| w == PATTERN)?;
    let pct = *report.get(pos + PATTERN.len())?;
    if pct == 0 || pct > 100 {
        return None;
    }
    Some((pct, ChargeStatus::Unknown))
}

fn should_skip_entry(dev: &HidDeviceEntry) -> bool {
    // Never probe standard pages, controllers, or virtual multitouch devices.
    dev.usage_page < 0xFF00 || matches!(dev.vid, 0x045E | 0x054C | 0x057E | 0x00FF)
}

fn try_probe_device(dev: &HidDeviceEntry) -> Option<(u8, ChargeStatus, DeviceKind)> {
    match (dev.usage_page, dev.usage) {
        (0xFF02, 0x0002)
            if (17..=20).contains(&dev.input_len) && (17..=20).contains(&dev.output_len) =>
        {
            let handle = HidHandle::open_rw_overlapped(&dev.path)?;
            handle.flush_queue();
            let mut req = vec![0u8; usize::from(dev.output_len)];
            req[0] = 0x08;
            req[1] = 0x04;
            req[16] = 0x49;
            if !handle.write_overlapped(&req, 150) {
                return None;
            }
            let mut resp = vec![0u8; usize::from(dev.input_len)];
            for _ in 0..3 {
                let n = handle.read_overlapped(&mut resp, 180)?;
                if let Some((pct, st)) = parse_compx_probe_reply(&resp[..n]) {
                    return Some((pct, st, DeviceKind::Mouse));
                }
            }
            None
        }
        (0xFFFF, 0x0002) if dev.feature_len == 65 => {
            let handle = HidHandle::open_feature(&dev.path)?;
            let mut req = [0u8; 65];
            req[3] = 0x02;
            req[4] = 0x02;
            req[6] = 0x83;
            if !handle.set_feature(&req) {
                return None;
            }
            if !crate::hid_util::sleep_for_poll(25) {
                return None;
            }
            let mut resp = [0u8; 65];
            resp[0] = 0x00;
            if !handle.get_feature(&mut resp) {
                return None;
            }
            parse_aurora_probe_reply(&resp).map(|(p, s)| (p, s, DeviceKind::Mouse))
        }
        (0xFF90, 0x0001) if dev.input_len == 64 && dev.output_len == 64 => {
            let handle = HidHandle::open_rw_overlapped(&dev.path)?;
            handle.flush_queue();
            let mut req = [0u8; 64];
            req[0] = 0x55;
            req[1] = 0x65;
            req[2] = 0x01;
            if !handle.write_overlapped(&req, 150) {
                return None;
            }
            let mut resp = [0u8; 64];
            for _ in 0..3 {
                let n = handle.read_overlapped(&mut resp, 180)?;
                if let Some((pct, st)) = parse_blk_probe_reply(&resp[..n]) {
                    return Some((pct, st, DeviceKind::Headset));
                }
            }
            None
        }
        (0xFF13, 0x0001) if dev.input_len == 62 && dev.output_len == 62 => {
            let handle = HidHandle::open_rw_overlapped(&dev.path)?;
            handle.flush_queue();
            let mut req = [0u8; 62];
            req[..10]
                .copy_from_slice(&[0x06, 0x07, 0x80, 0x05, 0x5A, 0x03, 0x00, 0xD6, 0x0C, 0x00]);
            if !handle.write_overlapped(&req, 150) {
                return None;
            }
            let mut resp = [0u8; 62];
            for _ in 0..3 {
                let n = handle.read_overlapped(&mut resp, 180)?;
                if let Some((pct, st)) = parse_airoha_race_probe_reply(&resp[..n]) {
                    return Some((pct, st, DeviceKind::Headset));
                }
            }
            None
        }
        _ => None,
    }
}

fn is_claimed_by_existing(
    dev: &HidDeviceEntry,
    claimed_cids: &HashSet<&str>,
    claimed_hashes: &HashSet<&str>,
    existing_ids_lower: &[String],
) -> bool {
    if let Some(cid) = dev.container_id.as_deref()
        && claimed_cids.contains(cid)
    {
        return true;
    }
    let key_hash = format!(
        "{:016x}",
        crate::hid_util::physical_id_hash(dev.physical_key())
    );
    if claimed_hashes.contains(key_hash.as_str()) {
        return true;
    }
    let vid_pid = format!("{:04x}:{:04x}", dev.vid, dev.pid);
    existing_ids_lower.iter().any(|id| id.contains(&vid_pid))
}

pub fn poll(hid_devices: &[HidDeviceEntry], existing: &[DeviceBattery]) -> Vec<DeviceBattery> {
    let now = Instant::now();
    let claimed_cids: HashSet<&str> = existing
        .iter()
        .filter_map(|d| d.container_id.as_deref())
        .collect();
    let claimed_hashes: HashSet<&str> = existing
        .iter()
        .filter_map(|d| d.id.rsplit_once('@').map(|(_, h)| h))
        .collect();
    let existing_ids_lower: Vec<String> =
        existing.iter().map(|d| d.id.to_ascii_lowercase()).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();

    for dev in hid_devices {
        if should_skip_entry(dev) || seen.contains(dev.physical_key()) {
            continue;
        }
        if is_claimed_by_existing(dev, &claimed_cids, &claimed_hashes, &existing_ids_lower) {
            continue;
        }
        if !matches!(
            (dev.usage_page, dev.usage),
            (0xFF02, 0x0002) | (0xFFFF, 0x0002) | (0xFF90, 0x0001) | (0xFF13, 0x0001)
        ) {
            continue;
        }
        let cache_key = format!("{:04x}:{:04x}:{}", dev.vid, dev.pid, dev.path_str);
        if is_backed_off(&cache_key, now) {
            continue;
        }
        if let Some((pct, status, kind)) = try_probe_device(dev) {
            seen.insert(dev.physical_key());
            let name = if dev.product.trim().is_empty() {
                format!("Wireless {:04X}:{:04X}", dev.vid, dev.pid)
            } else {
                dev.product.trim().to_owned()
            };
            out.push(DeviceBattery {
                id: dev.stable_id(format!("probe:{:04x}:{:04x}", dev.vid, dev.pid)),
                name,
                kind,
                connection: ConnectionType::Wireless24G,
                percent: Some(pct),
                status,
                container_id: dev.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            });
        } else {
            mark_backoff(cache_key, now);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_four_probe_families() {
        let mut compx = [0u8; 17];
        compx[0] = 0x08;
        compx[1] = 0x04;
        compx[6] = 75;
        compx[7] = 1;
        let partial = compx[..16].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        compx[16] = 0x55u8.wrapping_sub(partial);
        assert_eq!(
            parse_compx_probe_reply(&compx),
            Some((75, ChargeStatus::Charging))
        );
        compx[16] = compx[16].wrapping_add(1);
        assert_eq!(parse_compx_probe_reply(&compx), None);

        let mut aurora = [0u8; 65];
        aurora[1] = 0xA1;
        aurora[6] = 0x83;
        aurora[7] = 2;
        aurora[8] = 100;
        assert_eq!(
            parse_aurora_probe_reply(&aurora),
            Some((100, ChargeStatus::Full))
        );

        assert_eq!(
            parse_blk_probe_reply(&[0x55, 0x65, 62, 0]),
            Some((62, ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_blk_probe_reply(&[0x55, 0x65, 62, 2]),
            Some((62, ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_blk_probe_reply(&[0x55, 0x65, 62, 3]),
            Some((62, ChargeStatus::Charging))
        );
        assert_eq!(parse_blk_probe_reply(&[0x55, 0x65, 62, 0x1A]), None);
        assert_eq!(
            parse_blk_probe_reply(&[0x55, 0x65, 100, 4]),
            Some((100, ChargeStatus::Full))
        );
        assert_eq!(parse_blk_probe_reply(&[0x55, 0x65, 0, 0]), None);

        let race = [
            0x07, 0x0E, 0x80, 0x05, 0x5D, 0x05, 0x00, 0xD6, 0x0C, 0x00, 0x00, 88,
        ];
        assert_eq!(
            parse_airoha_race_probe_reply(&race),
            Some((88, ChargeStatus::Unknown))
        );
    }

    #[test]
    fn negative_cache_backs_off_non_responding_paths() {
        let now = Instant::now();
        let expired_key = "test:0000:0000:expired".to_owned();
        let key = "test:0000:0000:backoff".to_owned();
        mark_backoff(expired_key.clone(), now);
        assert!(is_backed_off(&expired_key, now + Duration::from_secs(30)));
        // Inserting after BACKOFF elapses prunes the expired entry.
        let later = now + BACKOFF + Duration::from_secs(1);
        mark_backoff(key.clone(), later);
        assert!(!is_backed_off(&expired_key, later));
        assert!(is_backed_off(&key, later + Duration::from_secs(30)));
        assert!(!is_backed_off(
            &key,
            later + BACKOFF + Duration::from_secs(1)
        ));
    }

    #[test]
    fn skips_devices_claimed_by_hash_or_vid_pid_without_container_id() {
        let entry = HidDeviceEntry {
            path: vec![0],
            path_str: r"\\?\hid#vid_3554&pid_f508#dup".to_owned(),
            vid: 0x3554,
            pid: 0xF508,
            usage_page: 0xFF02,
            usage: 0x0002,
            input_len: 17,
            output_len: 17,
            feature_len: 0,
            product: "Test Mouse".to_owned(),
            container_id: None,
        };
        let by_hash = entry.stable_id("compx:mouse".to_owned());
        let hashes: HashSet<&str> = [by_hash.rsplit_once('@').map(|(_, h)| h).unwrap_or("")]
            .into_iter()
            .collect();
        let empty_cids: HashSet<&str> = HashSet::new();
        assert!(is_claimed_by_existing(&entry, &empty_cids, &hashes, &[]));
        assert!(is_claimed_by_existing(
            &entry,
            &empty_cids,
            &HashSet::new(),
            &["custom:3554:f508".to_owned()]
        ));
        assert!(!is_claimed_by_existing(
            &entry,
            &empty_cids,
            &HashSet::new(),
            &["other:1234:5678".to_owned()]
        ));
    }
}
