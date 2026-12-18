#![windows_subsystem = "windows"]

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
mod taskbar_bar;
mod tray;
mod updater;

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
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
    GetWindowLongPtrW, IsWindow, KillTimer, LoadIconW, MSG, PBT_APMRESUMEAUTOMATIC, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetTimer, SetWindowLongPtrW,
    TranslateMessage, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_COMMAND, WM_DESTROY,
    WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_HOTKEY, WM_LBUTTONUP, WM_MBUTTONUP,
    WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW,
};

use config::{
    AccentPref, AppConfig, TaskbarPosition, TaskbarScale, TaskbarStyle, ThemePref,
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
    CMD_ACCENT_ROSE, CMD_CHECK_UPDATES, CMD_CLEAR_SOUND, CMD_DEV_DOWN_BASE, CMD_DEV_DOWN_MAX,
    CMD_DEV_HIDE_BASE, CMD_DEV_HIDE_MAX, CMD_DEV_ICON_BASE, CMD_DEV_ICON_MAX, CMD_DEV_RENAME_BASE,
    CMD_DEV_RENAME_MAX, CMD_DEV_RESET_NAME_BASE, CMD_DEV_RESET_NAME_MAX, CMD_DEV_THRESH_BASE,
    CMD_DEV_THRESH_MAX, CMD_DEV_UP_BASE, CMD_DEV_UP_MAX, CMD_EXIT, CMD_EXPORT_CONFIG,
    CMD_FONT_CHOOSE, CMD_FONT_PRESET_BASE, CMD_FONT_PRESET_MAX, CMD_IMPORT_CONFIG, CMD_INTERVAL_30,
    CMD_INTERVAL_60, CMD_INTERVAL_180, CMD_INTERVAL_300, CMD_LANG_AUTO, CMD_LANG_DE, CMD_LANG_EN,
    CMD_LANG_ES, CMD_LANG_JA, CMD_LANG_RU, CMD_LANG_TR, CMD_LANG_ZH, CMD_LOW_THRESH_10,
    CMD_LOW_THRESH_15, CMD_LOW_THRESH_20, CMD_LOW_THRESH_30, CMD_MONITOR_BASE, CMD_MONITOR_MAX,
    CMD_OFFSET_0, CMD_OFFSET_M20, CMD_OFFSET_M40, CMD_OFFSET_P20, CMD_OFFSET_P40,
    CMD_OPEN_SETTINGS, CMD_OPEN_UPDATE, CMD_PAUSE_DEVICE_POLL, CMD_PICK_SOUND, CMD_POS_LEFT,
    CMD_POS_RIGHT, CMD_REFRESH, CMD_REPORT_DEVICE, CMD_REPORT_SELECTED_DEVICE, CMD_SCALE_LARGE,
    CMD_SCALE_NORMAL, CMD_SCALE_SMALL, CMD_STYLE_COMPACT, CMD_STYLE_FULL, CMD_STYLE_PERCENT,
    CMD_TEST_NOTIFY, CMD_THEME_AUTO, CMD_THEME_DARK, CMD_THEME_LIGHT, CMD_THEME_OLED,
    CMD_TOGGLE_AUTO_UPDATE, CMD_TOGGLE_AUTOSTART, CMD_TOGGLE_BAR, CMD_TOGGLE_BAR_PILL,
    CMD_TOGGLE_COMPACT, CMD_TOGGLE_CONNECT_NOTIFY, CMD_TOGGLE_DEVICE_BASE, CMD_TOGGLE_DEVICE_MAX,
    CMD_TOGGLE_EXPORT_JSON, CMD_TOGGLE_FULL_NOTIFY, CMD_TOGGLE_GLASS, CMD_TOGGLE_HIDE_DISCONNECTED,
    CMD_TOGGLE_HIDE_SLEEPING, CMD_TOGGLE_HIDE_TRAY, CMD_TOGGLE_HOTKEY, CMD_TOGGLE_MONOCHROME,
    CMD_TOGGLE_MULTI, CMD_TOGGLE_NOTIFY, CMD_TOGGLE_QUIET_GAMES, CMD_TOGGLE_REPEAT_CRITICAL,
    CMD_TOGGLE_SOUND, CMD_TOGGLE_SYS_BATTERY, CMD_UNHIDE_ALL_DEVICES, CMD_UNPIN, TrayManager,
    WM_APP_TRAY_CALLBACK,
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

fn to_wide(s: &str) -> Vec<u16> {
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
    show_system_battery: bool,
    latest_devices: Vec<DeviceBattery>,
    latest_stats: HashMap<String, DeviceStats>,
    latest_time: String,
    legacy_ids: Vec<(String, String)>,
    report_requested: Option<ReportTarget>,
    paused_devices: HashMap<String, String>,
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
    report_pending: bool,
    hotkey_registered: bool,
    update_ready_token: Option<String>,
    update_cleanup_ticks: u8,
    last_balloon_release_url: Option<String>,
    last_poll_completed: Instant,
}

struct HostState {
    app: RefCell<AppState>,
    pending: RefCell<Vec<(u32, WPARAM, LPARAM)>>,
    taskbar_created: u32,
}

fn next_wake_deadline(last: Option<Instant>, pending: Option<Instant>, now: Instant) -> Instant {
    let due = last.map_or(now, |last| now.max(last + Duration::from_secs(2)));
    pending.map_or(due, |pending| pending.min(due))
}

fn bar_devices_for(visible: &[DeviceBattery], config: &AppConfig) -> Vec<DeviceBattery> {
    visible
        .iter()
        .filter(|device| match device.status {
            ChargeStatus::Disconnected => !config.hide_disconnected_bar,
            ChargeStatus::Sleeping => !config.hide_sleeping_bar,
            _ => true,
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

    fn handle_update_result(&mut self) {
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
                self.config.save();
                let title = format!("{} ({})", s.update_avail_title, info.tag);
                self.update_retry_at = None;
                if manual {
                    if let Some(popup) = &mut self.popup {
                        popup.show_settings();
                    }
                } else if !(self.config.quiet_in_games && taskbar_bar::is_fullscreen_game_active())
                {
                    self.last_balloon_release_url = Some(info.release_url.clone());
                    self.tray.show_info_balloon(&title, s.update_avail_body);
                }
                self.available_update = Some(info);
            }
            UpdateCheckResult::UpToDate { current, .. } => {
                self.config.last_update_check_unix = unix_now_secs();
                self.config.save();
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
            let s = tr();
            self.last_balloon_release_url = None;
            self.tray
                .show_info_balloon(s.update_install_failed_title, s.update_install_failed_body);
            self.apply_latest_to_ui();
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
        self.config.save();
        let (lock, cv) = &*self.shared;
        if let Ok(mut ctrl) = lock.lock() {
            ctrl.interval_secs = secs;
            cv.notify_all();
        }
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
        self.config.save();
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
        if copy_text_to_clipboard(hwnd, &text) {
            self.last_balloon_release_url = None;
            self.tray
                .show_info_balloon(s.report_copied_title, s.report_copied_body);
        } else if let Some(path) = file_dialog::pick_save_file(
            hwnd,
            s.btn_report_device,
            "battray-diagnostics.txt",
            &[(s.filter_text, "*.txt")],
        ) {
            let _ = config::write_atomic(&path, text.as_bytes());
        }
        open_url_in_browser(&url);
    }

    fn acknowledge_update_ready(&mut self) {
        let has_entry_point = self.tray.has_icons()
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
            self.config.save();
            self.apply_latest_to_ui();
        }
    }

    fn set_language(&mut self, pref: LangPref) {
        self.config.language = pref;
        set_lang_pref(pref);
        self.config.save();
        self.apply_latest_to_ui();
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
            self.config.save();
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
        );
        if self
            .tray
            .sync(&visible, &self.config, updated != "--:--:--")
        {
            self.last_balloon_release_url = None;
        }
        if let Some(ref mut bar) = self.bar {
            bar.set_appearance(&self.config);
            let bar_devs = bar_devices_for(&visible, &self.config);
            bar.update_devices(&bar_devs);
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

    fn handle_command(&mut self, hwnd: HWND, cmd: u32, device_id: Option<&str>) {
        match cmd {
            CMD_REFRESH => self.trigger_refresh(),
            CMD_OPEN_SETTINGS => {
                if let Some(ref mut popup) = self.popup {
                    popup.show_settings();
                }
            }
            CMD_OPEN_UPDATE => self.start_install_update(hwnd),
            CMD_REPORT_DEVICE => self.request_report(ReportTarget::All),
            CMD_REPORT_SELECTED_DEVICE => {
                let (lock, _) = &*self.shared;
                let device = device_id.and_then(|id| {
                    let ctrl = lock.lock().ok()?;
                    ctrl.latest_devices.iter().find(|dev| dev.id == id).cloned()
                });
                if let Some(device) = device {
                    self.request_report(ReportTarget::Device(Box::new(device)));
                }
            }
            CMD_PAUSE_DEVICE_POLL => {
                if let Some(id) = device_id {
                    self.toggle_device_polling(id);
                }
            }
            CMD_STYLE_FULL => {
                self.config.taskbar_style = TaskbarStyle::Full;
                self.config.compact_bar = false;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_STYLE_COMPACT => {
                self.config.taskbar_style = TaskbarStyle::Compact;
                self.config.compact_bar = true;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_STYLE_PERCENT => {
                self.config.taskbar_style = TaskbarStyle::PercentOnly;
                self.config.compact_bar = false;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_HOTKEY => {
                self.set_hotkey_registration(hwnd, !self.hotkey_registered);
                self.config.global_hotkey_enabled = self.hotkey_registered;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_EXPORT_JSON => {
                self.config.export_status_json = !self.config.export_status_json;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_THEME_AUTO => {
                self.config.theme = ThemePref::Auto;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_THEME_DARK => {
                self.config.theme = ThemePref::Dark;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_THEME_LIGHT => {
                self.config.theme = ThemePref::Light;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_THEME_OLED => {
                self.config.theme = ThemePref::Oled;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_ACCENT_AUTO => {
                self.config.accent = AccentPref::Auto;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_ACCENT_CYAN => {
                self.config.accent = AccentPref::Cyan;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_ACCENT_PURPLE => {
                self.config.accent = AccentPref::Purple;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_ACCENT_GREEN => {
                self.config.accent = AccentPref::Green;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_ACCENT_ORANGE => {
                self.config.accent = AccentPref::Orange;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_ACCENT_ROSE => {
                self.config.accent = AccentPref::Rose;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_GLASS => {
                self.config.glass_effect = !self.config.glass_effect;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_HIDE_SLEEPING => {
                self.config.hide_sleeping_bar = !self.config.hide_sleeping_bar;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_HIDE_DISCONNECTED => {
                self.config.hide_disconnected_bar = !self.config.hide_disconnected_bar;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_HIDE_TRAY => {
                self.config.hide_tray_icons = !self.config.hide_tray_icons;
                if self.config.hide_tray_icons {
                    self.config.show_taskbar_bar = true;
                }
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_FONT_PRESET_BASE..=CMD_FONT_PRESET_MAX => {
                let face = font::PRESETS[(cmd - CMD_FONT_PRESET_BASE) as usize];
                self.set_ui_font(face);
            }
            CMD_FONT_CHOOSE => {
                if let Some(face) = font::choose_family(hwnd, &self.config.ui_font) {
                    self.set_ui_font(&face);
                }
                if let Some(popup) = &mut self.popup {
                    popup.show_settings();
                }
            }
            CMD_SCALE_SMALL => {
                self.config.taskbar_scale = TaskbarScale::Small;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_SCALE_NORMAL => {
                self.config.taskbar_scale = TaskbarScale::Normal;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_SCALE_LARGE => {
                self.config.taskbar_scale = TaskbarScale::Large;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_BAR_PILL => {
                self.config.taskbar_pill_bg = !self.config.taskbar_pill_bg;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_CONNECT_NOTIFY => {
                self.config.connect_notify = !self.config.connect_notify;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_REPEAT_CRITICAL => {
                self.config.repeat_critical_notify = !self.config.repeat_critical_notify;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_PICK_SOUND => {
                let s = tr();
                if let Some(path) = file_dialog::pick_open_file(
                    hwnd,
                    s.custom_sound_label,
                    &[(s.filter_wav, "*.wav"), (s.filter_all, "*.*")],
                ) {
                    self.config.custom_sound_path = path.to_string_lossy().to_string();
                    self.config.low_battery_sound = true;
                    self.config.save();
                    tray::play_alert_sound(&self.config.custom_sound_path);
                    self.apply_latest_to_ui();
                }
            }
            CMD_CLEAR_SOUND => {
                self.config.custom_sound_path.clear();
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TEST_NOTIFY => {
                tray::play_alert_sound(&self.config.custom_sound_path);
                let s = tr();
                self.last_balloon_release_url = None;
                self.tray
                    .show_info_balloon(s.test_notify_title, s.test_notify_body);
            }
            CMD_UNHIDE_ALL_DEVICES => {
                self.config.hidden_devices.clear();
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_EXPORT_CONFIG => {
                let s = tr();
                if let Some(path) = file_dialog::pick_save_file(
                    hwnd,
                    s.backup_label,
                    "battray-config.ini",
                    &[(s.filter_ini, "*.ini"), (s.filter_all, "*.*")],
                ) {
                    self.last_balloon_release_url = None;
                    let result = config::write_atomic(&path, self.config.to_ini().as_bytes());
                    let message = if result.is_ok() {
                        s.export_done
                    } else {
                        s.backup_io_failed
                    };
                    self.tray.show_info_balloon(s.backup_label, message);
                }
            }
            CMD_IMPORT_CONFIG => {
                let s = tr();
                let Some(path) = file_dialog::pick_open_file(
                    hwnd,
                    s.backup_label,
                    &[(s.filter_ini, "*.ini"), (s.filter_all, "*.*")],
                ) else {
                    return;
                };
                self.last_balloon_release_url = None;
                let Ok(text) = std::fs::read_to_string(path) else {
                    self.tray
                        .show_info_balloon(s.backup_label, s.backup_io_failed);
                    return;
                };
                let Some(imported) = self.config.import_backup(&text) else {
                    self.tray
                        .show_info_balloon(s.backup_label, s.backup_invalid);
                    return;
                };
                if imported.try_save().is_err() {
                    self.tray
                        .show_info_balloon(s.backup_label, s.backup_io_failed);
                    return;
                }
                self.config = imported;
                set_lang_pref(self.config.language);
                self.set_hotkey_registration(hwnd, self.config.global_hotkey_enabled);
                {
                    let (lock, cv) = &*self.shared;
                    if let Ok(mut ctrl) = lock.lock() {
                        ctrl.interval_secs = self.config.poll_interval_secs;
                        ctrl.show_system_battery = self.config.show_system_battery;
                        ctrl.paused_devices.clone_from(&self.config.paused_devices);
                        ctrl.refresh_now = true;
                        cv.notify_all();
                    }
                }
                self.apply_latest_to_ui();
                let s = tr();
                self.tray.show_info_balloon(s.backup_label, s.import_done);
            }
            CMD_TOGGLE_SYS_BATTERY => {
                self.config.show_system_battery = !self.config.show_system_battery;
                self.config.save();
                {
                    let (lock, _) = &*self.shared;
                    if let Ok(mut ctrl) = lock.lock() {
                        ctrl.show_system_battery = self.config.show_system_battery;
                    }
                }
                self.trigger_refresh();
            }
            CMD_TOGGLE_AUTO_UPDATE => {
                self.config.auto_check_updates = !self.config.auto_check_updates;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_MONOCHROME => {
                self.config.monochrome_bar = !self.config.monochrome_bar;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_SOUND => {
                self.config.low_battery_sound = !self.config.low_battery_sound;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_CHECK_UPDATES => {
                self.start_update_check(hwnd, true, 0);
            }
            CMD_UNPIN => {
                self.config.pinned_device_id = None;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_BAR => {
                if self.config.hide_tray_icons {
                    return;
                }
                self.config.show_taskbar_bar = !self.config.show_taskbar_bar;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_COMPACT => {
                self.config.compact_bar = !self.config.compact_bar;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_MULTI => {
                self.config.multi_icon_mode = !self.config.multi_icon_mode;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_NOTIFY => {
                self.config.low_battery_notify = !self.config.low_battery_notify;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_FULL_NOTIFY => {
                self.config.full_battery_notify = !self.config.full_battery_notify;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_QUIET_GAMES => {
                self.config.quiet_in_games = !self.config.quiet_in_games;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_POS_RIGHT => {
                self.config.taskbar_position = TaskbarPosition::Right;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_POS_LEFT => {
                self.config.taskbar_position = TaskbarPosition::Left;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_OFFSET_M40 | CMD_OFFSET_M20 | CMD_OFFSET_0 | CMD_OFFSET_P20 | CMD_OFFSET_P40 => {
                self.config.taskbar_offset_px = match cmd {
                    CMD_OFFSET_M40 => -40,
                    CMD_OFFSET_M20 => -20,
                    CMD_OFFSET_P20 => 20,
                    CMD_OFFSET_P40 => 40,
                    _ => 0,
                };
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_MONITOR_BASE..=CMD_MONITOR_MAX => {
                self.config.taskbar_monitor = (cmd - CMD_MONITOR_BASE) as u8;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_LOW_THRESH_10 => {
                self.config.low_battery_threshold = 10;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_LOW_THRESH_15 => {
                self.config.low_battery_threshold = 15;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_LOW_THRESH_20 => {
                self.config.low_battery_threshold = 20;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_LOW_THRESH_30 => {
                self.config.low_battery_threshold = 30;
                self.config.save();
                self.apply_latest_to_ui();
            }
            CMD_INTERVAL_30 => {
                self.update_poll_interval(30);
                self.apply_latest_to_ui();
            }
            CMD_INTERVAL_60 => {
                self.update_poll_interval(60);
                self.apply_latest_to_ui();
            }
            CMD_INTERVAL_180 => {
                self.update_poll_interval(180);
                self.apply_latest_to_ui();
            }
            CMD_INTERVAL_300 => {
                self.update_poll_interval(300);
                self.apply_latest_to_ui();
            }
            CMD_LANG_AUTO => self.set_language(LangPref::Auto),
            CMD_LANG_TR => self.set_language(LangPref::Tr),
            CMD_LANG_EN => self.set_language(LangPref::En),
            CMD_LANG_DE => self.set_language(LangPref::De),
            CMD_LANG_ES => self.set_language(LangPref::Es),
            CMD_LANG_RU => self.set_language(LangPref::Ru),
            CMD_LANG_JA => self.set_language(LangPref::Ja),
            CMD_LANG_ZH => self.set_language(LangPref::Zh),
            CMD_TOGGLE_AUTOSTART => {
                let next = !is_autostart_enabled();
                set_autostart_enabled(next);
                if !self.config.autostart_initialized {
                    self.config.autostart_initialized = true;
                    self.config.save();
                }
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_DEVICE_BASE..=CMD_TOGGLE_DEVICE_MAX => {
                let idx = (cmd - CMD_TOGGLE_DEVICE_BASE) as usize;
                let (all_devs, _) = self.latest_all_devices();
                let dev = match device_id {
                    Some(id) => all_devs.iter().find(|dev| dev.id == id),
                    None => all_devs.get(idx),
                };
                if let Some(dev) = dev.filter(|dev| dev.has_stable_identity()) {
                    if !self.config.hidden_devices.remove(&dev.id) {
                        self.config.hidden_devices.insert(dev.id.clone());
                    }
                    self.config.save();
                    self.apply_latest_to_ui();
                }
            }
            CMD_DEV_UP_BASE..=CMD_DEV_UP_MAX | CMD_DEV_DOWN_BASE..=CMD_DEV_DOWN_MAX => {
                let down = cmd >= CMD_DEV_DOWN_BASE;
                let base = if down {
                    CMD_DEV_DOWN_BASE
                } else {
                    CMD_DEV_UP_BASE
                };
                let (all_devs, _) = self.latest_all_devices();
                let visible: Vec<&DeviceBattery> = all_devs
                    .iter()
                    .filter(|d| !self.config.hidden_devices.contains(&d.id))
                    .collect();
                let index = if let Some(id) = device_id {
                    visible.iter().position(|d| d.id == id)
                } else {
                    Some((cmd - base) as usize)
                };
                let Some(idx) = index.filter(|idx| *idx < visible.len()) else {
                    return;
                };
                let target = if down {
                    idx.checked_add(1)
                } else {
                    idx.checked_sub(1)
                };
                let Some(other) = target.and_then(|i| visible.get(i)) else {
                    return;
                };
                if !visible[idx].has_stable_identity() || !other.has_stable_identity() {
                    return;
                }
                let mut order: Vec<String> = all_devs
                    .iter()
                    .filter(|d| d.has_stable_identity())
                    .map(|d| d.id.clone())
                    .collect();
                for id in &self.config.device_order {
                    if !order.contains(id) {
                        order.push(id.clone());
                    }
                }
                if let (Some(a), Some(b)) = (
                    order.iter().position(|id| id == &visible[idx].id),
                    order.iter().position(|id| id == &other.id),
                ) {
                    order.swap(a, b);
                    self.config.device_order = order;
                    self.config.save();
                    self.apply_latest_to_ui();
                }
            }
            CMD_DEV_RENAME_BASE..=CMD_DEV_RENAME_MAX => {
                let idx = (cmd - CMD_DEV_RENAME_BASE) as usize;
                let (all_devs, _) = self.latest_all_devices();
                let visible: Vec<&DeviceBattery> = all_devs
                    .iter()
                    .filter(|d| !self.config.hidden_devices.contains(&d.id))
                    .collect();
                let device = match device_id {
                    Some(id) => visible.iter().find(|dev| dev.id == id),
                    None => visible.get(idx),
                };
                if let Some(dev) = device.filter(|dev| dev.has_stable_identity()) {
                    let s = tr();
                    if let Some(new_name) = rename_dialog::prompt_device_rename(
                        hwnd,
                        &dev.name,
                        &self.config.ui_font,
                        s.rename_title,
                        s.btn_ok,
                        s.btn_cancel,
                    ) {
                        self.config.device_aliases.insert(dev.id.clone(), new_name);
                        self.config.save();
                        self.apply_latest_to_ui();
                    }
                }
            }
            CMD_DEV_RESET_NAME_BASE..=CMD_DEV_RESET_NAME_MAX => {
                let idx = (cmd - CMD_DEV_RESET_NAME_BASE) as usize;
                let (all_devs, _) = self.latest_all_devices();
                if let Some(dev) = all_devs.get(idx)
                    && self.config.device_aliases.remove(&dev.id).is_some()
                {
                    self.config.save();
                    self.apply_latest_to_ui();
                }
            }
            CMD_DEV_THRESH_BASE..=CMD_DEV_THRESH_MAX => {
                let idx = (cmd - CMD_DEV_THRESH_BASE) as usize;
                let (all_devs, _) = self.latest_all_devices();
                let visible: Vec<&DeviceBattery> = all_devs
                    .iter()
                    .filter(|d| !self.config.hidden_devices.contains(&d.id))
                    .collect();
                let device = match device_id {
                    Some(id) => visible.iter().find(|dev| dev.id == id),
                    None => visible.get(idx),
                };
                if let Some(dev) = device.filter(|dev| dev.has_stable_identity()) {
                    let next = match self.config.device_thresholds.get(&dev.id).copied() {
                        None => Some(10),
                        Some(10) => Some(15),
                        Some(15) => Some(20),
                        Some(20) => Some(30),
                        Some(_) => None,
                    };
                    match next {
                        Some(v) => {
                            self.config.device_thresholds.insert(dev.id.clone(), v);
                        }
                        None => {
                            self.config.device_thresholds.remove(&dev.id);
                        }
                    }
                    self.config.save();
                    self.apply_latest_to_ui();
                }
            }
            CMD_DEV_ICON_BASE..=CMD_DEV_ICON_MAX => {
                let idx = (cmd - CMD_DEV_ICON_BASE) as usize;
                let (all_devs, _) = self.latest_all_devices();
                let visible: Vec<&DeviceBattery> = all_devs
                    .iter()
                    .filter(|d| !self.config.hidden_devices.contains(&d.id))
                    .collect();
                let device = match device_id {
                    Some(id) => visible.iter().find(|dev| dev.id == id),
                    None => visible.get(idx),
                };
                if let Some(dev) = device.filter(|dev| dev.has_stable_identity()) {
                    let next_kind = dev.kind.cycle_user_kind();
                    self.config.device_icons.insert(dev.id.clone(), next_kind);
                    self.config.save();
                    self.apply_latest_to_ui();
                }
            }
            CMD_DEV_HIDE_BASE..=CMD_DEV_HIDE_MAX => {
                let idx = (cmd - CMD_DEV_HIDE_BASE) as usize;
                let (all_devs, _) = self.latest_all_devices();
                let visible: Vec<&DeviceBattery> = all_devs
                    .iter()
                    .filter(|d| !self.config.hidden_devices.contains(&d.id))
                    .collect();
                let device = match device_id {
                    Some(id) => visible.iter().find(|dev| dev.id == id),
                    None => visible.get(idx),
                };
                if let Some(dev) = device.filter(|dev| dev.has_stable_identity()) {
                    self.config.hidden_devices.insert(dev.id.clone());
                    self.config.save();
                    self.apply_latest_to_ui();
                }
            }
            CMD_EXIT => unsafe {
                if let Some(ref mut bar) = self.bar {
                    bar.hide();
                }
                self.tray.remove_all();
                PostQuitMessage(0);
            },
            _ => {}
        }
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
    println!("  battray.exe --reset-config   Reset %APPDATA%\\BatTray\\config.ini to defaults");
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

fn update_status_export(devices: &[DeviceBattery], updated: &str, enabled: bool) {
    let Some(path) = config::config_path().map(|path| path.with_file_name("status.json")) else {
        return;
    };
    if enabled {
        let _ = config::write_atomic(&path, devices_to_json(devices, updated).as_bytes());
    } else {
        let _ = std::fs::remove_file(path);
    }
}

fn format_diagnostics(cfg: &AppConfig, devices: &[DeviceBattery], report: &HidReport) -> String {
    use std::fmt::Write;

    let mut out = format!(
        "=== BatTray {} Diagnostics ===\r\nConfig: interval={}s | bar={} | style={} | scale={} | theme={} | accent={} | glass={} | sys_batt={}\r\n\r\n",
        env!("CARGO_PKG_VERSION"),
        cfg.poll_interval_secs,
        cfg.show_taskbar_bar,
        cfg.taskbar_style.as_str(),
        cfg.taskbar_scale.as_str(),
        cfg.theme.as_str(),
        cfg.accent.as_str(),
        cfg.glass_effect,
        cfg.show_system_battery,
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

fn run_cli_diagnostics() {
    attach_cli_console();
    let cfg = AppConfig::load();
    let mut poller = DevicePoller::new_ephemeral();
    let (devices, report) = diagnostics::capture(|| {
        poller.poll_all_with_options(cfg.show_system_battery, &cfg.paused_devices)
    });
    print!("{}", format_diagnostics(&cfg, &devices, &report));
}

fn run_cli_probe(as_json: bool) {
    attach_cli_console();
    let mut poller = DevicePoller::new_ephemeral();
    let t0 = Instant::now();
    let devs = poller.poll_all_with_options(false, &AppConfig::load().paused_devices);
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

    let mut config = AppConfig::load();
    ensure_default_autostart(&mut config);
    set_lang_pref(config.language);

    let shared = Arc::new((
        Mutex::new(PollControl {
            interval_secs: config.poll_interval_secs,
            refresh_now: true,
            stop: false,
            show_system_battery: config.show_system_battery,
            latest_devices: Vec::new(),
            latest_stats: HashMap::new(),
            latest_time: String::from("--:--:--"),
            legacy_ids: Vec::new(),
            report_requested: None,
            paused_devices: config.paused_devices.clone(),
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
            b.set_appearance(&config);
        }
        let mut tray = TrayManager::new(hwnd);
        tray.sync(&[], &config, false);
        if config.global_hotkey_enabled && !hotkey_registered {
            let s = tr();
            tray.show_info_balloon(s.hotkey_label, s.hotkey_failed);
        }

        let cur_ver = env!("CARGO_PKG_VERSION");
        let mut startup_release_url = None;
        if config.last_seen_version != cur_ver {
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
            config.save();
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
            report_pending: false,
            hotkey_registered,
            update_ready_token: ready_token.map(str::to_owned),
            update_cleanup_ticks: if wait_update { 12 } else { 0 },
            last_balloon_release_url: startup_release_url,
            last_poll_completed: Instant::now() - Duration::from_secs(60),
        };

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
        let hwnd_raw = hwnd as usize;
        let worker = thread::spawn(move || {
            let mut poller = DevicePoller::new();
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
                let (include_sys, paused, report_requested) = {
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
                        ctrl.paused_devices.clone(),
                        ctrl.report_requested.take(),
                    )
                };
                let (mut devices, report) = if let Some(target) = report_requested {
                    let (devices, mut report) =
                        diagnostics::capture(|| poller.poll_all_with_options(include_sys, &paused));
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
                    (poller.poll_all_with_options(include_sys, &paused), None)
                };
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
                PostMessageW(hwnd_raw as HWND, WM_APP_POLL_DONE, 0, 0);
                if report_ready {
                    PostMessageW(hwnd_raw as HWND, WM_APP_DEVICE_REPORT, 0, 0);
                }

                let (lock, cv) = &*worker_shared;
                let Ok(mut ctrl) = lock.lock() else { break };
                let started_waiting = Instant::now();
                while !ctrl.stop && !ctrl.refresh_now {
                    let periodic =
                        started_waiting + Duration::from_secs(ctrl.interval_secs.max(10));
                    let deadline = ctrl.wake_due.map_or(periodic, |wake| wake.min(periodic));
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    let (next, _) = match cv.wait_timeout(ctrl, deadline - now) {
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
            drop(watchers);
            poller.flush_history();
        });

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        update_status_export(&[], "", false);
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
                    | WM_APP_BAR_ZORDER
                    | WM_DEVICECHANGE
                    | WM_POWERBROADCAST
                    | WM_SETTINGCHANGE
                    | WM_DISPLAYCHANGE
                    | WM_ENDSESSION
                    | WM_DESTROY
            )
        {
            let mut pending = host.pending.borrow_mut();
            let message = (msg, wparam, 0);
            if !pending.contains(&message) {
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
        app.tray.rebuild_all(&visible, &app.config);
        app.bar = TaskbarWidget::new(hwnd, app.config.show_taskbar_bar);
        if let Some(ref mut bar) = app.bar {
            bar.set_appearance(&app.config);
            let bar_devs = bar_devices_for(&visible, &app.config);
            bar.update_devices(&bar_devs);
        }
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
            app.acknowledge_update_ready();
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
            app.handle_update_result();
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
            app.config.save();
            app.apply_latest_to_ui();
            0
        }
        WM_APP_POPUP_PIN_DEVICE => {
            if let Some(ref mut popup) = app.popup
                && let Some(dev_id) = popup.take_clicked_pin_device_id()
                && crate::model::is_persistent_device_id(&dev_id)
            {
                if app.config.pinned_device_id.as_deref() == Some(dev_id.as_str()) {
                    app.config.pinned_device_id = None;
                } else {
                    app.config.pinned_device_id = Some(dev_id);
                }
                app.config.save();
                app.apply_latest_to_ui();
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
                if app.update_ready_token.is_some() && !app.tray.has_icons() {
                    let (all, _) = app.latest_all_devices();
                    let visible = all
                        .into_iter()
                        .filter(|d| !app.config.hidden_devices.contains(&d.id))
                        .collect::<Vec<_>>();
                    app.tray.sync(&visible, &app.config, false);
                }
                let alive = app.bar.as_ref().is_some_and(|b| b.is_alive());
                if !alive && app.config.show_taskbar_bar {
                    app.bar = TaskbarWidget::new(hwnd, true);
                    app.apply_latest_to_ui();
                } else if let Some(ref mut bar) = app.bar {
                    bar.tick_anchor();
                }
                app.acknowledge_update_ready();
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
        WM_DESTROY => unsafe {
            PostQuitMessage(0);
            0
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChargeStatus, ConnectionType, DeviceKind};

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
