use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};

pub fn supported(entry: &HidDeviceEntry) -> bool {
    match (
        entry.vid,
        entry.pid,
        entry.usage_page,
        entry.usage,
        entry.input_len,
    ) {
        (0x1EA7, 0x0064 | 0x0066, 0xFFB5, 1, 8) => entry.output_len == 8,
        (0x24AE, 0x1414 | 0x1417, 0xFF00, 2, 13 | 16 | 19) => entry.output_len == entry.input_len,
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
        (0x24AE, [7, mode, _, _, _, _, _, state @ 1..=2, level @ 0..=100, ..])
            if (mode & 0x0F) == 0 =>
        {
            Some((*state, *level))
        }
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
}

type Notify = dyn Fn(&HidDeviceEntry) + Send + Sync;

impl Watchers {
    pub fn reconcile(&mut self, inventory: Vec<HidDeviceEntry>, notify: Arc<Notify>) {
        self.readers.retain(|path, reader| {
            !reader.finished.is_finished() && inventory.iter().any(|dev| &dev.path == path)
        });
        if let Ok(mut failed) = self.open_failed.lock() {
            failed.retain(|path| inventory.iter().any(|dev| &dev.path == path));
        }
        for device in inventory {
            if self.readers.contains_key(&device.path)
                || self
                    .open_failed
                    .lock()
                    .is_ok_and(|failed| failed.contains(&device.path))
            {
                continue;
            }
            let path = device.path.clone();
            let stop = Arc::new(AtomicBool::new(false));
            let running = Arc::clone(&stop);
            let notify = Arc::clone(&notify);
            let failed_set = Arc::clone(&self.open_failed);
            let Ok(finished) = thread::Builder::new()
                .name("battray-hid-events".into())
                .spawn(move || {
                    let Some(handle) = HidHandle::open_read(&device.path, true) else {
                        if let Ok(mut failed) = failed_set.lock() {
                            failed.insert(device.path);
                        }
                        return;
                    };
                    let mut report = vec![0; usize::from(device.input_len)];
                    let mut last_event = None;
                    while !running.load(Ordering::Relaxed) {
                        let Some(len) = handle.read_event(&mut report, 1250) else {
                            break;
                        };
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
            self.readers.insert(path, Reader { stop, finished });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
