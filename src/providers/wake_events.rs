use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::oem;
use crate::hid_util::{HidDeviceEntry, HidHandle};

pub fn supported(entry: &HidDeviceEntry) -> bool {
    if super::razer::is_barracuda_x_2022(entry) {
        return true;
    }
    if oem::rapoo_receiver(entry) {
        return true;
    }
    match (
        entry.vid,
        entry.pid,
        entry.usage_page,
        entry.usage,
        entry.input_len,
    ) {
        (0x093A, 0x522C, ..) => oem::sc900_receiver(entry),
        (0x1EA7, 0x0064 | 0x0066, 0xFFB5, 1, 8) => entry.output_len == 8,
        (0x046D, _, 0xFF00 | 0xFF43, _, 7 | 20) => entry.output_len == entry.input_len,
        _ => false,
    }
}

fn status_event(entry: &HidDeviceEntry, data: &[u8]) -> Option<(u8, u8)> {
    if data.len() != usize::from(entry.input_len) {
        return None;
    }
    match (entry.vid, data) {
        (0x1EA7, [0xB5, 0x67, _, _, _, _, state, level @ 1..=100]) => Some((*state, *level)),
        // Logitech HID++ 1.0 Device Connection notification (0x41): bit 6 (0x40) of flags is link status.
        (0x046D, [0x10 | 0x11, slot @ 1..=6, 0x41, _, flags, ..]) => Some((*slot, flags & 0x40)),
        // Logitech HID++ 2.0 WirelessDeviceStatus (0x1D4B) reconnection broadcast (sw_id == 0).
        (0x046D, [0x11, slot, feat, sw, 0x01, 0x01, 0x01, ..])
            if (sw & 0x0F) == 0 && !matches!(feat, 0x8F | 0xFF) =>
        {
            Some((*slot, 0x01))
        }
        _ => None,
    }
}

struct Reader {
    stop: Arc<AtomicBool>,
    finished: JoinHandle<()>,
    sc900: Option<Arc<Sc900Stream>>,
    barracuda: Option<Arc<BarracudaStream>>,
    rapoo: Option<Arc<RapooStream>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct BarracudaSnapshot {
    pub linked: Option<bool>,
    pub percent: Option<u8>,
    pub charging: Option<bool>,
    pub passive: bool,
    pub needs_refresh: bool,
    pub updated_at: Option<Instant>,
}

struct BarracudaStreamInner {
    report_id: u8,
    frames: super::razer::BarracudaFrames,
    snapshot: BarracudaSnapshot,
}

pub(super) struct BarracudaStream(Mutex<BarracudaStreamInner>);

impl BarracudaStream {
    pub(super) fn new(pid: u16) -> Self {
        let report_id = if pid == super::razer::BARRACUDA_X_2022_MACRONIX {
            super::razer::BARRACUDA_REPORT_ID_MACRONIX
        } else {
            super::razer::BARRACUDA_REPORT_ID_YS_TECH
        };
        Self(Mutex::new(BarracudaStreamInner {
            report_id,
            frames: super::razer::BarracudaFrames::default(),
            snapshot: BarracudaSnapshot::default(),
        }))
    }

    fn receive(&self, data: &[u8], now: Instant) -> bool {
        let Ok(mut inner) = self.0.lock() else {
            return false;
        };
        let chunk = super::razer::barracuda_chunk(data, inner.report_id);
        let parsed = inner.frames.feed(chunk);
        let mut notify = false;
        for f in parsed {
            // Link event (0x20, op 0x02) or E3 link reply.
            let link_val = if f.len() >= 14
                && f[2] == 0x08
                && f[10] == 0x20
                && f[11] == 0x02
                && f[12] == 1
                && f[13] <= 1
            {
                Some(f[13])
            } else {
                super::razer::barracuda_parse_link_reply(&f, 0xE3).filter(|&v| v <= 1)
            };
            if let Some(val) = link_val {
                let is_linked = val == 1;
                if inner.snapshot.linked != Some(is_linked) {
                    inner.snapshot.linked = Some(is_linked);
                    if !is_linked {
                        inner.snapshot.charging = None;
                        inner.snapshot.needs_refresh = false;
                    } else {
                        // Request one fresh active poll on reconnect while keeping cached percent.
                        inner.snapshot.needs_refresh = true;
                    }
                    notify = true;
                }
                continue;
            }
            // Battery percentage (0x21, op 0x01 reply or 0x02 unsolicited).
            if f.len() >= 14
                && f[2] == 0x08
                && f[10] == 0x21
                && (f[11] == 0x01 || f[11] == 0x02)
                && f[12] == 1
                && f[13] <= 100
            {
                let unsolicited = f[11] == 0x02;
                let changed =
                    inner.snapshot.percent != Some(f[13]) || inner.snapshot.linked != Some(true);
                inner.snapshot.percent = Some(f[13]);
                inner.snapshot.linked = Some(true);
                inner.snapshot.updated_at = Some(now);
                inner.snapshot.needs_refresh = false;
                if unsolicited {
                    inner.snapshot.passive = true;
                }
                if unsolicited && changed {
                    notify = true;
                }
                continue;
            }
            // Cable / charging (0x2A, op 0x01 reply or 0x02 unsolicited).
            if f.len() >= 14
                && f[2] == 0x08
                && f[10] == 0x2A
                && (f[11] == 0x01 || f[11] == 0x02)
                && f[12] == 1
                && f[13] <= 1
            {
                let unsolicited = f[11] == 0x02;
                let chg = f[13] == 1;
                let changed =
                    inner.snapshot.charging != Some(chg) || inner.snapshot.linked != Some(true);
                inner.snapshot.charging = Some(chg);
                inner.snapshot.linked = Some(true);
                inner.snapshot.updated_at = Some(now);
                if unsolicited {
                    inner.snapshot.passive = true;
                    inner.snapshot.needs_refresh = false;
                }
                if unsolicited && changed {
                    notify = true;
                }
            }
        }
        notify
    }

    pub(super) fn snapshot(&self) -> BarracudaSnapshot {
        self.0
            .lock()
            .map(|inner| inner.snapshot)
            .unwrap_or_default()
    }

    pub(super) fn record_poll(&self, percent: u8, charging: Option<bool>, now: Instant) {
        if let Ok(mut inner) = self.0.lock() {
            inner.snapshot.linked = Some(true);
            inner.snapshot.percent = Some(percent);
            if charging.is_some() {
                inner.snapshot.charging = charging;
            }
            inner.snapshot.updated_at = Some(now);
            inner.snapshot.needs_refresh = false;
        }
    }

    pub(super) fn clear_refresh(&self) {
        if let Ok(mut inner) = self.0.lock() {
            inner.snapshot.needs_refresh = false;
        }
    }

    #[cfg(test)]
    pub(super) fn record_link(&self, linked: bool) {
        if let Ok(mut inner) = self.0.lock() {
            inner.snapshot.linked = Some(linked);
            if !linked {
                inner.snapshot.charging = None;
                inner.snapshot.needs_refresh = false;
            }
        }
    }
}

// The status frame is the measurement. A new handle opened by the worker
// after a wake notification would miss it.
#[derive(Default)]
pub(super) struct Sc900Stream(Mutex<Option<(Instant, u8, u8)>>);

pub(super) const SC900_MAX_AGE: Duration = Duration::from_secs(15 * 60);

impl Sc900Stream {
    fn receive(&self, data: &[u8], now: Instant) -> bool {
        let Ok(mut latest) = self.0.lock() else {
            return false;
        };
        // An empty read is a normal listener timeout. Expire exactly once,
        // even when the user's polling interval is longer than the cache TTL.
        if oem::parse_sc900_pro(data).is_none() {
            return latest
                .take_if(|(at, _, _)| now.saturating_duration_since(*at) >= SC900_MAX_AGE)
                .is_some();
        }
        let changed = latest.is_none_or(|(at, level, _)| {
            level != data[1] || now.saturating_duration_since(at) >= SC900_MAX_AGE
        });
        *latest = Some((now, data[1], data[2]));
        changed
    }

    pub(super) fn latest(&self, now: Instant) -> Option<(Instant, u8, u8)> {
        self.0
            .lock()
            .ok()?
            .filter(|(at, _, _)| now.saturating_duration_since(*at) < SC900_MAX_AGE)
    }
}

// Passive Rapoo receivers push battery report 0x07 roughly every 10 s while idle.
// Caching the latest frame avoids missing it during a short active read window.
#[derive(Default)]
pub(super) struct RapooStream(Mutex<Option<(Instant, u8, u8)>>);

pub(super) const RAPOO_MAX_AGE: Duration = Duration::from_secs(15 * 60);

impl RapooStream {
    fn receive(&self, data: &[u8], now: Instant) -> bool {
        let Ok(mut latest) = self.0.lock() else {
            return false;
        };
        let Some((Some(level), _)) = oem::parse_rapoo(data, true) else {
            return latest
                .take_if(|(at, _, _)| now.saturating_duration_since(*at) >= RAPOO_MAX_AGE)
                .is_some();
        };
        let state = data[7];
        let changed = latest.is_none_or(|(at, prev_state, prev_level)| {
            prev_state != state
                || prev_level != level
                || now.saturating_duration_since(at) >= RAPOO_MAX_AGE
        });
        *latest = Some((now, state, level));
        changed
    }

    pub(super) fn latest(&self, now: Instant) -> Option<(Instant, u8, u8)> {
        self.0
            .lock()
            .ok()?
            .filter(|(at, _, _)| now.saturating_duration_since(*at) < RAPOO_MAX_AGE)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct Watchers {
    readers: HashMap<Vec<u16>, Reader>,
    open_failed: Arc<Mutex<HashSet<Vec<u16>>>>,
    stream_retry_after: Arc<Mutex<HashMap<Vec<u16>, Instant>>>,
}

pub type Notify = dyn Fn(&HidDeviceEntry) + Send + Sync;

impl Watchers {
    pub(super) fn sc900_stream(&self, device: &HidDeviceEntry) -> Option<&Sc900Stream> {
        let reader = self.readers.get(&device.path)?;
        if reader.finished.is_finished() {
            return None;
        }
        reader.sc900.as_deref()
    }

    pub(super) fn barracuda_stream(&self, device: &HidDeviceEntry) -> Option<&BarracudaStream> {
        let reader = self.readers.get(&device.path)?;
        if reader.finished.is_finished() {
            return None;
        }
        reader.barracuda.as_deref()
    }

    pub(super) fn rapoo_stream(&self, device: &HidDeviceEntry) -> Option<&RapooStream> {
        let reader = self.readers.get(&device.path)?;
        if reader.finished.is_finished() {
            return None;
        }
        reader.rapoo.as_deref()
    }

    pub fn reconcile(&mut self, inventory: Vec<HidDeviceEntry>, notify: Arc<Notify>) {
        self.readers.retain(|path, reader| {
            !reader.finished.is_finished() && inventory.iter().any(|dev| &dev.path == path)
        });
        if let Ok(mut failed) = self.open_failed.lock() {
            failed.retain(|path| inventory.iter().any(|dev| &dev.path == path));
        }
        let now = Instant::now();
        if let Ok(mut retries) = self.stream_retry_after.lock() {
            retries.retain(|path, _| inventory.iter().any(|dev| &dev.path == path));
        }
        for device in inventory {
            if self.readers.contains_key(&device.path)
                || self
                    .open_failed
                    .lock()
                    .is_ok_and(|failed| failed.contains(&device.path))
                || self
                    .stream_retry_after
                    .lock()
                    .is_ok_and(|retries| retries.get(&device.path).is_some_and(|&at| now < at))
            {
                continue;
            }
            let path = device.path.clone();
            let stop = Arc::new(AtomicBool::new(false));
            let running = Arc::clone(&stop);
            let notify = Arc::clone(&notify);
            let failed_set = Arc::clone(&self.open_failed);
            let retry_map = Arc::clone(&self.stream_retry_after);
            let sc900 = oem::sc900_receiver(&device).then(|| Arc::new(Sc900Stream::default()));
            let stream = sc900.clone();
            let barracuda = super::razer::is_barracuda_x_2022(&device)
                .then(|| Arc::new(BarracudaStream::new(device.pid)));
            let b_stream = barracuda.clone();
            let rapoo = oem::rapoo_receiver(&device).then(|| Arc::new(RapooStream::default()));
            let r_stream = rapoo.clone();
            let Ok(finished) = thread::Builder::new()
                .name("battray-hid-events".into())
                .spawn(move || {
                    let Some(handle) = HidHandle::open_read(&device.path, true) else {
                        if stream.is_none() && b_stream.is_none() && r_stream.is_none() {
                            if let Ok(mut failed) = failed_set.lock() {
                                failed.insert(device.path);
                            }
                        } else if let Ok(mut retries) = retry_map.lock() {
                            retries.insert(device.path, Instant::now() + Duration::from_secs(60));
                        }
                        return;
                    };
                    let mut report = vec![0; usize::from(device.input_len)];
                    if let Some(receiver) = &stream {
                        report[0] = 9;
                        if handle.get_input_report(&mut report)
                            && receiver.receive(&report, Instant::now())
                            && !running.load(Ordering::Relaxed)
                        {
                            notify(&device);
                        }
                    }
                    let mut last_event = None;
                    while !running.load(Ordering::Relaxed) {
                        let Some(len) = handle.read_event(&mut report, 1250) else {
                            break;
                        };
                        if let Some(receiver) = &stream {
                            if receiver.receive(&report[..len], Instant::now())
                                && !running.load(Ordering::Relaxed)
                            {
                                notify(&device);
                            }
                            continue;
                        }
                        if let Some(receiver) = &b_stream {
                            if receiver.receive(&report[..len], Instant::now())
                                && !running.load(Ordering::Relaxed)
                            {
                                notify(&device);
                            }
                            continue;
                        }
                        if let Some(receiver) = &r_stream {
                            if receiver.receive(&report[..len], Instant::now())
                                && !running.load(Ordering::Relaxed)
                            {
                                notify(&device);
                            }
                            continue;
                        }
                        let Some(status) = status_event(&device, &report[..len]) else {
                            continue;
                        };
                        let now = Instant::now();
                        let changed = last_event.is_none_or(|(before, time)| {
                            before != status || now.duration_since(time) >= Duration::from_secs(20)
                        });
                        last_event = Some((status, now));
                        if changed && !running.load(Ordering::Relaxed) {
                            notify(&device);
                        }
                    }
                })
            else {
                continue;
            };
            self.readers.insert(
                path,
                Reader {
                    stop,
                    finished,
                    sc900,
                    barracuda,
                    rapoo,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sc900_silent_scans_keep_a_reading_without_renewing_it() {
        let stream = Sc900Stream::default();
        let now = Instant::now();
        let mut frame = [0; 33];
        frame[..3].copy_from_slice(&[9, 0x4D, 0x30]);
        assert!(stream.receive(&frame, now));
        for secs in [3, 6, 9, 180, 540, 899] {
            let t = now + Duration::from_secs(secs);
            assert!(!stream.receive(&[], t));
            assert!(!stream.receive(&[9, 0xC8, 0x36], t));
            assert_eq!(stream.latest(t), Some((now, 77, 0x30)));
        }
        let expired = now + SC900_MAX_AGE;
        assert_eq!(stream.latest(expired), None);
        assert!(stream.receive(&[], expired));
        assert!(!stream.receive(&[], expired));
        assert!(stream.receive(&frame, expired));
        frame[2] = 0x36;
        assert!(!stream.receive(&frame, expired + Duration::from_secs(1)));
        frame[1] = 76;
        assert!(stream.receive(&frame, expired + Duration::from_secs(2)));
    }

    #[test]
    fn sc900_listener_feeds_refresh_and_is_dropped_on_removal() {
        let mut entry = HidDeviceEntry {
            path: vec![9, 0],
            path_str: "mi_03".into(),
            vid: 0x093A,
            pid: 0x522C,
            usage_page: 0xFF05,
            usage: 1,
            input_len: 33,
            output_len: 33,
            feature_len: 9,
            product: "SC900PRO".into(),
            container_id: Some("receiver".into()),
        };
        assert!(supported(&entry));
        entry.pid = 0x622C;
        assert!(!supported(&entry));
        entry.pid = 0x522C;
        entry.product = "other".into();
        assert!(!supported(&entry));
        entry.product = "SC900PRO".into();
        let mut watchers = Watchers::default();
        let stream = Arc::new(Sc900Stream::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let finished = thread::spawn(move || {
            let _ = rx.recv();
        });
        watchers.readers.insert(
            entry.path.clone(),
            Reader {
                stop: Arc::clone(&stop),
                finished,
                sc900: Some(Arc::clone(&stream)),
                barracuda: None,
                rapoo: None,
            },
        );
        let hid = std::slice::from_ref(&entry);
        assert!(oem::poll(hid, &watchers, false).is_empty());
        let mut frame = [0; 33];
        frame[..3].copy_from_slice(&[9, 0x4D, 0x30]);
        let at = Instant::now();
        assert!(stream.receive(&frame, at));
        for _ in 0..3 {
            let (devices, report) = crate::diagnostics::capture(|| {
                crate::diagnostics::inventory(hid);
                crate::diagnostics::probe("OEM", || oem::poll(hid, &watchers, false))
            });
            assert_eq!(devices.len(), 1);
            assert_eq!(devices[0].last_seen, at);
            assert_eq!(devices[0].percent, Some(77));
            let summary = report.summary();
            assert!(summary.contains("background listener"));
            assert!(summary.contains("SC900 Pro input=09 4D 30 age="));
            assert!(summary.contains("writes=0"));
        }
        watchers.reconcile(vec![], Arc::new(|_| {}));
        assert!(stop.load(Ordering::Relaxed));
        assert!(watchers.sc900_stream(&entry).is_none());
        drop(tx);
    }

    #[test]
    fn raigor_only_signals_on_radio_events() {
        let entry = HidDeviceEntry {
            path: Vec::new(),
            path_str: String::new(),
            vid: 0x1EA7,
            pid: 0x66,
            usage_page: 0xFFB5,
            usage: 1,
            input_len: 8,
            output_len: 8,
            feature_len: 0,
            product: String::new(),
            container_id: None,
        };
        assert!(supported(&entry));
        assert_eq!(
            status_event(&entry, &[0xB5, 0x05, 0x94, 4, 0, 0, 45, 0]),
            None
        );
        assert_eq!(
            status_event(&entry, &[0xB5, 0x67, 0, 0, 0, 0, 8, 45]),
            Some((8, 45))
        );
    }

    #[test]
    fn logitech_signals_on_hidpp_wake_and_sleep_events_only() {
        let rx = HidDeviceEntry {
            path: Vec::new(),
            path_str: String::new(),
            vid: 0x046D,
            pid: 0xC547,
            usage_page: 0xFF00,
            usage: 1,
            input_len: 20,
            output_len: 20,
            feature_len: 0,
            product: "LIGHTSPEED Receiver".into(),
            container_id: None,
        };
        assert!(supported(&rx));

        // 0x41 device connection: wake (flags & 0x40 == 0) and sleep (flags & 0x40 == 0x40).
        let mut wake_pkt = [0u8; 20];
        wake_pkt[..5].copy_from_slice(&[0x10, 0x01, 0x41, 0x04, 0x02]);
        assert_eq!(status_event(&rx, &wake_pkt), Some((1, 0)));
        wake_pkt[4] = 0x42;
        assert_eq!(status_event(&rx, &wake_pkt), Some((1, 0x40)));

        // 0x1D4B WirelessDeviceStatus reconnection broadcast (sw_id == 0).
        let mut recon = [0u8; 20];
        recon[..7].copy_from_slice(&[0x11, 0x01, 0x04, 0x00, 0x01, 0x01, 0x01]);
        assert_eq!(status_event(&rx, &recon), Some((1, 1)));

        // Normal poll reply (sw_id != 0) must NOT trigger a wake event.
        recon[3] = 0x05;
        assert_eq!(status_event(&rx, &recon), None);
    }

    #[test]
    fn barracuda_stream_tracks_passive_events_replies_and_splits() {
        let stream = BarracudaStream::new(super::super::razer::BARRACUDA_X_2022_MACRONIX);
        let t0 = Instant::now();

        // Unsolicited battery 57% (0x39).
        let batt = [
            0x01, 0x80, 14, 0x50, 0x49, 0x08, 0x01, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x21, 0x02,
            0x01, 0x39,
        ];
        assert!(stream.receive(&batt, t0));
        assert!(!stream.receive(&batt, t0 + Duration::from_secs(1)));
        let s = stream.snapshot();
        assert_eq!(s.linked, Some(true));
        assert_eq!(s.percent, Some(57));
        assert_eq!(s.charging, None);
        assert_eq!(s.updated_at, Some(t0 + Duration::from_secs(1)));

        // Active poll reply (op 0x01) updates value without notifying.
        let mut batt_reply = batt;
        batt_reply[14] = 0x01;
        batt_reply[16] = 0x3A;
        assert!(!stream.receive(&batt_reply, t0 + Duration::from_secs(2)));
        assert_eq!(stream.snapshot().percent, Some(58));

        // Cable plugged (0x2A, op 0x02, val 0x01) -> notify, then split cable unplugged -> notify.
        let cable_on = [
            0x01, 0x80, 14, 0x50, 0x49, 0x08, 0x02, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x2A, 0x02,
            0x01, 0x01,
        ];
        assert!(stream.receive(&cable_on, t0 + Duration::from_secs(3)));
        assert_eq!(stream.snapshot().charging, Some(true));

        let cable_off_raw = [
            0x50, 0x49, 0x08, 0x03, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x2A, 0x02, 0x01, 0x00,
        ];
        let mut r1 = vec![0x01, 0x80, 6];
        r1.extend_from_slice(&cable_off_raw[..6]);
        let mut r2 = vec![0x01, 0x80, 8];
        r2.extend_from_slice(&cable_off_raw[6..]);
        assert!(!stream.receive(&r1, t0 + Duration::from_secs(4)));
        assert!(stream.receive(&r2, t0 + Duration::from_secs(4)));
        assert_eq!(stream.snapshot().charging, Some(false));

        // Disconnect clears charging while retaining percent; reconnect requests a refresh.
        let disc = [
            0x01, 0x80, 14, 0x50, 0x49, 0x08, 0x04, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x20, 0x02,
            0x01, 0x00,
        ];
        assert!(stream.receive(&disc, t0 + Duration::from_secs(5)));
        let sd = stream.snapshot();
        assert_eq!(sd.linked, Some(false));
        assert_eq!(sd.percent, Some(58));
        assert_eq!(sd.charging, None);
        assert!(!sd.needs_refresh);

        let mut recon = disc;
        recon[16] = 0x01;
        assert!(stream.receive(&recon, t0 + Duration::from_secs(6)));
        let sr = stream.snapshot();
        assert_eq!(sr.linked, Some(true));
        assert_eq!(sr.percent, Some(58));
        assert!(sr.needs_refresh);
        assert!(sr.passive);
        stream.clear_refresh();
        assert!(!stream.snapshot().needs_refresh);
        stream.record_link(false);
        assert_eq!(stream.snapshot().linked, Some(false));
    }

    #[test]
    fn barracuda_stream_handles_captured_0552_passive_sequence() {
        let stream = BarracudaStream::new(super::super::razer::BARRACUDA_X_2022_MACRONIX);
        let t0 = Instant::now();

        // Exact sequence captured from live 1532:0552 hardware:
        // 1) 2A 02 01 01 (cable plugged arrives BEFORE battery)
        let cable_on = [
            0x01, 0x80, 0x0E, 0x50, 0x49, 0x08, 0xE2, 0x75, 0xC9, 0x1F, 0x00, 0x04, 0x00, 0x2A,
            0x02, 0x01, 0x01,
        ];
        assert!(stream.receive(&cable_on, t0));
        let s1 = stream.snapshot();
        assert_eq!(s1.linked, Some(true));
        assert_eq!(s1.percent, None);
        assert_eq!(s1.charging, Some(true));
        assert!(s1.passive);
        assert!(!s1.needs_refresh);

        // 2) 21 02 01 39 (battery 57%)
        let batt_57 = [
            0x01, 0x80, 0x0E, 0x50, 0x49, 0x08, 0xE3, 0x9D, 0xCC, 0x1F, 0x00, 0x04, 0x00, 0x21,
            0x02, 0x01, 0x39,
        ];
        assert!(stream.receive(&batt_57, t0 + Duration::from_millis(120)));
        let s2 = stream.snapshot();
        assert_eq!(s2.percent, Some(57));
        assert_eq!(s2.charging, Some(true));
        assert!(s2.passive);

        // 3) Duplicate 2A 02 01 01 should not re-notify.
        let cable_on_dup = [
            0x01, 0x80, 0x0E, 0x50, 0x49, 0x08, 0xE4, 0x9D, 0xCC, 0x1F, 0x00, 0x04, 0x00, 0x2A,
            0x02, 0x01, 0x01,
        ];
        assert!(!stream.receive(&cable_on_dup, t0 + Duration::from_millis(200)));

        // 4) Unplug 2A 02 01 00 notifies and preserves percent & passive flag.
        let cable_off = [
            0x01, 0x80, 0x0E, 0x50, 0x49, 0x08, 0xE5, 0x9D, 0xCC, 0x1F, 0x00, 0x04, 0x00, 0x2A,
            0x02, 0x01, 0x00,
        ];
        assert!(stream.receive(&cable_off, t0 + Duration::from_secs(1)));
        let s4 = stream.snapshot();
        assert_eq!(s4.linked, Some(true));
        assert_eq!(s4.percent, Some(57));
        assert_eq!(s4.charging, Some(false));
        assert!(s4.passive);
        assert!(!s4.needs_refresh);

        // 5) Disconnect 20 02 01 00 clears charging, keeps percent.
        let disc = [
            0x01, 0x80, 0x0E, 0x50, 0x49, 0x08, 0xE6, 0x9D, 0xCC, 0x1F, 0x00, 0x04, 0x00, 0x20,
            0x02, 0x01, 0x00,
        ];
        assert!(stream.receive(&disc, t0 + Duration::from_secs(2)));
        let s5 = stream.snapshot();
        assert_eq!(s5.linked, Some(false));
        assert_eq!(s5.percent, Some(57));
        assert_eq!(s5.charging, None);

        // 6) Reconnect 20 02 01 01 sets linked=true and needs_refresh=true.
        let mut recon = disc;
        recon[16] = 0x01;
        assert!(stream.receive(&recon, t0 + Duration::from_secs(3)));
        let s6 = stream.snapshot();
        assert_eq!(s6.linked, Some(true));
        assert_eq!(s6.percent, Some(57));
        assert!(s6.needs_refresh);
    }

    #[test]
    fn rapoo_stream_caches_and_expires_passive_reports() {
        let stream = RapooStream::default();
        let now = Instant::now();
        let frame = [
            0x07, 0x10, 0x02, 0x80, 0x0C, 0x80, 0x0C, 0x01, 0x64, 0x00, 0x03, 0x01, 0x00, 0x13,
            0x46, 0x11, 0x00, 0x01, 0xAD,
        ];
        let refreshed = now + Duration::from_secs(10);
        assert!(stream.receive(&frame, now));
        assert!(!stream.receive(&frame, refreshed));
        assert_eq!(
            stream.latest(now + Duration::from_secs(300)),
            Some((refreshed, 1, 100))
        );
        let expired = refreshed + RAPOO_MAX_AGE;
        assert_eq!(stream.latest(expired), None);
        assert!(stream.receive(&[], expired));
        assert!(!stream.receive(&[], expired));
        assert!(stream.receive(&frame, expired));
    }
}
