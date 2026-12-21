use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows_sys::core::GUID;

use super::rfcomm::{Socket, Winsock};
use crate::model::{BatteryParts, ChargeStatus};

const SERVICES: [GUID; 2] = [
    GUID::from_u128(0x96cc203e_5068_46ad_b32d_e316f5e069ba),
    GUID::from_u128(0x956c7b26_d49a_4ba8_b03f_b17d393cb6e2),
];
type Reading = (u8, ChargeStatus, Option<BatteryParts>);

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

fn encode(kind: u8, sequence: u8, payload: &[u8]) -> Vec<u8> {
    let mut content = vec![kind, sequence];
    content.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    content.extend_from_slice(payload);
    content.push(checksum(&content));
    let mut frame = vec![0x3E];
    for byte in content {
        if matches!(byte, 0x3C..=0x3E) {
            frame.extend_from_slice(&[0x3D, byte & 0xEF]);
        } else {
            frame.push(byte);
        }
    }
    frame.push(0x3C);
    frame
}

fn decode(frame: &[u8]) -> Option<(u8, u8, Vec<u8>)> {
    let mut content = Vec::with_capacity(frame.len());
    let mut bytes = frame.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte == 0x3D {
            let escaped = bytes.next()?;
            if !(0x2C..=0x2E).contains(&escaped) {
                return None;
            }
            content.push(escaped | 0x10);
        } else {
            content.push(byte);
        }
    }
    let [kind, sequence @ 0..=1, a, b, c, d, remaining @ ..] = content.as_slice() else {
        return None;
    };
    let payload_len = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
    let (&sum, payload) = remaining.split_last()?;
    if payload.len() != payload_len || checksum(&content[..content.len() - 1]) != sum {
        return None;
    }
    Some((*kind, *sequence, payload.to_vec()))
}

fn take_frame(buffer: &mut Vec<u8>) -> Option<(u8, u8, Vec<u8>)> {
    while let Some(start) = buffer.iter().position(|&byte| byte == 0x3E) {
        buffer.drain(..start);
        let stop = buffer[1..]
            .iter()
            .position(|&byte| matches!(byte, 0x3C | 0x3E))?
            + 1;
        if buffer[stop] == 0x3E {
            buffer.drain(..stop);
            continue;
        }
        let decoded = decode(&buffer[1..stop]);
        buffer.drain(..=stop);
        if decoded.is_some() {
            return decoded;
        }
    }
    buffer.clear();
    None
}

struct Session {
    socket: Socket,
    sequence: u8,
    buffer: Vec<u8>,
    deadline: Instant,
}

impl Session {
    fn ask(&mut self, command: [u8; 2], response: u8, match_type: bool) -> Option<Vec<u8>> {
        let until = (Instant::now() + Duration::from_millis(800)).min(self.deadline);
        if !self
            .socket
            .send_all(&encode(0x0C, self.sequence, &command), until)
        {
            return None;
        }
        let mut chunk = [0; 512];
        for _ in 0..32 {
            if let Some((kind, sequence, payload)) = take_frame(&mut self.buffer) {
                match kind {
                    1 if payload.is_empty() => self.sequence = sequence,
                    0x0C => {
                        if !self.socket.send_all(&encode(1, sequence ^ 1, &[]), until) {
                            return None;
                        }
                        if payload.first() == Some(&response)
                            && (!match_type || payload.get(1) == Some(&command[1]))
                        {
                            return Some(payload);
                        }
                    }
                    _ => (),
                }
            } else {
                if self.buffer.len() >= 4096 {
                    return None;
                }
                let read = self.socket.receive(&mut chunk, until)?;
                self.buffer.extend_from_slice(&chunk[..read]);
            }
        }
        None
    }
}

fn supported_types(payload: &[u8]) -> Option<Vec<u8>> {
    let [7, 0, count, fields @ ..] = payload else {
        return None;
    };
    let entries = fields.get(..usize::from(*count) * 2)?;
    let mut types: Vec<_> = entries
        .iter()
        .step_by(2)
        .filter_map(|entry| match *entry {
            0x20 => Some(0),
            0x28 => Some(8),
            0x21 => Some(1),
            0x29 => Some(9),
            _ => None,
        })
        .collect();
    types.sort_by_key(|&kind| (kind & 1 == 0, kind < 8));
    types.dedup();
    Some(types)
}

fn parse_battery(payload: &[u8]) -> Option<Reading> {
    let (percent, charging, parts) = match payload {
        [0x11 | 0x23, 0 | 8, level @ 0..=100, state @ 0..=1, ..] => (*level, *state != 0, None),
        [0x11 | 0x23, 1 | 9, l, lc @ 0..=1, r, rc @ 0..=1, ..] => {
            let earbud = |level, state| (1..=100).contains(&level).then_some((level, state == 1));
            let parts = BatteryParts {
                left: earbud(*l, *lc),
                right: earbud(*r, *rc),
                case: None,
            };
            let (level, charge) = parts.lowest_earbud()?;
            (level, charge, Some(parts))
        }
        _ => return None,
    };
    let status = if charging {
        if percent == 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Discharging
    };
    Some((percent, status, parts))
}

fn read_current(address: u64, earbuds: bool) -> Option<Reading> {
    let winsock = Winsock::start()?;
    let deadline = Instant::now() + Duration::from_millis(3500);
    let socket = SERVICES.into_iter().find_map(|service| {
        winsock.connect(
            address,
            service,
            (Instant::now() + Duration::from_millis(1000)).min(deadline),
        )
    })?;
    let mut session = Session {
        socket,
        sequence: 0,
        buffer: Vec::new(),
        deadline,
    };
    let modern = session
        .ask([0, 0], 1, false)
        .is_some_and(|info| info.len() >= 8);
    let (request, response) = if modern { (0x22, 0x23) } else { (0x10, 0x11) };
    let types = if modern {
        session
            .ask([6, 0], 7, true)
            .and_then(|payload| supported_types(&payload))
            .filter(|types| !types.is_empty())
            .unwrap_or_else(|| if earbuds { vec![1, 9] } else { vec![0, 8] })
    } else if earbuds {
        vec![1, 0]
    } else {
        vec![0]
    };
    types.into_iter().find_map(|kind| {
        let mut reading = parse_battery(&session.ask([request, kind], response, true)?)?;
        if let Some(parts) = &mut reading.2 {
            let case_types: &[u8] = if modern { &[0x0A, 0x02] } else { &[0x02] };
            for &case_type in case_types {
                if let Some(reply) = session.ask([request, case_type], response, true)
                    && let [_, _, level @ 1..=100, charge @ 0..=1, ..] = reply.as_slice()
                {
                    parts.case = Some((*level, *charge == 1));
                    break;
                }
            }
        }
        Some(reading)
    })
}

#[derive(Clone, Copy)]
struct CacheEntry {
    written_at: Instant,
    reading: Option<Reading>,
}

thread_local! {
    static CACHE: RefCell<HashMap<u64, CacheEntry>> = RefCell::new(HashMap::new());
}

pub(super) fn read(address: u64, name: &str) -> Option<Reading> {
    let lower = name.trim().to_ascii_lowercase();
    let model = lower.strip_prefix("sony ").unwrap_or(&lower);
    let earbuds = ["wf-", "linkbuds"]
        .iter()
        .any(|prefix| model.starts_with(prefix));
    if !earbuds
        && !["wh-", "wi-", "mdr-"]
            .iter()
            .any(|prefix| model.starts_with(prefix))
    {
        return None;
    }
    let now = Instant::now();
    let cached = CACHE.with_borrow_mut(|cache| {
        cache.retain(|_, item| now.duration_since(item.written_at) < Duration::from_secs(180));
        cache
            .get(&address)
            .copied()
            .filter(|item| now.duration_since(item.written_at) < Duration::from_secs(60))
    });
    if let Some(cached) = cached {
        return cached.reading;
    }
    let reading = read_current(address, earbuds);
    CACHE.with_borrow_mut(|cache| {
        cache.insert(
            address,
            CacheEntry {
                written_at: Instant::now(),
                reading,
            },
        )
    });
    reading
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deframes_partial_packets_and_resynchronizes() {
        let frame = encode(0x0C, 1, &[0x23, 8, 0x3C, 1]);
        let mut stream = vec![1, 0x3E, 0x12];
        stream.extend_from_slice(&frame[..frame.len() - 1]);
        assert!(take_frame(&mut stream).is_none());
        stream.push(0x3C);
        let (kind, sequence, payload) = take_frame(&mut stream).unwrap();
        assert_eq!((kind, sequence), (0x0C, 1));
        assert_eq!(
            parse_battery(&payload),
            Some((60, ChargeStatus::Charging, None))
        );
        let mut invalid = encode(0x0C, 0, &[0x11, 0, 40, 0]);
        invalid[9] ^= 1;
        assert!(take_frame(&mut invalid).is_none());
    }

    #[test]
    fn supported_types_and_disconnected_earbuds() {
        assert_eq!(
            supported_types(&[7, 0, 3, 0x28, 0, 0x29, 1, 0x2A, 0]),
            Some(vec![9, 8])
        );
        assert_eq!(
            parse_battery(&[0x23, 9, 0, 0, 43, 1]),
            Some((
                43,
                ChargeStatus::Charging,
                Some(BatteryParts {
                    left: None,
                    right: Some((43, true)),
                    case: None
                })
            ))
        );
        assert!(parse_battery(&[0x23, 2, 87, 0]).is_none());
    }
}
