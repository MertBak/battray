pub mod airpods;
pub mod asus;
pub mod bluetooth;
pub mod community;
pub mod compx;
pub mod controllers;
pub mod corsair;
pub mod custom_profiles;
mod g735;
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
pub mod unknown_probe;
pub mod vendor_gamepads;
pub mod wake_events;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::diagnostics;
use crate::hid_util::{enumerate_hid_devices, physical_id_hash, poll_stopped};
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

fn merge_readings(first: DeviceBattery, second: DeviceBattery) -> DeviceBattery {
    let detail = |dev: &DeviceBattery| {
        !dev.is_inactive()
            && dev
                .battery_parts
                .and_then(|parts| parts.lowest_earbud())
                .is_some()
    };
    let (mut chosen, alternative) = if (detail(&second), device_priority(&second))
        > (detail(&first), device_priority(&first))
    {
        (second, first)
    } else {
        (first, second)
    };
    if !chosen.is_inactive()
        && !alternative.is_inactive()
        && let Some(other) = alternative.battery_parts
    {
        let parts = chosen.battery_parts.get_or_insert_with(Default::default);
        parts.left = parts.left.or(other.left);
        parts.right = parts.right.or(other.right);
        parts.case = parts.case.or(other.case);
    }
    if detail(&chosen)
        && let Some((percent, charging)) =
            chosen.battery_parts.and_then(|parts| parts.lowest_earbud())
    {
        chosen.percent = Some(percent);
        chosen.status = match (charging, percent, chosen.status) {
            (true, 100, _) => ChargeStatus::Full,
            (true, _, _) => ChargeStatus::Charging,
            (false, _, ChargeStatus::Unknown) => ChargeStatus::Unknown,
            _ => ChargeStatus::Discharging,
        };
    }
    chosen
}

fn deduplicate_physical_devices(devices: Vec<DeviceBattery>) -> Vec<DeviceBattery> {
    let mut by_id = HashMap::<String, DeviceBattery>::new();
    for dev in devices {
        if let Some(same) = by_id.get_mut(&dev.id) {
            *same = merge_readings(same.clone(), dev);
        } else {
            by_id.insert(dev.id.clone(), dev);
        }
    }
    by_id.into_values().collect()
}

/// Hide an asleep 2.4 GHz receiver slot (no live reading) when the same physical
/// multi-host device (e.g. Easy-Switch MX Keys S) is actively connected over Bluetooth.
fn drop_sleeping_dongle_duplicates_of_active_bt(devices: &mut Vec<DeviceBattery>) {
    let active_bt: Vec<(DeviceKind, String)> = devices
        .iter()
        .filter(|d| d.connection == ConnectionType::Bluetooth && !d.is_inactive())
        .map(|d| (d.kind, normalize_device_name(&d.name)))
        .filter(|(_, name)| !name.is_empty())
        .collect();
    if active_bt.is_empty() {
        return;
    }
    devices.retain(|d| {
        if !(d.connection == ConnectionType::Wireless24G
            && d.status == ChargeStatus::Sleeping
            && d.percent.is_none())
        {
            return true;
        }
        let dongle_name = normalize_device_name(&d.name);
        if dongle_name.is_empty() {
            return true;
        }
        !active_bt.iter().any(|(bt_kind, bt_name)| {
            let kind_ok = *bt_kind == d.kind || *bt_kind == DeviceKind::Bluetooth;
            let exact = *bt_name == dongle_name;
            let truncated = dongle_name.len() >= 10 && bt_name.starts_with(dongle_name.as_str());
            kind_ok && (exact || truncated)
        })
    });
}

fn prefer_live_sc900_connection(devices: &mut Vec<DeviceBattery>, scan_start: std::time::Instant) {
    if !devices
        .iter()
        .any(|dev| dev.name == oem::SC900_NAME && dev.connection == ConnectionType::Wireless24G)
    {
        return;
    }
    let alternate = devices.iter().any(|dev| {
        matches!(
            dev.connection,
            ConnectionType::Usb | ConnectionType::Bluetooth
        ) && dev.percent.is_some()
            && !dev.is_inactive()
            && dev
                .name
                .to_ascii_lowercase()
                .replace(' ', "")
                .contains("sc900pro")
    });
    if alternate {
        devices.retain(|dev| {
            !(dev.name == oem::SC900_NAME
                && dev.connection == ConnectionType::Wireless24G
                && (dev.last_seen < scan_start || dev.status == ChargeStatus::Sleeping))
        });
    }
}

fn apply_sleep_cache(
    dev: &mut DeviceBattery,
    last_known: &mut HashMap<String, DeviceBattery>,
    history: &BatteryHistory,
    history_key: &str,
    now_unix: u64,
) {
    let key = dev.id.clone();
    // An offline value is display-only: retain the last actual sample without
    // recording a new measurement or refreshing the age of the memory cache.
    if dev.status == ChargeStatus::Disconnected && dev.percent.is_none() {
        dev.percent = last_known
            .get(&key)
            .and_then(|previous| previous.percent)
            .or_else(|| history.last_known_percent(history_key, now_unix, u64::MAX));
    } else if dev.percent.is_some() && dev.status != ChargeStatus::Disconnected {
        last_known.insert(key, dev.clone());
    } else if dev.status == ChargeStatus::Sleeping
        // A level withheld for now, e.g. a Logitech mouse just off its charger.
        || (dev.connection != ConnectionType::Bluetooth
            && matches!(dev.status, ChargeStatus::Discharging | ChargeStatus::Unknown))
    {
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
            let id =
                if legacy.starts_with("logitech:") && dev.connection != ConnectionType::Bluetooth {
                    let slot = legacy.rsplit(':').next().unwrap_or(legacy);
                    format!("hid:{instance}:{slot}")
                } else if legacy == "asus:kb:1ace" {
                    format!("hid:{instance}:kb")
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

fn hid_entry_disabled(dev: &crate::hid_util::HidDeviceEntry, disabled: &HashSet<String>) -> bool {
    if disabled.is_empty() {
        return false;
    }
    if disabled.contains("bluetooth") {
        let lower = dev.path_str.to_ascii_lowercase();
        if lower.contains("bthenum")
            || lower.contains("bthle")
            || crate::diagnostics::interface_name(&dev.path_str).ends_with("bt")
        {
            return true;
        }
    }
    if disabled.contains("controllers") && controllers::is_gamepad(dev) {
        return true;
    }
    match dev.vid {
        0x1532 => disabled.contains("razer"),
        0x046D => disabled.contains("logitech"),
        0x0B05 => disabled.contains("asus"),
        0x1038 => disabled.contains("steelseries"),
        0x1B1C => disabled.contains("corsair"),
        0x03F0 | 0x0951 => disabled.contains("hyperx"),
        _ => false,
    }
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
    viper_v3_pro: razer::ViperV3ProIdentity,
    logitech: logitech::LogitechCache,
    stinger2: hyperx::Stinger2Cache,
    watchers: wake_events::Watchers,
    notify: Option<Arc<wake_events::Notify>>,
    last_stats: HashMap<String, DeviceStats>,
    legacy_ids: Vec<(String, String)>,
    history: Arc<Mutex<BatteryHistory>>,
}

fn poll_provider(
    name: &'static str,
    poll: impl FnOnce() -> Vec<DeviceBattery>,
) -> Vec<DeviceBattery> {
    if poll_stopped() {
        return Vec::new();
    }
    diagnostics::probe(name, poll)
}

impl DevicePoller {
    pub fn new(history: BatteryHistory) -> Self {
        Self {
            last_known: HashMap::new(),
            last_observed: HashMap::new(),
            viper_v3_pro: razer::ViperV3ProIdentity::default(),
            logitech: logitech::LogitechCache::default(),
            stinger2: hyperx::Stinger2Cache::default(),
            watchers: wake_events::Watchers::default(),
            notify: None,
            last_stats: HashMap::new(),
            legacy_ids: Vec::new(),
            history: Arc::new(Mutex::new(history)),
        }
    }

    pub fn new_ephemeral() -> Self {
        Self::new(BatteryHistory::ephemeral())
    }

    pub fn latest_stats(&self) -> HashMap<String, DeviceStats> {
        self.last_stats.clone()
    }

    pub fn latest_legacy_ids(&self) -> Vec<(String, String)> {
        self.legacy_ids.clone()
    }

    pub fn history_handle(&self) -> Arc<Mutex<BatteryHistory>> {
        Arc::clone(&self.history)
    }

    pub fn flush_history(&mut self) {
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let Ok(mut history) = self.history.lock() {
            history.save_if_needed(now_unix, true);
        }
    }

    pub fn watch_events(&mut self, notify: Arc<wake_events::Notify>) {
        self.notify = Some(notify);
    }

    pub fn poll_all_with_flags(
        &mut self,
        include_system_power: bool,
        probe_unknown: bool,
        paused: &HashMap<String, String>,
        disabled_providers: &HashSet<String>,
    ) -> Vec<DeviceBattery> {
        let scan_start = std::time::Instant::now();
        let mut hid_devices = enumerate_hid_devices();
        self.stinger2.retain_connected(&hid_devices);
        diagnostics::inventory(&hid_devices);
        let bluetooth_migrations = if disabled_providers.contains("logitech") {
            Vec::new()
        } else {
            logitech::bluetooth_slot_migrations(&hid_devices)
        };
        let bluetooth_slots: HashMap<_, _> = bluetooth_migrations
            .iter()
            .map(|(old, new)| (old.as_str(), new.as_str()))
            .collect();
        let paused_canonical: HashSet<&str> = paused
            .keys()
            .map(|id| bluetooth_slots.get(id.as_str()).copied().unwrap_or(id))
            .collect();
        let blocked = &paused_canonical;
        self.viper_v3_pro.retain_connected(&hid_devices);
        if disabled_providers.contains("logitech") {
            self.logitech.clear();
        }
        hid_devices.retain(|device| {
            if hid_entry_disabled(device, disabled_providers) {
                return false;
            }
            let is_omni = device.vid == 0x0B05 && device.pid == 0x1ACE;
            let blocked_dev = if is_omni {
                let id = format!("hid:{:016x}", physical_id_hash(device.physical_key()));
                blocked.contains(id.as_str()) && blocked.contains(format!("{id}:kb").as_str())
            } else {
                paused_hid(blocked, device.physical_key())
            };
            !blocked_dev && !self.viper_v3_pro.paused_usb(device, blocked)
        });
        if let Some(notify) = &self.notify {
            let inventory = hid_devices
                .iter()
                .filter(|d| wake_events::supported(d))
                .cloned()
                .collect();
            self.watchers.reconcile(inventory, Arc::clone(notify));
        }
        let mut devices = Vec::new();
        // Specific HID hardware providers first (richer telemetry: charging state, DualSense BT report, etc.)
        if disabled_providers.contains("razer") {
            self.viper_v3_pro.retain_blackshark(&[]);
        } else {
            self.viper_v3_pro.retain_blackshark(&hid_devices);
        }
        if !disabled_providers.contains("razer") {
            devices.extend(poll_provider("Razer", || {
                razer::poll_razer(&hid_devices, &mut self.viper_v3_pro, &self.watchers)
            }));
        }
        if !disabled_providers.contains("asus") {
            devices.extend(poll_provider("ASUS", || {
                asus::poll_asus(&hid_devices, blocked)
            }));
        }
        devices.extend(poll_provider("OEM", || {
            oem::poll(&hid_devices, &self.watchers, self.notify.is_none())
        }));
        devices.extend(poll_provider("SONiX", || sonix::poll(&hid_devices)));
        devices.extend(poll_provider("CompX", || compx::poll_compx(&hid_devices)));
        if !disabled_providers.contains("steelseries") {
            devices.extend(poll_provider("SteelSeries", || {
                steelseries::poll_steelseries(&hid_devices)
            }));
        }
        if !disabled_providers.contains("corsair") {
            devices.extend(poll_provider("Corsair", || {
                corsair::poll_corsair(&hid_devices)
            }));
        }
        if !disabled_providers.contains("hyperx") {
            devices.extend(poll_provider("HyperX", || {
                hyperx::poll_hyperx(&hid_devices, &mut self.stinger2)
            }));
        }
        if !disabled_providers.contains("controllers") {
            devices.extend(poll_provider("Sony", || sony::poll_sony(&hid_devices)));
        }
        if !disabled_providers.contains("logitech") {
            devices.extend(poll_provider("Logitech", || {
                logitech::poll_logitech_cached(&hid_devices, blocked, &mut self.logitech)
            }));
        }
        if !disabled_providers.contains("logitech") {
            devices.extend(poll_provider("Logitech G735", || g735::poll(&hid_devices)));
        }
        devices.extend(poll_provider("Meetion", || {
            meetion::poll_meetion(&hid_devices)
        }));
        devices.extend(poll_provider("Community", || {
            community::poll_community(&hid_devices)
        }));
        if include_system_power {
            devices.extend(poll_provider("USB power", || {
                power::poll_power(&hid_devices, !blocked.contains("sys:laptop"))
            }));
        }

        if !disabled_providers.contains("controllers") {
            devices.extend(poll_provider("Vendor gamepads", || {
                vendor_gamepads::poll(&hid_devices)
            }));

            devices.extend(poll_provider("Controllers", || {
                controllers::poll_controllers(&hid_devices)
            }));
        }
        if poll_stopped() {
            return Vec::new();
        }
        if !disabled_providers.contains("bluetooth") {
            let skip_gamepads = disabled_providers.contains("controllers");
            for bt in bluetooth::poll_bluetooth(blocked, skip_gamepads) {
                if bt.status == ChargeStatus::Disconnected
                    && bt.container_id.as_deref().is_none_or(|id| {
                        !self
                            .last_observed
                            .contains_key(&format!("hid:{:016x}", physical_id_hash(id)))
                    })
                {
                    continue;
                }
                devices.push(bt);
            }
        }

        let custom = poll_provider("Custom profiles", || {
            custom_profiles::poll_custom_profiles(&hid_devices, &devices)
        });
        devices.extend(custom);

        if probe_unknown {
            let probed = poll_provider("Unknown probe", || {
                unknown_probe::poll(&hid_devices, &devices)
            });
            devices.extend(probed);
        }

        let standard = poll_provider("Standard HID", || {
            standard_hid::poll(&hid_devices, &devices)
        });
        devices.extend(standard);
        if poll_stopped() {
            return Vec::new();
        }
        devices.extend(phone_link::poll().filter(|dev| !blocked.contains(dev.id.as_str())));
        if poll_stopped() {
            return Vec::new();
        }
        let viper_migrations = self.viper_v3_pro.reconcile(&mut devices);
        self.legacy_ids = assign_physical_ids(&mut devices);
        let mut history = self.history.lock().unwrap_or_else(|err| err.into_inner());
        for (old, new) in bluetooth_migrations.iter().chain(&viper_migrations) {
            history.merge_device_history(&format!("device:{old}"), &format!("device:{new}"));
        }
        self.legacy_ids.extend(bluetooth_migrations.iter().cloned());
        self.legacy_ids.extend(viper_migrations);
        devices = deduplicate_physical_devices(devices);
        prefer_live_sc900_connection(&mut devices, scan_start);
        drop_sleeping_dongle_duplicates_of_active_bt(&mut devices);

        devices.retain(|dev| {
            !dev.has_stable_identity() || !paused_canonical.contains(dev.id.as_str())
        });
        let mut emitted_paused = HashSet::new();
        for (id, name) in paused {
            let id = bluetooth_slots.get(id.as_str()).copied().unwrap_or(id);
            if !crate::model::is_persistent_device_id(id) || !emitted_paused.insert(id) {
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
            if dev.status == ChargeStatus::Paused || !dev.has_stable_identity() {
                continue;
            }
            let key = (dev.kind, normalize_device_name(&dev.name));
            let history_key = format!("device:{}", dev.id);
            if model_counts.get(&key) == Some(&1) {
                let old_key = format!("{:?}:{}", key.0, key.1);
                history.migrate_device_key(&old_key, &history_key);
            }
            // Repainting the same receiver sample must not advance history or
            // reset its age. Other providers timestamp each new measurement.
            if (dev.name == oem::SC900_NAME || dev.name.starts_with("Rapoo VT"))
                && dev.connection == ConnectionType::Wireless24G
                && let Some(previous) = self.last_observed.get(&dev.id)
                && previous.last_seen == dev.last_seen
            {
                dev.eta_minutes = previous.eta_minutes;
                dev.since_charge_mins = previous.since_charge_mins;
                dev.history_points.clone_from(&previous.history_points);
                self.last_stats.insert(
                    dev.id.clone(),
                    history.stats_for(&history_key, dev.kind, &dev.name, now_unix),
                );
                continue;
            }
            let fresh_percent = dev.percent;
            apply_sleep_cache(dev, &mut self.last_known, &history, &history_key, now_unix);

            let (eta, since_charge, sparkline) = history.record_and_compute(
                &history_key,
                dev.kind,
                &dev.name,
                now_unix,
                fresh_percent,
                dev.status,
            );
            if dev.eta_minutes.is_none() {
                dev.eta_minutes = eta;
            }
            dev.since_charge_mins = since_charge;
            dev.history_points = sparkline;
            self.last_stats.insert(
                dev.id.clone(),
                history.stats_for(&history_key, dev.kind, &dev.name, now_unix),
            );
        }
        for dev in devices
            .iter()
            .filter(|dev| dev.status != ChargeStatus::Paused)
        {
            self.last_observed.insert(dev.id.clone(), dev.clone());
        }
        history.save_if_needed(now_unix, false);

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
    fn drops_sleeping_dongle_duplicate_when_bluetooth_is_active() {
        let make = |id: &str,
                    name: &str,
                    kind: DeviceKind,
                    connection: ConnectionType,
                    percent: Option<u8>,
                    status: ChargeStatus| DeviceBattery {
            id: id.into(),
            name: name.into(),
            kind,
            connection,
            percent,
            status,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        let mut devices = vec![
            make(
                "bt:mxkeys",
                "MX Keys S",
                DeviceKind::Keyboard,
                ConnectionType::Bluetooth,
                Some(80),
                ChargeStatus::Discharging,
            ),
            make(
                "hid:rx:1",
                "MX Keys S",
                DeviceKind::Keyboard,
                ConnectionType::Wireless24G,
                None,
                ChargeStatus::Sleeping,
            ),
            make(
                "hid:rx:2",
                "G915 X",
                DeviceKind::Keyboard,
                ConnectionType::Wireless24G,
                None,
                ChargeStatus::Sleeping,
            ),
            make(
                "hid:m1",
                "Superlight",
                DeviceKind::Mouse,
                ConnectionType::Wireless24G,
                Some(70),
                ChargeStatus::Discharging,
            ),
            make(
                "hid:m2",
                "Superlight",
                DeviceKind::Mouse,
                ConnectionType::Wireless24G,
                None,
                ChargeStatus::Sleeping,
            ),
            // Truncated Bolt name (13 bytes) matches full active BT name.
            make(
                "hid:bolt:trunc",
                "MX Anywhere 3",
                DeviceKind::Mouse,
                ConnectionType::Wireless24G,
                None,
                ChargeStatus::Sleeping,
            ),
            make(
                "bt:anywhere",
                "MX Anywhere 3S",
                DeviceKind::Bluetooth,
                ConnectionType::Bluetooth,
                Some(70),
                ChargeStatus::Discharging,
            ),
        ];
        drop_sleeping_dongle_duplicates_of_active_bt(&mut devices);
        let ids: Vec<&str> = devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["bt:mxkeys", "hid:rx:2", "hid:m1", "hid:m2", "bt:anywhere"]
        );
    }

    #[test]
    fn hid_entry_disabled_blocks_disabled_vendors_and_bt_paths() {
        let logi = crate::hid_util::HidDeviceEntry {
            path: vec![0],
            path_str: r"\\?\hid#vid_046d&pid_c548&mi_02#7&123#0".into(),
            vid: 0x046D,
            pid: 0xC548,
            usage_page: 0xFF00,
            usage: 1,
            input_len: 20,
            output_len: 20,
            feature_len: 0,
            product: "Logi".into(),
            container_id: None,
        };
        let bt_mouse = crate::hid_util::HidDeviceEntry {
            path_str: r"\\?\hid#{00001812-0000-1000-8000-00805f9b34fb}_dev_vid&02046d_pid&b034\8&1"
                .into(),
            pid: 0xB034,
            ..logi.clone()
        };
        let bt_enum = crate::hid_util::HidDeviceEntry {
            path_str: r"\\?\hid#bthenum&dev_aabbccddeeff#1".into(),
            vid: 0x1234,
            pid: 0x5678,
            ..logi.clone()
        };
        let disabled_logi = HashSet::from([String::from("logitech")]);
        assert!(hid_entry_disabled(&logi, &disabled_logi));
        let disabled_bt = HashSet::from([String::from("bluetooth")]);
        assert!(hid_entry_disabled(&bt_mouse, &disabled_bt));
        assert!(hid_entry_disabled(&bt_enum, &disabled_bt));
        assert!(!hid_entry_disabled(&logi, &disabled_bt));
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

    #[test]
    fn disconnected_cache_restores_last_sample_even_after_restart() {
        let mut hist = BatteryHistory::ephemeral();
        let mut cache = HashMap::new();
        let key = "device:hid:headset";
        let mut dev = test_device(
            "hid:headset",
            "headset",
            ConnectionType::Wireless24G,
            ChargeStatus::Discharging,
        );
        dev.percent = Some(61);
        hist.record_and_compute(key, dev.kind, &dev.name, 10_000, dev.percent, dev.status);
        dev.status = ChargeStatus::Disconnected;
        dev.percent = None;
        apply_sleep_cache(&mut dev, &mut cache, &hist, key, 200_000);
        assert_eq!(dev.percent, Some(61));
        assert_eq!(dev.status, ChargeStatus::Disconnected);
        assert!(dev.is_inactive());
        assert!(cache.is_empty());
        dev.status = ChargeStatus::Discharging;
        dev.percent = Some(42);
        apply_sleep_cache(&mut dev, &mut cache, &hist, key, 200_001);
        dev.status = ChargeStatus::Disconnected;
        dev.percent = None;
        apply_sleep_cache(&mut dev, &mut cache, &hist, key, 200_002);
        assert_eq!(dev.percent, Some(42));
        assert_eq!(dev.status, ChargeStatus::Disconnected);
        assert_eq!(cache[&dev.id].status, ChargeStatus::Discharging);
    }

    #[test]
    fn disconnected_without_recorded_sample_remains_unknown() {
        let hist = BatteryHistory::ephemeral();
        let mut cache = HashMap::new();
        let mut dev = test_device(
            "hid:never-seen",
            "never-seen",
            ConnectionType::Wireless24G,
            ChargeStatus::Disconnected,
        );
        dev.percent = None;
        apply_sleep_cache(&mut dev, &mut cache, &hist, "device:hid:never-seen", 1000);
        assert_eq!(dev.percent, None);
        assert_eq!(dev.status, ChargeStatus::Disconnected);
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
    fn sc900_cached_receiver_yields_to_live_usb_and_bluetooth() {
        let mut radio = test_device(
            "radio",
            "rx",
            ConnectionType::Wireless24G,
            ChargeStatus::Discharging,
        );
        radio.name = oem::SC900_NAME.into();
        let next = radio.last_seen + Duration::from_secs(180);
        for (connection, name) in [
            (ConnectionType::Usb, oem::SC900_NAME),
            (ConnectionType::Bluetooth, "SC900PRO"),
        ] {
            let mut alt = test_device("alt", "alternate", connection, ChargeStatus::Charging);
            alt.name = name.into();
            let mut devices = vec![radio.clone(), alt.clone()];
            prefer_live_sc900_connection(&mut devices, next);
            assert_eq!(devices.len(), 1);
            assert_eq!(devices[0].id, "alt");
            alt.name = "Different mouse".into();
            let mut devices = vec![radio.clone(), alt];
            prefer_live_sc900_connection(&mut devices, next);
            assert_eq!(devices.len(), 2);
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
        assert_eq!(deduplicate_physical_devices(observed).len(), 3);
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
        let observed = deduplicate_physical_devices(wireless);
        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].status, ChargeStatus::Charging);
    }

    #[test]
    fn same_model_without_container_ids_stays_separate() {
        let mut radio = test_device(
            "radio",
            "unknown",
            ConnectionType::Wireless24G,
            ChargeStatus::Sleeping,
        );
        let mut wired = test_device(
            "wired",
            "unknown",
            ConnectionType::Usb,
            ChargeStatus::Charging,
        );
        radio.container_id = None;
        wired.container_id = None;
        assert_eq!(deduplicate_physical_devices(vec![radio, wired]).len(), 2);
    }

    #[test]
    fn logitech_bluetooth_uses_the_same_identity_as_windows_battery_data() {
        let key = "test-container";
        let direct = test_device(
            &format!("logitech:b378:255@{:016x}", physical_id_hash(key)),
            key,
            ConnectionType::Bluetooth,
            ChargeStatus::Discharging,
        );
        let generic = test_device(
            "bt:test-container",
            key,
            ConnectionType::Bluetooth,
            ChargeStatus::Discharging,
        );
        let mut devices = vec![direct, generic];
        assign_physical_ids(&mut devices);
        assert_eq!(deduplicate_physical_devices(devices).len(), 1);
    }

    #[test]
    fn case_only_telemetry_survives_merging_with_a_generic_reading() {
        let generic = test_device(
            "shared",
            "shared",
            ConnectionType::Bluetooth,
            ChargeStatus::Unknown,
        );
        let mut case_only = generic.clone();
        case_only.battery_parts = Some(crate::model::BatteryParts {
            case: Some((42, false)),
            ..Default::default()
        });
        let merged = merge_readings(generic, case_only);
        assert_eq!(merged.percent, Some(63));
        assert_eq!(
            merged.battery_parts.and_then(|parts| parts.case),
            Some((42, false))
        );
    }

    #[test]
    fn detailed_battery_source_supplies_both_parts_and_summary() {
        let mut detailed = test_device(
            "one",
            "shared",
            ConnectionType::Bluetooth,
            ChargeStatus::Unknown,
        );
        detailed.percent = Some(80);
        detailed.battery_parts = Some(crate::model::BatteryParts {
            left: Some((30, false)),
            right: Some((70, false)),
            case: None,
        });
        let generic = test_device("one", "shared", ConnectionType::Usb, ChargeStatus::Charging);
        let merged = merge_readings(generic, detailed);
        assert_eq!(merged.percent, Some(30));
        assert!(merged.battery_parts.is_some());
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
    use crate::model::BatteryParts;

    #[test]
    fn audit_complementary_earbud_reports_keep_both_sides() {
        let mut left = paused_placeholder("hid:buds", "Earbuds");
        left.status = ChargeStatus::Discharging;
        left.battery_parts = Some(BatteryParts {
            left: Some((80, false)),
            ..Default::default()
        });
        left.percent = Some(80);
        let mut right = left.clone();
        right.battery_parts = Some(BatteryParts {
            right: Some((12, false)),
            ..Default::default()
        });
        right.percent = Some(12);
        let merged = merge_readings(left, right);
        assert_eq!(
            merged.battery_parts.and_then(|parts| parts.right),
            Some((12, false)),
            "the weaker earbud and its low-battery condition are lost"
        );
        assert_eq!(merged.percent, Some(12));
    }

    #[test]
    fn asus_omni_mouse_and_keyboard_keep_distinct_physical_ids() {
        let mut mouse = paused_placeholder("asus:1ace@deadbeefdeadbeef", "ROG Mouse");
        mouse.connection = ConnectionType::Wireless24G;
        mouse.status = ChargeStatus::Discharging;
        mouse.percent = Some(77);
        mouse.container_id = Some("omni-cid".into());

        let mut kb = paused_placeholder("asus:kb:1ace@deadbeefdeadbeef", "ROG Keyboard");
        kb.kind = DeviceKind::Keyboard;
        kb.connection = ConnectionType::Wireless24G;
        kb.status = ChargeStatus::Discharging;
        kb.percent = Some(55);
        kb.container_id = Some("omni-cid".into());

        let mut devices = vec![mouse, kb];
        assign_physical_ids(&mut devices);
        let deduped = deduplicate_physical_devices(devices);
        assert_eq!(deduped.len(), 2);
        let ids: HashSet<&str> = deduped.iter().map(|d| d.id.as_str()).collect();
        assert!(ids.contains("hid:deadbeefdeadbeef"));
        assert!(ids.contains("hid:deadbeefdeadbeef:kb"));

        let mut standalone_kb = paused_placeholder("asus:kb:1a85@cafebabecafebabe", "ROG Azoth");
        standalone_kb.kind = DeviceKind::Keyboard;
        standalone_kb.connection = ConnectionType::Wireless24G;
        standalone_kb.status = ChargeStatus::Discharging;
        standalone_kb.percent = Some(80);
        let mut standalone = vec![standalone_kb];
        assign_physical_ids(&mut standalone);
        assert_eq!(standalone[0].id, "hid:cafebabecafebabe");

        let omni_kb_paused = format!("hid:{:016x}:kb", physical_id_hash("omni-cid"));
        assert!(!paused_hid(
            &HashSet::from([omni_kb_paused.as_str()]),
            "omni-cid"
        ));
    }

    fn hid_fixture(vid: u16, pid: u16, product: &str) -> crate::hid_util::HidDeviceEntry {
        crate::hid_util::HidDeviceEntry {
            path: vec![0],
            path_str: "USB".into(),
            vid,
            pid,
            usage_page: 0xFFA0,
            usage: 1,
            input_len: 64,
            output_len: 64,
            feature_len: 64,
            product: product.into(),
            container_id: None,
        }
    }

    #[test]
    fn gamepad_off_keeps_retro87_keyboard_on_usb_and_receiver() {
        let disabled = HashSet::from(["controllers".to_string()]);
        for pid in [0x2028, 0x202E] {
            let keyboard = hid_fixture(0x2DC8, pid, "8BitDo Retro 87");
            assert!(oem::claims_collection(&keyboard));
            assert!(!hid_entry_disabled(&keyboard, &disabled));
        }
        let controller = hid_fixture(0x2DC8, 0x202E, "8BitDo Ultimate 3-mode");
        assert!(hid_entry_disabled(&controller, &disabled));
    }

    #[test]
    fn gamepad_off_keeps_sony_pulse_explore() {
        let mut headset = hid_fixture(0x054C, 0x0ECC, "Sony PULSE Explore");
        headset.usage_page = 0xFF01;
        headset.usage = 0x20;
        assert!(oem::claims_collection(&headset));
        assert!(!hid_entry_disabled(
            &headset,
            &HashSet::from(["controllers".to_string()])
        ));
    }

    #[test]
    fn gamepad_off_filters_controller_models_before_hid_fallback() {
        let disabled = HashSet::from(["controllers".to_string()]);
        for (vid, pid) in [
            (0x37D7, 0x2401),
            (0x37D7, 0x2501),
            (0x37D7, 0x2502),
            (0xE2B7, 0x122C),
            (0x3537, 0x103E),
            (0x3537, 0x100B),
            (0x057E, 0x2009),
            (0x054C, 0x0CE6),
        ] {
            let dev = hid_fixture(vid, pid, "Receiver");
            assert!(!hid_entry_disabled(&dev, &HashSet::new()));
            assert!(hid_entry_disabled(&dev, &disabled), "{vid:04X}:{pid:04X}");
        }
        let mut generic = hid_fixture(0x1234, 0x0001, "Generic gamepad");
        generic.usage_page = 1;
        generic.usage = 5;
        assert!(hid_entry_disabled(&generic, &disabled));
    }
}
