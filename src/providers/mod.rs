pub mod asus;
pub mod bluetooth;
pub mod community;
pub mod compx;
pub mod controllers;
pub mod corsair;
pub mod galaxy_buds;
pub mod hyperx;
pub mod logitech;
pub mod meetion;
mod nothing_ear;
pub mod oem;
pub mod phone_link;
pub mod power;
pub mod razer;
mod rfcomm;
pub mod sonix;
pub mod sony;
mod sony_headphones;
pub mod standard_hid;
pub mod steelseries;
pub mod vendor_gamepads;
pub mod wake_events;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::diagnostics;
use crate::hid_util::{enumerate_hid_devices, physical_id_hash};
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
    let awake = u8::from(!d.is_inactive());
    let active_charge = u8::from(matches!(
        d.status,
        ChargeStatus::Charging | ChargeStatus::Full
    ));
    let has_pct = u8::from(d.percent.is_some());
    let wired = u8::from(d.connection == ConnectionType::Usb);
    (awake, active_charge, has_pct, wired)
}

fn merge_readings(mut first: DeviceBattery, mut second: DeviceBattery) -> DeviceBattery {
    let id = first.id.clone();
    if device_priority(&second) > device_priority(&first) {
        std::mem::swap(&mut first, &mut second);
    }
    first.id = id;
    first.percent = first.percent.or(second.percent);
    first.battery_parts = first.battery_parts.or(second.battery_parts);
    first
}

fn deduplicate_physical_devices(
    devices: Vec<DeviceBattery>,
    aliases: &mut HashMap<String, String>,
) -> Vec<DeviceBattery> {
    let mut by_model: HashMap<(DeviceKind, String), Vec<DeviceBattery>> = HashMap::new();
    let mut by_id: HashMap<String, DeviceBattery> = HashMap::new();
    for dev in devices {
        if let Some(same) = by_id.get_mut(&dev.id) {
            *same = merge_readings(same.clone(), dev);
        } else {
            by_id.insert(dev.id.clone(), dev);
        }
    }
    for dev in by_id.into_values() {
        let group = by_model
            .entry((dev.kind, normalize_device_name(&dev.name)))
            .or_default();
        if let Some(same) = group.iter_mut().find(|known| {
            known.id == dev.id
                || (known.container_id.is_some()
                    && known.container_id == dev.container_id
                    && known.connection != dev.connection
                    && !known.id.starts_with("logitech:")
                    && !dev.id.starts_with("logitech:"))
        }) {
            *same = merge_readings(same.clone(), dev);
        } else {
            group.push(dev);
        }
    }

    let present: HashSet<_> = by_model.values().flatten().map(|d| d.id.clone()).collect();
    let mut result = Vec::new();
    for group in by_model.into_values() {
        if group.len() == 2 {
            let radio = group
                .iter()
                .position(|dev| dev.connection == ConnectionType::Wireless24G && dev.is_sleeping());
            let usb = group.iter().position(|dev| {
                dev.connection == ConnectionType::Usb
                    && matches!(dev.status, ChargeStatus::Charging | ChargeStatus::Full)
            });
            if let (Some(radio), Some(usb)) = (radio, usb) {
                let (radio, usb) = (group[radio].clone(), group[usb].clone());
                // Different Windows containers identify separate peripherals.
                // Older providers without a container can still report one dormant receiver
                // alongside its same-model charging interface.
                if radio.container_id.is_none() && usb.container_id.is_none() {
                    // Each remembered receiver can represent at most one wired device.
                    aliases.retain(|wired, receiver| wired == &usb.id || receiver != &radio.id);
                    aliases.insert(usb.id.clone(), radio.id.clone());
                    result.push(merge_readings(radio, usb));
                    continue;
                }
            }
        }
        // If both transports report active devices separately, their identities remain distinct.
        for mut dev in group {
            if let Some(alias) = aliases.get(&dev.id) {
                if present.contains(alias) {
                    aliases.remove(&dev.id);
                } else {
                    dev.id.clone_from(alias);
                }
            }
            result.push(dev);
        }
    }
    result
}

fn apply_sleep_cache(
    dev: &mut DeviceBattery,
    last_known: &mut HashMap<String, DeviceBattery>,
    history: &BatteryHistory,
    history_key: &str,
    now_unix: u64,
) {
    let key = dev.id.clone();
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

fn assign_physical_ids(devices: &mut [DeviceBattery]) -> Vec<(String, String)> {
    let mut legacy_ids = Vec::new();
    for dev in devices {
        let id = if let Some((legacy, instance)) = dev.id.split_once('@') {
            let id = if legacy.starts_with("logitech:") {
                let slot = legacy.rsplit(':').next().unwrap_or(legacy);
                format!("hid:{instance}:{slot}")
            } else {
                format!("hid:{instance}")
            };
            legacy_ids.push((legacy.to_string(), id.clone()));
            id
        } else if let Some(container) = &dev.container_id
            && dev.id.starts_with("bt:")
        {
            let id = format!("hid:{:016x}", physical_id_hash(container));
            legacy_ids.push((dev.id.clone(), id.clone()));
            id
        } else {
            continue;
        };
        dev.id = id;
    }
    legacy_ids.sort_unstable();
    legacy_ids.dedup();
    legacy_ids
}

pub(crate) fn paused_hid(blocked: &HashSet<&str>, key: &str) -> bool {
    if blocked.is_empty() {
        return false;
    }
    let id = format!("hid:{:016x}", physical_id_hash(key));
    blocked.contains(id.as_str())
        || blocked.contains(format!("{id}:255").as_str())
        || blocked.contains(format!("{id}:hs").as_str())
}

fn paused_placeholder(id: &str, name: &str) -> DeviceBattery {
    DeviceBattery {
        id: id.into(),
        name: name.into(),
        kind: DeviceKind::Bluetooth,
        connection: ConnectionType::Internal,
        percent: None,
        status: ChargeStatus::Paused,
        container_id: None,
        eta_minutes: None,
        since_charge_mins: None,
        battery_parts: None,
        history_points: Vec::new(),
        last_seen: std::time::Instant::now(),
    }
}

/// Stateful poller that merges all providers, deduplicates by ContainerId and physical device identity,
/// preserves last known battery percentage for temporarily sleeping wireless devices, and tracks persistent ETA.
pub struct DevicePoller {
    last_known: HashMap<String, DeviceBattery>,
    last_observed: HashMap<String, DeviceBattery>,
    wake_inventory: Vec<crate::hid_util::HidDeviceEntry>,
    last_stats: HashMap<String, DeviceStats>,
    transport_aliases: HashMap<String, String>,
    legacy_ids: Vec<(String, String)>,
    history: BatteryHistory,
}

impl DevicePoller {
    pub fn new() -> Self {
        Self {
            last_known: HashMap::new(),
            last_observed: HashMap::new(),
            wake_inventory: Vec::new(),
            last_stats: HashMap::new(),
            transport_aliases: HashMap::new(),
            legacy_ids: Vec::new(),
            history: BatteryHistory::load(),
        }
    }

    pub fn new_ephemeral() -> Self {
        Self {
            last_known: HashMap::new(),
            last_observed: HashMap::new(),
            wake_inventory: Vec::new(),
            last_stats: HashMap::new(),
            transport_aliases: HashMap::new(),
            legacy_ids: Vec::new(),
            history: BatteryHistory::ephemeral(),
        }
    }

    pub fn latest_stats(&self) -> HashMap<String, DeviceStats> {
        self.last_stats.clone()
    }

    pub fn latest_legacy_ids(&self) -> Vec<(String, String)> {
        self.legacy_ids.clone()
    }

    pub fn flush_history(&mut self) {
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.history.save_if_needed(now_unix, true);
    }

    pub fn take_wake_inventory(&mut self) -> Vec<crate::hid_util::HidDeviceEntry> {
        std::mem::take(&mut self.wake_inventory)
    }

    pub fn poll_all_with_options(
        &mut self,
        include_system_power: bool,
        paused: &HashMap<String, String>,
    ) -> Vec<DeviceBattery> {
        let mut hid_devices = enumerate_hid_devices();
        diagnostics::inventory(&hid_devices);
        let bluetooth_migrations = logitech::bluetooth_slot_migrations(&hid_devices);
        let bluetooth_slots: HashMap<_, _> = bluetooth_migrations
            .iter()
            .map(|(old, new)| (old.as_str(), new.as_str()))
            .collect();
        let paused_canonical: HashSet<&str> = paused
            .keys()
            .map(|id| bluetooth_slots.get(id.as_str()).copied().unwrap_or(id))
            .collect();
        let mut blocked: HashSet<&str> = paused_canonical.clone();
        for (transport, alias) in &self.transport_aliases {
            if paused.contains_key(alias) {
                blocked.insert(transport);
            }
        }
        hid_devices.retain(|device| !paused_hid(&blocked, device.physical_key()));
        self.wake_inventory = hid_devices
            .iter()
            .filter(|dev| wake_events::supported(dev))
            .cloned()
            .collect();
        let mut devices = Vec::new();
        // Specific HID hardware providers first (richer telemetry: charging state, DualSense BT report, etc.)
        devices.extend(diagnostics::probe("Razer", || {
            razer::poll_razer(&hid_devices)
        }));
        devices.extend(diagnostics::probe("ASUS", || asus::poll_asus(&hid_devices)));
        devices.extend(diagnostics::probe("OEM", || oem::poll(&hid_devices)));
        devices.extend(diagnostics::probe("SONiX", || sonix::poll(&hid_devices)));
        devices.extend(diagnostics::probe("CompX", || {
            compx::poll_compx(&hid_devices)
        }));
        devices.extend(diagnostics::probe("SteelSeries", || {
            steelseries::poll_steelseries(&hid_devices)
        }));
        devices.extend(diagnostics::probe("Corsair", || {
            corsair::poll_corsair(&hid_devices)
        }));
        devices.extend(diagnostics::probe("HyperX", || {
            hyperx::poll_hyperx(&hid_devices)
        }));
        devices.extend(diagnostics::probe("Sony", || sony::poll_sony(&hid_devices)));
        devices.extend(diagnostics::probe("Logitech", || {
            logitech::poll_logitech(&hid_devices, &blocked)
        }));
        devices.extend(diagnostics::probe("Meetion", || {
            meetion::poll_meetion(&hid_devices)
        }));
        devices.extend(diagnostics::probe("Community", || {
            community::poll_community(&hid_devices)
        }));
        if include_system_power {
            devices.extend(diagnostics::probe("USB power", || {
                power::poll_power(&hid_devices, !blocked.contains("sys:laptop"))
            }));
        }

        devices.extend(diagnostics::probe("Vendor gamepads", || {
            vendor_gamepads::poll(&hid_devices)
        }));

        let hid_containers: HashSet<String> = devices
            .iter()
            .filter_map(|d| d.container_id.as_ref().map(|c| c.to_ascii_lowercase()))
            .collect();

        // General Bluetooth PnP + BLE GATT devices, skipping duplicates already handled by HID (e.g. DualSense)
        let mut bluetooth_aliases = Vec::new();
        for bt in bluetooth::poll_bluetooth(&blocked) {
            if bt.status == ChargeStatus::Disconnected
                && bt.container_id.as_deref().is_none_or(|id| {
                    !self
                        .last_observed
                        .contains_key(&format!("hid:{:016x}", physical_id_hash(id)))
                })
            {
                continue;
            }
            let dup_container = bt
                .container_id
                .as_ref()
                .map(|c| hid_containers.contains(&c.to_ascii_lowercase()))
                .unwrap_or(false);
            if dup_container {
                if let Some(container) = &bt.container_id {
                    bluetooth_aliases.push((
                        bt.id.clone(),
                        format!("hid:{:016x}", physical_id_hash(container)),
                    ));
                }
                if let Some(bt_pct) = bt.percent
                    && let Some(existing) = devices.iter_mut().find(|d| {
                        d.container_id.as_deref().map(|x| x.to_ascii_lowercase())
                            == bt.container_id.as_deref().map(|x| x.to_ascii_lowercase())
                    })
                    && existing.percent.is_none()
                {
                    existing.percent = Some(bt_pct);
                    existing.battery_parts = existing.battery_parts.or(bt.battery_parts);
                }
                continue;
            }
            devices.push(bt);
        }

        devices.extend(diagnostics::probe("Controllers", || {
            controllers::poll_controllers(&hid_devices, &blocked)
        }));
        let standard = diagnostics::probe("Standard HID", || {
            standard_hid::poll(&hid_devices, &devices)
        });
        devices.extend(standard);
        devices.extend(phone_link::poll().filter(|dev| !blocked.contains(dev.id.as_str())));
        self.legacy_ids = assign_physical_ids(&mut devices);
        self.legacy_ids.extend(bluetooth_aliases);
        for (old, new) in &bluetooth_migrations {
            self.history
                .migrate_device_key(&format!("device:{old}"), &format!("device:{new}"));
        }
        self.legacy_ids.extend(bluetooth_migrations.iter().cloned());
        devices = deduplicate_physical_devices(devices, &mut self.transport_aliases);

        devices.retain(|dev| !paused_canonical.contains(dev.id.as_str()));
        let mut emitted_paused = HashSet::new();
        for (id, name) in paused {
            let id = bluetooth_slots.get(id.as_str()).copied().unwrap_or(id);
            if !emitted_paused.insert(id) {
                continue;
            }
            let name = paused.get(id).unwrap_or(name);
            let mut dev = self
                .last_observed
                .get(id)
                .cloned()
                .unwrap_or_else(|| paused_placeholder(id, name));
            dev.status = ChargeStatus::Paused;
            dev.eta_minutes = None;
            devices.push(dev);
        }

        // Apply sleeping cache retention & persistent ETA/sparkline tracking keyed by physical device
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.last_stats.clear();
        let mut model_counts = HashMap::new();
        for dev in &devices {
            *model_counts
                .entry((dev.kind, normalize_device_name(&dev.name)))
                .or_insert(0) += 1;
        }
        for dev in &mut devices {
            if dev.status == ChargeStatus::Paused {
                continue;
            }
            let key = (dev.kind, normalize_device_name(&dev.name));
            let history_key = format!("device:{}", dev.id);
            if model_counts.get(&key) == Some(&1) {
                let old_key = format!("{:?}:{}", key.0, key.1);
                self.history.migrate_device_key(&old_key, &history_key);
            }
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
        for dev in devices
            .iter()
            .filter(|dev| dev.status != ChargeStatus::Paused)
        {
            self.last_observed.insert(dev.id.clone(), dev.clone());
        }
        self.history.save_if_needed(now_unix, false);

        // Sort deterministically: Mouse -> Headset -> Gamepad -> Keyboard -> Speaker -> Phone -> Bluetooth, then by name
        devices.sort_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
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
            battery_parts: None,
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
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        let merged = deduplicate_physical_devices(vec![dongle, usb], &mut HashMap::new());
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
            battery_parts: None,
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

    fn test_device(
        id: &str,
        container: &str,
        connection: ConnectionType,
        status: ChargeStatus,
    ) -> DeviceBattery {
        DeviceBattery {
            id: id.into(),
            name: "Same model".into(),
            kind: DeviceKind::Mouse,
            connection,
            status,
            percent: Some(63),
            container_id: Some(container.into()),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: vec![],
            last_seen: Instant::now(),
        }
    }

    #[test]
    fn same_model_different_containers_are_not_merged() {
        let mut observed = vec![
            test_device(
                "mouse:radio@abc",
                "one",
                ConnectionType::Wireless24G,
                ChargeStatus::Sleeping,
            ),
            test_device(
                "mouse:radio@def",
                "two",
                ConnectionType::Wireless24G,
                ChargeStatus::Discharging,
            ),
            test_device(
                "mouse:wired@123",
                "three",
                ConnectionType::Usb,
                ChargeStatus::Charging,
            ),
        ];
        let _ = assign_physical_ids(&mut observed);
        assert_eq!(
            deduplicate_physical_devices(observed, &mut HashMap::new()).len(),
            3
        );
    }

    #[test]
    fn shared_container_keeps_identity_through_transport_changes() {
        let mut wireless = vec![test_device(
            "mouse:radio@abc",
            "one",
            ConnectionType::Wireless24G,
            ChargeStatus::Discharging,
        )];
        let mut wired = vec![test_device(
            "mouse:wired@abc",
            "one",
            ConnectionType::Usb,
            ChargeStatus::Charging,
        )];
        assert_eq!(
            assign_physical_ids(&mut wireless),
            vec![("mouse:radio".into(), "hid:abc".into())]
        );
        assert_eq!(
            assign_physical_ids(&mut wired),
            vec![("mouse:wired".into(), "hid:abc".into())]
        );
        assert_eq!(wireless[0].id, wired[0].id);
        wireless.extend(wired);
        let observed = deduplicate_physical_devices(wireless, &mut HashMap::new());
        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].status, ChargeStatus::Charging);
    }

    #[test]
    fn aliases_never_return_two_cards_with_same_identity() {
        let mk = |id: &str, connection, status| DeviceBattery {
            id: id.into(),
            name: "Same model".into(),
            kind: DeviceKind::Mouse,
            connection,
            status,
            percent: Some(60),
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: vec![],
            last_seen: Instant::now(),
        };
        let mut aliases = HashMap::new();
        let radio = mk("radio", ConnectionType::Wireless24G, ChargeStatus::Sleeping);
        let a = mk("wired-a", ConnectionType::Usb, ChargeStatus::Charging);
        let b = mk("wired-b", ConnectionType::Usb, ChargeStatus::Charging);
        deduplicate_physical_devices(vec![radio.clone(), a.clone()], &mut aliases);
        deduplicate_physical_devices(vec![radio, b.clone()], &mut aliases);
        let actual = deduplicate_physical_devices(vec![a, b], &mut aliases);
        let unique: HashSet<_> = actual.iter().map(|device| &device.id).collect();
        assert_eq!(
            unique.len(),
            actual.len(),
            "both remaining wired devices now share one id"
        );
    }

    #[test]
    fn pause_blocks_only_the_selected_physical_device_or_logitech_slot() {
        let key = "receiver A";
        let receiver = format!("hid:{:016x}", physical_id_hash(key));
        let blocked = HashSet::from([receiver.as_str()]);
        assert!(paused_hid(&blocked, key));
        assert!(!paused_hid(&blocked, "receiver B"));
        let slot = format!("{receiver}:4");
        assert!(!paused_hid(&HashSet::from([slot.as_str()]), key));
        let direct = format!("{receiver}:255");
        assert!(paused_hid(&HashSet::from([direct.as_str()]), key));
    }
}
