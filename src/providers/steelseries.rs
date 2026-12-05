use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const STEELSERIES_VID: u16 = 0x1038;

#[derive(Clone, Copy)]
enum SsProtocol {
    /// Nova 7 Gen 2 / Jan 2026+ firmware / Nova 5: MI_03 (UP 0xFFC0), cmd [0x00, 0xB0], direct 0..=100% at r[3], status at r[4]
    NovaPercentage,
    /// Original Nova 7 / 7X / 7P: MI_03 (UP 0xFFC0), cmd [0x00, 0xB0], discrete 0..=4 at r[3], status at r[4]
    NovaDiscrete,
    /// Legacy Arctis 7 / 9 / 1 Wireless: UP 0xFF43, cmd [0x06, 0x18], direct % at r[3]
    LegacyArctis,
}

struct SsSpec {
    pid: u16,
    name: &'static str,
    proto: SsProtocol,
}

const KNOWN_STEELSERIES: &[SsSpec] = &[
    // Arctis Nova 7 Gen 2 & percentage firmware variants
    SsSpec {
        pid: 0x227E,
        name: "Arctis Nova 7 Gen 2",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22A1,
        name: "Arctis Nova 7",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x2258,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x229E,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22AD,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22A9,
        name: "Arctis Nova 7 Diablo IV",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22A5,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22A7,
        name: "Arctis Nova 7P",
        proto: SsProtocol::NovaPercentage,
    },
    // Arctis Nova 5 series
    SsSpec {
        pid: 0x2232,
        name: "Arctis Nova 5",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x2253,
        name: "Arctis Nova 5X",
        proto: SsProtocol::NovaPercentage,
    },
    SsSpec {
        pid: 0x22A3,
        name: "Arctis Nova 5P",
        proto: SsProtocol::NovaPercentage,
    },
    // Original Arctis Nova 7 (discrete 0-4)
    SsSpec {
        pid: 0x2202,
        name: "Arctis Nova 7",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x2206,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x220A,
        name: "Arctis Nova 7P",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x223A,
        name: "Arctis Nova 7 Diablo IV",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x227A,
        name: "Arctis Nova 7 WoW",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x22A4,
        name: "Arctis Nova 7X",
        proto: SsProtocol::NovaDiscrete,
    },
    // Legacy Arctis Wireless
    SsSpec {
        pid: 0x1260,
        name: "Arctis 7",
        proto: SsProtocol::LegacyArctis,
    },
    SsSpec {
        pid: 0x12AD,
        name: "Arctis 7 (2019)",
        proto: SsProtocol::LegacyArctis,
    },
    SsSpec {
        pid: 0x12B3,
        name: "Arctis 1 Wireless",
        proto: SsProtocol::LegacyArctis,
    },
    SsSpec {
        pid: 0x12C2,
        name: "Arctis 9 Wireless",
        proto: SsProtocol::LegacyArctis,
    },
    SsSpec {
        pid: 0x12D7,
        name: "Arctis 7+",
        proto: SsProtocol::NovaDiscrete,
    },
    SsSpec {
        pid: 0x220E,
        name: "Arctis 7+ P",
        proto: SsProtocol::NovaDiscrete,
    },
];

fn parse_nova_status_packet(resp: &[u8], discrete: bool) -> Option<(Option<u8>, ChargeStatus)> {
    if resp.len() < 5 || resp[1] != 0xB0 {
        return None;
    }
    let raw_level = resp[3];
    let state_byte = resp[4];

    if state_byte == 0x00 {
        return Some((None, ChargeStatus::Sleeping));
    }

    let pct = if discrete {
        (raw_level.min(4) as u16 * 25) as u8
    } else {
        raw_level.min(100)
    };

    let status = match state_byte {
        0x01 | 0x02 => {
            if pct >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        _ => ChargeStatus::Discharging,
    };

    Some((Some(pct), status))
}

fn poll_nova(dev: &HidDeviceEntry, discrete: bool) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let out_len = (dev.output_len as usize).max(65);
    let in_len = (dev.input_len as usize).max(65);

    // Drain any pending async notifications without blocking
    let mut drain = vec![0u8; in_len];
    for _ in 0..4 {
        if handle.read_overlapped(&mut drain, 15).is_none() {
            break;
        }
    }

    let mut req = vec![0u8; out_len];
    req[0] = 0x00; // Windows HID Report ID
    req[1] = 0xB0; // Device status query
    if !handle.write_overlapped(&req, 350) {
        return None;
    }

    let mut resp = vec![0u8; in_len];
    for _ in 0..6 {
        let Some(n) = handle.read_overlapped(&mut resp, 350) else {
            break;
        };
        if let Some(parsed) = parse_nova_status_packet(&resp[..n], discrete) {
            return Some(parsed);
        }
    }

    None
}

fn poll_legacy(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let out_len = (dev.output_len as usize).max(32);
    let in_len = (dev.input_len as usize).max(32);

    let mut req = vec![0u8; out_len];
    req[0] = 0x06;
    req[1] = 0x18;
    if !handle.write_overlapped(&req, 300) {
        return None;
    }

    let mut resp = vec![0u8; in_len];
    let n = handle.read_overlapped(&mut resp, 350)?;
    if n < 4 {
        return None;
    }
    let pct = resp[3].min(100);
    if pct == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    Some((Some(pct), ChargeStatus::Discharging))
}

pub fn poll_steelseries(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen_pids = HashSet::new();

    for dev in hid_devices {
        if dev.vid != STEELSERIES_VID {
            continue;
        }
        let spec = KNOWN_STEELSERIES.iter().find(|s| s.pid == dev.pid);

        // Match interface by usage page
        let proto = match spec {
            Some(s) => match s.proto {
                SsProtocol::NovaPercentage | SsProtocol::NovaDiscrete => {
                    if dev.usage_page != 0xFFC0 || dev.usage != 0x0001 {
                        continue;
                    }
                    s.proto
                }
                SsProtocol::LegacyArctis => {
                    if dev.usage_page != 0xFF43 {
                        continue;
                    }
                    s.proto
                }
            },
            None => {
                // Fallback for unknown future Nova wireless headsets on UP 0xFFC0
                if dev.usage_page == 0xFFC0 && dev.usage == 0x0001 && dev.input_len >= 64 {
                    SsProtocol::NovaPercentage
                } else {
                    continue;
                }
            }
        };

        if !seen_pids.insert(dev.pid) {
            continue;
        }

        let name = if !dev.product.is_empty() {
            dev.product.clone()
        } else if let Some(s) = spec {
            s.name.to_string()
        } else {
            format!("SteelSeries Headset ({:04X})", dev.pid)
        };

        let result = match proto {
            SsProtocol::NovaPercentage => poll_nova(dev, false),
            SsProtocol::NovaDiscrete => poll_nova(dev, true),
            SsProtocol::LegacyArctis => poll_legacy(dev),
        };

        if let Some((percent, status)) = result {
            out.push(DeviceBattery {
                id: format!("steelseries:{:04x}", dev.pid),
                name,
                kind: DeviceKind::Headset,
                connection: ConnectionType::Wireless24G,
                percent,
                status,
                container_id: dev.container_id.clone(),
                last_seen: Instant::now(),
            });
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_nova7_gen2_percentage_report() {
        let pkt = [0x00, 0xB0, 0x03, 0x35, 0x03, 0x64, 0x61];
        assert_eq!(
            parse_nova_status_packet(&pkt, false),
            Some((Some(53), ChargeStatus::Discharging))
        );
    }

    #[test]
    fn parse_nova7_charging_and_offline() {
        let chg = [0x00, 0xB0, 0x03, 80, 0x01];
        assert_eq!(
            parse_nova_status_packet(&chg, false),
            Some((Some(80), ChargeStatus::Charging))
        );

        let off = [0x00, 0xB0, 0x00, 0, 0x00];
        assert_eq!(
            parse_nova_status_packet(&off, false),
            Some((None, ChargeStatus::Sleeping))
        );

        let gen1 = [0x00, 0xB0, 0x03, 3, 0x03];
        assert_eq!(
            parse_nova_status_packet(&gen1, true),
            Some((Some(75), ChargeStatus::Discharging))
        );
    }
}
