use std::collections::{HashMap, HashSet};
use std::thread;
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const RAZER_VID: u16 = 0x1532;

struct RazerSpec {
    pid: u16,
    name: &'static str,
    tx_id: u8,
    connection: ConnectionType,
}

const RAZER_HEADSET_PIDS: &[(u16, &str, u8)] = &[
    (0x051A, "Razer Nari", 0xFF),
    (0x051C, "Razer Nari Ultimate", 0xFF),
    (0x051E, "Razer Nari Essential", 0xFF),
    (0x0528, "Razer BlackShark V2 Pro", 0xFF),
    (0x0534, "Razer Kraken V3 Pro", 0xFF),
    (0x053A, "Razer Kaira Pro", 0xFF),
    (0x0541, "Razer Barracuda Pro", 0xFF),
    (0x0546, "Razer Barracuda X", 0xFF),
    (0x0555, "Razer BlackShark V2 Pro (2023)", 0xFF),
    (0x0558, "Razer Kraken V4 Pro", 0xFF),
];

fn guess_razer_kind(pid: u16, name: &str) -> DeviceKind {
    if RAZER_HEADSET_PIDS.iter().any(|&(p, _, _)| p == pid) {
        return DeviceKind::Headset;
    }
    let l = name.to_ascii_lowercase();
    if l.contains("blackshark")
        || l.contains("barracuda")
        || l.contains("kraken")
        || l.contains("nari")
        || l.contains("kaira")
        || l.contains("headset")
    {
        DeviceKind::Headset
    } else if l.contains("blackwidow") || l.contains("deathstalker") || l.contains("keyboard") {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Mouse
    }
}

const KNOWN_RAZER_DEVICES: &[RazerSpec] = &[
    // DeathAdder V4 Pro
    RazerSpec {
        pid: 0x00CC,
        name: "Razer DeathAdder V4 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00CD,
        name: "Razer DeathAdder V4 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Basilisk V3 Pro 35K
    RazerSpec {
        pid: 0x00C4,
        name: "Razer Basilisk V3 Pro 35K",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00C5,
        name: "Razer Basilisk V3 Pro 35K",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper V3 Pro
    RazerSpec {
        pid: 0x00C0,
        name: "Razer Viper V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00C1,
        name: "Razer Viper V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper V3 HyperSpeed
    RazerSpec {
        pid: 0x00B8,
        name: "Razer Viper V3 HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper V2 Pro
    RazerSpec {
        pid: 0x00A5,
        name: "Razer Viper V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00A6,
        name: "Razer Viper V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // DeathAdder V3 Pro
    RazerSpec {
        pid: 0x00B6,
        name: "Razer DeathAdder V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00B7,
        name: "Razer DeathAdder V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // DeathAdder V3 HyperSpeed
    RazerSpec {
        pid: 0x00C2,
        name: "Razer DeathAdder V3 HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00C3,
        name: "Razer DeathAdder V3 HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // HyperPolling Wireless Dongle (shared across Viper V2 Pro / DA V3 Pro / Basilisk V3 Pro / Cobra Pro)
    RazerSpec {
        pid: 0x00B3,
        name: "Razer HyperPolling Wireless",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Basilisk V3 Pro
    RazerSpec {
        pid: 0x00AA,
        name: "Razer Basilisk V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00AB,
        name: "Razer Basilisk V3 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Cobra Pro
    RazerSpec {
        pid: 0x00AF,
        name: "Razer Cobra Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00B0,
        name: "Razer Cobra Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper Mini Signature Edition
    RazerSpec {
        pid: 0x00AC,
        name: "Razer Viper Mini SE",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00AD,
        name: "Razer Viper Mini SE",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Naga V2 Pro / HyperSpeed
    RazerSpec {
        pid: 0x00A7,
        name: "Razer Naga V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x00A8,
        name: "Razer Naga V2 Pro",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    RazerSpec {
        pid: 0x00B4,
        name: "Razer Naga V2 HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Viper Ultimate
    RazerSpec {
        pid: 0x007A,
        name: "Razer Viper Ultimate",
        tx_id: 0x3F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x007B,
        name: "Razer Viper Ultimate",
        tx_id: 0x3F,
        connection: ConnectionType::Wireless24G,
    },
    // Basilisk Ultimate / X HyperSpeed
    RazerSpec {
        pid: 0x0086,
        name: "Razer Basilisk Ultimate",
        tx_id: 0x3F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x0088,
        name: "Razer Basilisk Ultimate",
        tx_id: 0x3F,
        connection: ConnectionType::Wireless24G,
    },
    RazerSpec {
        pid: 0x0083,
        name: "Razer Basilisk X HyperSpeed",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // DeathAdder V2 Pro
    RazerSpec {
        pid: 0x007C,
        name: "Razer DeathAdder V2 Pro",
        tx_id: 0x3F,
        connection: ConnectionType::Usb,
    },
    RazerSpec {
        pid: 0x007D,
        name: "Razer DeathAdder V2 Pro",
        tx_id: 0x3F,
        connection: ConnectionType::Wireless24G,
    },
    // Orochi V2
    RazerSpec {
        pid: 0x0094,
        name: "Razer Orochi V2",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    // Pro Click / Pro Click Mini
    RazerSpec {
        pid: 0x0077,
        name: "Razer Pro Click",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
    RazerSpec {
        pid: 0x009A,
        name: "Razer Pro Click Mini",
        tx_id: 0x1F,
        connection: ConnectionType::Wireless24G,
    },
];

fn razer_query(handle: &HidHandle, tx_id: u8, cmd_id: u8) -> Option<(u8, u8)> {
    let mut pkt = [0u8; 91];
    pkt[0] = 0x00; // Report ID
    pkt[1] = 0x00; // Status: new command
    pkt[2] = tx_id;
    pkt[6] = 0x02; // Data size
    pkt[7] = 0x07; // Command class: Power / Battery
    pkt[8] = cmd_id;

    let mut crc = 0u8;
    for &b in &pkt[3..89] {
        crc ^= b;
    }
    pkt[89] = crc;

    if !handle.set_feature(&pkt) {
        return None;
    }

    // Razer HyperPolling wireless dongles need ~150-180ms to relay to mouse and receive response
    thread::sleep(Duration::from_millis(165));

    let mut resp = [0u8; 91];
    resp[0] = 0x00;
    if !handle.get_feature(&mut resp) {
        return None;
    }

    let status = resp[1];
    if status == 0x02 && resp[7] == 0x07 && resp[8] == cmd_id {
        Some((status, resp[10]))
    } else if status == 0x01 || status == 0x04 || status == 0x05 {
        // Busy / timeout / device asleep
        Some((status, 0))
    } else {
        None
    }
}

pub fn poll_razer(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut resolved = HashSet::new();
    let mut sleeping = HashMap::new();

    for dev in hid_devices {
        if dev.vid != RAZER_VID || dev.feature_len < 91 {
            continue;
        }
        if resolved.contains(dev.physical_key()) {
            continue;
        }

        let spec = KNOWN_RAZER_DEVICES.iter().find(|s| s.pid == dev.pid);
        let headset_spec = RAZER_HEADSET_PIDS.iter().find(|&&(p, _, _)| p == dev.pid);
        let name = if !dev.product.is_empty() {
            dev.product.clone()
        } else if let Some(s) = spec {
            s.name.to_string()
        } else if let Some(&(_, hname, _)) = headset_spec {
            hname.to_string()
        } else {
            format!("Razer Wireless ({:04X})", dev.pid)
        };
        let kind = guess_razer_kind(dev.pid, &name);
        let connection = spec
            .map(|s| s.connection)
            .unwrap_or(ConnectionType::Wireless24G);

        let tx_candidates: &[u8] = if let Some(s) = spec {
            match s.tx_id {
                0x1F => &[0x1F],
                0x3F => &[0x3F],
                _ => &[0xFF],
            }
        } else if headset_spec.is_some() {
            &[0xFF, 0x1F]
        } else {
            &[0x1F, 0x3F, 0xFF]
        };

        let Some(handle) = HidHandle::open_feature(&dev.path) else {
            continue;
        };

        let mut batt_result: Option<(u8, u8)> = None;
        let mut working_tx = tx_candidates[0];
        for &tx in tx_candidates {
            if let Some((status, val)) = razer_query(&handle, tx, 0x80) {
                batt_result = Some((status, val));
                working_tx = tx;
                if status == 0x02 {
                    break;
                }
            }
        }

        let Some((status_code, raw_batt)) = batt_result else {
            // If it's a known wireless device dongle that didn't respond, report as sleeping
            if spec.is_some() || headset_spec.is_some() {
                sleeping.entry(dev.physical_key()).or_insert(DeviceBattery {
                    id: dev.stable_id(format!("razer:{:04x}", dev.pid)),
                    name,
                    kind,
                    connection,
                    percent: None,
                    status: ChargeStatus::Sleeping,
                    container_id: dev.container_id.clone(),
                    eta_minutes: None,
                    since_charge_mins: None,
                    battery_parts: None,
                    history_points: Vec::new(),
                    last_seen: Instant::now(),
                });
            }
            continue;
        };

        let charging = if status_code == 0x02 {
            razer_query(&handle, working_tx, 0x84)
                .map(|(st, v)| st == 0x02 && v == 1)
                .unwrap_or(false)
        } else {
            false
        };

        let (percent, charge_status) = if status_code != 0x02 || (raw_batt == 0 && !charging) {
            (None, ChargeStatus::Sleeping)
        } else {
            let pct = (((raw_batt as u32) * 100 + 127) / 255).min(100) as u8;
            let st = if charging {
                if pct >= 100 {
                    ChargeStatus::Full
                } else {
                    ChargeStatus::Charging
                }
            } else {
                ChargeStatus::Discharging
            };
            (Some(pct), st)
        };

        let device = DeviceBattery {
            id: dev.stable_id(format!("razer:{:04x}", dev.pid)),
            name,
            kind,
            connection,
            percent,
            status: charge_status,
            container_id: dev.container_id.clone(),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        if charge_status == ChargeStatus::Sleeping {
            sleeping.entry(dev.physical_key()).or_insert(device);
        } else {
            resolved.insert(dev.physical_key());
            sleeping.remove(dev.physical_key());
            out.push(device);
        }
    }
    out.extend(sleeping.into_values());

    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn razer_raw_battery_scales_to_percent() {
        let scale = |raw: u8| (((raw as u32) * 100 + 127) / 255).min(100) as u8;
        assert_eq!(scale(0), 0);
        assert_eq!(scale(0x12), 7); // 18 / 255 ≈ 7%
        assert_eq!(scale(128), 50);
        assert_eq!(scale(255), 100);
    }

    #[test]
    fn razer_feature_packet_checksum() {
        let mut pkt = [0u8; 91];
        pkt[2] = 0x1F;
        pkt[6] = 0x02;
        pkt[7] = 0x07;
        pkt[8] = 0x80;
        let mut crc = 0u8;
        for &b in &pkt[3..89] {
            crc ^= b;
        }
        assert_eq!(crc, 0x02 ^ 0x07 ^ 0x80);
    }
}
