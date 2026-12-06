use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_SZ,
    RegCloseKey, RegDeleteValueW, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

use crate::i18n::LangPref;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub poll_interval_secs: u64,
    pub show_taskbar_bar: bool,
    pub multi_icon_mode: bool,
    pub low_battery_notify: bool,
    pub low_battery_threshold: u8,
    pub auto_check_updates: bool,
    pub last_update_check_unix: u64,
    pub language: LangPref,
    pub pinned_device_id: Option<String>,
    pub hidden_devices: HashSet<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            poll_interval_secs: 180,
            show_taskbar_bar: true,
            multi_icon_mode: false,
            low_battery_notify: true,
            low_battery_threshold: 20,
            auto_check_updates: true,
            last_update_check_unix: 0,
            language: LangPref::Auto,
            pinned_device_id: None,
            hidden_devices: HashSet::new(),
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let mut path = PathBuf::from(appdata);
    path.push("BatTray");
    path.push("config.ini");
    Some(path)
}

pub fn reset_config_file() -> Option<PathBuf> {
    let path = config_path()?;
    let default_cfg = AppConfig::default();
    default_cfg.save();
    Some(path)
}

impl AppConfig {
    pub fn load() -> Self {
        let mut cfg = Self::default();
        let Some(path) = config_path() else {
            return cfg;
        };
        let Ok(text) = fs::read_to_string(path) else {
            return cfg;
        };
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
                "multi_icon_mode" => {
                    cfg.multi_icon_mode = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "low_battery_notify" => {
                    cfg.low_battery_notify = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "low_battery_threshold" => {
                    if let Ok(n) = v.parse::<u8>()
                        && (5..=50).contains(&n)
                    {
                        cfg.low_battery_threshold = n;
                    }
                }
                "auto_check_updates" => {
                    cfg.auto_check_updates = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "last_update_check_unix" => {
                    if let Ok(ts) = v.parse::<u64>() {
                        cfg.last_update_check_unix = ts;
                    }
                }
                "language" => {
                    cfg.language = LangPref::from_str(v);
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
                _ => {}
            }
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut out = String::with_capacity(256);
        out.push_str("# BatTray configuration\n");
        out.push_str(&format!("poll_interval_secs={}\n", self.poll_interval_secs));
        out.push_str(&format!(
            "show_taskbar_bar={}\n",
            if self.show_taskbar_bar { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "multi_icon_mode={}\n",
            if self.multi_icon_mode { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "low_battery_notify={}\n",
            if self.low_battery_notify { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "low_battery_threshold={}\n",
            self.low_battery_threshold
        ));
        out.push_str(&format!(
            "auto_check_updates={}\n",
            if self.auto_check_updates { 1 } else { 0 }
        ));
        if self.last_update_check_unix > 0 {
            out.push_str(&format!(
                "last_update_check_unix={}\n",
                self.last_update_check_unix
            ));
        }
        out.push_str(&format!("language={}\n", self.language.as_str()));
        if let Some(ref pinned) = self.pinned_device_id {
            out.push_str(&format!("pinned_device_id={}\n", pinned));
        }
        if !self.hidden_devices.is_empty() {
            let mut hidden: Vec<&str> = self.hidden_devices.iter().map(|s| s.as_str()).collect();
            hidden.sort_unstable();
            out.push_str(&format!("hidden_devices={}\n", hidden.join(",")));
        }
        let _ = fs::write(path, out);
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APP_VALUE_NAME: &str = "BatTray";

pub fn is_autostart_enabled() -> bool {
    let subkey = to_wide(RUN_SUBKEY);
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
    }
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
            let Ok(exe) = std::env::current_exe() else {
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
        ok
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

fn read_personalize_dword(name: &str) -> Option<u32> {
    let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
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
        ) == ERROR_SUCCESS;
        RegCloseKey(hkey);
        if ok { Some(data) } else { None }
    }
}

/// On Windows 11, newly added system tray icons default to hidden inside the `^` overflow flyout.
/// This checks `HKCU\Control Panel\NotifyIconSettings` for entries belonging to our executable
/// that do not yet have `IsPromoted` set, and promotes them directly onto the visible taskbar.
pub fn promote_unconfigured_tray_icons() {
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
        let mut name_buf = [0u16; 128];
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
