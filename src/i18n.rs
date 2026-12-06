use std::sync::atomic::{AtomicU8, Ordering};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

use crate::model::DeviceKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LangPref {
    Auto,
    En,
    Tr,
}

impl LangPref {
    pub fn as_str(self) -> &'static str {
        match self {
            LangPref::Auto => "auto",
            LangPref::En => "en",
            LangPref::Tr => "tr",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("tr") {
            LangPref::Tr
        } else if s.eq_ignore_ascii_case("en") {
            LangPref::En
        } else {
            LangPref::Auto
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Tr,
}

// 0 = Auto, 1 = En, 2 = Tr
static LANG_PREF: AtomicU8 = AtomicU8::new(0);

pub fn set_lang_pref(pref: LangPref) {
    let v = match pref {
        LangPref::Auto => 0,
        LangPref::En => 1,
        LangPref::Tr => 2,
    };
    LANG_PREF.store(v, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match LANG_PREF.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::Tr,
        _ => {
            let lang_id = unsafe { GetUserDefaultUILanguage() };
            // Primary language ID 0x1F = Turkish (tr-TR = 0x041F)
            if (lang_id & 0x03FF) == 0x1F {
                Lang::Tr
            } else {
                Lang::En
            }
        }
    }
}

pub struct Strings {
    pub title: &'static str,
    pub device_singular: &'static str,
    pub device_plural: &'static str,
    pub no_devices: &'static str,
    pub charging: &'static str,
    pub full: &'static str,
    pub sleeping: &'static str,
    pub updated: &'static str,
    pub taskbar_bar_on: &'static str,
    pub taskbar_bar_off: &'static str,
    pub menu_refresh: &'static str,
    pub menu_unpin: &'static str,
    pub menu_taskbar_bar: &'static str,
    pub menu_multi_tray: &'static str,
    pub menu_devices: &'static str,
    pub menu_no_devices_item: &'static str,
    pub menu_low_notify: &'static str,
    pub menu_interval: &'static str,
    pub menu_interval_30: &'static str,
    pub menu_interval_60: &'static str,
    pub menu_interval_180: &'static str,
    pub menu_interval_300: &'static str,
    pub menu_language: &'static str,
    pub menu_lang_auto: &'static str,
    pub menu_lang_tr: &'static str,
    pub menu_lang_en: &'static str,
    pub menu_autostart: &'static str,
    pub menu_check_updates: &'static str,
    pub menu_checking_updates: &'static str,
    pub menu_update_available: &'static str,
    pub menu_exit: &'static str,
    pub low_batt_title: &'static str,
    pub low_batt_body_suffix: &'static str,
    pub update_avail_title: &'static str,
    pub update_avail_body: &'static str,
    pub update_uptodate_title: &'static str,
    pub update_uptodate_body: &'static str,
    pub update_failed_title: &'static str,
    pub update_failed_body: &'static str,
    pub tray_empty_tip: &'static str,
}

const TR: Strings = Strings {
    title: "Pil Durumu",
    device_singular: "cihaz",
    device_plural: "cihaz",
    no_devices: "Bağlı kablosuz cihaz bulunamadı",
    charging: "Şarj Oluyor",
    full: "Dolu",
    sleeping: "Uyku",
    updated: "Güncelleme",
    taskbar_bar_on: "Görev Çubuğu: Açık",
    taskbar_bar_off: "Görev Çubuğu: Kapalı",
    menu_refresh: "Şimdi Yenile",
    menu_unpin: "Sabitlemeyi Kaldır (Otomatik)",
    menu_taskbar_bar: "Görev Çubuğunda Genişletilmiş Göster",
    menu_multi_tray: "Tepside Her Cihaz İçin Ayrı Simge",
    menu_devices: "Cihazları Göster",
    menu_no_devices_item: "(Bağlı cihaz yok)",
    menu_low_notify: "Düşük Pil Bildirimi (≤ %20)",
    menu_interval: "Yenileme Sıklığı",
    menu_interval_30: "30 saniye",
    menu_interval_60: "60 saniye",
    menu_interval_180: "180 saniye (Önerilen)",
    menu_interval_300: "300 saniye (5 dk)",
    menu_language: "Dil / Language",
    menu_lang_auto: "Otomatik (Sistem)",
    menu_lang_tr: "Türkçe",
    menu_lang_en: "English",
    menu_autostart: "Windows Başlangıcında Çalıştır",
    menu_check_updates: "Güncellemeleri Kontrol Et",
    menu_checking_updates: "Güncellemeler Kontrol Ediliyor...",
    menu_update_available: "Yeni Sürüm İndir",
    menu_exit: "Çıkış",
    low_batt_title: "Düşük Pil",
    low_batt_body_suffix: "şarjı düştü",
    update_avail_title: "BatTray Güncellemesi Mevcut",
    update_avail_body: "Yeni sürümü indirmek için bu bildirime veya sağ tık menüsüne tıklayın.",
    update_uptodate_title: "BatTray Güncel",
    update_uptodate_body: "Zaten en son sürümü kullanıyorsunuz",
    update_failed_title: "Güncelleme Kontrolü Başarısız",
    update_failed_body: "GitHub'a bağlanılamadı. İnternet bağlantınızı kontrol edin.",
    tray_empty_tip: "BatTray — Bağlı kablosuz cihaz yok",
};

const EN: Strings = Strings {
    title: "Battery Status",
    device_singular: "device",
    device_plural: "devices",
    no_devices: "No wireless devices connected",
    charging: "Charging",
    full: "Full",
    sleeping: "Sleep",
    updated: "Updated",
    taskbar_bar_on: "Taskbar Bar: On",
    taskbar_bar_off: "Taskbar Bar: Off",
    menu_refresh: "Refresh Now",
    menu_unpin: "Unpin Device (Auto)",
    menu_taskbar_bar: "Show Expanded Taskbar Widget",
    menu_multi_tray: "Separate Tray Icon Per Device",
    menu_devices: "Visible Devices",
    menu_no_devices_item: "(No connected devices)",
    menu_low_notify: "Low Battery Alert (≤ 20%)",
    menu_interval: "Refresh Interval",
    menu_interval_30: "30 seconds",
    menu_interval_60: "60 seconds",
    menu_interval_180: "180 seconds (Recommended)",
    menu_interval_300: "300 seconds (5 min)",
    menu_language: "Language / Dil",
    menu_lang_auto: "Auto (System)",
    menu_lang_tr: "Türkçe",
    menu_lang_en: "English",
    menu_autostart: "Start with Windows",
    menu_check_updates: "Check for Updates",
    menu_checking_updates: "Checking for Updates...",
    menu_update_available: "Download Update",
    menu_exit: "Exit",
    low_batt_title: "Low Battery",
    low_batt_body_suffix: "battery is low",
    update_avail_title: "BatTray Update Available",
    update_avail_body: "Click this notification or the Update menu item to download.",
    update_uptodate_title: "BatTray Is Up to Date",
    update_uptodate_body: "You are already running the latest version",
    update_failed_title: "Update Check Failed",
    update_failed_body: "Could not reach GitHub. Please check your internet connection.",
    tray_empty_tip: "BatTray — No wireless devices connected",
};

pub fn tr() -> &'static Strings {
    match lang() {
        Lang::Tr => &TR,
        Lang::En => &EN,
    }
}

pub fn device_kind_label(kind: DeviceKind) -> &'static str {
    match lang() {
        Lang::Tr => match kind {
            DeviceKind::Mouse => "Mouse",
            DeviceKind::Headset => "Kulaklık",
            DeviceKind::Gamepad => "Kontrolcü",
            DeviceKind::Keyboard => "Klavye",
            DeviceKind::Speaker => "Hoparlör",
            DeviceKind::Phone => "Telefon",
            DeviceKind::Bluetooth => "Bluetooth",
        },
        Lang::En => match kind {
            DeviceKind::Mouse => "Mouse",
            DeviceKind::Headset => "Headset",
            DeviceKind::Gamepad => "Controller",
            DeviceKind::Keyboard => "Keyboard",
            DeviceKind::Speaker => "Speaker",
            DeviceKind::Phone => "Phone",
            DeviceKind::Bluetooth => "Bluetooth",
        },
    }
}

pub fn format_percent(pct: u8) -> String {
    match lang() {
        Lang::Tr => format!("%{}", pct),
        Lang::En => format!("{}%", pct),
    }
}
