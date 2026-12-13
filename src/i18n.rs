use std::sync::atomic::{AtomicU8, Ordering};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

use crate::model::{BatteryEta, DeviceKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LangPref {
    Auto,
    En,
    Tr,
    De,
    Es,
    Ru,
    Ja,
}

impl LangPref {
    pub fn as_str(self) -> &'static str {
        match self {
            LangPref::Auto => "auto",
            LangPref::En => "en",
            LangPref::Tr => "tr",
            LangPref::De => "de",
            LangPref::Es => "es",
            LangPref::Ru => "ru",
            LangPref::Ja => "ja",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("tr") {
            LangPref::Tr
        } else if s.eq_ignore_ascii_case("en") {
            LangPref::En
        } else if s.eq_ignore_ascii_case("de") {
            LangPref::De
        } else if s.eq_ignore_ascii_case("es") {
            LangPref::Es
        } else if s.eq_ignore_ascii_case("ru") {
            LangPref::Ru
        } else if s.eq_ignore_ascii_case("ja") {
            LangPref::Ja
        } else {
            LangPref::Auto
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Tr,
    De,
    Es,
    Ru,
    Ja,
}

// 0 = Auto, 1 = En, 2 = Tr, 3 = De, 4 = Es, 5 = Ru, 6 = Ja
static LANG_PREF: AtomicU8 = AtomicU8::new(0);

pub fn set_lang_pref(pref: LangPref) {
    let v = match pref {
        LangPref::Auto => 0,
        LangPref::En => 1,
        LangPref::Tr => 2,
        LangPref::De => 3,
        LangPref::Es => 4,
        LangPref::Ru => 5,
        LangPref::Ja => 6,
    };
    LANG_PREF.store(v, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match LANG_PREF.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::Tr,
        3 => Lang::De,
        4 => Lang::Es,
        5 => Lang::Ru,
        6 => Lang::Ja,
        _ => {
            let lang_id = unsafe { GetUserDefaultUILanguage() };
            match lang_id & 0x03FF {
                0x1F => Lang::Tr,
                0x07 => Lang::De,
                0x0A => Lang::Es,
                0x19 => Lang::Ru,
                0x11 => Lang::Ja,
                _ => Lang::En,
            }
        }
    }
}

#[allow(dead_code)]
pub struct Strings {
    pub title: &'static str,
    pub device_singular: &'static str,
    pub device_plural: &'static str,
    pub no_devices: &'static str,
    pub charging: &'static str,
    pub full: &'static str,
    pub sleeping: &'static str,
    pub updated: &'static str,
    pub eta_measuring: &'static str,
    pub since_charge_prefix: &'static str,
    pub settings_title: &'static str,
    pub sec_appearance: &'static str,
    pub sec_notifications: &'static str,
    pub sec_system: &'static str,
    pub pos_label: &'static str,
    pub pos_right: &'static str,
    pub pos_left: &'static str,
    pub monitor_label: &'static str,
    pub monitor_primary: &'static str,
    pub full_notify_label: &'static str,
    pub quiet_games_label: &'static str,
    pub menu_settings: &'static str,
    pub taskbar_bar_on: &'static str,
    pub taskbar_bar_off: &'static str,
    pub menu_refresh: &'static str,
    pub menu_unpin: &'static str,
    pub menu_taskbar_bar: &'static str,
    pub menu_compact_bar: &'static str,
    pub menu_multi_tray: &'static str,
    pub menu_devices: &'static str,
    pub menu_no_devices_item: &'static str,
    pub menu_dev_show: &'static str,
    pub menu_dev_move_up: &'static str,
    pub menu_dev_move_down: &'static str,
    pub menu_dev_rename: &'static str,
    pub menu_dev_reset_name: &'static str,
    pub menu_low_notify_root: &'static str,
    pub menu_low_notify_enabled: &'static str,
    pub menu_interval: &'static str,
    pub menu_interval_30: &'static str,
    pub menu_interval_60: &'static str,
    pub menu_interval_180: &'static str,
    pub menu_interval_300: &'static str,
    pub menu_language: &'static str,
    pub menu_lang_auto: &'static str,
    pub menu_lang_tr: &'static str,
    pub menu_lang_en: &'static str,
    pub menu_lang_de: &'static str,
    pub menu_lang_es: &'static str,
    pub menu_lang_ru: &'static str,
    pub menu_lang_ja: &'static str,
    pub menu_autostart: &'static str,
    pub menu_check_updates: &'static str,
    pub menu_checking_updates: &'static str,
    pub menu_update_available: &'static str,
    pub menu_exit: &'static str,
    pub low_batt_title: &'static str,
    pub low_batt_body_suffix: &'static str,
    pub full_batt_title: &'static str,
    pub full_batt_body: &'static str,
    pub update_avail_title: &'static str,
    pub update_avail_body: &'static str,
    pub update_uptodate_title: &'static str,
    pub update_uptodate_body: &'static str,
    pub update_failed_title: &'static str,
    pub update_failed_body: &'static str,
    pub rename_title: &'static str,
    pub btn_ok: &'static str,
    pub btn_cancel: &'static str,
    pub tray_empty_tip: &'static str,
    pub monochrome_bar_label: &'static str,
    pub low_sound_label: &'static str,
    pub btn_report_device: &'static str,
    pub menu_updating: &'static str,
    pub report_copied_title: &'static str,
    pub report_copied_body: &'static str,
    pub update_install_failed_title: &'static str,
    pub update_install_failed_body: &'static str,
    pub style_label: &'static str,
    pub style_full: &'static str,
    pub style_compact: &'static str,
    pub style_percent: &'static str,
    pub hotkey_label: &'static str,
    pub export_json_label: &'static str,
    pub life_suffix: &'static str,
    pub theme_label: &'static str,
    pub theme_auto: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub theme_oled: &'static str,
    pub accent_label: &'static str,
    pub glass_effect_label: &'static str,
    pub hide_sleeping_label: &'static str,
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
    eta_measuring: "Ölçülüyor...",
    since_charge_prefix: "Son şarj",
    settings_title: "Ayarlar",
    sec_appearance: "Görünüm",
    sec_notifications: "Bildirimler",
    sec_system: "Sistem",
    pos_label: "Konum",
    pos_right: "Sağ",
    pos_left: "Sol",
    monitor_label: "Monitör",
    monitor_primary: "Ana",
    full_notify_label: "Şarj Doldu Bildirimi (%100)",
    quiet_games_label: "Oyundayken Sessiz Mod",
    menu_settings: "Ayarlar...",
    taskbar_bar_on: "Görev Çubuğu: Açık",
    taskbar_bar_off: "Görev Çubuğu: Kapalı",
    menu_refresh: "Şimdi Yenile",
    menu_unpin: "Sabitlemeyi Kaldır (Otomatik)",
    menu_taskbar_bar: "Görev Çubuğunda Genişletilmiş Göster",
    menu_compact_bar: "Kompakt Görev Çubuğu Modu",
    menu_multi_tray: "Tepside Her Cihaz İçin Ayrı Simge",
    menu_devices: "Cihazları Yönet",
    menu_no_devices_item: "(Bağlı cihaz yok)",
    menu_dev_show: "Görev Çubuğunda Göster",
    menu_dev_move_up: "Yukarı Taşı",
    menu_dev_move_down: "Aşağı Taşı",
    menu_dev_rename: "Yeniden Adlandır...",
    menu_dev_reset_name: "İsmi Sıfırla",
    menu_low_notify_root: "Düşük Pil Bildirimi",
    menu_low_notify_enabled: "Açık",
    menu_interval: "Yenileme Sıklığı",
    menu_interval_30: "30 saniye",
    menu_interval_60: "60 saniye",
    menu_interval_180: "180 saniye (Önerilen)",
    menu_interval_300: "300 saniye (5 dk)",
    menu_language: "Dil / Language",
    menu_lang_auto: "Otomatik (Sistem)",
    menu_lang_tr: "Türkçe",
    menu_lang_en: "English",
    menu_lang_de: "Deutsch",
    menu_lang_es: "Español",
    menu_lang_ru: "Русский",
    menu_lang_ja: "日本語",
    menu_autostart: "Windows Başlangıcında Çalıştır",
    menu_check_updates: "Güncellemeleri Kontrol Et",
    menu_checking_updates: "Güncellemeler Kontrol Ediliyor...",
    menu_update_available: "Yeni Sürüm İndir",
    menu_exit: "Çıkış",
    low_batt_title: "Düşük Pil",
    low_batt_body_suffix: "şarjı düştü",
    full_batt_title: "Şarj Doldu",
    full_batt_body: "%100 doldu — kabloyu çıkarabilirsiniz.",
    update_avail_title: "BatTray Güncellemesi Mevcut",
    update_avail_body: "Yeni sürümü indirmek için bu bildirime veya sağ tık menüsüne tıklayın.",
    update_uptodate_title: "BatTray Güncel",
    update_uptodate_body: "Zaten en son sürümü kullanıyorsunuz",
    update_failed_title: "Güncelleme Kontrolü Başarısız",
    update_failed_body: "GitHub'a bağlanılamadı. İnternet bağlantınızı kontrol edin.",
    rename_title: "Cihazı Yeniden Adlandır",
    btn_ok: "Kaydet",
    btn_cancel: "İptal",
    tray_empty_tip: "BatTray — Bağlı kablosuz cihaz yok",
    monochrome_bar_label: "Sade Görev Çubuğu",
    low_sound_label: "Düşük Pil Sesi",
    btn_report_device: "Cihaz Bildir",
    menu_updating: "Güncelleniyor...",
    report_copied_title: "HID Raporu Kopyalandı",
    report_copied_body: "Açılan GitHub sayfasına yapıştırıp (Ctrl+V) cihaz desteği isteyebilirsiniz.",
    update_install_failed_title: "Otomatik Güncelleme",
    update_install_failed_body: "Manuel indirmeniz için GitHub sürüm sayfası açıldı.",
    style_label: "Stil",
    style_full: "Tam",
    style_compact: "Kompakt",
    style_percent: "Yüzde",
    hotkey_label: "Kısayol (Ctrl+Alt+B)",
    export_json_label: "status.json (OBS / Deck)",
    life_suffix: "sa ömür",
    theme_label: "Tema",
    theme_auto: "Oto",
    theme_dark: "Koyu",
    theme_light: "Açık",
    theme_oled: "OLED",
    accent_label: "Vurgu",
    glass_effect_label: "Cam Efekti (Acrylic)",
    hide_sleeping_label: "Uyuyanı Çubukta Gizle",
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
    eta_measuring: "Estimating...",
    since_charge_prefix: "Since charge",
    settings_title: "Settings",
    sec_appearance: "Appearance",
    sec_notifications: "Notifications",
    sec_system: "System",
    pos_label: "Position",
    pos_right: "Right",
    pos_left: "Left",
    monitor_label: "Monitor",
    monitor_primary: "Primary",
    full_notify_label: "Full Charge Alert (100%)",
    quiet_games_label: "Quiet in Fullscreen Games",
    menu_settings: "Settings...",
    taskbar_bar_on: "Taskbar Bar: On",
    taskbar_bar_off: "Taskbar Bar: Off",
    menu_refresh: "Refresh Now",
    menu_unpin: "Unpin Device (Auto)",
    menu_taskbar_bar: "Show Expanded Taskbar Widget",
    menu_compact_bar: "Compact Taskbar Mode",
    menu_multi_tray: "Separate Tray Icon Per Device",
    menu_devices: "Manage Devices",
    menu_no_devices_item: "(No connected devices)",
    menu_dev_show: "Show in Taskbar",
    menu_dev_move_up: "Move Up",
    menu_dev_move_down: "Move Down",
    menu_dev_rename: "Rename...",
    menu_dev_reset_name: "Reset Name",
    menu_low_notify_root: "Low Battery Alert",
    menu_low_notify_enabled: "Enabled",
    menu_interval: "Refresh Interval",
    menu_interval_30: "30 seconds",
    menu_interval_60: "60 seconds",
    menu_interval_180: "180 seconds (Recommended)",
    menu_interval_300: "300 seconds (5 min)",
    menu_language: "Language / Dil",
    menu_lang_auto: "Auto (System)",
    menu_lang_tr: "Türkçe",
    menu_lang_en: "English",
    menu_lang_de: "Deutsch",
    menu_lang_es: "Español",
    menu_lang_ru: "Русский",
    menu_lang_ja: "日本語",
    menu_autostart: "Start with Windows",
    menu_check_updates: "Check for Updates",
    menu_checking_updates: "Checking for Updates...",
    menu_update_available: "Download Update",
    menu_exit: "Exit",
    low_batt_title: "Low Battery",
    low_batt_body_suffix: "battery is low",
    full_batt_title: "Battery Full",
    full_batt_body: "100% charged — you can unplug now.",
    update_avail_title: "BatTray Update Available",
    update_avail_body: "Click this notification or the Update menu item to download.",
    update_uptodate_title: "BatTray Is Up to Date",
    update_uptodate_body: "You are already running the latest version",
    update_failed_title: "Update Check Failed",
    update_failed_body: "Could not reach GitHub. Please check your internet connection.",
    rename_title: "Rename Device",
    btn_ok: "Save",
    btn_cancel: "Cancel",
    tray_empty_tip: "BatTray — No wireless devices connected",
    monochrome_bar_label: "Monochrome Taskbar",
    low_sound_label: "Low-Battery Sound",
    btn_report_device: "Report Device",
    menu_updating: "Updating...",
    report_copied_title: "HID Report Copied",
    report_copied_body: "Paste (Ctrl+V) into the opened GitHub issue to request support.",
    update_install_failed_title: "Auto-Update Fallback",
    update_install_failed_body: "Opened GitHub release page so you can download manually.",
    style_label: "Style",
    style_full: "Full",
    style_compact: "Compact",
    style_percent: "Text",
    hotkey_label: "Hotkey (Ctrl+Alt+B)",
    export_json_label: "Export status.json (OBS)",
    life_suffix: "h life",
    theme_label: "Theme",
    theme_auto: "Auto",
    theme_dark: "Dark",
    theme_light: "Light",
    theme_oled: "OLED",
    accent_label: "Accent",
    glass_effect_label: "Glass Effect (Acrylic)",
    hide_sleeping_label: "Hide Sleeping on Bar",
};

const DE: Strings = Strings {
    title: "Akkustatus",
    device_singular: "Gerät",
    device_plural: "Geräte",
    no_devices: "Keine kabellosen Geräte verbunden",
    charging: "Lädt",
    full: "Voll",
    sleeping: "Ruhezustand",
    updated: "Aktualisiert",
    eta_measuring: "Wird berechnet...",
    since_charge_prefix: "Seit Ladung",
    settings_title: "Einstellungen",
    sec_appearance: "Darstellung",
    sec_notifications: "Meldungen",
    sec_system: "System",
    pos_label: "Position",
    pos_right: "Rechts",
    pos_left: "Links",
    monitor_label: "Monitor",
    monitor_primary: "Primär",
    full_notify_label: "Vollgeladen-Meldung (100%)",
    quiet_games_label: "Ruhemodus in Spielen",
    menu_settings: "Einstellungen...",
    taskbar_bar_on: "Taskleisten-Widget: Ein",
    taskbar_bar_off: "Taskleisten-Widget: Aus",
    menu_refresh: "Jetzt aktualisieren",
    menu_unpin: "Fixierung aufheben (Auto)",
    menu_taskbar_bar: "Taskleisten-Widget anzeigen",
    menu_compact_bar: "Kompakter Taskleisten-Modus",
    menu_multi_tray: "Separates Tray-Symbol pro Gerät",
    menu_devices: "Geräte verwalten",
    menu_no_devices_item: "(Keine verbundenen Geräte)",
    menu_dev_show: "In Taskleiste anzeigen",
    menu_dev_move_up: "Nach oben",
    menu_dev_move_down: "Nach unten",
    menu_dev_rename: "Umbenennen...",
    menu_dev_reset_name: "Name zurücksetzen",
    menu_low_notify_root: "Akkuwarnung",
    menu_low_notify_enabled: "Aktiviert",
    menu_interval: "Aktualisierungsintervall",
    menu_interval_30: "30 Sekunden",
    menu_interval_60: "60 Sekunden",
    menu_interval_180: "180 Sekunden (Empfohlen)",
    menu_interval_300: "300 Sekunden (5 Min.)",
    menu_language: "Sprache / Language",
    menu_lang_auto: "Automatisch (System)",
    menu_lang_tr: "Türkçe",
    menu_lang_en: "English",
    menu_lang_de: "Deutsch",
    menu_lang_es: "Español",
    menu_lang_ru: "Русский",
    menu_lang_ja: "日本語",
    menu_autostart: "Mit Windows starten",
    menu_check_updates: "Nach Updates suchen",
    menu_checking_updates: "Suche nach Updates...",
    menu_update_available: "Update herunterladen",
    menu_exit: "Beenden",
    low_batt_title: "Akku schwach",
    low_batt_body_suffix: "Akkustand niedrig",
    full_batt_title: "Akku voll",
    full_batt_body: "100% geladen — Kabel kann entfernt werden.",
    update_avail_title: "BatTray-Update verfügbar",
    update_avail_body: "Klicken Sie auf diese Meldung oder das Menü zum Herunterladen.",
    update_uptodate_title: "BatTray ist aktuell",
    update_uptodate_body: "Sie verwenden bereits die neueste Version",
    update_failed_title: "Update-Prüfung fehlgeschlagen",
    update_failed_body: "GitHub nicht erreichbar. Prüfen Sie Ihre Internetverbindung.",
    rename_title: "Gerät umbenennen",
    btn_ok: "Speichern",
    btn_cancel: "Abbrechen",
    tray_empty_tip: "BatTray — Keine kabellosen Geräte verbunden",
    monochrome_bar_label: "Monochrome Taskleiste",
    low_sound_label: "Warnton bei schwachem Akku",
    btn_report_device: "Gerät melden",
    menu_updating: "Aktualisiere...",
    report_copied_title: "HID-Bericht kopiert",
    report_copied_body: "Fügen Sie ihn (Strg+V) im geöffneten GitHub-Issue ein.",
    update_install_failed_title: "Update-Hinweis",
    update_install_failed_body: "GitHub-Release-Seite zum manuellen Download geöffnet.",
    style_label: "Stil",
    style_full: "Voll",
    style_compact: "Kompakt",
    style_percent: "Text",
    hotkey_label: "Hotkey (Strg+Alt+B)",
    export_json_label: "status.json (OBS / Deck)",
    life_suffix: "Std.",
    theme_label: "Design",
    theme_auto: "Auto",
    theme_dark: "Dunkel",
    theme_light: "Hell",
    theme_oled: "OLED",
    accent_label: "Akzent",
    glass_effect_label: "Glaseffekt (Acrylic)",
    hide_sleeping_label: "Schlafende ausblenden",
};

const ES: Strings = Strings {
    title: "Estado de Batería",
    device_singular: "dispositivo",
    device_plural: "dispositivos",
    no_devices: "No hay dispositivos inalámbricos",
    charging: "Cargando",
    full: "Completa",
    sleeping: "Reposo",
    updated: "Actualizado",
    eta_measuring: "Calculando...",
    since_charge_prefix: "Desde carga",
    settings_title: "Ajustes",
    sec_appearance: "Apariencia",
    sec_notifications: "Notificaciones",
    sec_system: "Sistema",
    pos_label: "Posición",
    pos_right: "Derecha",
    pos_left: "Izquierda",
    monitor_label: "Monitor",
    monitor_primary: "Principal",
    full_notify_label: "Alerta carga completa (100%)",
    quiet_games_label: "Silencio en juegos",
    menu_settings: "Ajustes...",
    taskbar_bar_on: "Barra de tareas: Sí",
    taskbar_bar_off: "Barra de tareas: No",
    menu_refresh: "Actualizar ahora",
    menu_unpin: "Desanclar (Automático)",
    menu_taskbar_bar: "Mostrar widget en barra de tareas",
    menu_compact_bar: "Modo compacto en barra",
    menu_multi_tray: "Icono separado por dispositivo",
    menu_devices: "Gestionar dispositivos",
    menu_no_devices_item: "(Sin dispositivos conectados)",
    menu_dev_show: "Mostrar en barra",
    menu_dev_move_up: "Subir",
    menu_dev_move_down: "Bajar",
    menu_dev_rename: "Renombrar...",
    menu_dev_reset_name: "Restablecer nombre",
    menu_low_notify_root: "Alerta de batería baja",
    menu_low_notify_enabled: "Activado",
    menu_interval: "Intervalo de actualización",
    menu_interval_30: "30 segundos",
    menu_interval_60: "60 segundos",
    menu_interval_180: "180 segundos (Recomendado)",
    menu_interval_300: "300 segundos (5 min)",
    menu_language: "Idioma / Language",
    menu_lang_auto: "Automático (Sistema)",
    menu_lang_tr: "Türkçe",
    menu_lang_en: "English",
    menu_lang_de: "Deutsch",
    menu_lang_es: "Español",
    menu_lang_ru: "Русский",
    menu_lang_ja: "日本語",
    menu_autostart: "Iniciar con Windows",
    menu_check_updates: "Buscar actualizaciones",
    menu_checking_updates: "Buscando actualizaciones...",
    menu_update_available: "Descargar actualización",
    menu_exit: "Salir",
    low_batt_title: "Batería baja",
    low_batt_body_suffix: "batería baja",
    full_batt_title: "Batería completa",
    full_batt_body: "100% cargada — puedes desconectar el cable.",
    update_avail_title: "Actualización de BatTray disponible",
    update_avail_body: "Haz clic aquí o en el menú para descargar la nueva versión.",
    update_uptodate_title: "BatTray está actualizado",
    update_uptodate_body: "Ya tienes la última versión",
    update_failed_title: "Error al buscar actualizaciones",
    update_failed_body: "No se pudo conectar con GitHub. Revisa tu conexión.",
    rename_title: "Renombrar dispositivo",
    btn_ok: "Guardar",
    btn_cancel: "Cancelar",
    tray_empty_tip: "BatTray — Sin dispositivos inalámbricos",
    monochrome_bar_label: "Barra monocromática",
    low_sound_label: "Sonido de batería baja",
    btn_report_device: "Reportar",
    menu_updating: "Actualizando...",
    report_copied_title: "Informe HID copiado",
    report_copied_body: "Pégalo (Ctrl+V) en el issue de GitHub abierto.",
    update_install_failed_title: "Actualización",
    update_install_failed_body: "Se abrió la página de GitHub para descarga manual.",
    style_label: "Estilo",
    style_full: "Completo",
    style_compact: "Compacto",
    style_percent: "Texto",
    hotkey_label: "Atajo (Ctrl+Alt+B)",
    export_json_label: "Exportar status.json",
    life_suffix: "h vida",
    theme_label: "Tema",
    theme_auto: "Auto",
    theme_dark: "Oscuro",
    theme_light: "Claro",
    theme_oled: "OLED",
    accent_label: "Acento",
    glass_effect_label: "Efecto Cristal",
    hide_sleeping_label: "Ocultar en reposo",
};

const RU: Strings = Strings {
    title: "Заряд устройств",
    device_singular: "устр.",
    device_plural: "устр.",
    no_devices: "Нет беспроводных устройств",
    charging: "Зарядка",
    full: "Заряжено",
    sleeping: "Сон",
    updated: "Обновлено",
    eta_measuring: "Оценка...",
    since_charge_prefix: "После зарядки",
    settings_title: "Настройки",
    sec_appearance: "Вид",
    sec_notifications: "Уведомления",
    sec_system: "Система",
    pos_label: "Позиция",
    pos_right: "Справа",
    pos_left: "Слева",
    monitor_label: "Монитор",
    monitor_primary: "Основной",
    full_notify_label: "Уведомление о 100%",
    quiet_games_label: "Тихий режим в играх",
    menu_settings: "Настройки...",
    taskbar_bar_on: "Панель задач: Вкл",
    taskbar_bar_off: "Панель задач: Выкл",
    menu_refresh: "Обновить сейчас",
    menu_unpin: "Открепить (Авто)",
    menu_taskbar_bar: "Виджет на панели задач",
    menu_compact_bar: "Компактный режим панели",
    menu_multi_tray: "Отдельная иконка для каждого",
    menu_devices: "Управление устройствами",
    menu_no_devices_item: "(Нет подключённых устройств)",
    menu_dev_show: "Показывать на панели",
    menu_dev_move_up: "Выше",
    menu_dev_move_down: "Ниже",
    menu_dev_rename: "Переименовать...",
    menu_dev_reset_name: "Сбросить имя",
    menu_low_notify_root: "Низкий заряд",
    menu_low_notify_enabled: "Включено",
    menu_interval: "Интервал опроса",
    menu_interval_30: "30 секунд",
    menu_interval_60: "60 секунд",
    menu_interval_180: "180 секунд (Реком.)",
    menu_interval_300: "300 секунд (5 мин)",
    menu_language: "Язык / Language",
    menu_lang_auto: "Авто (Система)",
    menu_lang_tr: "Türkçe",
    menu_lang_en: "English",
    menu_lang_de: "Deutsch",
    menu_lang_es: "Español",
    menu_lang_ru: "Русский",
    menu_lang_ja: "日本語",
    menu_autostart: "Запускать с Windows",
    menu_check_updates: "Проверить обновления",
    menu_checking_updates: "Проверка обновлений...",
    menu_update_available: "Скачать обновление",
    menu_exit: "Выход",
    low_batt_title: "Низкий заряд",
    low_batt_body_suffix: "низкий заряд",
    full_batt_title: "Зарядка завершена",
    full_batt_body: "Заряжено на 100% — можно отключить кабель.",
    update_avail_title: "Доступно обновление BatTray",
    update_avail_body: "Нажмите на уведомление или пункт меню для загрузки.",
    update_uptodate_title: "BatTray актуален",
    update_uptodate_body: "Установлена последняя версия",
    update_failed_title: "Ошибка проверки обновлений",
    update_failed_body: "Не удалось подключиться к GitHub.",
    rename_title: "Переименовать устройство",
    btn_ok: "Сохранить",
    btn_cancel: "Отмена",
    tray_empty_tip: "BatTray — Нет беспроводных устройств",
    monochrome_bar_label: "Монохромная панель",
    low_sound_label: "Звук при низком заряде",
    btn_report_device: "Сообщить",
    menu_updating: "Обновление...",
    report_copied_title: "HID-отчёт скопирован",
    report_copied_body: "Вставьте (Ctrl+V) в открытый GitHub Issue.",
    update_install_failed_title: "Обновление",
    update_install_failed_body: "Открыта страница релиза GitHub для ручной загрузки.",
    style_label: "Стиль",
    style_full: "Полный",
    style_compact: "Компакт",
    style_percent: "Текст",
    hotkey_label: "Хоткей (Ctrl+Alt+B)",
    export_json_label: "Экспорт status.json",
    life_suffix: "ч",
    theme_label: "Тема",
    theme_auto: "Авто",
    theme_dark: "Тёмн.",
    theme_light: "Светл.",
    theme_oled: "OLED",
    accent_label: "Акцент",
    glass_effect_label: "Эффект стекла",
    hide_sleeping_label: "Скрывать спящие",
};

const JA: Strings = Strings {
    title: "バッテリー状態",
    device_singular: "台",
    device_plural: "台",
    no_devices: "ワイヤレスデバイス未接続",
    charging: "充電中",
    full: "満充電",
    sleeping: "スリープ",
    updated: "更新",
    eta_measuring: "計測中...",
    since_charge_prefix: "充電後",
    settings_title: "設定",
    sec_appearance: "外観",
    sec_notifications: "通知",
    sec_system: "システム",
    pos_label: "位置",
    pos_right: "右",
    pos_left: "左",
    monitor_label: "モニター",
    monitor_primary: "メイン",
    full_notify_label: "満充電通知 (100%)",
    quiet_games_label: "ゲーム中は通知オフ",
    menu_settings: "設定...",
    taskbar_bar_on: "タスクバー表示: オン",
    taskbar_bar_off: "タスクバー表示: オフ",
    menu_refresh: "今すぐ更新",
    menu_unpin: "固定解除 (自動)",
    menu_taskbar_bar: "タスクバーに拡張表示",
    menu_compact_bar: "コンパクト表示モード",
    menu_multi_tray: "デバイスごとにトレイアイコン表示",
    menu_devices: "デバイス管理",
    menu_no_devices_item: "(接続デバイスなし)",
    menu_dev_show: "タスクバーに表示",
    menu_dev_move_up: "上へ移動",
    menu_dev_move_down: "下へ移動",
    menu_dev_rename: "名前を変更...",
    menu_dev_reset_name: "名前をリセット",
    menu_low_notify_root: "バッテリー低下通知",
    menu_low_notify_enabled: "有効",
    menu_interval: "更新間隔",
    menu_interval_30: "30秒",
    menu_interval_60: "60秒",
    menu_interval_180: "180秒 (推奨)",
    menu_interval_300: "300秒 (5分)",
    menu_language: "言語 / Language",
    menu_lang_auto: "自動 (システム)",
    menu_lang_tr: "Türkçe",
    menu_lang_en: "English",
    menu_lang_de: "Deutsch",
    menu_lang_es: "Español",
    menu_lang_ru: "Русский",
    menu_lang_ja: "日本語",
    menu_autostart: "Windows起動時に自動実行",
    menu_check_updates: "アップデートを確認",
    menu_checking_updates: "アップデートを確認中...",
    menu_update_available: "アップデートをダウンロード",
    menu_exit: "終了",
    low_batt_title: "バッテリー低下",
    low_batt_body_suffix: "バッテリー残量が低下しています",
    full_batt_title: "充電完了",
    full_batt_body: "100% 充電完了 — ケーブルを外せます。",
    update_avail_title: "BatTray の更新があります",
    update_avail_body: "通知またはメニューをクリックしてダウンロードできます。",
    update_uptodate_title: "BatTray は最新です",
    update_uptodate_body: "最新バージョンを使用しています",
    update_failed_title: "更新確認に失敗しました",
    update_failed_body: "GitHubに接続できませんでした。",
    rename_title: "デバイス名の変更",
    btn_ok: "保存",
    btn_cancel: "キャンセル",
    tray_empty_tip: "BatTray — ワイヤレスデバイス未接続",
    monochrome_bar_label: "モノクロ タスクバー",
    low_sound_label: "低バッテリー警告音",
    btn_report_device: "デバイス報告",
    menu_updating: "更新中...",
    report_copied_title: "HIDレポートをコピーしました",
    report_copied_body: "開いたGitHub Issueに貼り付けて(Ctrl+V)ください。",
    update_install_failed_title: "アップデート",
    update_install_failed_body: "手動ダウンロード用にGitHubページを開きました。",
    style_label: "スタイル",
    style_full: "フル",
    style_compact: "コンパクト",
    style_percent: "数値",
    hotkey_label: "ショートカット (Ctrl+Alt+B)",
    export_json_label: "status.json 出力 (OBS)",
    life_suffix: "時間",
    theme_label: "テーマ",
    theme_auto: "自動",
    theme_dark: "ダーク",
    theme_light: "ライト",
    theme_oled: "OLED",
    accent_label: "アクセント",
    glass_effect_label: "ガラス効果 (Acrylic)",
    hide_sleeping_label: "スリープ中を非表示",
};

pub fn tr() -> &'static Strings {
    match lang() {
        Lang::Tr => &TR,
        Lang::En => &EN,
        Lang::De => &DE,
        Lang::Es => &ES,
        Lang::Ru => &RU,
        Lang::Ja => &JA,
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
        Lang::De => match kind {
            DeviceKind::Mouse => "Maus",
            DeviceKind::Headset => "Headset",
            DeviceKind::Gamepad => "Controller",
            DeviceKind::Keyboard => "Tastatur",
            DeviceKind::Speaker => "Lautsprecher",
            DeviceKind::Phone => "Telefon",
            DeviceKind::Bluetooth => "Bluetooth",
        },
        Lang::Es => match kind {
            DeviceKind::Mouse => "Ratón",
            DeviceKind::Headset => "Auriculares",
            DeviceKind::Gamepad => "Mando",
            DeviceKind::Keyboard => "Teclado",
            DeviceKind::Speaker => "Altavoz",
            DeviceKind::Phone => "Teléfono",
            DeviceKind::Bluetooth => "Bluetooth",
        },
        Lang::Ru => match kind {
            DeviceKind::Mouse => "Мышь",
            DeviceKind::Headset => "Гарнитура",
            DeviceKind::Gamepad => "Геймпад",
            DeviceKind::Keyboard => "Клавиатура",
            DeviceKind::Speaker => "Колонка",
            DeviceKind::Phone => "Телефон",
            DeviceKind::Bluetooth => "Bluetooth",
        },
        Lang::Ja => match kind {
            DeviceKind::Mouse => "マウス",
            DeviceKind::Headset => "ヘッドセット",
            DeviceKind::Gamepad => "コントローラー",
            DeviceKind::Keyboard => "キーボード",
            DeviceKind::Speaker => "スピーカー",
            DeviceKind::Phone => "スマートフォン",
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
        _ => format!("{}%", pct),
    }
}

pub fn format_eta_for(l: Lang, eta: BatteryEta) -> String {
    match eta {
        BatteryEta::Measured(minutes) => {
            if minutes >= 60 {
                let hrs = (minutes + 30) / 60;
                match l {
                    Lang::Tr => format!("~{} sa kaldı", hrs),
                    Lang::De => format!("noch ~{} Std.", hrs),
                    Lang::Es => format!("~{} h rest.", hrs),
                    Lang::Ru => format!("~{} ч ост.", hrs),
                    Lang::Ja => format!("残り約{}時間", hrs),
                    Lang::En => format!("~{}h left", hrs),
                }
            } else {
                match l {
                    Lang::Tr => format!("~{} dk kaldı", minutes),
                    Lang::De => format!("noch ~{} Min.", minutes),
                    Lang::Es => format!("~{} min rest.", minutes),
                    Lang::Ru => format!("~{} мин ост.", minutes),
                    Lang::Ja => format!("残り約{}分", minutes),
                    Lang::En => format!("~{}m left", minutes),
                }
            }
        }
        BatteryEta::Estimated(minutes) => {
            if minutes >= 60 {
                let hrs = (minutes + 30) / 60;
                match l {
                    Lang::Tr => format!("~{} sa (tahmini)", hrs),
                    Lang::De => format!("~{} Std. (gesch.)", hrs),
                    Lang::Es => format!("~{} h (est.)", hrs),
                    Lang::Ru => format!("~{} ч (прим.)", hrs),
                    Lang::Ja => format!("約{}時間(推定)", hrs),
                    Lang::En => format!("~{}h (est.)", hrs),
                }
            } else {
                match l {
                    Lang::Tr => format!("~{} dk (tahmini)", minutes),
                    Lang::De => format!("~{} Min. (gesch.)", minutes),
                    Lang::Es => format!("~{} min (est.)", minutes),
                    Lang::Ru => format!("~{} мин (прим.)", minutes),
                    Lang::Ja => format!("約{}分(推定)", minutes),
                    Lang::En => format!("~{}m (est.)", minutes),
                }
            }
        }
    }
}

pub fn format_eta(eta: BatteryEta) -> String {
    format_eta_for(lang(), eta)
}

pub fn format_charge_eta_for(l: Lang, eta: BatteryEta) -> String {
    match eta {
        BatteryEta::Measured(minutes) => {
            if minutes >= 60 {
                let hrs = (minutes + 30) / 60;
                match l {
                    Lang::Tr => format!("~{} sa → %100", hrs),
                    Lang::De => format!("~{} Std. bis 100%", hrs),
                    Lang::Es => format!("~{} h a 100%", hrs),
                    Lang::Ru => format!("~{} ч до 100%", hrs),
                    Lang::Ja => format!("満充電まで約{}時間", hrs),
                    Lang::En => format!("~{}h to 100%", hrs),
                }
            } else {
                match l {
                    Lang::Tr => format!("~{} dk → %100", minutes),
                    Lang::De => format!("~{} Min. bis 100%", minutes),
                    Lang::Es => format!("~{} min a 100%", minutes),
                    Lang::Ru => format!("~{} мин до 100%", minutes),
                    Lang::Ja => format!("満充電まで約{}分", minutes),
                    Lang::En => format!("~{}m to 100%", minutes),
                }
            }
        }
        BatteryEta::Estimated(minutes) => {
            if minutes >= 60 {
                let hrs = (minutes + 30) / 60;
                match l {
                    Lang::Tr => format!("~{} sa → %100 (tahmini)", hrs),
                    Lang::De => format!("~{} Std. (gesch.)", hrs),
                    Lang::Es => format!("~{} h (est.)", hrs),
                    Lang::Ru => format!("~{} ч (прим.)", hrs),
                    Lang::Ja => format!("約{}時間(推定)", hrs),
                    Lang::En => format!("~{}h to 100% (est.)", hrs),
                }
            } else {
                match l {
                    Lang::Tr => format!("~{} dk → %100 (tahmini)", minutes),
                    Lang::De => format!("~{} Min. (gesch.)", minutes),
                    Lang::Es => format!("~{} min (est.)", minutes),
                    Lang::Ru => format!("~{} мин (прим.)", minutes),
                    Lang::Ja => format!("約{}分(推定)", minutes),
                    Lang::En => format!("~{}m to 100% (est.)", minutes),
                }
            }
        }
    }
}

pub fn format_charge_eta(eta: BatteryEta) -> String {
    format_charge_eta_for(lang(), eta)
}

pub fn format_duration_short_for(l: Lang, minutes: u32) -> String {
    let days = minutes / (24 * 60);
    let hrs = (minutes % (24 * 60)) / 60;
    let mins = minutes % 60;
    if days > 0 {
        match l {
            Lang::Tr => format!("{}g {}sa", days, hrs),
            Lang::De => format!("{}T {}Std", days, hrs),
            Lang::Es => format!("{}d {}h", days, hrs),
            Lang::Ru => format!("{}д {}ч", days, hrs),
            Lang::Ja => format!("{}日{}時間", days, hrs),
            Lang::En => format!("{}d {}h", days, hrs),
        }
    } else if hrs > 0 {
        match l {
            Lang::Tr => format!("{} sa", hrs),
            Lang::De => format!("{} Std", hrs),
            Lang::Es => format!("{} h", hrs),
            Lang::Ru => format!("{} ч", hrs),
            Lang::Ja => format!("{}時間", hrs),
            Lang::En => format!("{}h", hrs),
        }
    } else {
        match l {
            Lang::Tr => format!("{} dk", mins),
            Lang::De => format!("{} Min", mins),
            Lang::Es => format!("{} min", mins),
            Lang::Ru => format!("{} мин", mins),
            Lang::Ja => format!("{}分", mins),
            Lang::En => format!("{}m", mins),
        }
    }
}

pub fn format_duration_short(minutes: u32) -> String {
    format_duration_short_for(lang(), minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_seven_language_prefs() {
        assert_eq!(LangPref::from_str("auto"), LangPref::Auto);
        assert_eq!(LangPref::from_str("en"), LangPref::En);
        assert_eq!(LangPref::from_str("tr"), LangPref::Tr);
        assert_eq!(LangPref::from_str("de"), LangPref::De);
        assert_eq!(LangPref::from_str("es"), LangPref::Es);
        assert_eq!(LangPref::from_str("ru"), LangPref::Ru);
        assert_eq!(LangPref::from_str("ja"), LangPref::Ja);
        assert_eq!(LangPref::from_str("unknown"), LangPref::Auto);
    }

    #[test]
    fn formats_eta_in_hours_and_minutes() {
        assert_eq!(
            format_eta_for(Lang::En, BatteryEta::Measured(45)),
            "~45m left"
        );
        assert_eq!(
            format_eta_for(Lang::En, BatteryEta::Measured(720)),
            "~12h left"
        );
        assert_eq!(
            format_eta_for(Lang::Tr, BatteryEta::Measured(45)),
            "~45 dk kaldı"
        );
        assert_eq!(
            format_eta_for(Lang::Tr, BatteryEta::Measured(720)),
            "~12 sa kaldı"
        );
        assert_eq!(
            format_eta_for(Lang::De, BatteryEta::Measured(180)),
            "noch ~3 Std."
        );
        assert_eq!(
            format_eta_for(Lang::Ja, BatteryEta::Measured(90)),
            "残り約2時間"
        );
        assert_eq!(
            format_eta_for(Lang::Tr, BatteryEta::Estimated(2592)),
            "~43 sa (tahmini)"
        );
        assert_eq!(
            format_eta_for(Lang::En, BatteryEta::Estimated(2592)),
            "~43h (est.)"
        );
        assert_eq!(
            format_charge_eta_for(Lang::Tr, BatteryEta::Measured(25)),
            "~25 dk → %100"
        );
        assert_eq!(
            format_charge_eta_for(Lang::En, BatteryEta::Estimated(45)),
            "~45m to 100% (est.)"
        );
    }

    #[test]
    fn formats_duration_short_days_hours_minutes() {
        assert_eq!(format_duration_short_for(Lang::Tr, 45), "45 dk");
        assert_eq!(format_duration_short_for(Lang::Tr, 180), "3 sa");
        assert_eq!(
            format_duration_short_for(Lang::Tr, 2 * 1440 + 300),
            "2g 5sa"
        );
        assert_eq!(format_duration_short_for(Lang::En, 2 * 1440 + 300), "2d 5h");
    }
}
