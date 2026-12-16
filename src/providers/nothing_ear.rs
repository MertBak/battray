use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows_sys::core::GUID;

use super::rfcomm::Winsock;
use crate::model::{BatteryParts, ChargeStatus};

const NT_LINK: GUID = GUID::from_u128(0xaeac4a03_dff5_498f_843a_34487cf133eb);
type Reading = (u8, ChargeStatus, Option<BatteryParts>);

fn crc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |mut crc, &byte| {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xA001 } else { 0 };
        }
        crc
    })
}

fn parse_frames(stream: &[u8]) -> Option<Reading> {
    (0..stream.len()).rev().find_map(|offset| {
        let frame = &stream[offset..];
        let [0x55, 0x60, 1, op, group, size, 0, sequence, ..] = frame else {
            return None;
        };
        if !matches!((*op, *group, *sequence), (7, 0xC0, 1) | (1, 0xE0, _)) {
            return None;
        }
        let end = 8 + usize::from(*size);
        if frame.get(end..end + 2)? != crc(&frame[..end]).to_le_bytes() {
            return None;
        }
        let (&count, values) = frame[8..end].split_first()?;
        let (pairs, _) = values.get(..usize::from(count) * 2)?.as_chunks::<2>();
        let mut parts = BatteryParts::default();
        for &[side, packed] in pairs {
            let level = packed & 0x7F;
            if level > 100 {
                continue;
            }
            let reading = Some((level, packed & 0x80 != 0));
            match side {
                2 => parts.left = reading,
                3 => parts.right = reading,
                4 => parts.case = reading,
                _ => (),
            }
        }
        let (percent, charging) = parts.lowest_earbud().or(parts.case)?;
        let status = match (charging, percent) {
            (false, _) => ChargeStatus::Discharging,
            (true, 100) => ChargeStatus::Full,
            (true, _) => ChargeStatus::Charging,
        };
        Some((percent, status, Some(parts)))
    })
}

fn query(address: u64) -> Option<Reading> {
    let winsock = Winsock::start()?;
    let deadline = Instant::now() + Duration::from_millis(1800);
    let socket = winsock.connect(address, NT_LINK, deadline)?;
    let mut request = [0x55, 0x60, 1, 7, 0xC0, 0, 0, 1, 0, 0];
    let sum = crc(&request[..8]).to_le_bytes();
    request[8..].copy_from_slice(&sum);
    if !socket.send_all(&request, deadline) {
        return None;
    }
    let mut received = Vec::new();
    let mut chunk = [0; 512];
    while received.len() < 4096 {
        let len = socket.receive(&mut chunk, deadline)?;
        received.extend_from_slice(&chunk[..len]);
        if let Some(reading) = parse_frames(&received) {
            return Some(reading);
        }
    }
    None
}

#[derive(Clone, Copy)]
struct CachedReading {
    checked_at: Instant,
    reading: Option<Reading>,
}

thread_local! {
    static CACHE: RefCell<HashMap<u64, CachedReading>> = RefCell::new(HashMap::new());
}

pub(super) fn read(address: u64, name: &str) -> Option<Reading> {
    let normalized = name.trim().to_ascii_lowercase();
    if !["nothing ear", "ear (", "cmf buds"]
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
        && normalized != "ear"
    {
        return None;
    }

    let now = Instant::now();
    let cached = CACHE.with_borrow_mut(|cache| {
        cache.retain(|_, entry| now.duration_since(entry.checked_at) < Duration::from_secs(180));
        cache
            .get(&address)
            .copied()
            .filter(|entry| now.duration_since(entry.checked_at) < Duration::from_secs(60))
    });
    if let Some(entry) = cached {
        return entry.reading;
    }
    let reading = query(address);
    CACHE.with_borrow_mut(|cache| {
        cache.insert(
            address,
            CachedReading {
                checked_at: Instant::now(),
                reading,
            },
        );
    });
    reading
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_the_crc_and_ignore_case_when_reporting_the_earbuds() {
        let mut reply = vec![
            0x55,
            0x60,
            1,
            7,
            0xC0,
            7,
            0,
            1,
            3,
            2,
            66,
            3,
            0x80 | 58,
            4,
            10,
        ];
        reply.extend_from_slice(&crc(&reply).to_le_bytes());
        assert_eq!(
            parse_frames(&reply),
            Some((
                58,
                ChargeStatus::Charging,
                Some(BatteryParts {
                    left: Some((66, false)),
                    right: Some((58, true)),
                    case: Some((10, false))
                })
            ))
        );
        assert_eq!(parse_frames(&reply[..reply.len() - 1]), None);
        reply[11] = 4;
        assert_eq!(parse_frames(&reply), None);
    }
}
