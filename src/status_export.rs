use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::GENERIC_READ;
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    FileDispositionInfo, SetFileInformationByHandle,
};

use crate::model::{BatteryEta, DeviceBattery};
use crate::{config, updater};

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

pub(crate) fn devices_to_json(devices: &[DeviceBattery], updated: &str) -> String {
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
        let (eta_str, eta_kind_str) = match d.eta_minutes {
            Some(BatteryEta::Measured(m)) => (m.to_string(), "\"measured\""),
            Some(BatteryEta::Estimated(m)) => (m.to_string(), "\"estimated\""),
            None => ("null".to_string(), "null"),
        };
        let since_str = d
            .since_charge_mins
            .map(|m| m.to_string())
            .unwrap_or_else(|| "null".to_string());
        out.push_str(&format!(
            "    {{\"id\": \"{}\", \"name\": \"{}\", \"kind\": \"{:?}\", \"connection\": \"{}\", \"percent\": {}, \"status\": \"{:?}\", \"eta_minutes\": {}, \"eta_type\": {}, \"since_charge_minutes\": {}}}",
            json_escape(&d.id),
            json_escape(&d.name),
            d.kind,
            json_escape(d.connection.label()),
            pct_str,
            d.status,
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
}
