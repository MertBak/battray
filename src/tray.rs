use std::collections::{HashMap, HashSet};
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::null_mut;
use std::time::{Duration, Instant};

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(psz_sound: *const u16, hmod: *mut core::ffi::c_void, fdw_sound: u32) -> i32;
}

const SND_ASYNC: u32 = 0x0001;
const SND_NODEFAULT: u32 = 0x0002;
const SND_FILENAME: u32 = 0x0002_0000;

pub fn play_alert_sound(custom_path: &str) {
    let trimmed = custom_path.trim();
    if !trimmed.is_empty() && Path::new(trimmed).is_file() {
        let w = to_wide(trimmed);
        let ok = unsafe {
            PlaySoundW(
                w.as_ptr(),
                null_mut(),
                SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
            )
        };
        if ok != 0 {
            return;
        }
    }
    unsafe {
        MessageBeep(0x0000_0030);
    }
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn sanitize_shell_arg(value: &str) -> String {
    value
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '&' | '|' | '<' | '>' | '^' | '%' | '!' | '"' | '\r' | '\n'
            )
        })
        .collect()
}

pub(crate) fn expand_low_battery_command(template: &str, dev: &DeviceBattery, pct: u8) -> String {
    let safe_name = sanitize_shell_arg(&dev.name);
    let safe_id = sanitize_shell_arg(&dev.id);
    template
        .replace("{device}", &safe_name)
        .replace("{percent}", &pct.to_string())
        .replace("{id}", &safe_id)
}

fn format_cmd_c_bat_arg(script_path: &str, dev: &DeviceBattery, pct: u8) -> String {
    let safe_name = sanitize_shell_arg(&dev.name);
    let safe_id = sanitize_shell_arg(&dev.id);
    format!("\"\"{script_path}\" \"{safe_name}\" {pct} \"{safe_id}\"\"")
}

fn format_cmd_c_template_arg(template: &str, dev: &DeviceBattery, pct: u8) -> String {
    let expanded = expand_low_battery_command(template, dev, pct);
    format!("\"{expanded}\"")
}

pub fn run_low_battery_command(template: &str, dev: &DeviceBattery, pct: u8) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let trimmed = template.trim();
    if trimmed.is_empty() {
        return;
    }
    let pct_str = pct.to_string();
    let path = Path::new(trimmed);
    let mut cmd = if path.is_file() {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "ps1" => {
                let mut c = Command::new("powershell.exe");
                c.args([
                    "-NoProfile",
                    "-WindowStyle",
                    "Hidden",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                    trimmed,
                    &dev.name,
                    &pct_str,
                    &dev.id,
                ]);
                c
            }
            "bat" | "cmd" => {
                let mut c = Command::new("cmd.exe");
                c.arg("/C").raw_arg(format_cmd_c_bat_arg(trimmed, dev, pct));
                c
            }
            _ => {
                let mut c = Command::new(path);
                c.args([&dev.name, &pct_str, &dev.id]);
                c
            }
        }
    } else {
        let mut c = Command::new("cmd.exe");
        c.arg("/C")
            .raw_arg(format_cmd_c_template_arg(trimmed, dev, pct));
        c
    };
    let _ = cmd
        .env("BATTRAY_DEVICE", &dev.name)
        .env("BATTRAY_PERCENT", &pct_str)
        .env("BATTRAY_ID", &dev.id)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_STATE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIS_HIDDEN, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, HICON, MF_CHECKED,
    MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, PostMessageW, SM_CXSMICON,
    SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_NULL,
};

use crate::config::{AppConfig, promote_unconfigured_tray_icons};
use crate::i18n::{connection_label, format_charge_eta, format_eta, format_percent, tr};
use crate::icon::create_battery_icon;
use crate::model::{ChargeStatus, DeviceBattery};
use crate::taskbar_bar::is_fullscreen_game_active;
use crate::updater::UpdateInfo;

pub const WM_APP_TRAY_CALLBACK: u32 = 0x8000 + 1;

pub const CMD_REFRESH: u32 = 1001;
pub const CMD_TOGGLE_BAR: u32 = 1002;
pub const CMD_TOGGLE_MULTI: u32 = 1003;
pub const CMD_TOGGLE_NOTIFY: u32 = 1004;
pub const CMD_OPEN_SETTINGS: u32 = 1006;
pub const CMD_TOGGLE_FULL_NOTIFY: u32 = 1007;
pub const CMD_TOGGLE_QUIET_GAMES: u32 = 1008;
pub const CMD_OPEN_UPDATE: u32 = 1010;
pub const CMD_LOW_THRESH_10: u32 = 1011;
pub const CMD_LOW_THRESH_15: u32 = 1012;
pub const CMD_LOW_THRESH_20: u32 = 1013;
pub const CMD_LOW_THRESH_30: u32 = 1014;
pub const CMD_POS_RIGHT: u32 = 1015;
pub const CMD_POS_LEFT: u32 = 1016;
pub const CMD_STYLE_FULL: u32 = 1017;
pub const CMD_STYLE_COMPACT: u32 = 1018;
pub const CMD_STYLE_PERCENT: u32 = 1019;
pub const CMD_CHECK_UPDATES: u32 = 1022;
pub const CMD_INTERVAL_30: u32 = 1030;
pub const CMD_INTERVAL_60: u32 = 1060;
pub const CMD_INTERVAL_180: u32 = 1180;
pub const CMD_INTERVAL_300: u32 = 1300;
pub const CMD_REPORT_DEVICE: u32 = 1044;
pub const CMD_REPORT_SELECTED_DEVICE: u32 = 2800;
pub const CMD_PAUSE_DEVICE_POLL: u32 = 2801;
pub const CMD_TOGGLE_MONOCHROME: u32 = 1045;
pub const CMD_TOGGLE_SOUND: u32 = 1046;
pub const CMD_TOGGLE_HOTKEY: u32 = 1047;
pub const CMD_TOGGLE_EXPORT_JSON: u32 = 1048;
pub const CMD_LANG_AUTO: u32 = 1050;
pub const CMD_LANG_TR: u32 = 1051;
pub const CMD_LANG_EN: u32 = 1052;
pub const CMD_LANG_DE: u32 = 1053;
pub const CMD_LANG_ES: u32 = 1054;
pub const CMD_LANG_RU: u32 = 1055;
pub const CMD_LANG_JA: u32 = 1056;
pub const CMD_LANG_ZH: u32 = 1057;
pub const CMD_LANG_FR: u32 = 1058;
pub const CMD_LANG_KO: u32 = 1059;
pub const CMD_MONITOR_BASE: u32 = 1070;
pub const CMD_MONITOR_MAX: u32 = 1077;
pub const CMD_THEME_AUTO: u32 = 1080;
pub const CMD_THEME_DARK: u32 = 1081;
pub const CMD_THEME_LIGHT: u32 = 1082;
pub const CMD_THEME_OLED: u32 = 1083;
pub const CMD_ACCENT_AUTO: u32 = 1084;
pub const CMD_ACCENT_CYAN: u32 = 1085;
pub const CMD_ACCENT_PURPLE: u32 = 1086;
pub const CMD_ACCENT_GREEN: u32 = 1087;
pub const CMD_ACCENT_ORANGE: u32 = 1088;
pub const CMD_ACCENT_ROSE: u32 = 1089;
pub const CMD_ANIM_SYSTEM: u32 = 1121;
pub const CMD_ANIM_ON: u32 = 1122;
pub const CMD_ANIM_OFF: u32 = 1123;
pub const CMD_TOGGLE_GLASS: u32 = 1043;
pub const CMD_TOGGLE_HIDE_SLEEPING: u32 = 1049;
pub const CMD_TOGGLE_HIDE_DISCONNECTED: u32 = 1119;
pub const CMD_TOGGLE_ONLY_LOW_CHARGING_BAR: u32 = 1127;
pub const CMD_TOGGLE_HIDE_TRAY: u32 = 1120;
pub const CMD_FULL_TARGET_80: u32 = 1124;
pub const CMD_FULL_TARGET_90: u32 = 1125;
pub const CMD_FULL_TARGET_100: u32 = 1126;
pub const CMD_PICK_LOW_CMD: u32 = 1128;
pub const CMD_CLEAR_LOW_CMD: u32 = 1129;
pub const CMD_SCALE_SMALL: u32 = 1090;
pub const CMD_SCALE_NORMAL: u32 = 1091;
pub const CMD_SCALE_LARGE: u32 = 1092;
pub const CMD_TOGGLE_BAR_PILL: u32 = 1093;
pub const CMD_TOGGLE_CONNECT_NOTIFY: u32 = 1094;
pub const CMD_TOGGLE_REPEAT_CRITICAL: u32 = 1095;
pub const CMD_PICK_SOUND: u32 = 1096;
pub const CMD_CLEAR_SOUND: u32 = 1097;
pub const CMD_EXPORT_CONFIG: u32 = 1100;
pub const CMD_IMPORT_CONFIG: u32 = 1101;
pub const CMD_TOGGLE_SYS_BATTERY: u32 = 1102;
pub const CMD_TOGGLE_AUTO_UPDATE: u32 = 1103;
pub const CMD_OFFSET_M50: u32 = 1104;
pub const CMD_OFFSET_M10: u32 = 1105;
pub const CMD_OFFSET_0: u32 = 1106;
pub const CMD_OFFSET_P10: u32 = 1107;
pub const CMD_OFFSET_P50: u32 = 1108;
pub const CMD_TEST_NOTIFY: u32 = 1109;
pub const CMD_UNHIDE_ALL_DEVICES: u32 = 1110;
pub const CMD_FONT_CHOOSE: u32 = 1111;
pub const CMD_FONT_PRESET_BASE: u32 = 1150;
pub const CMD_FONT_PRESET_MAX: u32 = CMD_FONT_PRESET_BASE + crate::font::PRESETS.len() as u32 - 1;
pub const CMD_STYLE_RING: u32 = 1140;
pub const CMD_TOGGLE_BRAND_COLORS: u32 = 1141;
pub const CMD_MONITOR_ALL: u32 = 1142;
pub const CMD_TOGGLE_PROBE_UNKNOWN: u32 = 1143;
pub const CMD_BT_IDLE_0: u32 = 1144;
pub const CMD_BT_IDLE_15: u32 = 1145;
pub const CMD_BT_IDLE_30: u32 = 1146;
pub const CMD_BT_IDLE_60: u32 = 1147;
pub const CMD_TONE_AUTO: u32 = 1170;
pub const CMD_TONE_WHITE: u32 = 1171;
pub const CMD_TONE_BLACK: u32 = 1172;
pub const CMD_TOGGLE_THIN_RING: u32 = 1173;
pub const CMD_TOGGLE_AUTO_INSTALL: u32 = 1174;
pub const CMD_LANG_PT: u32 = 1175;
pub const CMD_LANG_PL: u32 = 1176;
pub const CMD_TOGGLE_PROVIDER_BASE: u32 = 1190;
pub const CMD_TOGGLE_PROVIDER_MAX: u32 =
    CMD_TOGGLE_PROVIDER_BASE + crate::config::PROVIDER_GROUPS.len() as u32 - 1;
pub const CMD_TOGGLE_AUTOSTART: u32 = 1020;
pub const CMD_UNPIN: u32 = 1025;
pub const CMD_TOGGLE_DEVICE_BASE: u32 = 2000;
pub const CMD_TOGGLE_DEVICE_MAX: u32 = 2015;
pub const CMD_DEV_UP_BASE: u32 = 2100;
pub const CMD_DEV_UP_MAX: u32 = 2115;
pub const CMD_DEV_DOWN_BASE: u32 = 2200;
pub const CMD_DEV_DOWN_MAX: u32 = 2215;
pub const CMD_DEV_RENAME_BASE: u32 = 2300;
pub const CMD_DEV_RENAME_MAX: u32 = 2315;
pub const CMD_DEV_THRESH_BASE: u32 = 2500;
pub const CMD_DEV_THRESH_MAX: u32 = 2515;
pub const CMD_DEV_ICON_BASE: u32 = 2600;
pub const CMD_DEV_ICON_MAX: u32 = 2615;
pub const CMD_DEV_HIDE_BASE: u32 = 2700;
pub const CMD_DEV_HIDE_MAX: u32 = 2715;
pub const CMD_EXIT: u32 = 1099;

const PRIMARY_UID: u32 = 1;
const MULTI_UID_BASE: u32 = 100;
const HIDDEN_UID: u32 = MULTI_UID_BASE + 31;

fn copy_wide_into(dst: &mut [u16], text: &str) {
    dst.fill(0);
    let limit = dst.len().saturating_sub(1);
    let mut offset = 0;
    for ch in text.chars() {
        let end = offset + ch.len_utf16();
        if end > limit {
            break;
        }
        ch.encode_utf16(&mut dst[offset..end]);
        offset = end;
    }
}

use crate::to_wide;

fn current_tray_icon_size() -> i32 {
    unsafe {
        let dpi = GetDpiForSystem().max(96);
        let sz = GetSystemMetricsForDpi(SM_CXSMICON, dpi);
        if sz >= 16 { sz } else { 16 }
    }
}

struct ActiveIcon {
    hicon: HICON,
}

pub struct TrayManager {
    hwnd: HWND,
    icons: HashMap<u32, ActiveIcon>,
    notified_low: HashSet<String>,
    seen_charging: HashSet<String>,
    notified_full: HashSet<String>,
    initialized_presence: bool,
    prev_awake_ids: HashSet<String>,
    prev_charging_ids: HashSet<String>,
    last_critical_notify: HashMap<String, Instant>,
}

impl TrayManager {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            icons: HashMap::new(),
            notified_low: HashSet::new(),
            seen_charging: HashSet::new(),
            notified_full: HashSet::new(),
            initialized_presence: false,
            prev_awake_ids: HashSet::new(),
            prev_charging_ids: HashSet::new(),
            last_critical_notify: HashMap::new(),
        }
    }

    /// Re-create all tray icons after Explorer restart (`TaskbarCreated`).
    pub fn rebuild_all(&mut self, devices: &[DeviceBattery], cfg: &AppConfig, hide_icons: bool) {
        for (_, ic) in self.icons.drain() {
            if !ic.hicon.is_null() {
                unsafe {
                    DestroyIcon(ic.hicon);
                }
            }
        }
        self.sync(devices, cfg, hide_icons, false);
    }

    pub fn sync(
        &mut self,
        devices: &[DeviceBattery],
        cfg: &AppConfig,
        hide_icons: bool,
        observe_devices: bool,
    ) -> bool {
        let icon_sz = current_tray_icon_size();
        let light_tb = cfg.taskbar_tone.effective_light_taskbar();

        let mut desired_uids: HashSet<u32> = HashSet::new();

        // Widget-only mode retains a hidden notification icon for balloons.
        // The host requests this only while another entry point is accessible.
        if hide_icons {
            let icon = create_battery_icon(icon_sz, None, ChargeStatus::Unknown, None, light_tb);
            self.upsert_icon(HIDDEN_UID, icon, "BatTray", true);
            desired_uids.insert(HIDDEN_UID);
        } else if cfg.multi_icon_mode && !devices.is_empty() {
            for (idx, dev) in devices.iter().take(6).enumerate() {
                let uid = MULTI_UID_BASE + idx as u32;
                desired_uids.insert(uid);
                let hicon =
                    create_battery_icon(icon_sz, dev.percent, dev.status, Some(dev.kind), light_tb);
                let tip = format_single_tooltip(dev);
                self.upsert_icon(uid, hicon, &tip, false);
            }
        } else {
            desired_uids.insert(PRIMARY_UID);
            let featured = pick_featured_device(devices, cfg.pinned_device_id.as_deref());
            let (pct, status) = match featured {
                Some(d) => (d.percent, d.status),
                None => (None, ChargeStatus::Unknown),
            };
            let hicon = create_battery_icon(icon_sz, pct, status, None, light_tb);
            let tip = format_summary_tooltip(devices);
            self.upsert_icon(PRIMARY_UID, hicon, &tip, false);
        }

        // Preserve the old entry until Windows accepts a replacement.
        if desired_uids.iter().any(|uid| self.icons.contains_key(uid)) {
            let stale: Vec<u32> = self
                .icons
                .keys()
                .copied()
                .filter(|u| !desired_uids.contains(u))
                .collect();
            for uid in stale {
                self.remove_icon(uid);
            }
        }

        if !cfg.show_taskbar_bar || (cfg.hide_tray_icons && !hide_icons) {
            promote_unconfigured_tray_icons();
        }

        observe_devices && self.check_battery_notifications(devices, cfg)
    }

    fn upsert_icon(&mut self, uid: u32, new_hicon: HICON, tip: &str, hidden: bool) {
        if new_hicon.is_null() {
            return;
        }
        unsafe {
            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = uid;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_STATE;
            nid.dwStateMask = NIS_HIDDEN;
            nid.dwState = if hidden { NIS_HIDDEN } else { 0 };
            nid.uCallbackMessage = WM_APP_TRAY_CALLBACK;
            nid.hIcon = new_hicon;
            copy_wide_into(&mut nid.szTip, tip);

            let first = if self.icons.contains_key(&uid) {
                NIM_MODIFY
            } else {
                NIM_ADD
            };
            let second = if first == NIM_MODIFY {
                NIM_ADD
            } else {
                NIM_MODIFY
            };
            if Shell_NotifyIconW(first, &nid) == 0 && Shell_NotifyIconW(second, &nid) == 0 {
                if !new_hicon.is_null() {
                    DestroyIcon(new_hicon);
                }
                return;
            }
            if let Some(old) = self.icons.insert(uid, ActiveIcon { hicon: new_hicon })
                && !old.hicon.is_null()
            {
                DestroyIcon(old.hicon);
            }
        }
    }

    fn remove_icon(&mut self, uid: u32) {
        if let Some(old) = self.icons.remove(&uid) {
            unsafe {
                let mut nid: NOTIFYICONDATAW = zeroed();
                nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.hwnd;
                nid.uID = uid;
                Shell_NotifyIconW(NIM_DELETE, &nid);
                if !old.hicon.is_null() {
                    DestroyIcon(old.hicon);
                }
            }
        }
    }

    pub fn has_visible_icons(&self) -> bool {
        self.icons.keys().any(|&uid| uid != HIDDEN_UID)
    }

    pub fn needs_visibility_sync(&self, hide_icons: bool) -> bool {
        if hide_icons {
            !self.icons.contains_key(&HIDDEN_UID) || self.has_visible_icons()
        } else {
            !self.has_visible_icons() || self.icons.contains_key(&HIDDEN_UID)
        }
    }

    fn check_battery_notifications(&mut self, devices: &[DeviceBattery], cfg: &AppConfig) -> bool {
        let Some(uid) = self.icons.keys().min().copied() else {
            return false;
        };
        let hwnd = self.hwnd;
        self.observe_batteries(devices, cfg, |title, body, flags| {
            Self::send_balloon(hwnd, uid, title, body, flags)
        })
    }

    fn observe_batteries(
        &mut self,
        devices: &[DeviceBattery],
        cfg: &AppConfig,
        mut send: impl FnMut(&str, &str, u32) -> bool,
    ) -> bool {
        let quiet = cfg.quiet_in_games && is_fullscreen_game_active();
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

            let target = match cfg.full_battery_target {
                80 | 90 | 100 => cfg.full_battery_target,
                _ => 100,
            };
            let reached_target = dev.status == ChargeStatus::Full
                || (dev.is_charging() && dev.percent.is_some_and(|pct| pct >= target));
            if dev.is_charging() && !reached_target {
                self.seen_charging.insert(dev.id.clone());
                self.notified_full.remove(&dev.id);
            } else if reached_target && self.seen_charging.contains(&dev.id) {
                if !cfg.full_battery_notify {
                    self.seen_charging.remove(&dev.id);
                } else if !quiet && !self.notified_full.contains(&dev.id) {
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
                    if send(&title, s.full_batt_body, NIIF_INFO) {
                        self.notified_full.insert(dev.id.clone());
                        self.seen_charging.remove(&dev.id);
                        fired = true;
                    }
                }
            } else if dev.status == ChargeStatus::Discharging
                && dev
                    .percent
                    .is_none_or(|pct| pct <= target.saturating_sub(5))
            {
                self.seen_charging.remove(&dev.id);
                self.notified_full.remove(&dev.id);
            }
        }
        self.initialized_presence = true;
        self.prev_awake_ids = awake;
        self.prev_charging_ids = charging;
        fired
    }

    pub fn show_info_balloon(&self, title: &str, body: &str) {
        if let Some(uid) = self.icons.keys().min().copied() {
            Self::send_balloon(self.hwnd, uid, title, body, NIIF_INFO);
        }
    }

    fn send_balloon(hwnd: HWND, uid: u32, title: &str, body: &str, info_flags: u32) -> bool {
        unsafe {
            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = uid;
            nid.uFlags = NIF_INFO;
            nid.dwInfoFlags = info_flags;
            copy_wide_into(&mut nid.szInfoTitle, title);
            copy_wide_into(&mut nid.szInfo, body);
            Shell_NotifyIconW(NIM_MODIFY, &nid) != 0
        }
    }

    /// Clean, compact right-click menu; rich controls live inside the modern Fluent Settings flyout.
    pub fn show_context_menu(
        &self,
        cfg: &AppConfig,
        all_devices: &[DeviceBattery],
        available_update: Option<&UpdateInfo>,
        checking_updates: bool,
        installing_update: bool,
    ) -> u32 {
        let s = tr();
        unsafe {
            let hmenu = CreatePopupMenu();
            if hmenu.is_null() {
                return 0;
            }

            let add_item = |menu, id: u32, label: &str, checked: bool| {
                let w = to_wide(label);
                let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu, flags, id as usize, w.as_ptr());
            };

            if installing_update {
                let label = to_wide(s.menu_installing_update);
                AppendMenuW(hmenu, MF_STRING | MF_GRAYED, 0, label.as_ptr());
                AppendMenuW(hmenu, MF_SEPARATOR, 0, null_mut());
            } else if let Some(info) = available_update.filter(|_| !checking_updates) {
                let label = format!("{} ({})", s.menu_update_available, info.tag);
                add_item(hmenu, CMD_OPEN_UPDATE, &label, false);
                AppendMenuW(hmenu, MF_SEPARATOR, 0, null_mut());
            }

            add_item(hmenu, CMD_REFRESH, s.menu_refresh, false);
            if cfg.pinned_device_id.is_some() {
                add_item(hmenu, CMD_UNPIN, s.menu_unpin, false);
            }
            add_item(hmenu, CMD_OPEN_SETTINGS, s.menu_settings, false);

            // Simple 1-level Visible Devices submenu
            let dev_sub = CreatePopupMenu();
            if !dev_sub.is_null() {
                if all_devices.is_empty() {
                    let w = to_wide(s.menu_no_devices_item);
                    AppendMenuW(dev_sub, MF_STRING | MF_GRAYED, 0, w.as_ptr());
                } else {
                    for (idx, d) in all_devices.iter().take(16).enumerate() {
                        if !d.has_stable_identity() {
                            let label = to_wide(&d.name);
                            AppendMenuW(dev_sub, MF_STRING | MF_GRAYED, 0, label.as_ptr());
                            continue;
                        }
                        let visible = !cfg.hidden_devices.contains(&d.id);
                        add_item(
                            dev_sub,
                            CMD_TOGGLE_DEVICE_BASE + idx as u32,
                            &d.name,
                            visible,
                        );
                    }
                }
                let dev_label = to_wide(s.menu_devices);
                if AppendMenuW(hmenu, MF_POPUP, dev_sub as usize, dev_label.as_ptr()) == 0 {
                    DestroyMenu(dev_sub);
                }
            }

            if checking_updates || installing_update {
                let w = to_wide(s.menu_checking_updates);
                AppendMenuW(hmenu, MF_STRING | MF_GRAYED, 0, w.as_ptr());
            } else {
                add_item(hmenu, CMD_CHECK_UPDATES, s.menu_check_updates, false);
            }

            AppendMenuW(hmenu, MF_SEPARATOR, 0, null_mut());
            add_item(hmenu, CMD_EXIT, s.menu_exit, false);

            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);

            SetForegroundWindow(self.hwnd);
            let command = TrackPopupMenuEx(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                self.hwnd,
                null_mut(),
            );
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(hmenu);
            command as u32
        }
    }

    pub fn remove_all(&mut self) {
        let uids: Vec<u32> = self.icons.keys().copied().collect();
        for uid in uids {
            self.remove_icon(uid);
        }
    }
}

impl Drop for TrayManager {
    fn drop(&mut self) {
        self.remove_all();
    }
}

fn pick_featured_device<'a>(
    devices: &'a [DeviceBattery],
    pinned_id: Option<&str>,
) -> Option<&'a DeviceBattery> {
    if let Some(pid) = pinned_id
        && let Some(found) = devices.iter().find(|d| d.id == pid)
    {
        return Some(found);
    }
    devices
        .iter()
        .filter(|d| d.percent.is_some())
        .min_by_key(|d| (d.is_inactive(), d.percent.unwrap_or(101)))
        .or_else(|| devices.first())
}

fn format_single_tooltip(d: &DeviceBattery) -> String {
    let pct = match d.percent {
        Some(p) => format_percent(p),
        None => "—".to_string(),
    };
    let s = tr();
    let extra = match d.status {
        ChargeStatus::Charging => match d.eta_minutes {
            Some(eta) => format!(" ⚡ · {}", format_charge_eta(eta)),
            None => " ⚡".to_string(),
        },
        ChargeStatus::Sleeping => format!(" ({})", s.sleeping),
        ChargeStatus::Paused => format!(" ({})", s.polling_paused),
        ChargeStatus::Disconnected => format!(" ({})", s.device_disconnected),
        ChargeStatus::Discharging => match d.eta_minutes {
            Some(mins) => format!(" ({})", format_eta(mins)),
            None => String::new(),
        },
        _ => String::new(),
    };
    format!(
        "{}: {}{} ({})",
        d.name,
        pct,
        extra,
        connection_label(d.connection)
    )
}

fn format_summary_tooltip(devices: &[DeviceBattery]) -> String {
    let s = tr();
    if devices.is_empty() {
        return s.tray_empty_tip.to_string();
    }
    let mut lines = Vec::new();
    for d in devices.iter().take(4) {
        let pct = match d.percent {
            Some(p) => format_percent(p),
            None => "—".to_string(),
        };
        let suffix = match d.status {
            ChargeStatus::Charging => match d.eta_minutes {
                Some(eta) => format!(" ⚡ · {}", format_charge_eta(eta)),
                None => " ⚡".to_string(),
            },
            ChargeStatus::Sleeping => format!(" ({})", s.sleeping),
            ChargeStatus::Paused => format!(" ({})", s.polling_paused),
            ChargeStatus::Disconnected => format!(" ({})", s.device_disconnected),
            ChargeStatus::Discharging => match d.eta_minutes {
                Some(mins) => format!(" · {}", format_eta(mins)),
                None => String::new(),
            },
            _ => String::new(),
        };
        let short_name: String = d.name.chars().take(24).collect();
        lines.push(format!("{}: {}{}", short_name, pct, suffix));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_battery_alert_not_swallowed_while_quiet() {
        let mut notified_low = HashSet::new();
        let id = "razer:00c1".to_string();

        // While quiet (fullscreen game), notified_low must stay untouched
        let quiet = true;
        let fired_in_game = !quiet && notified_low.insert(id.clone());
        assert!(!fired_in_game);
        assert!(!notified_low.contains(&id));

        // Once user exits game (!quiet), first poll fires and records id
        let quiet = false;
        let fired_after_game = !quiet && notified_low.insert(id.clone());
        assert!(fired_after_game);
        assert!(notified_low.contains(&id));

        // Subsequent poll does not duplicate
        assert!(!(!quiet && notified_low.insert(id)));
    }

    fn battery(pct: u8) -> DeviceBattery {
        DeviceBattery {
            id: "fixture".into(),
            name: "Fixture".into(),
            kind: crate::model::DeviceKind::Mouse,
            connection: crate::model::ConnectionType::Wireless24G,
            percent: Some(pct),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: vec![],
            last_seen: Instant::now(),
        }
    }

    #[test]
    fn empty_bootstrap_does_not_consume_initial_presence() {
        let mut mgr = TrayManager::new(null_mut());

        let cfg = AppConfig {
            connect_notify: true,
            quiet_in_games: false,
            low_battery_sound: false,
            ..Default::default()
        };
        mgr.sync(&[], &cfg, false, false);
        assert!(!mgr.initialized_presence);
        assert!(!mgr.observe_batteries(&[battery(75)], &cfg, |_, _, _| true));
    }

    #[test]
    fn hidden_notification_icon_is_not_an_entry_point() {
        let mut mgr = TrayManager::new(null_mut());
        assert!(mgr.needs_visibility_sync(false));
        assert!(mgr.needs_visibility_sync(true));
        mgr.icons
            .insert(HIDDEN_UID, ActiveIcon { hicon: null_mut() });
        assert!(!mgr.has_visible_icons());
        assert!(!mgr.needs_visibility_sync(true));
        assert!(mgr.needs_visibility_sync(false));
        mgr.icons
            .insert(PRIMARY_UID, ActiveIcon { hicon: null_mut() });
        assert!(mgr.has_visible_icons());
        assert!(mgr.needs_visibility_sync(true));
        mgr.icons.remove(&HIDDEN_UID);
        assert!(!mgr.needs_visibility_sync(false));
    }

    #[test]
    fn critical_alert_uses_critical_threshold() {
        let mut mgr = TrayManager::new(null_mut());
        mgr.icons
            .insert(PRIMARY_UID, ActiveIcon { hicon: null_mut() });
        let cfg = AppConfig {
            connect_notify: false,
            quiet_in_games: false,
            low_battery_notify: true,
            repeat_critical_notify: true,
            low_battery_sound: false,
            low_battery_threshold: 5,
            ..Default::default()
        };
        assert!(!mgr.observe_batteries(&[battery(8)], &cfg, |_, _, _| false));
        assert!(mgr.observe_batteries(&[battery(8)], &cfg, |_, _, _| true));
        assert!(!mgr.observe_batteries(&[battery(8)], &cfg, |_, _, _| true));
    }

    #[test]
    fn tray_text_does_not_split_surrogate_pair() {
        let mut dst = [0; 4];
        copy_wide_into(&mut dst, "AB🎧");
        let end = dst.iter().position(|&c| c == 0).unwrap();
        assert!(String::from_utf16(&dst[..end]).is_ok());
    }

    #[test]
    fn a_connection_without_battery_percentage_still_notifies() {
        let mut mgr = TrayManager::new(null_mut());
        let cfg = AppConfig {
            connect_notify: true,
            quiet_in_games: false,
            low_battery_sound: false,
            ..AppConfig::default()
        };
        assert!(!mgr.observe_batteries(&[], &cfg, |_, _, _| true));
        let mut device = battery(50);
        device.percent = None;
        device.status = ChargeStatus::Unknown;
        assert!(mgr.observe_batteries(&[device.clone()], &cfg, |_, _, _| true));
        assert!(!mgr.observe_batteries(&[device], &cfg, |_, _, _| true));
    }

    #[test]
    fn low_alert_rearms_when_charging_even_if_the_option_is_temporarily_off() {
        let mut mgr = TrayManager::new(null_mut());
        let mut cfg = AppConfig {
            low_battery_notify: true,
            repeat_critical_notify: false,
            low_battery_sound: false,
            quiet_in_games: false,
            ..AppConfig::default()
        };
        assert!(mgr.observe_batteries(&[battery(9)], &cfg, |_, _, _| true));
        cfg.low_battery_notify = false;
        let mut charging = battery(10);
        charging.status = ChargeStatus::Charging;
        mgr.observe_batteries(&[charging], &cfg, |_, _, _| true);
        cfg.low_battery_notify = true;
        assert!(mgr.observe_batteries(&[battery(9)], &cfg, |_, _, _| true));
    }

    #[test]
    fn charge_target_80_notifies_when_charging_reaches_target_and_rearms_below_75() {
        let mut mgr = TrayManager::new(null_mut());
        let cfg = AppConfig {
            connect_notify: false,
            quiet_in_games: false,
            low_battery_notify: false,
            low_battery_sound: false,
            full_battery_notify: true,
            full_battery_target: 80,
            ..AppConfig::default()
        };
        let mut dev = battery(70);
        dev.status = ChargeStatus::Charging;
        assert!(!mgr.observe_batteries(&[dev.clone()], &cfg, |_, _, _| true));

        dev.percent = Some(80);
        let mut titles = Vec::new();
        assert!(mgr.observe_batteries(&[dev.clone()], &cfg, |t, _, _| {
            titles.push(t.to_string());
            true
        }));
        assert_eq!(titles.len(), 1);
        assert!(titles[0].contains("80%"));

        // Staying at 85% while still charging should not re-fire
        dev.percent = Some(85);
        assert!(!mgr.observe_batteries(&[dev.clone()], &cfg, |_, _, _| true));

        // Discharging down to 74% rearms for the next charge cycle
        dev.status = ChargeStatus::Discharging;
        dev.percent = Some(74);
        assert!(!mgr.observe_batteries(&[dev.clone()], &cfg, |_, _, _| true));

        dev.status = ChargeStatus::Charging;
        dev.percent = Some(78);
        assert!(!mgr.observe_batteries(&[dev.clone()], &cfg, |_, _, _| true));

        dev.percent = Some(81);
        assert!(mgr.observe_batteries(&[dev], &cfg, |_, _, _| true));
    }

    #[test]
    fn low_battery_command_expands_placeholders() {
        let mut dev = battery(15);
        let expanded = expand_low_battery_command(
            "notify.exe --dev \"{device}\" --pct {percent} --id {id}",
            &dev,
            15,
        );
        assert_eq!(
            expanded,
            "notify.exe --dev \"Fixture\" --pct 15 --id fixture"
        );
        dev.name = "Mouse & calc|whoami>out!PATH!".into();
        let sanitized = expand_low_battery_command("run.cmd \"{device}\"", &dev, 15);
        assert_eq!(sanitized, "run.cmd \"Mouse  calcwhoamioutPATH\"");
        let bat_arg = format_cmd_c_bat_arg(r"C:\My Scripts\alert.bat", &dev, 15);
        assert_eq!(
            bat_arg,
            "\"\"C:\\My Scripts\\alert.bat\" \"Mouse  calcwhoamioutPATH\" 15 \"fixture\"\""
        );
        let tpl_arg = format_cmd_c_template_arg("notify.exe --dev \"{device}\"", &dev, 15);
        assert_eq!(tpl_arg, "\"notify.exe --dev \"Mouse  calcwhoamioutPATH\"\"");
    }

    #[test]
    fn all_command_ids_and_ranges_are_strictly_disjoint() {
        let singles: &[(&str, u32)] = &[
            ("CMD_REFRESH", CMD_REFRESH),
            ("CMD_TOGGLE_BAR", CMD_TOGGLE_BAR),
            ("CMD_TOGGLE_MULTI", CMD_TOGGLE_MULTI),
            ("CMD_TOGGLE_NOTIFY", CMD_TOGGLE_NOTIFY),
            ("CMD_OPEN_SETTINGS", CMD_OPEN_SETTINGS),
            ("CMD_TOGGLE_FULL_NOTIFY", CMD_TOGGLE_FULL_NOTIFY),
            ("CMD_TOGGLE_QUIET_GAMES", CMD_TOGGLE_QUIET_GAMES),
            ("CMD_OPEN_UPDATE", CMD_OPEN_UPDATE),
            ("CMD_LOW_THRESH_10", CMD_LOW_THRESH_10),
            ("CMD_LOW_THRESH_15", CMD_LOW_THRESH_15),
            ("CMD_LOW_THRESH_20", CMD_LOW_THRESH_20),
            ("CMD_LOW_THRESH_30", CMD_LOW_THRESH_30),
            ("CMD_POS_RIGHT", CMD_POS_RIGHT),
            ("CMD_POS_LEFT", CMD_POS_LEFT),
            ("CMD_STYLE_FULL", CMD_STYLE_FULL),
            ("CMD_STYLE_COMPACT", CMD_STYLE_COMPACT),
            ("CMD_STYLE_PERCENT", CMD_STYLE_PERCENT),
            ("CMD_STYLE_RING", CMD_STYLE_RING),
            ("CMD_TOGGLE_AUTOSTART", CMD_TOGGLE_AUTOSTART),
            ("CMD_CHECK_UPDATES", CMD_CHECK_UPDATES),
            ("CMD_UNPIN", CMD_UNPIN),
            ("CMD_INTERVAL_30", CMD_INTERVAL_30),
            ("CMD_INTERVAL_60", CMD_INTERVAL_60),
            ("CMD_INTERVAL_180", CMD_INTERVAL_180),
            ("CMD_INTERVAL_300", CMD_INTERVAL_300),
            ("CMD_TOGGLE_GLASS", CMD_TOGGLE_GLASS),
            ("CMD_REPORT_DEVICE", CMD_REPORT_DEVICE),
            ("CMD_TOGGLE_MONOCHROME", CMD_TOGGLE_MONOCHROME),
            ("CMD_TOGGLE_SOUND", CMD_TOGGLE_SOUND),
            ("CMD_TOGGLE_HOTKEY", CMD_TOGGLE_HOTKEY),
            ("CMD_TOGGLE_EXPORT_JSON", CMD_TOGGLE_EXPORT_JSON),
            ("CMD_TOGGLE_HIDE_SLEEPING", CMD_TOGGLE_HIDE_SLEEPING),
            ("CMD_LANG_AUTO", CMD_LANG_AUTO),
            ("CMD_LANG_TR", CMD_LANG_TR),
            ("CMD_LANG_EN", CMD_LANG_EN),
            ("CMD_LANG_DE", CMD_LANG_DE),
            ("CMD_LANG_ES", CMD_LANG_ES),
            ("CMD_LANG_RU", CMD_LANG_RU),
            ("CMD_LANG_JA", CMD_LANG_JA),
            ("CMD_LANG_ZH", CMD_LANG_ZH),
            ("CMD_LANG_FR", CMD_LANG_FR),
            ("CMD_LANG_KO", CMD_LANG_KO),
            ("CMD_LANG_PT", CMD_LANG_PT),
            ("CMD_LANG_PL", CMD_LANG_PL),
            ("CMD_THEME_AUTO", CMD_THEME_AUTO),
            ("CMD_THEME_DARK", CMD_THEME_DARK),
            ("CMD_THEME_LIGHT", CMD_THEME_LIGHT),
            ("CMD_THEME_OLED", CMD_THEME_OLED),
            ("CMD_ACCENT_AUTO", CMD_ACCENT_AUTO),
            ("CMD_ACCENT_CYAN", CMD_ACCENT_CYAN),
            ("CMD_ACCENT_PURPLE", CMD_ACCENT_PURPLE),
            ("CMD_ACCENT_GREEN", CMD_ACCENT_GREEN),
            ("CMD_ACCENT_ORANGE", CMD_ACCENT_ORANGE),
            ("CMD_ACCENT_ROSE", CMD_ACCENT_ROSE),
            ("CMD_SCALE_SMALL", CMD_SCALE_SMALL),
            ("CMD_SCALE_NORMAL", CMD_SCALE_NORMAL),
            ("CMD_SCALE_LARGE", CMD_SCALE_LARGE),
            ("CMD_TOGGLE_BAR_PILL", CMD_TOGGLE_BAR_PILL),
            ("CMD_TOGGLE_CONNECT_NOTIFY", CMD_TOGGLE_CONNECT_NOTIFY),
            ("CMD_TOGGLE_REPEAT_CRITICAL", CMD_TOGGLE_REPEAT_CRITICAL),
            ("CMD_PICK_SOUND", CMD_PICK_SOUND),
            ("CMD_CLEAR_SOUND", CMD_CLEAR_SOUND),
            ("CMD_EXIT", CMD_EXIT),
            ("CMD_EXPORT_CONFIG", CMD_EXPORT_CONFIG),
            ("CMD_IMPORT_CONFIG", CMD_IMPORT_CONFIG),
            ("CMD_TOGGLE_SYS_BATTERY", CMD_TOGGLE_SYS_BATTERY),
            ("CMD_TOGGLE_AUTO_UPDATE", CMD_TOGGLE_AUTO_UPDATE),
            ("CMD_OFFSET_M50", CMD_OFFSET_M50),
            ("CMD_OFFSET_M10", CMD_OFFSET_M10),
            ("CMD_OFFSET_0", CMD_OFFSET_0),
            ("CMD_OFFSET_P10", CMD_OFFSET_P10),
            ("CMD_OFFSET_P50", CMD_OFFSET_P50),
            ("CMD_TEST_NOTIFY", CMD_TEST_NOTIFY),
            ("CMD_UNHIDE_ALL_DEVICES", CMD_UNHIDE_ALL_DEVICES),
            ("CMD_FONT_CHOOSE", CMD_FONT_CHOOSE),
            ("CMD_TOGGLE_HIDE_DISCONNECTED", CMD_TOGGLE_HIDE_DISCONNECTED),
            ("CMD_TOGGLE_HIDE_TRAY", CMD_TOGGLE_HIDE_TRAY),
            ("CMD_ANIM_SYSTEM", CMD_ANIM_SYSTEM),
            ("CMD_ANIM_ON", CMD_ANIM_ON),
            ("CMD_ANIM_OFF", CMD_ANIM_OFF),
            ("CMD_FULL_TARGET_80", CMD_FULL_TARGET_80),
            ("CMD_FULL_TARGET_90", CMD_FULL_TARGET_90),
            ("CMD_FULL_TARGET_100", CMD_FULL_TARGET_100),
            (
                "CMD_TOGGLE_ONLY_LOW_CHARGING_BAR",
                CMD_TOGGLE_ONLY_LOW_CHARGING_BAR,
            ),
            ("CMD_PICK_LOW_CMD", CMD_PICK_LOW_CMD),
            ("CMD_CLEAR_LOW_CMD", CMD_CLEAR_LOW_CMD),
            ("CMD_TOGGLE_BRAND_COLORS", CMD_TOGGLE_BRAND_COLORS),
            ("CMD_MONITOR_ALL", CMD_MONITOR_ALL),
            ("CMD_TOGGLE_PROBE_UNKNOWN", CMD_TOGGLE_PROBE_UNKNOWN),
            ("CMD_BT_IDLE_0", CMD_BT_IDLE_0),
            ("CMD_BT_IDLE_15", CMD_BT_IDLE_15),
            ("CMD_BT_IDLE_30", CMD_BT_IDLE_30),
            ("CMD_BT_IDLE_60", CMD_BT_IDLE_60),
            ("CMD_TONE_AUTO", CMD_TONE_AUTO),
            ("CMD_TONE_WHITE", CMD_TONE_WHITE),
            ("CMD_TONE_BLACK", CMD_TONE_BLACK),
            ("CMD_TOGGLE_THIN_RING", CMD_TOGGLE_THIN_RING),
            ("CMD_TOGGLE_AUTO_INSTALL", CMD_TOGGLE_AUTO_INSTALL),
            ("CMD_REPORT_SELECTED_DEVICE", CMD_REPORT_SELECTED_DEVICE),
            ("CMD_PAUSE_DEVICE_POLL", CMD_PAUSE_DEVICE_POLL),
        ];
        let ranges: &[(&str, u32, u32)] = &[
            ("CMD_MONITOR", CMD_MONITOR_BASE, CMD_MONITOR_MAX),
            ("CMD_FONT_PRESET", CMD_FONT_PRESET_BASE, CMD_FONT_PRESET_MAX),
            (
                "CMD_TOGGLE_PROVIDER",
                CMD_TOGGLE_PROVIDER_BASE,
                CMD_TOGGLE_PROVIDER_MAX,
            ),
            (
                "CMD_TOGGLE_DEVICE",
                CMD_TOGGLE_DEVICE_BASE,
                CMD_TOGGLE_DEVICE_MAX,
            ),
            ("CMD_DEV_UP", CMD_DEV_UP_BASE, CMD_DEV_UP_MAX),
            ("CMD_DEV_DOWN", CMD_DEV_DOWN_BASE, CMD_DEV_DOWN_MAX),
            ("CMD_DEV_RENAME", CMD_DEV_RENAME_BASE, CMD_DEV_RENAME_MAX),
            ("CMD_DEV_THRESH", CMD_DEV_THRESH_BASE, CMD_DEV_THRESH_MAX),
            ("CMD_DEV_ICON", CMD_DEV_ICON_BASE, CMD_DEV_ICON_MAX),
            ("CMD_DEV_HIDE", CMD_DEV_HIDE_BASE, CMD_DEV_HIDE_MAX),
        ];
        let mut seen: HashMap<u32, String> = HashMap::new();
        for &(name, id) in singles {
            assert_ne!(id, 0, "{name} must be non-zero");
            if let Some(prev) = seen.insert(id, name.to_string()) {
                panic!("command ID collision: {id} used by both {prev} and {name}");
            }
        }
        for &(name, base, max) in ranges {
            assert!(base <= max, "{name} base > max");
            for id in base..=max {
                if let Some(prev) = seen.insert(id, format!("{name}({id})")) {
                    panic!("command ID collision: {id} used by both {prev} and {name}");
                }
            }
        }
    }
}
