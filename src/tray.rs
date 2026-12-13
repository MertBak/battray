use std::collections::{HashMap, HashSet};
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, HICON, MF_CHECKED,
    MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, PostMessageW, SM_CXSMICON,
    SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    WM_NULL,
};

use crate::config::{
    AppConfig, is_autostart_enabled, is_system_light_theme, promote_unconfigured_tray_icons,
};
use crate::i18n::{LangPref, format_eta, format_percent, tr};
use crate::icon::create_battery_icon;
use crate::model::{ChargeStatus, DeviceBattery};
use crate::updater::UpdateInfo;

pub const WM_APP_TRAY_CALLBACK: u32 = 0x8000 + 1;

pub const CMD_REFRESH: u32 = 1001;
pub const CMD_TOGGLE_BAR: u32 = 1002;
pub const CMD_TOGGLE_MULTI: u32 = 1003;
pub const CMD_TOGGLE_NOTIFY: u32 = 1004;
pub const CMD_TOGGLE_COMPACT: u32 = 1005;
pub const CMD_OPEN_UPDATE: u32 = 1010;
pub const CMD_LOW_THRESH_10: u32 = 1011;
pub const CMD_LOW_THRESH_15: u32 = 1012;
pub const CMD_LOW_THRESH_20: u32 = 1013;
pub const CMD_LOW_THRESH_30: u32 = 1014;
pub const CMD_CHECK_UPDATES: u32 = 1022;
pub const CMD_INTERVAL_30: u32 = 1030;
pub const CMD_INTERVAL_60: u32 = 1060;
pub const CMD_INTERVAL_180: u32 = 1180;
pub const CMD_INTERVAL_300: u32 = 1300;
pub const CMD_LANG_AUTO: u32 = 1050;
pub const CMD_LANG_TR: u32 = 1051;
pub const CMD_LANG_EN: u32 = 1052;
pub const CMD_LANG_DE: u32 = 1053;
pub const CMD_LANG_ES: u32 = 1054;
pub const CMD_LANG_RU: u32 = 1055;
pub const CMD_LANG_JA: u32 = 1056;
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
pub const CMD_DEV_RESET_NAME_BASE: u32 = 2400;
pub const CMD_DEV_RESET_NAME_MAX: u32 = 2415;
pub const CMD_EXIT: u32 = 1099;

const PRIMARY_UID: u32 = 1;
const MULTI_UID_BASE: u32 = 100;

fn copy_wide_into(dst: &mut [u16], text: &str) {
    dst.fill(0);
    let max_chars = dst.len().saturating_sub(1);
    for (i, ch) in text.encode_utf16().take(max_chars).enumerate() {
        dst[i] = ch;
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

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
}

impl TrayManager {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            icons: HashMap::new(),
            notified_low: HashSet::new(),
        }
    }

    /// Re-create all tray icons after Explorer restart (`TaskbarCreated`).
    pub fn rebuild_all(&mut self, devices: &[DeviceBattery], cfg: &AppConfig) {
        for (_, ic) in self.icons.drain() {
            if !ic.hicon.is_null() {
                unsafe {
                    DestroyIcon(ic.hicon);
                }
            }
        }
        self.sync(devices, cfg);
    }

    pub fn sync(&mut self, devices: &[DeviceBattery], cfg: &AppConfig) -> bool {
        let icon_sz = current_tray_icon_size();
        let light_tb = is_system_light_theme();

        let mut desired_uids: HashSet<u32> = HashSet::new();

        if cfg.multi_icon_mode && !devices.is_empty() {
            for (idx, dev) in devices.iter().take(6).enumerate() {
                let uid = MULTI_UID_BASE + idx as u32;
                desired_uids.insert(uid);
                let hicon =
                    create_battery_icon(icon_sz, dev.percent, dev.status, Some(dev.kind), light_tb);
                let tip = format_single_tooltip(dev);
                self.upsert_icon(uid, hicon, &tip);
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
            self.upsert_icon(PRIMARY_UID, hicon, &tip);
        }

        let stale: Vec<u32> = self
            .icons
            .keys()
            .copied()
            .filter(|u| !desired_uids.contains(u))
            .collect();
        for uid in stale {
            self.remove_icon(uid);
        }

        if !cfg.show_taskbar_bar {
            promote_unconfigured_tray_icons();
        }

        self.check_low_battery_notifications(devices, cfg)
    }

    fn upsert_icon(&mut self, uid: u32, new_hicon: HICON, tip: &str) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = uid;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_APP_TRAY_CALLBACK;
            nid.hIcon = new_hicon;
            copy_wide_into(&mut nid.szTip, tip);

            if let Some(existing) = self.icons.get_mut(&uid) {
                Shell_NotifyIconW(NIM_MODIFY, &nid);
                if !existing.hicon.is_null() {
                    DestroyIcon(existing.hicon);
                }
                existing.hicon = new_hicon;
            } else {
                Shell_NotifyIconW(NIM_ADD, &nid);
                self.icons.insert(uid, ActiveIcon { hicon: new_hicon });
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

    fn check_low_battery_notifications(
        &mut self,
        devices: &[DeviceBattery],
        cfg: &AppConfig,
    ) -> bool {
        if !cfg.low_battery_notify {
            return false;
        }
        let target_uid = self.icons.keys().min().copied();
        let Some(uid) = target_uid else {
            return false;
        };
        let s = tr();
        let mut fired = false;

        for dev in devices {
            let Some(pct) = dev.percent else { continue };
            let is_low =
                pct <= cfg.low_battery_threshold && dev.status == ChargeStatus::Discharging;
            if is_low {
                if self.notified_low.insert(dev.id.clone()) {
                    let title = format!("{}: {}", s.low_batt_title, dev.name);
                    let body = format!(
                        "{} — {} ({})",
                        dev.name,
                        format_percent(pct),
                        s.low_batt_body_suffix
                    );
                    self.show_balloon(uid, &title, &body, NIIF_WARNING);
                    fired = true;
                }
            } else if pct > cfg.low_battery_threshold.saturating_add(5)
                || dev.is_charging()
                || dev.status == ChargeStatus::Full
            {
                self.notified_low.remove(&dev.id);
            }
        }
        fired
    }

    pub fn show_info_balloon(&self, title: &str, body: &str) {
        if let Some(uid) = self.icons.keys().min().copied() {
            self.show_balloon(uid, title, body, NIIF_INFO);
        }
    }

    fn show_balloon(&self, uid: u32, title: &str, body: &str, info_flags: u32) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = uid;
            nid.uFlags = NIF_INFO;
            nid.dwInfoFlags = info_flags;
            copy_wide_into(&mut nid.szInfoTitle, title);
            copy_wide_into(&mut nid.szInfo, body);
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_context_menu(
        &self,
        cfg: &AppConfig,
        all_devices: &[DeviceBattery],
        available_update: Option<&UpdateInfo>,
        checking_updates: bool,
    ) {
        let s = tr();
        unsafe {
            let hmenu = CreatePopupMenu();
            if hmenu.is_null() {
                return;
            }

            let add_item = |menu, id: u32, label: &str, checked: bool| {
                let w = to_wide(label);
                let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu, flags, id as usize, w.as_ptr());
            };

            if let Some(info) = available_update {
                let label = format!("{} ({})", s.menu_update_available, info.tag);
                add_item(hmenu, CMD_OPEN_UPDATE, &label, false);
                AppendMenuW(hmenu, MF_SEPARATOR, 0, null_mut());
            }

            add_item(hmenu, CMD_REFRESH, s.menu_refresh, false);
            if cfg.pinned_device_id.is_some() {
                add_item(hmenu, CMD_UNPIN, s.menu_unpin, false);
            }
            AppendMenuW(hmenu, MF_SEPARATOR, 0, null_mut());

            add_item(
                hmenu,
                CMD_TOGGLE_BAR,
                s.menu_taskbar_bar,
                cfg.show_taskbar_bar,
            );
            add_item(
                hmenu,
                CMD_TOGGLE_COMPACT,
                s.menu_compact_bar,
                cfg.compact_bar,
            );
            add_item(
                hmenu,
                CMD_TOGGLE_MULTI,
                s.menu_multi_tray,
                cfg.multi_icon_mode,
            );

            // Manage Devices submenu (per-device visibility, ordering, and renaming)
            let dev_sub = CreatePopupMenu();
            if !dev_sub.is_null() {
                if all_devices.is_empty() {
                    let w = to_wide(s.menu_no_devices_item);
                    AppendMenuW(dev_sub, MF_STRING | MF_GRAYED, 0, w.as_ptr());
                } else {
                    let dev_count = all_devices.len().min(16);
                    for (idx, d) in all_devices.iter().take(16).enumerate() {
                        let visible = !cfg.hidden_devices.contains(&d.id);
                        let item_sub = CreatePopupMenu();
                        if !item_sub.is_null() {
                            add_item(
                                item_sub,
                                CMD_TOGGLE_DEVICE_BASE + idx as u32,
                                s.menu_dev_show,
                                visible,
                            );
                            AppendMenuW(item_sub, MF_SEPARATOR, 0, null_mut());
                            let up_w = to_wide(s.menu_dev_move_up);
                            AppendMenuW(
                                item_sub,
                                MF_STRING | if idx == 0 { MF_GRAYED } else { 0 },
                                (CMD_DEV_UP_BASE + idx as u32) as usize,
                                up_w.as_ptr(),
                            );
                            let down_w = to_wide(s.menu_dev_move_down);
                            AppendMenuW(
                                item_sub,
                                MF_STRING | if idx + 1 >= dev_count { MF_GRAYED } else { 0 },
                                (CMD_DEV_DOWN_BASE + idx as u32) as usize,
                                down_w.as_ptr(),
                            );
                            AppendMenuW(item_sub, MF_SEPARATOR, 0, null_mut());
                            add_item(
                                item_sub,
                                CMD_DEV_RENAME_BASE + idx as u32,
                                s.menu_dev_rename,
                                false,
                            );
                            if cfg.device_aliases.contains_key(&d.id) {
                                add_item(
                                    item_sub,
                                    CMD_DEV_RESET_NAME_BASE + idx as u32,
                                    s.menu_dev_reset_name,
                                    false,
                                );
                            }
                            let label_prefix = if visible { "" } else { "○ " };
                            let d_label = to_wide(&format!("{}{}", label_prefix, d.name));
                            AppendMenuW(dev_sub, MF_POPUP, item_sub as usize, d_label.as_ptr());
                        }
                    }
                }
                let dev_label = to_wide(s.menu_devices);
                AppendMenuW(hmenu, MF_POPUP, dev_sub as usize, dev_label.as_ptr());
            }

            // Low Battery Alert submenu (Enable + threshold 10% / 15% / 20% / 30%)
            let low_sub = CreatePopupMenu();
            if !low_sub.is_null() {
                add_item(
                    low_sub,
                    CMD_TOGGLE_NOTIFY,
                    s.menu_low_notify_enabled,
                    cfg.low_battery_notify,
                );
                AppendMenuW(low_sub, MF_SEPARATOR, 0, null_mut());
                for (cmd_id, thresh) in [
                    (CMD_LOW_THRESH_10, 10u8),
                    (CMD_LOW_THRESH_15, 15u8),
                    (CMD_LOW_THRESH_20, 20u8),
                    (CMD_LOW_THRESH_30, 30u8),
                ] {
                    add_item(
                        low_sub,
                        cmd_id,
                        &format_percent(thresh),
                        cfg.low_battery_threshold == thresh,
                    );
                }
                let low_label = to_wide(&format!(
                    "{} (≤ {})",
                    s.menu_low_notify_root,
                    format_percent(cfg.low_battery_threshold)
                ));
                AppendMenuW(hmenu, MF_POPUP, low_sub as usize, low_label.as_ptr());
            }

            // Refresh interval submenu
            let sub = CreatePopupMenu();
            if !sub.is_null() {
                add_item(
                    sub,
                    CMD_INTERVAL_30,
                    s.menu_interval_30,
                    cfg.poll_interval_secs == 30,
                );
                add_item(
                    sub,
                    CMD_INTERVAL_60,
                    s.menu_interval_60,
                    cfg.poll_interval_secs == 60,
                );
                add_item(
                    sub,
                    CMD_INTERVAL_180,
                    s.menu_interval_180,
                    cfg.poll_interval_secs == 180,
                );
                add_item(
                    sub,
                    CMD_INTERVAL_300,
                    s.menu_interval_300,
                    cfg.poll_interval_secs == 300,
                );
                let sub_label = to_wide(s.menu_interval);
                AppendMenuW(hmenu, MF_POPUP, sub as usize, sub_label.as_ptr());
            }

            // Language submenu
            let lang_sub = CreatePopupMenu();
            if !lang_sub.is_null() {
                add_item(
                    lang_sub,
                    CMD_LANG_AUTO,
                    s.menu_lang_auto,
                    cfg.language == LangPref::Auto,
                );
                add_item(
                    lang_sub,
                    CMD_LANG_TR,
                    s.menu_lang_tr,
                    cfg.language == LangPref::Tr,
                );
                add_item(
                    lang_sub,
                    CMD_LANG_EN,
                    s.menu_lang_en,
                    cfg.language == LangPref::En,
                );
                add_item(
                    lang_sub,
                    CMD_LANG_DE,
                    s.menu_lang_de,
                    cfg.language == LangPref::De,
                );
                add_item(
                    lang_sub,
                    CMD_LANG_ES,
                    s.menu_lang_es,
                    cfg.language == LangPref::Es,
                );
                add_item(
                    lang_sub,
                    CMD_LANG_RU,
                    s.menu_lang_ru,
                    cfg.language == LangPref::Ru,
                );
                add_item(
                    lang_sub,
                    CMD_LANG_JA,
                    s.menu_lang_ja,
                    cfg.language == LangPref::Ja,
                );
                let lang_label = to_wide(s.menu_language);
                AppendMenuW(hmenu, MF_POPUP, lang_sub as usize, lang_label.as_ptr());
            }

            add_item(
                hmenu,
                CMD_TOGGLE_AUTOSTART,
                s.menu_autostart,
                is_autostart_enabled(),
            );
            if checking_updates {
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
            TrackPopupMenuEx(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                self.hwnd,
                null_mut(),
            );
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(hmenu);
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
        .min_by_key(|d| (d.is_sleeping(), d.percent.unwrap_or(101)))
        .or_else(|| devices.first())
}

fn format_single_tooltip(d: &DeviceBattery) -> String {
    let pct = match d.percent {
        Some(p) => format_percent(p),
        None => "—".to_string(),
    };
    let s = tr();
    let extra = match d.status {
        ChargeStatus::Charging => " ⚡".to_string(),
        ChargeStatus::Sleeping => format!(" ({})", s.sleeping),
        ChargeStatus::Discharging => match d.eta_minutes {
            Some(mins) => format!(" ({})", format_eta(mins)),
            None => String::new(),
        },
        _ => String::new(),
    };
    format!("{}: {}{} ({})", d.name, pct, extra, d.connection.label())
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
            ChargeStatus::Charging => " ⚡".to_string(),
            ChargeStatus::Sleeping => format!(" ({})", s.sleeping),
            _ => String::new(),
        };
        let short_name: String = d.name.chars().take(24).collect();
        lines.push(format!("{}: {}{}", short_name, pct, suffix));
    }
    lines.join("\n")
}
