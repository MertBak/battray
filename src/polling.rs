use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::config::AppConfig;
use crate::diagnostics::{self, HidReport};
use crate::hid_util::HidDeviceEntry;
use crate::history::{self, DeviceStats};
use crate::model::{ChargeStatus, DeviceBattery};
use crate::providers::{self, DevicePoller};
use crate::{WM_APP_DEVICE_REPORT, WM_APP_POLL_DONE, local_time_hms, taskbar_bar, unix_now_secs};

const QUIET_GAME_POLL_MIN_SECS: u64 = 300;

// Flags in WM_APP_POLL_DONE's WPARAM, also preserved during nested message loops.
pub(super) const HISTORY_UNAVAILABLE: usize = 1;
pub(super) const POPUP_REFRESH_DONE: usize = 2;

pub(super) type SharedPoll = Arc<(Mutex<PollControl>, Condvar)>;

pub(super) enum ReportTarget {
    All,
    Device(Box<DeviceBattery>),
}

#[derive(Default)]
pub(super) struct PollControl {
    interval_secs: u64,
    pub(super) refresh_now: bool,
    pub(super) popup_refresh: bool,
    pub(super) stop: bool,
    history_reset_gen: u64,
    history: Option<Arc<Mutex<history::BatteryHistory>>>,
    show_system_battery: bool,
    quiet_in_games: bool,
    probe_unknown_devices: bool,
    pub(super) latest_devices: Vec<DeviceBattery>,
    pub(super) latest_stats: HashMap<String, DeviceStats>,
    pub(super) latest_time: String,
    pub(super) legacy_ids: Vec<(String, String)>,
    pub(super) report_requested: Option<ReportTarget>,
    pub(super) paused_devices: HashMap<String, String>,
    disabled_providers: HashSet<String>,
    last_wake_refresh: Option<Instant>,
    wake_due: Option<Instant>,
    pub(super) report: Option<(Vec<DeviceBattery>, HidReport)>,
}

impl PollControl {
    pub(super) fn new_shared(config: &AppConfig) -> SharedPoll {
        let mut control = Self {
            refresh_now: true,
            latest_time: "--:--:--".into(),
            ..Self::default()
        };
        control.apply_config(config);
        Arc::new((Mutex::new(control), Condvar::new()))
    }

    pub(super) fn apply_config(&mut self, config: &AppConfig) {
        self.interval_secs = config.poll_interval_secs;
        self.show_system_battery = config.show_system_battery;
        self.quiet_in_games = config.quiet_in_games;
        self.probe_unknown_devices = config.probe_unknown_devices;
        self.paused_devices.clone_from(&config.paused_devices);
        self.disabled_providers
            .clone_from(&config.disabled_providers);
    }
}

pub(super) fn export_history_csv(shared: &SharedPoll, devices: &[DeviceBattery]) -> Option<String> {
    let history = shared.0.lock().ok().and_then(|ctrl| ctrl.history.clone())?;
    let guard = history.lock().ok()?;
    Some(guard.export_csv(devices))
}

pub(super) fn reset_device_history(shared: &SharedPoll, device_id: &str) -> bool {
    let Some(history) = shared.0.lock().ok().and_then(|ctrl| ctrl.history.clone()) else {
        return false;
    };
    let removed = if let Ok(mut guard) = history.lock() {
        let ok = guard.reset_device(device_id);
        if ok {
            guard.save_if_needed(unix_now_secs(), true);
        }
        ok
    } else {
        false
    };
    if removed && let Ok(mut ctrl) = shared.0.lock() {
        ctrl.history_reset_gen = ctrl.history_reset_gen.wrapping_add(1);
        ctrl.latest_stats.remove(device_id);
        for dev in &mut ctrl.latest_devices {
            if dev.id == device_id {
                dev.eta_minutes = None;
                dev.since_charge_mins = None;
                dev.history_points.clear();
            }
        }
        ctrl.refresh_now = true;
        shared.1.notify_all();
    }
    removed
}

fn effective_poll_interval_secs(
    interval_secs: u64,
    quiet_in_games: bool,
    game_active: bool,
) -> u64 {
    let base = interval_secs.max(10);
    if quiet_in_games && game_active {
        base.max(QUIET_GAME_POLL_MIN_SECS)
    } else {
        base
    }
}

fn next_wake_deadline(last: Option<Instant>, pending: Option<Instant>, now: Instant) -> Instant {
    let due = last.map_or(now, |last| now.max(last + Duration::from_secs(2)));
    pending.map_or(due, |pending| pending.min(due))
}

fn wait_for_next_poll(shared: &SharedPoll) -> bool {
    let (lock, cv) = &**shared;
    let Ok(mut ctrl) = lock.lock() else {
        return false;
    };
    let started_waiting = Instant::now();
    while !ctrl.stop && !ctrl.refresh_now {
        let base_secs = ctrl.interval_secs.max(10);
        let game_active = ctrl.quiet_in_games
            && base_secs < QUIET_GAME_POLL_MIN_SECS
            && taskbar_bar::is_fullscreen_game_active();
        let eff_secs = effective_poll_interval_secs(base_secs, ctrl.quiet_in_games, game_active);
        let periodic = started_waiting + Duration::from_secs(eff_secs);
        let deadline = ctrl.wake_due.map_or(periodic, |wake| wake.min(periodic));
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let mut wait = deadline - now;
        if eff_secs > base_secs {
            wait = wait.min(Duration::from_secs(30));
        }
        let (next, _) = match cv.wait_timeout(ctrl, wait) {
            Ok(pair) => pair,
            Err(poisoned) => {
                ctrl = poisoned.into_inner().0;
                break;
            }
        };
        ctrl = next;
    }
    !ctrl.stop
}

pub(super) fn spawn(
    hwnd: HWND,
    worker_shared: SharedPoll,
    worker_stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    let hwnd_raw = hwnd as usize;
    thread::spawn(move || {
        crate::hid_util::set_poll_stop(worker_stop);
        let history = history::BatteryHistory::load();
        let mut warn_history = history.is_ephemeral();
        let mut poller = DevicePoller::new(history);
        if let Ok(mut ctrl) = worker_shared.0.lock() {
            ctrl.history = Some(poller.history_handle());
        }
        let weak = Arc::downgrade(&worker_shared);
        let wake: Arc<dyn Fn(&HidDeviceEntry) + Send + Sync> = Arc::new(move |hid| {
            let Some(shared) = weak.upgrade() else {
                return;
            };
            let (lock, cv) = &*shared;
            if let Ok(mut ctrl) = lock.lock() {
                let blocked = ctrl.paused_devices.keys().map(String::as_str).collect();
                if !ctrl.stop && !providers::paused_hid(&blocked, hid.physical_key()) {
                    ctrl.wake_due = Some(next_wake_deadline(
                        ctrl.last_wake_refresh,
                        ctrl.wake_due,
                        Instant::now(),
                    ));
                    cv.notify_all();
                }
            }
        });
        poller.watch_events(wake);
        loop {
            let (
                include_sys,
                probe_unknown,
                paused,
                disabled,
                report_requested,
                popup_refresh,
                reset_gen,
            ) = {
                let (lock, _) = &*worker_shared;
                let Ok(mut ctrl) = lock.lock() else { break };
                if ctrl.stop {
                    break;
                }
                ctrl.refresh_now = false;
                if ctrl.wake_due.take().is_some() {
                    ctrl.last_wake_refresh = Some(Instant::now());
                }
                (
                    ctrl.show_system_battery,
                    ctrl.probe_unknown_devices,
                    ctrl.paused_devices.clone(),
                    ctrl.disabled_providers.clone(),
                    ctrl.report_requested.take(),
                    // A click during a running poll belongs to the next poll.
                    std::mem::take(&mut ctrl.popup_refresh),
                    ctrl.history_reset_gen,
                )
            };
            let (mut devices, report) = if let Some(target) = report_requested {
                let (devices, mut report) = diagnostics::capture(|| {
                    poller.poll_all_with_flags(include_sys, probe_unknown, &paused, &disabled)
                });
                let reported_devices = match target {
                    ReportTarget::All => devices.clone(),
                    ReportTarget::Device(target) => {
                        report.scope_to(&target);
                        vec![
                            devices
                                .iter()
                                .find(|dev| dev.id == target.id)
                                .cloned()
                                .unwrap_or(*target),
                        ]
                    }
                };
                (devices, Some((reported_devices, report)))
            } else {
                (
                    poller.poll_all_with_flags(include_sys, probe_unknown, &paused, &disabled),
                    None,
                )
            };
            if crate::hid_util::poll_stopped() {
                break;
            }
            let report_ready = report.is_some();
            let stats = poller.latest_stats();
            let legacy_ids = poller.latest_legacy_ids();
            let ts = local_time_hms();
            {
                let (lock, _) = &*worker_shared;
                if let Ok(mut ctrl) = lock.lock() {
                    if ctrl.stop {
                        break;
                    }
                    if let Some(report) = report {
                        ctrl.report = Some(report);
                    }
                    if ctrl.history_reset_gen == reset_gen {
                        for dev in &mut devices {
                            if ctrl.paused_devices.contains_key(&dev.id) {
                                dev.status = ChargeStatus::Paused;
                            }
                        }
                        ctrl.latest_devices = devices;
                        ctrl.latest_stats = stats;
                        ctrl.latest_time = ts;
                    }
                    ctrl.legacy_ids = legacy_ids;
                }
            }
            let mut flags = if warn_history { HISTORY_UNAVAILABLE } else { 0 };
            if popup_refresh {
                flags |= POPUP_REFRESH_DONE;
            }
            if unsafe { PostMessageW(hwnd_raw as HWND, WM_APP_POLL_DONE, flags, 0) } != 0 {
                warn_history = false;
            }
            if report_ready {
                unsafe { PostMessageW(hwnd_raw as HWND, WM_APP_DEVICE_REPORT, 0, 0) };
            }

            if !wait_for_next_poll(&worker_shared) {
                break;
            }
        }
        poller.flush_history();
    })
}

pub(super) fn shutdown(shared: &SharedPoll, worker: JoinHandle<()>) {
    {
        let (lock, cv) = &**shared;
        if let Ok(mut ctrl) = lock.lock() {
            ctrl.stop = true;
            cv.notify_all();
        }
    }
    // Driver calls can outlive cancellation. Give the worker time to flush
    // normally, but don't let a stuck device keep the entire process alive.
    let shutdown_deadline = Instant::now() + Duration::from_secs(2);
    while !worker.is_finished() && Instant::now() < shutdown_deadline {
        thread::sleep(Duration::from_millis(20));
    }
    if worker.is_finished() {
        let _ = worker.join();
    } else {
        let history = shared.0.lock().ok().and_then(|ctrl| ctrl.history.clone());
        if let Some(history) = history
            && let Ok(mut history) = history.try_lock()
        {
            history.save_if_needed(unix_now_secs(), true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quiet_game_polling_slows_only_while_fullscreen_game_is_active() {
        assert_eq!(effective_poll_interval_secs(30, true, true), 300);
        assert_eq!(effective_poll_interval_secs(30, true, false), 30);
        assert_eq!(effective_poll_interval_secs(30, false, true), 30);
        assert_eq!(effective_poll_interval_secs(600, true, true), 600);
    }

    #[test]
    fn wake_during_cooldown_schedules_a_followup_poll() {
        let first = Instant::now();
        let second = first + Duration::from_millis(500);
        let due = next_wake_deadline(Some(first), None, second);
        assert_eq!(due, first + Duration::from_secs(2));
        assert_eq!(
            next_wake_deadline(Some(first), Some(due), second + Duration::from_millis(500)),
            due
        );
    }
}
