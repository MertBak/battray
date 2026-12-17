use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::Instant;

use windows_sys::Win32::Devices::Bluetooth::{
    BLUETOOTH_GATT_FLAG_NONE, BTH_LE_GATT_CHARACTERISTIC, BTH_LE_GATT_CHARACTERISTIC_VALUE,
    BluetoothGATTGetCharacteristicValue, BluetoothGATTGetCharacteristics,
};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_ALLCLASSES, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceInterfaceDetailW, SetupDiGetDevicePropertyW,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_Class, DEVPKEY_Device_ContainerId, DEVPKEY_Device_DeviceDesc,
    DEVPKEY_Device_FriendlyName, DEVPROPKEY,
};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE, S_OK};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::core::GUID;

use crate::hid_util::guid_to_string;
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

/// {104EA319-6EE2-4701-BD47-8DDBF425BBE5} PID 2 — DEVPKEY_Bluetooth_Battery
const DEVPKEY_BLUETOOTH_BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
    pid: 2,
};

/// {83DA6326-97A6-4088-9453-A1923F573B29} PID 15 — DEVPKEY_Device_IsConnected
const DEVPKEY_DEVICE_IS_CONNECTED: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x83DA6326_97A6_4088_9453_A1923F573B29),
    pid: 15,
};

/// {2BD67D8B-8BEB-48D5-87E0-6CDA3428040A} PID 10 — DEVPKEY_Bluetooth_ClassOfDevice
const DEVPKEY_BLUETOOTH_CLASS_OF_DEVICE: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x2BD67D8B_8BEB_48D5_87E0_6CDA3428040A),
    pid: 10,
};

/// BLE GATT Battery Service UUID: 0000180F-0000-1000-8000-00805F9B34FB
const GUID_BLE_BATTERY_SERVICE: GUID = GUID::from_u128(0x0000180F_0000_1000_8000_00805F9B34FB);
const GATT_BATTERY_LEVEL_UUID: u16 = 0x2A19;

fn read_prop_string(
    dev_info: HDEVINFO,
    dev_data: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<String> {
    let mut prop_type = 0u32;
    let mut buf = [0u16; 256];
    let mut needed = 0u32;
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            dev_info,
            dev_data,
            key,
            &mut prop_type,
            buf.as_mut_ptr() as *mut u8,
            (buf.len() * 2) as u32,
            &mut needed,
            0,
        )
    };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn read_prop_u8(dev_info: HDEVINFO, dev_data: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<u8> {
    let mut prop_type = 0u32;
    let mut val = 0u8;
    let mut needed = 0u32;
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            dev_info,
            dev_data,
            key,
            &mut prop_type,
            &mut val,
            1,
            &mut needed,
            0,
        )
    };
    if ok != 0 { Some(val) } else { None }
}

fn read_prop_u32(dev_info: HDEVINFO, dev_data: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<u32> {
    let mut prop_type = 0u32;
    let mut val = 0u32;
    let mut needed = 0u32;
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            dev_info,
            dev_data,
            key,
            &mut prop_type,
            (&mut val as *mut u32) as *mut u8,
            4,
            &mut needed,
            0,
        )
    };
    if ok != 0 { Some(val) } else { None }
}

fn read_prop_guid(
    dev_info: HDEVINFO,
    dev_data: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<String> {
    let mut prop_type = 0u32;
    let mut g: GUID = unsafe { zeroed() };
    let mut needed = 0u32;
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            dev_info,
            dev_data,
            key,
            &mut prop_type,
            (&mut g as *mut GUID) as *mut u8,
            size_of::<GUID>() as u32,
            &mut needed,
            0,
        )
    };
    if ok != 0 {
        Some(guid_to_string(&g))
    } else {
        None
    }
}

fn classify_bt_device(name: &str, cod: Option<u32>, has_audio_node: bool) -> DeviceKind {
    // 1. Check Bluetooth Class of Device (CoD) hardware bits first
    if let Some(c) = cod {
        let major = (c >> 8) & 0x1F;
        let minor = (c >> 2) & 0x3F;
        match major {
            0x02 => return DeviceKind::Phone,
            0x04 => {
                // Audio/Video
                return match minor {
                    0x05 => DeviceKind::Speaker,
                    _ => DeviceKind::Headset,
                };
            }
            0x05 => {
                // Peripheral
                let high = (minor >> 4) & 0x03;
                let low = minor & 0x0F;
                if low == 0x01 || low == 0x02 {
                    return DeviceKind::Gamepad;
                }
                if high == 0x02 {
                    return DeviceKind::Mouse;
                }
                if high == 0x01 {
                    return DeviceKind::Keyboard;
                }
            }
            _ => {}
        }
    }

    // 2. Name heuristics (check specific headphone/earbud lines before generic speaker brands)
    let l = name.to_ascii_lowercase();
    if l.contains("mouse")
        || l.contains("mx master")
        || l.contains("mx anywhere")
        || l.contains("viper")
        || l.contains("deathadder")
        || l.contains("g pro")
        || l.contains("superlight")
        || l.contains("basilisk")
        || l.contains("aerox")
        || l.contains("harpe")
        || l.contains("gladius")
        || l.contains("keris")
        || l.contains("lamzu")
        || l.contains("pulsar")
        || l.contains("mchose")
        || l.contains("scyrox")
        || l.contains("zaopin")
        || l.contains("ajazz")
    {
        DeviceKind::Mouse
    } else if l.contains("airpods")
        || l.contains("buds")
        || l.contains("beats")
        || l.contains("headphone")
        || l.contains("headset")
        || l.contains("wh-")
        || l.contains("wf-")
        || l.contains("linkbuds")
        || l.contains("inzone")
        || l.contains("nothing ear")
        || l.contains("ear (")
        || l.contains("quietcomfort")
        || l.contains("jbl tune")
        || l.contains("jbl live")
        || l.contains("jbl tour")
        || l.contains("jbl quantum")
        || l.contains("jbl wave")
        || l.contains("jbl vibe")
        || l.contains("jbl endurance")
        || l.contains("jbl reflect")
        || l.contains("momentum")
        || l.contains("xm3")
        || l.contains("xm4")
        || l.contains("xm5")
        || l.contains("barracuda")
        || l.contains("blackshark")
        || l.contains("virtuoso")
        || l.contains("hs80")
        || l.contains("arctis")
        || l.contains("qc")
        || l.contains("freebuds")
        || l.contains("earbud")
        || l.contains("kulak")
    {
        DeviceKind::Headset
    } else if l.contains("controller")
        || l.contains("dualsense")
        || l.contains("dualshock")
        || l.contains("xbox")
        || l.contains("gamepad")
        || l.contains("pro controller")
    {
        DeviceKind::Gamepad
    } else if l.contains("keyboard")
        || l.contains("keychron")
        || l.contains("mx keys")
        || l.contains("nuphy")
        || l.contains("aula")
        || l.contains("akko")
        || l.contains("monsgeek")
        || l.contains("wooting")
        || l.contains("epomaker")
        || l.contains("royal kludge")
        || l.contains("anne pro")
        || l.contains("hhkb")
        || l.contains("klavye")
    {
        DeviceKind::Keyboard
    } else if l.contains("speaker")
        || l.contains("jbl go")
        || l.contains("jbl clip")
        || l.contains("jbl xtreme")
        || l.contains("jbl pulse")
        || l.contains("jbl")
        || l.contains("flip")
        || l.contains("charge")
        || l.contains("boombox")
        || l.contains("partybox")
        || l.contains("soundlink")
        || l.contains("marshall")
        || l.contains("megaboom")
        || l.contains("wonderboom")
        || l.contains("soundcore motion")
    {
        DeviceKind::Speaker
    } else if l.contains("iphone")
        || l.contains("galaxy s")
        || l.contains("pixel")
        || l.contains("phone")
    {
        DeviceKind::Phone
    } else if has_audio_node {
        DeviceKind::Headset
    } else {
        DeviceKind::Bluetooth
    }
}

fn is_noise_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.contains("avrcp")
        || l.contains("hands-free")
        || l.contains("service discovery")
        || l.contains("device identification")
        || l.contains("personal area network")
        || l.contains("phonebook")
        || l.contains("microsoft bluetooth")
        || l.contains("rfcomm")
        || l.contains("generic attribute")
        || l.contains("generic access")
        || l.contains("battery service")
        || l.contains("device information service")
        || l.contains("a2dp")
        || l.contains("bluetooth hid device")
        || l.contains("hid-compliant")
}

/// Query BLE GATT Battery Service (0x180F / 0x2A19) directly via bluetoothapis.dll.
/// Returns a map of ContainerId -> battery percentage.
fn query_ble_gatt_batteries(blocked: &std::collections::HashSet<&str>) -> HashMap<String, u8> {
    let mut map = HashMap::new();
    unsafe {
        let dev_info = SetupDiGetClassDevsW(
            &GUID_BLE_BATTERY_SERVICE,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == -1isize {
            return map;
        }

        let mut idx = 0u32;
        loop {
            let mut iface_data: SP_DEVICE_INTERFACE_DATA = zeroed();
            iface_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(
                dev_info,
                null(),
                &GUID_BLE_BATTERY_SERVICE,
                idx,
                &mut iface_data,
            ) == 0
            {
                break;
            }
            idx += 1;

            let mut req_size = 0u32;
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                null_mut(),
                0,
                &mut req_size,
                null_mut(),
            );
            if req_size < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
                continue;
            }

            let mut raw = vec![0u32; (req_size as usize).div_ceil(size_of::<u32>())];
            let detail = raw.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;

            let mut dev_node: SP_DEVINFO_DATA = zeroed();
            dev_node.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;

            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                detail,
                req_size,
                null_mut(),
                &mut dev_node,
            ) == 0
            {
                continue;
            }

            let Some(cid) = read_prop_guid(dev_info, &dev_node, &DEVPKEY_Device_ContainerId) else {
                continue;
            };

            if super::paused_hid(blocked, &cid) {
                continue;
            }
            let path_ptr = (raw.as_ptr() as *const u8).add(4) as *const u16;
            let handle = CreateFileW(
                path_ptr,
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE {
                continue;
            }

            let mut char_count = 0u16;
            BluetoothGATTGetCharacteristics(
                handle,
                null(),
                0,
                null_mut(),
                &mut char_count,
                BLUETOOTH_GATT_FLAG_NONE,
            );
            if char_count > 0 {
                let mut chars = vec![zeroed::<BTH_LE_GATT_CHARACTERISTIC>(); char_count as usize];
                let mut actual = 0u16;
                let hr = BluetoothGATTGetCharacteristics(
                    handle,
                    null(),
                    char_count,
                    chars.as_mut_ptr(),
                    &mut actual,
                    BLUETOOTH_GATT_FLAG_NONE,
                );
                if hr == S_OK {
                    for ch in &chars[..(actual as usize).min(chars.len())] {
                        let is_batt = ch.CharacteristicUuid.IsShortUuid != 0
                            && ch.CharacteristicUuid.Value.ShortUuid == GATT_BATTERY_LEVEL_UUID;
                        if !is_batt || ch.IsReadable == 0 {
                            continue;
                        }
                        let mut val_size = 0u16;
                        BluetoothGATTGetCharacteristicValue(
                            handle,
                            ch,
                            0,
                            null_mut(),
                            &mut val_size,
                            BLUETOOTH_GATT_FLAG_NONE,
                        );
                        if val_size >= size_of::<BTH_LE_GATT_CHARACTERISTIC_VALUE>() as u16 {
                            let mut vbuf =
                                vec![0u32; (val_size as usize).div_ceil(size_of::<u32>())];
                            let vptr = vbuf.as_mut_ptr() as *mut BTH_LE_GATT_CHARACTERISTIC_VALUE;
                            let mut out_size = 0u16;
                            let hr2 = BluetoothGATTGetCharacteristicValue(
                                handle,
                                ch,
                                val_size as u32,
                                vptr,
                                &mut out_size,
                                BLUETOOTH_GATT_FLAG_NONE,
                            );
                            if hr2 == S_OK && (*vptr).DataSize >= 1 {
                                let pct = (*vptr).Data[0].min(100);
                                map.insert(cid.clone(), pct);
                                break;
                            }
                        }
                    }
                }
            }

            CloseHandle(handle);
        }

        SetupDiDestroyDeviceInfoList(dev_info);
    }
    map
}

struct BtContainerGroup {
    classic_addr: Option<u64>,
    container_id: String,
    primary_name: Option<String>,
    fallback_name: Option<String>,
    connected: bool,
    explicitly_disconnected: bool,
    battery: Option<u8>,
    cod: Option<u32>,
    has_audio_node: bool,
    is_system_adapter: bool,
}

fn classic_address(instance: &str) -> Option<u64> {
    let token = instance.strip_prefix("BTHENUM\\DEV_")?.split('\\').next()?;
    if token.len() != 12 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let address = u64::from_str_radix(token, 16).ok()?;
    (address != 0).then_some(address)
}

pub fn poll_bluetooth(blocked: &std::collections::HashSet<&str>) -> Vec<DeviceBattery> {
    let gatt_batteries = query_ble_gatt_batteries(blocked);
    let mut groups: HashMap<String, BtContainerGroup> = HashMap::new();

    unsafe {
        let dev_info =
            SetupDiGetClassDevsW(null(), null(), null_mut(), DIGCF_PRESENT | DIGCF_ALLCLASSES);
        if dev_info == -1isize {
            return Vec::new();
        }

        let mut idx = 0u32;
        let mut id_buf = [0u16; 512];
        loop {
            let mut dev_data: SP_DEVINFO_DATA = zeroed();
            dev_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data) == 0 {
                break;
            }
            idx += 1;

            let mut req = 0u32;
            if SetupDiGetDeviceInstanceIdW(
                dev_info,
                &dev_data,
                id_buf.as_mut_ptr(),
                id_buf.len() as u32,
                &mut req,
            ) == 0
            {
                continue;
            }
            let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
            let inst_id = String::from_utf16_lossy(&id_buf[..end]);
            let upper = inst_id.to_ascii_uppercase();

            // Only examine Bluetooth PnP device nodes
            if !(upper.starts_with("BTH\\")
                || upper.starts_with("BTHENUM\\")
                || upper.starts_with("BTHHFENUM\\")
                || upper.starts_with("BTHLE\\")
                || upper.starts_with("BTHLEDEVICE\\"))
            {
                continue;
            }

            let Some(cid) = read_prop_guid(dev_info, &dev_data, &DEVPKEY_Device_ContainerId) else {
                continue;
            };

            if super::paused_hid(blocked, &cid) {
                continue;
            }
            let entry = groups
                .entry(cid.clone())
                .or_insert_with(|| BtContainerGroup {
                    classic_addr: None,
                    container_id: cid,
                    primary_name: None,
                    fallback_name: None,
                    connected: false,
                    explicitly_disconnected: false,
                    battery: None,
                    cod: None,
                    has_audio_node: false,
                    is_system_adapter: false,
                });

            if upper.starts_with("BTH\\MS_") {
                entry.is_system_adapter = true;
                continue;
            }

            if let Some(conn) = read_prop_u8(dev_info, &dev_data, &DEVPKEY_DEVICE_IS_CONNECTED) {
                if conn != 0 {
                    entry.connected = true;
                    entry.classic_addr = entry.classic_addr.or_else(|| classic_address(&upper));
                } else if upper.starts_with("BTHENUM\\DEV_") || upper.starts_with("BTHLE\\DEV_") {
                    entry.explicitly_disconnected = true;
                }
            }

            if let Some(batt) = read_prop_u8(dev_info, &dev_data, &DEVPKEY_BLUETOOTH_BATTERY)
                && batt <= 100
            {
                entry.battery = Some(batt);
            }

            if entry.cod.is_none()
                && let Some(cod) =
                    read_prop_u32(dev_info, &dev_data, &DEVPKEY_BLUETOOTH_CLASS_OF_DEVICE)
                && cod != 0
            {
                entry.cod = Some(cod);
            }

            if let Some(cls) = read_prop_string(dev_info, &dev_data, &DEVPKEY_Device_Class) {
                let cl = cls.to_ascii_lowercase();
                if cl == "media" || cl == "audioendpoint" || upper.starts_with("BTHHFENUM\\") {
                    entry.has_audio_node = true;
                }
            }

            let fname = read_prop_string(dev_info, &dev_data, &DEVPKEY_Device_FriendlyName)
                .or_else(|| read_prop_string(dev_info, &dev_data, &DEVPKEY_Device_DeviceDesc));

            if let Some(name) = fname {
                let is_root_dev =
                    upper.starts_with("BTHENUM\\DEV_") || upper.starts_with("BTHLE\\DEV_");
                if is_root_dev && !is_noise_name(&name) {
                    entry.primary_name = Some(name);
                } else if entry.fallback_name.is_none() && !is_noise_name(&name) {
                    entry.fallback_name = Some(name);
                }
            }
        }

        SetupDiDestroyDeviceInfoList(dev_info);
    }

    let mut out = Vec::new();
    for (_, mut g) in groups {
        if g.is_system_adapter {
            continue;
        }
        // Merge BLE GATT battery reading if PnP didn't provide one
        if g.battery.is_none()
            && (g.connected || !g.explicitly_disconnected)
            && let Some(&pct) = gatt_batteries.get(&g.container_id)
        {
            g.battery = Some(pct);
            g.connected = true;
        }

        if !g.connected && !g.explicitly_disconnected {
            continue;
        }

        let Some(name) = g.primary_name.or(g.fallback_name) else {
            continue;
        };
        if is_noise_name(&name) {
            continue;
        }

        let vendor_reading = g.classic_addr.filter(|_| g.connected).and_then(|address| {
            super::sony_headphones::read(address, &name)
                .or_else(|| super::nothing_ear::read(address, &name))
                .or_else(|| {
                    super::galaxy_buds::read(address, &name).and_then(|parts| {
                        Some((
                            parts.lowest_earbud().or(parts.case)?.0,
                            ChargeStatus::Unknown,
                            Some(parts),
                        ))
                    })
                })
        });
        let kind = classify_bt_device(&name, g.cod, g.has_audio_node);

        // Always include connected Bluetooth devices that report battery.
        // For connected devices without battery telemetry, include peripherals/audio (exclude passive phone link clutter).
        if g.battery.is_none() && kind == DeviceKind::Phone {
            continue;
        }

        out.push(DeviceBattery {
            id: format!("bt:{}", g.container_id),
            name,
            kind,
            connection: ConnectionType::Bluetooth,
            percent: if g.connected {
                vendor_reading.map(|value| value.0).or(g.battery)
            } else {
                None
            },
            status: if !g.connected {
                ChargeStatus::Disconnected
            } else if let Some((_, state, _)) = vendor_reading {
                state
            } else if g.battery.is_some() {
                ChargeStatus::Discharging
            } else {
                ChargeStatus::Unknown
            },
            container_id: Some(g.container_id),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: vendor_reading.and_then(|value| value.2),
            history_points: Vec::new(),
            last_seen: Instant::now(),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_by_cod_and_name() {
        // Major 0x04 (Audio/Video), Minor 0x06 (Headphones)
        assert_eq!(
            classify_bt_device("BTK10", Some((0x04 << 8) | (0x06 << 2)), false),
            DeviceKind::Headset
        );
        // Major 0x05 (Peripheral), Mouse bit
        assert_eq!(
            classify_bt_device("Generic", Some((0x05 << 8) | (0x20 << 2)), false),
            DeviceKind::Mouse
        );
        assert_eq!(
            classify_bt_device("AirPods Pro", None, true),
            DeviceKind::Headset
        );
        assert_eq!(
            classify_bt_device("Xbox Wireless Controller", None, false),
            DeviceKind::Gamepad
        );
        assert_eq!(
            classify_bt_device("JBL Tune 770NC", None, true),
            DeviceKind::Headset
        );
        assert_eq!(
            classify_bt_device("JBL Flip 6", None, true),
            DeviceKind::Speaker
        );
        assert_eq!(
            classify_bt_device("WF-1000XM5", None, true),
            DeviceKind::Headset
        );
        assert_eq!(
            classify_bt_device("Nothing Ear (2)", None, true),
            DeviceKind::Headset
        );
        assert_eq!(
            classify_bt_device("MCHOSE A7 Ultra", None, false),
            DeviceKind::Mouse
        );
        assert_eq!(
            classify_bt_device("AULA F75", None, false),
            DeviceKind::Keyboard
        );
    }
}
