use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use crate::model::{BatteryEta, ChargeStatus, DeviceKind};

const RATE_SAMPLES: usize = 96;
const MAX_SPARKLINE_POINTS: usize = 12;
pub const SEVEN_DAYS_SECS: u64 = 7 * 24 * 3600;
const THIRTY_DAYS_SECS: u64 = 30 * 24 * 3600;
pub const ONE_DAY_SECS: u64 = 24 * 3600;
const MIN_RATE_PCT_PER_HR: f32 = 0.15;
const MAX_RATE_PCT_PER_HR: f32 = 60.0;
const MIN_CHARGE_PCT_PER_HR: f32 = 10.0;
const MAX_CHARGE_PCT_PER_HR: f32 = 300.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryHealthTrend {
    Calibrating,
    Healthy(i16),
    ModerateWear(i16),
    HighWear(i16),
}

#[derive(Debug, Clone, Default)]
pub struct DeviceStats {
    pub samples_24h: Vec<(u64, u8)>,
    pub samples_7d: Vec<(u64, u8)>,
    pub samples_24h_detail: Vec<(u64, u8)>,
    pub samples_7d_detail: Vec<(u64, u8)>,
    pub charge_events_7d: Vec<u64>,
    pub sampled_at_unix: u64,
    pub weekly_charges: u16,
    pub avg_charge_days: Option<f32>,
    pub daily_drain_pct: Option<f32>,
    pub full_charge_hours: Option<f32>,
    pub health_trend: Option<BatteryHealthTrend>,
    pub initial_drain_pct_per_hour: Option<f32>,
    pub current_drain_pct_per_hour: Option<f32>,
    pub recent_drain_pct_per_hour: Option<f32>,
    pub abnormal_drain: Option<(f32, f32)>,
}

#[derive(Debug, Clone, Default)]
pub struct DeviceHistoryEntry {
    pub last_charged_unix: u64,
    pub drain_pct_per_hour: Option<f32>,
    pub charge_pct_per_hour: Option<f32>,
    pub samples: Vec<(u64, u8)>,
    pub charge_events: Vec<u64>,
    pub initial_drain_pct_per_hour: Option<f32>,
    pub baseline_obs_count: u16,
    charging_session: bool,
    rate_blocked_through: Option<u64>,
}

pub struct BatteryHistory {
    entries: HashMap<String, DeviceHistoryEntry>,
    last_saved_unix: u64,
    dirty: bool,
    force_save: bool,
    // Only a successful read or a genuinely missing file enables writes.
    save_path: Option<PathBuf>,
}

fn csv_escape(value: &str) -> String {
    let neutralized = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if neutralized.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", neutralized.replace('"', "\"\""))
    } else {
        neutralized
    }
}

fn sanitize_key(k: &str) -> String {
    k.trim()
        .chars()
        .filter(|&c| c != '=' && c != '|' && c != '\r' && c != '\n' && c != '\0')
        .collect()
}

impl BatteryHistory {
    pub fn load() -> Self {
        let Some(path) = crate::config::config_path() else {
            return Self::ephemeral();
        };
        Self::load_at(path.with_file_name("history.ini"))
    }

    fn load_at(path: PathBuf) -> Self {
        let mut history = match fs::read_to_string(&path) {
            Ok(text) => {
                let Ok(text) = crate::config::validated_ini_text(&text) else {
                    return Self::ephemeral();
                };
                // All supported formats begin each entry with a key and timestamp.
                for line in text.lines().map(str::trim) {
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let Some((key, fields)) = line.split_once('=') else {
                        return Self::ephemeral();
                    };
                    if key.trim().is_empty()
                        || !fields
                            .split_once('|')
                            .is_some_and(|(ts, _)| ts.parse::<u64>().is_ok())
                    {
                        return Self::ephemeral();
                    }
                }
                Self::parse_ini(text)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::ephemeral(),
            Err(_) => return Self::ephemeral(),
        };
        history.save_path = Some(path);
        history
    }

    pub fn is_ephemeral(&self) -> bool {
        self.save_path.is_none()
    }

    pub fn ephemeral() -> Self {
        Self {
            entries: HashMap::new(),
            last_saved_unix: 0,
            dirty: false,
            force_save: false,
            save_path: None,
        }
    }

    pub fn parse_ini(text: &str) -> Self {
        let mut entries = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = sanitize_key(k.trim());
            if key.is_empty() {
                continue;
            }
            let mut parts = v.split('|');
            let last_charged_unix = parts
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let drain_pct_per_hour = parts
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|r| (MIN_RATE_PCT_PER_HR..=MAX_RATE_PCT_PER_HR).contains(r));
            let mut samples = Vec::new();
            if let Some(samples_str) = parts.next() {
                for item in samples_str.split(',') {
                    let Some((ts_s, pct_s)) = item.split_once(':') else {
                        continue;
                    };
                    if let (Ok(ts), Ok(pct)) = (ts_s.parse::<u64>(), pct_s.parse::<u8>())
                        && pct <= 100
                    {
                        samples.push((ts, pct));
                    }
                }
            }
            samples.sort_by_key(|&(time, _)| time);
            let charge_pct_per_hour = parts
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|r| (MIN_CHARGE_PCT_PER_HR..=MAX_CHARGE_PCT_PER_HR).contains(r));
            let mut charge_events = Vec::new();
            if let Some(ev_str) = parts.next() {
                for item in ev_str.split(',') {
                    if let Ok(ts) = item.trim().parse::<u64>()
                        && ts > 0
                    {
                        charge_events.push(ts);
                    }
                }
            }
            charge_events.sort_unstable();
            let mut initial_drain_pct_per_hour = parts
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|r| (MIN_RATE_PCT_PER_HR..=MAX_RATE_PCT_PER_HR).contains(r));
            let mut baseline_obs_count = parts
                .next()
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(0);
            if initial_drain_pct_per_hour.is_none()
                && let Some(r) = drain_pct_per_hour
            {
                initial_drain_pct_per_hour = Some(r);
                baseline_obs_count = 5;
            }
            let charging_session = parts.next().map_or_else(
                || {
                    last_charged_unix != 0
                        && samples
                            .last()
                            .is_some_and(|&(ts, _)| ts <= last_charged_unix)
                },
                |value| value == "1",
            );
            let rate_blocked_through = match parts.next() {
                Some(value) => value.parse().ok(),
                // Older files did not distinguish samples of unknown direction.
                None => samples.last().map(|&(time, _)| time),
            };
            entries.insert(
                key,
                DeviceHistoryEntry {
                    last_charged_unix,
                    drain_pct_per_hour,
                    charge_pct_per_hour,
                    samples,
                    charge_events,
                    initial_drain_pct_per_hour,
                    baseline_obs_count,
                    charging_session,
                    rate_blocked_through,
                },
            );
        }
        Self {
            entries,
            ..Self::ephemeral()
        }
    }

    pub fn to_ini(&self) -> String {
        let mut out = String::from("# BatTray battery history\n");
        let mut keys: Vec<&String> = self.entries.keys().collect();
        keys.sort_unstable();
        for key in keys {
            let entry = &self.entries[key];
            let rate_str = entry
                .drain_pct_per_hour
                .map(|r| format!("{:.3}", r))
                .unwrap_or_default();
            let charge_str = entry
                .charge_pct_per_hour
                .map(|r| format!("{:.3}", r))
                .unwrap_or_default();
            let samples_str: Vec<String> = entry
                .samples
                .iter()
                .map(|(ts, pct)| format!("{}:{}", ts, pct))
                .collect();
            let events_str: Vec<String> = entry
                .charge_events
                .iter()
                .map(|ts| ts.to_string())
                .collect();
            let init_str = entry
                .initial_drain_pct_per_hour
                .map(|r| format!("{:.3}", r))
                .unwrap_or_default();
            out.push_str(&format!(
                "{}={}|{}|{}|{}|{}|{}|{}|{}|{}\n",
                sanitize_key(key),
                entry.last_charged_unix,
                rate_str,
                samples_str.join(","),
                charge_str,
                events_str.join(","),
                init_str,
                entry.baseline_obs_count,
                u8::from(entry.charging_session),
                entry
                    .rate_blocked_through
                    .map(|time| time.to_string())
                    .unwrap_or_default()
            ));
        }
        out
    }

    pub fn reset_device(&mut self, device_id: &str) -> bool {
        let prefixed = sanitize_key(&format!("device:{device_id}"));
        let raw = sanitize_key(device_id);
        let removed_prefixed = self.entries.remove(&prefixed).is_some();
        let removed_raw = self.entries.remove(&raw).is_some();
        let removed = removed_prefixed || removed_raw;
        if removed {
            self.dirty = true;
            self.force_save = true;
        }
        removed
    }

    pub fn export_csv(&self, devices: &[crate::model::DeviceBattery]) -> String {
        let mut name_map: HashMap<String, &str> = HashMap::with_capacity(devices.len() * 2);
        for d in devices {
            name_map.insert(sanitize_key(&format!("device:{}", d.id)), d.name.as_str());
            name_map.insert(sanitize_key(&d.id), d.name.as_str());
        }
        let mut keys: Vec<&String> = self.entries.keys().collect();
        keys.sort();
        let mut out = String::from("device_id,device_name,unix_timestamp,percent\r\n");
        for key in keys {
            let entry = &self.entries[key];
            let display_id = key.strip_prefix("device:").unwrap_or(key.as_str());
            let name = name_map.get(key).copied().unwrap_or(display_id);
            let esc_id = csv_escape(display_id);
            let esc_name = csv_escape(name);
            for &(ts, pct) in &entry.samples {
                out.push_str(&format!("{esc_id},{esc_name},{ts},{pct}\r\n"));
            }
        }
        out
    }

    pub fn save_if_needed(&mut self, now_unix: u64, force_on_change: bool) {
        let Some(path) = &self.save_path else {
            return;
        };
        if !self.dirty {
            return;
        }
        if !force_on_change
            && !self.force_save
            && now_unix
                .checked_sub(self.last_saved_unix)
                .is_some_and(|elapsed| elapsed < 900)
        {
            return;
        }
        if crate::config::write_atomic(path, self.to_ini().as_bytes()).is_ok() {
            self.last_saved_unix = now_unix;
            self.dirty = false;
            self.force_save = false;
        }
    }

    /// Baseline `% per hour` discharge rate used before enough live discharge drops are observed.
    pub fn baseline_drain_rate(kind: DeviceKind, name: &str) -> f32 {
        let l = name.to_ascii_lowercase();
        match kind {
            DeviceKind::Mouse => {
                if l.contains("orochi") || l.contains("g305") {
                    0.50
                } else if l.contains("viper v3")
                    || l.contains("viper v2")
                    || l.contains("deathadder v3")
                    || l.contains("superlight")
                    || l.contains("basilisk v3")
                    || l.contains("harpe")
                    || l.contains("keris")
                    || l.contains("gladius")
                {
                    1.25
                } else if l.contains("op1w") || l.contains("xm2w") {
                    1.35
                } else if l.contains("ultralight") || l.contains("finalmouse") {
                    1.30
                } else {
                    1.45
                }
            }
            DeviceKind::Headset => {
                if l.contains("cloud alpha") {
                    0.35
                } else if l.contains("nova 7 gen 2") || l.contains("nova 5") {
                    2.0
                } else if l.contains("nova 7") || l.contains("arctis") {
                    2.6
                } else if l.contains("blackshark")
                    || l.contains("cloud iii")
                    || l.contains("g535")
                    || l.contains("pro x 2")
                    || l.contains("barracuda")
                {
                    1.8
                } else if l.contains("g733")
                    || l.contains("void")
                    || l.contains("hs70")
                    || l.contains("cloud ii")
                    || l.contains("cloud flight")
                {
                    3.5
                } else {
                    2.5
                }
            }
            DeviceKind::Keyboard => 1.5,
            DeviceKind::Gamepad => {
                if l.contains("dualsense") || l.contains("dualshock") {
                    10.0
                } else if l.contains("switch") || l.contains("xbox") {
                    3.0
                } else {
                    7.0
                }
            }
            DeviceKind::Speaker => 6.5,
            DeviceKind::Phone | DeviceKind::Bluetooth => 8.0,
            DeviceKind::Laptop => 12.0,
            DeviceKind::Ups => 25.0,
        }
    }

    pub fn baseline_charge_rate(kind: DeviceKind) -> f32 {
        match kind {
            DeviceKind::Mouse => 60.0,
            DeviceKind::Headset => 45.0,
            DeviceKind::Keyboard => 35.0,
            DeviceKind::Gamepad => 45.0,
            DeviceKind::Speaker | DeviceKind::Phone | DeviceKind::Bluetooth => 50.0,
            DeviceKind::Laptop => 55.0,
            DeviceKind::Ups => 40.0,
        }
    }

    /// Record a new telemetry observation and return `(eta_minutes, since_charge_mins, sparkline_points)`.
    pub fn record_and_compute(
        &mut self,
        key: &str,
        kind: DeviceKind,
        name: &str,
        now_unix: u64,
        pct: Option<u8>,
        status: ChargeStatus,
    ) -> (Option<BatteryEta>, Option<u32>, Vec<u8>) {
        let entry = self.entries.entry(sanitize_key(key)).or_default();

        if newest_observation(entry) > now_unix {
            // Wait for the wall clock to catch up instead of rewriting valid samples.
            let visible = entry.samples.partition_point(|&(time, _)| time <= now_unix);
            return (None, None, sparkline_from(&entry.samples[..visible]));
        }

        let old_len = entry.samples.len();
        trim_samples(&mut entry.samples, now_unix);
        self.dirty |= old_len != entry.samples.len();

        let was_charging = entry.charging_session;
        if matches!(status, ChargeStatus::Charging | ChargeStatus::Full) {
            // A substantial drop between observations proves the battery was used
            // even when the last observed session never reported an unplug.
            let battery_used = pct
                .zip(entry.samples.last())
                .is_some_and(|(p, &(_, last))| p.saturating_add(4) < last);
            if !was_charging || battery_used {
                record_charge_event(&mut entry.charge_events, now_unix);
                self.dirty = true;
                self.force_save = true;
            }
            entry.charging_session = true;
            self.dirty |= entry.last_charged_unix != now_unix;
            entry.last_charged_unix = now_unix;
        } else if status == ChargeStatus::Discharging && was_charging && pct.is_some() {
            entry.charging_session = false;
            self.dirty = true;
        }
        match status {
            ChargeStatus::Full => {
                if let Some(p) = pct {
                    let changed = entry
                        .samples
                        .last()
                        .is_none_or(|&(ts, lp)| lp != p || now_unix.saturating_sub(ts) >= 900);
                    if changed {
                        entry.samples.push((now_unix, p));
                        self.dirty = true;
                    }
                }
                trim_samples(&mut entry.samples, now_unix);
                let spark = sparkline_from(&entry.samples);
                return (None, None, spark);
            }
            ChargeStatus::Charging => {
                if let Some(p) = pct {
                    let mut pct_changed = false;
                    let should_push = entry
                        .samples
                        .last()
                        .is_none_or(|&(lt, lp)| p != lp || now_unix.saturating_sub(lt) >= 180);
                    if should_push {
                        pct_changed = entry.samples.last().is_some_and(|&(_, lp)| lp != p);
                        entry.samples.push((now_unix, p));
                        self.dirty = true;
                    }
                    trim_samples(&mut entry.samples, now_unix);

                    if pct_changed
                        && let Some(live_rate) = compute_live_charge_rate(rate_samples(
                            &entry.samples,
                            entry.rate_blocked_through,
                        ))
                    {
                        let was_none = entry.charge_pct_per_hour.is_none();
                        let prev = entry
                            .charge_pct_per_hour
                            .unwrap_or_else(|| Self::baseline_charge_rate(kind));
                        let updated = (0.20 * live_rate + 0.80 * prev)
                            .clamp(MIN_CHARGE_PCT_PER_HR, MAX_CHARGE_PCT_PER_HR);
                        entry.charge_pct_per_hour = Some(updated);
                        self.dirty = true;
                        if was_none {
                            self.force_save = true;
                        }
                    }

                    let is_measured = entry.charge_pct_per_hour.is_some();
                    let effective_rate = entry
                        .charge_pct_per_hour
                        .unwrap_or_else(|| Self::baseline_charge_rate(kind));
                    let eta = if p < 100 && effective_rate > 0.0 {
                        let mins =
                            (((100 - p) as f64 / effective_rate as f64) * 60.0).round() as u32;
                        (2..=600).contains(&mins).then_some(if is_measured {
                            BatteryEta::Measured(mins)
                        } else {
                            BatteryEta::Estimated(mins)
                        })
                    } else {
                        None
                    };
                    let spark = sparkline_from(&entry.samples);
                    return (eta, None, spark);
                }
                trim_samples(&mut entry.samples, now_unix);
                return (None, None, sparkline_from(&entry.samples));
            }
            ChargeStatus::Discharging => {
                if let Some(p) = pct {
                    // If percentage jumped up significantly since last sample, device was charged offline
                    if let Some(&(_, prev_p)) = entry.samples.last()
                        && p > prev_p.saturating_add(4)
                        && !was_charging
                    {
                        entry.last_charged_unix = now_unix;
                        record_charge_event(&mut entry.charge_events, now_unix);
                        self.dirty = true;
                        self.force_save = true;
                    }

                    let mut pct_changed = false;
                    let should_push = entry
                        .samples
                        .last()
                        .is_none_or(|&(lt, lp)| p != lp || now_unix.saturating_sub(lt) >= 900);
                    if should_push {
                        pct_changed = entry.samples.last().is_some_and(|&(_, lp)| lp != p);
                        entry.samples.push((now_unix, p));
                        self.dirty = true;
                    }
                    trim_samples(&mut entry.samples, now_unix);

                    let start = entry
                        .samples
                        .iter()
                        .rposition(|&(ts, _)| ts < entry.last_charged_unix)
                        .map_or(0, |index| {
                            (index + 1).min(entry.samples.len().saturating_sub(1))
                        });
                    let current_cycle = &entry.samples[start..];
                    let eligible = rate_samples(current_cycle, entry.rate_blocked_through);
                    if pct_changed
                        && let Some(live_rate) = compute_live_drain_rate(
                            &eligible[eligible.len().saturating_sub(RATE_SAMPLES)..],
                        )
                    {
                        let was_none = entry.drain_pct_per_hour.is_none();
                        let base = Self::baseline_drain_rate(kind, name);
                        let prev = entry.drain_pct_per_hour.unwrap_or(base);
                        let min_bound = (base * 0.35).max(MIN_RATE_PCT_PER_HR);
                        let max_bound = (base * 3.0).min(MAX_RATE_PCT_PER_HR);
                        let updated = (0.15 * live_rate + 0.85 * prev).clamp(min_bound, max_bound);
                        entry.drain_pct_per_hour = Some(updated);
                        if entry.baseline_obs_count < 5 {
                            let n = entry.baseline_obs_count as f32;
                            entry.initial_drain_pct_per_hour =
                                Some(match entry.initial_drain_pct_per_hour {
                                    Some(init) => (init * n + updated) / (n + 1.0),
                                    None => updated,
                                });
                            entry.baseline_obs_count += 1;
                        }
                        self.dirty = true;
                        if was_none {
                            self.force_save = true;
                        }
                    }

                    let is_measured = entry.drain_pct_per_hour.is_some();
                    let effective_rate = entry
                        .drain_pct_per_hour
                        .unwrap_or_else(|| Self::baseline_drain_rate(kind, name));
                    let eta = if p > 0 && effective_rate > 0.0 {
                        let mins = ((p as f64 / effective_rate as f64) * 60.0).round() as u32;
                        (5..=30_000).contains(&mins).then_some(if is_measured {
                            BatteryEta::Measured(mins)
                        } else {
                            BatteryEta::Estimated(mins)
                        })
                    } else {
                        None
                    };
                    let since_charge = if entry.last_charged_unix > 0
                        && now_unix.saturating_sub(entry.last_charged_unix) >= 60
                    {
                        Some(((now_unix - entry.last_charged_unix) / 60) as u32)
                    } else {
                        None
                    };
                    let spark = sparkline_from(current_cycle);
                    return (eta, since_charge, spark);
                }
            }
            ChargeStatus::Unknown => {
                if pct.is_some() && entry.rate_blocked_through != Some(now_unix) {
                    entry.rate_blocked_through = Some(now_unix);
                    self.dirty = true;
                }
                if let Some(p) = pct
                    && entry
                        .samples
                        .last()
                        .is_none_or(|&(ts, last)| last != p || now_unix.saturating_sub(ts) >= 900)
                {
                    entry.samples.push((now_unix, p));
                    self.dirty = true;
                }
            }
            ChargeStatus::Sleeping | ChargeStatus::Paused | ChargeStatus::Disconnected => {}
        }

        let since_charge = if entry.last_charged_unix > 0
            && now_unix.saturating_sub(entry.last_charged_unix) >= 60
        {
            Some(((now_unix - entry.last_charged_unix) / 60) as u32)
        } else {
            None
        };
        (None, since_charge, sparkline_from(&entry.samples))
    }

    pub fn migrate_device_key(&mut self, old_key: &str, new_key: &str) {
        let old_key = sanitize_key(old_key);
        let new_key = sanitize_key(new_key);
        if !self.entries.contains_key(&new_key)
            && let Some(entry) = self.entries.remove(&old_key)
        {
            self.entries.insert(new_key, entry);
            self.dirty = true;
        }
    }

    /// Bring older identities together while retaining newer calibration and percentages.
    pub fn merge_device_history(&mut self, old_key: &str, new_key: &str) {
        let old_key = sanitize_key(old_key);
        let new_key = sanitize_key(new_key);
        if old_key == new_key {
            return;
        }
        let Some(mut old) = self.entries.remove(&old_key) else {
            return;
        };
        if let Some(mut current) = self.entries.remove(&new_key) {
            if newest_observation(&old) > newest_observation(&current) {
                std::mem::swap(&mut old, &mut current);
            }
            // Keep the newer source on a timestamp collision.
            current.samples.extend(old.samples);
            current.samples.sort_by_key(|&(time, _)| time);
            current.samples.dedup_by_key(|sample| sample.0);
            current.charge_events.extend(old.charge_events);
            current.charge_events.sort_unstable();
            current.charge_events.dedup();
            current.rate_blocked_through =
                current.rate_blocked_through.max(old.rate_blocked_through);
            current.drain_pct_per_hour = current.drain_pct_per_hour.or(old.drain_pct_per_hour);
            current.charge_pct_per_hour = current.charge_pct_per_hour.or(old.charge_pct_per_hour);
            current.initial_drain_pct_per_hour = current
                .initial_drain_pct_per_hour
                .or(old.initial_drain_pct_per_hour);
            current.baseline_obs_count = current.baseline_obs_count.max(old.baseline_obs_count);
            current.last_charged_unix = current.last_charged_unix.max(old.last_charged_unix);
            self.entries.insert(new_key, current);
        } else {
            self.entries.insert(new_key, old);
        }
        self.dirty = true;
        self.force_save = true;
    }

    pub fn last_known_percent(&self, key: &str, now_unix: u64, max_age_secs: u64) -> Option<u8> {
        let entry = self
            .entries
            .get(key)
            .or_else(|| self.entries.get(&sanitize_key(key)))?;
        entry.samples.iter().rev().find_map(|&(ts, pct)| {
            now_unix
                .checked_sub(ts)
                .filter(|age| *age <= max_age_secs)
                .map(|_| pct)
        })
    }

    pub fn stats_for(&self, key: &str, kind: DeviceKind, name: &str, now_unix: u64) -> DeviceStats {
        let Some(entry) = self
            .entries
            .get(key)
            .or_else(|| self.entries.get(&sanitize_key(key)))
        else {
            return DeviceStats {
                daily_drain_pct: Some(Self::baseline_drain_rate(kind, name) * 24.0),
                health_trend: Some(BatteryHealthTrend::Calibrating),
                ..Default::default()
            };
        };
        let cutoff_24h = now_unix.saturating_sub(ONE_DAY_SECS);
        let cutoff_7d = now_unix.saturating_sub(SEVEN_DAYS_SECS);
        let raw_24h: Vec<_> = entry
            .samples
            .iter()
            .copied()
            .filter(|&(t, _)| (cutoff_24h..=now_unix).contains(&t))
            .collect();
        let raw_7d: Vec<_> = entry
            .samples
            .iter()
            .copied()
            .filter(|&(t, _)| (cutoff_7d..=now_unix).contains(&t))
            .collect();
        let cutoff_30d = now_unix.saturating_sub(THIRTY_DAYS_SECS);
        let events: Vec<_> = entry
            .charge_events
            .iter()
            .copied()
            .filter(|&t| (cutoff_30d..=now_unix).contains(&t))
            .collect();
        let charge_events_7d: Vec<u64> =
            events.iter().copied().filter(|&t| t >= cutoff_7d).collect();
        let weekly_charges = charge_events_7d.len().min(u16::MAX as usize) as u16;
        let avg_charge_days = compute_avg_charge_days(&events);
        let eff_rate = entry
            .drain_pct_per_hour
            .unwrap_or_else(|| Self::baseline_drain_rate(kind, name));
        let full_charge_hours = (eff_rate > 0.0).then_some((100.0 / eff_rate).clamp(1.0, 999.0));
        let health_trend = Some(compute_health_trend(
            entry.initial_drain_pct_per_hour,
            entry.drain_pct_per_hour,
            entry.baseline_obs_count,
        ));
        let (recent_drain_pct_per_hour, abnormal_drain) = detect_abnormal_drain(entry, now_unix);
        DeviceStats {
            samples_24h: downsample_points(&raw_24h, 24),
            samples_7d: downsample_points(&raw_7d, 28),
            samples_24h_detail: downsample_points(&raw_24h, 96),
            samples_7d_detail: downsample_points(&raw_7d, 168),
            charge_events_7d,
            sampled_at_unix: now_unix,
            weekly_charges,
            avg_charge_days,
            daily_drain_pct: Some(eff_rate * 24.0),
            full_charge_hours,
            health_trend,
            initial_drain_pct_per_hour: entry.initial_drain_pct_per_hour,
            current_drain_pct_per_hour: entry.drain_pct_per_hour,
            recent_drain_pct_per_hour,
            abnormal_drain,
        }
    }
}

fn detect_abnormal_drain(
    entry: &DeviceHistoryEntry,
    now_unix: u64,
) -> (Option<f32>, Option<(f32, f32)>) {
    let start = entry
        .samples
        .iter()
        .rposition(|&(ts, _)| ts < entry.last_charged_unix)
        .map_or(0, |index| {
            (index + 1).min(entry.samples.len().saturating_sub(1))
        });
    let current_cycle = &entry.samples[start..];
    let eligible = rate_samples(current_cycle, entry.rate_blocked_through);
    let cutoff = now_unix.saturating_sub(6 * 3600);
    let window: Vec<(u64, u8)> = eligible
        .iter()
        .copied()
        .filter(|&(t, _)| (cutoff..=now_unix).contains(&t))
        .collect();
    if window.len() < 2 {
        return (None, None);
    }
    let mut tail_start = window.len() - 1;
    while tail_start > 0 && window[tail_start - 1].1 >= window[tail_start].1 {
        tail_start -= 1;
    }
    let tail = &window[tail_start..];
    if tail.len() < 2 {
        return (None, None);
    }
    let first = tail[0];
    let last = tail[tail.len() - 1];
    let elapsed = last.0.saturating_sub(first.0);
    let drop = first.1.saturating_sub(last.1);
    if elapsed < 1800 || drop < 6 {
        return (None, None);
    }
    let recent = ((drop as f64) * 3600.0 / (elapsed as f64)) as f32;
    if !(MIN_RATE_PCT_PER_HR..=MAX_RATE_PCT_PER_HR).contains(&recent) {
        return (None, None);
    }
    let abnormal = if entry.baseline_obs_count >= 5
        && let Some(baseline) = entry.initial_drain_pct_per_hour
        && baseline >= MIN_RATE_PCT_PER_HR
        && recent >= baseline * 2.0
        && (recent - baseline) >= 2.0
    {
        Some((recent, baseline))
    } else {
        None
    };
    (Some(recent), abnormal)
}

pub(crate) fn compute_health_trend(
    initial: Option<f32>,
    current: Option<f32>,
    obs_count: u16,
) -> BatteryHealthTrend {
    let (Some(init), Some(cur)) = (initial, current) else {
        return BatteryHealthTrend::Calibrating;
    };
    if obs_count < 3 || init <= 0.0 {
        return BatteryHealthTrend::Calibrating;
    }
    let delta = (((cur - init) / init) * 100.0).round().clamp(-99.0, 999.0) as i16;
    if delta <= 12 {
        BatteryHealthTrend::Healthy(delta)
    } else if delta <= 29 {
        BatteryHealthTrend::ModerateWear(delta)
    } else {
        BatteryHealthTrend::HighWear(delta)
    }
}

fn compute_avg_charge_days(events: &[u64]) -> Option<f32> {
    if events.len() < 2 {
        return None;
    }
    let mut sorted = events.to_vec();
    sorted.sort_unstable();
    let mut total_secs = 0u64;
    let mut gaps = 0u32;
    for w in sorted.windows(2) {
        let diff = w[1].saturating_sub(w[0]);
        if diff > 0 {
            total_secs += diff;
            gaps += 1;
        }
    }
    if gaps == 0 {
        return None;
    }
    let avg_days = (total_secs as f64 / gaps as f64 / ONE_DAY_SECS as f64) as f32;
    (0.1..=60.0).contains(&avg_days).then_some(avg_days)
}

const CHARGE_EVENT_COOLDOWN_SECS: u64 = 60;
const MAX_HISTORY_SAMPLES: usize = 2048;

fn record_charge_event(events: &mut Vec<u64>, now_unix: u64) {
    let cutoff = now_unix.saturating_sub(THIRTY_DAYS_SECS);
    events.retain(|&t| t >= cutoff);
    if events
        .last()
        .is_some_and(|&last| now_unix.saturating_sub(last) < CHARGE_EVENT_COOLDOWN_SECS)
    {
        return;
    }
    events.push(now_unix);
}

fn downsample_points(pts: &[(u64, u8)], max_pts: usize) -> Vec<(u64, u8)> {
    if pts.len() <= max_pts || max_pts < 2 {
        return pts.to_vec();
    }
    let last_idx = pts.len() - 1;
    (0..max_pts)
        .map(|i| {
            let idx = (i * last_idx) / (max_pts - 1);
            pts[idx]
        })
        .collect()
}

fn newest_observation(entry: &DeviceHistoryEntry) -> u64 {
    entry
        .last_charged_unix
        .max(entry.samples.last().map_or(0, |&(time, _)| time))
        .max(entry.charge_events.last().copied().unwrap_or(0))
        .max(entry.rate_blocked_through.unwrap_or(0))
}

fn rate_samples(samples: &[(u64, u8)], blocked_through: Option<u64>) -> &[(u64, u8)] {
    let first = blocked_through.map_or(0, |limit| {
        samples.partition_point(|&(time, _)| time <= limit)
    });
    &samples[first..]
}

fn trim_samples(samples: &mut Vec<(u64, u8)>, now_unix: u64) {
    let cutoff = now_unix.saturating_sub(SEVEN_DAYS_SECS);
    samples.retain(|&(t, _)| (cutoff..=now_unix).contains(&t));
    if samples.len() > MAX_HISTORY_SAMPLES {
        let excess = samples.len() - MAX_HISTORY_SAMPLES;
        samples.drain(0..excess);
    }
}

fn sparkline_from(samples: &[(u64, u8)]) -> Vec<u8> {
    let start = samples.len().saturating_sub(MAX_SPARKLINE_POINTS);
    samples[start..].iter().map(|&(_, p)| p).collect()
}

/// Compute live `% per hour` slope across exact percentage transitions in the trailing
/// monotonic tail (avoiding flat-heartbeat quantization drift).
fn compute_live_slope(
    samples: &[(u64, u8)],
    rising: bool,
    min_multi_secs: u64,
    min_fallback_secs: u64,
    min_rate: f32,
    max_rate: f32,
) -> Option<f32> {
    if samples.len() < 2 {
        return None;
    }
    let mut start_idx = samples.len() - 1;
    while start_idx > 0 {
        let breaks_tail = if rising {
            samples[start_idx - 1].1 > samples[start_idx].1
        } else {
            samples[start_idx - 1].1 < samples[start_idx].1
        };
        if breaks_tail {
            break;
        }
        start_idx -= 1;
    }
    let tail = &samples[start_idx..];
    let transitions: Vec<(u64, u8)> = tail
        .windows(2)
        .filter_map(|w| {
            let stepped = if rising {
                w[1].1 > w[0].1
            } else {
                w[1].1 < w[0].1
            };
            stepped.then_some(w[1])
        })
        .collect();

    let (elapsed_secs, delta) = if transitions.len() >= 2 {
        let first = transitions[0];
        let last = transitions[transitions.len() - 1];
        let e = last.0.saturating_sub(first.0);
        let d = if rising {
            last.1.saturating_sub(first.1)
        } else {
            first.1.saturating_sub(last.1)
        };
        if e < min_multi_secs || d < 1 {
            return None;
        }
        (e, d)
    } else {
        let first = tail.first()?;
        let last = tail.last()?;
        let e = last.0.saturating_sub(first.0);
        let d = if rising {
            last.1.saturating_sub(first.1)
        } else {
            first.1.saturating_sub(last.1)
        };
        if e < min_fallback_secs || d < 3 {
            return None;
        }
        (e, d)
    };

    let rate = ((delta as f64) * 3600.0 / (elapsed_secs as f64)) as f32;
    (min_rate..=max_rate).contains(&rate).then_some(rate)
}

fn compute_live_drain_rate(samples: &[(u64, u8)]) -> Option<f32> {
    compute_live_slope(
        samples,
        false,
        600,
        1200,
        MIN_RATE_PCT_PER_HR,
        MAX_RATE_PCT_PER_HR,
    )
}

fn compute_live_charge_rate(samples: &[(u64, u8)]) -> Option<f32> {
    compute_live_slope(
        samples,
        true,
        180,
        360,
        MIN_CHARGE_PCT_PER_HR,
        MAX_CHARGE_PCT_PER_HR,
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn unknown_samples_are_charted_and_cannot_train_an_eta_after_reloading() {
        let mut history = BatteryHistory::ephemeral();
        for (time, pct, state) in [
            (10_000, 70, ChargeStatus::Discharging),
            (10_600, 69, ChargeStatus::Unknown),
            (14_200, 64, ChargeStatus::Unknown),
        ] {
            history.record_and_compute("mouse", DeviceKind::Mouse, "Mouse", time, Some(pct), state);
        }
        let mut reloaded = BatteryHistory::parse_ini(&history.to_ini());
        let (eta, _, sparkline) = reloaded.record_and_compute(
            "mouse",
            DeviceKind::Mouse,
            "Mouse",
            17_800,
            Some(63),
            ChargeStatus::Discharging,
        );
        assert!(matches!(eta, Some(BatteryEta::Estimated(_))));
        assert_eq!(sparkline, [70, 69, 64, 63]);
    }

    #[test]
    fn legacy_unclassified_samples_are_preserved_but_do_not_train_new_rates() {
        let mut history = BatteryHistory::parse_ini("mouse=0||10000:70,10600:69,14200:64||||0|0\n");
        let (eta, _, sparkline) = history.record_and_compute(
            "mouse",
            DeviceKind::Mouse,
            "Mouse",
            17_800,
            Some(63),
            ChargeStatus::Discharging,
        );
        assert!(matches!(eta, Some(BatteryEta::Estimated(_))));
        assert_eq!(sparkline, [70, 69, 64, 63]);
    }

    #[test]
    fn clock_rollback_keeps_saved_samples_without_recording_out_of_order() {
        let mut history = BatteryHistory::ephemeral();
        history.record_and_compute(
            "mouse",
            DeviceKind::Mouse,
            "Mouse",
            50_000,
            Some(72),
            ChargeStatus::Discharging,
        );
        history.record_and_compute(
            "mouse",
            DeviceKind::Mouse,
            "Mouse",
            51_000,
            Some(71),
            ChargeStatus::Discharging,
        );
        let before = history.to_ini();
        history.record_and_compute(
            "mouse",
            DeviceKind::Mouse,
            "Mouse",
            20_000,
            Some(90),
            ChargeStatus::Charging,
        );
        assert_eq!(history.to_ini(), before);
        assert_eq!(history.last_known_percent("mouse", 51_000, 3600), Some(71));
    }

    #[test]
    fn merged_logitech_slot_history_keeps_old_samples_and_latest_reading() {
        let mut history = BatteryHistory::ephemeral();
        history.record_and_compute(
            "hid:device:1",
            DeviceKind::Keyboard,
            "Keyboard",
            10_000,
            Some(30),
            ChargeStatus::Discharging,
        );
        history.record_and_compute(
            "hid:device:255",
            DeviceKind::Keyboard,
            "Keyboard",
            13_000,
            Some(82),
            ChargeStatus::Unknown,
        );
        history.merge_device_history("hid:device:1", "hid:device");
        history.merge_device_history("hid:device:255", "hid:device");
        let stats = history.stats_for("hid:device", DeviceKind::Keyboard, "Keyboard", 13_000);
        assert_eq!(stats.samples_24h, [(10_000, 30), (13_000, 82)]);
        assert_eq!(
            history.last_known_percent("hid:device", 13_000, 3600),
            Some(82)
        );
    }

    #[test]
    fn fresh_percent_is_recorded_without_assuming_a_charging_direction() {
        let mut history = BatteryHistory::ephemeral();
        let (eta, _, _) = history.record_and_compute(
            "device",
            DeviceKind::Mouse,
            "Mouse",
            1000,
            Some(35),
            ChargeStatus::Unknown,
        );
        assert!(eta.is_none());
        assert_eq!(history.last_known_percent("device", 1000, 600), Some(35));
    }

    use super::*;

    #[test]
    fn transient_history_lock_never_overwrites_previous_samples() {
        use std::os::windows::fs::OpenOptionsExt;
        let path =
            std::env::temp_dir().join(format!("battray-history-lock-{}.ini", std::process::id()));
        let mut initial = BatteryHistory::load_at(path.clone());
        assert!(!initial.is_ephemeral());
        initial.record_and_compute(
            "old",
            DeviceKind::Mouse,
            "Old",
            10000,
            Some(72),
            ChargeStatus::Discharging,
        );
        initial.save_if_needed(10000, false);
        let original = fs::read(&path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let mut session = BatteryHistory::load_at(path.clone());
        drop(lock);
        assert!(session.is_ephemeral());
        session.record_and_compute(
            "new",
            DeviceKind::Headset,
            "New",
            10100,
            Some(89),
            ChargeStatus::Discharging,
        );
        assert_eq!(session.last_known_percent("new", 10100, 900), Some(89));
        session.save_if_needed(10100, false);
        session.save_if_needed(10100, true);
        assert_eq!(fs::read(&path).unwrap(), original);
        let restored = BatteryHistory::load_at(path.clone());
        fs::remove_file(path).unwrap();
        assert!(!restored.is_ephemeral());
        assert_eq!(restored.last_known_percent("old", 10100, 900), Some(72));
    }

    #[test]
    fn invalid_history_is_preserved_and_legacy_utf8_bom_is_supported() {
        let path = std::env::temp_dir().join(format!(
            "battray-history-encoding-{}.ini",
            std::process::id()
        ));
        for bytes in [
            b"\xff\xfe".as_slice(),
            b"mouse=0||1000:70\0",
            b"truncated",
            b"mouse=oops||1000:70",
        ] {
            fs::write(&path, bytes).unwrap();
            let mut history = BatteryHistory::load_at(path.clone());
            assert!(history.is_ephemeral());
            history.record_and_compute(
                "mouse",
                DeviceKind::Mouse,
                "Mouse",
                1100,
                Some(69),
                ChargeStatus::Discharging,
            );
            history.save_if_needed(1100, true);
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::write(
            &path,
            "\u{feff}mouse=1000|1.500|900:80,1000:79|30.000|1000\n",
        )
        .unwrap();
        let legacy = BatteryHistory::load_at(path.clone());
        fs::remove_file(path).unwrap();
        assert!(!legacy.is_ephemeral());
        assert_eq!(legacy.last_known_percent("mouse", 1100, 900), Some(79));
    }

    #[test]
    fn ini_roundtrip_preserves_rate_last_charged_and_samples() {
        let mut hist = BatteryHistory::ephemeral();
        hist.entries.insert(
            "Mouse:razer viper v3 pro".into(),
            DeviceHistoryEntry {
                last_charged_unix: 1_700_000_000,
                drain_pct_per_hour: Some(2.5),
                charge_pct_per_hour: Some(55.0),
                samples: vec![(1_700_000_100, 95), (1_700_003_700, 92)],
                ..Default::default()
            },
        );
        let ini = hist.to_ini();
        let parsed = BatteryHistory::parse_ini(&ini);
        let e = parsed.entries.get("Mouse:razer viper v3 pro").unwrap();
        assert_eq!(e.last_charged_unix, 1_700_000_000);
        assert!((e.drain_pct_per_hour.unwrap() - 2.5).abs() < 0.01);
        assert!((e.charge_pct_per_hour.unwrap() - 55.0).abs() < 0.01);
        assert_eq!(e.samples, vec![(1_700_000_100, 95), (1_700_003_700, 92)]);
    }

    #[test]
    fn computes_charging_eta_baseline_and_measured() {
        let mut hist = BatteryHistory::ephemeral();
        let key = "Mouse:test";
        // Baseline 60%/hr -> 40% remaining = 40 mins estimated
        let (eta0, _, _) = hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            1000,
            Some(60),
            ChargeStatus::Charging,
        );
        assert_eq!(eta0, Some(BatteryEta::Estimated(40)));

        // 10 mins later at 70% -> live 60%/hr blended with 60%/hr = 60%/hr -> 30 mins measured
        let (eta1, _, _) = hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            1600,
            Some(70),
            ChargeStatus::Charging,
        );
        assert_eq!(eta1, Some(BatteryEta::Measured(30)));
    }

    #[test]
    fn computes_eta_and_since_charge_across_samples() {
        let mut hist = BatteryHistory::ephemeral();
        let key = "Mouse:test";
        // Charged at t=1000
        let (eta0, since0, _) = hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            1000,
            Some(100),
            ChargeStatus::Full,
        );
        assert_eq!(eta0, None);
        assert_eq!(since0, None);

        // Discharging 96% at t=4600 (1 hour later -> 4%/hr live blended 0.15 with 1.45%/hr baseline = 1.8325%/hr)
        let (eta1, since1, spark) = hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            4600,
            Some(96),
            ChargeStatus::Discharging,
        );
        assert_eq!(since1, Some(60));
        // 96% / 1.8325%/hr * 60 = ~3143 mins
        assert_eq!(eta1, Some(BatteryEta::Measured(3143)));
        assert_eq!(spark, vec![100, 96]);
    }

    #[test]
    fn resets_since_charge_on_offline_charge_jump() {
        let mut hist = BatteryHistory::ephemeral();
        let key = "Mouse:test";
        hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            1000,
            Some(30),
            ChargeStatus::Discharging,
        );
        // Jumped from 30% to 90% while app was closed
        let (_, since, spark) = hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            5000,
            Some(90),
            ChargeStatus::Discharging,
        );
        assert_eq!(since, None);
        assert_eq!(spark, vec![90]);
    }

    #[test]
    fn provides_immediate_baseline_eta_before_first_drop() {
        let mut hist = BatteryHistory::ephemeral();
        let (mouse_eta, _, _) = hist.record_and_compute(
            "Mouse:razer viper v3 pro",
            DeviceKind::Mouse,
            "Razer Viper V3 Pro",
            1000,
            Some(54),
            ChargeStatus::Discharging,
        );
        assert_eq!(mouse_eta, Some(BatteryEta::Estimated(2592)));

        let (headset_eta, _, _) = hist.record_and_compute(
            "Headset:arctis nova 7 gen 2",
            DeviceKind::Headset,
            "Arctis Nova 7 Gen 2",
            1000,
            Some(37),
            ChargeStatus::Discharging,
        );
        assert_eq!(headset_eta, Some(BatteryEta::Estimated(1110)));
    }

    #[test]
    fn does_not_oscillate_when_polled_repeatedly_at_same_percent() {
        let mut hist = BatteryHistory::ephemeral();
        let key = "Mouse:razer viper v3 pro";
        // Initial poll at 54%
        let (e0, _, _) = hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Razer Viper V3 Pro",
            1000,
            Some(54),
            ChargeStatus::Discharging,
        );
        // First transition 54% -> 53% at t=1180 (only 1 transition -> stays Estimated, no spike!)
        let (e1, _, _) = hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Razer Viper V3 Pro",
            1180,
            Some(53),
            ChargeStatus::Discharging,
        );
        assert!(matches!(e0, Some(BatteryEta::Estimated(_))));
        assert!(matches!(e1, Some(BatteryEta::Estimated(_))));

        // Poll 15 times over an hour while still at 53% -> ETA must stay 100% constant!
        for i in 1..=15 {
            let (ei, _, _) = hist.record_and_compute(
                key,
                DeviceKind::Mouse,
                "Razer Viper V3 Pro",
                1180 + i * 240,
                Some(53),
                ChargeStatus::Discharging,
            );
            assert_eq!(ei, e1);
        }

        // The next transition occurs after the last poll at 53%.
        let (e2, _, _) = hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Razer Viper V3 Pro",
            1180 + 15 * 240 + 900,
            Some(52),
            ChargeStatus::Discharging,
        );
        assert!(matches!(e2, Some(BatteryEta::Measured(_))));
    }

    #[test]
    fn tracks_weekly_charge_events_and_detailed_stats() {
        let mut hist = BatteryHistory::ephemeral();
        let key = "Mouse:test";
        hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            10_000,
            Some(20),
            ChargeStatus::Charging,
        );
        // A second observation in the same session keeps one charge event.
        hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            10_600,
            Some(60),
            ChargeStatus::Charging,
        );
        hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            12_000,
            Some(55),
            ChargeStatus::Discharging,
        );
        // A subsequent charging session starts after unplugging.
        hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Test Mouse",
            15_000,
            Some(40),
            ChargeStatus::Charging,
        );

        let ini = hist.to_ini();
        let reparsed = BatteryHistory::parse_ini(&ini);
        let st = reparsed.stats_for(key, DeviceKind::Mouse, "Test Mouse", 16_000);
        assert_eq!(st.weekly_charges, 2);
        assert!(st.samples_24h.len() >= 3);
        assert!(st.daily_drain_pct.is_some());
    }

    #[test]
    fn computes_avg_charge_days_across_multi_day_intervals() {
        let mut hist = BatteryHistory::ephemeral();
        let key = "Mouse:cycle";
        let day = ONE_DAY_SECS;
        // Charge at day 10, day 14 (+4d), day 18 (+4d), day 22 (+4d)
        for &ts in &[10 * day, 14 * day, 18 * day, 22 * day] {
            hist.record_and_compute(
                key,
                DeviceKind::Mouse,
                "Cycle Mouse",
                ts,
                Some(25),
                ChargeStatus::Charging,
            );
            hist.record_and_compute(
                key,
                DeviceKind::Mouse,
                "Cycle Mouse",
                ts + 3600,
                Some(95),
                ChargeStatus::Discharging,
            );
        }
        let st = hist.stats_for(key, DeviceKind::Mouse, "Cycle Mouse", 23 * day);
        // Last 7 days (16d..23d) has 2 events (day 18, day 22)
        assert_eq!(st.weekly_charges, 2);
        let avg = st.avg_charge_days.expect("avg_charge_days should be Some");
        assert!((avg - 4.0).abs() < 0.01, "expected ~4.0d, got {}", avg);
    }

    #[test]
    fn last_known_percent_respects_max_age() {
        let mut hist = BatteryHistory::ephemeral();
        let key = "Mouse:sleepy";
        hist.record_and_compute(
            key,
            DeviceKind::Mouse,
            "Sleepy Mouse",
            10_000,
            Some(64),
            ChargeStatus::Discharging,
        );
        assert_eq!(hist.last_known_percent(key, 10_500, 86_400), Some(64));
        assert_eq!(hist.last_known_percent(key, 100_000, 86_400), None);
    }

    #[test]
    fn health_trend_classification_and_legacy_ini_migration() {
        assert_eq!(
            compute_health_trend(Some(1.0), Some(1.1), 2),
            BatteryHealthTrend::Calibrating
        );
        assert_eq!(
            compute_health_trend(Some(1.0), Some(1.08), 5),
            BatteryHealthTrend::Healthy(8)
        );
        assert_eq!(
            compute_health_trend(Some(1.0), Some(1.20), 5),
            BatteryHealthTrend::ModerateWear(20)
        );
        assert_eq!(
            compute_health_trend(Some(1.0), Some(1.40), 5),
            BatteryHealthTrend::HighWear(40)
        );

        // Legacy 5-field entry auto-seeds baseline
        let legacy = "Mouse:test=1000|1.500|900:80,1000:79|30.000|1000\n";
        let h_legacy = BatteryHistory::parse_ini(legacy);
        let st_l = h_legacy.stats_for("Mouse:test", DeviceKind::Mouse, "Test", 1100);
        assert_eq!(st_l.initial_drain_pct_per_hour, Some(1.5));
        assert_eq!(st_l.health_trend, Some(BatteryHealthTrend::Healthy(0)));

        // New 7-field entry preserves distinct baseline vs current drain
        let new_ini = "Mouse:wear=1000|1.400|900:80|30.000|1000|1.000|5\n";
        let h_new = BatteryHistory::parse_ini(new_ini);
        let st_n = h_new.stats_for("Mouse:wear", DeviceKind::Mouse, "Wear", 1100);
        assert_eq!(st_n.health_trend, Some(BatteryHealthTrend::HighWear(40)));
        let roundtrip = BatteryHistory::parse_ini(&h_new.to_ini());
        let st_rt = roundtrip.stats_for("Mouse:wear", DeviceKind::Mouse, "Wear", 1100);
        assert_eq!(st_rt.health_trend, Some(BatteryHealthTrend::HighWear(40)));

        // Keys containing '=' or '|' must survive record -> to_ini -> parse_ini -> stats_for
        let mut h_dirty = BatteryHistory::ephemeral();
        let dirty_key = "Bluetooth:My=Headset|Pro";
        h_dirty.record_and_compute(
            dirty_key,
            DeviceKind::Headset,
            "My=Headset|Pro",
            10_000,
            Some(72),
            ChargeStatus::Discharging,
        );
        let reparsed = BatteryHistory::parse_ini(&h_dirty.to_ini());
        assert_eq!(
            reparsed.last_known_percent(dirty_key, 10_100, 3600),
            Some(72)
        );
        let st_d = reparsed.stats_for(dirty_key, DeviceKind::Headset, "My=Headset|Pro", 10_100);
        assert_eq!(
            st_d.samples_24h.iter().map(|&(_, p)| p).collect::<Vec<_>>(),
            vec![72]
        );
    }

    #[test]
    fn charge_without_percentages_counts_once() {
        let mut history = BatteryHistory::ephemeral();
        let mut record = |now, pct, status| {
            history.record_and_compute("device:m", DeviceKind::Mouse, "G502", now, pct, status);
            history.entries["device:m"].charge_events.len()
        };
        assert_eq!(record(1_000, Some(25), ChargeStatus::Discharging), 0);
        assert_eq!(record(2_000, None, ChargeStatus::Charging), 1);
        // Unplugged, but the voltage has not settled yet.
        assert_eq!(record(4_000, None, ChargeStatus::Discharging), 1);
        assert_eq!(record(5_000, Some(80), ChargeStatus::Discharging), 1);
    }

    #[test]
    fn continuous_charge_counts_once_across_restart() {
        let mut h = BatteryHistory::ephemeral();
        let t = 1_800_000_000;
        for (i, status, pct) in [
            (0, ChargeStatus::Charging, 60),
            (1800, ChargeStatus::Charging, 80),
            (3600, ChargeStatus::Full, 100),
            (5400, ChargeStatus::Full, 100),
        ] {
            h.record_and_compute("x", DeviceKind::Mouse, "Mouse", t + i, Some(pct), status);
            h = BatteryHistory::parse_ini(&h.to_ini());
        }
        assert_eq!(
            h.stats_for("x", DeviceKind::Mouse, "Mouse", t + 5400)
                .weekly_charges,
            1
        );
    }

    #[test]
    fn seven_day_graph_includes_older_than_one_day() {
        let mut h = BatteryHistory::ephemeral();
        let t = 1_800_000_000;
        for i in 0..(5 * 96) {
            let pct = if i < 96 { 78 } else { 77 };
            h.record_and_compute(
                "x",
                DeviceKind::Mouse,
                "Mouse",
                t + i * 900,
                Some(pct),
                ChargeStatus::Discharging,
            );
        }
        let s = h.stats_for("x", DeviceKind::Mouse, "Mouse", t + (5 * 96 - 1) * 900);
        assert!(s.samples_7d.iter().any(|&(_, p)| p == 78));
        assert!(!s.samples_24h.iter().any(|&(_, p)| p == 78));
    }

    #[test]
    fn offline_charge_preserves_seven_day_graph() {
        let mut h = BatteryHistory::ephemeral();
        let t = 1_800_000_000;
        for (i, pct) in [(0, 70), (900, 60), (86400, 100)] {
            h.record_and_compute(
                "x",
                DeviceKind::Mouse,
                "Mouse",
                t + i,
                Some(pct),
                ChargeStatus::Discharging,
            );
        }
        assert!(
            h.stats_for("x", DeviceKind::Mouse, "Mouse", t + 86400)
                .samples_7d
                .iter()
                .any(|&(_, p)| p == 60)
        );
    }

    #[test]
    fn sleep_between_charges_does_not_hide_second_session() {
        let t = 1_800_000_000;
        let mut h = BatteryHistory::ephemeral();
        h.record_and_compute(
            "device:x",
            DeviceKind::Headset,
            "Headset",
            t,
            Some(20),
            ChargeStatus::Charging,
        );
        h.record_and_compute(
            "device:x",
            DeviceKind::Headset,
            "Headset",
            t + 3600,
            Some(100),
            ChargeStatus::Full,
        );
        h.record_and_compute(
            "device:x",
            DeviceKind::Headset,
            "Headset",
            t + 7200,
            None,
            ChargeStatus::Sleeping,
        );
        let mut h = BatteryHistory::parse_ini(&h.to_ini());
        h.record_and_compute(
            "device:x",
            DeviceKind::Headset,
            "Headset",
            t + 86400,
            Some(35),
            ChargeStatus::Charging,
        );
        assert_eq!(
            h.stats_for("device:x", DeviceKind::Headset, "Headset", t + 86400)
                .weekly_charges,
            2
        );
    }

    #[test]
    fn future_sample_is_not_fresh_after_clock_correction() {
        let t = 1_800_000_000;
        let mut h = BatteryHistory::ephemeral();
        h.record_and_compute(
            "x",
            DeviceKind::Headset,
            "Headset",
            t + 86400,
            Some(90),
            ChargeStatus::Discharging,
        );
        assert_eq!(h.last_known_percent("x", t, 3600), None);
    }

    #[test]
    fn time_graph_distinguishes_hour_from_day() {
        let t = 1_800_000_000;
        let makestats = |middle| {
            let mut h = BatteryHistory::ephemeral();
            for (at, pct) in [(t, 80), (middle, 70), (t + 86400, 60)] {
                h.record_and_compute(
                    "x",
                    DeviceKind::Headset,
                    "Headset",
                    at,
                    Some(pct),
                    ChargeStatus::Discharging,
                );
            }
            h.stats_for("x", DeviceKind::Headset, "Headset", t + 86400)
                .samples_24h
        };
        assert_ne!(makestats(t + 3600), makestats(t + 12 * 3600));
    }
    #[test]
    fn audit_average_expires_old_events_without_waiting_for_a_new_charge() {
        let mut history = BatteryHistory::ephemeral();
        let day = ONE_DAY_SECS;
        let key = "device:example";
        let kind = DeviceKind::Mouse;
        history.record_and_compute(key, kind, "Mouse", day, Some(55), ChargeStatus::Charging);
        history.record_and_compute(
            key,
            kind,
            "Mouse",
            day + 600,
            Some(70),
            ChargeStatus::Discharging,
        );
        history.record_and_compute(
            key,
            kind,
            "Mouse",
            4 * day,
            Some(34),
            ChargeStatus::Charging,
        );
        history.record_and_compute(
            key,
            kind,
            "Mouse",
            40 * day,
            Some(25),
            ChargeStatus::Discharging,
        );
        let stats = history.stats_for(key, kind, "Mouse", 40 * day);
        assert_eq!(stats.weekly_charges, 0);
        assert_eq!(
            stats.avg_charge_days, None,
            "39- and 36-day-old events still report an average"
        );
        let full_h = stats.full_charge_hours.expect("full charge hours");
        assert!((1.0..=999.0).contains(&full_h));
    }

    #[test]
    fn merge_device_history_preserves_older_calibration_when_new_id_is_uncalibrated() {
        let mut history = BatteryHistory::ephemeral();
        let old_key = "old:mouse";
        let new_key = "hid:newmouse";
        history.entries.insert(
            old_key.to_string(),
            DeviceHistoryEntry {
                samples: vec![(1000, 80), (4600, 70)],
                charge_events: vec![900],
                drain_pct_per_hour: Some(2.5),
                charge_pct_per_hour: Some(40.0),
                initial_drain_pct_per_hour: Some(2.2),
                baseline_obs_count: 5,
                last_charged_unix: 900,
                rate_blocked_through: Some(500),
                ..Default::default()
            },
        );
        history.entries.insert(
            new_key.to_string(),
            DeviceHistoryEntry {
                samples: vec![(5000, 69)],
                charge_events: Vec::new(),
                drain_pct_per_hour: None,
                charge_pct_per_hour: None,
                initial_drain_pct_per_hour: None,
                baseline_obs_count: 0,
                last_charged_unix: 0,
                rate_blocked_through: None,
                ..Default::default()
            },
        );
        history.merge_device_history(old_key, new_key);
        let merged = history.entries.get(new_key).expect("merged entry");
        assert_eq!(merged.drain_pct_per_hour, Some(2.5));
        assert_eq!(merged.charge_pct_per_hour, Some(40.0));
        assert_eq!(merged.initial_drain_pct_per_hour, Some(2.2));
        assert_eq!(merged.baseline_obs_count, 5);
        assert_eq!(merged.last_charged_unix, 900);
        assert_eq!(merged.rate_blocked_through, Some(500));
    }

    #[test]
    fn charge_event_cooldown_and_sample_cap() {
        let mut events = Vec::new();
        record_charge_event(&mut events, 1_000);
        record_charge_event(&mut events, 1_020);
        record_charge_event(&mut events, 1_059);
        assert_eq!(events, vec![1_000]);
        record_charge_event(&mut events, 1_060);
        assert_eq!(events, vec![1_000, 1_060]);

        let now = 10_000;
        let mut samples: Vec<(u64, u8)> = (0..(MAX_HISTORY_SAMPLES + 100))
            .map(|i| {
                (
                    now - (MAX_HISTORY_SAMPLES as u64 + 100) + i as u64,
                    (i % 100) as u8,
                )
            })
            .collect();
        trim_samples(&mut samples, now);
        assert_eq!(samples.len(), MAX_HISTORY_SAMPLES);
        assert_eq!(
            samples.first().map(|&(t, _)| t),
            Some(now - MAX_HISTORY_SAMPLES as u64)
        );
    }

    #[test]
    fn export_csv_formats_rows_and_escapes_commas_and_quotes() {
        let mut history = BatteryHistory::ephemeral();
        history.entries.insert(
            "device:hid:abc".into(),
            DeviceHistoryEntry {
                samples: vec![(100, 80), (200, 75)],
                ..Default::default()
            },
        );
        let devs = vec![crate::model::DeviceBattery {
            id: "hid:abc".into(),
            name: "=Mouse, \"Pro\"".into(),
            kind: DeviceKind::Mouse,
            connection: crate::model::ConnectionType::Wireless24G,
            percent: Some(75),
            status: ChargeStatus::Discharging,
            eta_minutes: None,
            since_charge_mins: None,
            history_points: Vec::new(),
            battery_parts: None,
            container_id: None,
            last_seen: std::time::Instant::now(),
        }];
        let csv = history.export_csv(&devs);
        assert_eq!(
            csv,
            "device_id,device_name,unix_timestamp,percent\r\nhid:abc,\"'=Mouse, \"\"Pro\"\"\",100,80\r\nhid:abc,\"'=Mouse, \"\"Pro\"\"\",200,75\r\n"
        );
    }

    #[test]
    fn reset_device_clears_only_target_entry() {
        let mut history = BatteryHistory::ephemeral();
        history.entries.insert(
            "device:hid:a".into(),
            DeviceHistoryEntry {
                samples: vec![(100, 80)],
                drain_pct_per_hour: Some(2.0),
                ..Default::default()
            },
        );
        history.entries.insert(
            "device:hid:b".into(),
            DeviceHistoryEntry {
                samples: vec![(100, 60)],
                ..Default::default()
            },
        );
        assert!(history.reset_device("hid:a"));
        assert!(!history.reset_device("hid:a"));
        assert!(!history.entries.contains_key("device:hid:a"));
        assert!(history.entries.contains_key("device:hid:b"));
    }

    #[test]
    fn abnormal_drain_detects_double_rate_and_ignores_short_or_uncalibrated_drops() {
        let now = 100_000u64;
        // Triggers: baseline 2.0%/h, obs_count 5, 10% drop over 1h -> 10.0%/h (>=2x and >=+2%/h).
        let triggered = DeviceHistoryEntry {
            last_charged_unix: now - 7200,
            drain_pct_per_hour: Some(2.0),
            initial_drain_pct_per_hour: Some(2.0),
            baseline_obs_count: 5,
            samples: vec![(now - 3600, 80), (now - 1800, 75), (now, 70)],
            ..Default::default()
        };
        let (recent, abn) = detect_abnormal_drain(&triggered, now);
        assert_eq!(recent, Some(10.0));
        assert_eq!(abn, Some((10.0, 2.0)));

        // Uncalibrated (baseline_obs_count < 5): reports recent rate but does not alert.
        let mut uncal = triggered.clone();
        uncal.baseline_obs_count = 4;
        let (recent, abn) = detect_abnormal_drain(&uncal, now);
        assert_eq!(recent, Some(10.0));
        assert_eq!(abn, None);

        // Too short (< 30 min): ignored.
        let mut short = triggered.clone();
        short.samples = vec![(now - 1200, 80), (now, 70)];
        assert_eq!(detect_abnormal_drain(&short, now), (None, None));

        // Too small drop (< 6%): ignored.
        let mut small_drop = triggered.clone();
        small_drop.samples = vec![(now - 3600, 80), (now, 75)];
        assert_eq!(detect_abnormal_drain(&small_drop, now), (None, None));

        // More than 2x baseline but delta < 2.0%/h (0.5 -> 1.1): does not alert.
        let low_delta = DeviceHistoryEntry {
            last_charged_unix: now - 30_000,
            initial_drain_pct_per_hour: Some(0.5),
            baseline_obs_count: 5,
            samples: vec![(now - 21_600, 80), (now, 73)],
            ..Default::default()
        };
        let (recent, abn) = detect_abnormal_drain(&low_delta, now);
        assert!(recent.is_some_and(|r| r > 1.0 && r < 2.0));
        assert_eq!(abn, None);
    }
}
