use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows_sys::Win32::Foundation::GENERIC_READ;
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    FileDispositionInfo, SetFileInformationByHandle,
};

use crate::model::{BatteryEta, DeviceBattery};
use crate::{config, updater};

const MAX_STATUS_JSON_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StatusSnapshotDevice {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub connection: String,
    pub percent: Option<u8>,
    pub status: String,
    pub eta_minutes: Option<u32>,
    pub eta_type: Option<String>,
    pub since_charge_minutes: Option<u32>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct StatusCliArgs {
    pub json: bool,
    pub percent: bool,
    pub fresh: bool,
    pub device: Option<String>,
}

#[derive(Default)]
pub(crate) struct StatusExport {
    published: Option<(PathBuf, String)>,
}

impl StatusExport {
    pub fn publish(&mut self, path: PathBuf, devices: &[DeviceBattery], updated: &str) {
        let json = devices_to_json(devices, updated);
        if self
            .published
            .as_ref()
            .is_some_and(|(prev_path, prev)| prev_path == &path && prev == &json)
        {
            return;
        }
        if config::write_atomic(&path, json.as_bytes()).is_ok() {
            self.published = Some((path, json));
        }
    }

    pub fn clear(&mut self) {
        let Some((path, json)) = &self.published else {
            return;
        };
        match remove_if_unchanged(path, json.as_bytes()) {
            Ok(()) => self.published = None,
            Err(err) if err.kind() == io::ErrorKind::NotFound => self.published = None,
            // A reader can temporarily deny delete access. Retry on the next refresh.
            Err(_) => {}
        }
    }
}

fn remove_if_unchanged(path: &Path, expected: &[u8]) -> io::Result<()> {
    // Check and delete through the same handle so another writer cannot swap the file.
    let file = OpenOptions::new()
        .access_mode(GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut actual = Vec::new();
    (&file)
        .take(expected.len() as u64 + 1)
        .read_to_end(&mut actual)?;
    if actual != expected {
        return Ok(());
    }
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn snapshots_from_devices(devices: &[DeviceBattery]) -> Vec<StatusSnapshotDevice> {
    devices
        .iter()
        .map(|d| {
            let (eta_minutes, eta_type) = match d.eta_minutes {
                Some(BatteryEta::Measured(m)) => (Some(m), Some("measured".to_owned())),
                Some(BatteryEta::Estimated(m)) => (Some(m), Some("estimated".to_owned())),
                None => (None, None),
            };
            StatusSnapshotDevice {
                id: d.id.clone(),
                name: d.name.clone(),
                kind: format!("{:?}", d.kind),
                connection: d.connection.label().to_owned(),
                percent: d.percent,
                status: format!("{:?}", d.status),
                eta_minutes,
                eta_type,
                since_charge_minutes: d.since_charge_mins,
            }
        })
        .collect()
}

pub(crate) fn snapshots_to_json(devices: &[StatusSnapshotDevice], updated: &str) -> String {
    let mut out = String::from("{\n");
    out.push_str(&format!(
        "  \"version\": \"{}\",\n",
        json_escape(updater::current_version())
    ));
    out.push_str(&format!("  \"updated\": \"{}\",\n", json_escape(updated)));
    out.push_str("  \"devices\": [");
    for (i, d) in devices.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('\n');
        let pct_str = d
            .percent
            .map(|p| p.to_string())
            .unwrap_or_else(|| "null".to_string());
        let eta_str = d
            .eta_minutes
            .map(|m| m.to_string())
            .unwrap_or_else(|| "null".to_string());
        let eta_kind_str = d
            .eta_type
            .as_deref()
            .map(|k| format!("\"{}\"", json_escape(k)))
            .unwrap_or_else(|| "null".to_string());
        let since_str = d
            .since_charge_minutes
            .map(|m| m.to_string())
            .unwrap_or_else(|| "null".to_string());
        out.push_str(&format!(
            "    {{\"id\": \"{}\", \"name\": \"{}\", \"kind\": \"{}\", \"connection\": \"{}\", \"percent\": {}, \"status\": \"{}\", \"eta_minutes\": {}, \"eta_type\": {}, \"since_charge_minutes\": {}}}",
            json_escape(&d.id),
            json_escape(&d.name),
            json_escape(&d.kind),
            json_escape(&d.connection),
            pct_str,
            json_escape(&d.status),
            eta_str,
            eta_kind_str,
            since_str
        ));
    }
    if !devices.is_empty() {
        out.push('\n');
    }
    out.push_str("  ]\n}\n");
    out
}

pub(crate) fn devices_to_json(devices: &[DeviceBattery], updated: &str) -> String {
    snapshots_to_json(&snapshots_from_devices(devices), updated)
}

pub(crate) fn parse_status_args(args: &[String]) -> StatusCliArgs {
    let mut parsed = StatusCliArgs::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--json" {
            parsed.json = true;
        } else if arg == "--percent" {
            parsed.percent = true;
        } else if arg == "--fresh" {
            parsed.fresh = true;
        } else if let Some(val) = arg.strip_prefix("--device=") {
            parsed.device = Some(val.trim().to_owned());
        } else if arg == "--device" {
            if let Some(val) = args.get(i + 1) {
                parsed.device = Some(val.trim().to_owned());
                i += 1;
            } else {
                parsed.device = Some(String::new());
            }
        }
        i += 1;
    }
    parsed
}

pub(crate) fn filter_status_devices(
    devices: &[StatusSnapshotDevice],
    query: Option<&str>,
) -> Vec<StatusSnapshotDevice> {
    let Some(raw_q) = query.map(str::trim).filter(|s| !s.is_empty()) else {
        return devices.to_vec();
    };
    let exact: Vec<_> = devices
        .iter()
        .filter(|d| d.id.eq_ignore_ascii_case(raw_q) || d.name.eq_ignore_ascii_case(raw_q))
        .cloned()
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let q_lower = raw_q.to_ascii_lowercase();
    devices
        .iter()
        .filter(|d| {
            d.name.to_ascii_lowercase().contains(&q_lower)
                || d.id.to_ascii_lowercase().contains(&q_lower)
        })
        .cloned()
        .collect()
}

pub(crate) fn format_status_lines(devices: &[StatusSnapshotDevice]) -> String {
    let mut out = String::new();
    for d in devices {
        let charging = d.status.eq_ignore_ascii_case("Charging");
        match (d.percent, charging) {
            (Some(p), true) => out.push_str(&format!("{}: {}% +\n", d.name, p)),
            (Some(p), false) => out.push_str(&format!("{}: {}%\n", d.name, p)),
            (None, true) => out.push_str(&format!("{}: +\n", d.name)),
            (None, false) => out.push_str(&format!("{}: --\n", d.name)),
        }
    }
    out
}

pub(crate) fn pick_status_percent(devices: &[StatusSnapshotDevice]) -> Option<u8> {
    devices
        .iter()
        .filter_map(|d| {
            let pct = d.percent?;
            let inactive = matches!(d.status.as_str(), "Sleeping" | "Disconnected" | "Paused");
            Some((inactive, pct))
        })
        .min()
        .map(|(_, pct)| pct)
}

pub(crate) fn load_fresh_status_json(
    path: &Path,
    max_age_secs: u64,
) -> Option<(String, Vec<StatusSnapshotDevice>)> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > MAX_STATUS_JSON_BYTES {
        return None;
    }
    let age = meta.modified().ok()?.elapsed().ok()?;
    if age > Duration::from_secs(max_age_secs) {
        return None;
    }
    let file = OpenOptions::new().read(true).open(path).ok()?;
    let mut text = String::new();
    file.take(MAX_STATUS_JSON_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MAX_STATUS_JSON_BYTES {
        return None;
    }
    parse_status_json(&text)
}

struct JsonReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonReader<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, ch: u8) -> Option<()> {
        if self.peek() == Some(ch) {
            self.pos += 1;
            Some(())
        } else {
            None
        }
    }

    fn parse_hex4(&mut self) -> Option<u16> {
        let slice = self.bytes.get(self.pos..self.pos + 4)?;
        let text = std::str::from_utf8(slice).ok()?;
        let val = u16::from_str_radix(text, 16).ok()?;
        self.pos += 4;
        Some(val)
    }

    fn parse_string(&mut self) -> Option<String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Some(out);
            }
            if b == b'\\' {
                let esc = *self.bytes.get(self.pos)?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return None;
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return None;
                            }
                            let combined =
                                0x10000 + (((code - 0xD800) as u32) << 10) + (low - 0xDC00) as u32;
                            out.push(char::from_u32(combined)?);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return None;
                        } else {
                            out.push(char::from_u32(u32::from(code))?);
                        }
                    }
                    _ => return None,
                }
            } else {
                // Rewind one byte to decode valid UTF-8 scalar cleanly.
                self.pos -= 1;
                let rest = std::str::from_utf8(&self.bytes[self.pos..]).ok()?;
                let ch = rest.chars().next()?;
                if (ch as u32) < 0x20 {
                    return None;
                }
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        None
    }

    fn parse_nullable_string(&mut self) -> Option<Option<String>> {
        if self.peek() == Some(b'n') {
            self.consume_literal(b"null")?;
            Some(None)
        } else {
            self.parse_string().map(Some)
        }
    }

    fn consume_literal(&mut self, lit: &[u8]) -> Option<()> {
        self.skip_ws();
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Some(())
        } else {
            None
        }
    }

    fn parse_nullable_u32(&mut self) -> Option<Option<u32>> {
        if self.peek() == Some(b'n') {
            self.consume_literal(b"null")?;
            return Some(None);
        }
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        s.parse::<u32>().ok().map(Some)
    }

    fn skip_value(&mut self) -> Option<()> {
        match self.peek()? {
            b'"' => {
                let _ = self.parse_string()?;
                Some(())
            }
            b'{' => {
                self.pos += 1;
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Some(());
                }
                loop {
                    let _ = self.parse_string()?;
                    self.expect(b':')?;
                    self.skip_value()?;
                    match self.peek()? {
                        b',' => self.pos += 1,
                        b'}' => {
                            self.pos += 1;
                            return Some(());
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.pos += 1;
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Some(());
                }
                loop {
                    self.skip_value()?;
                    match self.peek()? {
                        b',' => self.pos += 1,
                        b']' => {
                            self.pos += 1;
                            return Some(());
                        }
                        _ => return None,
                    }
                }
            }
            b't' => self.consume_literal(b"true"),
            b'f' => self.consume_literal(b"false"),
            b'n' => self.consume_literal(b"null"),
            b'-' | b'0'..=b'9' => {
                let start = self.pos;
                while self.pos < self.bytes.len()
                    && matches!(
                        self.bytes[self.pos],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.pos += 1;
                }
                (self.pos > start).then_some(())
            }
            _ => None,
        }
    }

    fn parse_device(&mut self) -> Option<StatusSnapshotDevice> {
        self.expect(b'{')?;
        let mut dev = StatusSnapshotDevice {
            id: String::new(),
            name: String::new(),
            kind: String::new(),
            connection: String::new(),
            percent: None,
            status: String::new(),
            eta_minutes: None,
            eta_type: None,
            since_charge_minutes: None,
        };
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Some(dev);
        }
        loop {
            let key = self.parse_string()?;
            self.expect(b':')?;
            match key.as_str() {
                "id" => dev.id = self.parse_string()?,
                "name" => dev.name = self.parse_string()?,
                "kind" => dev.kind = self.parse_string()?,
                "connection" => dev.connection = self.parse_string()?,
                "status" => dev.status = self.parse_string()?,
                "percent" => {
                    dev.percent = self
                        .parse_nullable_u32()?
                        .and_then(|v| u8::try_from(v).ok())
                        .map(|v| v.min(100));
                }
                "eta_minutes" => dev.eta_minutes = self.parse_nullable_u32()?,
                "eta_type" => dev.eta_type = self.parse_nullable_string()?,
                "since_charge_minutes" => dev.since_charge_minutes = self.parse_nullable_u32()?,
                _ => self.skip_value()?,
            }
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Some(dev);
                }
                _ => return None,
            }
        }
    }
}

fn parse_status_json(text: &str) -> Option<(String, Vec<StatusSnapshotDevice>)> {
    let mut r = JsonReader::new(text);
    r.expect(b'{')?;
    let mut updated: Option<String> = None;
    let mut devices: Option<Vec<StatusSnapshotDevice>> = None;
    if r.peek() == Some(b'}') {
        return None;
    }
    loop {
        let key = r.parse_string()?;
        r.expect(b':')?;
        match key.as_str() {
            "updated" => updated = Some(r.parse_string()?),
            "devices" => {
                r.expect(b'[')?;
                let mut list = Vec::new();
                if r.peek() != Some(b']') {
                    loop {
                        list.push(r.parse_device()?);
                        match r.peek()? {
                            b',' => r.pos += 1,
                            b']' => {
                                r.pos += 1;
                                break;
                            }
                            _ => return None,
                        }
                    }
                } else {
                    r.pos += 1;
                }
                devices = Some(list);
            }
            _ => r.skip_value()?,
        }
        match r.peek()? {
            b',' => r.pos += 1,
            b'}' => {
                r.pos += 1;
                break;
            }
            _ => return None,
        }
    }
    r.skip_ws();
    if r.pos != r.bytes.len() {
        return None;
    }
    Some((updated?, devices?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChargeStatus, ConnectionType, DeviceKind};
    use std::fs;
    use std::time::Instant;

    #[test]
    fn disabled_export_preserves_foreign_files_and_retries_locked_cleanup() {
        let dir = std::env::temp_dir().join(format!(
            "battray-export-{}-{}",
            std::process::id(),
            crate::unix_now_secs()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("status.json");
        let mut export = StatusExport::default();
        fs::write(&path, "unrelated").unwrap();
        export.clear();
        assert_eq!(fs::read(&path).unwrap(), b"unrelated");
        fs::remove_file(&path).unwrap();

        export.publish(path.clone(), &[], "10:00:00");
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        export.clear();
        drop(lock);
        assert!(path.exists());
        export.clear();
        assert!(!path.exists());

        export.publish(path.clone(), &[], "10:00:01");
        fs::write(&path, "replaced externally").unwrap();
        export.clear();
        assert_eq!(fs::read(&path).unwrap(), b"replaced externally");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn serializes_devices_to_valid_json() {
        let devs = vec![DeviceBattery {
            id: "razer:00c1".into(),
            name: "Razer \"Viper\" V3 Pro".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: Some(54),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: Some(BatteryEta::Measured(2400)),
            since_charge_mins: Some(120),
            battery_parts: None,
            history_points: vec![56, 55, 54],
            last_seen: Instant::now(),
        }];
        let json = devices_to_json(&devs, "16:25:00");
        assert!(json.contains("\"version\":"));
        assert!(json.contains("\"Razer \\\"Viper\\\" V3 Pro\""));
        assert!(json.contains("\"eta_minutes\": 2400"));
        assert!(json.contains("\"eta_type\": \"measured\""));
        assert!(json.contains("\"since_charge_minutes\": 120"));
    }

    #[test]
    fn status_json_roundtrip_parses_all_fields_and_escapes() {
        let devs = vec![
            DeviceBattery {
                id: "razer:00c1".into(),
                name: "Razer \"Viper\"\\Pro\t\u{0001}🎧".into(),
                kind: DeviceKind::Mouse,
                connection: ConnectionType::Wireless24G,
                percent: Some(54),
                status: ChargeStatus::Discharging,
                container_id: None,
                eta_minutes: Some(BatteryEta::Measured(2400)),
                since_charge_mins: Some(120),
                battery_parts: None,
                history_points: vec![],
                last_seen: Instant::now(),
            },
            DeviceBattery {
                id: "bt:headset".into(),
                name: "Headset".into(),
                kind: DeviceKind::Headset,
                connection: ConnectionType::Bluetooth,
                percent: None,
                status: ChargeStatus::Charging,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: vec![],
                last_seen: Instant::now(),
            },
        ];
        let json = devices_to_json(&devs, "16:25:00");
        let (updated, parsed) = parse_status_json(&json).expect("valid status.json");
        assert_eq!(updated, "16:25:00");
        assert_eq!(parsed, snapshots_from_devices(&devs));
        assert!(parse_status_json("{broken").is_none());
    }

    #[test]
    fn parse_status_args_handles_all_flags_and_equals_syntax() {
        let args = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            parse_status_args(&args(&[
                "--status", "--json", "--fresh", "--device", "viper"
            ])),
            StatusCliArgs {
                json: true,
                percent: false,
                fresh: true,
                device: Some("viper".to_owned()),
            }
        );
        assert_eq!(
            parse_status_args(&args(&["--status", "--percent", "--device=razer:00c1"])),
            StatusCliArgs {
                json: false,
                percent: true,
                fresh: false,
                device: Some("razer:00c1".to_owned()),
            }
        );
    }

    #[test]
    fn filter_and_format_status_output_and_percent_selection() {
        let snap = vec![
            StatusSnapshotDevice {
                id: "razer:00c1".into(),
                name: "Viper V3 Pro".into(),
                kind: "Mouse".into(),
                connection: "2.4 GHz".into(),
                percent: Some(42),
                status: "Discharging".into(),
                eta_minutes: None,
                eta_type: None,
                since_charge_minutes: None,
            },
            StatusSnapshotDevice {
                id: "logi:gpx".into(),
                name: "G Pro X".into(),
                kind: "Mouse".into(),
                connection: "2.4 GHz".into(),
                percent: Some(15),
                status: "Sleeping".into(),
                eta_minutes: None,
                eta_type: None,
                since_charge_minutes: None,
            },
            StatusSnapshotDevice {
                id: "bt:pods".into(),
                name: "AirPods Pro".into(),
                kind: "Headset".into(),
                connection: "Bluetooth".into(),
                percent: Some(80),
                status: "Charging".into(),
                eta_minutes: None,
                eta_type: None,
                since_charge_minutes: None,
            },
            StatusSnapshotDevice {
                id: "hid:unk".into(),
                name: "Dongle".into(),
                kind: "Headset".into(),
                connection: "2.4 GHz".into(),
                percent: None,
                status: "Discharging".into(),
                eta_minutes: None,
                eta_type: None,
                since_charge_minutes: None,
            },
        ];
        // Exact ID match wins over substring.
        assert_eq!(filter_status_devices(&snap, Some("razer:00c1")).len(), 1);
        assert_eq!(filter_status_devices(&snap, Some("pro")).len(), 3);
        assert!(filter_status_devices(&snap, Some("missing")).is_empty());
        // Active devices (42%, 80%) take priority over sleeping (15%).
        assert_eq!(pick_status_percent(&snap), Some(42));
        assert_eq!(pick_status_percent(&snap[1..2]), Some(15));
        assert_eq!(
            format_status_lines(&snap),
            "Viper V3 Pro: 42%\nG Pro X: 15%\nAirPods Pro: 80% +\nDongle: --\n"
        );
    }
}
