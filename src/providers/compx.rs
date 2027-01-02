use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle, poll_stopped};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

/// Known USB Vendor IDs for CompX / Nordic 2.4 GHz lightweight gaming mice:
/// Lamzu, VXE, VGN, ATK, Pulsar, Attack Shark, Darmoshark, Zaopin, Ninjutso, Scyrox, Incott, Hitscan.
const COMPX_VENDOR_IDS: &[u16] = &[
    0x3554, // CompX / Shenzhen Jiangmeng (Lamzu, VXE, VGN, Attack Shark, Zaopin, Darmoshark, Scyrox, Incott)
    0x373B, // ATK / VXE (ATK F1/X1/A9, VXE R1/Mad R)
    0x373E, // Lamzu
    0x37B0, // Lamzu
    0x3710, // Pulsar (X2/X2H/X3/Xlite Link 8K)
    0x36A7, // WLMouse (Beast X / Sword X)
    0x248A, // Telink wireless OEM (Ajazz / MCHOSE / Zaopin / Aula)
    0x352D, // MCHOSE / CompX wireless variant
    0x25A7, // Areson / Attack Shark / CompX OEM
    0x3555, // CompX OEM variant
];

const AURORA_VENDOR_IDS: &[u16] = &[0x3554, 0x36A7, 0x373E, 0x37B0];
const GLORIOUS_VID: u16 = 0x258A;

struct GloriousSpec {
    pid_wireless: u16,
    pid_wired: u16,
    name: &'static str,
}

const KNOWN_GLORIOUS_MICE: &[GloriousSpec] = &[
    GloriousSpec {
        pid_wireless: 0x2022,
        pid_wired: 0x2011,
        name: "Glorious Model O Wireless",
    },
    GloriousSpec {
        pid_wireless: 0x2024,
        pid_wired: 0x2013,
        name: "Glorious Model O- Wireless",
    },
    GloriousSpec {
        pid_wireless: 0x2023,
        pid_wired: 0x2012,
        name: "Glorious Model D Wireless",
    },
    GloriousSpec {
        pid_wireless: 0x2025,
        pid_wired: 0x2014,
        name: "Glorious Model D- Wireless",
    },
];

const USAGE_PAGE_COMPX: u16 = 0xFF02;
const USAGE_PAGE_AURORA: u16 = 0xFFFF;

const COMPX_REPORT_ID: u8 = 0x08;
const COMPX_BATTERY_CMD: u8 = 0x04;
const COMPX_CHECKSUM_MAGIC: u8 = 0x55;
const COMPX_FRAME_LEN: usize = 17;

/// Read-only CompX battery query: `[0x08, 0x04, 0..0, 0x49]` (`sum == 0x55 mod 256`).
const COMPX_REQUEST: [u8; COMPX_FRAME_LEN] = [
    0x08, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x49,
];

const AURORA_REPLY_TAG: u8 = 0xA1;
const AURORA_REPLY_TAG_ALT: u8 = 0xA2;
const AURORA_BATTERY_CMD: u8 = 0x83;
const AURORA_LEGACY_CMD: u8 = 0x8F;
const AURORA_REPORT_LEN: usize = 65;

/// Official CompX/Lamzu Li-Po discharge curve (3050 mV = 0% .. 4110 mV = 100%, 5% steps).
const COMPX_VOLTAGE_CURVE_MV: [u16; 21] = [
    3050, 3420, 3480, 3540, 3600, 3660, 3720, 3760, 3800, 3840, 3880, 3920, 3940, 3960, 3980, 4000,
    4020, 4040, 4060, 4080, 4110,
];
const MIN_VALID_VOLTAGE_MV: u16 = 2500;
const MAX_VALID_VOLTAGE_MV: u16 = 5000;

fn compx_checksum(bytes: &[u8]) -> u8 {
    let sum = bytes.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    COMPX_CHECKSUM_MAGIC.wrapping_sub(sum)
}

fn compx_voltage_to_percent(voltage_mv: Option<u16>) -> Option<u8> {
    let mv = voltage_mv?;
    if !(MIN_VALID_VOLTAGE_MV..=MAX_VALID_VOLTAGE_MV).contains(&mv) {
        return None;
    }
    if mv <= COMPX_VOLTAGE_CURVE_MV[0] {
        return Some(0);
    }
    if mv >= COMPX_VOLTAGE_CURVE_MV[COMPX_VOLTAGE_CURVE_MV.len() - 1] {
        return Some(100);
    }
    for (idx, win) in COMPX_VOLTAGE_CURVE_MV.windows(2).enumerate() {
        let (lo, hi) = (win[0], win[1]);
        if mv <= hi {
            let base = (idx as u8).saturating_mul(5);
            let step = ((mv - lo) as u32 * 5 / (hi - lo) as u32) as u8;
            return Some((base + step).min(100));
        }
    }
    Some(100)
}

fn voltage_be(data: &[u8], offset: usize) -> Option<u16> {
    let hi = *data.get(offset)?;
    let lo = *data.get(offset + 1)?;
    let mv = ((hi as u16) << 8) | (lo as u16);
    (MIN_VALID_VOLTAGE_MV..=MAX_VALID_VOLTAGE_MV)
        .contains(&mv)
        .then_some(mv)
}

/// Parse a CompX 16/17-byte battery response frame (with or without leading report ID `0x08`).
pub(crate) fn parse_compx_packet(data: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    let (raw_level, state_raw, voltage_mv) = if data.len() >= COMPX_FRAME_LEN
        && data[0] == COMPX_REPORT_ID
        && data[1] == COMPX_BATTERY_CMD
    {
        if !data[2..5].iter().all(|&b| b == 0) {
            return None;
        }
        if data[16] != compx_checksum(&data[..16]) {
            return None;
        }
        (data[6], data[7], voltage_be(data, 8))
    } else if data.len() == 16 && data[0] == COMPX_REPORT_ID && data[1] == COMPX_BATTERY_CMD {
        if !data[2..5].iter().all(|&b| b == 0) {
            return None;
        }
        (data[6], data[7], voltage_be(data, 8))
    } else if data.len() == 16 && data[0] == COMPX_BATTERY_CMD {
        if !data[1..4].iter().all(|&b| b == 0) {
            return None;
        }
        let expected = COMPX_CHECKSUM_MAGIC
            .wrapping_sub(COMPX_REPORT_ID)
            .wrapping_sub(data[..15].iter().fold(0u8, |acc, &b| acc.wrapping_add(b)));
        if data[15] != expected {
            return None;
        }
        (data[5], data[6], voltage_be(data, 7))
    } else {
        return None;
    };

    if raw_level > 100 || state_raw > 3 {
        return None;
    }

    if raw_level == 0 && state_raw == 0 && voltage_mv.is_none() {
        return Some((None, ChargeStatus::Sleeping));
    }

    // The firmware's own percentage (byte 6) is what the vendor tools show: upstream captures
    // agree with VGN HUB/ATK panel on the raw byte, while its voltage stays load-dependent
    // (myfinder capture: raw 50 at 3852 mV, charging steps 55/65/75/95 far from the curve).
    // Interpolating the Li-Po curve drifted several points on both sides (issue #16), so the
    // voltage model is only a fallback for receivers that stream 0 as the level.
    let mut pct = match raw_level {
        1..=100 => raw_level,
        _ => compx_voltage_to_percent(voltage_mv).unwrap_or(raw_level),
    };
    if state_raw == 1 && pct > 80 && raw_level >= 80 {
        pct = pct.min(raw_level);
    }
    if raw_level < 100 {
        pct = pct.min(99);
    } else if state_raw == 2 {
        pct = 100;
    }

    let status = match state_raw {
        1 => {
            if pct >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        2 => ChargeStatus::Full,
        _ => ChargeStatus::Discharging,
    };

    Some((Some(pct), status))
}

fn build_aurora_request(new_protocol: bool, len: usize) -> Vec<u8> {
    let mut req = vec![0u8; len.max(AURORA_REPORT_LEN)];
    req[0] = 0x00;
    if new_protocol {
        req[3] = 0x02; // mouse target
        req[4] = 0x02; // payload len
        req[6] = AURORA_BATTERY_CMD;
    } else {
        req[2] = 0x02; // mouse target
        req[3] = AURORA_LEGACY_CMD;
        req[4] = 0x01; // receiver target
    }
    req
}

/// Command, power state and percentage, with or without the Windows report ID.
fn aurora_battery_fields(data: &[u8]) -> Option<(u8, u8, u8)> {
    if data.len() >= 9
        && matches!(data[1], AURORA_REPLY_TAG | AURORA_REPLY_TAG_ALT)
        && data[4] == 0x02
        && data[6] == AURORA_BATTERY_CMD
    {
        Some((data[6], data[7], data[8]))
    } else if data.len() >= 8
        && matches!(data[0], AURORA_REPLY_TAG | AURORA_REPLY_TAG_ALT)
        && data[3] == 0x02
        && data[5] == AURORA_BATTERY_CMD
    {
        Some((data[5], data[6], data[7]))
    } else if data.len() >= 7
        && data[1] == AURORA_REPLY_TAG
        && data[2] == 0x02
        && data[3] == AURORA_LEGACY_CMD
    {
        Some((data[3], data[5], data[6]))
    } else if data.len() >= 6
        && data[0] == AURORA_REPLY_TAG
        && data[1] == 0x02
        && data[2] == AURORA_LEGACY_CMD
    {
        Some((data[2], data[4], data[5]))
    } else {
        None
    }
}

pub(crate) fn parse_aurora_packet(data: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    let (_, state, pct) = aurora_battery_fields(data)?;
    aurora_reading(state, pct)
}

fn aurora_reading(state_raw: u8, pct: u8) -> Option<(Option<u8>, ChargeStatus)> {
    if pct > 100 || state_raw > 3 {
        return None;
    }
    if pct == 0 && state_raw == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }

    let status = match state_raw {
        1 => {
            if pct >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        2 => ChargeStatus::Full,
        _ => ChargeStatus::Discharging,
    };

    Some((Some(pct), status))
}

fn is_non_mouse_product(prod_lower: &str) -> bool {
    prod_lower.contains("headset")
        || prod_lower.contains("audio")
        || prod_lower.contains("microphone")
        || prod_lower.contains("gamepad")
        || prod_lower.contains("controller")
}

fn classify_compx_kind(name: &str) -> DeviceKind {
    let l = name.to_ascii_lowercase();
    if l.contains("keyboard")
        || l.contains("ak820")
        || l.contains("f75")
        || l.contains("f87")
        || l.contains("f99")
        || l.contains("aula")
        || l.contains("ajazz ak")
        || l.contains("k8 ")
    {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Mouse
    }
}

fn is_generic_product_name(name: &str) -> bool {
    let t = name.trim().to_ascii_lowercase();
    t.is_empty()
        || matches!(
            t.as_str(),
            "receiver"
                | "dongle"
                | "usb receiver"
                | "wireless receiver"
                | "2.4g receiver"
                | "8k receiver"
        )
}

fn resolve_compx_product_name(dev: &HidDeviceEntry, all_devices: &[HidDeviceEntry]) -> String {
    let trimmed = dev.product.trim();
    if !is_generic_product_name(trimmed) {
        return trimmed.to_string();
    }
    let key = dev.physical_key();
    let best_sibling = all_devices
        .iter()
        .filter(|other| other.vid == dev.vid && other.pid == dev.pid)
        .filter(|other| !is_generic_product_name(&other.product))
        .max_by_key(|other| {
            let same_phys = usize::from(other.physical_key() == key);
            (same_phys, other.product.trim().len())
        })
        .map(|other| other.product.trim().to_string());
    best_sibling.unwrap_or_else(|| fallback_compx_name(dev.vid, dev.pid))
}

fn fallback_compx_name(vid: u16, pid: u16) -> String {
    match vid {
        0x36A7 => format!("WLMouse Wireless Mouse ({:04X}:{:04X})", vid, pid),
        0x352D => format!("MCHOSE Wireless Mouse ({:04X}:{:04X})", vid, pid),
        0x248A => format!("Wireless Gaming Device ({:04X}:{:04X})", vid, pid),
        _ => format!("Wireless Gaming Mouse ({:04X}:{:04X})", vid, pid),
    }
}

fn matches_brand_name(prod_lower: &str) -> bool {
    prod_lower.contains("lamzu")
        || prod_lower.contains("pulsar")
        || prod_lower.contains("mchose")
        || prod_lower.contains("wlmouse")
        || prod_lower.contains("ajazz")
        || prod_lower.contains("aula")
        || prod_lower.contains("rawm")
        || prod_lower.contains("attack shark")
        || prod_lower.contains("attackshark")
        || prod_lower.contains("vxe")
        || prod_lower.contains("vgn")
        || prod_lower.contains("atk ")
        || prod_lower.contains("darmoshark")
        || prod_lower.contains("zaopin")
        || prod_lower.contains("scyrox")
        || prod_lower.contains("ninjutso")
        || prod_lower.contains("incott")
        || prod_lower.contains("hitscan")
}

fn infer_connection(product: &str, status: ChargeStatus) -> ConnectionType {
    let lower = product.to_ascii_lowercase();
    if lower.contains("dongle")
        || lower.contains("receiver")
        || lower.contains("2.4g")
        || lower.contains("4k")
        || lower.contains("8k")
        || lower.contains("wireless")
    {
        return ConnectionType::Wireless24G;
    }
    if matches!(status, ChargeStatus::Charging | ChargeStatus::Full) || lower.contains("wired") {
        ConnectionType::Usb
    } else {
        ConnectionType::Wireless24G
    }
}

fn query_compx(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let mut sleeping = None;
    let handle = if usize::from(dev.output_len) >= COMPX_FRAME_LEN && dev.input_len >= 16 {
        HidHandle::open_rw_overlapped(&dev.path)
    } else {
        None
    };
    if let Some(handle) = handle.as_ref() {
        handle.flush_queue();
        let mut req = vec![0u8; usize::from(dev.output_len)];
        req[..COMPX_FRAME_LEN].copy_from_slice(&COMPX_REQUEST);
        if handle.write_overlapped(&req, 250) {
            let mut resp = vec![0u8; usize::from(dev.input_len)];
            for _ in 0..5 {
                let Some(n) = handle.read_overlapped(&mut resp, 120) else {
                    break;
                };
                if let Some(parsed) = parse_compx_packet(&resp[..n]) {
                    if parsed.0.is_some() {
                        return Some(parsed);
                    }
                    sleeping = Some(parsed);
                }
            }
        }
    }

    // Feature-only collections do not require GENERIC_READ/WRITE access.
    if usize::from(dev.feature_len) >= COMPX_FRAME_LEN
        && let Some(handle) = handle.or_else(|| HidHandle::open_feature(&dev.path))
    {
        let mut feat = vec![0u8; usize::from(dev.feature_len)];
        feat[0] = COMPX_REPORT_ID;
        if handle.get_feature(&mut feat)
            && let Some(parsed) = parse_compx_packet(&feat)
        {
            return Some(parsed);
        }
    }
    sleeping
}

/// Use the Maya X 8K monitor's 100 ms delay to reduce the risk of reading a
/// previous sample (#103). Other Aurora devices keep their existing timing.
fn is_maya_x_8k(dev: &HidDeviceEntry) -> bool {
    (dev.vid, dev.pid) == (0x373E, 0x001E)
        && (dev.usage_page, dev.usage) == (USAGE_PAGE_AURORA, 0)
        && (dev.input_len, dev.output_len, dev.feature_len) == (0, 0, 65)
        && crate::diagnostics::interface_name(&dev.path_str) == "mi_02"
}

fn read_aurora_feature(
    dev: &HidDeviceEntry,
    new_proto: bool,
    mut wait: impl FnMut(u64) -> bool,
    mut read: impl FnMut(&mut [u8]) -> bool,
) -> Option<(Option<u8>, ChargeStatus)> {
    let maya = is_maya_x_8k(dev);
    let command = if new_proto {
        AURORA_BATTERY_CMD
    } else {
        AURORA_LEGACY_CMD
    };
    let first = if maya && new_proto { 100 } else { 25 };
    let mut waited = 0;
    let mut feat = vec![0; usize::from(dev.feature_len)];
    for delay in [first, 35, 50, 60] {
        if !wait(delay) {
            return None;
        }
        waited += delay;
        feat.fill(0);
        if !read(&mut feat) {
            continue;
        }
        let Some((reply, state, pct)) = aurora_battery_fields(&feat) else {
            continue;
        };
        if maya {
            // A delayed reply to the other command can still be in the receiver.
            crate::diagnostics::protocol_result(&dev.path, || {
                format!(
                    "Aurora query=0x{command:02X} reply=0x{reply:02X} state=0x{state:02X} raw_pct={pct} wait_ms={waited}"
                )
            });
            if reply != command {
                continue;
            }
        }
        if let Some(result) = aurora_reading(state, pct) {
            return Some(result);
        }
    }
    None
}

fn query_aurora(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let feature_only =
        dev.input_len == 0 && dev.output_len == 0 && dev.feature_len >= AURORA_REPORT_LEN as u16;
    let handle = if feature_only {
        HidHandle::open_feature(&dev.path).or_else(|| HidHandle::open_rw_overlapped(&dev.path))?
    } else {
        HidHandle::open_rw_overlapped(&dev.path).or_else(|| HidHandle::open_feature(&dev.path))?
    };
    if dev.input_len > 0 {
        handle.flush_queue();
    }

    let feat_len = dev.feature_len as usize;
    let out_len = dev.output_len as usize;
    let in_len = (dev.input_len as usize).max(AURORA_REPORT_LEN);

    for new_proto in [true, false] {
        let mut sent = false;
        if feat_len >= AURORA_REPORT_LEN {
            let req = build_aurora_request(new_proto, feat_len);
            if handle.set_feature(&req) {
                sent = true;
            }
        }
        if !sent && out_len >= AURORA_REPORT_LEN {
            let req = build_aurora_request(new_proto, out_len);
            if handle.write_overlapped(&req, 250) {
                sent = true;
            }
        }
        if !sent {
            continue;
        }

        if feat_len >= AURORA_REPORT_LEN {
            if let Some(parsed) =
                read_aurora_feature(dev, new_proto, crate::hid_util::sleep_for_poll, |buf| {
                    handle.get_feature(buf)
                })
            {
                return Some(parsed);
            }
            if poll_stopped() {
                return None;
            }
        } else if !crate::hid_util::sleep_for_poll(20) {
            return None;
        }

        if dev.input_len >= 64 {
            let mut resp = vec![0u8; in_len];
            for _ in 0..4 {
                if poll_stopped() {
                    return None;
                }
                let Some(n) = handle.read_overlapped(&mut resp, 120) else {
                    break;
                };
                if let Some(parsed) = parse_aurora_packet(&resp[..n]) {
                    return Some(parsed);
                }
            }
        }
    }

    None
}

fn parse_glorious_feature_reply(buf: &[u8], is_wired: bool) -> Option<(Option<u8>, ChargeStatus)> {
    if buf.len() < 9 {
        return None;
    }
    if buf[1] == 0xA4 {
        return Some((None, ChargeStatus::Sleeping));
    }
    if buf[1] != 0xA1 || buf[6] != 0x83 || buf[8] > 100 {
        return None;
    }
    let pct = buf[8].max(1);
    let status = if is_wired {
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

fn query_glorious(dev: &HidDeviceEntry, is_wired: bool) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_feature(&dev.path)?;
    let feat_len = (dev.feature_len as usize).max(65);

    let mut req = vec![0u8; feat_len];
    req[3] = 0x02;
    req[4] = 0x02;
    req[6] = 0x83;
    if !handle.set_feature(&req) {
        return None;
    }

    if !crate::hid_util::sleep_for_poll(45) {
        return None;
    }

    let mut resp = vec![0u8; feat_len];
    if !handle.get_feature(&mut resp) {
        return None;
    }
    parse_glorious_feature_reply(&resp, is_wired)
}

const AULA_CDEV_VID: u16 = 0x3554;
const AULA_F75_24G_PID: u16 = 0xFA09;
const AULA_F75_BT_PID: u16 = 0xFA08;
const MCHOSE_G98_VID: u16 = 0x41E4;
const MCHOSE_G98_V2_PID: u16 = 0x2004;

fn build_cdev_request(cmd: u8, tag: u8) -> [u8; 20] {
    let mut req = [0u8; 20];
    req[0] = 0x13;
    req[1] = cmd;
    req[2] = tag;
    req[19] = req[..19].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    req
}

fn parse_aula_f75_packet(resp: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    if resp.len() < 20 || resp[0] != 0x13 || (resp[1] & 0x7F) != 0x4A {
        return None;
    }
    let expected_sum = resp[..19].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    if resp[19] != expected_sum {
        return None;
    }
    let pct = resp[5];
    if pct == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    if pct > 100 {
        return None;
    }
    let charging = (resp[6] & 0x10) != 0;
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

fn query_aula_f75_keyboard(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let req = build_cdev_request(0x4A, 0x00);

    if !handle.write_overlapped(&req, 250) {
        return None;
    }

    let mut resp = vec![0u8; (dev.input_len as usize).max(20)];
    for _ in 0..4 {
        let Some(n) = handle.read_overlapped(&mut resp, 200) else {
            break;
        };
        if let Some(parsed) = parse_aula_f75_packet(&resp[..n]) {
            return Some(parsed);
        }
    }
    None
}

fn query_mchose_g98_keyboard(dev: &HidDeviceEntry) -> Option<(Option<u8>, ChargeStatus)> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    handle.flush_queue();

    let in_len = (dev.input_len as usize).max(20);
    let mut resp = vec![0u8; in_len];

    // Wake / signature step before querying battery on MCHOSE G98 V2.
    let wake = build_cdev_request(0x05, 0x00);
    if handle.write_overlapped(&wake, 250) {
        let _ = handle.read_overlapped(&mut resp, 40);
    }

    for (idx, tag) in [0x00u8, 0x00, 0x01].into_iter().enumerate() {
        if poll_stopped() {
            return None;
        }
        if idx > 0 && !crate::hid_util::sleep_for_poll(25) {
            return None;
        }
        let req = build_cdev_request(0x4A, tag);
        if !handle.write_overlapped(&req, 250) {
            continue;
        }
        for _ in 0..4 {
            if poll_stopped() {
                return None;
            }
            let Some(n) = handle.read_overlapped(&mut resp, 200) else {
                break;
            };
            if let Some(parsed) = parse_aula_f75_packet(&resp[..n]) {
                return Some(parsed);
            }
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ReceiverProtocol {
    Aula,
    MchoseG98,
    Glorious(bool),
    CompX,
    Aurora,
}

fn is_aula_f75(dev: &HidDeviceEntry, product: &str) -> bool {
    dev.vid == AULA_CDEV_VID
        && dev.usage_page == USAGE_PAGE_COMPX
        && dev.output_len == 20
        && dev.input_len == 20
        && (dev.pid == AULA_F75_24G_PID
            || dev.pid == AULA_F75_BT_PID
            || product.contains("aula")
            || product.contains("f75"))
}

fn is_mchose_g98_v2(dev: &HidDeviceEntry) -> bool {
    dev.vid == MCHOSE_G98_VID
        && dev.pid == MCHOSE_G98_V2_PID
        && dev.usage_page == USAGE_PAGE_COMPX
        && dev.usage == 2
        && dev.output_len == 20
        && dev.input_len == 20
}

pub fn poll_compx(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    poll_compx_with(hid_devices, |dev, protocol| match protocol {
        ReceiverProtocol::Aula => query_aula_f75_keyboard(dev),
        ReceiverProtocol::MchoseG98 => query_mchose_g98_keyboard(dev),
        ReceiverProtocol::Glorious(is_wired) => query_glorious(dev, is_wired),
        ReceiverProtocol::CompX => query_compx(dev),
        ReceiverProtocol::Aurora => query_aurora(dev),
    })
}

fn poll_compx_with(
    hid_devices: &[HidDeviceEntry],
    mut query: impl FnMut(&HidDeviceEntry, ReceiverProtocol) -> Option<(Option<u8>, ChargeStatus)>,
) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut resolved = HashSet::new();
    let mut pending = HashMap::new();
    let keyboard_keys: HashSet<_> = hid_devices
        .iter()
        .filter(|dev| {
            !super::oem::claims_collection(dev)
                && !super::sonix::matches(dev)
                && (is_aula_f75(dev, &dev.product.to_ascii_lowercase()) || is_mchose_g98_v2(dev))
        })
        .map(HidDeviceEntry::physical_key)
        .collect();

    for dev in hid_devices {
        if super::oem::claims_collection(dev) || super::sonix::matches(dev) {
            continue;
        }
        let prod_lower = dev.product.to_ascii_lowercase();
        let key = dev.physical_key();
        if resolved.contains(&key) {
            continue;
        }

        // Aula F75 & CompX CDev3632 2.4 GHz keyboards (3554:FA09 / 3554:FA08, UsagePage 0xFF02, 20-byte report 0x13).
        // All outcomes route through this keyboard branch: on silence the card stays a Keyboard
        // and reports Sleeping, instead of falling through to the generic CompX mouse path and
        // flipping the card's kind and name between polls (issue #19).
        if is_aula_f75(dev, &prod_lower) {
            let (percent, status) =
                query(dev, ReceiverProtocol::Aula).unwrap_or((None, ChargeStatus::Sleeping));
            let name = if dev.pid == AULA_F75_24G_PID
                && (is_generic_product_name(&prod_lower)
                    || prod_lower.trim() == "2.4g wireless receiver")
            {
                "CompX Wireless Keyboard (FA09)".to_string()
            } else if dev.product.is_empty() {
                "AULA F75 Wireless".to_string()
            } else {
                dev.product.clone()
            };
            let connection = if dev.pid == AULA_F75_BT_PID {
                ConnectionType::Bluetooth
            } else if matches!(status, ChargeStatus::Charging | ChargeStatus::Full) {
                ConnectionType::Usb
            } else {
                ConnectionType::Wireless24G
            };
            let device = DeviceBattery {
                id: dev.stable_id(format!("aula:{:04x}:{:04x}", dev.vid, dev.pid)),
                name,
                kind: DeviceKind::Keyboard,
                connection,
                percent,
                status,
                container_id: dev.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            };
            store_reading(key, device, &mut resolved, &mut pending, &mut out);
            continue;
        }

        if is_mchose_g98_v2(dev) {
            let (percent, status) =
                query(dev, ReceiverProtocol::MchoseG98).unwrap_or((None, ChargeStatus::Sleeping));
            let device = DeviceBattery {
                id: dev.stable_id(format!("mchose:{:04x}:{:04x}", dev.vid, dev.pid)),
                name: "MCHOSE G98 V2".to_string(),
                kind: DeviceKind::Keyboard,
                connection: ConnectionType::Wireless24G,
                percent,
                status,
                container_id: dev.container_id.clone(),
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            };
            store_reading(key, device, &mut resolved, &mut pending, &mut out);
            continue;
        }

        if keyboard_keys.contains(key) || is_non_mouse_product(&prod_lower) {
            continue;
        }

        let path_lower = dev.path_str.to_ascii_lowercase();

        // Glorious Model O / O- / D / D- Wireless (VID 0x258A on mi_02)
        if let Some(gspec) = KNOWN_GLORIOUS_MICE.iter().find(|g| {
            dev.vid == GLORIOUS_VID && (g.pid_wireless == dev.pid || g.pid_wired == dev.pid)
        }) {
            if !path_lower.contains("mi_02") || dev.feature_len < 65 {
                continue;
            }
            let is_wired = dev.pid == gspec.pid_wired;
            if let Some((percent, status)) = query(dev, ReceiverProtocol::Glorious(is_wired)) {
                let name = if !dev.product.is_empty() {
                    dev.product.clone()
                } else {
                    gspec.name.to_string()
                };
                let device = DeviceBattery {
                    id: dev.stable_id(format!("glorious:{:04x}", dev.pid)),
                    name,
                    kind: DeviceKind::Mouse,
                    connection: if is_wired {
                        ConnectionType::Usb
                    } else {
                        ConnectionType::Wireless24G
                    },
                    percent,
                    status,
                    container_id: dev.container_id.clone(),
                    eta_minutes: None,
                    since_charge_mins: None,
                    battery_parts: None,
                    history_points: Vec::new(),
                    last_seen: Instant::now(),
                };
                store_reading(key, device, &mut resolved, &mut pending, &mut out);
            }
            continue;
        }

        let is_compx_vid = COMPX_VENDOR_IDS.contains(&dev.vid)
            || (dev.vid == GLORIOUS_VID && dev.usage_page == USAGE_PAGE_COMPX)
            || matches_brand_name(&prod_lower);
        let is_aurora_vid = AURORA_VENDOR_IDS.contains(&dev.vid)
            || prod_lower.contains("lamzu")
            || prod_lower.contains("wlmouse");

        // (AULA F75 devices already took the keyboard branch above with `continue`.)
        let reading = if is_compx_vid
            && dev.usage_page == USAGE_PAGE_COMPX
            && (dev.output_len >= COMPX_FRAME_LEN as u16
                || dev.feature_len >= COMPX_FRAME_LEN as u16)
        {
            query(dev, ReceiverProtocol::CompX)
        } else if is_aurora_vid
            && dev.usage_page == USAGE_PAGE_AURORA
            && path_lower.contains("mi_02")
            && (dev.feature_len >= AURORA_REPORT_LEN as u16
                || dev.output_len >= AURORA_REPORT_LEN as u16)
        {
            query(dev, ReceiverProtocol::Aurora)
        } else {
            continue;
        };
        // A sleeping mouse stops answering its receiver; emit an explicit Sleeping state
        // (percent=None) instead of dropping the card, so the poller's sleep cache can keep
        // the last known level visible (issue #16: "when the mouse goes to sleep, the
        // battery indicator disappears").
        let (percent, status) = reading.unwrap_or((None, ChargeStatus::Sleeping));

        let name = resolve_compx_product_name(dev, hid_devices);
        let kind = classify_compx_kind(&name);
        let connection = infer_connection(&name, status);

        let device = DeviceBattery {
            id: dev.stable_id(format!("compx:{:04x}:{:04x}", dev.vid, dev.pid)),
            name,
            kind,
            connection,
            percent,
            status,
            container_id: dev.container_id.clone(),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        store_reading(key, device, &mut resolved, &mut pending, &mut out);
    }

    out.extend(
        pending
            .into_iter()
            .filter_map(|(key, dev)| (!resolved.contains(key)).then_some(dev)),
    );
    out
}

fn store_reading<'a>(
    key: &'a str,
    device: DeviceBattery,
    resolved: &mut HashSet<&'a str>,
    pending: &mut HashMap<&'a str, DeviceBattery>,
    out: &mut Vec<DeviceBattery>,
) {
    if device.percent.is_some() {
        resolved.insert(key);
        pending.remove(key);
        out.push(device);
    } else {
        pending.entry(key).or_insert(device);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receiver(path: &str, pid: u16, len: u16) -> HidDeviceEntry {
        HidDeviceEntry {
            path: Vec::new(),
            path_str: path.into(),
            vid: AULA_CDEV_VID,
            pid,
            usage_page: USAGE_PAGE_COMPX,
            usage: 1,
            input_len: len,
            output_len: len,
            feature_len: 0,
            product: "NK mouse NANO dongle".into(),
            container_id: Some("same-receiver".into()),
        }
    }

    #[test]
    fn failed_collection_does_not_mask_a_live_comp_x_reading() {
        let entries = [
            receiver("first", 0xFB50, 17),
            receiver("second", 0xFB50, 17),
        ];
        for first in [None, Some((None, ChargeStatus::Sleeping))] {
            let mut calls = Vec::new();
            let devices = poll_compx_with(&entries, |entry, protocol| {
                assert_eq!(protocol, ReceiverProtocol::CompX);
                calls.push(entry.path_str.clone());
                if entry.path_str == "first" {
                    first
                } else {
                    Some((Some(76), ChargeStatus::Discharging))
                }
            });
            assert_eq!(calls, ["first", "second"]);
            assert_eq!(devices.len(), 1);
            assert_eq!(devices[0].percent, Some(76));
        }
        let devices = poll_compx_with(&entries, |_, _| None);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].status, ChargeStatus::Sleeping);
    }

    #[test]
    fn generic_fa09_receiver_keeps_its_keyboard_identity_on_timeout() {
        let mut entry = receiver("mi_01&col01", AULA_F75_24G_PID, 20);
        entry.usage = 2;
        entry.product = "2.4G Wireless Receiver".into();
        let asleep = poll_compx_with(std::slice::from_ref(&entry), |_, _| None);
        assert_eq!(asleep[0].name, "CompX Wireless Keyboard (FA09)");
        assert_eq!(asleep[0].status, ChargeStatus::Sleeping);
        entry.product = "AULA F75".into();
        let awake = poll_compx_with(&[entry], |_, _| Some((Some(72), ChargeStatus::Discharging)));
        assert_eq!(awake[0].name, "AULA F75");
        assert_eq!(awake[0].id, asleep[0].id);
    }

    #[test]
    fn aula_uses_keyboard_collections_even_after_a_timeout() {
        let entries = [
            receiver("generic", AULA_F75_24G_PID, 17),
            receiver("first", AULA_F75_24G_PID, 20),
            receiver("second", AULA_F75_24G_PID, 20),
        ];
        let mut calls = Vec::new();
        let devices = poll_compx_with(&entries, |entry, protocol| {
            assert_eq!(protocol, ReceiverProtocol::Aula);
            calls.push(entry.path_str.clone());
            (entry.path_str == "second").then_some((Some(63), ChargeStatus::Discharging))
        });
        assert_eq!(calls, ["first", "second"]);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].kind, DeviceKind::Keyboard);
        assert_eq!(devices[0].percent, Some(63));
    }

    fn make_compx_reply(raw_pct: u8, state: u8, voltage_mv: u16) -> [u8; COMPX_FRAME_LEN] {
        let mut pkt = [0u8; COMPX_FRAME_LEN];
        pkt[0] = COMPX_REPORT_ID;
        pkt[1] = COMPX_BATTERY_CMD;
        pkt[6] = raw_pct;
        pkt[7] = state;
        pkt[8] = (voltage_mv >> 8) as u8;
        pkt[9] = (voltage_mv & 0xFF) as u8;
        pkt[16] = compx_checksum(&pkt[..16]);
        pkt
    }

    #[test]
    fn compx_request_checksum_matches_0x49() {
        assert_eq!(compx_checksum(&COMPX_REQUEST[..16]), 0x49);
    }

    #[test]
    fn parse_comxp_prefers_firmware_percent_over_voltage() {
        // Captured VGN F1 SE on 3554:FB50: raw 50, 3852 mV. The old voltage interpolation
        // read 46; the firmware byte (and VGN HUB) say 50 (issue #16, 5%-drift report).
        let pkt = make_compx_reply(50, 0, 3852);
        assert_eq!(
            parse_compx_packet(&pkt),
            Some((Some(50), ChargeStatus::Discharging))
        );

        // A 0 level with a plausible voltage falls back to the voltage model.
        let zero = make_compx_reply(0, 0, 3852);
        assert_eq!(
            parse_compx_packet(&zero),
            Some((Some(46), ChargeStatus::Discharging))
        );
    }

    #[test]
    fn parse_compx_voltage_curve_and_charging_clamp() {
        // Charging clamps stay: elevated charge voltage above 80% is capped at the firmware byte.
        let chg = make_compx_reply(85, 1, 4120);
        assert_eq!(
            parse_compx_packet(&chg),
            Some((Some(85), ChargeStatus::Charging))
        );

        // Full charge at 100%
        let full = make_compx_reply(100, 2, 4150);
        assert_eq!(
            parse_compx_packet(&full),
            Some((Some(100), ChargeStatus::Full))
        );
    }

    #[test]
    fn parse_compx_rejects_bad_checksum() {
        let mut bad = make_compx_reply(70, 0, 3950);
        bad[16] ^= 0xFF;
        assert_eq!(parse_compx_packet(&bad), None);
    }

    #[test]
    fn maya_x_8k_reads_after_the_receiver_updates_its_previous_percentage() {
        use std::cell::Cell;
        let dev = maya_x_8k();
        let elapsed = Cell::new(0u64);
        let mut reads = 0;
        let result = read_aurora_feature(
            &dev,
            true,
            |ms| {
                elapsed.set(elapsed.get() + ms);
                true
            },
            |buf| {
                reads += 1;
                let level = if elapsed.get() < 100 { 100 } else { 74 };
                buf[..9].copy_from_slice(&[0, 0xA1, 0, 2, 2, 0, 0x83, 0, level]);
                true
            },
        );
        assert_eq!(result, Some((Some(74), ChargeStatus::Discharging)));
        assert_eq!(reads, 1);
        assert_eq!(elapsed.get(), 100);
    }

    fn maya_x_8k() -> HidDeviceEntry {
        let mut dev = receiver(r"\\?\hid#vid_373e&pid_001e&mi_02#private", 0x001E, 0);
        dev.vid = 0x373E;
        dev.product = "LAMZU Maya X 8K Dongle".into();
        dev.usage_page = USAGE_PAGE_AURORA;
        dev.usage = 0;
        dev.feature_len = 65;
        dev.path = dev.path_str.encode_utf16().chain([0]).collect();
        dev
    }

    #[test]
    fn maya_x_8k_skips_mismatched_replies_and_reports_the_receiver_value() {
        use crate::diagnostics;
        let dev = maya_x_8k();
        let entries = std::slice::from_ref(&dev);
        let (devices, trace) = diagnostics::capture(|| {
            diagnostics::inventory(entries);
            diagnostics::probe("CompX", || {
                poll_compx_with(entries, |entry, protocol| {
                    assert_eq!(protocol, ReceiverProtocol::Aurora);
                    let key = diagnostics::opened(&dev.path, true);
                    let mut replies = [
                        [0, 0xA1, 2, 0x8F, 0, 0, 100, 0, 0],
                        [0, 0xA1, 0, 2, 2, 0, 0x83, 0, 255],
                        [0, 0xA1, 0, 2, 2, 0, 0x83, 0, 77],
                    ]
                    .into_iter();
                    read_aurora_feature(
                        entry,
                        true,
                        |_| true,
                        |buf| {
                            assert!(buf.iter().all(|&b| b == 0));
                            let frame = replies.next().unwrap();
                            buf[..frame.len()].copy_from_slice(&frame);
                            diagnostics::io(key, diagnostics::IoOutcome::Read);
                            true
                        },
                    )
                })
            })
        });
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].percent, Some(77));
        assert_eq!(devices[0].connection, ConnectionType::Wireless24G);
        let summary = trace.summary();
        assert!(summary.contains("query=0x83 reply=0x8F"));
        assert!(summary.contains("state=0x00 raw_pct=77 wait_ms=185"));
        assert!(!summary.contains("private"));
    }

    #[test]
    fn maya_x_8k_keeps_live_high_levels_and_stops_on_cancellation() {
        let dev = maya_x_8k();
        for level in [100, 99, 100, 98, 64] {
            let value = read_aurora_feature(
                &dev,
                true,
                |_| true,
                |buf| {
                    buf[..8].copy_from_slice(&[0xA1, 0, 2, 2, 0, 0x83, 0, level]);
                    true
                },
            );
            assert_eq!(value, Some((Some(level), ChargeStatus::Discharging)));
        }
        assert_eq!(
            read_aurora_feature(&dev, true, |_| false, |_| panic!("cancelled")),
            None
        );
        let mut tries = 0;
        assert_eq!(
            read_aurora_feature(
                &dev,
                true,
                |_| true,
                |_| {
                    tries += 1;
                    false
                }
            ),
            None
        );
        assert_eq!(tries, 4);
    }

    #[test]
    fn maya_x_8k_sleep_and_invalid_replies_cannot_invent_a_full_charge() {
        let dev = maya_x_8k();
        for (state, pct, expected) in [
            (0, 0, Some((None, ChargeStatus::Sleeping))),
            (1, 99, Some((Some(99), ChargeStatus::Charging))),
            (1, 100, Some((Some(100), ChargeStatus::Full))),
            (4, 100, None),
            (0, 101, None),
        ] {
            let result = read_aurora_feature(
                &dev,
                true,
                |_| true,
                |buf| {
                    buf[..9].copy_from_slice(&[0, 0xA1, 0, 2, 2, 0, 0x83, state, pct]);
                    true
                },
            );
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn maya_x_8k_limits_timing_change_to_the_reported_dongle_and_command() {
        let dev = maya_x_8k();
        for other in [
            HidDeviceEntry {
                pid: 0x001C,
                ..dev.clone()
            },
            HidDeviceEntry {
                vid: 0x36A7,
                ..dev.clone()
            },
            HidDeviceEntry {
                usage: 1,
                ..dev.clone()
            },
            HidDeviceEntry {
                path_str: "mi_01&col05".into(),
                ..dev.clone()
            },
            HidDeviceEntry {
                feature_len: 64,
                ..dev.clone()
            },
        ] {
            assert!(!is_maya_x_8k(&other));
            let mut waits = Vec::new();
            let level = read_aurora_feature(
                &other,
                true,
                |ms| {
                    waits.push(ms);
                    true
                },
                |buf| {
                    buf[..7].copy_from_slice(&[0, 0xA1, 2, 0x8F, 0, 1, 99]);
                    true
                },
            );
            assert_eq!(waits, [25]);
            assert_eq!(level, Some((Some(99), ChargeStatus::Charging)));
        }
        let result = read_aurora_feature(
            &dev,
            false,
            |ms| {
                assert_eq!(ms, 25);
                true
            },
            |buf| {
                buf[..7].copy_from_slice(&[0, 0xA1, 2, 0x8F, 0, 1, 84]);
                true
            },
        );
        assert_eq!(result, Some((Some(84), ChargeStatus::Charging)));
    }

    #[test]
    fn parse_aurora_new_and_legacy_packets() {
        let mut new_pkt = [0u8; 65];
        new_pkt[1] = AURORA_REPLY_TAG;
        new_pkt[4] = 0x02;
        new_pkt[6] = AURORA_BATTERY_CMD;
        new_pkt[7] = 0; // discharging
        new_pkt[8] = 64;
        assert_eq!(
            parse_aurora_packet(&new_pkt),
            Some((Some(64), ChargeStatus::Discharging))
        );

        let mut legacy_pkt = [0u8; 65];
        legacy_pkt[1] = AURORA_REPLY_TAG;
        legacy_pkt[2] = 0x02;
        legacy_pkt[3] = AURORA_LEGACY_CMD;
        legacy_pkt[5] = 1; // charging
        legacy_pkt[6] = 82;
        assert_eq!(
            parse_aurora_packet(&legacy_pkt),
            Some((Some(82), ChargeStatus::Charging))
        );

        let mut alt_pkt = [0u8; 65];
        alt_pkt[1] = AURORA_REPLY_TAG_ALT;
        alt_pkt[4] = 0x02;
        alt_pkt[6] = AURORA_BATTERY_CMD;
        alt_pkt[7] = 0; // discharging
        alt_pkt[8] = 60;
        assert_eq!(
            parse_aurora_packet(&alt_pkt),
            Some((Some(60), ChargeStatus::Discharging))
        );
    }

    #[test]
    fn wlmouse_beast_max_8k_routes_through_aurora_and_resolves_sibling_name() {
        let entries = [
            HidDeviceEntry {
                path: Vec::new(),
                path_str: r"\\?\hid#vid_36a7&pid_a880&mi_00#test".into(),
                vid: 0x36A7,
                pid: 0xA880,
                usage_page: 0x0001,
                usage: 0x0002,
                input_len: 9,
                output_len: 0,
                feature_len: 0,
                product: "WLMOUSE BEAST MAX 8K RECEIVER".into(),
                container_id: Some("wlmouse-container".into()),
            },
            HidDeviceEntry {
                path: Vec::new(),
                path_str: r"\\?\hid#vid_36a7&pid_a880&mi_02#test".into(),
                vid: 0x36A7,
                pid: 0xA880,
                usage_page: 0xFFFF,
                usage: 0x0000,
                input_len: 0,
                output_len: 0,
                feature_len: 65,
                product: " RECEIVER".into(),
                container_id: Some("wlmouse-container".into()),
            },
        ];
        let mut called = Vec::new();
        let devices = poll_compx_with(&entries, |entry, protocol| {
            called.push((entry.path_str.clone(), protocol));
            Some((Some(60), ChargeStatus::Discharging))
        });
        assert_eq!(called.len(), 1);
        assert_eq!(called[0].1, ReceiverProtocol::Aurora);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "WLMOUSE BEAST MAX 8K RECEIVER");
        assert_eq!(devices[0].kind, DeviceKind::Mouse);
        assert_eq!(devices[0].connection, ConnectionType::Wireless24G);
        assert_eq!(devices[0].percent, Some(60));
    }

    #[test]
    fn parse_glorious_feature_reply_states() {
        let mut pkt = [0u8; 65];
        pkt[1] = 0xA1;
        pkt[6] = 0x83;
        pkt[8] = 63;
        assert_eq!(
            parse_glorious_feature_reply(&pkt, false),
            Some((Some(63), ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_glorious_feature_reply(&pkt, true),
            Some((Some(63), ChargeStatus::Charging))
        );

        pkt[1] = 0xA4;
        assert_eq!(
            parse_glorious_feature_reply(&pkt, false),
            Some((None, ChargeStatus::Sleeping))
        );

        pkt[1] = 0xA1;
        pkt[8] = 0xFF;
        assert_eq!(parse_glorious_feature_reply(&pkt, false), None);
    }

    #[test]
    fn parse_aula_f75_24g_keyboard_reply() {
        let mut pkt = [0u8; 20];
        pkt[0] = 0x13;
        pkt[1] = 0xCA; // 0x4A | 0x80 response bit
        pkt[5] = 77;
        pkt[6] = 0x01; // discharging
        pkt[19] = pkt[..19].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        assert_eq!(
            parse_aula_f75_packet(&pkt),
            Some((Some(77), ChargeStatus::Discharging))
        );

        pkt[6] = 0x10; // charging
        pkt[19] = pkt[..19].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        assert_eq!(
            parse_aula_f75_packet(&pkt),
            Some((Some(77), ChargeStatus::Charging))
        );

        pkt[5] = 101; // out of range
        pkt[19] = pkt[..19].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        assert_eq!(parse_aula_f75_packet(&pkt), None);
    }

    #[test]
    fn mchose_g98_v2_routes_as_keyboard_and_decodes_issue_71_capture() {
        assert_eq!(build_cdev_request(0x05, 0x00)[19], 0x18);
        assert_eq!(build_cdev_request(0x4A, 0x00)[19], 0x5D);
        assert_eq!(build_cdev_request(0x4A, 0x01)[19], 0x5E);

        // Exact reply captured from issue #71 (100%, Discharging).
        let capture = [
            0x13, 0x4A, 0x01, 0x00, 0x02, 0x64, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0xC5,
        ];
        assert_eq!(
            parse_aula_f75_packet(&capture),
            Some((Some(100), ChargeStatus::Discharging))
        );

        let entry = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_41e4&pid_2004&mi_01&col01#test".into(),
            vid: MCHOSE_G98_VID,
            pid: MCHOSE_G98_V2_PID,
            usage_page: USAGE_PAGE_COMPX,
            usage: 2,
            input_len: 20,
            output_len: 20,
            feature_len: 0,
            product: "MCHOSE G98 V2".into(),
            container_id: Some("mchose-g98".into()),
        };
        let mut protocols = Vec::new();
        let devices = poll_compx_with(std::slice::from_ref(&entry), |_, protocol| {
            protocols.push(protocol);
            Some((Some(100), ChargeStatus::Discharging))
        });
        assert_eq!(protocols, [ReceiverProtocol::MchoseG98]);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "MCHOSE G98 V2");
        assert_eq!(devices[0].kind, DeviceKind::Keyboard);
        assert_eq!(devices[0].connection, ConnectionType::Wireless24G);
        assert_eq!(devices[0].percent, Some(100));
    }

    #[test]
    fn classifies_compx_keyboards_and_new_vendor_ids() {
        assert!(COMPX_VENDOR_IDS.contains(&0x36A7));
        assert!(COMPX_VENDOR_IDS.contains(&0x248A));
        assert!(COMPX_VENDOR_IDS.contains(&0x352D));
        assert_eq!(classify_compx_kind("Ajazz AK820 Max"), DeviceKind::Keyboard);
        assert_eq!(classify_compx_kind("AULA F75 2.4G"), DeviceKind::Keyboard);
        assert_eq!(classify_compx_kind("MCHOSE A7 Ultra"), DeviceKind::Mouse);
        assert_eq!(classify_compx_kind("WLMouse Beast X"), DeviceKind::Mouse);
    }
}
