use std::fs;
use std::path::Path;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD,
    REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

use crate::config::{AppConfig, is_portable_mode};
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
