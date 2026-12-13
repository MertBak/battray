pub mod asus;
pub mod bluetooth;
pub mod compx;
pub mod controllers;
pub mod corsair;
pub mod hyperx;
pub mod logitech;
pub mod razer;
pub mod sony;
pub mod steelseries;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::hid_util::enumerate_hid_devices;
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

/// Normalize a device name so wired USB and 2.4 GHz wireless dongle interfaces of the
/// same physical hardware (e.g. Razer Viper V3 Pro `00C0` + `00C1`) merge cleanly into one card.
fn normalize_device_name(name: &str) -> String {
    let mut s = name.trim().to_ascii_lowercase();
    for suffix in [
        " hyperpolling wireless dongle",
        " wireless dongle",
        " wireless receiver",
        " 4k dongle",
        " 8k dongle",
        " dongle",
        " receiver",
        " (wired)",
        " (wireless)",
        " (2.4g)",
        " 2.4g",
        " wired",
        " usb",
    ] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim().to_string();
        }
    }
    s
}

fn device_priority(d: &DeviceBattery) -> (u8, u8, u8, u8) {
    let awake = u8::from(!d.is_sleeping());
    let active_charge = u8::from(matches!(
        d.status,
        ChargeStatus::Charging | ChargeStatus::Full
    ));
    let has_pct = u8::from(d.percent.is_some());
    let wired = u8::from(d.connection == ConnectionType::Usb);
    (awake, active_charge, has_pct, wired)
}

/// Merge duplicate physical devices (e.g. wireless dongle in Sleep + same mouse plugged in via USB Charging).
fn deduplicate_physical_devices(devices: Vec<DeviceBattery>) -> Vec<DeviceBattery> {
    let mut best_by_key: HashMap<(DeviceKind, String), DeviceBattery> = HashMap::new();
    for dev in devices {
        let key = (dev.kind, normalize_device_name(&dev.name));
        match best_by_key.get_mut(&key) {
            Some(existing) => {
                if device_priority(&dev) > device_priority(existing) {
                    // Carry over known percentage if the higher-priority entry temporarily lacks one
                    let mut winner = dev;
                    if winner.percent.is_none() {
                        winner.percent = existing.percent;
                    }
                    *existing = winner;
                } else if existing.percent.is_none() && dev.percent.is_some() {
                    existing.percent = dev.percent;
                }
            }
            None => {
                best_by_key.insert(key, dev);
            }
        }
    }
    best_by_key.into_values().collect()
}

/// Estimate remaining battery minutes from `(elapsed_secs, percent)` discharge samples.
pub(crate) fn estimate_remaining_minutes(samples: &[(u64, u8)]) -> Option<u32> {
    let &(t0, p0) = samples.first()?;
    let &(t1, p1) = samples.last()?;
    if samples.len() < 2 {
        return None;
    }
    let elapsed_secs = t1.saturating_sub(t0);
    let drop = p0.saturating_sub(p1);
    if elapsed_secs < 300 || drop < 2 {
        return None;
    }
    let mins = ((p1 as f64) * (elapsed_secs as f64 / 60.0) / (drop as f64)).round() as u32;
    (5..=18_000).contains(&mins).then_some(mins)
}

/// Stateful poller that merges all providers, deduplicates by ContainerId and physical device identity,
/// preserves last known battery percentage for temporarily sleeping wireless devices, and tracks ETA.
pub struct DevicePoller {
    last_known: HashMap<(DeviceKind, String), DeviceBattery>,
    discharge_history: HashMap<(DeviceKind, String), Vec<(Instant, u8)>>,
}

impl DevicePoller {
    pub fn new() -> Self {
        Self {
            last_known: HashMap::new(),
            discharge_history: HashMap::new(),
        }
    }

    pub fn poll_all(&mut self) -> Vec<DeviceBattery> {
        let hid_devices = enumerate_hid_devices();

        let mut devices = Vec::new();
        // Specific HID hardware providers first (richer telemetry: charging state, DualSense BT report, etc.)
        devices.extend(razer::poll_razer(&hid_devices));
        devices.extend(asus::poll_asus(&hid_devices));
        devices.extend(compx::poll_compx(&hid_devices));
        devices.extend(steelseries::poll_steelseries(&hid_devices));
        devices.extend(corsair::poll_corsair(&hid_devices));
        devices.extend(hyperx::poll_hyperx(&hid_devices));
        devices.extend(sony::poll_sony(&hid_devices));
        devices.extend(logitech::poll_logitech(&hid_devices));

        let hid_containers: HashSet<String> = devices
            .iter()
            .filter_map(|d| d.container_id.as_ref().map(|c| c.to_ascii_lowercase()))
            .collect();

        // General Bluetooth PnP + BLE GATT devices, skipping duplicates already handled by HID (e.g. DualSense)
        for bt in bluetooth::poll_bluetooth() {
            let dup_container = bt
                .container_id
                .as_ref()
                .map(|c| hid_containers.contains(&c.to_ascii_lowercase()))
                .unwrap_or(false);
            if dup_container {
                if let Some(bt_pct) = bt.percent
                    && let Some(existing) = devices.iter_mut().find(|d| {
                        d.container_id.as_deref().map(|x| x.to_ascii_lowercase())
                            == bt.container_id.as_deref().map(|x| x.to_ascii_lowercase())
                    })
                    && existing.percent.is_none()
                {
                    existing.percent = Some(bt_pct);
                }
                continue;
            }
            devices.push(bt);
        }

        // Xbox 2.4 GHz / wired via XInput (skip if BLE GATT already reported an Xbox controller with 1% accuracy)
        let has_bt_xbox = devices.iter().any(|d| {
            d.kind == DeviceKind::Gamepad
                && d.connection == ConnectionType::Bluetooth
                && d.percent.is_some()
                && d.name.to_ascii_lowercase().contains("xbox")
        });
        devices.extend(controllers::poll_controllers(&hid_devices, has_bt_xbox));

        // Deduplicate wired USB + 2.4 GHz wireless dongle pairs belonging to the same physical device
        devices = deduplicate_physical_devices(devices);

        // Apply sleeping cache retention & ETA tracking keyed by physical device
        let now = Instant::now();
        for dev in &mut devices {
            let key = (dev.kind, normalize_device_name(&dev.name));
            if dev.percent.is_some() {
                self.last_known.insert(key.clone(), dev.clone());
            } else if dev.status == ChargeStatus::Sleeping
                && let Some(prev) = self.last_known.get(&key)
                && prev.last_seen.elapsed() < Duration::from_secs(6 * 3600)
            {
                dev.percent = prev.percent;
            }

            if dev.status == ChargeStatus::Discharging
                && let Some(pct) = dev.percent
            {
                let hist = self.discharge_history.entry(key).or_default();
                if hist.last().is_some_and(|&(_, prev_pct)| pct > prev_pct) {
                    hist.clear();
                }
                let should_push = hist.last().is_none_or(|&(last_t, last_pct)| {
                    pct != last_pct || now.duration_since(last_t) >= Duration::from_secs(60)
                });
                if should_push {
                    hist.push((now, pct));
                }
                hist.retain(|&(t, _)| now.duration_since(t) <= Duration::from_secs(4 * 3600));
                if hist.len() > 32 {
                    let excess = hist.len() - 32;
                    hist.drain(0..excess);
                }
                if let Some(&(t0, _)) = hist.first() {
                    let pairs: Vec<(u64, u8)> = hist
                        .iter()
                        .map(|&(t, p)| (t.duration_since(t0).as_secs(), p))
                        .collect();
                    dev.eta_minutes = estimate_remaining_minutes(&pairs);
                }
            } else {
                if matches!(dev.status, ChargeStatus::Charging | ChargeStatus::Full) {
                    self.discharge_history.remove(&key);
                }
                dev.eta_minutes = None;
            }
        }

        // Sort deterministically: Mouse -> Headset -> Gamepad -> Keyboard -> Speaker -> Phone -> Bluetooth, then by name
        devices.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.cmp(&b.name)));
        devices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn deduplicates_wired_charging_and_sleeping_dongle() {
        let dongle = DeviceBattery {
            id: "razer:00c1".into(),
            name: "Razer Viper V3 Pro".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: None,
            status: ChargeStatus::Sleeping,
            container_id: None,
            eta_minutes: None,
            last_seen: Instant::now(),
        };
        let usb = DeviceBattery {
            id: "razer:00c0".into(),
            name: "Razer Viper V3 Pro".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Usb,
            percent: Some(6),
            status: ChargeStatus::Charging,
            container_id: None,
            eta_minutes: None,
            last_seen: Instant::now(),
        };
        let merged = deduplicate_physical_devices(vec![dongle, usb]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].connection, ConnectionType::Usb);
        assert_eq!(merged[0].status, ChargeStatus::Charging);
        assert_eq!(merged[0].percent, Some(6));
    }

    #[test]
    fn normalizes_dongle_suffixes() {
        assert_eq!(
            normalize_device_name("Razer Viper V2 Pro Wireless Dongle"),
            normalize_device_name("Razer Viper V2 Pro")
        );
    }

    #[test]
    fn estimates_remaining_discharge_minutes() {
        // Too short (< 300s) -> None
        assert_eq!(estimate_remaining_minutes(&[(0, 80), (120, 78)]), None);
        // Drop < 2% -> None
        assert_eq!(estimate_remaining_minutes(&[(0, 80), (600, 79)]), None);
        // 4% drop in 60 min with 76% remaining -> ~1140 min (19h)
        assert_eq!(
            estimate_remaining_minutes(&[(0, 80), (3600, 76)]),
            Some(1140)
        );
    }
}
