use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use crate::config::config_path;
use crate::hid_util::{HidDeviceEntry, HidHandle, physical_id_hash, poll_stopped};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomQueryMode {
    Feature,
    OutputInput,
    InputReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomDeviceProfile {
    pub name: String,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: Option<u16>,
    pub usage: Option<u16>,
    pub kind: DeviceKind,
    pub connection: ConnectionType,
    pub mode: CustomQueryMode,
    pub request: Vec<u8>,
    pub report_len: Option<usize>,
    pub reply_report_id: Option<u8>,
    pub match_offset: Option<usize>,
    pub match_mask: u8,
    pub match_value: Option<u8>,
    pub battery_offset: usize,
    pub battery_mask: u8,
    pub battery_max: u8,
    pub charging_offset: Option<usize>,
    pub charging_mask: u8,
}

pub fn custom_profiles_path() -> Option<PathBuf> {
    config_path().and_then(|p| p.parent().map(|d| d.join("custom-devices.ini")))
}

pub fn load_custom_profiles() -> Vec<CustomDeviceProfile> {
    let Some(path) = custom_profiles_path() else {
        return Vec::new();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_custom_profiles(&text)
}

fn parse_u16_hex_or_dec(raw: &str) -> Option<u16> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).ok()
    } else if s.chars().all(|c| c.is_ascii_hexdigit())
        && (s.len() == 4 || s.chars().any(|c| c.is_ascii_alphabetic()))
    {
        u16::from_str_radix(s, 16).ok()
    } else {
        s.parse::<u16>().ok()
    }
}

fn parse_u8_hex_or_dec(raw: &str) -> Option<u8> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16).ok()
    } else if s.chars().any(|c| c.is_ascii_alphabetic()) {
        u8::from_str_radix(s, 16).ok()
    } else {
        s.parse::<u8>().ok()
    }
}

fn parse_hex_bytes(raw: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for tok in raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',' || c == ':')
        .filter(|tok| !tok.is_empty())
    {
        let hex = tok
            .strip_prefix("0x")
            .or_else(|| tok.strip_prefix("0X"))
            .unwrap_or(tok);
        out.push(u8::from_str_radix(hex, 16).ok()?);
    }
    Some(out)
}

fn parse_kind(raw: &str) -> DeviceKind {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mouse" => DeviceKind::Mouse,
        "keyboard" | "kb" => DeviceKind::Keyboard,
        "headset" | "headphones" | "earbuds" | "buds" => DeviceKind::Headset,
        "gamepad" | "controller" => DeviceKind::Gamepad,
        "speaker" => DeviceKind::Speaker,
        "phone" => DeviceKind::Phone,
        "laptop" => DeviceKind::Laptop,
        "ups" => DeviceKind::Ups,
        _ => DeviceKind::Bluetooth,
    }
}

fn parse_connection(raw: &str) -> ConnectionType {
    match raw.trim().to_ascii_lowercase().as_str() {
        "usb" | "wired" => ConnectionType::Usb,
        "ble" | "bluetooth_le" | "bt" | "bluetooth" => ConnectionType::Bluetooth,
        _ => ConnectionType::Wireless24G,
    }
}

fn parse_mode(raw: &str) -> CustomQueryMode {
    match raw.trim().to_ascii_lowercase().as_str() {
        "feature" => CustomQueryMode::Feature,
        "input" | "input_report" => CustomQueryMode::InputReport,
        _ => CustomQueryMode::OutputInput,
    }
}

#[derive(Default)]
struct ProfileBuilder {
    name: String,
    vid: Option<u16>,
    pid: Option<u16>,
    usage_page: Option<u16>,
    usage: Option<u16>,
    kind: Option<DeviceKind>,
    connection: Option<ConnectionType>,
    mode: Option<CustomQueryMode>,
    request: Vec<u8>,
    request_invalid: bool,
    report_len: Option<usize>,
    reply_report_id: Option<u8>,
    match_offset: Option<usize>,
    match_mask: Option<u8>,
    match_value: Option<u8>,
    battery_offset: Option<usize>,
    battery_mask: Option<u8>,
    battery_max: Option<u8>,
    charging_offset: Option<usize>,
    charging_mask: Option<u8>,
}

impl ProfileBuilder {
    fn build(self) -> Option<CustomDeviceProfile> {
        let vid = self.vid?;
        let pid = self.pid?;
        let battery_offset = self.battery_offset?;
        let battery_max = self.battery_max.unwrap_or(100);
        if self.name.trim().is_empty() || battery_max == 0 || self.request_invalid {
            return None;
        }
        Some(CustomDeviceProfile {
            name: self.name.trim().to_string(),
            vid,
            pid,
            usage_page: self.usage_page,
            usage: self.usage,
            kind: self.kind.unwrap_or(DeviceKind::Bluetooth),
            connection: self.connection.unwrap_or(ConnectionType::Wireless24G),
            mode: self.mode.unwrap_or(CustomQueryMode::OutputInput),
            request: self.request,
            report_len: self.report_len.filter(|&n| (2..=1024).contains(&n)),
            reply_report_id: self.reply_report_id,
            match_offset: self.match_offset,
            match_mask: self.match_mask.unwrap_or(0xFF),
            match_value: self.match_value,
            battery_offset,
            battery_mask: self.battery_mask.unwrap_or(0xFF),
            battery_max,
            charging_offset: self.charging_offset,
            charging_mask: self.charging_mask.unwrap_or(0x01),
        })
    }
}

pub fn parse_custom_profiles(text: &str) -> Vec<CustomDeviceProfile> {
    let mut profiles = Vec::new();
    let mut current: Option<ProfileBuilder> = None;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(section) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if let Some(prev) = current.take().and_then(ProfileBuilder::build) {
                profiles.push(prev);
            }
            current = Some(ProfileBuilder {
                name: section.trim().to_string(),
                ..Default::default()
            });
            continue;
        }
        let line = trimmed.split([';', '#']).next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some(builder) = current.as_mut() else {
            continue;
        };
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "vid" => builder.vid = parse_u16_hex_or_dec(val),
            "pid" => builder.pid = parse_u16_hex_or_dec(val),
            "usage_page" => builder.usage_page = parse_u16_hex_or_dec(val),
            "usage" => builder.usage = parse_u16_hex_or_dec(val),
            "kind" => builder.kind = Some(parse_kind(val)),
            "connection" => builder.connection = Some(parse_connection(val)),
            "mode" => builder.mode = Some(parse_mode(val)),
            "request" => match parse_hex_bytes(val) {
                Some(bytes) => {
                    builder.request = bytes;
                    builder.request_invalid = false;
                }
                None => builder.request_invalid = true,
            },
            "report_len" => builder.report_len = val.parse::<usize>().ok(),
            "reply_report_id" => builder.reply_report_id = parse_u8_hex_or_dec(val),
            "match_offset" => builder.match_offset = val.parse::<usize>().ok(),
            "match_mask" => builder.match_mask = parse_u8_hex_or_dec(val),
            "match_value" => builder.match_value = parse_u8_hex_or_dec(val),
            "battery_offset" => builder.battery_offset = val.parse::<usize>().ok(),
            "battery_mask" => builder.battery_mask = parse_u8_hex_or_dec(val),
            "battery_max" => builder.battery_max = val.parse::<u8>().ok(),
            "charging_offset" => builder.charging_offset = val.parse::<usize>().ok(),
            "charging_mask" => builder.charging_mask = parse_u8_hex_or_dec(val),
            _ => {}
        }
    }
    if let Some(last) = current.and_then(ProfileBuilder::build) {
        profiles.push(last);
    }
    profiles
}

pub fn decode_custom_reply(
    profile: &CustomDeviceProfile,
    reply: &[u8],
) -> Option<(u8, ChargeStatus)> {
    if reply.len() <= profile.battery_offset {
        return None;
    }
    if let Some(expected_id) = profile.reply_report_id
        && reply[0] != expected_id
    {
        return None;
    }
    if let (Some(off), Some(value)) = (profile.match_offset, profile.match_value)
        && (off >= reply.len() || (reply[off] & profile.match_mask) != (value & profile.match_mask))
    {
        return None;
    }
    let raw = reply[profile.battery_offset] & profile.battery_mask;
    if raw > profile.battery_max {
        return None;
    }
    let pct = if profile.battery_max == 100 {
        raw
    } else {
        ((u16::from(raw) * 100 + u16::from(profile.battery_max) / 2)
            / u16::from(profile.battery_max))
        .min(100) as u8
    };
    let status = match profile.charging_offset {
        Some(off) if off < reply.len() => {
            if reply[off] & profile.charging_mask != 0 {
                if pct >= 100 {
                    ChargeStatus::Full
                } else {
                    ChargeStatus::Charging
                }
            } else {
                ChargeStatus::Discharging
            }
        }
        _ => ChargeStatus::Discharging,
    };
    Some((pct, status))
}

fn query_entry(
    profile: &CustomDeviceProfile,
    entry: &HidDeviceEntry,
) -> Option<(u8, ChargeStatus)> {
    match profile.mode {
        CustomQueryMode::Feature => {
            let len = profile
                .report_len
                .unwrap_or_else(|| (entry.feature_len as usize).max(profile.battery_offset + 1))
                .clamp(2, 1024);
            let handle = HidHandle::open_feature(&entry.path)?;
            if !profile.request.is_empty() {
                let mut req = vec![0u8; len];
                let n = profile.request.len().min(len);
                req[..n].copy_from_slice(&profile.request[..n]);
                if !handle.set_feature(&req) {
                    return None;
                }
                if !crate::hid_util::sleep_for_poll(20) {
                    return None;
                }
            }
            let mut reply = vec![0u8; len];
            reply[0] = profile
                .reply_report_id
                .or_else(|| profile.request.first().copied())
                .unwrap_or(0);
            if !handle.get_feature(&mut reply) {
                return None;
            }
            decode_custom_reply(profile, &reply)
        }
        CustomQueryMode::InputReport => {
            let len = profile
                .report_len
                .unwrap_or_else(|| (entry.input_len as usize).max(profile.battery_offset + 1))
                .clamp(2, 1024);
            let handle = HidHandle::open_feature(&entry.path)?;
            let mut reply = vec![0u8; len];
            reply[0] = profile.reply_report_id.unwrap_or(0);
            if !handle.get_input_report(&mut reply) {
                return None;
            }
            decode_custom_reply(profile, &reply)
        }
        CustomQueryMode::OutputInput => {
            let out_len = profile
                .report_len
                .unwrap_or_else(|| (entry.output_len as usize).max(profile.request.len()))
                .clamp(2, 1024);
            let in_len = profile
                .report_len
                .unwrap_or_else(|| (entry.input_len as usize).max(profile.battery_offset + 1))
                .clamp(2, 1024);
            let handle = HidHandle::open_rw_overlapped(&entry.path)?;
            handle.flush_queue();
            if !profile.request.is_empty() {
                let mut req = vec![0u8; out_len];
                let n = profile.request.len().min(out_len);
                req[..n].copy_from_slice(&profile.request[..n]);
                if !handle.write_overlapped(&req, 300) {
                    return None;
                }
            }
            let mut reply = vec![0u8; in_len];
            for _ in 0..4 {
                if poll_stopped() {
                    return None;
                }
                let n = handle.read_overlapped(&mut reply, 250)?;
                if let Some(reading) = decode_custom_reply(profile, &reply[..n]) {
                    return Some(reading);
                }
            }
            None
        }
    }
}

fn claimed_physical_instances(existing: &[DeviceBattery]) -> HashSet<String> {
    existing
        .iter()
        .filter(|dev| !dev.is_inactive() && dev.percent.is_some())
        .filter_map(|dev| {
            dev.id
                .rsplit_once('@')
                .map(|(_, id)| id.to_string())
                .or_else(|| {
                    dev.container_id
                        .as_deref()
                        .map(|container| format!("{:016x}", physical_id_hash(container)))
                })
        })
        .collect()
}

pub fn poll_custom_profiles(
    hid_devices: &[HidDeviceEntry],
    existing: &[DeviceBattery],
) -> Vec<DeviceBattery> {
    let profiles = load_custom_profiles();
    poll_custom_profiles_with(&profiles, hid_devices, existing, query_entry)
}

fn poll_custom_profiles_with(
    profiles: &[CustomDeviceProfile],
    hid_devices: &[HidDeviceEntry],
    existing: &[DeviceBattery],
    mut query: impl FnMut(&CustomDeviceProfile, &HidDeviceEntry) -> Option<(u8, ChargeStatus)>,
) -> Vec<DeviceBattery> {
    if profiles.is_empty() {
        return Vec::new();
    }
    let claimed = claimed_physical_instances(existing);
    let mut results = Vec::new();
    let mut seen_keys = HashSet::new();

    for profile in profiles {
        for entry in hid_devices {
            if entry.vid != profile.vid || entry.pid != profile.pid {
                continue;
            }
            if let Some(up) = profile.usage_page
                && entry.usage_page != up
            {
                continue;
            }
            if let Some(u) = profile.usage
                && entry.usage != u
            {
                continue;
            }
            let instance = format!("{:016x}", physical_id_hash(entry.physical_key()));
            if claimed.contains(&instance) {
                continue;
            }
            let dedup_key = format!(
                "{:04x}:{:04x}:{}",
                entry.vid,
                entry.pid,
                entry.physical_key()
            );
            if seen_keys.contains(&dedup_key) {
                continue;
            }
            if let Some((pct, status)) = query(profile, entry) {
                seen_keys.insert(dedup_key);
                let id = entry.stable_id(format!("custom:{:04x}:{:04x}", entry.vid, entry.pid));
                results.push(DeviceBattery {
                    id,
                    name: profile.name.clone(),
                    kind: profile.kind,
                    connection: profile.connection,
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
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_custom_profiles_ini_and_decodes_replies() {
        let ini = r#"
; User-defined HID device profile
[My Custom Mouse]
vid=0x1234
pid=0x5678
usage_page=0xFF02
usage=0x0002
kind=mouse
connection=2.4g
mode=feature
request=00 07 00 00
report_len=64
reply_report_id=0x00
battery_offset=5
battery_mask=0x7F
battery_max=100
charging_offset=4
charging_mask=0x01

[Scale10 Keyboard]
vid=3151
pid=5007
kind=keyboard
mode=output_input
request=06 04
battery_offset=3
battery_max=10
"#;
        let profiles = parse_custom_profiles(ini);
        assert_eq!(profiles.len(), 2);

        let mouse = &profiles[0];
        assert_eq!(mouse.name, "My Custom Mouse");
        assert_eq!(mouse.vid, 0x1234);
        assert_eq!(mouse.pid, 0x5678);
        assert_eq!(mouse.usage_page, Some(0xFF02));
        assert_eq!(mouse.kind, DeviceKind::Mouse);
        assert_eq!(mouse.mode, CustomQueryMode::Feature);
        assert_eq!(mouse.request, vec![0x00, 0x07, 0x00, 0x00]);

        let mut reply = [0u8; 64];
        reply[4] = 0x01;
        reply[5] = 0x80 | 74;
        assert_eq!(
            decode_custom_reply(mouse, &reply),
            Some((74, ChargeStatus::Charging))
        );

        let kb = &profiles[1];
        assert_eq!(kb.vid, 0x3151);
        assert_eq!(kb.pid, 0x5007);
        assert_eq!(kb.kind, DeviceKind::Keyboard);
        let kb_reply = [0x06, 0x04, 0x00, 8];
        assert_eq!(
            decode_custom_reply(kb, &kb_reply),
            Some((80, ChargeStatus::Discharging))
        );
    }

    #[test]
    fn rejects_invalid_or_out_of_range_custom_reply() {
        let profiles = parse_custom_profiles(
            "[Test]\nvid=0x1111\npid=0x2222\nreply_report_id=0x05\nbattery_offset=2\n",
        );
        assert_eq!(profiles.len(), 1);
        // Wrong report ID
        assert_eq!(decode_custom_reply(&profiles[0], &[0x04, 0x00, 50]), None);
        // Out of range battery (> 100)
        assert_eq!(decode_custom_reply(&profiles[0], &[0x05, 0x00, 120]), None);
        // Valid
        assert_eq!(
            decode_custom_reply(&profiles[0], &[0x05, 0x00, 50]),
            Some((50, ChargeStatus::Discharging))
        );
    }

    #[test]
    fn skips_entries_already_claimed_by_builtin_providers() {
        let profiles =
            parse_custom_profiles("[Custom]\nvid=0x36A7\npid=0xA880\nbattery_offset=2\n");
        let entry = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_36a7&pid_a880&mi_02#test".into(),
            vid: 0x36A7,
            pid: 0xA880,
            usage_page: 0xFFFF,
            usage: 0x0000,
            input_len: 0,
            output_len: 0,
            feature_len: 65,
            product: "WLMOUSE".into(),
            container_id: Some("wlmouse-cid".into()),
        };
        let existing = [DeviceBattery {
            id: entry.stable_id("compx:36a7:a880".into()),
            name: "WLMOUSE BEAST MAX 8K RECEIVER".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: Some(80),
            status: ChargeStatus::Discharging,
            container_id: Some("wlmouse-cid".into()),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        }];

        let mut queries = 0usize;
        let skipped = poll_custom_profiles_with(
            &profiles,
            std::slice::from_ref(&entry),
            &existing,
            |_, _| {
                queries += 1;
                Some((75, ChargeStatus::Discharging))
            },
        );
        assert_eq!(queries, 0);
        assert!(skipped.is_empty());

        let found = poll_custom_profiles_with(&profiles, &[entry], &[], |_, _| {
            queries += 1;
            Some((75, ChargeStatus::Discharging))
        });
        assert_eq!(queries, 1);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].percent, Some(75));
    }

    #[test]
    fn rejects_invalid_hex_and_preserves_hash_in_section_header() {
        let text = "\
[Device #1]
vid=0x1234
pid=0x5678
request=0x00 0x04 # inline comment
battery_offset=2

[Broken Request]
vid=0x1234
pid=0x9999
request=0x00 GG 0x04
battery_offset=2
";
        let profiles = parse_custom_profiles(text);
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Device #1");
        assert_eq!(profiles[0].request, vec![0x00, 0x04]);
    }

    #[test]
    fn custom_profile_frame_match_skips_ack_and_filters_by_mask() {
        let ini = r#"
[ZhuAudio ZG4]
vid=0x3654
pid=0x5055
usage_page=0xFF05
usage=0x0001
kind=headset
connection=2.4g
mode=output_input
report_len=64
request=cd ee 80 00 06 00 ff 08 02 fe 07 aa
match_offset=9
match_mask=0xFF
match_value=0x07
battery_offset=10
battery_mask=0x7F
battery_max=100
charging_offset=10
charging_mask=0x80

[Masked Match]
vid=0x1111
pid=0x2222
match_offset=2
match_mask=0x0F
match_value=0x05
battery_offset=3
"#;
        let profiles = parse_custom_profiles(ini);
        assert_eq!(profiles.len(), 2);

        let zhuaudio = &profiles[0];
        let mut ack = [0u8; 64];
        ack[..11].copy_from_slice(&[
            0xCE, 0xEA, 0x80, 0x00, 0x05, 0x00, 0xFF, 0x08, 0x01, 0xFC, 0xAA,
        ]);
        assert_eq!(decode_custom_reply(zhuaudio, &ack), None);

        let mut batt = [0u8; 64];
        batt[..14].copy_from_slice(&[
            0xCE, 0xEA, 0x80, 0x00, 0x08, 0x00, 0xFF, 0x08, 0x04, 0x07, 0x46, 0x00, 0x00, 0xAA,
        ]);
        assert_eq!(
            decode_custom_reply(zhuaudio, &batt),
            Some((70, ChargeStatus::Discharging))
        );
        batt[10] = 0xC6;
        assert_eq!(
            decode_custom_reply(zhuaudio, &batt),
            Some((70, ChargeStatus::Charging))
        );

        let masked = &profiles[1];
        assert_eq!(
            decode_custom_reply(masked, &[0, 0, 0xA5, 88]),
            Some((88, ChargeStatus::Discharging))
        );
        assert_eq!(decode_custom_reply(masked, &[0, 0, 0xA4, 88]), None);
    }
}
