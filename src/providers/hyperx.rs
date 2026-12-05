use std::collections::HashSet;
use std::thread;
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const HP_HYPERX_VID: u16 = 0x03F0;
const KINGSTON_HYPERX_VID: u16 = 0x0951;

#[derive(Clone, Copy)]
enum HyperXProto {
    /// HyperX Cloud II Wireless (HP 03F0:0696, 03F0:018B; Kingston 0951:1718)
    Cloud2Wireless,
    /// HyperX Cloud Alpha Wireless (HP 03F0:098D)
    CloudAlphaWireless,
}

struct HyperXSpec {
    vid: u16,
    pid: u16,
    name: &'static str,
    proto: HyperXProto,
}

const KNOWN_HYPERX: &[HyperXSpec] = &[
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x0696,
        name: "HyperX Cloud II Wireless",
        proto: HyperXProto::Cloud2Wireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x018B,
        name: "HyperX Cloud II Wireless",
        proto: HyperXProto::Cloud2Wireless,
    },
    HyperXSpec {
        vid: KINGSTON_HYPERX_VID,
        pid: 0x1718,
        name: "HyperX Cloud II Wireless",
        proto: HyperXProto::Cloud2Wireless,
    },
    HyperXSpec {
        vid: HP_HYPERX_VID,
        pid: 0x098D,
        name: "HyperX Cloud Alpha Wireless",
        proto: HyperXProto::CloudAlphaWireless,
    },
];

fn parse_cloud2_level(resp: &[u8]) -> Option<u8> {
    if resp.len() >= 8 && resp[0] == 0x06 && resp[1] == 0xFF && resp[2] == 0xBB && resp[3] == 0x02 {
        Some(resp[7].min(100))
    } else {
        None
    }
}

fn parse_cloud2_charging(resp: &[u8]) -> Option<bool> {
    if resp.len() >= 5 && resp[0] == 0x06 && resp[1] == 0xFF && resp[2] == 0xBB && resp[3] == 0x03 {
        Some(resp[4] == 1)
    } else {
        None
    }
}

fn cloud2_exchange(handle: &HidHandle, out_len: usize, in_len: usize, cmd: u8) -> Option<Vec<u8>> {
    let mut req = vec![0u8; out_len.max(52)];
    req[0] = 0x06;
    req[1] = 0xFF;
    req[2] = 0xBB;
    req[3] = cmd;
    if !handle.write_overlapped(&req, 250) {
        return None;
    }
    thread::sleep(Duration::from_millis(80));
    let mut resp = vec![0u8; in_len.max(20)];
    let n = handle.read_overlapped(&mut resp, 400)?;
    resp.truncate(n);
    Some(resp)
}

fn poll_cloud2(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let lvl_resp = cloud2_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x02,
    )?;
    let pct = parse_cloud2_level(&lvl_resp)?;
    if pct == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let charging = cloud2_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x03,
    )
    .and_then(|r| parse_cloud2_charging(&r))
    .unwrap_or(false);
    let status = if charging {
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

fn cloud_alpha_exchange(
    handle: &HidHandle,
    out_len: usize,
    in_len: usize,
    subcmd: u8,
) -> Option<Vec<u8>> {
    let mut req = vec![0u8; out_len.max(31)];
    req[0] = 0x21;
    req[1] = 0xBB;
    req[2] = subcmd;
    if !handle.write_overlapped(&req, 250) {
        return None;
    }
    let mut resp = vec![0u8; in_len.max(31)];
    let n = handle.read_overlapped(&mut resp, 450)?;
    resp.truncate(n);
    Some(resp)
}

fn poll_cloud_alpha(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    // 0x03 = connection status (resp[3] == 0x01 means offline)
    let conn = cloud_alpha_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x03,
    )?;
    if conn.len() < 4 || conn[3] == 0x01 {
        return Some((None, ChargeStatus::Sleeping));
    }

    // 0x0C = charging status
    let charging = cloud_alpha_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x0C,
    )
    .is_some_and(|r| r.len() >= 4 && r[3] == 0x01);

    // 0x0B = battery percentage
    let batt = cloud_alpha_exchange(
        &handle,
        dev.output_len as usize,
        dev.input_len as usize,
        0x0B,
    )?;
    if batt.len() < 4 {
        return None;
    }
    let pct = batt[3].min(100);
    let status = if charging {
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

pub fn poll_hyperx(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for dev in hid_devices {
        let Some(spec) = KNOWN_HYPERX
            .iter()
            .find(|s| s.vid == dev.vid && s.pid == dev.pid)
        else {
            continue;
        };

        match spec.proto {
            HyperXProto::Cloud2Wireless => {
                if dev.usage_page != 0xFF90 || dev.usage != 0x0303 {
                    continue;
                }
            }
            HyperXProto::CloudAlphaWireless => {
                if dev.usage_page < 0xFF00 || dev.output_len < 31 || dev.input_len < 31 {
                    continue;
                }
            }
        }

        if !seen.insert((dev.vid, dev.pid)) {
            continue;
        }

        let res = match spec.proto {
            HyperXProto::Cloud2Wireless => poll_cloud2(dev),
            HyperXProto::CloudAlphaWireless => poll_cloud_alpha(dev),
        };

        if let Some((percent, status)) = res {
            let name = if !dev.product.is_empty() {
                dev.product.clone()
            } else {
                spec.name.to_string()
            };
            out.push(DeviceBattery {
                id: format!("hyperx:{:04x}:{:04x}", dev.vid, dev.pid),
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
    fn parse_cloud2_wireless_reports() {
        let lvl = [0x06, 0xFF, 0xBB, 0x02, 0x00, 0x0E, 0xF0, 78, 0, 0];
        assert_eq!(parse_cloud2_level(&lvl), Some(78));

        let chg = [0x06, 0xFF, 0xBB, 0x03, 0x01, 0, 0, 0];
        assert_eq!(parse_cloud2_charging(&chg), Some(true));

        let dis = [0x06, 0xFF, 0xBB, 0x03, 0x00, 0, 0, 0];
        assert_eq!(parse_cloud2_charging(&dis), Some(false));
    }
}
