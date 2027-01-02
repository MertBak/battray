use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Shell::{NIIF_INFO, NIIF_WARNING};

use super::{play_alert_sound, run_low_battery_command};
use crate::config::AppConfig;
use crate::history::DeviceStats;
use crate::i18n::{format_percent, tr};
use crate::model::{ChargeStatus, DeviceBattery};
use crate::taskbar_bar::is_fullscreen_game_active;

#[derive(PartialEq)]
enum ChargeAlert {
    Armed,
    Notified(u8),
}

#[derive(Default)]
pub(super) struct BatteryNotifications {
    notified_low: HashSet<String>,
    charge_alerts: HashMap<String, ChargeAlert>,
    pub(super) initialized_presence: bool,
    prev_awake_ids: HashSet<String>,
    prev_charging_ids: HashSet<String>,
    last_critical_notify: HashMap<String, Instant>,
    notified_abnormal_drain: HashMap<String, Instant>,
}

impl BatteryNotifications {
    pub(super) fn observe_batteries(
        &mut self,
        devices: &[DeviceBattery],
        stats: &HashMap<String, DeviceStats>,
        cfg: &AppConfig,
        send: impl FnMut(&str, &str, u32) -> bool,
    ) -> bool {
        self.observe(
            devices,
            stats,
            cfg,
            cfg.quiet_in_games && is_fullscreen_game_active(),
            send,
        )
    }

    pub(super) fn observe(
        &mut self,
        devices: &[DeviceBattery],
        stats: &HashMap<String, DeviceStats>,
        cfg: &AppConfig,
        quiet: bool,
        mut send: impl FnMut(&str, &str, u32) -> bool,
    ) -> bool {
        let s = tr();
        let mut fired = false;
        let now = Instant::now();
        let mut awake = HashSet::new();
        let mut charging = HashSet::new();
        for dev in devices {
            if !dev.is_inactive() {
                awake.insert(dev.id.clone());
            }
            if dev.is_charging() {
                charging.insert(dev.id.clone());
            }

            if self.initialized_presence && cfg.connect_notify && !quiet {
                let newly_charging = dev.is_charging() && !self.prev_charging_ids.contains(&dev.id);
                let newly_awake = !dev.is_inactive() && !self.prev_awake_ids.contains(&dev.id);
                if newly_charging || newly_awake {
                    let heading = if newly_charging {
                        s.dev_charging_title
                    } else {
                        s.dev_connected_title
                    };
                    let title = format!("{heading}: {}", dev.name);
                    let body = dev.percent.map_or_else(
                        || dev.name.clone(),
                        |pct| format!("{} — {}", dev.name, format_percent(pct)),
                    );
                    if send(&title, &body, NIIF_INFO) {
                        fired = true;
                    } else {
                        if newly_charging {
                            charging.remove(&dev.id);
                        }
                        if newly_awake {
                            awake.remove(&dev.id);
                        }
                    }
                }
            }

            if let Some(pct) = dev.percent {
                let threshold = cfg.low_threshold_for(&dev.id);
                let alertable = matches!(
                    dev.status,
                    ChargeStatus::Discharging | ChargeStatus::Unknown
                );
                let low = alertable && pct <= threshold;
                let critical = alertable && pct <= 10;
                let first_low = low && !self.notified_low.contains(&dev.id);
                let repeat_critical = critical
                    && cfg.repeat_critical_notify
                    && self
                        .last_critical_notify
                        .get(&dev.id)
                        .is_none_or(|t| now.duration_since(*t) >= Duration::from_secs(300));
                if cfg.low_battery_notify && !quiet && (first_low || repeat_critical) {
                    let heading = if first_low {
                        s.low_batt_title
                    } else {
                        s.critical_batt_title
                    };
                    let title = format!("{heading}: {}", dev.name);
                    let body = format!(
                        "{} — {} ({})",
                        dev.name,
                        format_percent(pct),
                        s.low_batt_body_suffix
                    );
                    if send(&title, &body, NIIF_WARNING) {
                        if low {
                            self.notified_low.insert(dev.id.clone());
                        }
                        if critical {
                            self.last_critical_notify.insert(dev.id.clone(), now);
                        }
                        if cfg.low_battery_sound {
                            play_alert_sound(&cfg.custom_sound_path);
                        }
                        if !cfg!(test) && !cfg.low_battery_command.trim().is_empty() {
                            run_low_battery_command(&cfg.low_battery_command, dev, pct);
                        }
                        fired = true;
                    }
                }
                let refilling = matches!(dev.status, ChargeStatus::Charging | ChargeStatus::Full);
                if !low && (pct > threshold.saturating_add(5) || refilling) {
                    self.notified_low.remove(&dev.id);
                }
                if !critical && (pct > 15 || refilling) {
                    self.last_critical_notify.remove(&dev.id);
                }
            }

            if matches!(dev.status, ChargeStatus::Charging | ChargeStatus::Full) {
                self.notified_abnormal_drain.remove(&dev.id);
            } else if cfg.abnormal_drain_notify
                && !quiet
                && dev.status == ChargeStatus::Discharging
                && let Some((recent, baseline)) =
                    stats.get(&dev.id).and_then(|st| st.abnormal_drain)
                && self
                    .notified_abnormal_drain
                    .get(&dev.id)
                    .is_none_or(|t| now.duration_since(*t) >= Duration::from_secs(12 * 3600))
            {
                let title = format!("{}: {}", s.abnormal_drain_title, dev.name);
                let body = crate::i18n::format_abnormal_drain_body(recent, baseline);
                if send(&title, &body, NIIF_WARNING) {
                    self.notified_abnormal_drain.insert(dev.id.clone(), now);
                    fired = true;
                }
            }

            fired |= self.observe_charge_target(dev, cfg, quiet, &mut send);
        }
        self.initialized_presence = true;
        self.prev_awake_ids = awake;
        self.prev_charging_ids = charging;
        fired
    }

    fn observe_charge_target(
        &mut self,
        dev: &DeviceBattery,
        cfg: &AppConfig,
        quiet: bool,
        send: &mut impl FnMut(&str, &str, u32) -> bool,
    ) -> bool {
        let target = match cfg.full_battery_target {
            80 | 90 | 100 => cfg.full_battery_target,
            _ => 100,
        };
        let below_reset = dev.percent.is_some_and(|pct| pct <= target - 5);
        let reached = dev.status == ChargeStatus::Full
            || (dev.is_charging() && dev.percent.is_some_and(|pct| pct >= target));
        if !reached {
            // Require a five-point drop after an alert, even when the cable stays attached.
            if dev.is_charging() {
                if below_reset
                    || self.charge_alerts.get(&dev.id) != Some(&ChargeAlert::Notified(target))
                {
                    self.charge_alerts
                        .insert(dev.id.clone(), ChargeAlert::Armed);
                }
            } else if dev.status == ChargeStatus::Discharging
                && (below_reset || dev.percent.is_none())
            {
                self.charge_alerts.remove(&dev.id);
            }
            return false;
        }
        if self.charge_alerts.get(&dev.id) != Some(&ChargeAlert::Armed) {
            return false;
        }
        if !cfg.full_battery_notify {
            self.charge_alerts.remove(&dev.id);
            return false;
        }
        if quiet {
            return false;
        }
        let s = tr();
        let title = if target < 100 {
            format!(
                "{}: {} ({})",
                s.full_batt_title,
                dev.name,
                format_percent(target)
            )
        } else {
            format!("{}: {}", s.full_batt_title, dev.name)
        };
        let body = crate::i18n::format_charge_target_body(target);
        if !send(&title, &body, NIIF_INFO) {
            return false;
        }
        self.charge_alerts
            .insert(dev.id.clone(), ChargeAlert::Notified(target));
        true
    }
}
