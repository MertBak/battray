#![windows_subsystem = "windows"]

mod addon_look;
mod chart_window;
mod commands;
mod config;
mod crash_log;
mod diagnostics;
mod file_dialog;
mod font;
mod hid_util;
mod history;
mod i18n;
mod icon;
mod model;
mod polling;
mod popup;
mod providers;
mod registry;
mod rename_dialog;
mod rtss;
mod rustyfiles_sync;
mod sensors;
mod status_export;
mod taskbar_bar;
mod tray;
mod update_ui;
mod updater;

use std::cell::RefCell;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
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
    PBT_APMRESUMESUSPEND, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetTimer, SetWindowLongPtrW, TranslateMessage, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WM_COMMAND, WM_DESTROY, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_HOTKEY,
    WM_LBUTTONUP, WM_MBUTTONUP, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW,
};

use config::{
    AccentPref, AppConfig, AutostartRemoval, TaskbarPosition, TaskbarScale, TaskbarStyle,
    TaskbarTone, ThemePref, apply_user_device_prefs, autostart_entry_owned_by_addon,
    ensure_default_autostart, is_autostart_enabled, remove_autostart_registration,
    remove_taskbar_widget_registration, reset_config_file, set_autostart_enabled,
};
use diagnostics::HidReport;
use hid_util::{HidDeviceEntry, enumerate_hid_devices};
use i18n::{LangPref, set_lang_pref, tr};
use model::{ChargeStatus, DeviceBattery};
use polling::{PollControl, ReportTarget, SharedPoll};
use popup::{
    PopupWindow, WM_APP_POPUP_COMMAND, WM_APP_POPUP_DEVICE_ACTION, WM_APP_POPUP_PIN_DEVICE,
    WM_APP_POPUP_REFRESH, WM_APP_POPUP_TOGGLE_BAR,
};
use providers::DevicePoller;
use status_export::{
    StatusExport, devices_to_json, filter_status_devices, format_status_lines,
    load_fresh_status_json, parse_status_args, pick_status_percent, snapshots_from_devices,
    snapshots_to_json,
};
use taskbar_bar::{
    TaskbarWidget, WM_APP_BAR_DRAG, WM_APP_BAR_FOLLOW, WM_APP_BAR_LEFT_CLICK,
    WM_APP_BAR_MIDDLE_CLICK, WM_APP_BAR_PROTOCOL, WM_APP_BAR_RIGHT_CLICK,
};
use tray::{
    CMD_ACCENT_AUTO, CMD_ACCENT_CYAN, CMD_ACCENT_GREEN, CMD_ACCENT_ORANGE, CMD_ACCENT_PURPLE,
    CMD_ACCENT_ROSE, CMD_BT_IDLE_0, CMD_BT_IDLE_15, CMD_BT_IDLE_30, CMD_BT_IDLE_60,
    CMD_CHECK_UPDATES, CMD_CLEAR_LOW_CMD, CMD_CLEAR_SOUND, CMD_DEV_COLOR_BASE, CMD_DEV_COLOR_MAX,
    CMD_DEV_COLOR_PICK_BASE, CMD_DEV_COLOR_PICK_MAX, CMD_DEV_DOWN_BASE, CMD_DEV_DOWN_MAX,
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
const TIMER_DEVCHANGE_DEBOUNCE: usize = 1;
const TIMER_BAR_ANCHOR: usize = 2;
const TIMER_BAR_SETTLE: usize = 3;
const TIMER_WAKE_FOLLOWUP: usize = 4;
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

struct AppState {
    config: AppConfig,
    tray: TrayManager,
    popup: Option<PopupWindow>,
    bar: Option<TaskbarWidget>,
    shared: SharedPoll,
    update_slot: Arc<Mutex<Option<(bool, UpdateCheckResult)>>>,
    available_update: Option<UpdateInfo>,
    install_slot: Arc<Mutex<Option<InstallResult>>>,
    update_installing: bool,
    update_retry_at: Option<Instant>,
    update_checking: bool,
    manual_update_requested: bool,
    exiting: bool,
    auto_install_failed_tag: Option<String>,
    report_pending: bool,
    hotkey_registered: bool,
    update_ready_token: Option<String>,
    update_cleanup_ticks: u8,
    last_balloon_release_url: Option<String>,
    last_poll_completed: Instant,
    bt_idle: providers::bluetooth::BtGamepadIdleTracker,
    status_export: StatusExport,
    rtss_osd: rtss::RtssOsd,
    sensor_export: sensors::SensorExport,
    chart_window: chart_window::ChartWindow,
}

struct HostState {
    app: RefCell<AppState>,
    pending: RefCell<Vec<(u32, WPARAM, LPARAM)>>,
    taskbar_created: u32,
    exiting: std::cell::Cell<bool>,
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
        .filter(|device| !config.bar_hidden_devices.contains(&device.id))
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
    pub(crate) fn begin_shutdown(&mut self) {
        self.exiting = true;
        self.rtss_osd.clear();
        self.sensor_export.clear_on_exit();
        self.chart_window.close();
        if let Some(ref mut bar) = self.bar {
            bar.hide();
            bar.shutdown_protocol();
        }
        self.tray.remove_all();
        let (lock, cv) = &*self.shared;
        if let Ok(mut ctrl) = lock.lock() {
            ctrl.stop = true;
            cv.notify_all();
        }
        unsafe {
            PostQuitMessage(0);
        }
    }

    fn sync_poll_control(&self, refresh_now: bool) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut ctrl) = lock.lock() {
            ctrl.apply_config(&self.config);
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

        if !self.config.export_status_json {
            self.status_export.clear();
        } else if updated != "--:--:--"
            && let Some(path) = config::config_path()
        {
            self.status_export
                .publish(path.with_file_name("status.json"), &visible, &updated);
        }
        if !self.config.rtss_osd {
            self.rtss_osd.clear();
        } else if updated != "--:--:--" {
            self.rtss_osd.publish(&visible, &self.config);
        }
        if !self.config.hwinfo_sensors {
            self.sensor_export.clear();
        } else if updated != "--:--:--" {
            self.sensor_export.publish(&visible);
        }
        if let Some(ref mut bar) = self.bar {
            let bar_devs = bar_devices_for(&visible, &self.config);
            bar.update(&self.config, &bar_devs);
        }
        let hide_icons = self.hide_tray_icons();
        if self.tray.sync(
            &visible,
            &stats,
            &self.config,
            hide_icons,
            updated != "--:--:--",
        ) {
            self.last_balloon_release_url = None;
        }
        self.chart_window
            .update_data(&visible, &stats, &self.config);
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
    println!("  battray.exe --status [--json] [--percent] [--device <name>] [--fresh]");
    println!(
        "                               Print battery status (reads fresh status.json or polls live)"
    );
    println!(
        "  battray.exe --dump-hid       List connected HID devices (VID:PID, UsagePage, report sizes) for bug reports"
    );
    println!("  battray.exe --diagnostics    Print version, config summary, probe & HID dump");
    println!("  battray.exe --check-update   Check GitHub Releases for a newer BatTray version");
    println!(
        "  battray.exe --reset-config   Reset config.ini to defaults (portable or %APPDATA%\\BatTray)"
    );
    println!(
        "  battray.exe --uninstall      Remove the Start-with-Windows and taskbar-widget registrations (keeps settings)"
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

fn run_cli_uninstall() -> bool {
    attach_cli_console();
    let autostart = remove_autostart_registration();
    let widget = remove_taskbar_widget_registration();
    let _ = sensors::remove_hwinfo_registry_tree();
    let autostart_text = match autostart {
        AutostartRemoval::Removed => "removed",
        AutostartRemoval::Absent => "not present",
        AutostartRemoval::KeptOther => "kept (points to another BatTray copy)",
        AutostartRemoval::Failed => "not fully removed",
    };
    println!(
        "BatTray {} uninstall cleanup: Start-with-Windows {}, taskbar widget registration {}.",
        env!("CARGO_PKG_VERSION"),
        autostart_text,
        if widget {
            "removed"
        } else {
            "not fully removed"
        },
    );
    autostart != AutostartRemoval::Failed && widget
}

fn run_cli_check_update() {
    attach_cli_console();
    if addon_look::is_addon() {
        println!(
            "BatTray {}: updates are managed by RustyFiles (Settings > Add-ons).",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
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

fn format_diagnostics(cfg: &AppConfig, devices: &[DeviceBattery], report: &HidReport) -> String {
    use std::fmt::Write;

    let mut out = format!(
        "=== BatTray {} Diagnostics ===\r\nConfig: interval={}s | bar={} | style={} | scale={} | spacing={} | theme={} | tone={} | accent={} | glass={} | sys_batt={} | storage={}\r\n\r\n",
        env!("CARGO_PKG_VERSION"),
        cfg.poll_interval_secs,
        cfg.show_taskbar_bar,
        cfg.taskbar_style.as_str(),
        cfg.taskbar_scale.as_str(),
        cfg.taskbar_spacing.as_str(),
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
    if let Some(crash) = crash_log::read_last_crash_summary() {
        out.push_str("\r\nLast crash log:\r\n");
        for line in crash.lines() {
            let _ = writeln!(out, "  {line}\r");
        }
    }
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

fn run_cli_status(args: &[String]) -> bool {
    attach_cli_console();
    let cli = parse_status_args(args);
    let cfg = load_cli_config();
    let max_age = cfg.poll_interval_secs.saturating_mul(2).max(300);
    let cached = if !cli.fresh && cfg.export_status_json {
        config::config_path()
            .map(|p| p.with_file_name("status.json"))
            .and_then(|path| load_fresh_status_json(&path, max_age))
    } else {
        None
    };
    let (updated, devices) = match cached {
        Some(pair) => pair,
        None => {
            let mut poller = DevicePoller::new_ephemeral();
            let mut devs = poller.poll_all_with_flags(
                cfg.show_system_battery,
                cfg.probe_unknown_devices,
                &cfg.paused_devices,
                &cfg.disabled_providers,
            );
            apply_user_device_prefs(&mut devs, &cfg);
            devs.retain(|d| !cfg.hidden_devices.contains(&d.id));
            (local_time_hms(), snapshots_from_devices(&devs))
        }
    };
    let filtered = filter_status_devices(&devices, cli.device.as_deref());
    if cli.device.is_some() && filtered.is_empty() {
        return false;
    }
    if cli.json {
        print!("{}", snapshots_to_json(&filtered, &updated));
        return true;
    }
    if cli.percent {
        if let Some(p) = pick_status_percent(&filtered) {
            println!("{p}");
            return true;
        }
        return false;
    }
    print!("{}", format_status_lines(&filtered));
    true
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
    // Decide early whether this copy is a RustyFiles add-on: only such an
    // installation follows look.json and uses the RustyFiles interface.
    let addon_mode = addon_look::init(&args);
    crash_log::install();
    if let [flag, token] = args.as_slice()
        && flag == "--apply-update"
    {
        std::process::exit(if !addon_mode && apply_staged_update(token) {
            0
        } else {
            1
        });
    }
    let ready_token = match args.as_slice() {
        [wait, ready, token] if wait == "--wait-update" && ready == "--update-ready" => {
            Some(token.as_str())
        }
        _ => None,
    };

    let wait_update = args.iter().any(|a| a == "--wait-update");
    let wait_restart = args.iter().any(|a| a == "--wait-restart");
    let wait_instance = wait_update || wait_restart;
    if !args.is_empty() && !wait_instance {
        let mut handled_cli = false;
        let has_status = args.iter().any(|a| a == "--status");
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
                "--uninstall" => {
                    if !run_cli_uninstall() {
                        std::process::exit(1);
                    }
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
                "--status" | "--probe" | "--dump-hid" | "--json" => handled_cli = true,
                _ => {}
            }
        }
        if handled_cli {
            if has_status {
                if !run_cli_status(&args) {
                    std::process::exit(1);
                }
                return;
            }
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
    let max_attempts = if wait_instance { 60 } else { 1 };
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

    if !addon_mode {
        cleanup_old_binary();
    }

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
    addon_look::set_follow_look(config.follow_rustyfiles_look);
    let was_initialized = config.autostart_initialized;
    // RustyFiles add-ons must not add themselves to Windows startup unless the
    // user turns that on explicitly (docs/addons.md rule 4). If the user
    // already enabled it, keep the Run entry pointing at the `current` junction.
    if addon_mode {
        if config.autostart_initialized
            && is_autostart_enabled()
            && autostart_entry_owned_by_addon()
        {
            let _ = set_autostart_enabled(true);
        }
    } else {
        ensure_default_autostart(&mut config);
    }
    if addon_look::follows_look() {
        set_lang_pref(addon_look::addon_language());
    } else {
        set_lang_pref(config.language);
    }
    icon::set_battery_color_thresholds(config.color_red_pct, config.color_yellow_pct);

    let shared = PollControl::new_shared(&config);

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
        tray.sync(
            &[],
            &std::collections::HashMap::new(),
            &config,
            hide_icons,
            false,
        );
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
            manual_update_requested: false,
            exiting: false,
            auto_install_failed_tag: None,
            report_pending: false,
            hotkey_registered,
            update_ready_token: ready_token.map(str::to_owned),
            update_cleanup_ticks: if wait_update { 12 } else { 0 },
            last_balloon_release_url: startup_release_url,
            last_poll_completed: Instant::now() - Duration::from_secs(60),
            bt_idle: providers::bluetooth::BtGamepadIdleTracker::new(),
            status_export: StatusExport::default(),
            rtss_osd: rtss::RtssOsd::default(),
            sensor_export: sensors::SensorExport::default(),
            chart_window: chart_window::ChartWindow::new(),
        };

        if version_changed || app.config.autostart_initialized != was_initialized {
            app.save_config();
        }

        // Silent background update check on startup (at most once every 6 hours).
        // Add-on installs are updated by RustyFiles, never by BatTray itself.
        if !addon_mode
            && app.config.auto_check_updates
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
            exiting: std::cell::Cell::new(false),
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

        let poll_stop = Arc::new(AtomicBool::new(false));
        let worker = polling::spawn(hwnd, Arc::clone(&shared), Arc::clone(&poll_stop));

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        poll_stop.store(true, Ordering::Relaxed);
        host.app.borrow_mut().status_export.clear();
        host.app.borrow_mut().rtss_osd.clear();
        host.app.borrow_mut().sensor_export.clear_on_exit();
        host.app.borrow_mut().chart_window.close();
        sync_global_hotkey(hwnd, false);
        KillTimer(hwnd, TIMER_BAR_ANCHOR);
        KillTimer(hwnd, TIMER_BAR_SETTLE);
        KillTimer(hwnd, TIMER_WAKE_FOLLOWUP);
        HOST_HWND_GLOBAL.store(0, Ordering::Relaxed);
        if !win_hook.is_null() {
            UnhookWinEvent(win_hook);
        }

        polling::shutdown(&shared, worker);

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let mut app = host.app.borrow_mut();
        if let Some(ref mut bar) = app.bar {
            bar.hide();
            bar.shutdown_protocol();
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
                    | WM_APP_POPUP_REFRESH
                    | WM_APP_UPDATE_RESULT
                    | WM_APP_SELF_UPDATE_DONE
                    | WM_APP_DEVICE_REPORT
                    | WM_APP_POPUP_DEVICE_ACTION
                    | WM_APP_POPUP_PIN_DEVICE
                    | WM_APP_POPUP_COMMAND
                    | WM_APP_BAR_ZORDER
                    | WM_APP_BAR_DRAG
                    | WM_APP_BAR_PROTOCOL
                    | WM_APP_BAR_FOLLOW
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
    if app.exiting {
        host.exiting.set(true);
    }
    drop(app);
    if host.exiting.get() {
        host.pending.borrow_mut().clear();
    } else {
        for (msg, wparam, lparam) in host.pending.take() {
            unsafe { PostMessageW(hwnd, msg, wparam, lparam) };
        }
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
        app.bar = None;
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
            if wparam & polling::POPUP_REFRESH_DONE != 0
                && let Some(popup) = &mut app.popup
            {
                popup.set_refreshing(false);
            }
            app.apply_latest_to_ui();
            if wparam & polling::HISTORY_UNAVAILABLE != 0 {
                app.last_balloon_release_url = None;
                app.tray
                    .show_info_balloon("BatTray", tr().history_unavailable);
            }
            app.acknowledge_update_ready();
            app.maybe_auto_install_update(hwnd);
            if !addon_look::is_addon()
                && app.config.auto_check_updates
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
        WM_APP_BAR_FOLLOW => {
            if let Some(ref mut bar) = app.bar {
                bar.follow_dock(wparam as HWND);
            }
            0
        }
        WM_APP_BAR_PROTOCOL => {
            if let Some(ref mut bar) = app.bar {
                bar.tick_anchor();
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
        WM_APP_BAR_DRAG => {
            if let Some(popup) = &mut app.popup {
                popup.hide();
            }
            if let Some(target) = app.bar.as_mut().and_then(TaskbarWidget::handle_drag) {
                if target.apply(&mut app.config) {
                    app.save_and_refresh();
                } else {
                    app.apply_latest_to_ui();
                }
            }
            0
        }
        WM_APP_BAR_LEFT_CLICK => {
            if let Some(ref mut popup) = app.popup {
                popup.toggle_at_bar(app.bar.as_ref().and_then(TaskbarWidget::floating_rect));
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
        WM_APP_POPUP_REFRESH => {
            let (lock, cv) = &*app.shared;
            if let Ok(mut ctrl) = lock.lock()
                && let Some(popup) = &mut app.popup
                && popup.set_refreshing(true)
            {
                ctrl.popup_refresh = true;
                ctrl.refresh_now = true;
                cv.notify_all();
            }
            0
        }
        WM_APP_BAR_MIDDLE_CLICK => {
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
            if wparam == PBT_APMRESUMEAUTOMATIC as usize || wparam == PBT_APMRESUMESUSPEND as usize
            {
                unsafe {
                    SetTimer(hwnd, TIMER_BAR_SETTLE, 1500, None);
                    SetTimer(hwnd, TIMER_DEVCHANGE_DEBOUNCE, 2500, None);
                    SetTimer(hwnd, TIMER_WAKE_FOLLOWUP, 7000, None);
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
            } else if wparam == TIMER_WAKE_FOLLOWUP {
                unsafe {
                    KillTimer(hwnd, TIMER_WAKE_FOLLOWUP);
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
                if addon_look::follows_look() && addon_look::poll(false) {
                    set_lang_pref(addon_look::addon_language());
                    app.apply_latest_to_ui();
                }
                if app.update_cleanup_ticks > 0 && !addon_look::is_addon() {
                    cleanup_current_update_artifacts();
                    app.update_cleanup_ticks -= 1;
                }
                let alive = app.bar.as_ref().is_some_and(|b| b.is_alive());
                if !alive && app.config.show_taskbar_bar {
                    app.bar = None;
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
                    app.tray.sync(
                        &visible,
                        &std::collections::HashMap::new(),
                        &app.config,
                        hide_icons,
                        false,
                    );
                }
                let idle_mins = app.config.bt_idle_disconnect_mins;
                let track_gamepad = idle_mins > 0
                    && !app.config.disabled_providers.contains("bluetooth")
                    && !app.config.disabled_providers.contains("controllers")
                    && app.has_active_bt_gamepad();
                if app.bt_idle.tick(idle_mins, track_gamepad) {
                    let shared = Arc::clone(&app.shared);
                    std::thread::spawn(move || {
                        let mut disconnected = false;
                        for (_name, addr) in providers::bluetooth::connected_bt_gamepad_addresses()
                        {
                            providers::bluetooth::disconnect_bt_device(addr);
                            disconnected = true;
                        }
                        if disconnected {
                            std::thread::sleep(Duration::from_millis(300));
                            let (lock, cv) = &*shared;
                            if let Ok(mut ctrl) = lock.lock() {
                                ctrl.refresh_now = true;
                                cv.notify_all();
                            }
                        }
                    });
                }
                app.acknowledge_update_ready();
                app.maybe_auto_install_update(hwnd);
            }
            0
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            if msg == WM_DISPLAYCHANGE {
                taskbar_bar::invalidate_monitor_name_cache();
            }
            app.apply_latest_to_ui();
            0
        }
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if wparam != 0 {
                app.begin_shutdown();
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

        let mut bar_hidden_cfg = AppConfig::default();
        bar_hidden_cfg.bar_hidden_devices.insert("low".into());
        let visible_ids: Vec<String> = bar_devices_for(&filtered_devs, &bar_hidden_cfg)
            .into_iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(visible_ids, vec!["high", "chg"]);
    }
}
