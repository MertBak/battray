use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW,
    RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

use crate::model::{ChargeStatus, DeviceBattery};
use crate::to_wide;

const HWINFO_CUSTOM_ROOT: &str = "Software\\HWiNFO64\\Sensors\\Custom";
const HWINFO_GROUP_NAME: &str = "BatTray";
const AIDA_ROOT: &str = "Software\\FinalWire\\AIDA64";
const AIDA_IMPORT_SUBKEY: &str = "Software\\FinalWire\\AIDA64\\ImportValues";

const MAX_HWINFO_SENSORS: usize = 32;
const MAX_AIDA_SLOTS: usize = 10;
const MAX_SENSOR_NAME_CHARS: usize = 48;

#[derive(Debug, Clone)]
struct SensorPaths {
    hwinfo_custom_root: String,
    hwinfo_group_name: String,
    aida_root: String,
    aida_import_subkey: String,
}

impl SensorPaths {
    fn production() -> Self {
        Self {
            hwinfo_custom_root: HWINFO_CUSTOM_ROOT.to_owned(),
            hwinfo_group_name: HWINFO_GROUP_NAME.to_owned(),
            aida_root: AIDA_ROOT.to_owned(),
            aida_import_subkey: AIDA_IMPORT_SUBKEY.to_owned(),
        }
    }

    fn hwinfo_group_subkey(&self) -> String {
        format!("{}\\{}", self.hwinfo_custom_root, self.hwinfo_group_name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SensorEntry {
    name: String,
    percent: u8,
    charging: bool,
}

pub(crate) struct SensorExport {
    paths: SensorPaths,
    hwinfo_published: Option<Vec<SensorEntry>>,
    aida_dw_owned: HashMap<u8, u32>,
    aida_str_owned: HashMap<u8, String>,
}

impl Default for SensorExport {
    fn default() -> Self {
        Self::with_paths(SensorPaths::production())
    }
}

impl SensorExport {
    fn with_paths(paths: SensorPaths) -> Self {
        Self {
            paths,
            hwinfo_published: None,
            aida_dw_owned: HashMap::new(),
            aida_str_owned: HashMap::new(),
        }
    }

    pub fn publish(&mut self, devices: &[DeviceBattery]) {
        let entries = build_sensor_entries(devices);
        self.publish_hwinfo(&entries);
        self.publish_aida64(&entries);
    }

    pub fn clear(&mut self) {
        let _ = remove_hwinfo_tree_at(&self.paths);
        self.hwinfo_published = None;
        self.clear_aida64_owned();
    }

    pub fn clear_on_exit(&mut self) {
        // Leave HKCU\Software\HWiNFO64\Sensors\Custom\BatTray intact while enabled so
        // HWiNFO64 sees the sensors on next boot even if it starts before BatTray.
        self.clear_aida64_owned();
    }

    fn publish_hwinfo(&mut self, entries: &[SensorEntry]) {
        if entries.is_empty() {
            if self.hwinfo_published.is_some() {
                if let Some(group_key) = open_hkcu_key(
                    &self.paths.hwinfo_group_subkey(),
                    KEY_ENUMERATE_SUB_KEYS | KEY_SET_VALUE,
                ) {
                    prune_hwinfo_usage_keys(group_key, 0);
                    unsafe {
                        RegCloseKey(group_key);
                    }
                }
                self.hwinfo_published = None;
            }
            return;
        }
        if self.hwinfo_published.as_deref() == Some(entries) {
            return;
        }
        let Some(group_key) = create_hkcu_key(
            &self.paths.hwinfo_group_subkey(),
            KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | KEY_SET_VALUE,
        ) else {
            return;
        };
        let mut all_ok = true;
        for (idx, entry) in entries.iter().enumerate() {
            let sub_name = format!("Usage{idx}");
            let Some(sensor_key) = create_child_key(group_key, &sub_name, KEY_SET_VALUE) else {
                all_ok = false;
                continue;
            };
            let ok_name = write_reg_sz(sensor_key, "Name", &entry.name);
            let ok_val = write_reg_dword(sensor_key, "Value", &u32::from(entry.percent));
            unsafe {
                RegCloseKey(sensor_key);
            }
            if !ok_name || !ok_val {
                all_ok = false;
            }
        }
        prune_hwinfo_usage_keys(group_key, entries.len());
        unsafe {
            RegCloseKey(group_key);
        }
        if all_ok {
            self.hwinfo_published = Some(entries.to_vec());
        }
    }

    fn publish_aida64(&mut self, entries: &[SensorEntry]) {
        let Some(root_key) = open_hkcu_key(&self.paths.aida_root, KEY_QUERY_VALUE) else {
            self.aida_dw_owned.clear();
            self.aida_str_owned.clear();
            return;
        };
        unsafe {
            RegCloseKey(root_key);
        }
        if entries.is_empty() && self.aida_dw_owned.is_empty() && self.aida_str_owned.is_empty() {
            return;
        }
        let Some(import_key) = create_hkcu_key(
            &self.paths.aida_import_subkey,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
        ) else {
            return;
        };

        let count = entries.len().min(MAX_AIDA_SLOTS);
        let desired_dw: Vec<u32> = entries[..count]
            .iter()
            .map(|e| u32::from(e.percent))
            .collect();
        let desired_str: Vec<String> = entries[..count].iter().map(format_aida_str).collect();

        sync_aida_slots(
            import_key,
            "DW",
            &desired_dw,
            &mut self.aida_dw_owned,
            read_reg_dword,
            write_reg_dword,
        );
        sync_aida_slots(
            import_key,
            "Str",
            &desired_str,
            &mut self.aida_str_owned,
            read_reg_sz,
            |hkey, name, val| write_reg_sz(hkey, name, val),
        );

        unsafe {
            RegCloseKey(import_key);
        }
    }

    fn clear_aida64_owned(&mut self) {
        if self.aida_dw_owned.is_empty() && self.aida_str_owned.is_empty() {
            return;
        }
        if let Some(import_key) = open_hkcu_key(
            &self.paths.aida_import_subkey,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
        ) {
            clear_aida_slot_map(import_key, "DW", &mut self.aida_dw_owned, read_reg_dword);
            clear_aida_slot_map(import_key, "Str", &mut self.aida_str_owned, read_reg_sz);
            unsafe {
                RegCloseKey(import_key);
            }
        } else {
            self.aida_dw_owned.clear();
            self.aida_str_owned.clear();
        }
    }
}

pub(crate) fn remove_hwinfo_registry_tree() -> bool {
    remove_hwinfo_tree_at(&SensorPaths::production())
}

fn remove_hwinfo_tree_at(paths: &SensorPaths) -> bool {
    let subkey = to_wide(&paths.hwinfo_group_subkey());
    unsafe {
        let status = RegDeleteTreeW(HKEY_CURRENT_USER, subkey.as_ptr());
        status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND
    }
}

fn sanitize_sensor_name(raw: &str) -> String {
    let filtered: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c == '\0' || c.is_ascii_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = filtered.split_whitespace().collect::<Vec<_>>().join(" ");
    let truncated: String = collapsed.chars().take(MAX_SENSOR_NAME_CHARS).collect();
    let cleaned = truncated.trim_end();
    if cleaned.is_empty() {
        "Device".to_owned()
    } else {
        cleaned.to_owned()
    }
}

fn build_sensor_entries(devices: &[DeviceBattery]) -> Vec<SensorEntry> {
    let mut entries = Vec::with_capacity(devices.len().min(MAX_HWINFO_SENSORS));
    let mut used_names = HashSet::new();
    for dev in devices {
        if entries.len() >= MAX_HWINFO_SENSORS {
            break;
        }
        if matches!(
            dev.status,
            ChargeStatus::Disconnected | ChargeStatus::Paused
        ) {
            continue;
        }
        let Some(raw_pct) = dev.percent else {
            continue;
        };
        let base_name = sanitize_sensor_name(&dev.name);
        let name = if used_names.insert(base_name.clone()) {
            base_name
        } else {
            let mut n = 2usize;
            loop {
                let candidate = format!("{base_name} #{n}");
                if used_names.insert(candidate.clone()) {
                    break candidate;
                }
                n += 1;
            }
        };
        entries.push(SensorEntry {
            name,
            percent: raw_pct.min(100),
            charging: dev.is_charging(),
        });
    }
    entries
}

fn format_aida_str(entry: &SensorEntry) -> String {
    if entry.charging {
        format!("{}: {}% +", entry.name, entry.percent)
    } else {
        format!("{}: {}%", entry.name, entry.percent)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum RegRead<T> {
    Missing,
    Value(T),
    Foreign,
}

fn sync_aida_slots<T: Clone + Eq>(
    import_key: HKEY,
    prefix: &str,
    desired: &[T],
    owned: &mut HashMap<u8, T>,
    read_fn: impl Fn(HKEY, &str) -> RegRead<T>,
    write_fn: impl Fn(HKEY, &str, &T) -> bool,
) {
    let mut current = HashMap::with_capacity(MAX_AIDA_SLOTS);
    let mut usable = Vec::with_capacity(MAX_AIDA_SLOTS);

    for slot in 1..=MAX_AIDA_SLOTS as u8 {
        let name = format!("{prefix}{slot}");
        let cur = read_fn(import_key, &name);
        let is_usable = match (owned.get(&slot), &cur) {
            (Some(last), RegRead::Value(actual)) => actual == last,
            (Some(_), RegRead::Missing) => true,
            (Some(_), RegRead::Foreign) => false,
            (None, RegRead::Missing) => true,
            (None, RegRead::Value(_) | RegRead::Foreign) => false,
        };
        if is_usable {
            usable.push(slot);
        }
        current.insert(slot, cur);
    }

    let mut new_owned = HashMap::with_capacity(desired.len());
    for (&slot, value) in usable.iter().zip(desired.iter()) {
        let name = format!("{prefix}{slot}");
        let already_matches = matches!(current.get(&slot), Some(RegRead::Value(v)) if v == value);
        if already_matches || write_fn(import_key, &name, value) {
            new_owned.insert(slot, value.clone());
        }
    }

    for (old_slot, old_val) in owned.drain() {
        if new_owned.contains_key(&old_slot) {
            continue;
        }
        if matches!(current.get(&old_slot), Some(RegRead::Value(actual)) if actual == &old_val) {
            let name = format!("{prefix}{old_slot}");
            delete_reg_value(import_key, &name);
        }
    }

    *owned = new_owned;
}

fn clear_aida_slot_map<T: Eq>(
    import_key: HKEY,
    prefix: &str,
    owned: &mut HashMap<u8, T>,
    read_fn: impl Fn(HKEY, &str) -> RegRead<T>,
) {
    for (slot, old_val) in owned.drain() {
        let name = format!("{prefix}{slot}");
        if matches!(read_fn(import_key, &name), RegRead::Value(actual) if actual == old_val) {
            delete_reg_value(import_key, &name);
        }
    }
}

fn parse_usage_index(name: &str) -> Option<usize> {
    let digits = name.strip_prefix("Usage")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<usize>().ok()
}

fn prune_hwinfo_usage_keys(group_key: HKEY, keep_count: usize) {
    let mut to_delete = Vec::new();
    let mut idx = 0u32;
    let mut name_buf = [0u16; 128];
    loop {
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                group_key,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if status == ERROR_MORE_DATA {
            idx += 1;
            continue;
        }
        if status != ERROR_SUCCESS {
            break;
        }
        idx += 1;
        let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        if let Some(usage_idx) = parse_usage_index(&name)
            && usage_idx >= keep_count
        {
            to_delete.push(name);
        }
    }
    for sub in to_delete {
        let w = to_wide(&sub);
        unsafe {
            let _ = RegDeleteTreeW(group_key, w.as_ptr());
        }
    }
}

fn open_hkcu_key(subkey: &str, sam: u32) -> Option<HKEY> {
    let w = to_wide(subkey);
    let mut hkey: HKEY = null_mut();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w.as_ptr(), 0, sam, &mut hkey) };
    if status == ERROR_SUCCESS {
        Some(hkey)
    } else {
        None
    }
}

fn create_hkcu_key(subkey: &str, sam: u32) -> Option<HKEY> {
    create_child_key(HKEY_CURRENT_USER, subkey, sam)
}

fn create_child_key(parent: HKEY, subkey: &str, sam: u32) -> Option<HKEY> {
    let w = to_wide(subkey);
    let mut hkey: HKEY = null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            parent,
            w.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            sam,
            null(),
            &mut hkey,
            null_mut(),
        )
    };
    if status == ERROR_SUCCESS {
        Some(hkey)
    } else {
        None
    }
}

fn write_reg_sz(hkey: HKEY, name: &str, value: &str) -> bool {
    let name_w = to_wide(name);
    let val_w = to_wide(value);
    unsafe {
        RegSetValueExW(
            hkey,
            name_w.as_ptr(),
            0,
            REG_SZ,
            val_w.as_ptr().cast::<u8>(),
            (val_w.len() * size_of::<u16>()) as u32,
        ) == ERROR_SUCCESS
    }
}

fn write_reg_dword(hkey: HKEY, name: &str, value: &u32) -> bool {
    let name_w = to_wide(name);
    unsafe {
        RegSetValueExW(
            hkey,
            name_w.as_ptr(),
            0,
            REG_DWORD,
            (value as *const u32).cast::<u8>(),
            size_of::<u32>() as u32,
        ) == ERROR_SUCCESS
    }
}

fn delete_reg_value(hkey: HKEY, name: &str) {
    let name_w = to_wide(name);
    unsafe {
        let _ = RegDeleteValueW(hkey, name_w.as_ptr());
    }
}

fn read_reg_dword(hkey: HKEY, name: &str) -> RegRead<u32> {
    let name_w = to_wide(name);
    let mut typ = 0u32;
    let mut val = 0u32;
    let mut len = size_of::<u32>() as u32;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            name_w.as_ptr(),
            null_mut(),
            &mut typ,
            (&mut val as *mut u32).cast::<u8>(),
            &mut len,
        )
    };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        return RegRead::Missing;
    }
    if status == ERROR_SUCCESS && typ == REG_DWORD && len == size_of::<u32>() as u32 {
        RegRead::Value(val)
    } else {
        RegRead::Foreign
    }
}

fn read_reg_sz(hkey: HKEY, name: &str) -> RegRead<String> {
    let name_w = to_wide(name);
    let mut typ = 0u32;
    let mut len = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            name_w.as_ptr(),
            null_mut(),
            &mut typ,
            null_mut(),
            &mut len,
        )
    };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        return RegRead::Missing;
    }
    if status != ERROR_SUCCESS || typ != REG_SZ {
        return RegRead::Foreign;
    }
    let chars = (len as usize).div_ceil(2).max(1);
    let mut buf = vec![0u16; chars];
    let mut size = len;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            name_w.as_ptr(),
            null_mut(),
            &mut typ,
            buf.as_mut_ptr().cast::<u8>(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS || typ != REG_SZ {
        return RegRead::Foreign;
    }
    let used = (size as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..used]);
    RegRead::Value(text.trim_end_matches('\0').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ConnectionType, DeviceKind};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Instant;

    static TEST_SEQ: AtomicU32 = AtomicU32::new(1);

    struct TestRegGuard {
        root: String,
    }

    impl TestRegGuard {
        fn new() -> (Self, SensorPaths) {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let root = format!("Software\\BatTrayTest\\{}-{seq}", std::process::id());
            let paths = SensorPaths {
                hwinfo_custom_root: format!("{root}\\HWiNFO64\\Sensors\\Custom"),
                hwinfo_group_name: "BatTray".to_owned(),
                aida_root: format!("{root}\\FinalWire\\AIDA64"),
                aida_import_subkey: format!("{root}\\FinalWire\\AIDA64\\ImportValues"),
            };
            (Self { root }, paths)
        }
    }

    impl Drop for TestRegGuard {
        fn drop(&mut self) {
            let w = to_wide(&self.root);
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, w.as_ptr());
            }
        }
    }

    fn dev(name: &str, percent: Option<u8>, status: ChargeStatus) -> DeviceBattery {
        DeviceBattery {
            id: format!("id:{name}"),
            name: name.to_owned(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent,
            status,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            history_points: Vec::new(),
            battery_parts: None,
            last_seen: Instant::now(),
        }
    }

    #[test]
    fn entries_sanitize_disambiguate_and_filter_inactive_devices() {
        let devices = vec![
            dev("  Mouse\t\nPro  ", Some(120), ChargeStatus::Charging),
            dev("Sleepy Mouse", Some(44), ChargeStatus::Sleeping),
            dev("Gone Mouse", Some(70), ChargeStatus::Disconnected),
            dev("Paused Mouse", Some(50), ChargeStatus::Paused),
            dev("Unknown Pct", None, ChargeStatus::Discharging),
            dev("Xbox Controller", Some(80), ChargeStatus::Discharging),
            dev("Xbox Controller", Some(35), ChargeStatus::Charging),
            dev("   \0\n  ", Some(12), ChargeStatus::Discharging),
        ];

        let entries = build_sensor_entries(&devices);
        assert_eq!(
            entries,
            vec![
                SensorEntry {
                    name: "Mouse Pro".to_owned(),
                    percent: 100,
                    charging: true,
                },
                SensorEntry {
                    name: "Sleepy Mouse".to_owned(),
                    percent: 44,
                    charging: false,
                },
                SensorEntry {
                    name: "Xbox Controller".to_owned(),
                    percent: 80,
                    charging: false,
                },
                SensorEntry {
                    name: "Xbox Controller #2".to_owned(),
                    percent: 35,
                    charging: true,
                },
                SensorEntry {
                    name: "Device".to_owned(),
                    percent: 12,
                    charging: false,
                },
            ]
        );
    }

    #[test]
    fn hwinfo_roundtrip_updates_prunes_and_preserves_siblings() {
        let (_guard, paths) = TestRegGuard::new();
        let sibling_path = format!("{}\\OtherApp", paths.hwinfo_custom_root);
        let sibling = create_hkcu_key(&sibling_path, KEY_SET_VALUE).unwrap();
        assert!(write_reg_sz(sibling, "Name", "Keep Me"));
        unsafe {
            RegCloseKey(sibling);
        }

        let mut exporter = SensorExport::with_paths(paths.clone());
        exporter.publish(&[
            dev("Viper V3 Pro", Some(72), ChargeStatus::Discharging),
            dev("G Pro X", Some(33), ChargeStatus::Charging),
        ]);

        let u0 = open_hkcu_key(
            &format!("{}\\Usage0", paths.hwinfo_group_subkey()),
            KEY_QUERY_VALUE,
        )
        .unwrap();
        assert_eq!(
            read_reg_sz(u0, "Name"),
            RegRead::Value("Viper V3 Pro".to_owned())
        );
        assert_eq!(read_reg_dword(u0, "Value"), RegRead::Value(72));
        unsafe {
            RegCloseKey(u0);
        }

        let u1 = open_hkcu_key(
            &format!("{}\\Usage1", paths.hwinfo_group_subkey()),
            KEY_QUERY_VALUE,
        )
        .unwrap();
        assert_eq!(
            read_reg_sz(u1, "Name"),
            RegRead::Value("G Pro X".to_owned())
        );
        assert_eq!(read_reg_dword(u1, "Value"), RegRead::Value(33));
        unsafe {
            RegCloseKey(u1);
        }

        // Shrinking to one device prunes Usage1 and updates Usage0.
        exporter.publish(&[dev("Viper V3 Pro", Some(68), ChargeStatus::Discharging)]);
        let u0 = open_hkcu_key(
            &format!("{}\\Usage0", paths.hwinfo_group_subkey()),
            KEY_QUERY_VALUE,
        )
        .unwrap();
        assert_eq!(read_reg_dword(u0, "Value"), RegRead::Value(68));
        unsafe {
            RegCloseKey(u0);
        }
        assert!(
            open_hkcu_key(
                &format!("{}\\Usage1", paths.hwinfo_group_subkey()),
                KEY_QUERY_VALUE
            )
            .is_none()
        );

        // clear() removes BatTray subtree while preserving sibling keys under Custom.
        exporter.clear();
        assert!(open_hkcu_key(&paths.hwinfo_group_subkey(), KEY_QUERY_VALUE).is_none());
        let sibling = open_hkcu_key(&sibling_path, KEY_QUERY_VALUE).unwrap();
        assert_eq!(
            read_reg_sz(sibling, "Name"),
            RegRead::Value("Keep Me".to_owned())
        );
        unsafe {
            RegCloseKey(sibling);
        }
    }

    #[test]
    fn aida64_skips_when_absent_preserves_foreign_slots_and_cleans_owned_only() {
        let (_guard, paths) = TestRegGuard::new();
        let mut exporter = SensorExport::with_paths(paths.clone());

        // When AIDA64 root key does not exist, nothing should be created.
        exporter.publish(&[dev("Viper", Some(85), ChargeStatus::Charging)]);
        assert!(open_hkcu_key(&paths.aida_root, KEY_QUERY_VALUE).is_none());
        assert!(open_hkcu_key(&paths.aida_import_subkey, KEY_QUERY_VALUE).is_none());

        // Simulate AIDA64 installed with foreign DW1 and Str1 slots already occupied.
        let import_key =
            create_hkcu_key(&paths.aida_import_subkey, KEY_QUERY_VALUE | KEY_SET_VALUE).unwrap();
        assert!(write_reg_dword(import_key, "DW1", &999));
        assert!(write_reg_sz(import_key, "Str1", "Weather"));

        exporter.publish(&[dev("Viper", Some(85), ChargeStatus::Charging)]);
        assert_eq!(read_reg_dword(import_key, "DW1"), RegRead::Value(999));
        assert_eq!(
            read_reg_sz(import_key, "Str1"),
            RegRead::Value("Weather".to_owned())
        );
        assert_eq!(read_reg_dword(import_key, "DW2"), RegRead::Value(85));
        assert_eq!(
            read_reg_sz(import_key, "Str2"),
            RegRead::Value("Viper: 85% +".to_owned())
        );

        // If another tool overwrites DW2, clear() must keep DW2 and remove unchanged Str2.
        assert!(write_reg_dword(import_key, "DW2", &555));
        exporter.clear();
        assert_eq!(read_reg_dword(import_key, "DW1"), RegRead::Value(999));
        assert_eq!(
            read_reg_sz(import_key, "Str1"),
            RegRead::Value("Weather".to_owned())
        );
        assert_eq!(read_reg_dword(import_key, "DW2"), RegRead::Value(555));
        assert_eq!(read_reg_sz(import_key, "Str2"), RegRead::Missing);
        unsafe {
            RegCloseKey(import_key);
        }
    }
}
