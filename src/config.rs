use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD,
    REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

use crate::i18n::LangPref;
use crate::model::{DeviceBattery, DeviceKind};

pub const TASKBAR_OFFSET_MAX_PX: i32 = 800;
pub const TASKBAR_MONITOR_ALL: u8 = u8::MAX;
pub const PROVIDER_GROUPS: &[(&str, &str)] = &[
    ("razer", "Razer"),
    ("logitech", "Logitech"),
    ("asus", "ASUS"),
    ("steelseries", "SteelSeries"),
    ("corsair", "Corsair"),
    ("hyperx", "HyperX"),
    ("bluetooth", "Bluetooth"),
    ("controllers", "Gamepad"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarPosition {
    Right,
    Left,
}

impl TaskbarPosition {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskbarPosition::Right => "right",
            TaskbarPosition::Left => "left",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("left") {
            TaskbarPosition::Left
        } else {
            TaskbarPosition::Right
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarStyle {
    Full,
    Compact,
    PercentOnly,
    Ring,
    Stacked,
    Bar,
}

impl TaskbarStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskbarStyle::Full => "full",
            TaskbarStyle::Compact => "compact",
            TaskbarStyle::PercentOnly => "percent",
            TaskbarStyle::Ring => "ring",
            TaskbarStyle::Stacked => "stacked",
            TaskbarStyle::Bar => "bar",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("compact") {
            TaskbarStyle::Compact
        } else if s.eq_ignore_ascii_case("percent") {
            TaskbarStyle::PercentOnly
        } else if s.eq_ignore_ascii_case("ring") {
            TaskbarStyle::Ring
        } else if s.eq_ignore_ascii_case("stacked") {
            TaskbarStyle::Stacked
        } else if s.eq_ignore_ascii_case("bar") {
            TaskbarStyle::Bar
        } else {
            TaskbarStyle::Full
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarSpacing {
    Tight,
    Normal,
    Wide,
}

impl TaskbarSpacing {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tight => "tight",
            Self::Normal => "normal",
            Self::Wide => "wide",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("tight") {
            Self::Tight
        } else if s.eq_ignore_ascii_case("wide") {
            Self::Wide
        } else {
            Self::Normal
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationPref {
    System,
    On,
    Off,
}

impl AnimationPref {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::On => "on",
            Self::Off => "off",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("on") {
            Self::On
        } else if s.eq_ignore_ascii_case("off") {
            Self::Off
        } else {
            Self::System
        }
    }

    pub fn enabled(self) -> bool {
        match self {
            Self::System => crate::taskbar_bar::animations_enabled(),
            Self::On => true,
            Self::Off => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePref {
    Auto,
    Dark,
    Light,
    Oled,
}

impl ThemePref {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemePref::Auto => "auto",
            ThemePref::Dark => "dark",
            ThemePref::Light => "light",
            ThemePref::Oled => "oled",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("dark") {
            ThemePref::Dark
        } else if s.eq_ignore_ascii_case("light") {
            ThemePref::Light
        } else if s.eq_ignore_ascii_case("oled") {
            ThemePref::Oled
        } else {
            ThemePref::Auto
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccentPref {
    Auto,
    Cyan,
    Purple,
    Green,
    Orange,
    Rose,
}

impl AccentPref {
    pub fn as_str(self) -> &'static str {
        match self {
            AccentPref::Auto => "auto",
            AccentPref::Cyan => "cyan",
            AccentPref::Purple => "purple",
            AccentPref::Green => "green",
            AccentPref::Orange => "orange",
            AccentPref::Rose => "rose",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("cyan") {
            AccentPref::Cyan
        } else if s.eq_ignore_ascii_case("purple") {
            AccentPref::Purple
        } else if s.eq_ignore_ascii_case("green") {
            AccentPref::Green
        } else if s.eq_ignore_ascii_case("orange") {
            AccentPref::Orange
        } else if s.eq_ignore_ascii_case("rose") {
            AccentPref::Rose
        } else {
            AccentPref::Auto
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarScale {
    Small,
    Normal,
    Large,
}

impl TaskbarScale {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskbarScale::Small => "small",
            TaskbarScale::Normal => "normal",
            TaskbarScale::Large => "large",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("small") {
            TaskbarScale::Small
        } else if s.eq_ignore_ascii_case("large") {
            TaskbarScale::Large
        } else {
            TaskbarScale::Normal
        }
    }

    pub fn factor(self) -> f32 {
        match self {
            TaskbarScale::Small => 0.85,
            TaskbarScale::Normal => 1.0,
            TaskbarScale::Large => 1.15,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarTone {
    Auto,
    White,
    Black,
}

impl TaskbarTone {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::White => "white",
            Self::Black => "black",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("white") {
            Self::White
        } else if s.eq_ignore_ascii_case("black") {
            Self::Black
        } else {
            Self::Auto
        }
    }

    /// Returns `true` when dark ink should be drawn (light taskbar background).
    pub fn effective_light_taskbar(self) -> bool {
        match self {
            Self::Auto => is_system_light_theme(),
            Self::White => false,
            Self::Black => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceBrandColor {
    Green,
    Blue,
    Orange,
    Yellow,
    Red,
    Purple,
    Teal,
    Pink,
    Indigo,
    Silver,
    Custom(u8, u8, u8),
}

impl DeviceBrandColor {
    pub fn as_string(self) -> String {
        match self {
            Self::Green => "green".into(),
            Self::Blue => "blue".into(),
            Self::Orange => "orange".into(),
            Self::Yellow => "yellow".into(),
            Self::Red => "red".into(),
            Self::Purple => "purple".into(),
            Self::Teal => "teal".into(),
            Self::Pink => "pink".into(),
            Self::Indigo => "indigo".into(),
            Self::Silver => "silver".into(),
            Self::Custom(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if let Some(hex) = trimmed.strip_prefix('#').or(Some(trimmed))
            && hex.len() == 6
            && hex.bytes().all(|b| b.is_ascii_hexdigit())
            && let (Ok(r), Ok(g), Ok(b)) = (
                u8::from_str_radix(&hex[0..2], 16),
                u8::from_str_radix(&hex[2..4], 16),
                u8::from_str_radix(&hex[4..6], 16),
            )
        {
            return Some(Self::Custom(r, g, b));
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "green" => Some(Self::Green),
            "blue" => Some(Self::Blue),
            "orange" => Some(Self::Orange),
            "yellow" => Some(Self::Yellow),
            "red" => Some(Self::Red),
            "purple" => Some(Self::Purple),
            "teal" => Some(Self::Teal),
            "pink" => Some(Self::Pink),
            "indigo" => Some(Self::Indigo),
            "silver" => Some(Self::Silver),
            _ => None,
        }
    }

    pub fn rgb(self, light: bool) -> (u8, u8, u8) {
        if let Self::Custom(r, g, b) = self {
            return (r, g, b);
        }
        let (dark_rgb, light_rgb) = match self {
            Self::Green => ((68, 214, 44), (22, 163, 74)),
            Self::Blue => ((0, 184, 252), (2, 132, 199)),
            Self::Orange => ((255, 118, 40), (234, 88, 12)),
            Self::Yellow => ((250, 204, 21), (202, 138, 4)),
            Self::Red => ((248, 82, 82), (220, 38, 38)),
            Self::Purple => ((168, 85, 247), (126, 34, 206)),
            Self::Teal => ((45, 212, 191), (13, 148, 136)),
            Self::Pink => ((244, 114, 182), (219, 39, 119)),
            Self::Indigo => ((96, 165, 250), (37, 99, 235)),
            Self::Silver => ((226, 232, 240), (71, 85, 105)),
            Self::Custom(..) => unreachable!(),
        };
        if light { light_rgb } else { dark_rgb }
    }

    pub fn cycle(current: Option<Self>) -> Option<Self> {
        match current {
            None => Some(Self::Green),
            Some(Self::Green) => Some(Self::Blue),
            Some(Self::Blue) => Some(Self::Orange),
            Some(Self::Orange) => Some(Self::Yellow),
            Some(Self::Yellow) => Some(Self::Red),
            Some(Self::Red) => Some(Self::Purple),
            Some(Self::Purple) => Some(Self::Teal),
            Some(Self::Teal) => Some(Self::Pink),
            Some(Self::Pink) => Some(Self::Indigo),
            Some(Self::Indigo) => Some(Self::Silver),
            Some(Self::Silver) | Some(Self::Custom(..)) => None,
        }
    }
}

pub fn normalize_taskbar_opacity(pct: u8) -> u8 {
    if pct <= 62 {
        50
    } else if pct <= 87 {
        75
    } else {
        100
    }
}

pub fn normalize_color_thresholds(red: u8, yellow: u8) -> (u8, u8) {
    let red = red.clamp(5, 80);
    let yellow = yellow.clamp(red.saturating_add(5).min(95), 95);
    (red, yellow)
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub poll_interval_secs: u64,
    pub show_taskbar_bar: bool,
    pub compact_bar: bool,
    pub taskbar_style: TaskbarStyle,
    pub taskbar_scale: TaskbarScale,
    pub taskbar_spacing: TaskbarSpacing,
    pub match_primary_size: bool,
    pub taskbar_tone: TaskbarTone,
    pub thin_ring_bar: bool,
    pub taskbar_opacity_pct: u8,
    pub color_yellow_pct: u8,
    pub color_red_pct: u8,
    pub ui_font: String,
    pub taskbar_pill_bg: bool,
    pub monochrome_bar: bool,
    pub brand_colors_bar: bool,
    pub hide_sleeping_bar: bool,
    pub hide_disconnected_bar: bool,
    pub only_low_or_charging_bar: bool,
    pub probe_unknown_devices: bool,
    pub bt_idle_disconnect_mins: u8,
    pub theme: ThemePref,
    pub animations: AnimationPref,
    pub accent: AccentPref,
    pub glass_effect: bool,
    pub taskbar_position: TaskbarPosition,
    pub taskbar_floating: Option<(i32, i32)>,
    pub taskbar_draggable: bool,
    pub taskbar_show_over_fullscreen: bool,
    pub taskbar_offset_px: i32,
    pub taskbar_monitor: u8,
    pub multi_icon_mode: bool,
    pub hide_tray_icons: bool,
    pub low_battery_notify: bool,
    pub low_battery_sound: bool,
    pub custom_sound_path: String,
    pub low_battery_command: String,
    pub connect_notify: bool,
    pub repeat_critical_notify: bool,
    pub show_system_battery: bool,
    pub last_seen_version: String,
    pub low_battery_threshold: u8,
    pub device_thresholds: HashMap<String, u8>,
    pub full_battery_notify: bool,
    pub full_battery_target: u8,
    pub quiet_in_games: bool,
    pub global_hotkey_enabled: bool,
    pub export_status_json: bool,
    pub auto_check_updates: bool,
    pub auto_install_updates: bool,
    pub last_update_check_unix: u64,
    pub autostart_initialized: bool,
    pub language: LangPref,
    /// Follow RustyFiles' look.json and style when running as a RustyFiles add-on.
    pub follow_rustyfiles_look: bool,
    pub pinned_device_id: Option<String>,
    pub hidden_devices: HashSet<String>,
    pub bar_hidden_devices: HashSet<String>,
    pub disabled_providers: HashSet<String>,
    pub paused_devices: HashMap<String, String>,
    pub device_aliases: HashMap<String, String>,
    pub device_icons: HashMap<String, DeviceKind>,
    pub device_colors: HashMap<String, DeviceBrandColor>,
    pub device_order: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            poll_interval_secs: 180,
            show_taskbar_bar: true,
            compact_bar: false,
            taskbar_style: TaskbarStyle::Full,
            taskbar_scale: TaskbarScale::Normal,
            taskbar_spacing: TaskbarSpacing::Normal,
            match_primary_size: false,
            taskbar_tone: TaskbarTone::Auto,
            thin_ring_bar: false,
            taskbar_opacity_pct: 100,
            color_yellow_pct: 50,
            color_red_pct: 20,
            ui_font: crate::font::DEFAULT_FACE.to_owned(),
            taskbar_pill_bg: true,
            monochrome_bar: false,
            brand_colors_bar: false,
            hide_sleeping_bar: false,
            hide_disconnected_bar: false,
            only_low_or_charging_bar: false,
            probe_unknown_devices: false,
            bt_idle_disconnect_mins: 0,
            theme: ThemePref::Auto,
            animations: AnimationPref::System,
            accent: AccentPref::Auto,
            glass_effect: false,
            taskbar_position: TaskbarPosition::Right,
            taskbar_floating: None,
            taskbar_draggable: false,
            taskbar_show_over_fullscreen: false,
            taskbar_offset_px: 0,
            taskbar_monitor: 0,
            multi_icon_mode: false,
            hide_tray_icons: false,
            low_battery_notify: true,
            low_battery_sound: false,
            custom_sound_path: String::new(),
            low_battery_command: String::new(),
            connect_notify: true,
            repeat_critical_notify: true,
            show_system_battery: false,
            last_seen_version: String::new(),
            low_battery_threshold: 20,
            device_thresholds: HashMap::new(),
            full_battery_notify: true,
            full_battery_target: 100,
            quiet_in_games: true,
            global_hotkey_enabled: true,
            export_status_json: false,
            auto_check_updates: true,
            auto_install_updates: false,
            last_update_check_unix: 0,
            autostart_initialized: false,
            language: LangPref::Auto,
            follow_rustyfiles_look: true,
            pinned_device_id: None,
            hidden_devices: HashSet::new(),
            bar_hidden_devices: HashSet::new(),
            disabled_providers: HashSet::new(),
            paused_devices: HashMap::new(),
            device_aliases: HashMap::new(),
            device_icons: HashMap::new(),
            device_colors: HashMap::new(),
            device_order: Vec::new(),
        }
    }
}

pub fn sanitize_alias(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '|' && c != '=' && c != '\r' && c != '\n')
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn apply_user_device_prefs(devices: &mut [DeviceBattery], cfg: &AppConfig) {
    for dev in devices.iter_mut() {
        if let Some(alias) = cfg.device_aliases.get(&dev.id) {
            let clean = alias.trim();
            if !clean.is_empty() {
                dev.name = clean.to_string();
            }
        }
        if let Some(&kind) = cfg.device_icons.get(&dev.id) {
            dev.kind = kind;
        }
    }
    if !cfg.device_order.is_empty() {
        devices.sort_by_key(|d| {
            cfg.device_order
                .iter()
                .position(|id| id == &d.id)
                .unwrap_or(usize::MAX)
        });
    }
}

fn dir_is_writable(dir: &std::path::Path) -> bool {
    use std::sync::atomic::{AtomicU32, Ordering};
    static PROBE_SEQ: AtomicU32 = AtomicU32::new(0);
    let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
    let probe = dir.join(format!(
        ".battray-write-probe-{}-{seq}.tmp",
        std::process::id()
    ));
    let created = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe);
    match created {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn resolve_config_path(
    exe_dir: Option<&std::path::Path>,
    appdata: Option<&std::ffi::OsStr>,
) -> Option<(PathBuf, bool)> {
    if let Some(dir) = exe_dir
        && dir.join("portable.txt").is_file()
        && dir_is_writable(dir)
    {
        return Some((dir.join("config.ini"), true));
    }
    appdata
        .filter(|dir| !dir.is_empty())
        .map(|dir| (PathBuf::from(dir).join("BatTray").join("config.ini"), false))
}

fn portable_dir() -> Option<&'static std::path::Path> {
    static PORTABLE_DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    PORTABLE_DIR
        .get_or_init(|| {
            let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
            if dir.join("portable.txt").is_file() && dir_is_writable(&dir) {
                Some(dir)
            } else {
                None
            }
        })
        .as_deref()
}

pub fn is_portable_mode() -> bool {
    portable_dir().is_some()
}

pub fn config_path() -> Option<PathBuf> {
    if let Some(dir) = portable_dir() {
        return Some(dir.join("config.ini"));
    }
    let appdata = std::env::var_os("APPDATA");
    resolve_config_path(None, appdata.as_deref()).map(|(path, _)| path)
}

pub fn reset_config_file() -> std::io::Result<PathBuf> {
    reset_config_at(required_config_path()?)
}

pub(crate) fn validated_ini_text(text: &str) -> std::io::Result<&str> {
    if text.contains('\0') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Unexpected NUL in INI file",
        ));
    }
    Ok(text.trim_start_matches('\u{feff}'))
}

fn required_config_path() -> std::io::Result<PathBuf> {
    config_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "APPDATA is unavailable"))
}

fn reset_config_at(path: PathBuf) -> std::io::Result<PathBuf> {
    AppConfig::default().try_save_at(&path)?;
    Ok(path)
}

impl AppConfig {
    pub fn migrate_device_ids(&mut self, legacy_ids: &[(String, String)]) -> bool {
        let mut mappings = HashMap::new();
        for (old, new) in legacy_ids {
            mappings
                .entry(old.as_str())
                .and_modify(|candidate| {
                    if *candidate != Some(new) {
                        *candidate = None;
                    }
                })
                .or_insert(Some(new));
        }
        let mut mappings: Vec<_> = mappings.into_iter().collect();
        mappings.sort_unstable_by_key(|(old, _)| *old);
        let mut changed = false;
        for (old, new) in mappings {
            let Some(new) = new else { continue };
            if self.pinned_device_id.as_deref() == Some(old) {
                self.pinned_device_id = Some(new.clone());
                changed = true;
            }
            if self.hidden_devices.remove(old) {
                self.hidden_devices.insert(new.clone());
                changed = true;
            }
            if self.bar_hidden_devices.remove(old) {
                self.bar_hidden_devices.insert(new.clone());
                changed = true;
            }
            for id in &mut self.device_order {
                if id == old {
                    id.clone_from(new);
                    changed = true;
                }
            }
            if let Some(value) = self.paused_devices.remove(old) {
                self.paused_devices.entry(new.clone()).or_insert(value);
                changed = true;
            }
            if let Some(value) = self.device_aliases.remove(old) {
                self.device_aliases.entry(new.clone()).or_insert(value);
                changed = true;
            }
            if let Some(value) = self.device_icons.remove(old) {
                self.device_icons.entry(new.clone()).or_insert(value);
                changed = true;
            }
            if let Some(value) = self.device_colors.remove(old) {
                self.device_colors.entry(new.clone()).or_insert(value);
                changed = true;
            }
            if let Some(value) = self.device_thresholds.remove(old) {
                self.device_thresholds.entry(new.clone()).or_insert(value);
                changed = true;
            }
        }
        if changed {
            let mut seen = HashSet::new();
            self.device_order.retain(|id| seen.insert(id.clone()));
        }
        changed
    }

    pub fn load() -> std::io::Result<Self> {
        Self::load_at(&required_config_path()?)
    }

    fn load_at(path: &std::path::Path) -> std::io::Result<Self> {
        // Startup persists the version and autostart state. Only a missing file
        // is safe to initialize from defaults.
        match fs::read_to_string(path) {
            Ok(text) => Ok(Self::parse_ini(validated_ini_text(&text)?)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err),
        }
    }

    pub fn parse_backup(text: &str) -> Option<Self> {
        let text = validated_ini_text(text).ok()?;
        let header = text.lines().map(str::trim).find(|line| !line.is_empty())?;
        if header != "# BatTray configuration" {
            return None;
        }
        let mut interval = None;
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line.split_once('=')?;
            if key.trim().is_empty() {
                return None;
            }
            if key.trim() == "poll_interval_secs" {
                if interval.is_some() {
                    return None;
                }
                interval = Some(value.trim().parse::<u64>().ok()?);
            }
        }
        (10..=3600)
            .contains(&interval?)
            .then(|| Self::parse_ini(text))
    }

    pub fn import_backup(&self, text: &str) -> Option<Self> {
        let mut imported = Self::parse_backup(text)?;
        imported.autostart_initialized = self.autostart_initialized;
        imported
            .last_seen_version
            .clone_from(&self.last_seen_version);
        imported.last_update_check_unix = self.last_update_check_unix;
        // Never silently import executable commands or local sound paths from shared backups.
        imported.low_battery_command.clear();
        imported.custom_sound_path.clear();
        Some(imported)
    }

    pub fn parse_ini(text: &str) -> Self {
        let mut cfg = Self::default();
        let mut saw_taskbar_style = false;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim();
            match k {
                "poll_interval_secs" => {
                    if let Ok(n) = v.parse::<u64>()
                        && (10..=3600).contains(&n)
                    {
                        cfg.poll_interval_secs = n;
                    }
                }
                "show_taskbar_bar" => {
                    cfg.show_taskbar_bar = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "compact_bar" => cfg.compact_bar = v == "1" || v.eq_ignore_ascii_case("true"),
                "taskbar_style" => {
                    cfg.taskbar_style = TaskbarStyle::from_str(v);
                    saw_taskbar_style = true;
                }
                "monochrome_bar" => cfg.monochrome_bar = v == "1" || v.eq_ignore_ascii_case("true"),
                "brand_colors_bar" => {
                    cfg.brand_colors_bar = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "hide_sleeping_bar" => {
                    cfg.hide_sleeping_bar = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "hide_disconnected_bar" => {
                    cfg.hide_disconnected_bar = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "only_low_or_charging_bar" => {
                    cfg.only_low_or_charging_bar = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "probe_unknown_devices" => {
                    cfg.probe_unknown_devices = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "bt_idle_disconnect_mins" => {
                    if let Ok(m) = v.parse::<u8>() {
                        cfg.bt_idle_disconnect_mins = match m {
                            0 | 15 | 30 | 60 => m,
                            1..=22 => 15,
                            23..=45 => 30,
                            _ => 60,
                        };
                    }
                }
                "theme" => cfg.theme = ThemePref::from_str(v),
                "animations" => cfg.animations = AnimationPref::from_str(v),
                "accent" => cfg.accent = AccentPref::from_str(v),
                "glass_effect" => cfg.glass_effect = v == "1" || v.eq_ignore_ascii_case("true"),
                "taskbar_position" => cfg.taskbar_position = TaskbarPosition::from_str(v),
                "taskbar_floating" => {
                    if v.eq_ignore_ascii_case("none") {
                        cfg.taskbar_floating = None;
                    } else if let Some((x, y)) = v.split_once(',')
                        && !y.contains(',')
                        && let (Ok(x), Ok(y)) = (x.trim().parse::<i32>(), y.trim().parse::<i32>())
                    {
                        cfg.taskbar_floating = Some((x, y));
                    }
                }
                "taskbar_draggable" => {
                    if v == "1" || v.eq_ignore_ascii_case("true") {
                        cfg.taskbar_draggable = true;
                    } else if v == "0" || v.eq_ignore_ascii_case("false") {
                        cfg.taskbar_draggable = false;
                    }
                }
                "taskbar_show_over_fullscreen" => {
                    if v == "1" || v.eq_ignore_ascii_case("true") {
                        cfg.taskbar_show_over_fullscreen = true;
                    } else if v == "0" || v.eq_ignore_ascii_case("false") {
                        cfg.taskbar_show_over_fullscreen = false;
                    }
                }
                "taskbar_offset_px" => {
                    if let Ok(off) = v.parse::<i32>() {
                        cfg.taskbar_offset_px =
                            off.clamp(-TASKBAR_OFFSET_MAX_PX, TASKBAR_OFFSET_MAX_PX);
                    }
                }
                "taskbar_monitor" => {
                    if v.eq_ignore_ascii_case("all") {
                        cfg.taskbar_monitor = TASKBAR_MONITOR_ALL;
                    } else if let Ok(m) = v.parse::<u8>() {
                        cfg.taskbar_monitor = if m == TASKBAR_MONITOR_ALL {
                            TASKBAR_MONITOR_ALL
                        } else {
                            m.min(7)
                        };
                    }
                }
                "taskbar_scale" => cfg.taskbar_scale = TaskbarScale::from_str(v),
                "taskbar_spacing" => cfg.taskbar_spacing = TaskbarSpacing::from_str(v),
                "match_primary_size" => {
                    cfg.match_primary_size = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "taskbar_tone" => cfg.taskbar_tone = TaskbarTone::from_str(v),
                "thin_ring_bar" => cfg.thin_ring_bar = v == "1" || v.eq_ignore_ascii_case("true"),
                "taskbar_opacity_pct" => {
                    if let Ok(pct) = v.parse::<u8>() {
                        cfg.taskbar_opacity_pct = normalize_taskbar_opacity(pct);
                    }
                }
                "color_yellow_pct" => {
                    if let Ok(pct) = v.parse::<u8>() {
                        cfg.color_yellow_pct = pct;
                    }
                }
                "color_red_pct" => {
                    if let Ok(pct) = v.parse::<u8>() {
                        cfg.color_red_pct = pct;
                    }
                }
                "auto_install_updates" => {
                    cfg.auto_install_updates = v == "1" || v.eq_ignore_ascii_case("true");
                }
                "disabled_providers" => {
                    cfg.disabled_providers.clear();
                    for part in v.split(',') {
                        let key = part.trim().to_ascii_lowercase();
                        if PROVIDER_GROUPS.iter().any(|(k, _)| *k == key) {
                            cfg.disabled_providers.insert(key);
                        }
                    }
                }
                "ui_font" => {
                    if let Some(name) = crate::font::family_name(v) {
                        cfg.ui_font = name.to_owned();
                    }
                }
                "taskbar_pill_bg" => {
                    cfg.taskbar_pill_bg = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "multi_icon_mode" => {
                    cfg.multi_icon_mode = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "hide_tray_icons" => {
                    cfg.hide_tray_icons = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "low_battery_notify" => {
                    cfg.low_battery_notify = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "low_battery_sound" => {
                    cfg.low_battery_sound = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "custom_sound_path" => {
                    cfg.custom_sound_path = v
                        .chars()
                        .filter(|&c| c != '\r' && c != '\n')
                        .collect::<String>()
                        .trim()
                        .to_string();
                }
                "low_battery_command" => {
                    cfg.low_battery_command = v
                        .chars()
                        .filter(|&c| c != '\r' && c != '\n')
                        .collect::<String>()
                        .trim()
                        .to_string();
                }
                "connect_notify" => cfg.connect_notify = v == "1" || v.eq_ignore_ascii_case("true"),
                "repeat_critical_notify" => {
                    cfg.repeat_critical_notify = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "show_system_battery" => {
                    cfg.show_system_battery = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "last_seen_version" => {
                    cfg.last_seen_version = v
                        .chars()
                        .filter(|&c| c != '\r' && c != '\n')
                        .collect::<String>()
                        .trim()
                        .to_string();
                }
                "low_battery_threshold" => {
                    if let Ok(n) = v.parse::<u8>()
                        && (5..=50).contains(&n)
                    {
                        cfg.low_battery_threshold = n;
                    }
                }
                "full_battery_notify" => {
                    cfg.full_battery_notify = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "full_battery_target" => {
                    if let Ok(n) = v.parse::<u8>()
                        && matches!(n, 80 | 90 | 100)
                    {
                        cfg.full_battery_target = n;
                    }
                }
                "quiet_in_games" => cfg.quiet_in_games = v == "1" || v.eq_ignore_ascii_case("true"),
                "global_hotkey_enabled" => {
                    cfg.global_hotkey_enabled = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "export_status_json" => {
                    cfg.export_status_json = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "auto_check_updates" => {
                    cfg.auto_check_updates = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "last_update_check_unix" => {
                    if let Ok(ts) = v.parse::<u64>() {
                        cfg.last_update_check_unix = ts;
                    }
                }
                "autostart_initialized" => {
                    cfg.autostart_initialized = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "language" => {
                    cfg.language = LangPref::from_str(v);
                }
                "follow_rustyfiles_look" => {
                    cfg.follow_rustyfiles_look = v == "1" || v.eq_ignore_ascii_case("true");
                }
                "pinned_device_id" if !v.is_empty() => {
                    cfg.pinned_device_id = Some(v.to_string());
                }
                "hidden_devices" => {
                    for part in v.split(',') {
                        let p = part.trim();
                        if !p.is_empty() {
                            cfg.hidden_devices.insert(p.to_string());
                        }
                    }
                }
                "bar_hidden_devices" => {
                    for part in v.split(',') {
                        let p = part.trim();
                        if !p.is_empty() {
                            cfg.bar_hidden_devices.insert(p.to_string());
                        }
                    }
                }
                "device_aliases" => {
                    for entry in v.split('|') {
                        let Some((id, alias)) = entry.split_once('=') else {
                            continue;
                        };
                        let id = id.trim();
                        let alias = sanitize_alias(alias);
                        if !id.is_empty() && !alias.is_empty() {
                            cfg.device_aliases.insert(id.to_string(), alias);
                        }
                    }
                }
                "device_icons" => {
                    for entry in v.split('|') {
                        let Some((id, kind_s)) = entry.split_once('=') else {
                            continue;
                        };
                        let id = id.trim();
                        if !id.is_empty()
                            && let Some(kind) = DeviceKind::from_str(kind_s)
                        {
                            cfg.device_icons.insert(id.to_string(), kind);
                        }
                    }
                }
                "device_colors" => {
                    for entry in v.split('|') {
                        let Some((id, color_s)) = entry.split_once('=') else {
                            continue;
                        };
                        let id = sanitize_alias(id);
                        if !id.is_empty()
                            && let Some(color) = DeviceBrandColor::from_str(color_s)
                        {
                            cfg.device_colors.insert(id, color);
                        }
                    }
                }
                "device_order" => {
                    cfg.device_order.clear();
                    for part in v.split(',') {
                        let p = part.trim();
                        if !p.is_empty() && !cfg.device_order.iter().any(|x| x == p) {
                            cfg.device_order.push(p.to_string());
                        }
                    }
                }
                _ => {
                    if let Some(id) = k.strip_prefix("paused_device.")
                        && !id.is_empty()
                        && !sanitize_alias(v).is_empty()
                    {
                        cfg.paused_devices.insert(id.to_string(), sanitize_alias(v));
                    }
                    if let Some(dev_id) = k.strip_prefix("device_threshold.")
                        && let Ok(n) = v.parse::<u8>()
                        && (5..=50).contains(&n)
                        && !dev_id.trim().is_empty()
                    {
                        cfg.device_thresholds.insert(dev_id.trim().to_string(), n);
                    }
                }
            }
        }
        let (red, yellow) = normalize_color_thresholds(cfg.color_red_pct, cfg.color_yellow_pct);
        cfg.color_red_pct = red;
        cfg.color_yellow_pct = yellow;
        let persistent = crate::model::is_persistent_device_id;
        cfg.hidden_devices.retain(|id| persistent(id));
        cfg.bar_hidden_devices.retain(|id| persistent(id));
        cfg.device_aliases.retain(|id, _| persistent(id));
        cfg.device_icons.retain(|id, _| persistent(id));
        cfg.device_colors.retain(|id, _| persistent(id));
        cfg.device_thresholds.retain(|id, _| persistent(id));
        cfg.paused_devices.retain(|id, _| persistent(id));
        cfg.device_order.retain(|id| persistent(id));
        cfg.pinned_device_id = cfg.pinned_device_id.filter(|id| persistent(id));
        if !saw_taskbar_style && cfg.compact_bar {
            cfg.taskbar_style = TaskbarStyle::Compact;
        }
        if cfg.hide_tray_icons && !cfg.show_taskbar_bar {
            cfg.hide_tray_icons = false;
        }
        cfg
    }

    pub fn to_ini(&self) -> String {
        let mut out = String::with_capacity(288);
        out.push_str("# BatTray configuration\n");
        out.push_str(&format!("poll_interval_secs={}\n", self.poll_interval_secs));
        out.push_str(&format!(
            "show_taskbar_bar={}\n",
            if self.show_taskbar_bar { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "compact_bar={}\n",
            if self.taskbar_style == TaskbarStyle::Compact || self.compact_bar {
                1
            } else {
                0
            }
        ));
        out.push_str(&format!("taskbar_style={}\n", self.taskbar_style.as_str()));
        out.push_str(&format!("taskbar_scale={}\n", self.taskbar_scale.as_str()));
        out.push_str(&format!(
            "taskbar_spacing={}\n",
            self.taskbar_spacing.as_str()
        ));
        out.push_str(&format!(
            "match_primary_size={}\n",
            u8::from(self.match_primary_size)
        ));
        out.push_str(&format!("taskbar_tone={}\n", self.taskbar_tone.as_str()));
        out.push_str(&format!("thin_ring_bar={}\n", u8::from(self.thin_ring_bar)));
        out.push_str(&format!(
            "taskbar_opacity_pct={}\n",
            normalize_taskbar_opacity(self.taskbar_opacity_pct)
        ));
        let (cr, cy) = normalize_color_thresholds(self.color_red_pct, self.color_yellow_pct);
        out.push_str(&format!("color_yellow_pct={cy}\n"));
        out.push_str(&format!("color_red_pct={cr}\n"));
        out.push_str(&format!("ui_font={}\n", self.ui_font));
        out.push_str(&format!(
            "taskbar_pill_bg={}\n",
            if self.taskbar_pill_bg { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "monochrome_bar={}\n",
            if self.monochrome_bar { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "brand_colors_bar={}\n",
            u8::from(self.brand_colors_bar)
        ));
        out.push_str(&format!(
            "hide_sleeping_bar={}\n",
            if self.hide_sleeping_bar { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "hide_disconnected_bar={}\n",
            u8::from(self.hide_disconnected_bar)
        ));
        out.push_str(&format!(
            "only_low_or_charging_bar={}\n",
            u8::from(self.only_low_or_charging_bar)
        ));
        out.push_str(&format!(
            "probe_unknown_devices={}\n",
            u8::from(self.probe_unknown_devices)
        ));
        out.push_str(&format!(
            "bt_idle_disconnect_mins={}\n",
            self.bt_idle_disconnect_mins
        ));
        out.push_str(&format!("theme={}\n", self.theme.as_str()));
        out.push_str(&format!("animations={}\n", self.animations.as_str()));
        out.push_str(&format!("accent={}\n", self.accent.as_str()));
        out.push_str(&format!(
            "glass_effect={}\n",
            if self.glass_effect { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "taskbar_position={}\n",
            self.taskbar_position.as_str()
        ));
        if let Some((x, y)) = self.taskbar_floating {
            out.push_str(&format!("taskbar_floating={x},{y}\n"));
        } else {
            out.push_str("taskbar_floating=none\n");
        }
        out.push_str(&format!(
            "taskbar_draggable={}\n",
            u8::from(self.taskbar_draggable)
        ));
        out.push_str(&format!(
            "taskbar_show_over_fullscreen={}\n",
            u8::from(self.taskbar_show_over_fullscreen)
        ));
        out.push_str(&format!("taskbar_offset_px={}\n", self.taskbar_offset_px));
        if self.taskbar_monitor == TASKBAR_MONITOR_ALL {
            out.push_str("taskbar_monitor=all\n");
        } else {
            out.push_str(&format!("taskbar_monitor={}\n", self.taskbar_monitor));
        }
        out.push_str(&format!(
            "multi_icon_mode={}\n",
            if self.multi_icon_mode { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "hide_tray_icons={}\n",
            if self.hide_tray_icons { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "low_battery_notify={}\n",
            if self.low_battery_notify { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "low_battery_sound={}\n",
            if self.low_battery_sound { 1 } else { 0 }
        ));
        let clean_sound: String = self
            .custom_sound_path
            .chars()
            .filter(|&c| c != '\r' && c != '\n')
            .collect();
        out.push_str(&format!("custom_sound_path={}\n", clean_sound.trim()));
        let clean_cmd: String = self
            .low_battery_command
            .chars()
            .filter(|&c| c != '\r' && c != '\n')
            .collect();
        if !clean_cmd.trim().is_empty() {
            out.push_str(&format!("low_battery_command={}\n", clean_cmd.trim()));
        }
        out.push_str(&format!(
            "connect_notify={}\n",
            if self.connect_notify { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "repeat_critical_notify={}\n",
            if self.repeat_critical_notify { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "show_system_battery={}\n",
            if self.show_system_battery { 1 } else { 0 }
        ));
        let clean_ver: String = self
            .last_seen_version
            .chars()
            .filter(|&c| c != '\r' && c != '\n')
            .collect();
        if !clean_ver.trim().is_empty() {
            out.push_str(&format!("last_seen_version={}\n", clean_ver.trim()));
        }
        out.push_str(&format!(
            "low_battery_threshold={}\n",
            self.low_battery_threshold
        ));
        out.push_str(&format!(
            "full_battery_notify={}\n",
            if self.full_battery_notify { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "full_battery_target={}\n",
            match self.full_battery_target {
                80 | 90 | 100 => self.full_battery_target,
                _ => 100,
            }
        ));
        out.push_str(&format!(
            "quiet_in_games={}\n",
            if self.quiet_in_games { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "global_hotkey_enabled={}\n",
            if self.global_hotkey_enabled { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "export_status_json={}\n",
            if self.export_status_json { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "auto_check_updates={}\n",
            if self.auto_check_updates { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "auto_install_updates={}\n",
            u8::from(self.auto_install_updates)
        ));
        if self.last_update_check_unix > 0 {
            out.push_str(&format!(
                "last_update_check_unix={}\n",
                self.last_update_check_unix
            ));
        }
        if self.autostart_initialized {
            out.push_str("autostart_initialized=1\n");
        }
        out.push_str(&format!("language={}\n", self.language.as_str()));
        if !self.follow_rustyfiles_look {
            out.push_str("follow_rustyfiles_look=0\n");
        }
        if let Some(ref pinned) = self.pinned_device_id {
            out.push_str(&format!("pinned_device_id={}\n", pinned));
        }
        if !self.hidden_devices.is_empty() {
            let mut hidden: Vec<&str> = self.hidden_devices.iter().map(|s| s.as_str()).collect();
            hidden.sort_unstable();
            out.push_str(&format!("hidden_devices={}\n", hidden.join(",")));
        }
        if !self.bar_hidden_devices.is_empty() {
            let mut hidden: Vec<&str> =
                self.bar_hidden_devices.iter().map(|s| s.as_str()).collect();
            hidden.sort_unstable();
            out.push_str(&format!("bar_hidden_devices={}\n", hidden.join(",")));
        }
        if !self.disabled_providers.is_empty() {
            let mut disabled: Vec<&str> =
                self.disabled_providers.iter().map(|s| s.as_str()).collect();
            disabled.sort_unstable();
            out.push_str(&format!("disabled_providers={}\n", disabled.join(",")));
        }
        if !self.device_aliases.is_empty() {
            let mut pairs: Vec<String> = self
                .device_aliases
                .iter()
                .filter_map(|(id, alias)| {
                    let clean_id = sanitize_alias(id);
                    let clean = sanitize_alias(alias);
                    if clean_id.is_empty() || clean.is_empty() {
                        None
                    } else {
                        Some(format!("{clean_id}={clean}"))
                    }
                })
                .collect();
            pairs.sort_unstable();
            if !pairs.is_empty() {
                out.push_str(&format!("device_aliases={}\n", pairs.join("|")));
            }
        }
        if !self.device_icons.is_empty() {
            let mut pairs: Vec<String> = self
                .device_icons
                .iter()
                .filter_map(|(id, kind)| {
                    let clean_id = sanitize_alias(id);
                    if clean_id.is_empty() {
                        None
                    } else {
                        Some(format!("{}={}", clean_id, kind.as_str()))
                    }
                })
                .collect();
            pairs.sort_unstable();
            if !pairs.is_empty() {
                out.push_str(&format!("device_icons={}\n", pairs.join("|")));
            }
        }
        if !self.device_colors.is_empty() {
            let mut pairs: Vec<String> = self
                .device_colors
                .iter()
                .filter_map(|(id, color)| {
                    let clean_id = sanitize_alias(id);
                    if clean_id.is_empty() {
                        None
                    } else {
                        Some(format!("{}={}", clean_id, color.as_string()))
                    }
                })
                .collect();
            pairs.sort_unstable();
            if !pairs.is_empty() {
                out.push_str(&format!("device_colors={}\n", pairs.join("|")));
            }
        }
        if !self.device_order.is_empty() {
            out.push_str(&format!("device_order={}\n", self.device_order.join(",")));
        }
        let mut paused: Vec<_> = self.paused_devices.iter().collect();
        paused.sort_unstable_by_key(|(id, _)| *id);
        for (id, name) in paused {
            out.push_str(&format!(
                "paused_device.{}={}\n",
                sanitize_alias(id),
                sanitize_alias(name)
            ));
        }
        if !self.device_thresholds.is_empty() {
            let mut entries: Vec<(&String, &u8)> = self.device_thresholds.iter().collect();
            entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
            for (id, thresh) in entries {
                let clean_id = sanitize_alias(id);
                if !clean_id.is_empty() {
                    out.push_str(&format!("device_threshold.{clean_id}={thresh}\n"));
                }
            }
        }
        out
    }

    pub fn low_threshold_for(&self, id: &str) -> u8 {
        self.device_thresholds
            .get(id)
            .copied()
            .unwrap_or(self.low_battery_threshold)
    }

    pub fn try_save(&self) -> std::io::Result<()> {
        self.try_save_at(&required_config_path()?)
    }

    fn try_save_at(&self, path: &std::path::Path) -> std::io::Result<()> {
        let text = self.to_ini();
        write_atomic(path, validated_ini_text(&text)?.as_bytes())
    }
}

/// Publish complete data and preserve the last good file if replacement fails.
pub(crate) fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);

    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let written = file.write_all(data).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| {
        let mut last_err = None;
        for attempt in 0..5 {
            match fs::rename(&tmp, path) {
                Ok(()) => return Ok(()),
                Err(err)
                    if attempt < 4
                        && (err.kind() == std::io::ErrorKind::PermissionDenied
                            || matches!(err.raw_os_error(), Some(5 | 32))) =>
                {
                    last_err = Some(err);
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err.expect("retry loop records error"))
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

use crate::to_wide;

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const STARTUP_APPROVED_SUBKEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
const APP_VALUE_NAME: &str = "BatTray";

pub(crate) fn is_startup_approved_bytes(bytes: &[u8]) -> bool {
    bytes.first().is_none_or(|&b| matches!(b, 0x02 | 0x06))
}

fn is_startup_approved_enabled() -> bool {
    let subkey = to_wide(STARTUP_APPROVED_SUBKEY);
    let value_name = to_wide(APP_VALUE_NAME);
    let mut hkey = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return true;
        }
        let mut typ = 0u32;
        let mut buf = [0u8; 32];
        let mut len = buf.len() as u32;
        let ok = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null_mut(),
            &mut typ,
            buf.as_mut_ptr(),
            &mut len,
        ) == ERROR_SUCCESS;
        RegCloseKey(hkey);
        if !ok {
            true
        } else {
            is_startup_approved_bytes(&buf[..(len as usize).min(buf.len())])
        }
    }
}

pub fn is_autostart_enabled() -> bool {
    let subkey = to_wide(RUN_SUBKEY);
    let value_name = to_wide(APP_VALUE_NAME);
    let mut hkey = std::ptr::null_mut();
    let run_exists = unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let mut typ = 0u32;
        let mut len = 0u32;
        let exists = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null_mut(),
            &mut typ,
            std::ptr::null_mut(),
            &mut len,
        ) == ERROR_SUCCESS;
        RegCloseKey(hkey);
        exists
    };
    run_exists && is_startup_approved_enabled()
}

pub fn set_autostart_enabled(enable: bool) -> bool {
    let subkey = to_wide(RUN_SUBKEY);
    let value_name = to_wide(APP_VALUE_NAME);
    let mut hkey = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let ok = if enable {
            let Some(exe) =
                crate::addon_look::autostart_path().or_else(|| std::env::current_exe().ok())
            else {
                RegCloseKey(hkey);
                return false;
            };
            let quoted = format!("\"{}\"", exe.to_string_lossy());
            let wval = to_wide(&quoted);
            RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_SZ,
                wval.as_ptr() as *const u8,
                (wval.len() * 2) as u32,
            ) == ERROR_SUCCESS
        } else {
            RegDeleteValueW(hkey, value_name.as_ptr()) == ERROR_SUCCESS
        };
        RegCloseKey(hkey);
        if enable && ok {
            let sa_subkey = to_wide(STARTUP_APPROVED_SUBKEY);
            let mut sa_hkey = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                sa_subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut sa_hkey,
            ) == ERROR_SUCCESS
            {
                let _ = RegDeleteValueW(sa_hkey, value_name.as_ptr());
                RegCloseKey(sa_hkey);
            }
        }
        ok
    }
}

fn read_hkcu_string(subkey: &str, value_name: &str) -> Option<String> {
    let subkey = to_wide(subkey);
    let value_name = to_wide(value_name);
    unsafe {
        let mut hkey = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        let mut typ = 0u32;
        let mut len = 0u32;
        let status = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null_mut(),
            &mut typ,
            std::ptr::null_mut(),
            &mut len,
        );
        if status != ERROR_SUCCESS || (typ != REG_SZ && typ != REG_EXPAND_SZ) {
            RegCloseKey(hkey);
            return None;
        }
        let chars = (len as usize).div_ceil(2).max(1);
        let mut buf = vec![0u16; chars];
        let mut size = len;
        let status = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null_mut(),
            &mut typ,
            buf.as_mut_ptr().cast::<u8>(),
            &mut size,
        );
        RegCloseKey(hkey);
        if status != ERROR_SUCCESS {
            return None;
        }
        let used = (size as usize / 2).min(buf.len());
        let text = String::from_utf16_lossy(&buf[..used]);
        Some(text.trim_end_matches('\0').to_owned())
    }
}

fn read_autostart_command() -> Option<String> {
    read_hkcu_string(RUN_SUBKEY, APP_VALUE_NAME)
}

/// Extracts the executable from a Run value (`"C:\path\battray.exe"` or an
/// unquoted path).
fn run_target_from_command(command: &str) -> Option<String> {
    let trimmed = command.trim();
    let target = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or_default()
    } else {
        trimmed
    }
    .trim();
    (!target.is_empty()).then(|| target.to_owned())
}

fn normalized_path_key(path: &str) -> String {
    let plain = crate::addon_look::plain_path(Path::new(path));
    let mut key = plain
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    while key.ends_with('\\') && key.len() > 3 {
        key.pop();
    }
    key
}

/// Whether a Run command names this executable, or (for installed add-ons)
/// any `battray.exe` inside this add-on's own folder. A standalone BatTray
/// entry is never claimed by the add-on, and vice versa.
fn run_target_belongs_to_copy(command: &str, exe: &Path, addon_dir: Option<&Path>) -> bool {
    let Some(target) = run_target_from_command(command) else {
        return false;
    };
    let target_key = normalized_path_key(&target);
    let target_canonical = fs::canonicalize(&target)
        .ok()
        .map(|p| normalized_path_key(&crate::addon_look::plain_path(&p).to_string_lossy()));
    let exe_key = normalized_path_key(&exe.to_string_lossy());
    if target_key == exe_key || target_canonical.as_deref() == Some(exe_key.as_str()) {
        return true;
    }
    if let Ok(canonical) = fs::canonicalize(exe) {
        let canonical = crate::addon_look::plain_path(&canonical);
        let canon_key = normalized_path_key(&canonical.to_string_lossy());
        if target_key == canon_key || target_canonical.as_deref() == Some(canon_key.as_str()) {
            return true;
        }
    }
    if let Some(dir) = addon_dir {
        let dir_key = normalized_path_key(&dir.to_string_lossy());
        if let Some(rest) = target_key.strip_prefix(&dir_key)
            && rest.starts_with('\\')
            && rest.rsplit('\\').next() == Some("battray.exe")
        {
            return true;
        }
    }
    false
}

/// Whether the existing Run entry belongs to this installed add-on (used at
/// startup before re-pointing an already enabled entry to `current`).
pub fn autostart_entry_owned_by_addon() -> bool {
    if !crate::addon_look::installed_layout() {
        return false;
    }
    let Some(dir) = crate::addon_look::installed_addon_dir() else {
        return false;
    };
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    read_autostart_command()
        .is_some_and(|command| run_target_belongs_to_copy(&command, &exe, Some(&dir)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartRemoval {
    Removed,
    Absent,
    KeptOther,
    Failed,
}

/// Removes the "Start with Windows" registration created by this BatTray copy.
/// Used by `--uninstall` so the RustyFiles add-on can undo what it put outside
/// its own folder, without touching a standalone BatTray's Run entry (or the
/// add-on's entry when a standalone copy is uninstalled). StartupApproved is
/// deleted only when the Run value actually belonged to this copy.
pub fn remove_autostart_registration() -> AutostartRemoval {
    let Some(command) = read_autostart_command() else {
        return AutostartRemoval::Absent;
    };
    let Ok(exe) = std::env::current_exe() else {
        return AutostartRemoval::Failed;
    };
    let addon_dir = if crate::addon_look::installed_layout() {
        crate::addon_look::installed_addon_dir()
    } else {
        None
    };
    if !run_target_belongs_to_copy(&command, &exe, addon_dir.as_deref()) {
        return AutostartRemoval::KeptOther;
    }
    let delete_value = |subkey: &str| -> bool {
        let subkey = to_wide(subkey);
        let value_name = to_wide(APP_VALUE_NAME);
        let mut hkey = std::ptr::null_mut();
        unsafe {
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            ) != ERROR_SUCCESS
            {
                return true;
            }
            let status = RegDeleteValueW(hkey, value_name.as_ptr());
            RegCloseKey(hkey);
            status == ERROR_SUCCESS
                || status == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND
        }
    };
    let run = delete_value(RUN_SUBKEY);
    let approved = delete_value(STARTUP_APPROVED_SUBKEY);
    if run && approved {
        AutostartRemoval::Removed
    } else {
        AutostartRemoval::Failed
    }
}

/// Removes the Taskbar Widgets Protocol registration this widget publishes
/// under `HKCU\Software\TaskbarWidgets\v1\Widgets\mertbak.battray`.
/// Shared monitor reservations are measurements, not owned by this key.
pub fn remove_taskbar_widget_registration() -> bool {
    let subkey = to_wide("Software\\TaskbarWidgets\\v1\\Widgets\\mertbak.battray");
    unsafe {
        let status = RegDeleteTreeW(HKEY_CURRENT_USER, subkey.as_ptr());
        status == ERROR_SUCCESS
            || status == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND
            || status == windows_sys::Win32::Foundation::ERROR_PATH_NOT_FOUND
    }
}

pub fn is_dev_build_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase().replace('/', "\\");
    lower.contains("\\target\\debug\\") || lower.contains("\\target\\release\\")
}

/// Enable Windows startup automatically on first launch, and keep the registered
/// executable path up to date if the user moves `battray.exe` while autostart is enabled.
/// Once initialized, manually disabling autostart from the menu is always respected.
pub fn ensure_default_autostart(cfg: &mut AppConfig) {
    if is_portable_mode() {
        return;
    }
    if let Ok(exe) = std::env::current_exe()
        && is_dev_build_path(&exe.to_string_lossy())
    {
        return;
    }

    if !cfg.autostart_initialized {
        if read_hkcu_dword(r"Software\BatTray", "InstallerAutostartConfigured") == Some(1)
            || set_autostart_enabled(true)
        {
            cfg.autostart_initialized = true;
        }
    } else if is_autostart_enabled() {
        // Keep HKCU\...\Run pointing to the current binary if the user moved battray.exe,
        // without overwriting an unrelated BatTray copy's (e.g. RustyFiles add-on's) entry.
        let owns_entry = std::env::current_exe().ok().is_some_and(|exe| {
            read_autostart_command().is_none_or(|cmd| run_target_belongs_to_copy(&cmd, &exe, None))
        });
        if owns_entry {
            let _ = set_autostart_enabled(true);
        }
    }
}

/// Detect whether the Windows taskbar uses Light theme (true) or Dark theme (false)
pub fn is_system_light_theme() -> bool {
    read_personalize_dword("SystemUsesLightTheme").unwrap_or(0) != 0
}

/// Detect whether Windows apps use Light theme (true) or Dark theme (false)
pub fn is_apps_light_theme() -> bool {
    read_personalize_dword("AppsUseLightTheme").unwrap_or(0) != 0
}

/// Read Windows DWM accent color as `0x00RRGGBB` if configured in the registry.
pub fn windows_accent_rgb() -> Option<u32> {
    let abgr = read_hkcu_dword("Software\\Microsoft\\Windows\\DWM", "AccentColor")?;
    let r = abgr & 0xFF;
    let g = (abgr >> 8) & 0xFF;
    let b = (abgr >> 16) & 0xFF;
    Some((r << 16) | (g << 8) | b)
}

fn read_personalize_dword(name: &str) -> Option<u32> {
    read_hkcu_dword(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        name,
    )
}

fn read_hkcu_dword(subkey_path: &str, name: &str) -> Option<u32> {
    let subkey = to_wide(subkey_path);
    let value_name = to_wide(name);
    let mut hkey = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        let mut data = 0u32;
        let mut len = std::mem::size_of::<u32>() as u32;
        let mut typ = 0u32;
        let ok = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null_mut(),
            &mut typ,
            (&mut data as *mut u32) as *mut u8,
            &mut len,
        ) == ERROR_SUCCESS
            && typ == REG_DWORD
            && len == std::mem::size_of::<u32>() as u32;
        RegCloseKey(hkey);
        if ok { Some(data) } else { None }
    }
}

/// On Windows 11, newly added system tray icons default to hidden inside the `^` overflow flyout.
/// This checks `HKCU\Control Panel\NotifyIconSettings` for entries belonging to our executable
/// that do not yet have `IsPromoted` set, and promotes them directly onto the visible taskbar.
pub fn promote_unconfigured_tray_icons() {
    // Add-on installs leave Windows' tray settings untouched (docs/addons.md rule 5).
    if crate::addon_look::is_addon() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe_lower = exe.to_string_lossy().to_ascii_lowercase();
    let root_w = to_wide("Control Panel\\NotifyIconSettings");
    let exe_val_w = to_wide("ExecutablePath");
    let prom_val_w = to_wide("IsPromoted");

    unsafe {
        let mut root_key = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            root_w.as_ptr(),
            0,
            KEY_ENUMERATE_SUB_KEYS,
            &mut root_key,
        ) != ERROR_SUCCESS
        {
            return;
        }

        let mut idx = 0u32;
        let mut name_buf = [0u16; 256];
        loop {
            let mut name_len = name_buf.len() as u32;
            let rc = RegEnumKeyExW(
                root_key,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if rc == windows_sys::Win32::Foundation::ERROR_MORE_DATA {
                idx += 1;
                continue;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            idx += 1;

            let mut sub_key = std::ptr::null_mut();
            if RegOpenKeyExW(
                root_key,
                name_buf.as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                &mut sub_key,
            ) != ERROR_SUCCESS
            {
                continue;
            }

            let mut path_buf = [0u16; 512];
            let mut path_bytes = (path_buf.len() * 2) as u32;
            let mut typ = 0u32;
            if RegQueryValueExW(
                sub_key,
                exe_val_w.as_ptr(),
                std::ptr::null_mut(),
                &mut typ,
                path_buf.as_mut_ptr() as *mut u8,
                &mut path_bytes,
            ) == ERROR_SUCCESS
            {
                let end = path_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or((path_bytes / 2) as usize);
                let found = String::from_utf16_lossy(&path_buf[..end]).to_ascii_lowercase();
                if found == exe_lower {
                    // Only write IsPromoted=1 if it isn't explicitly set yet
                    let mut existing = 0u32;
                    let mut elen = std::mem::size_of::<u32>() as u32;
                    let mut etyp = 0u32;
                    let has_val = RegQueryValueExW(
                        sub_key,
                        prom_val_w.as_ptr(),
                        std::ptr::null_mut(),
                        &mut etyp,
                        (&mut existing as *mut u32) as *mut u8,
                        &mut elen,
                    ) == ERROR_SUCCESS;
                    if !has_val {
                        let one: u32 = 1;
                        RegSetValueExW(
                            sub_key,
                            prom_val_w.as_ptr(),
                            0,
                            REG_DWORD,
                            (&one as *const u32) as *const u8,
                            std::mem::size_of::<u32>() as u32,
                        );
                    }
                }
            }

            RegCloseKey(sub_key);
        }

        RegCloseKey(root_key);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn animation_preference_roundtrips_and_can_override_system() {
        assert_eq!(AppConfig::default().animations, AnimationPref::System);
        for mode in [AnimationPref::System, AnimationPref::On, AnimationPref::Off] {
            let cfg = AppConfig {
                animations: mode,
                ..Default::default()
            };
            assert_eq!(AppConfig::parse_ini(&cfg.to_ini()).animations, mode);
        }
        assert!(AnimationPref::On.enabled());
        assert!(!AnimationPref::Off.enabled());
    }
    #[test]
    fn config_load_distinguishes_missing_files_from_unreadable_paths() {
        let root = std::env::temp_dir().join(format!("battray-load-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("config.ini");
        let fresh = AppConfig::load_at(&path).unwrap();
        assert_eq!(fresh.to_ini(), AppConfig::default().to_ini());
        assert!(!path.exists());
        assert!(AppConfig::load_at(&root).is_err());
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn locked_config_is_not_treated_as_a_first_launch() {
        use std::os::windows::fs::OpenOptionsExt;
        let path = std::env::temp_dir().join(format!("battray-locked-{}.ini", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        std::io::Write::write_all(&mut file, b"poll_interval_secs=60\n").unwrap();
        let result = AppConfig::load_at(&path);
        drop(file);
        let restored = AppConfig::load_at(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert!(result.is_err());
        assert_eq!(restored.poll_interval_secs, 60);
    }

    #[test]
    fn config_load_preserves_invalid_bytes_and_reads_utf8_bom() {
        let path =
            std::env::temp_dir().join(format!("battray-encoding-{}.ini", std::process::id()));
        for bytes in [b"\xff\xfe".as_slice(), b"a\0b\0"] {
            fs::write(&path, bytes).unwrap();
            assert!(
                matches!(AppConfig::load_at(&path), Err(err) if err.kind() == std::io::ErrorKind::InvalidData)
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::write(&path, "\u{feff}poll_interval_secs=30\n").unwrap();
        assert_eq!(AppConfig::load_at(&path).unwrap().poll_interval_secs, 30);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn failed_atomic_replacement_keeps_existing_destination() {
        let root = std::env::temp_dir().join(format!("battray-atomic-test-{}", std::process::id()));
        let target = root.join("history.ini");
        let previous = target.join("previous");
        fs::create_dir_all(&target).unwrap();
        fs::write(&previous, b"preserve").unwrap();

        let result = write_atomic(&target, b"replacement");
        let contents = fs::read(&previous);
        let entries = fs::read_dir(&root).unwrap().count();
        fs::remove_file(previous).unwrap();
        fs::remove_dir(target).unwrap();
        fs::remove_dir(root).unwrap();
        assert!(result.is_err());
        assert_eq!(contents.unwrap(), b"preserve");
        assert_eq!(entries, 1);
    }

    use super::*;

    #[test]
    fn autostart_initialized_defaults_false_and_roundtrips() {
        let fresh = AppConfig::parse_ini("poll_interval_secs=180\n");
        assert!(!fresh.autostart_initialized);
        assert!(fresh.auto_check_updates);
        // Widget-only tray mode defaults off (issue #18) and round-trips.
        assert!(!fresh.hide_tray_icons);
        let mut hidden = fresh.clone();
        hidden.hide_tray_icons = true;
        let parsed = AppConfig::parse_ini(&hidden.to_ini());
        assert!(parsed.hide_tray_icons);
        let invalid = AppConfig::parse_ini("show_taskbar_bar=0\nhide_tray_icons=1\n");
        assert!(!invalid.hide_tray_icons);
        assert!(!invalid.show_taskbar_bar);

        let mut initialized = fresh;
        initialized.autostart_initialized = true;
        let ini = initialized.to_ini();
        assert!(ini.contains("autostart_initialized=1"));

        let parsed = AppConfig::parse_ini(&ini);
        assert!(parsed.autostart_initialized);
    }

    #[test]
    fn simplified_chinese_language_roundtrips() {
        let cfg = AppConfig::parse_ini("language=zh\n");
        assert_eq!(cfg.language, LangPref::Zh);
        let ini = cfg.to_ini();
        assert!(ini.contains("language=zh\n"));
        assert_eq!(AppConfig::parse_ini(&ini).language, LangPref::Zh);
    }

    #[test]
    fn dev_build_path_detection() {
        assert!(is_dev_build_path(
            r"C:\Users\dev\battray\target\release\battray.exe"
        ));
        assert!(is_dev_build_path(
            r"C:\Users\dev\battray\target\debug\battray.exe"
        ));
        assert!(!is_dev_build_path(r"C:\Users\user\Desktop\BatTray.exe"));
        assert!(!is_dev_build_path(r"C:\Users\user\Downloads\battray.exe"));
    }

    #[test]
    fn compact_aliases_and_order_roundtrip() {
        let mut cfg = AppConfig {
            compact_bar: true,
            taskbar_style: TaskbarStyle::PercentOnly,
            taskbar_scale: TaskbarScale::Large,
            match_primary_size: true,
            taskbar_pill_bg: false,
            monochrome_bar: true,
            hide_sleeping_bar: true,
            hide_disconnected_bar: true,
            only_low_or_charging_bar: true,
            theme: ThemePref::Oled,
            accent: AccentPref::Purple,
            glass_effect: true,
            low_battery_sound: true,
            custom_sound_path: r"C:\Sounds\alert.wav".into(),
            low_battery_command: r"C:\Scripts\low.ps1".into(),
            full_battery_target: 80,
            connect_notify: false,
            repeat_critical_notify: false,
            show_system_battery: true,
            last_seen_version: "2.1.0".into(),
            global_hotkey_enabled: false,
            export_status_json: true,
            device_order: vec!["sony:0ce6:usb".into(), "razer:00c1".into()],
            ..Default::default()
        };
        cfg.device_aliases
            .insert("razer:00c1".into(), "Main Mouse=Pro|1".into());
        cfg.device_thresholds.insert("razer:00c1".into(), 15);

        let ini = cfg.to_ini();
        let parsed = AppConfig::parse_ini(&ini);
        assert!(parsed.compact_bar);
        assert_eq!(parsed.taskbar_style, TaskbarStyle::PercentOnly);
        assert_eq!(parsed.taskbar_scale, TaskbarScale::Large);
        assert!(parsed.match_primary_size);
        assert!(!AppConfig::parse_ini("taskbar_monitor=all\n").match_primary_size);
        assert!(!parsed.taskbar_pill_bg);
        assert!(parsed.monochrome_bar);
        assert!(parsed.hide_sleeping_bar);
        assert!(parsed.hide_disconnected_bar);
        assert!(parsed.only_low_or_charging_bar);
        assert_eq!(parsed.theme, ThemePref::Oled);
        assert_eq!(parsed.accent, AccentPref::Purple);
        assert!(parsed.glass_effect);
        assert!(parsed.low_battery_sound);
        assert_eq!(parsed.custom_sound_path, r"C:\Sounds\alert.wav");
        assert_eq!(parsed.low_battery_command, r"C:\Scripts\low.ps1");
        assert_eq!(parsed.full_battery_target, 80);
        assert!(!parsed.connect_notify);
        assert!(!parsed.repeat_critical_notify);
        assert!(parsed.show_system_battery);
        assert_eq!(parsed.last_seen_version, "2.1.0");
        assert!(!parsed.global_hotkey_enabled);
        assert!(parsed.export_status_json);
        assert_eq!(parsed.low_threshold_for("razer:00c1"), 15);
        assert_eq!(
            parsed.low_threshold_for("other"),
            parsed.low_battery_threshold
        );
        assert_eq!(
            parsed.device_aliases.get("razer:00c1").map(String::as_str),
            Some("Main MousePro1")
        );
        assert_eq!(
            parsed.device_order,
            vec!["sony:0ce6:usb".to_string(), "razer:00c1".to_string()]
        );
    }

    #[test]
    fn device_colors_cycle_roundtrip_filter_and_migrate() {
        let mut cur = None;
        let mut seen = Vec::new();
        for _ in 0..10 {
            cur = DeviceBrandColor::cycle(cur);
            seen.push(cur.unwrap());
        }
        assert_eq!(seen.len(), 10);
        assert_eq!(DeviceBrandColor::cycle(cur), None);
        assert_eq!(
            DeviceBrandColor::cycle(Some(DeviceBrandColor::Custom(1, 2, 3))),
            None
        );
        assert_eq!(
            DeviceBrandColor::from_str("#ff6600"),
            Some(DeviceBrandColor::Custom(0xFF, 0x66, 0x00))
        );
        assert_eq!(
            DeviceBrandColor::from_str("00ffcc"),
            Some(DeviceBrandColor::Custom(0x00, 0xFF, 0xCC))
        );
        assert_eq!(DeviceBrandColor::from_str("#xyz123"), None);

        let mut cfg = AppConfig::default();
        cfg.device_colors
            .insert("hid:kb1".into(), DeviceBrandColor::Purple);
        cfg.device_colors
            .insert("bt:phone".into(), DeviceBrandColor::Teal);
        cfg.device_colors.insert(
            "hid:custom".into(),
            DeviceBrandColor::Custom(0xFF, 0x66, 0x00),
        );
        cfg.device_colors
            .insert("xinput:0".into(), DeviceBrandColor::Red);

        let ini = cfg.to_ini();
        assert!(ini.contains("hid:custom=#ff6600"));
        let reparsed = AppConfig::parse_ini(&ini);
        assert_eq!(
            reparsed.device_colors.get("hid:kb1").copied(),
            Some(DeviceBrandColor::Purple)
        );
        assert_eq!(
            reparsed.device_colors.get("bt:phone").copied(),
            Some(DeviceBrandColor::Teal)
        );
        assert_eq!(
            reparsed.device_colors.get("hid:custom").copied(),
            Some(DeviceBrandColor::Custom(0xFF, 0x66, 0x00))
        );
        assert!(!reparsed.device_colors.contains_key("xinput:0"));

        let mut migrated = reparsed;
        assert!(migrated.migrate_device_ids(&[("bt:phone".into(), "hid:phone".into())]));
        assert!(!migrated.device_colors.contains_key("bt:phone"));
        assert_eq!(
            migrated.device_colors.get("hid:phone").copied(),
            Some(DeviceBrandColor::Teal)
        );
    }

    #[test]
    fn apply_user_device_prefs_renames_and_reorders() {
        use crate::model::{ChargeStatus, ConnectionType, DeviceKind};
        use std::time::Instant;

        let mut cfg = AppConfig::default();
        cfg.device_aliases
            .insert("b".into(), "Custom Headset".into());
        cfg.device_icons.insert("a".into(), DeviceKind::Gamepad);
        cfg.taskbar_offset_px = -20;
        cfg.device_order = vec!["b".into(), "a".into()];

        let ini = cfg.to_ini();
        let reparsed = AppConfig::parse_ini(&ini);
        assert_eq!(reparsed.taskbar_offset_px, -20);
        assert_eq!(
            reparsed.device_icons.get("a").copied(),
            Some(DeviceKind::Gamepad)
        );
        assert_eq!(
            AppConfig::parse_ini("taskbar_offset_px=350").taskbar_offset_px,
            350
        );
        assert_eq!(
            AppConfig::parse_ini("taskbar_offset_px=999").taskbar_offset_px,
            TASKBAR_OFFSET_MAX_PX
        );
        assert_eq!(
            AppConfig::parse_ini("taskbar_offset_px=-999").taskbar_offset_px,
            -TASKBAR_OFFSET_MAX_PX
        );

        let v218 = AppConfig {
            taskbar_style: TaskbarStyle::Ring,
            taskbar_monitor: TASKBAR_MONITOR_ALL,
            brand_colors_bar: true,
            probe_unknown_devices: true,
            bt_idle_disconnect_mins: 30,
            ..Default::default()
        };
        let rep = AppConfig::parse_ini(&v218.to_ini());
        assert_eq!(rep.taskbar_style, TaskbarStyle::Ring);
        assert_eq!(rep.taskbar_monitor, TASKBAR_MONITOR_ALL);
        assert!(rep.brand_colors_bar);
        assert!(rep.probe_unknown_devices);
        assert_eq!(rep.bt_idle_disconnect_mins, 30);

        let mut devs = vec![
            DeviceBattery {
                id: "a".into(),
                name: "Mouse".into(),
                kind: DeviceKind::Mouse,
                connection: ConnectionType::Wireless24G,
                percent: Some(80),
                status: ChargeStatus::Discharging,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            },
            DeviceBattery {
                id: "b".into(),
                name: "Headset".into(),
                kind: DeviceKind::Headset,
                connection: ConnectionType::Wireless24G,
                percent: Some(60),
                status: ChargeStatus::Discharging,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            },
        ];

        apply_user_device_prefs(&mut devs, &cfg);
        assert_eq!(devs[0].id, "b");
        assert_eq!(devs[0].name, "Custom Headset");
        assert_eq!(devs[1].id, "a");
        assert_eq!(devs[1].kind, DeviceKind::Gamepad);
    }

    #[test]
    fn startup_approved_bytes_detection() {
        assert!(is_startup_approved_bytes(&[]));
        assert!(is_startup_approved_bytes(&[0x02, 0x00, 0x00]));
        assert!(is_startup_approved_bytes(&[0x06, 0x00, 0x00]));
        assert!(!is_startup_approved_bytes(&[0x03, 0x00, 0x00]));
        assert!(!is_startup_approved_bytes(&[0x01, 0x00, 0x00]));
        assert!(!is_startup_approved_bytes(&[0x07, 0x00, 0x00]));
    }

    #[test]
    fn migrates_legacy_device_preferences_without_guessing_between_devices() {
        let mut cfg = AppConfig::default();
        cfg.device_aliases
            .insert("mouse:radio".into(), "Desk mouse".into());
        cfg.hidden_devices.insert("mouse:same".into());
        cfg.pinned_device_id = Some("mouse:radio".into());
        let identities = [
            ("mouse:radio".into(), "hid:1".into()),
            ("mouse:same".into(), "hid:2".into()),
            ("mouse:same".into(), "hid:3".into()),
        ];
        assert!(cfg.migrate_device_ids(&identities));
        assert_eq!(
            cfg.device_aliases.get("hid:1").map(String::as_str),
            Some("Desk mouse")
        );
        assert_eq!(cfg.pinned_device_id.as_deref(), Some("hid:1"));
        assert!(cfg.hidden_devices.contains("mouse:same"));
        assert!(!cfg.hidden_devices.contains("hid:2"));
        assert!(!cfg.migrate_device_ids(&identities));
    }

    #[test]
    fn custom_font_survives_backup_and_legacy_configs_use_default() {
        let legacy = AppConfig::parse_ini("taskbar_scale=small\n");
        assert_eq!(legacy.ui_font, crate::font::DEFAULT_FACE);
        let custom = AppConfig::parse_ini("ui_font= Yu Gothic UI \n");
        assert_eq!(custom.ui_font, "Yu Gothic UI");
        assert_eq!(
            AppConfig::parse_ini(&custom.to_ini()).ui_font,
            "Yu Gothic UI"
        );

        for invalid in [
            "",
            "@Vertical Face",
            "A\0B",
            "a very long font name longer than LOGFONT",
        ] {
            let restored = AppConfig::parse_ini(&format!("ui_font={invalid}\n"));
            assert_eq!(restored.ui_font, crate::font::DEFAULT_FACE);
        }
    }

    #[test]
    fn failed_config_reset_reports_failure() {
        let blocked = std::env::current_exe().unwrap().join("config.ini");
        assert!(reset_config_at(blocked).is_err());
    }

    #[test]
    fn pause_round_trips_separately_from_device_visibility() {
        let mut cfg = AppConfig::default();
        cfg.paused_devices
            .insert("hid:f00d".into(), "Desk Mouse".into());
        cfg.hidden_devices.insert("hid:beef".into());
        let saved = AppConfig::parse_ini(&cfg.to_ini());
        assert_eq!(
            saved.paused_devices.get("hid:f00d").map(String::as_str),
            Some("Desk Mouse")
        );
        assert!(!saved.hidden_devices.contains("hid:f00d"));
        assert!(!saved.paused_devices.contains_key("hid:beef"));
    }

    #[test]
    fn imported_alias_must_survive_restart() {
        let path = std::env::temp_dir().join(format!("battray-import-{}.ini", std::process::id()));
        let header = "# BatTray configuration\npoll_interval_secs=180\ndevice_aliases=sys:laptop=";
        let mut cfg = AppConfig::default()
            .import_backup(&format!("{header}AB\n"))
            .unwrap();
        cfg.try_save_at(&path).unwrap();
        assert!(cfg.import_backup(&format!("{header}A\0B\n")).is_none());
        cfg.device_aliases
            .insert("sys:laptop".into(), "A\0B".into());
        assert!(cfg.try_save_at(&path).is_err());
        let restored = AppConfig::load_at(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert_eq!(restored.device_aliases["sys:laptop"], "AB");
    }

    #[test]
    fn backup_validation_keeps_empty_and_unrelated_files_out_of_import() {
        for invalid in [
            "",
            r#"{"name":"not a BatTray profile"}"#,
            "poll_interval_secs=20000",
            "poll_interval_secs=30\npoll_interval_secs=60",
        ] {
            assert!(AppConfig::parse_backup(invalid).is_none());
        }
        let backup =
            "\u{feff}# BatTray configuration\npoll_interval_secs=30\npinned_device_id=hid:device\n";
        let cfg = AppConfig::parse_backup(backup).unwrap();
        assert_eq!(cfg.poll_interval_secs, 30);
        assert_eq!(cfg.pinned_device_id.as_deref(), Some("hid:device"));
    }

    #[test]
    fn bar_hidden_devices_roundtrip_migrate_and_prune() {
        let mut cfg = AppConfig::parse_ini("bar_hidden_devices=xinput:0,hid:a,hid:b\n");
        assert!(!cfg.bar_hidden_devices.contains("xinput:0"));
        assert!(cfg.bar_hidden_devices.contains("hid:a"));
        assert!(cfg.bar_hidden_devices.contains("hid:b"));

        let saved = cfg.to_ini();
        assert!(saved.contains("bar_hidden_devices=hid:a,hid:b\n"));

        assert!(cfg.migrate_device_ids(&[("hid:a".into(), "hid:a_new".into())]));
        assert!(!cfg.bar_hidden_devices.contains("hid:a"));
        assert!(cfg.bar_hidden_devices.contains("hid:a_new"));
    }

    #[test]
    fn legacy_xinput_slot_preferences_do_not_transfer_to_another_controller() {
        let cfg = AppConfig::parse_ini(concat!(
            "pinned_device_id=xinput:0\nhidden_devices=xinput:0,hid:keep\n",
            "paused_device.xinput:0=Old controller\n",
            "device_aliases=xinput:0=Old controller|hid:keep=Mouse\n",
            "device_order=xinput:0,hid:keep\n",
            "device_threshold.xinput:0=30\ndevice_icons=xinput:0=Gamepad\n",
        ));
        assert!(cfg.pinned_device_id.is_none());
        assert!(cfg.paused_devices.is_empty());
        assert!(cfg.device_thresholds.is_empty());
        assert!(cfg.device_icons.is_empty());
        assert_eq!(cfg.hidden_devices, ["hid:keep".into()].into());
        assert_eq!(cfg.device_order, vec!["hid:keep"]);
        assert_eq!(
            cfg.device_aliases.get("hid:keep").map(String::as_str),
            Some("Mouse")
        );
    }

    #[test]
    fn importing_a_backup_preserves_machine_local_startup_and_update_state() {
        let current = AppConfig {
            autostart_initialized: true,
            last_seen_version: "2.12.4".into(),
            last_update_check_unix: 1234,
            ..AppConfig::default()
        };
        assert!(current.import_backup("poll_interval_secs=30").is_none());
        let imported = current
            .import_backup(concat!(
                "# BatTray configuration\n",
                "poll_interval_secs=30\n",
                "last_seen_version=2.10.0\n",
                "last_update_check_unix=9999\n",
                "low_battery_command=cmd.exe /c whoami\n",
                "custom_sound_path=C:\\evil\\sound.wav\n",
            ))
            .unwrap();
        assert_eq!(imported.poll_interval_secs, 30);
        assert!(imported.autostart_initialized);
        assert_eq!(imported.last_seen_version, "2.12.4");
        assert_eq!(imported.last_update_check_unix, 1234);
        assert!(imported.low_battery_command.is_empty());
        assert!(imported.custom_sound_path.is_empty());
    }

    #[test]
    fn portable_mode_prefers_writable_exe_dir_with_marker_and_falls_back_otherwise() {
        let dir =
            std::env::temp_dir().join(format!("battray-portable-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let appdata = std::ffi::OsStr::new(r"C:\Users\Test\AppData\Roaming");

        // Without portable.txt, fall back to %APPDATA%\BatTray\config.ini.
        let (fallback, is_portable) = resolve_config_path(Some(&dir), Some(appdata)).unwrap();
        assert!(!is_portable);
        assert_eq!(
            fallback,
            PathBuf::from(appdata).join("BatTray").join("config.ini")
        );

        // With portable.txt inside a writable directory, keep config beside the exe.
        fs::write(dir.join("portable.txt"), "").unwrap();
        let (portable, is_portable) = resolve_config_path(Some(&dir), Some(appdata)).unwrap();
        assert!(is_portable);
        assert_eq!(portable, dir.join("config.ini"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn taskbar_tone_roundtrips_and_maps_light_taskbar() {
        assert!(!TaskbarTone::White.effective_light_taskbar());
        assert!(TaskbarTone::Black.effective_light_taskbar());
        for tone in [TaskbarTone::Auto, TaskbarTone::White, TaskbarTone::Black] {
            let cfg = AppConfig {
                taskbar_tone: tone,
                ..AppConfig::default()
            };
            let parsed = AppConfig::parse_ini(&cfg.to_ini());
            assert_eq!(parsed.taskbar_tone, tone);
        }
    }

    #[test]
    fn floating_taskbar_settings_roundtrip_and_ignore_invalid_values() {
        let legacy = AppConfig::parse_ini("taskbar_position=left\n");
        assert_eq!(legacy.taskbar_floating, None);
        assert!(!legacy.taskbar_draggable);
        assert!(!legacy.taskbar_show_over_fullscreen);

        let mut cfg = legacy;
        cfg.taskbar_floating = Some((-1920, 1080));
        cfg.taskbar_draggable = true;
        cfg.taskbar_show_over_fullscreen = true;
        let parsed = AppConfig::parse_ini(&cfg.to_ini());
        assert_eq!(parsed.taskbar_position, TaskbarPosition::Left);
        assert_eq!(parsed.taskbar_floating, Some((-1920, 1080)));
        assert!(parsed.taskbar_draggable);
        assert!(parsed.taskbar_show_over_fullscreen);

        let invalid = AppConfig::parse_ini(
            "taskbar_floating=12,-34\ntaskbar_floating=bad\ntaskbar_floating=1,2,3\n\
             taskbar_draggable=1\ntaskbar_draggable=maybe\n\
             taskbar_show_over_fullscreen=1\ntaskbar_show_over_fullscreen=maybe\n",
        );
        assert_eq!(invalid.taskbar_floating, Some((12, -34)));
        assert!(invalid.taskbar_draggable);
        assert!(invalid.taskbar_show_over_fullscreen);
        let docked = AppConfig::parse_ini("taskbar_show_over_fullscreen=1\n");
        assert_eq!(docked.taskbar_floating, None);
        assert!(docked.taskbar_show_over_fullscreen);
        assert_eq!(
            AppConfig::parse_ini("taskbar_floating=none\n").taskbar_floating,
            None
        );
    }

    #[test]
    fn v221_fields_roundtrip_and_filter_unknown_providers() {
        let mut cfg = AppConfig {
            thin_ring_bar: true,
            taskbar_opacity_pct: 75,
            color_yellow_pct: 60,
            color_red_pct: 30,
            auto_install_updates: true,
            ..AppConfig::default()
        };
        cfg.disabled_providers.insert("razer".into());
        cfg.disabled_providers.insert("corsair".into());
        let ini = format!(
            "{}\ndisabled_providers=razer, unknown_brand, Corsair\n",
            cfg.to_ini()
        );
        let parsed = AppConfig::parse_ini(&ini);
        assert!(parsed.thin_ring_bar);
        assert_eq!(parsed.taskbar_opacity_pct, 75);
        assert_eq!(parsed.color_yellow_pct, 60);
        assert_eq!(parsed.color_red_pct, 30);
        assert_eq!(normalize_color_thresholds(50, 40), (50, 55));
        assert_eq!(normalize_color_thresholds(0, 100), (5, 95));
        assert_eq!(normalize_taskbar_opacity(40), 50);
        assert_eq!(normalize_taskbar_opacity(70), 75);
        assert_eq!(normalize_taskbar_opacity(95), 100);
        assert!(parsed.auto_install_updates);
        assert!(parsed.disabled_providers.contains("razer"));
        assert!(parsed.disabled_providers.contains("corsair"));
        assert!(!parsed.disabled_providers.contains("unknown_brand"));
        assert_eq!(parsed.disabled_providers.len(), 2);
    }

    #[test]
    fn dir_is_writable_repeated_calls_succeed_without_leftovers() {
        let dir =
            std::env::temp_dir().join(format!("battray-writable-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(dir_is_writable(&dir));
        assert!(dir_is_writable(&dir));
        let leftovers = fs::read_dir(&dir).unwrap().count();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn taskbar_style_and_spacing_roundtrip_and_fallback() {
        for style in [TaskbarStyle::Stacked, TaskbarStyle::Bar] {
            for spacing in [
                TaskbarSpacing::Tight,
                TaskbarSpacing::Normal,
                TaskbarSpacing::Wide,
            ] {
                let cfg = AppConfig {
                    taskbar_style: style,
                    taskbar_spacing: spacing,
                    ..AppConfig::default()
                };
                let parsed = AppConfig::parse_ini(&cfg.to_ini());
                assert_eq!(parsed.taskbar_style, style);
                assert_eq!(parsed.taskbar_spacing, spacing);
            }
        }
        let fallback = AppConfig::parse_ini("taskbar_style=unknown\ntaskbar_spacing=unknown\n");
        assert_eq!(fallback.taskbar_style, TaskbarStyle::Full);
        assert_eq!(fallback.taskbar_spacing, TaskbarSpacing::Normal);
    }
}

#[cfg(test)]
mod autostart_ownership_tests {
    use super::*;

    #[test]
    fn run_targets_are_compared_without_quotes_case_or_verbatim_prefix() {
        assert_eq!(
            run_target_from_command(r#""C:\Apps\BatTray\battray.exe""#).as_deref(),
            Some(r"C:\Apps\BatTray\battray.exe")
        );
        assert_eq!(
            run_target_from_command(r"C:\Apps\BatTray\battray.exe").as_deref(),
            Some(r"C:\Apps\BatTray\battray.exe")
        );
        assert_eq!(run_target_from_command("  "), None);
        let exe = Path::new(r"C:\Apps\BatTray\battray.exe");
        assert!(run_target_belongs_to_copy(
            r#""c:/apps/battray/BATTRAY.EXE""#,
            exe,
            None
        ));
        assert!(run_target_belongs_to_copy(
            r#""\\?\C:\Apps\BatTray\battray.exe""#,
            exe,
            None
        ));
        assert!(!run_target_belongs_to_copy(
            r#""C:\Other\battray.exe""#,
            exe,
            None
        ));
    }

    #[test]
    fn addon_folder_owns_its_versioned_and_current_executables_only() {
        let addon = Path::new(r"C:\Users\me\AppData\Local\rustyfiles-addons\battray");
        let exe =
            Path::new(r"C:\Users\me\AppData\Local\rustyfiles-addons\battray\2.31.2\battray.exe");
        assert!(run_target_belongs_to_copy(
            r#""C:\Users\me\AppData\Local\rustyfiles-addons\battray\2.31.2\battray.exe""#,
            exe,
            Some(addon)
        ));
        assert!(run_target_belongs_to_copy(
            r#""C:\Users\me\AppData\Local\rustyfiles-addons\battray\current\battray.exe""#,
            exe,
            Some(addon)
        ));
        // A standalone BatTray entry is not claimed by the add-on folder.
        assert!(!run_target_belongs_to_copy(
            r#""C:\Program Files\BatTray\battray.exe""#,
            exe,
            Some(addon)
        ));
        // Another executable inside the add-on folder is not BatTray.
        assert!(!run_target_belongs_to_copy(
            r#""C:\Users\me\AppData\Local\rustyfiles-addons\battray\2.31.2\helper.exe""#,
            exe,
            Some(addon)
        ));
        // A sibling add-on whose name starts with the same prefix is not ours.
        assert!(!run_target_belongs_to_copy(
            r#""C:\Users\me\AppData\Local\rustyfiles-addons\battray-extra\2.31.2\battray.exe""#,
            exe,
            Some(addon)
        ));
        // Standalone uninstall does not claim the add-on folder entry.
        assert!(!run_target_belongs_to_copy(
            r#""C:\Users\me\AppData\Local\rustyfiles-addons\battray\2.31.2\battray.exe""#,
            Path::new(r"C:\Program Files\BatTray\battray.exe"),
            None
        ));
    }
}
