#![windows_subsystem = "windows"]

mod commands;
mod config;
mod diagnostics;
mod file_dialog;
mod font;
mod hid_util;
mod history;
mod i18n;
mod icon;
mod model;
mod popup;
mod providers;
mod rename_dialog;
mod rustyfiles_sync;
mod taskbar_bar;
mod tray;
mod updater;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, GlobalFree, HWND, LPARAM, LRESULT, SYSTEMTIME,
    WPARAM,
};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DBT_DEVNODES_CHANGED, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EVENT_SYSTEM_CAPTUREEND, EVENT_SYSTEM_FOREGROUND, GWLP_USERDATA, GetMessageW,
    GetWindowLongPtrW, IDOK, IsWindow, KillTimer, LoadIconW, MB_ICONERROR, MB_ICONINFORMATION,
    MB_OKCANCEL, MB_SETFOREGROUND, MB_TOPMOST, MSG, MessageBoxW, PBT_APMRESUMEAUTOMATIC,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetTimer,
    SetWindowLongPtrW, TranslateMessage, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WM_COMMAND, WM_DESTROY, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_HOTKEY,
    WM_LBUTTONUP, WM_MBUTTONUP, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW,
};

use config::{
    AccentPref, AppConfig, TaskbarPosition, TaskbarScale, TaskbarStyle, TaskbarTone, ThemePref,
    apply_user_device_prefs, ensure_default_autostart, is_autostart_enabled, reset_config_file,
    set_autostart_enabled,
};
use diagnostics::HidReport;
use hid_util::{HidDeviceEntry, enumerate_hid_devices};
use history::DeviceStats;
use i18n::{LangPref, set_lang_pref, tr};
use model::{BatteryEta, ChargeStatus, DeviceBattery};
use popup::{
    PopupWindow, WM_APP_POPUP_COMMAND, WM_APP_POPUP_DEVICE_ACTION, WM_APP_POPUP_PIN_DEVICE,
    WM_APP_POPUP_REFRESH, WM_APP_POPUP_TOGGLE_BAR,
};
use providers::DevicePoller;
use taskbar_bar::{
    TaskbarWidget, WM_APP_BAR_LEFT_CLICK, WM_APP_BAR_MIDDLE_CLICK, WM_APP_BAR_RIGHT_CLICK,
};
use tray::{
    CMD_ACCENT_AUTO, CMD_ACCENT_CYAN, CMD_ACCENT_GREEN, CMD_ACCENT_ORANGE, CMD_ACCENT_PURPLE,
    CMD_ACCENT_ROSE, CMD_BT_IDLE_0, CMD_BT_IDLE_15, CMD_BT_IDLE_30, CMD_BT_IDLE_60,
    CMD_CHECK_UPDATES, CMD_CLEAR_LOW_CMD, CMD_CLEAR_SOUND, CMD_DEV_DOWN_BASE, CMD_DEV_DOWN_MAX,
    CMD_DEV_HIDE_BASE, CMD_DEV_HIDE_MAX, CMD_DEV_ICON_BASE, CMD_DEV_ICON_MAX, CMD_DEV_RENAME_BASE,
    CMD_DEV_RENAME_MAX, CMD_DEV_THRESH_BASE, CMD_DEV_THRESH_MAX, CMD_DEV_UP_BASE, CMD_DEV_UP_MAX,
    CMD_EXIT, CMD_EXPORT_CONFIG, CMD_FONT_CHOOSE, CMD_FONT_PRESET_BASE, CMD_FONT_PRESET_MAX,
    CMD_FULL_TARGET_80, CMD_FULL_TARGET_90, CMD_FULL_TARGET_100, CMD_IMPORT_CONFIG,
    CMD_INTERVAL_30, CMD_INTERVAL_60, CMD_INTERVAL_180, CMD_INTERVAL_300, CMD_LANG_AUTO,
    CMD_LANG_DE, CMD_LANG_EN, CMD_LANG_ES, CMD_LANG_FR, CMD_LANG_JA, CMD_LANG_KO, CMD_LANG_PL,
    CMD_LANG_PT, CMD_LANG_RU, CMD_LANG_TR, CMD_LANG_ZH, CMD_LOW_THRESH_10, CMD_LOW_THRESH_15,
    CMD_LOW_THRESH_20, CMD_LOW_THRESH_30, CMD_MONITOR_ALL, CMD_MONITOR_BASE, CMD_MONITOR_MAX,
    CMD_OFFSET_0, CMD_OFFSET_M10, CMD_OFFSET_M50, CMD_OFFSET_P10, CMD_OFFSET_P50,
    CMD_OPEN_SETTINGS, CMD_OPEN_UPDATE, CMD_PAUSE_DEVICE_POLL, CMD_PICK_LOW_CMD, CMD_PICK_SOUND,
    CMD_POS_LEFT, CMD_POS_RIGHT, CMD_REFRESH, CMD_REPORT_DEVICE, CMD_REPORT_SELECTED_DEVICE,
    CMD_SCALE_LARGE, CMD_SCALE_NORMAL, CMD_SCALE_SMALL, CMD_STYLE_COMPACT, CMD_STYLE_FULL,
    CMD_STYLE_PERCENT, CMD_STYLE_RING, CMD_TEST_NOTIFY, CMD_THEME_AUTO, CMD_THEME_DARK,
    CMD_THEME_LIGHT, CMD_THEME_OLED, CMD_TOGGLE_AUTO_INSTALL, CMD_TOGGLE_AUTO_UPDATE,
    CMD_TOGGLE_AUTOSTART, CMD_TOGGLE_BAR, CMD_TOGGLE_BAR_PILL, CMD_TOGGLE_BRAND_COLORS,
    CMD_TOGGLE_CONNECT_NOTIFY, CMD_TOGGLE_DEVICE_BASE, CMD_TOGGLE_DEVICE_MAX,
    CMD_TOGGLE_EXPORT_JSON, CMD_TOGGLE_FULL_NOTIFY, CMD_TOGGLE_GLASS, CMD_TOGGLE_HIDE_DISCONNECTED,
    CMD_TOGGLE_HIDE_SLEEPING, CMD_TOGGLE_HIDE_TRAY, CMD_TOGGLE_HOTKEY, CMD_TOGGLE_MONOCHROME,
    CMD_TOGGLE_MULTI, CMD_TOGGLE_NOTIFY, CMD_TOGGLE_ONLY_LOW_CHARGING_BAR,
    CMD_TOGGLE_PROBE_UNKNOWN, CMD_TOGGLE_PROVIDER_BASE, CMD_TOGGLE_PROVIDER_MAX,
    CMD_TOGGLE_QUIET_GAMES, CMD_TOGGLE_REPEAT_CRITICAL, CMD_TOGGLE_SOUND, CMD_TOGGLE_SYS_BATTERY,
    CMD_TOGGLE_THIN_RING, CMD_TONE_AUTO, CMD_TONE_BLACK, CMD_TONE_WHITE, CMD_UNHIDE_ALL_DEVICES,
    CMD_UNPIN, TrayManager, WM_APP_TRAY_CALLBACK,
};
use updater::{
    InstallResult, UpdateCheckResult, UpdateInfo, apply_staged_update, check_for_update,
    cleanup_current_update_artifacts, cleanup_old_binary, install_update, is_update_check_due,
    open_url_in_browser, signal_update_ready,
};

const WM_APP_POLL_DONE: u32 = 0x8000 + 2;
const WM_APP_BAR_ZORDER: u32 = 0x8000 + 3;
const WM_APP_UPDATE_RESULT: u32 = 0x8000 + 4;
const WM_APP_SELF_UPDATE_DONE: u32 = 0x8000 + 5;
const WM_APP_DEVICE_REPORT: u32 = 0x8000 + 6;
const NIN_SELECT: u32 = 0x0400;
const NIN_KEYSELECT: u32 = 0x0401;
const NIN_BALLOONUSERCLICK: u32 = 0x0405;
const WM_CONTEXTMENU: u32 = 0x007B;
const UPDATE_CHECK_INTERVAL_SECS: u64 = 21_600;
const QUIET_GAME_POLL_MIN_SECS: u64 = 300;
const TIMER_DEVCHANGE_DEBOUNCE: usize = 1;
const TIMER_BAR_ANCHOR: usize = 2;
const TIMER_BAR_SETTLE: usize = 3;
const HOTKEY_ID_TOGGLE_POPUP: i32 = 1;
const VK_B: u32 = 0x42;
const MAIN_CLASS_NAME: &str = "BatTrayHiddenHostClass";

static HOST_HWND_GLOBAL: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn shell_win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    let raw = HOST_HWND_GLOBAL.load(Ordering::Relaxed);
    if raw != 0 {
        unsafe {
            PostMessageW(raw as HWND, WM_APP_BAR_ZORDER, 0, 0);
        }
    }
}

pub(crate) fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn local_time_hms() -> String {
    unsafe {
        let mut st: SYSTEMTIME = zeroed();
        GetLocalTime(&mut st);
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
    }
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

enum ReportTarget {
    All,
    Device(Box<DeviceBattery>),
}

struct PollControl {
    interval_secs: u64,
    refresh_now: bool,
    stop: bool,
    history: Option<Arc<Mutex<history::BatteryHistory>>>,
    show_system_battery: bool,
    quiet_in_games: bool,
    probe_unknown_devices: bool,
    latest_devices: Vec<DeviceBattery>,
    latest_stats: HashMap<String, DeviceStats>,
    latest_time: String,
    legacy_ids: Vec<(String, String)>,
    report_requested: Option<ReportTarget>,
    paused_devices: HashMap<String, String>,
    disabled_providers: HashSet<String>,
    last_wake_refresh: Option<Instant>,
    wake_due: Option<Instant>,
    report: Option<(Vec<DeviceBattery>, HidReport)>,
}

struct AppState {
    config: AppConfig,
    tray: TrayManager,
    popup: Option<PopupWindow>,
    bar: Option<TaskbarWidget>,
    shared: Arc<(Mutex<PollControl>, Condvar)>,
    update_slot: Arc<Mutex<Option<(bool, UpdateCheckResult)>>>,
    available_update: Option<UpdateInfo>,
    install_slot: Arc<Mutex<Option<InstallResult>>>,
    update_installing: bool,
    update_retry_at: Option<Instant>,
    update_checking: bool,
    auto_install_failed_tag: Option<String>,
    report_pending: bool,
    hotkey_registered: bool,
    update_ready_token: Option<String>,
    update_cleanup_ticks: u8,
    last_balloon_release_url: Option<String>,
    last_poll_completed: Instant,
    bt_idle: providers::bluetooth::BtGamepadIdleTracker,
    last_exported_json: Option<String>,
    status_export_removed: bool,
}

struct HostState {
    app: RefCell<AppState>,
    pending: RefCell<Vec<(u32, WPARAM, LPARAM)>>,
    taskbar_created: u32,
}

fn should_auto_install_update(
    auto_check: bool,
    auto_install: bool,
    settings_open: bool,
    game_active: bool,
    busy: bool,
    available_tag: Option<&str>,
    failed_tag: Option<&str>,
) -> bool {
    let Some(tag) = available_tag else {
        return false;
    };
    auto_check && auto_install && !settings_open && !game_active && !busy && failed_tag != Some(tag)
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

fn should_hide_tray_icons(
    config: &AppConfig,
    widget_visible: bool,
    hotkey_registered: bool,
) -> bool {
    config.hide_tray_icons && (widget_visible || hotkey_registered)
}

fn bar_devices_for(visible: &[DeviceBattery], config: &AppConfig) -> Vec<DeviceBattery> {
    visible
        .iter()
        .filter(|device| match device.status {
            ChargeStatus::Disconnected => !config.hide_disconnected_bar,
            ChargeStatus::Sleeping => !config.hide_sleeping_bar,
            _ => true,
        })
        .filter(|device| {
            if !config.only_low_or_charging_bar {
                return true;
            }
            device.is_charging()
                || device
                    .percent
                    .is_some_and(|pct| pct <= config.low_threshold_for(&device.id))
        })
        .cloned()
        .collect()
}

impl AppState {
    fn start_update_check(&mut self, hwnd: HWND, manual: bool, delay_secs: u64) {
        if self.update_checking || self.update_installing {
            return;
        }
        self.update_checking = true;
        self.apply_latest_to_ui();
        let slot = Arc::clone(&self.update_slot);
        let hwnd_raw = hwnd as usize;
        thread::spawn(move || {
            if delay_secs > 0 {
                thread::sleep(Duration::from_secs(delay_secs));
            }
            let result = check_for_update();
            if let Ok(mut guard) = slot.lock() {
                *guard = Some((manual, result));
            }
            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_APP_UPDATE_RESULT, 0, 0);
            }
        });
    }

    fn handle_update_result(&mut self, hwnd: HWND) {
        self.update_checking = false;
        let payload = self
            .update_slot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        let Some((manual, result)) = payload else {
            return;
        };

        let s = tr();
        match result {
            UpdateCheckResult::UpdateAvailable(info) => {
                self.config.last_update_check_unix = unix_now_secs();
                self.save_config();
                let title = format!("{} ({})", s.update_avail_title, info.tag);
                self.update_retry_at = None;
                let will_auto_install = !manual && self.can_auto_install_tag(&info.tag);
                if manual {
                    if let Some(popup) = &mut self.popup {
                        popup.show_settings();
                    }
                } else if !will_auto_install
                    && !(self.config.quiet_in_games && taskbar_bar::is_fullscreen_game_active())
                {
                    self.last_balloon_release_url = Some(info.release_url.clone());
                    self.tray.show_info_balloon(&title, s.update_avail_body);
                }
                self.available_update = Some(info);
            }
            UpdateCheckResult::UpToDate { current, .. } => {
                self.config.last_update_check_unix = unix_now_secs();
                self.save_config();
                self.update_retry_at = None;
                self.available_update = None;
                if manual {
                    self.last_balloon_release_url = None;
                    let body = format!("{} (v{}).", s.update_uptodate_body, current);
                    self.tray.show_info_balloon(s.update_uptodate_title, &body);
                }
            }
            UpdateCheckResult::Failed => {
                self.update_retry_at = Some(Instant::now() + Duration::from_secs(900));
                if manual {
                    self.last_balloon_release_url = None;
                    self.tray
                        .show_info_balloon(s.update_failed_title, s.update_failed_body);
                }
            }
        }
        self.apply_latest_to_ui();
        if !manual {
            self.maybe_auto_install_update(hwnd);
        }
    }

    fn can_auto_install_tag(&self, tag: &str) -> bool {
        let popup_open = self
            .popup
            .as_ref()
            .is_some_and(PopupWindow::is_open_or_animating);
        should_auto_install_update(
            self.config.auto_check_updates,
            self.config.auto_install_updates,
            popup_open,
            false,
            self.update_checking || self.update_installing,
            Some(tag),
            self.auto_install_failed_tag.as_deref(),
        ) && !taskbar_bar::is_fullscreen_game_active()
    }

    fn maybe_auto_install_update(&mut self, hwnd: HWND) {
        let Some(tag) = self.available_update.as_ref().map(|u| u.tag.clone()) else {
            return;
        };
        if self.can_auto_install_tag(&tag) {
            self.start_install_update(hwnd);
        }
    }
    fn start_install_update(&mut self, hwnd: HWND) {
        if self.update_checking || self.update_installing {
            return;
        }
        let Some(info) = self.available_update.clone() else {
            return;
        };
        self.update_installing = true;
        self.apply_latest_to_ui();
        let slot = Arc::clone(&self.install_slot);
        let hwnd_raw = hwnd as usize;
        thread::spawn(move || {
            let result = install_update(&info);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(result);
            }
            unsafe { PostMessageW(hwnd_raw as HWND, WM_APP_SELF_UPDATE_DONE, 0, 0) };
        });
    }

    fn finish_install_update(&mut self, hwnd: HWND) {
        self.update_installing = false;
        let result = self
            .install_slot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(InstallResult::Restarting(handoff)) = result
            && handoff.commit()
        {
            self.handle_command(hwnd, CMD_EXIT, None);
        } else {
            self.auto_install_failed_tag = self.available_update.as_ref().map(|u| u.tag.clone());
            let s = tr();
            self.last_balloon_release_url = None;
            self.tray
                .show_info_balloon(s.update_install_failed_title, s.update_install_failed_body);
            self.apply_latest_to_ui();
        }
    }

    fn sync_poll_control(&self, refresh_now: bool) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut ctrl) = lock.lock() {
            ctrl.interval_secs = self.config.poll_interval_secs;
            ctrl.show_system_battery = self.config.show_system_battery;
            ctrl.quiet_in_games = self.config.quiet_in_games;
            ctrl.probe_unknown_devices = self.config.probe_unknown_devices;
            ctrl.paused_devices.clone_from(&self.config.paused_devices);
            ctrl.disabled_providers
                .clone_from(&self.config.disabled_providers);
            if refresh_now {
                ctrl.refresh_now = true;
            }
            cv.notify_all();
        }
    }

    fn trigger_refresh(&self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut ctrl) = lock.lock() {
            ctrl.refresh_now = true;
            cv.notify_all();
        }
    }

    fn update_poll_interval(&mut self, secs: u64) {
        self.config.poll_interval_secs = secs;
        self.save_config();
        self.sync_poll_control(false);
    }

    fn request_report(&mut self, target: ReportTarget) {
        let (lock, cv) = &*self.shared;
        if !self.report_pending
            && let Ok(mut ctrl) = lock.lock()
        {
            self.report_pending = true;
            ctrl.report_requested = Some(target);
            ctrl.refresh_now = true;
            cv.notify_all();
        }
    }

    fn toggle_device_polling(&mut self, id: &str) {
        if !crate::model::is_persistent_device_id(id) {
            return;
        }
        let (devices, _) = self.latest_all_devices();
        let Some(device) = devices.iter().find(|dev| dev.id == id) else {
            return;
        };
        if self.config.paused_devices.remove(id).is_none() {
            self.config
                .paused_devices
                .insert(id.to_owned(), device.name.clone());
        }
        self.save_config();
        {
            let (lock, cv) = &*self.shared;
            if let Ok(mut ctrl) = lock.lock() {
                ctrl.paused_devices.clone_from(&self.config.paused_devices);
                for dev in &mut ctrl.latest_devices {
                    if dev.id == id {
                        dev.status = if self.config.paused_devices.contains_key(id) {
                            ChargeStatus::Paused
                        } else {
                            ChargeStatus::Unknown
                        };
                    }
                }
                ctrl.refresh_now = true;
                cv.notify_all();
            }
        }
        self.apply_latest_to_ui();
    }

    fn finish_device_report(&mut self, hwnd: HWND) {
        self.report_pending = false;
        let (lock, _) = &*self.shared;
        let report = lock.lock().ok().and_then(|mut ctrl| ctrl.report.take());
        let Some((devices, report)) = report else {
            return;
        };
        let text = format_diagnostics(&self.config, &devices, &report);
        let s = tr();
        let url = diagnostics::device_issue_url(&devices);
        let mut saved_path = config::config_path()
            .map(|path| path.with_file_name("battray-diagnostics.txt"))
            .filter(|path| config::write_atomic(path, text.as_bytes()).is_ok());
        let copied = copy_text_to_clipboard(hwnd, &text);
        if !copied
            && saved_path.is_none()
            && let Some(path) = file_dialog::pick_save_file(
                hwnd,
                s.btn_report_device,
                "battray-diagnostics.txt",
                &[(s.filter_text, "*.txt")],
            )
            && config::write_atomic(&path, text.as_bytes()).is_ok()
        {
            saved_path = Some(path);
        }
        if !copied && saved_path.is_none() {
            self.last_balloon_release_url = None;
            self.tray
                .show_info_balloon(s.btn_report_device, s.backup_io_failed);
            return;
        }
        let body = format_report_dialog_body(copied, saved_path.as_deref(), s);
        let title = if copied {
            s.report_copied_title
        } else {
            s.btn_report_device
        };
        let open_github = unsafe {
            MessageBoxW(
                null_mut(),
                to_wide(&body).as_ptr(),
                to_wide(title).as_ptr(),
                MB_OKCANCEL | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST,
            ) == IDOK
        };
        if open_github {
            open_url_in_browser(&url);
        }
    }

    fn hide_tray_icons(&self) -> bool {
        should_hide_tray_icons(
            &self.config,
            self.bar.as_ref().is_some_and(TaskbarWidget::is_visible),
            self.hotkey_registered,
        )
    }

    fn acknowledge_update_ready(&mut self) {
        let has_entry_point = self.tray.has_visible_icons()
            || self.hotkey_registered
            || self.bar.as_ref().is_some_and(TaskbarWidget::is_visible);
        if self.popup.is_some()
            && has_entry_point
            && let Some(token) = self.update_ready_token.take()
        {
            signal_update_ready(&token);
        }
    }

    fn set_hotkey_registration(&mut self, hwnd: HWND, requested: bool) {
        self.hotkey_registered = sync_global_hotkey(hwnd, requested);
        if requested && !self.hotkey_registered {
            let s = tr();
            self.tray.show_info_balloon(s.hotkey_label, s.hotkey_failed);
        }
    }

    fn set_ui_font(&mut self, face: &str) {
        if self.config.ui_font != face {
            face.clone_into(&mut self.config.ui_font);
            self.save_and_refresh();
        }
    }

    fn set_language(&mut self, pref: LangPref) {
        self.config.language = pref;
        set_lang_pref(pref);
        self.save_and_refresh();
    }

    fn latest_all_devices(&self) -> (Vec<DeviceBattery>, String) {
        let (lock, _) = &*self.shared;
        match lock.lock() {
            Ok(ctrl) => {
                let mut devs = ctrl.latest_devices.clone();
                apply_user_device_prefs(&mut devs, &self.config);
                (devs, ctrl.latest_time.clone())
            }
            Err(_) => (Vec::new(), String::from("--:--:--")),
        }
    }

    fn has_active_bt_gamepad(&self) -> bool {
        let (lock, _) = &*self.shared;
        let Ok(ctrl) = lock.lock() else {
            return false;
        };
        ctrl.latest_devices.iter().any(|d| {
            d.kind == model::DeviceKind::Gamepad
                && d.connection == model::ConnectionType::Bluetooth
                && !d.is_inactive()
        })
    }

    fn save_config(&mut self) {
        if self.config.try_save().is_err() {
            self.last_balloon_release_url = None;
            let s = tr();
            self.tray
                .show_info_balloon(s.settings_title, s.backup_io_failed);
        }
    }

    fn save_and_refresh(&mut self) {
        self.save_config();
        self.apply_latest_to_ui();
    }

    fn apply_latest_to_ui(&mut self) {
        let (mut all_devices, updated, stats, legacy_ids) = {
            let (lock, _) = &*self.shared;
            let ctrl = lock.lock().unwrap_or_else(|error| error.into_inner());
            (
                ctrl.latest_devices.clone(),
                ctrl.latest_time.clone(),
                ctrl.latest_stats.clone(),
                ctrl.legacy_ids.clone(),
            )
        };
        if self.config.migrate_device_ids(&legacy_ids) {
            self.save_config();
            let (lock, _) = &*self.shared;
            if let Ok(mut ctrl) = lock.lock() {
                ctrl.paused_devices.clone_from(&self.config.paused_devices);
            }
        }
        apply_user_device_prefs(&mut all_devices, &self.config);
        let visible: Vec<DeviceBattery> = all_devices
            .into_iter()
            .filter(|d| !self.config.hidden_devices.contains(&d.id))
            .collect();

        update_status_export(
            &visible,
            &updated,
            self.config.export_status_json && updated != "--:--:--",
            &mut self.last_exported_json,
            &mut self.status_export_removed,
        );
        if let Some(ref mut bar) = self.bar {
            let bar_devs = bar_devices_for(&visible, &self.config);
            bar.update(&self.config, &bar_devs);
        }
        let hide_icons = self.hide_tray_icons();
        if self
            .tray
            .sync(&visible, &self.config, hide_icons, updated != "--:--:--")
        {
            self.last_balloon_release_url = None;
        }
        if let Some(ref mut popup) = self.popup {
            popup.update_data(
                &visible,
                &stats,
                &self.config,
                &updated,
                is_autostart_enabled(),
                self.hotkey_registered,
                self.available_update.as_ref(),
                self.update_checking,
                self.update_installing,
                taskbar_bar::taskbar_monitor_count(),
            );
        }
    }

    fn show_tray_menu(&mut self, hwnd: HWND) {
        if let Some(popup) = &mut self.popup {
            popup.hide();
        }
        let (devices, _) = self.latest_all_devices();
        let cmd = self.tray.show_context_menu(
            &self.config,
            &devices,
            self.available_update.as_ref(),
            self.update_checking,
            self.update_installing,
        );
        let device_id = (CMD_TOGGLE_DEVICE_BASE..=CMD_TOGGLE_DEVICE_MAX)
            .contains(&cmd)
            .then(|| devices.get((cmd - CMD_TOGGLE_DEVICE_BASE) as usize))
            .flatten()
            .map(|d| d.id.as_str());
        self.handle_command(hwnd, cmd, device_id);
    }
}

fn attach_cli_console() {
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn run_cli_version() {
    attach_cli_console();
    println!(
        "BatTray {} (native Rust + Win32) — https://github.com/MertBak/battray",
        env!("CARGO_PKG_VERSION")
    );
}

fn run_cli_help() {
    attach_cli_console();
    println!(
        "BatTray {} — Ultra-lightweight Windows taskbar battery monitor",
        env!("CARGO_PKG_VERSION")
    );
    println!();
    println!("Usage:");
    println!("  battray.exe                  Launch BatTray in the Windows taskbar");
    println!(
        "  battray.exe --probe [--json]  Scan connected wireless devices (human-readable or JSON)"
    );
    println!(
        "  battray.exe --dump-hid       List connected HID devices (VID:PID, UsagePage, report sizes) for bug reports"
    );
    println!("  battray.exe --diagnostics    Print version, config summary, probe & HID dump");
    println!("  battray.exe --check-update   Check GitHub Releases for a newer BatTray version");
    println!(
        "  battray.exe --reset-config   Reset config.ini to defaults (portable or %APPDATA%\\BatTray)"
    );
    println!("  battray.exe --version, -V    Print version information");
    println!("  battray.exe --help, -h       Show this help message");
}

fn run_cli_reset_config() {
    attach_cli_console();
    match reset_config_file() {
        Ok(path) => println!(
            "BatTray configuration reset to defaults: {}",
            path.display()
        ),
        Err(err) => {
            eprintln!("Unable to reset BatTray configuration: {err}");
            std::process::exit(1);
        }
    }
}

fn run_cli_check_update() {
    attach_cli_console();
    match check_for_update() {
        UpdateCheckResult::UpdateAvailable(info) => {
            println!(
                "Update available: BatTray {} (current: v{})",
                info.tag,
                updater::current_version()
            );
            println!("Download: {}", info.release_url);
        }
        UpdateCheckResult::UpToDate { current, latest } => {
            println!("BatTray v{} is up to date (latest: v{}).", current, latest);
        }
        UpdateCheckResult::Failed => {
            println!("Failed to check for updates (unable to reach GitHub).");
        }
    }
}

fn format_report_dialog_body(
    copied: bool,
    saved_path: Option<&std::path::Path>,
    s: &i18n::Strings,
) -> String {
    let base = if copied {
        s.report_copied_body
    } else {
        s.report_saved_body
    };
    match saved_path {
        Some(path) => format!("{base}\n\n{}", path.display()),
        None => base.to_owned(),
    }
}

fn format_hid_dump_report(entries: &[HidDeviceEntry]) -> String {
    use std::fmt::Write;

    let mut out = format!(
        "BatTray {} HID dump — {} interface(s) (no device paths or serial numbers):\r\n",
        updater::current_version(),
        entries.len()
    );
    for entry in entries {
        let product = if entry.product.is_empty() {
            "-"
        } else {
            &entry.product
        };
        let _ = writeln!(
            out,
            "  {} | {}\r",
            diagnostics::hid_collection(entry),
            diagnostics::one_line(product)
        );
    }
    out
}

fn copy_text_to_clipboard(owner: HWND, text: &str) -> bool {
    let wide = to_wide(text);
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            return false;
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(hmem);
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);
        if OpenClipboard(owner) == 0 {
            GlobalFree(hmem);
            return false;
        }
        let ok = EmptyClipboard() != 0 && !SetClipboardData(13, hmem).is_null();
        if !ok {
            GlobalFree(hmem);
        }
        CloseClipboard();
        ok
    }
}

fn run_cli_dump_hid() {
    attach_cli_console();
    let mut entries = enumerate_hid_devices();
    entries.sort_by_key(|e| (e.vid, e.pid, e.usage_page, e.usage));
    print!("{}", format_hid_dump_report(&entries));
}

fn sync_global_hotkey(hwnd: HWND, enabled: bool) -> bool {
    unsafe {
        UnregisterHotKey(hwnd, HOTKEY_ID_TOGGLE_POPUP);
        enabled
            && RegisterHotKey(
                hwnd,
                HOTKEY_ID_TOGGLE_POPUP,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                VK_B,
            ) != 0
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn devices_to_json(devices: &[DeviceBattery], updated: &str) -> String {
    let mut out = String::from("{\n");
    out.push_str(&format!(
        "  \"version\": \"{}\",\n",
        json_escape(updater::current_version())
    ));
    out.push_str(&format!("  \"updated\": \"{}\",\n", json_escape(updated)));
    out.push_str("  \"devices\": [");
    for (i, d) in devices.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('\n');
        let pct_str = d
            .percent
            .map(|p| p.to_string())
            .unwrap_or_else(|| "null".to_string());
        let (eta_str, eta_kind_str) = match d.eta_minutes {
            Some(BatteryEta::Measured(m)) => (m.to_string(), "\"measured\""),
            Some(BatteryEta::Estimated(m)) => (m.to_string(), "\"estimated\""),
            None => ("null".to_string(), "null"),
        };
        let since_str = d
            .since_charge_mins
            .map(|m| m.to_string())
            .unwrap_or_else(|| "null".to_string());
        out.push_str(&format!(
            "    {{\"id\": \"{}\", \"name\": \"{}\", \"kind\": \"{:?}\", \"connection\": \"{}\", \"percent\": {}, \"status\": \"{:?}\", \"eta_minutes\": {}, \"eta_type\": {}, \"since_charge_minutes\": {}}}",
            json_escape(&d.id),
            json_escape(&d.name),
            d.kind,
            json_escape(d.connection.label()),
            pct_str,
            d.status,
            eta_str,
            eta_kind_str,
            since_str
        ));
    }
    if !devices.is_empty() {
        out.push('\n');
    }
    out.push_str("  ]\n}\n");
    out
}

fn update_status_export(
    devices: &[DeviceBattery],
    updated: &str,
    enabled: bool,
    last_json: &mut Option<String>,
    removed: &mut bool,
) {
    let Some(path) = config::config_path().map(|path| path.with_file_name("status.json")) else {
        return;
    };
    if enabled {
        let json = devices_to_json(devices, updated);
        if last_json.as_deref() != Some(json.as_str())
            && config::write_atomic(&path, json.as_bytes()).is_ok()
        {
            *last_json = Some(json);
            *removed = false;
        }
    } else if last_json.take().is_some() || !*removed {
        let _ = std::fs::remove_file(path);
        *removed = true;
    }
}

fn format_diagnostics(cfg: &AppConfig, devices: &[DeviceBattery], report: &HidReport) -> String {
    use std::fmt::Write;

    let mut out = format!(
        "=== BatTray {} Diagnostics ===\r\nConfig: interval={}s | bar={} | style={} | scale={} | theme={} | tone={} | accent={} | glass={} | sys_batt={} | storage={}\r\n\r\n",
        env!("CARGO_PKG_VERSION"),
        cfg.poll_interval_secs,
        cfg.show_taskbar_bar,
        cfg.taskbar_style.as_str(),
        cfg.taskbar_scale.as_str(),
        cfg.theme.as_str(),
        cfg.taskbar_tone.as_str(),
        cfg.accent.as_str(),
        cfg.glass_effect,
        cfg.show_system_battery,
        if config::is_portable_mode() {
            "portable"
        } else {
            "appdata"
        },
    );
    let _ = writeln!(out, "Detected devices ({}):\r", devices.len());
    for d in devices {
        let pct = d
            .percent
            .map(|p| format!("{p}%"))
            .unwrap_or_else(|| "—".to_owned());
        let _ = writeln!(
            out,
            "  [{:?}] {} ({}) -> {} | {:?}\r",
            d.kind,
            diagnostics::one_line(&d.name),
            d.connection.label(),
            pct,
            d.status
        );
    }
    out.push_str("\r\n");
    out.push_str(&report.summary());
    out.push_str("\r\n");
    out.push_str(&format_hid_dump_report(report.interfaces()));
    out
}

fn load_cli_config() -> AppConfig {
    AppConfig::load().unwrap_or_else(|err| {
        eprintln!("Unable to read BatTray config.ini: {err}");
        std::process::exit(1);
    })
}

fn run_cli_diagnostics() {
    attach_cli_console();
    let cfg = load_cli_config();
    let mut poller = DevicePoller::new_ephemeral();
    let (devices, report) = diagnostics::capture(|| {
        poller.poll_all_with_flags(
            cfg.show_system_battery,
            cfg.probe_unknown_devices,
            &cfg.paused_devices,
            &cfg.disabled_providers,
        )
    });
    print!("{}", format_diagnostics(&cfg, &devices, &report));
}

fn run_cli_probe(as_json: bool) {
    attach_cli_console();
    let cfg = load_cli_config();
    let mut poller = DevicePoller::new_ephemeral();
    let t0 = Instant::now();
    let devs = poller.poll_all_with_flags(
        cfg.show_system_battery,
        cfg.probe_unknown_devices,
        &cfg.paused_devices,
        &cfg.disabled_providers,
    );
    if as_json {
        print!("{}", devices_to_json(&devs, &local_time_hms()));
        return;
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!("BatTray probe ({:.1} ms) — {} device(s):", ms, devs.len());
    for d in &devs {
        let pct = d
            .percent
            .map(|p| format!("{}%", p))
            .unwrap_or_else(|| "—".to_string());
        println!(
            "  [{:?}] {} ({}) -> {} | {:?} | id={}",
            d.kind,
            d.name,
            d.connection.label(),
            pct,
            d.status,
            d.id
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, token] = args.as_slice()
        && flag == "--apply-update"
    {
        std::process::exit(if apply_staged_update(token) { 0 } else { 1 });
    }
    let ready_token = match args.as_slice() {
        [wait, ready, token] if wait == "--wait-update" && ready == "--update-ready" => {
            Some(token.as_str())
        }
        _ => None,
    };
    let wait_update = args.iter().any(|a| a == "--wait-update");
    if !args.is_empty() && !wait_update {
        let mut handled_cli = false;
        let has_probe = args.iter().any(|a| a == "--probe");
        let has_json = args.iter().any(|a| a == "--json");
        let has_dump = args.iter().any(|a| a == "--dump-hid");
        for arg in &args {
            match arg.as_str() {
                "--version" | "-V" => {
                    run_cli_version();
                    return;
                }
                "--help" | "-h" => {
                    run_cli_help();
                    return;
                }
                "--reset-config" => {
                    run_cli_reset_config();
                    return;
                }
                "--check-update" => {
                    run_cli_check_update();
                    return;
                }
                "--diagnostics" => {
                    run_cli_diagnostics();
                    return;
                }
                "--probe" | "--dump-hid" | "--json" => handled_cli = true,
                _ => {}
            }
        }
        if handled_cli {
            if has_probe || has_json {
                run_cli_probe(has_json);
            }
            if has_dump {
                run_cli_dump_hid();
            }
            return;
        }
    }

    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // Ensure single running instance (retry up to 15s when relaunched via --wait-update)
    let mutex_name = to_wide("Local\\BatTray_SingleInstance_Mutex_v1");
    let mut hmutex = null_mut();
    let max_attempts = if wait_update { 60 } else { 1 };
    for attempt in 0..max_attempts {
        let candidate = unsafe { CreateMutexW(null(), 1, mutex_name.as_ptr()) };
        if candidate.is_null() {
            return;
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(candidate);
            }
            if attempt + 1 < max_attempts {
                thread::sleep(Duration::from_millis(250));
                continue;
            }
            return;
        }
        hmutex = candidate;
        break;
    }

    cleanup_old_binary();

    let mut config = match AppConfig::load() {
        Ok(config) => config,
        Err(err) => {
            let path_display = config::config_path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| String::from("%APPDATA%\\BatTray\\config.ini"));
            let message = to_wide(&format!(
                "{}\n\n{path_display}\n{err}",
                tr().backup_io_failed
            ));
            unsafe {
                CloseHandle(hmutex);
                MessageBoxW(
                    null_mut(),
                    message.as_ptr(),
                    to_wide("BatTray").as_ptr(),
                    MB_ICONERROR,
                );
            }
            return;
        }
    };
    let was_initialized = config.autostart_initialized;
    ensure_default_autostart(&mut config);
    set_lang_pref(config.language);

    let shared = Arc::new((
        Mutex::new(PollControl {
            interval_secs: config.poll_interval_secs,
            refresh_now: true,
            stop: false,
            history: None,
            show_system_battery: config.show_system_battery,
            quiet_in_games: config.quiet_in_games,
            probe_unknown_devices: config.probe_unknown_devices,
            latest_devices: Vec::new(),
            latest_stats: HashMap::new(),
            latest_time: String::from("--:--:--"),
            legacy_ids: Vec::new(),
            report_requested: None,
            paused_devices: config.paused_devices.clone(),
            disabled_providers: config.disabled_providers.clone(),
            last_wake_refresh: None,
            wake_due: None,
            report: None,
        }),
        Condvar::new(),
    ));

    unsafe {
        let hinst = GetModuleHandleW(null());
        let class_w = to_wide(MAIN_CLASS_NAME);
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(host_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, std::ptr::without_provenance::<u16>(1)),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_w.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class_w.as_ptr(),
            to_wide("BatTrayHost").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            if !hmutex.is_null() {
                CloseHandle(hmutex);
            }
            return;
        }

        let wm_taskbar_created = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());
        let hotkey_registered = sync_global_hotkey(hwnd, config.global_hotkey_enabled);
        let popup = PopupWindow::new(
            hwnd,
            &config,
            is_autostart_enabled(),
            hotkey_registered,
            taskbar_bar::taskbar_monitor_count(),
        );
        let mut bar = TaskbarWidget::new(hwnd, config.show_taskbar_bar);
        if let Some(ref mut b) = bar {
            b.update(&config, &[]);
        }
        let mut tray = TrayManager::new(hwnd);
        let hide_icons = should_hide_tray_icons(
            &config,
            bar.as_ref().is_some_and(TaskbarWidget::is_visible),
            hotkey_registered,
        );
        tray.sync(&[], &config, hide_icons, false);
        if config.global_hotkey_enabled && !hotkey_registered {
            let s = tr();
            tray.show_info_balloon(s.hotkey_label, s.hotkey_failed);
        }

        let cur_ver = env!("CARGO_PKG_VERSION");
        let mut startup_release_url = None;
        let version_changed = config.last_seen_version != cur_ver;
        if version_changed {
            if !config.last_seen_version.is_empty() {
                let s = tr();
                tray.show_info_balloon(
                    s.updated_title,
                    &format!("{} v{}", s.updated_body_prefix, cur_ver),
                );
                startup_release_url = Some(format!(
                    "https://github.com/MertBak/battray/releases/tag/v{}",
                    cur_ver
                ));
            }
            config.last_seen_version = cur_ver.to_string();
        }

        if args.iter().any(|arg| arg == "--update-failed") {
            let s = tr();
            startup_release_url = None;
            tray.show_info_balloon(s.update_install_failed_title, s.update_install_failed_body);
        }

        let mut app = AppState {
            config,
            tray,
            popup,
            bar,
            shared: Arc::clone(&shared),
            update_slot: Arc::new(Mutex::new(None)),
            available_update: None,
            install_slot: Arc::new(Mutex::new(None)),
            update_installing: false,
            update_retry_at: None,
            update_checking: false,
            auto_install_failed_tag: None,
            report_pending: false,
            hotkey_registered,
            update_ready_token: ready_token.map(str::to_owned),
            update_cleanup_ticks: if wait_update { 12 } else { 0 },
            last_balloon_release_url: startup_release_url,
            last_poll_completed: Instant::now() - Duration::from_secs(60),
            bt_idle: providers::bluetooth::BtGamepadIdleTracker::new(),
            last_exported_json: None,
            status_export_removed: false,
        };

        if version_changed || app.config.autostart_initialized != was_initialized {
            app.save_config();
        }

        // Silent background update check on startup (at most once every 6 hours)
        if app.config.auto_check_updates
            && is_update_check_due(
                unix_now_secs(),
                app.config.last_update_check_unix,
                UPDATE_CHECK_INTERVAL_SECS,
            )
        {
            app.start_update_check(hwnd, false, 6);
        }

        let host = Rc::new(HostState {
            app: RefCell::new(app),
            pending: RefCell::new(Vec::new()),
            taskbar_created: wm_taskbar_created,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&host) as isize);
        host.app.borrow_mut().acknowledge_update_ready();
        HOST_HWND_GLOBAL.store(hwnd as usize, Ordering::Relaxed);

        // Keep a lightweight WinEvent hook active so Z-order reasserts even if rustyfiles starts after BatTray
        let win_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_CAPTUREEND,
            null_mut(),
            Some(shell_win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );

        // Lightweight anchor check timer (handles tray width shifts, DPI/theme updates, Explorer restarts)
        SetTimer(hwnd, TIMER_BAR_ANCHOR, 500, None);

        // Wait on the condition variable between polls and wake deadlines
        let worker_shared = Arc::clone(&shared);
        let poll_stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&poll_stop);
        let hwnd_raw = hwnd as usize;
        let worker = thread::spawn(move || {
            crate::hid_util::set_poll_stop(worker_stop);
            let history = history::BatteryHistory::load();
            let mut warn_history = history.is_ephemeral();
            let mut poller = DevicePoller::new(history);
            if let Ok(mut ctrl) = worker_shared.0.lock() {
                ctrl.history = Some(poller.history_handle());
            }
            let mut watchers = providers::wake_events::Watchers::default();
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
            loop {
                let (include_sys, probe_unknown, paused, disabled, report_requested) = {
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
                watchers.reconcile(poller.take_wake_inventory(), Arc::clone(&wake));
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
                        for dev in &mut devices {
                            if ctrl.paused_devices.contains_key(&dev.id) {
                                dev.status = ChargeStatus::Paused;
                            }
                        }
                        ctrl.latest_devices = devices;
                        ctrl.latest_stats = stats;
                        ctrl.latest_time = ts;
                        ctrl.legacy_ids = legacy_ids;
                    }
                }
                if PostMessageW(
                    hwnd_raw as HWND,
                    WM_APP_POLL_DONE,
                    usize::from(warn_history),
                    0,
                ) != 0
                {
                    warn_history = false;
                }
                if report_ready {
                    PostMessageW(hwnd_raw as HWND, WM_APP_DEVICE_REPORT, 0, 0);
                }

                let (lock, cv) = &*worker_shared;
                let Ok(mut ctrl) = lock.lock() else { break };
                let started_waiting = Instant::now();
                while !ctrl.stop && !ctrl.refresh_now {
                    let base_secs = ctrl.interval_secs.max(10);
                    let game_active = ctrl.quiet_in_games
                        && base_secs < QUIET_GAME_POLL_MIN_SECS
                        && taskbar_bar::is_fullscreen_game_active();
                    let eff_secs =
                        effective_poll_interval_secs(base_secs, ctrl.quiet_in_games, game_active);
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
                if ctrl.stop {
                    break;
                }
            }
            poller.flush_history();
            drop(watchers);
        });

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        poll_stop.store(true, Ordering::Relaxed);
        let mut exit_json = None;
        let mut exit_removed = false;
        update_status_export(&[], "", false, &mut exit_json, &mut exit_removed);
        sync_global_hotkey(hwnd, false);
        KillTimer(hwnd, TIMER_BAR_ANCHOR);
        KillTimer(hwnd, TIMER_BAR_SETTLE);
        HOST_HWND_GLOBAL.store(0, Ordering::Relaxed);
        if !win_hook.is_null() {
            UnhookWinEvent(win_hook);
        }

        {
            let (lock, cv) = &*shared;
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

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let mut app = host.app.borrow_mut();
        if let Some(ref mut bar) = app.bar {
            bar.hide();
        }
        app.tray.remove_all();
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
        if !hmutex.is_null() {
            CloseHandle(hmutex);
        }
    }
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const HostState };
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let host = unsafe { &*ptr };
    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    let taskbar_created = host.taskbar_created != 0 && msg == host.taskbar_created;
    let Ok(mut app) = host.app.try_borrow_mut() else {
        // File dialogs and shell menus dispatch their own messages while a command is active.
        if msg == WM_QUERYENDSESSION {
            return 1;
        }
        if taskbar_created
            || matches!(
                msg,
                WM_APP_POLL_DONE
                    | WM_APP_UPDATE_RESULT
                    | WM_APP_SELF_UPDATE_DONE
                    | WM_APP_DEVICE_REPORT
                    | WM_APP_POPUP_DEVICE_ACTION
                    | WM_APP_POPUP_PIN_DEVICE
                    | WM_APP_POPUP_COMMAND
                    | WM_APP_BAR_ZORDER
                    | WM_DEVICECHANGE
                    | WM_POWERBROADCAST
                    | WM_SETTINGCHANGE
                    | WM_DISPLAYCHANGE
                    | WM_ENDSESSION
            )
        {
            let mut pending = host.pending.borrow_mut();
            let message = (msg, wparam, 0);
            if msg == WM_APP_POPUP_COMMAND || !pending.contains(&message) {
                pending.push(message);
            }
            return 0;
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    let result = dispatch_host_message(&mut app, hwnd, msg, wparam, lparam, taskbar_created);
    drop(app);
    for (msg, wparam, lparam) in host.pending.take() {
        unsafe { PostMessageW(hwnd, msg, wparam, lparam) };
    }
    result
}

fn dispatch_host_message(
    app: &mut AppState,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    taskbar_created: bool,
) -> LRESULT {
    if taskbar_created {
        let (all_devices, _) = app.latest_all_devices();
        let visible: Vec<DeviceBattery> = all_devices
            .into_iter()
            .filter(|d| !app.config.hidden_devices.contains(&d.id))
            .collect();
        app.bar = TaskbarWidget::new(hwnd, app.config.show_taskbar_bar);
        if let Some(ref mut bar) = app.bar {
            let bar_devs = bar_devices_for(&visible, &app.config);
            bar.update(&app.config, &bar_devs);
        }
        let hide_icons = app.hide_tray_icons();
        app.tray.rebuild_all(&visible, &app.config, hide_icons);
        app.acknowledge_update_ready();
        return 0;
    }

    match msg {
        WM_HOTKEY => {
            if wparam == HOTKEY_ID_TOGGLE_POPUP as usize {
                if let Some(ref mut popup) = app.popup {
                    popup.toggle();
                }
                if app.last_poll_completed.elapsed() > Duration::from_secs(5) {
                    app.trigger_refresh();
                }
            }
            0
        }
        WM_APP_DEVICE_REPORT => {
            app.finish_device_report(hwnd);
            0
        }
        WM_APP_POLL_DONE => {
            app.last_poll_completed = Instant::now();
            app.apply_latest_to_ui();
            if wparam != 0 {
                app.last_balloon_release_url = None;
                app.tray
                    .show_info_balloon("BatTray", tr().history_unavailable);
            }
            app.acknowledge_update_ready();
            app.maybe_auto_install_update(hwnd);
            if app.config.auto_check_updates
                && app
                    .update_retry_at
                    .is_none_or(|retry| Instant::now() >= retry)
                && !app.update_checking
                && is_update_check_due(
                    unix_now_secs(),
                    app.config.last_update_check_unix,
                    UPDATE_CHECK_INTERVAL_SECS,
                )
            {
                app.start_update_check(hwnd, false, 0);
            }
            0
        }
        WM_APP_UPDATE_RESULT => {
            app.handle_update_result(hwnd);
            0
        }
        WM_APP_SELF_UPDATE_DONE => {
            app.finish_install_update(hwnd);
            0
        }
        WM_APP_BAR_ZORDER => {
            if let Some(ref mut bar) = app.bar {
                bar.reassert_zorder();
            }
            unsafe {
                SetTimer(hwnd, TIMER_BAR_SETTLE, 45, None);
            }
            0
        }
        WM_APP_TRAY_CALLBACK => {
            let ev = (lparam & 0xFFFF) as u32;
            match ev {
                WM_LBUTTONUP | NIN_SELECT | NIN_KEYSELECT => {
                    if let Some(ref mut popup) = app.popup {
                        popup.toggle();
                    }
                    if app.last_poll_completed.elapsed() > Duration::from_secs(5) {
                        app.trigger_refresh();
                    }
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => app.show_tray_menu(hwnd),
                WM_MBUTTONUP => app.trigger_refresh(),
                NIN_BALLOONUSERCLICK => {
                    if let Some(url) = app.last_balloon_release_url.take() {
                        if app
                            .available_update
                            .as_ref()
                            .is_some_and(|info| info.release_url == url)
                        {
                            if let Some(popup) = &mut app.popup {
                                popup.show_settings();
                            }
                        } else {
                            open_url_in_browser(&url);
                        }
                    }
                }
                _ => {}
            }
            0
        }
        WM_APP_BAR_LEFT_CLICK => {
            if let Some(ref mut popup) = app.popup {
                popup.toggle();
            }
            if app.last_poll_completed.elapsed() > Duration::from_secs(5) {
                app.trigger_refresh();
            }
            0
        }
        WM_APP_BAR_RIGHT_CLICK => {
            app.show_tray_menu(hwnd);
            0
        }
        WM_APP_BAR_MIDDLE_CLICK | WM_APP_POPUP_REFRESH => {
            app.trigger_refresh();
            0
        }
        WM_APP_POPUP_TOGGLE_BAR => {
            if app.config.hide_tray_icons {
                return 0;
            }
            app.config.show_taskbar_bar = !app.config.show_taskbar_bar;
            app.save_and_refresh();
            0
        }
        WM_APP_POPUP_PIN_DEVICE => {
            while let Some(dev_id) = app
                .popup
                .as_mut()
                .and_then(PopupWindow::take_clicked_pin_device_id)
            {
                if !crate::model::is_persistent_device_id(&dev_id) {
                    continue;
                }
                if app.config.pinned_device_id.as_deref() == Some(dev_id.as_str()) {
                    app.config.pinned_device_id = None;
                } else {
                    app.config.pinned_device_id = Some(dev_id);
                }
                app.save_and_refresh();
            }
            0
        }
        WM_APP_POPUP_DEVICE_ACTION => {
            while let Some((command, device_id)) =
                app.popup.as_mut().and_then(PopupWindow::take_device_action)
            {
                app.handle_command(hwnd, command, Some(&device_id));
            }
            0
        }
        WM_APP_POPUP_COMMAND => {
            app.handle_command(hwnd, (wparam & 0xFFFF) as u32, None);
            0
        }
        WM_COMMAND => {
            app.handle_command(hwnd, (wparam & 0xFFFF) as u32, None);
            0
        }
        WM_DEVICECHANGE => {
            if wparam == DBT_DEVNODES_CHANGED as usize {
                unsafe {
                    SetTimer(hwnd, TIMER_DEVCHANGE_DEBOUNCE, 1500, None);
                }
            }
            0
        }
        WM_POWERBROADCAST => {
            if wparam == PBT_APMRESUMEAUTOMATIC as usize {
                unsafe {
                    SetTimer(hwnd, TIMER_DEVCHANGE_DEBOUNCE, 2000, None);
                }
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_DEVCHANGE_DEBOUNCE {
                unsafe {
                    KillTimer(hwnd, TIMER_DEVCHANGE_DEBOUNCE);
                }
                app.trigger_refresh();
            } else if wparam == TIMER_BAR_SETTLE {
                unsafe {
                    KillTimer(hwnd, TIMER_BAR_SETTLE);
                }
                if let Some(ref mut bar) = app.bar {
                    bar.reassert_zorder();
                }
            } else if wparam == TIMER_BAR_ANCHOR {
                if app.update_cleanup_ticks > 0 {
                    cleanup_current_update_artifacts();
                    app.update_cleanup_ticks -= 1;
                }
                let alive = app.bar.as_ref().is_some_and(|b| b.is_alive());
                if !alive && app.config.show_taskbar_bar {
                    if let Some(bar) = TaskbarWidget::new(hwnd, true) {
                        app.bar = Some(bar);
                        app.apply_latest_to_ui();
                    }
                } else if app.bar.as_ref().is_some_and(|b| b.has_dead_extra_bars()) {
                    app.apply_latest_to_ui();
                } else if let Some(ref mut bar) = app.bar {
                    bar.tick_anchor();
                }
                let hide_icons = app.hide_tray_icons();
                if app.tray.needs_visibility_sync(hide_icons) {
                    let (all, _) = app.latest_all_devices();
                    let visible = all
                        .into_iter()
                        .filter(|d| !app.config.hidden_devices.contains(&d.id))
                        .collect::<Vec<_>>();
                    app.tray.sync(&visible, &app.config, hide_icons, false);
                }
                if app.config.bt_idle_disconnect_mins > 0
                    && !app.config.disabled_providers.contains("bluetooth")
                {
                    let has_bt_gamepad = app.has_active_bt_gamepad();
                    if app
                        .bt_idle
                        .tick(app.config.bt_idle_disconnect_mins, has_bt_gamepad)
                    {
                        std::thread::spawn(|| {
                            for (_name, addr) in
                                providers::bluetooth::connected_bt_gamepad_addresses()
                            {
                                providers::bluetooth::disconnect_bt_device(addr);
                            }
                        });
                    }
                }
                app.acknowledge_update_ready();
                app.maybe_auto_install_update(hwnd);
            }
            0
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            app.apply_latest_to_ui();
            0
        }
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if wparam != 0 {
                if let Some(ref mut bar) = app.bar {
                    bar.hide();
                }
                app.tray.remove_all();
                let (lock, cv) = &*app.shared;
                if let Ok(mut ctrl) = lock.lock() {
                    ctrl.stop = true;
                    cv.notify_all();
                }
                unsafe {
                    PostQuitMessage(0);
                }
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChargeStatus, ConnectionType, DeviceKind};

    #[test]
    fn report_dialog_body_covers_clipboard_and_saved_file_states() {
        let s = i18n::strings_for(i18n::Lang::En);
        let path = std::path::Path::new(r"C:\Temp\battray-diagnostics.txt");
        let copied_with_path = format_report_dialog_body(true, Some(path), s);
        assert!(copied_with_path.contains(s.report_copied_body));
        assert!(copied_with_path.contains(r"C:\Temp\battray-diagnostics.txt"));

        assert_eq!(
            format_report_dialog_body(true, None, s),
            s.report_copied_body
        );

        let saved_only = format_report_dialog_body(false, Some(path), s);
        assert!(saved_only.contains(s.report_saved_body));
        assert!(saved_only.contains(r"C:\Temp\battray-diagnostics.txt"));
        assert!(!saved_only.contains(s.report_copied_body));
    }

    #[test]
    fn auto_install_update_respects_opt_in_guards_and_failed_tag() {
        assert!(should_auto_install_update(
            true,
            true,
            false,
            false,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            false,
            true,
            false,
            false,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            false,
            false,
            false,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            true,
            true,
            false,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            true,
            false,
            true,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            true,
            false,
            false,
            true,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            true,
            false,
            false,
            false,
            Some("v2.21.0"),
            Some("v2.21.0")
        ));
        assert!(should_auto_install_update(
            true,
            true,
            false,
            false,
            false,
            Some("v2.21.1"),
            Some("v2.21.0")
        ));
    }

    #[test]
    fn quiet_game_polling_slows_only_while_fullscreen_game_is_active() {
        assert_eq!(effective_poll_interval_secs(30, true, true), 300);
        assert_eq!(effective_poll_interval_secs(30, true, false), 30);
        assert_eq!(effective_poll_interval_secs(30, false, true), 30);
        assert_eq!(effective_poll_interval_secs(600, true, true), 600);
    }

    #[test]
    fn widget_only_mode_keeps_an_accessible_entry_point() {
        let mut config = AppConfig {
            hide_tray_icons: true,
            ..Default::default()
        };
        assert!(!should_hide_tray_icons(&config, false, false));
        assert!(should_hide_tray_icons(&config, true, false));
        assert!(should_hide_tray_icons(&config, false, true));
        config.hide_tray_icons = false;
        assert!(!should_hide_tray_icons(&config, true, true));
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

    #[test]
    fn bar_filters_only_the_requested_connection_states() {
        use ChargeStatus::{Discharging, Disconnected, Paused, Sleeping, Unknown};

        let devices: Vec<_> = [Disconnected, Sleeping, Paused, Unknown, Discharging]
            .into_iter()
            .map(|status| DeviceBattery {
                id: format!("{status:?}"),
                name: "Test".into(),
                kind: DeviceKind::Gamepad,
                connection: ConnectionType::Bluetooth,
                percent: None,
                status,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            })
            .collect();
        let statuses = |config: &AppConfig| {
            bar_devices_for(&devices, config)
                .into_iter()
                .map(|device| device.status)
                .collect::<Vec<_>>()
        };
        let mut config = AppConfig::default();
        assert_eq!(
            statuses(&config),
            [Disconnected, Sleeping, Paused, Unknown, Discharging]
        );
        config.hide_disconnected_bar = true;
        assert_eq!(statuses(&config), [Sleeping, Paused, Unknown, Discharging]);
        config.hide_sleeping_bar = true;
        assert_eq!(statuses(&config), [Paused, Unknown, Discharging]);
        config.hide_disconnected_bar = false;
        assert_eq!(
            statuses(&config),
            [Disconnected, Paused, Unknown, Discharging]
        );

        let filtered_devs = vec![
            DeviceBattery {
                id: "high".into(),
                name: "High".into(),
                kind: DeviceKind::Mouse,
                connection: ConnectionType::Wireless24G,
                percent: Some(85),
                status: ChargeStatus::Discharging,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            },
            DeviceBattery {
                id: "low".into(),
                name: "Low".into(),
                kind: DeviceKind::Mouse,
                connection: ConnectionType::Wireless24G,
                percent: Some(15),
                status: ChargeStatus::Discharging,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            },
            DeviceBattery {
                id: "chg".into(),
                name: "Charging".into(),
                kind: DeviceKind::Headset,
                connection: ConnectionType::Usb,
                percent: Some(60),
                status: ChargeStatus::Charging,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            },
        ];
        let only_low_cfg = AppConfig {
            only_low_or_charging_bar: true,
            ..Default::default()
        };
        let ids: Vec<String> = bar_devices_for(&filtered_devs, &only_low_cfg)
            .into_iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(ids, vec!["low", "chg"]);
    }

    #[test]
    fn serializes_devices_to_valid_json() {
        let devs = vec![DeviceBattery {
            id: "razer:00c1".into(),
            name: "Razer \"Viper\" V3 Pro".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: Some(54),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: Some(BatteryEta::Measured(2400)),
            since_charge_mins: Some(120),
            battery_parts: None,
            history_points: vec![56, 55, 54],
            last_seen: Instant::now(),
        }];
        let json = devices_to_json(&devs, "16:25:00");
        assert!(json.contains("\"version\":"));
        assert!(json.contains("\"Razer \\\"Viper\\\" V3 Pro\""));
        assert!(json.contains("\"eta_minutes\": 2400"));
        assert!(json.contains("\"eta_type\": \"measured\""));
        assert!(json.contains("\"since_charge_minutes\": 120"));
    }
}
