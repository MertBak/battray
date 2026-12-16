use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows_sys::core::GUID;

use super::rfcomm::Winsock;
use crate::model::BatteryParts;

const SAMSUNG_SPP: GUID = GUID::from_u128(0x2e73a4ad_332d_41fc_90e2_16bef06523f2);
const STANDARD_SPP: GUID = GUID::from_u128(0x00001101_0000_1000_8000_00805f9b34fb);
const ORIGINAL_SPP: GUID = GUID::from_u128(0x00001102_0000_1000_8000_00805f9b34fd);

fn receive_status(
    winsock: &Winsock,
    addr: u64,
    service: GUID,
    legacy: bool,
    deadline: Instant,
) -> Option<BatteryParts> {
    let limit = (Instant::now() + Duration::from_millis(1100)).min(deadline);
    let socket = winsock.connect(addr, service, limit)?;
    let mut packets = Vec::new();
    let mut chunk = [0u8; 512];
    while packets.len() < 4096 {
        let received = socket.receive(&mut chunk, limit)?;
        packets.extend_from_slice(&chunk[..received]);
        if let Some(level) = parse_frames(&packets, legacy) {
            return Some(level);
        }
    }
    None
}

fn crc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |mut crc, &byte| {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
        }
        crc
    })
}

fn parse_frames(stream: &[u8], legacy: bool) -> Option<BatteryParts> {
    let (start, end) = if legacy { (0xFE, 0xEE) } else { (0xFD, 0xDD) };
    for frame in (0..stream.len()).rev().map(|offset| &stream[offset..]) {
        let [head, low, high, rest @ ..] = frame else {
            continue;
        };
        if *head != start {
            continue;
        }
        let header = if legacy {
            u16::from(*high)
        } else {
            u16::from_le_bytes([*low, *high])
        };
        let len = usize::from(header & 0x03FF);
        if len < 6 || header & 0x2000 != 0 || rest.get(len) != Some(&end) {
            continue;
        }
        let payload = &rest[..len - 2];
        if crc(payload) != u16::from_le_bytes([rest[len - 2], rest[len - 1]]) {
            continue;
        }
        let (left, right, case) = match payload {
            [0x60, _, left, right, ..] => (*left, *right, payload.get(7).copied()),
            [0x61, _, _, left, right, ..] => (*left, *right, payload.get(8).copied()),
            _ => continue,
        };
        let level = |value| (1..=100).contains(&value).then_some((value, false));
        let parts = BatteryParts {
            left: level(left),
            right: level(right),
            case: if legacy { None } else { case.and_then(level) },
        };
        if parts.lowest_earbud().or(parts.case).is_some() {
            return Some(parts);
        }
    }
    None
}

fn read_current(addr: u64, name: &str) -> Option<BatteryParts> {
    let winsock = Winsock::start()?;
    let deadline = Instant::now() + Duration::from_millis(2650);
    let name = name.trim().to_ascii_lowercase();
    let services = if name == "galaxy buds" || name.starts_with("galaxy buds (") {
        [
            (ORIGINAL_SPP, true),
            (STANDARD_SPP, false),
            (SAMSUNG_SPP, false),
        ]
    } else {
        [
            (SAMSUNG_SPP, false),
            (STANDARD_SPP, false),
            (ORIGINAL_SPP, true),
        ]
    };
    services
        .into_iter()
        .find_map(|(service, legacy)| receive_status(&winsock, addr, service, legacy, deadline))
}

#[derive(Clone, Copy)]
struct Cache {
    checked_at: Instant,
    percent: Option<BatteryParts>,
}

thread_local! {
    static CACHE: RefCell<HashMap<u64, Cache>> = RefCell::new(HashMap::new());
}

pub(super) fn read(addr: u64, name: &str) -> Option<BatteryParts> {
    if !name.trim().to_ascii_lowercase().contains("galaxy buds") {
        return None;
    }
    let now = Instant::now();
    let cached = CACHE.with_borrow_mut(|cache| {
        cache.retain(|_, value| now.duration_since(value.checked_at) < Duration::from_secs(180));
        cache
            .get(&addr)
            .copied()
            .filter(|value| now.duration_since(value.checked_at) < Duration::from_secs(60))
    });
    if let Some(cached) = cached {
        return cached.percent;
    }
    let percent = read_current(addr, name);
    CACHE.with_borrow_mut(|cache| {
        cache.insert(
            addr,
            Cache {
                checked_at: Instant::now(),
                percent,
            },
        )
    });
    percent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_framing_and_uses_the_lower_reachable_earbud() {
        let payload = [0x60, 0, 68, 60, 0, 0, 0, 79];
        let mut frame = vec![0xFD, 10, 0];
        frame.extend_from_slice(&payload);
        frame.extend_from_slice(&crc(&payload).to_le_bytes());
        frame.push(0xDD);
        assert_eq!(
            parse_frames(&frame, false).unwrap().lowest_earbud(),
            Some((60, false))
        );
        assert_eq!(parse_frames(&frame, false).unwrap().case, Some((79, false)));
        assert_eq!(parse_frames(&frame, true), None);
        assert_eq!(parse_frames(&frame[..frame.len() - 1], false), None);
        frame[6] = 1;
        assert_eq!(parse_frames(&frame, false), None);
    }
}
