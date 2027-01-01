use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(super) fn matches_device(d: &HidDeviceEntry) -> bool {
    d.vid == 0x1532 && matches!(d.pid, 0x0576 | 0x0577 | 0x0579 | 0x057a)
}

fn is_pro_pid(pid: u16) -> bool {
    matches!(pid, 0x0576 | 0x0577)
}

fn collection(d: &HidDeviceEntry) -> bool {
    matches_device(d)
        && matches!(d.pid, 0x0577 | 0x057a) // verified receivers only; do not command untested cables
        && d.usage_page == 0xff14
        && d.usage == 1
        && d.input_len == 64
        && d.output_len == 64
}

// Protocol facts from the Windows capture in HaloBattery issue #292 and OpenRazer PR #2794.
// Initialize once per connection, then listen; repeated queries may reset RF.
fn checksum(frame: &[u8]) -> u8 {
    frame[..62].iter().fold(0, |a, b| a ^ b)
}

fn query(class: u8, direction: u8, extra_zeros: u8) -> [u8; 64] {
    let mut f = [0; 64];
    f[0] = 2;
    f[2] = 0x60;
    f[6] = 4 + extra_zeros;
    f[9] = direction;
    f[10] = class;
    f[62] = checksum(&f);
    f
}

#[derive(Debug, PartialEq, Eq)]
enum Report {
    Battery(u8),
    Charging(bool),
    Link(bool),
    Unavailable,
}

fn decode(f: &[u8]) -> Option<Report> {
    if f.len() != 64
        || f[0] != 2
        || f[1] != 2
        || f[2] != 0x60
        || f[6] < 5
        || f[12] < 1
        || f[62] != checksum(f)
        || !matches!(f[11], 1 | 2)
    {
        return None;
    }
    match (f[10], f[13]) {
        (0x21, v @ 0..=100) => Some(Report::Battery(v)),
        (0x2a, v @ 0..=1) => Some(Report::Charging(v == 1)),
        (0x20, v @ 0..=1) if f[9] == 0 && f[11] == 2 && f[12] == 2 => Some(Report::Link(v == 1)),
        (0x21, 0xff) => Some(Report::Unavailable),
        _ => None,
    }
}

#[derive(Default)]
struct Reading {
    percent: Option<u8>,
    charging: Option<bool>,
    sampled: Option<Instant>,
    linked: Option<bool>,
}

struct Reader {
    stop: Arc<AtomicBool>,
    reading: Arc<Mutex<Reading>>,
    handle: Option<std::thread::JoinHandle<()>>,
    started_at: Instant,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn receive(h: &HidHandle, r: &Mutex<Reading>, ms: u32) -> Option<bool> {
    let mut f = [0; 64];
    let n = h.read_event(&mut f, ms)?;
    if n != 64 {
        return Some(false);
    }
    if let Some(report) = decode(&f)
        && let Ok(mut cache) = r.lock()
    {
        match report {
            Report::Battery(v) if cache.linked != Some(false) => {
                cache.percent = Some(v);
                cache.sampled = Some(Instant::now());
            }
            Report::Charging(v) if cache.linked != Some(false) => cache.charging = Some(v),
            Report::Link(up) if cache.linked != Some(up) => {
                *cache = Reading {
                    linked: Some(up),
                    ..Reading::default()
                };
                return Some(up);
            }
            Report::Unavailable => {
                cache.percent = None;
                cache.charging = None;
                cache.sampled = None;
            }
            _ => {}
        }
    }
    Some(false)
}

fn initialize(h: &HidHandle, r: &Mutex<Reading>, stop: &AtomicBool, is_pro: bool) {
    for (class, direction, wait) in [
        (2, 0, 35),
        (0x2a, 0, 540),
        (0x2a, 0x80, 90),
        (0x21, 0x80, 150),
    ] {
        let extra_zeros = u8::from(is_pro && class == 0x21 && direction == 0x80);
        if stop.load(Ordering::Relaxed)
            || !h.write_overlapped(&query(class, direction, extra_zeros), 200)
        {
            return;
        }
        let until = Instant::now() + Duration::from_millis(wait);
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            if receive(h, r, 25).is_none() {
                return;
            }
        }
    }
}

impl Reader {
    fn start(path: Vec<u16>, is_pro: bool) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let reading = Arc::new(Mutex::new(Reading::default()));
        let s = Arc::clone(&stop);
        let r = Arc::clone(&reading);
        let handle = std::thread::Builder::new()
            .name("battray-blackshark-v3".into())
            .spawn(move || {
                let Some(h) = HidHandle::open_rw_overlapped(&path) else {
                    return;
                };
                let mut queried = Instant::now();
                initialize(&h, &r, &s, is_pro);
                let mut pending = r
                    .lock()
                    .map(|c| c.linked == Some(true) && c.percent.is_none())
                    .unwrap_or(false);
                let mut ready = Instant::now() + Duration::from_millis(600);
                while !s.load(Ordering::Relaxed) {
                    match receive(&h, &r, 500) {
                        Some(true) => {
                            pending = true;
                            ready = Instant::now() + Duration::from_millis(600);
                        }
                        Some(false) => {}
                        None => {
                            if let Ok(mut cache) = r.lock() {
                                *cache = Reading::default();
                            }
                            break;
                        }
                    }
                    if pending {
                        let needs_read = r
                            .lock()
                            .map(|c| c.linked == Some(true) && c.percent.is_none())
                            .unwrap_or(false);
                        if !needs_read {
                            pending = false;
                        } else if Instant::now() >= ready
                            && queried.elapsed() >= Duration::from_secs(60)
                        {
                            pending = false;
                            queried = Instant::now();
                            initialize(&h, &r, &s, is_pro);
                        }
                    }
                }
            });
        Self {
            stop,
            reading,
            handle: handle.ok(),
            started_at: Instant::now(),
        }
    }
}

#[derive(Default)]
pub(super) struct Readers {
    readers: HashMap<String, Reader>,
}

impl Readers {
    pub(super) fn retain(&mut self, devices: &[HidDeviceEntry]) {
        self.readers.retain(|k, _| {
            devices
                .iter()
                .any(|d| collection(d) && d.physical_key() == k)
        });
    }

    pub(super) fn poll(&mut self, d: &HidDeviceEntry) -> Option<DeviceBattery> {
        if !collection(d) {
            return None;
        }
        let is_pro = is_pro_pid(d.pid);
        let key = d.physical_key().to_owned();
        let needs_restart = self.readers.get(&key).is_some_and(|existing| {
            existing.handle.as_ref().is_none_or(|h| h.is_finished())
                && existing.started_at.elapsed() >= Duration::from_secs(5)
        });
        if needs_restart {
            self.readers
                .insert(key.clone(), Reader::start(d.path.clone(), is_pro));
        }
        let reader = self.readers.entry(key).or_insert_with(|| {
            let reader = Reader::start(d.path.clone(), is_pro);
            let deadline = Instant::now() + Duration::from_millis(1250);
            while Instant::now() < deadline {
                if reader
                    .reading
                    .lock()
                    .map(|sample| sample.percent.is_some())
                    .unwrap_or(false)
                {
                    break;
                }
                if !crate::hid_util::sleep_for_poll(25) {
                    break;
                }
            }
            reader
        });
        let r = reader.reading.lock().ok()?;
        crate::diagnostics::listener_result(&d.path, || {
            format!(
                "BlackShark V3 linked={:?} pct={:?} chg={:?}",
                r.linked, r.percent, r.charging
            )
        });
        let status = if r.linked == Some(false) {
            ChargeStatus::Disconnected
        } else {
            match (r.percent, r.charging) {
                (Some(100), Some(true)) => ChargeStatus::Full,
                (Some(_), Some(true)) => ChargeStatus::Charging,
                (Some(_), Some(false)) => ChargeStatus::Discharging,
                _ => ChargeStatus::Unknown,
            }
        };
        Some(DeviceBattery {
            id: d.stable_id(format!("razer:{:04x}", d.pid)),
            name: if is_pro {
                "Razer BlackShark V3 Pro".into()
            } else {
                "Razer BlackShark V3".into()
            },
            kind: DeviceKind::Headset,
            connection: if matches!(d.pid, 0x0577 | 0x057a) {
                ConnectionType::Wireless24G
            } else {
                ConnectionType::Usb
            },
            percent: r.percent,
            status,
            container_id: d.container_id.clone(),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: r.sampled.unwrap_or_else(Instant::now),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_query() {
        let f = query(0x21, 0x80, 0);
        assert_eq!(f[..14], [2, 0, 0x60, 0, 0, 0, 4, 0, 0, 0x80, 0x21, 0, 0, 0]);
        assert_eq!(f[62], 0xc7);
        assert_eq!(query(0x2a, 0x80, 0)[62], 0xcc);

        let pro = query(0x21, 0x80, 1);
        assert_eq!(
            pro[..14],
            [2, 0, 0x60, 0, 0, 0, 5, 0, 0, 0x80, 0x21, 0, 0, 0]
        );
        assert_eq!(pro[62], 0xc6);
    }

    #[test]
    fn matches_v3_and_v3_pro_receivers() {
        let make = |pid| HidDeviceEntry {
            path: Vec::new(),
            path_str: String::new(),
            vid: 0x1532,
            pid,
            usage_page: 0xff14,
            usage: 1,
            input_len: 64,
            output_len: 64,
            feature_len: 0,
            product: String::new(),
            container_id: None,
        };
        assert!(matches_device(&make(0x0576)));
        assert!(matches_device(&make(0x0577)));
        assert!(matches_device(&make(0x0579)));
        assert!(matches_device(&make(0x057a)));
        assert!(collection(&make(0x0577)));
        assert!(collection(&make(0x057a)));
        assert!(!collection(&make(0x0576)));
        assert!(!collection(&make(0x0579)));
    }

    #[test]
    fn capture_reply() {
        let mut f = [0; 64];
        f[..14].copy_from_slice(&[2, 2, 0x60, 0, 0, 0, 5, 0, 0, 0x80, 0x21, 1, 1, 97]);
        f[62] = 0xa5;
        assert_eq!(decode(&f), Some(Report::Battery(97)));
        f[13] = 0xff;
        f[62] = checksum(&f);
        assert_eq!(decode(&f), Some(Report::Unavailable));
        f[13] = 80;
        assert_eq!(decode(&f), None);
    }

    #[test]
    fn link_and_charge() {
        let mut f = [0; 64];
        f[..14].copy_from_slice(&[2, 2, 0x60, 0, 0, 0, 6, 0, 0, 0, 0x20, 2, 2, 1]);
        f[62] = 0x47;
        assert_eq!(decode(&f), Some(Report::Link(true)));
        f[13] = 0;
        f[62] = checksum(&f);
        assert_eq!(decode(&f), Some(Report::Link(false)));
        f[..14].copy_from_slice(&[2, 2, 0x60, 0, 0, 0, 5, 0, 0, 0x80, 0x2a, 1, 1, 0]);
        f[62] = 0xcf;
        assert_eq!(decode(&f), Some(Report::Charging(false)));
    }
}
