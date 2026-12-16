pub mod asus;
pub mod bluetooth;
pub mod community;
pub mod compx;
pub mod controllers;
pub mod corsair;
pub mod hyperx;
pub mod logitech;
pub mod power;
pub mod razer;
pub mod sony;
pub mod steelseries;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::hid_util::enumerate_hid_devices;
use crate::history::{BatteryHistory, DeviceStats};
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

fn apply_sleep_cache(
    dev: &mut DeviceBattery,
    last_known: &mut HashMap<(DeviceKind, String), DeviceBattery>,
    history: &BatteryHistory,
    history_key: &str,
    now_unix: u64,
) {
    let key = (dev.kind, normalize_device_name(&dev.name));
    if dev.percent.is_some() {
        last_known.insert(key, dev.clone());
    } else if matches!(dev.status, ChargeStatus::Sleeping | ChargeStatus::Unknown) {
        if let Some(prev) = last_known.get(&key)
            && prev.last_seen.elapsed() < Duration::from_secs(24 * 3600)
            && prev.percent.is_some()
        {
            dev.percent = prev.percent;
        } else if let Some(pct) = history.last_known_percent(history_key, now_unix, 24 * 3600) {
            dev.percent = Some(pct);
        }
    }
}

/// Stateful poller that merges all providers, deduplicates by ContainerId and physical device identity,
/// preserves last known battery percentage for temporarily sleeping wireless devices, and tracks persistent ETA.
pub struct DevicePoller {
    last_known: HashMap<(DeviceKind, String), DeviceBattery>,
    last_stats: HashMap<String, DeviceStats>,
    history: BatteryHistory,
}

impl DevicePoller {
    pub fn new() -> Self {
        Self {
            last_known: HashMap::new(),
            last_stats: HashMap::new(),
            history: BatteryHistory::load(),
        }
    }

    pub fn new_ephemeral() -> Self {
        Self {
            last_known: HashMap::new(),
            last_stats: HashMap::new(),
            history: BatteryHistory::ephemeral(),
        }
    }

    pub fn latest_stats(&self) -> HashMap<String, DeviceStats> {
        self.last_stats.clone()
    }

    pub fn flush_history(&mut self) {
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.history.save_if_needed(now_unix, true);
    }

    pub fn poll_all(&mut self) -> Vec<DeviceBattery> {
        self.poll_all_with_options(false)
    }

    pub fn poll_all_with_options(&mut self, include_system_power: bool) -> Vec<DeviceBattery> {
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
        devices.extend(community::poll_community(&hid_devices));
        if include_system_power {
            devices.extend(power::poll_power(&hid_devices));
        }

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

        // Apply sleeping cache retention & persistent ETA/sparkline tracking keyed by physical device
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.last_stats.clear();
        for dev in &mut devices {
            let key = (dev.kind, normalize_device_name(&dev.name));
            let history_key = format!("{:?}:{}", key.0, key.1);
            apply_sleep_cache(
                dev,
                &mut self.last_known,
                &self.history,
                &history_key,
                now_unix,
            );

            let (eta, since_charge, sparkline) = self.history.record_and_compute(
                &history_key,
                dev.kind,
                &dev.name,
                now_unix,
                dev.percent,
                dev.status,
            );
            dev.eta_minutes = eta;
            dev.since_charge_mins = since_charge;
            dev.history_points = sparkline;
            self.last_stats.insert(
                dev.id.clone(),
                self.history
                    .stats_for(&history_key, dev.kind, &dev.name, now_unix),
            );
        }
        self.history.save_if_needed(now_unix, false);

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
            since_charge_mins: None,
            history_points: Vec::new(),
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
            since_charge_mins: None,
            history_points: Vec::new(),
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
    fn sleep_cache_restores_from_memory_and_cold_history() {
        let mut hist = BatteryHistory::ephemeral();
        let mut last_known = HashMap::new();
        let hkey = "Mouse:razer viper v3 pro";

        // 1. Cold-start fallback from persistent BatteryHistory
        hist.record_and_compute(
            hkey,
            DeviceKind::Mouse,
            "Razer Viper V3 Pro",
            10_000,
            Some(67),
            ChargeStatus::Discharging,
        );
        let mut sleeping = DeviceBattery {
            id: "razer:00c1".into(),
            name: "Razer Viper V3 Pro".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: None,
            status: ChargeStatus::Sleeping,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        apply_sleep_cache(&mut sleeping, &mut last_known, &hist, hkey, 10_600);
        assert_eq!(sleeping.percent, Some(67));

        // 2. In-memory cache update & retention
        let mut awake = DeviceBattery {
            percent: Some(52),
            status: ChargeStatus::Discharging,
            ..sleeping.clone()
        };
        apply_sleep_cache(&mut awake, &mut last_known, &hist, hkey, 11_000);
        let mut sleeping2 = DeviceBattery {
            percent: None,
            status: ChargeStatus::Sleeping,
            ..awake
        };
        apply_sleep_cache(&mut sleeping2, &mut last_known, &hist, hkey, 11_200);
        assert_eq!(sleeping2.percent, Some(52));
    }
}
