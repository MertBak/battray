//! Logitech G735 (046D:0AD8), wrapped HID++ over USB Lightspeed.
//! Protocol reference: Wireless Battery v2.2.1 and TaskbarVitals G735 protocol notes.
//! Only read feature lookup and battery query. No device configuration writes.
use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};
use std::collections::HashSet;
use std::time::{Duration, Instant};

const LEN: usize = 271;
const HEADER: [u8; 16] = [
    0xf2, 1, 5, 0x1e, 0xfa, 0x82, 0x40, 0xce, 0, 0, 0, 0x20, 0, 0, 0, 0,
];
const SW: u8 = 0x0b;
fn matches(d: &HidDeviceEntry) -> bool {
    d.vid == 0x046d
        && d.pid == 0x0ad8
        && d.usage_page == 0xff03
        && d.usage == 1
        && d.input_len as usize == LEN
        && d.output_len as usize == LEN
}
fn frame(feature: u8, params: &[u8]) -> [u8; LEN] {
    let mut out = [0; LEN];
    out[..16].copy_from_slice(&HEADER);
    out[16] = feature;
    out[17] = SW;
    out[18..18 + params.len()].copy_from_slice(params);
    out
}
#[derive(Debug, PartialEq, Eq)]
enum Response<'a> {
    Data(&'a [u8]),
    Error,
    Other,
}
fn response(data: &[u8], feature: u8) -> Response<'_> {
    if data.len() < 21 || data[0] != 0xf2 || data[1] != 0 {
        return Response::Other;
    }
    if data[16] == 0xff && data[17] == feature && data[18] == SW {
        return Response::Error;
    }
    if data[16] == feature && data[17] == SW {
        return Response::Data(&data[18..]);
    }
    Response::Other
}
fn battery(data: &[u8]) -> Option<(u8, ChargeStatus)> {
    let (&pct, rest) = data.split_first()?;
    if pct > 100 {
        return None;
    }
    let status = match (rest.get(1).copied()?, pct) {
        (1 | 2, 100) => ChargeStatus::Full,
        (1 | 2, _) => ChargeStatus::Charging,
        _ => ChargeStatus::Discharging,
    };
    Some((pct, status))
}
fn exchange(h: &HidHandle, deadline: Instant, feature: u8, params: &[u8]) -> Option<Vec<u8>> {
    h.flush_queue();
    if !h.write_overlapped(&frame(feature, params), 250) {
        return None;
    }
    let mut data = [0u8; LEN];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let n = h.read_overlapped(&mut data, left.as_millis().max(1) as u32)?;
        match response(&data[..n], feature) {
            Response::Data(bytes) => return Some(bytes.to_vec()),
            Response::Error => return None,
            Response::Other => {}
        }
    }
    None
}
fn query(d: &HidDeviceEntry) -> Option<(u8, ChargeStatus)> {
    let h = HidHandle::open_rw_overlapped(&d.path)?;
    let deadline = Instant::now() + Duration::from_millis(1000);
    let feature = *exchange(&h, deadline, 0, &[1, 4])?.first()?;
    if feature == 0 || feature == 0xff {
        return None;
    }
    battery(&exchange(&h, deadline, feature, &[])?)
}
pub(super) fn poll(devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for d in devices.iter().filter(|d| matches(d)) {
        if !seen.insert(d.physical_key()) {
            continue;
        }
        let reading = query(d);
        let (percent, status) = match reading {
            Some((p, s)) => (Some(p), s),
            None => (None, ChargeStatus::Disconnected),
        };
        result.push(DeviceBattery {
            id: d.stable_id("g735:0ad8".into()),
            name: "Logitech G735".into(),
            kind: DeviceKind::Headset,
            connection: ConnectionType::Wireless24G,
            percent,
            status,
            container_id: d.container_id.clone(),
            eta_minutes: None,
            since_charge_mins: None,
            history_points: Vec::new(),
            battery_parts: None,
            last_seen: Instant::now(),
        });
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_feature_lookup() {
        let f = frame(0, &[1, 4]);
        assert_eq!(&f[..16], &HEADER);
        assert_eq!(&f[16..20], &[0, 11, 1, 4]);
        assert!(f[20..].iter().all(|&v| v == 0));
        assert_eq!(&frame(2, &[])[16..18], &[2, 11]);
    }
    #[test]
    fn only_matching_replies_are_read() {
        let mut f = [0; LEN];
        f[0] = 0xf2;
        f[16..21].copy_from_slice(&[2, 11, 76, 75, 1]);
        let Response::Data(d) = response(&f, 2) else {
            panic!("not a reply");
        };
        assert_eq!(battery(d), Some((76, ChargeStatus::Charging)));
        assert_eq!(response(&f, 3), Response::Other);
        f[1] = 1;
        assert_eq!(response(&f, 2), Response::Other);
        f[1] = 0;
        f[16..19].copy_from_slice(&[0xff, 2, 11]);
        assert_eq!(response(&f, 2), Response::Error);
        assert_eq!(response(&f[..17], 2), Response::Other);
    }
    #[test]
    fn rejects_invalid_battery_and_maps_charging() {
        assert_eq!(battery(&[101, 0, 0]), None);
        assert_eq!(battery(&[50, 0]), None);
        assert_eq!(battery(&[76, 0, 0]), Some((76, ChargeStatus::Discharging)));
        assert_eq!(battery(&[100, 0, 2]), Some((100, ChargeStatus::Full)));
    }
}
