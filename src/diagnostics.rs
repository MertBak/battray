use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

use crate::hid_util::{HidDeviceEntry, physical_id_hash};
use crate::model::DeviceBattery;

thread_local! {
    static ACTIVE: RefCell<Option<HidReport>> = const { RefCell::new(None) };
}

#[derive(Default)]
pub struct HidReport {
    interfaces: Vec<HidDeviceEntry>,
    by_path: HashMap<Vec<u16>, usize>,
    observations: BTreeMap<(&'static str, usize), Observation>,
    provider: Option<&'static str>,
}

#[derive(Default)]
struct Observation {
    listener: bool,
    opened: u32,
    open_errors: u32,
    reads: u32,
    writes: u32,
    timeouts: u32,
    io_errors: u32,
    receiver_found: bool,
    protocol_results: Vec<String>,
}

#[derive(Clone, Copy)]
pub struct ProbeKey(&'static str, usize);

#[derive(Clone, Copy)]
pub enum IoOutcome {
    Read,
    Write,
    Timeout,
    Error,
}

pub fn capture<T>(f: impl FnOnce() -> T) -> (T, HidReport) {
    ACTIVE.with_borrow_mut(|active| *active = Some(HidReport::default()));
    let value = f();
    let report = ACTIVE.with_borrow_mut(|active| active.take().unwrap_or_default());
    (value, report)
}

pub fn inventory(entries: &[HidDeviceEntry]) {
    ACTIVE.with_borrow_mut(|active| {
        if let Some(report) = active {
            report.observations.clear();
            report.interfaces = entries.to_vec();
            report.interfaces.sort_by(|a, b| {
                (a.vid, a.pid, a.usage_page, a.usage, &a.path).cmp(&(
                    b.vid,
                    b.pid,
                    b.usage_page,
                    b.usage,
                    &b.path,
                ))
            });
            report.by_path = report
                .interfaces
                .iter()
                .enumerate()
                .map(|(i, entry)| (entry.path.clone(), i))
                .collect();
        }
    });
}

pub fn probe(provider: &'static str, f: impl FnOnce() -> Vec<DeviceBattery>) -> Vec<DeviceBattery> {
    let previous =
        ACTIVE.with_borrow_mut(|report| report.as_mut().and_then(|r| r.provider.replace(provider)));
    let devices = f();
    ACTIVE.with_borrow_mut(|report| {
        if let Some(report) = report.as_mut() {
            report.provider = previous;
            let receivers: HashSet<&str> = devices
                .iter()
                .filter_map(|device| device.container_id.as_deref())
                .collect();
            let identities: HashSet<&str> = devices
                .iter()
                .filter_map(|device| device.id.rsplit_once('@').map(|(_, id)| id))
                .collect();
            for ((name, index), obs) in &mut report.observations {
                if *name == provider {
                    let entry = &report.interfaces[*index];
                    let instance = format!("{:016x}", physical_id_hash(entry.physical_key()));
                    obs.receiver_found = identities.contains(instance.as_str())
                        || entry
                            .container_id
                            .as_deref()
                            .is_some_and(|id| receivers.contains(id));
                }
            }
        }
    });
    devices
}

pub fn opened(path: &[u16], success: bool) -> Option<ProbeKey> {
    ACTIVE.with_borrow_mut(|active| {
        let report = active.as_mut()?;
        let key = (report.provider?, *report.by_path.get(path)?);
        let obs = report.observations.entry(key).or_default();
        if success {
            obs.opened += 1;
        } else {
            obs.open_errors += 1;
        }
        Some(ProbeKey(key.0, key.1))
    })
}

pub fn io(key: Option<ProbeKey>, outcome: IoOutcome) {
    if let Some(ProbeKey(provider, index)) = key {
        ACTIVE.with_borrow_mut(|active| {
            if let Some(obs) = active
                .as_mut()
                .and_then(|r| r.observations.get_mut(&(provider, index)))
            {
                match outcome {
                    IoOutcome::Read => obs.reads += 1,
                    IoOutcome::Write => obs.writes += 1,
                    IoOutcome::Timeout => obs.timeouts += 1,
                    IoOutcome::Error => obs.io_errors += 1,
                }
            }
        });
    }
}

// The listener owns the handle on another thread. Don't count a cached
// report as an open or read performed by this diagnostics scan.
pub fn listener_result(path: &[u16], describe: impl FnOnce() -> String) {
    ACTIVE.with_borrow_mut(|active| {
        if let Some(report) = active.as_mut()
            && let (Some(provider), Some(index)) = (report.provider, report.by_path.get(path))
        {
            let obs = report.observations.entry((provider, *index)).or_default();
            obs.listener = true;
            obs.protocol_results.push(describe());
        }
    });
}

/// Record protocol-level results for a specific collection only during diagnostics.
pub fn protocol_result(path: &[u16], describe: impl FnOnce() -> String) {
    ACTIVE.with_borrow_mut(|active| {
        if let Some(report) = active.as_mut()
            && let (Some(provider), Some(index)) = (report.provider, report.by_path.get(path))
            && let Some(obs) = report.observations.get_mut(&(provider, *index))
            && obs.protocol_results.len() < 12
        {
            obs.protocol_results.push(describe());
        }
    });
}

pub fn interface_name(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    let device = lower.split('#').nth(1).unwrap_or(&lower);
    let mut parts: Vec<&str> = device
        .split('&')
        .filter(|component| {
            component
                .strip_prefix("mi_")
                .or_else(|| component.strip_prefix("col"))
                .is_some_and(|tail| {
                    tail.len() == 2 && tail.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
        })
        .collect();
    if lower.starts_with(r"\\?\bth") || lower.contains("00001124") || lower.contains("00001812") {
        parts.push("bt");
    }
    if parts.is_empty() {
        "-".to_owned()
    } else {
        parts.join("&")
    }
}

pub fn hid_collection(entry: &HidDeviceEntry) -> String {
    format!(
        "{:04X}:{:04X} | UP=0x{:04X} U=0x{:04X} | in={} out={} feat={} | iface={}",
        entry.vid,
        entry.pid,
        entry.usage_page,
        entry.usage,
        entry.input_len,
        entry.output_len,
        entry.feature_len,
        interface_name(&entry.path_str)
    )
}

pub fn one_line(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

pub fn device_issue_url(devices: &[DeviceBattery]) -> String {
    let mut title = String::from("[Device]: ");
    let mut body = String::new();
    if let [device] = devices {
        let name = one_line(&device.name);
        title.extend(name.trim().chars().take(64));
        let _ = writeln!(body, "Connection: {}\n", device.connection.label());
    }
    if title == "[Device]: " {
        title.push_str("Hardware support request");
        body.push_str("### Device model and connection\n\nWhich device needs support? Include the brand, model and connection mode (2.4 GHz, Bluetooth or USB).\n\n");
    }
    body.push_str("### What went wrong?\n\nWhat did you expect to see, and what did BatTray show instead?\n\n");
    // Keep diagnostics local until the user decides to paste or attach them.
    body.push_str("### BatTray diagnostics\n\n<!-- BatTray copied your diagnostics report to your clipboard (and saved battray-diagnostics.txt locally). Press Ctrl+V below to paste it after reviewing. -->\n\n### Additional notes\n");

    let mut url = String::from("https://github.com/MertBak/battray/issues/new?title=");
    append_query_value(&mut url, &title);
    url.push_str("&body=");
    append_query_value(&mut url, &body);
    url
}

fn append_query_value(out: &mut String, value: &str) {
    const HEX: &[u8] = b"0123456789ABCDEF";
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(char::from(HEX[usize::from(byte >> 4)]));
                out.push(char::from(HEX[usize::from(byte & 15)]));
            }
        }
    }
}

impl HidReport {
    pub fn interfaces(&self) -> &[HidDeviceEntry] {
        &self.interfaces
    }

    pub fn scope_to(&mut self, device: &DeviceBattery) {
        let mut selected = Vec::new();
        let mut positions = HashMap::new();
        for (index, entry) in std::mem::take(&mut self.interfaces).into_iter().enumerate() {
            let id = format!("hid:{:016x}", physical_id_hash(entry.physical_key()));
            if device.id == id
                || device
                    .id
                    .strip_prefix(&id)
                    .is_some_and(|rest| rest.starts_with(':'))
                || device
                    .container_id
                    .as_ref()
                    .zip(entry.container_id.as_ref())
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
            {
                positions.insert(index, selected.len());
                selected.push(entry);
            }
        }
        self.interfaces = selected;
        self.observations = std::mem::take(&mut self.observations)
            .into_iter()
            .filter_map(|((provider, old), observation)| {
                Some(((provider, *positions.get(&old)?), observation))
            })
            .collect();
        self.by_path.clear();
    }

    pub fn summary(&self) -> String {
        let mut out = String::from(
            "HID collection probe results (device paths and instance IDs omitted):\r\n",
        );
        let mut visited = HashSet::new();
        for ((provider, index), obs) in &self.observations {
            visited.insert(*index);
            let collection = hid_collection(&self.interfaces[*index]);
            let result = if obs.listener {
                "background listener"
            } else if obs.opened == 0 {
                "open failed"
            } else if obs.reads == 0 && obs.timeouts > 0 {
                "timed out"
            } else if obs.reads == 0 && obs.io_errors > 0 {
                "HID I/O failed"
            } else if obs.reads > 0 {
                "reports received"
            } else {
                "opened; no telemetry returned"
            };
            let receiver = if obs.receiver_found {
                "detected"
            } else {
                "no device returned"
            };
            let _ = writeln!(
                out,
                "  {provider} | {collection} | {result} | opens={} open_errors={} reads={} writes={} timeouts={} io_errors={} | receiver={receiver}\r",
                obs.opened, obs.open_errors, obs.reads, obs.writes, obs.timeouts, obs.io_errors
            );
            if !obs.protocol_results.is_empty() {
                let _ = writeln!(out, "    Protocol: {}\r", obs.protocol_results.join("; "));
            }
        }
        let _ = writeln!(
            out,
            "  {} of {} collections had no telemetry open attempt.\r",
            self.interfaces.len().saturating_sub(visited.len()),
            self.interfaces.len()
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_url_prefills_title_and_diagnostics_with_encoded_values() {
        use crate::model::{ChargeStatus, ConnectionType, DeviceKind};

        let device = DeviceBattery {
            id: "PRIVATE-ID".into(),
            name: "Klavye Ç & #1".into(),
            kind: DeviceKind::Keyboard,
            connection: ConnectionType::Usb,
            percent: None,
            status: ChargeStatus::Unknown,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: std::time::Instant::now(),
        };
        let (name, id) = (device.name.clone(), device.id.clone());
        let url = device_issue_url(&[device]);
        assert!(url.contains("title=%5BDevice%5D%3A+Klavye+%C3%87+%26+%231&body="));
        assert!(url.contains("Connection%3A+USB"));
        assert!(url.contains("Ctrl%2BV"));
        assert!(url.contains("battray-diagnostics.txt"));
        assert_eq!(url.matches('&').count(), 1);
        assert!(!url.contains(&id));
        let all = device_issue_url(&[]);
        assert!(all.contains("Device+model+and+connection"));
        assert!(all.contains("What+went+wrong"));
        assert!(url.contains("What+went+wrong"));
        assert!(!all.contains(&id));
        assert!(!all.contains(&name));
        assert!(!all.contains("Connection"));
    }

    #[test]
    fn reports_hid_failures_without_disclosing_instance_paths() {
        let path = r"\\?\hid#vid_03f0&pid_06be&mi_03&col05#PRIVATE-SERIAL#{secret-guid}";
        let entry = HidDeviceEntry {
            path: path.encode_utf16().chain([0]).collect(),
            path_str: path.into(),
            vid: 0x03F0,
            pid: 0x06BE,
            usage_page: 0x01C0,
            usage: 1,
            input_len: 64,
            output_len: 64,
            feature_len: 0,
            product: "HyperX".into(),
            container_id: Some("PRIVATE-CONTAINER".into()),
        };
        let (_, report) = capture(|| {
            inventory(std::slice::from_ref(&entry));
            probe("HyperX", || {
                opened(&entry.path, false);
                let key = opened(&entry.path, true);
                io(key, IoOutcome::Timeout);
                protocol_result(&entry.path, || "GET 0x06: no matching reply".into());
                Vec::new()
            });
        });
        let text = report.summary();
        assert!(text.contains("HyperX | 03F0:06BE | UP=0x01C0"));
        assert!(text.contains("iface=mi_03&col05 | timed out"));
        assert!(text.contains("opens=1 open_errors=1"));
        assert!(text.contains("Protocol: GET 0x06: no matching reply"));
        assert!(!text.contains("PRIVATE"));
        assert!(!text.contains("secret-guid"));
        assert!(opened(&entry.path, true).is_none());
    }

    #[test]
    fn timeout_on_one_collection_not_masked_by_other() {
        use crate::model::{ChargeStatus, ConnectionType, DeviceKind};
        let bad = HidDeviceEntry {
            path: vec![31, 0],
            path_str: "hid#vid_03f0&mi_03&col02".into(),
            vid: 0x03F0,
            pid: 0x06BE,
            usage_page: 0xFF13,
            usage: 1,
            input_len: 62,
            output_len: 62,
            feature_len: 0,
            product: "HyperX".into(),
            container_id: Some("shared".into()),
        };
        let good = HidDeviceEntry {
            path: vec![32, 0],
            path_str: "hid#vid_03f0&mi_03&col05".into(),
            usage_page: 0x01C0,
            ..bad.clone()
        };
        let (_, r) = capture(|| {
            inventory(&[good.clone(), bad.clone()]);
            probe("HyperX", || {
                io(opened(&bad.path, true), IoOutcome::Timeout);
                io(opened(&good.path, true), IoOutcome::Read);
                vec![DeviceBattery {
                    id: good.stable_id("hyperx:06be".into()),
                    name: "HyperX".into(),
                    kind: DeviceKind::Headset,
                    connection: ConnectionType::Wireless24G,
                    percent: Some(60),
                    status: ChargeStatus::Discharging,
                    container_id: good.container_id.clone(),
                    eta_minutes: None,
                    since_charge_mins: None,
                    battery_parts: None,
                    history_points: vec![],
                    last_seen: std::time::Instant::now(),
                }]
            });
        });
        let summary = r.summary();
        let timed = summary.lines().find(|line| line.contains("col02")).unwrap();
        assert!(timed.contains(" | timed out |"), "{timed}");
    }

    #[test]
    fn selected_report_omits_unrelated_collections_and_observations() {
        use crate::model::{ChargeStatus, ConnectionType, DeviceKind};
        let entry = |id: &str, path: u16, vid| HidDeviceEntry {
            path: vec![path, 0],
            path_str: format!("fixture:{id}"),
            vid,
            pid: 1,
            usage_page: 0xFF00,
            usage: 1,
            input_len: 8,
            output_len: 8,
            feature_len: 0,
            product: id.into(),
            container_id: Some(id.into()),
        };
        let mouse = entry("selected mouse", 1, 0x1122);
        let headset = entry("unrelated headset", 2, 0x3344);
        let (_, mut report) = capture(|| {
            inventory(&[mouse.clone(), headset.clone()]);
            probe("Test", || {
                opened(&mouse.path, true);
                opened(&headset.path, true);
                Vec::new()
            });
        });
        let device = DeviceBattery {
            id: format!("hid:{:016x}", physical_id_hash(mouse.physical_key())),
            name: "Mouse".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: None,
            status: ChargeStatus::Unknown,
            container_id: mouse.container_id,
            eta_minutes: None,
            since_charge_mins: None,
            history_points: Vec::new(),
            battery_parts: None,
            last_seen: std::time::Instant::now(),
        };
        report.scope_to(&device);
        assert_eq!(report.interfaces().len(), 1);
        assert!(report.summary().contains("1122:0001"));
        assert!(!report.summary().contains("3344:0001"));
        assert!(!report.summary().contains("selected mouse"));
    }
}
