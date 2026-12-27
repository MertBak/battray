use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::Instant;

use windows_sys::Win32::Devices::Bluetooth::{
    BLUETOOTH_FIND_RADIO_PARAMS, BLUETOOTH_GATT_FLAG_NONE, BTH_LE_GATT_CHARACTERISTIC,
    BTH_LE_GATT_CHARACTERISTIC_VALUE, BluetoothFindFirstRadio, BluetoothFindNextRadio,
    BluetoothFindRadioClose, BluetoothGATTGetCharacteristicValue, BluetoothGATTGetCharacteristics,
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
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE, S_OK,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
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
        || l.contains("sc900pro")
        || l.contains("sc900 pro")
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
fn query_ble_gatt_batteries(
    blocked: &std::collections::HashSet<&str>,
    wanted_containers: &std::collections::HashSet<String>,
) -> HashMap<String, u8> {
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
            if crate::hid_util::poll_stopped() {
                break;
            }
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

            if !wanted_containers.contains(&cid) || super::paused_hid(blocked, &cid) {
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
                        if val_size >= 5 {
                            let alloc_bytes = (val_size as usize)
                                .max(size_of::<BTH_LE_GATT_CHARACTERISTIC_VALUE>());
                            let mut vbuf = vec![0u32; alloc_bytes.div_ceil(size_of::<u32>())];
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
                                let pct = (*vptr).Data[0];
                                if pct <= 100 {
                                    map.insert(cid.clone(), pct);
                                    break;
                                }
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

impl BtContainerGroup {
    fn is_gamepad(&self) -> bool {
        let name = self
            .primary_name
            .as_deref()
            .or(self.fallback_name.as_deref())
            .unwrap_or_default();
        classify_bt_device(name, self.cod, self.has_audio_node) == DeviceKind::Gamepad
    }
}

fn classic_address(instance: &str) -> Option<u64> {
    let token = instance.strip_prefix("BTHENUM\\DEV_")?.split('\\').next()?;
    if token.len() != 12 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let address = u64::from_str_radix(token, 16).ok()?;
    (address != 0).then_some(address)
}

pub fn poll_bluetooth(
    blocked: &std::collections::HashSet<&str>,
    skip_gamepads: bool,
) -> Vec<DeviceBattery> {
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

    // Filter before opening GATT or RFCOMM handles.
    if skip_gamepads {
        groups.retain(|_, group| !group.is_gamepad());
    }
    let need_gatt: std::collections::HashSet<String> = groups
        .values()
        .filter(|g| {
            !g.is_system_adapter
                && g.battery.is_none()
                && (g.connected || !g.explicitly_disconnected)
        })
        .map(|g| g.container_id.clone())
        .collect();
    let gatt_batteries = if need_gatt.is_empty() || crate::hid_util::poll_stopped() {
        HashMap::new()
    } else {
        query_ble_gatt_batteries(blocked, &need_gatt)
    };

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

        let vendor_reading = g
            .classic_addr
            .filter(|_| g.connected)
            .and_then(|address| {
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
            })
            .or_else(|| g.connected.then(|| super::airpods::read(&name)).flatten());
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

const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;

#[repr(C)]
struct JoyInfoEx {
    dw_size: u32,
    dw_flags: u32,
    dw_xpos: u32,
    dw_ypos: u32,
    dw_zpos: u32,
    dw_rpos: u32,
    dw_upos: u32,
    dw_vpos: u32,
    dw_buttons: u32,
    dw_button_number: u32,
    dw_pov: u32,
    dw_reserved1: u32,
    dw_reserved2: u32,
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn joyGetPosEx(u_joy_id: u32, pji: *mut JoyInfoEx) -> u32;
}

/// Parse a 12-hex-digit Bluetooth device address (`BTHENUM\DEV_AABBCCDDEEFF`) into a `u64`.
pub(crate) fn parse_bt_addr_hex(hex: &str) -> Option<u64> {
    let clean: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if clean.len() != 12 {
        return None;
    }
    u64::from_str_radix(&clean, 16).ok().filter(|&v| v != 0)
}

/// Disconnect a Bluetooth Classic device via `IOCTL_BTH_DISCONNECT_DEVICE` on local radios.
pub fn disconnect_bt_device(addr: u64) -> bool {
    if addr == 0 {
        return false;
    }
    let params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut radio: HANDLE = null_mut();
    let hfind = unsafe { BluetoothFindFirstRadio(&params, &mut radio) };
    if hfind.is_null() {
        return false;
    }
    let mut disconnected = false;
    loop {
        if !radio.is_null() && radio != INVALID_HANDLE_VALUE {
            let mut target = addr;
            let mut bytes_ret = 0u32;
            let ok = unsafe {
                DeviceIoControl(
                    radio,
                    IOCTL_BTH_DISCONNECT_DEVICE,
                    (&mut target as *mut u64).cast(),
                    size_of::<u64>() as u32,
                    null_mut(),
                    0,
                    &mut bytes_ret,
                    null_mut(),
                )
            };
            if ok != 0 {
                disconnected = true;
            }
            unsafe {
                CloseHandle(radio);
            }
        }
        radio = null_mut();
        if unsafe { BluetoothFindNextRadio(hfind, &mut radio) } == 0 {
            break;
        }
    }
    unsafe {
        BluetoothFindRadioClose(hfind);
    }
    disconnected
}

#[derive(Default)]
struct BtGamepadCandidate {
    primary: Option<String>,
    fallback: Option<String>,
    addr: Option<u64>,
    cod: Option<u32>,
    connected: bool,
}

struct ConnectedBtDevice {
    container_id: String,
    name: String,
    addr: u64,
    cod: Option<u32>,
}

fn connected_bt_classic_devices() -> Vec<ConnectedBtDevice> {
    let mut groups: HashMap<String, BtGamepadCandidate> = HashMap::new();
    let enumerator = crate::to_wide("BTHENUM");
    let dev_info = unsafe {
        SetupDiGetClassDevsW(
            null(),
            enumerator.as_ptr(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
    };
    if dev_info == 0 || dev_info == INVALID_HANDLE_VALUE as isize {
        return Vec::new();
    }
    let mut idx = 0u32;
    loop {
        let mut dev_data: SP_DEVINFO_DATA = unsafe { zeroed() };
        dev_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data) } == 0 {
            break;
        }
        idx += 1;
        let mut id_buf = [0u16; 512];
        let mut req = 0u32;
        if unsafe {
            SetupDiGetDeviceInstanceIdW(
                dev_info,
                &dev_data,
                id_buf.as_mut_ptr(),
                id_buf.len() as u32,
                &mut req,
            )
        } == 0
        {
            continue;
        }
        let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
        let upper = String::from_utf16_lossy(&id_buf[..end]).to_ascii_uppercase();
        if !upper.starts_with("BTHENUM\\") {
            continue;
        }
        let Some(cid) = read_prop_guid(dev_info, &dev_data, &DEVPKEY_Device_ContainerId) else {
            continue;
        };
        let entry = groups.entry(cid).or_default();
        if let Some(conn) = read_prop_u8(dev_info, &dev_data, &DEVPKEY_DEVICE_IS_CONNECTED)
            && conn != 0
        {
            entry.connected = true;
            if entry.addr.is_none() {
                entry.addr = classic_address(&upper);
            }
        }
        if entry.cod.is_none()
            && let Some(cod) =
                read_prop_u32(dev_info, &dev_data, &DEVPKEY_BLUETOOTH_CLASS_OF_DEVICE)
            && cod != 0
        {
            entry.cod = Some(cod);
        }
        if let Some(name) = read_prop_string(dev_info, &dev_data, &DEVPKEY_Device_FriendlyName)
            .or_else(|| read_prop_string(dev_info, &dev_data, &DEVPKEY_Device_DeviceDesc))
            && !is_noise_name(&name)
        {
            if upper.starts_with("BTHENUM\\DEV_") {
                entry.primary = Some(name);
            } else if entry.fallback.is_none() {
                entry.fallback = Some(name);
            }
        }
    }
    unsafe {
        SetupDiDestroyDeviceInfoList(dev_info);
    }
    groups
        .into_iter()
        .filter_map(|(container_id, c)| {
            if !c.connected {
                return None;
            }
            let addr = c.addr?;
            let name = c.primary.or(c.fallback)?;
            Some(ConnectedBtDevice {
                container_id,
                name,
                addr,
                cod: c.cod,
            })
        })
        .collect()
}

fn match_bt_device_addr(
    devices: &[ConnectedBtDevice],
    container_id: Option<&str>,
    device_id: &str,
    device_name: &str,
) -> Option<u64> {
    if let Some(cid) = container_id
        .filter(|s| !s.is_empty())
        .or_else(|| device_id.strip_prefix("bt:"))
        && let Some(dev) = devices
            .iter()
            .find(|d| d.container_id.eq_ignore_ascii_case(cid))
    {
        return Some(dev.addr);
    }
    if let Some(suffix) = device_id.rsplit(':').next()
        && let Some(addr) = parse_bt_addr_hex(suffix)
    {
        return Some(addr);
    }
    devices
        .iter()
        .find(|d| d.name.eq_ignore_ascii_case(device_name))
        .map(|d| d.addr)
}

/// Disconnect a Bluetooth Classic device matched by container ID, BatTray device ID, or raw name.
pub fn disconnect_bt_by_id_or_name(
    container_id: Option<&str>,
    device_id: &str,
    device_name: &str,
) -> bool {
    if let Some(suffix) = device_id.rsplit(':').next()
        && let Some(addr) = parse_bt_addr_hex(suffix)
        && disconnect_bt_device(addr)
    {
        return true;
    }
    let devices = connected_bt_classic_devices();
    let Some(addr) = match_bt_device_addr(&devices, container_id, device_id, device_name) else {
        return false;
    };
    disconnect_bt_device(addr)
}

/// Return `(name, addr)` for all currently connected Bluetooth Classic gamepads.
pub fn connected_bt_gamepad_addresses() -> Vec<(String, u64)> {
    connected_bt_classic_devices()
        .into_iter()
        .filter(|d| classify_bt_device(&d.name, d.cod, false) == DeviceKind::Gamepad)
        .map(|d| (d.name, d.addr))
        .collect()
}

fn sample_gamepad_fingerprint() -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325u64;
    let mut mix = |v: u64| {
        hash ^= v;
        hash = hash.wrapping_mul(0x0100_0000_01B3);
    };
    for slot in 0..4u32 {
        let mut st: XINPUT_STATE = unsafe { zeroed() };
        if unsafe { XInputGetState(slot, &mut st) } == 0 {
            mix(u64::from(slot) << 32 | u64::from(st.dwPacketNumber));
        }
    }
    for joy_id in 0..16u32 {
        let mut ji: JoyInfoEx = unsafe { zeroed() };
        ji.dw_size = size_of::<JoyInfoEx>() as u32;
        ji.dw_flags = 0xFF;
        if unsafe { joyGetPosEx(joy_id, &mut ji) } == 0 {
            mix(u64::from(joy_id));
            mix(u64::from(ji.dw_xpos) | (u64::from(ji.dw_ypos) << 32));
            mix(u64::from(ji.dw_buttons) | (u64::from(ji.dw_pov) << 32));
        }
    }
    hash
}

const GAMEPAD_IDLE_SAMPLE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// Tracks gamepad input activity so idle Bluetooth controllers can be disconnected to save battery.
pub struct BtGamepadIdleTracker {
    last_fingerprint: Option<u64>,
    last_activity: Instant,
    last_sample: Option<Instant>,
    last_disconnect: Option<Instant>,
}

impl Default for BtGamepadIdleTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl BtGamepadIdleTracker {
    pub fn new() -> Self {
        Self {
            last_fingerprint: None,
            last_activity: Instant::now(),
            last_sample: None,
            last_disconnect: None,
        }
    }

    pub fn tick(&mut self, idle_mins: u8, has_bt_gamepad: bool) -> bool {
        self.tick_at(
            idle_mins,
            has_bt_gamepad,
            sample_gamepad_fingerprint,
            Instant::now(),
        )
    }

    fn tick_at(
        &mut self,
        idle_mins: u8,
        has_bt_gamepad: bool,
        sample: impl FnOnce() -> u64,
        now: Instant,
    ) -> bool {
        if idle_mins == 0 || !has_bt_gamepad {
            self.last_sample = None;
            self.last_fingerprint = None;
            return false;
        }
        if self
            .last_sample
            .is_some_and(|last| now.saturating_duration_since(last) < GAMEPAD_IDLE_SAMPLE_INTERVAL)
        {
            return false;
        }
        self.last_sample = Some(now);
        let fingerprint = sample();
        if self.last_fingerprint != Some(fingerprint) {
            self.last_fingerprint = Some(fingerprint);
            self.last_activity = now;
            return false;
        }
        if let Some(last) = self.last_disconnect
            && now.saturating_duration_since(last) < std::time::Duration::from_secs(120)
        {
            return false;
        }
        let limit = std::time::Duration::from_secs(u64::from(idle_mins) * 60);
        if now.saturating_duration_since(self.last_activity) >= limit {
            self.last_disconnect = Some(now);
            self.last_activity = now;
            return true;
        }
        false
    }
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

    #[test]
    fn aula_sc900_pro_is_a_mouse_even_without_bluetooth_class() {
        for name in ["SC900PRO", "AULA SC900 Pro"] {
            assert_eq!(classify_bt_device(name, None, false), DeviceKind::Mouse);
        }
    }

    #[test]
    fn parses_bt_addr_and_tracks_gamepad_idle() {
        assert_eq!(parse_bt_addr_hex("AABBCCDDEEFF"), Some(0xAABB_CCDD_EEFF));
        assert_eq!(
            parse_bt_addr_hex("AA:BB:CC:DD:EE:FF"),
            Some(0xAABB_CCDD_EEFF)
        );
        assert_eq!(parse_bt_addr_hex("000000000000"), None);
        assert_eq!(parse_bt_addr_hex("short"), None);

        let devices = vec![
            ConnectedBtDevice {
                container_id: "{11111111-2222-3333-4444-555555555555}".into(),
                name: "WH-1000XM5".into(),
                addr: 0x0011_2233_4455,
                cod: None,
            },
            ConnectedBtDevice {
                container_id: "{aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee}".into(),
                name: "DualSense Wireless Controller".into(),
                addr: 0xAABB_CCDD_EEFF,
                cod: None,
            },
        ];
        // Container ID match wins even after physical ID rewrite (`hid:...`) and rename.
        assert_eq!(
            match_bt_device_addr(
                &devices,
                Some("{11111111-2222-3333-4444-555555555555}"),
                "hid:0123456789abcdef",
                "My Renamed Headphones"
            ),
            Some(0x0011_2233_4455)
        );
        // Legacy `bt:` prefix match also works without explicit container_id.
        assert_eq!(
            match_bt_device_addr(
                &devices,
                None,
                "bt:{11111111-2222-3333-4444-555555555555}",
                "My Renamed Headphones"
            ),
            Some(0x0011_2233_4455)
        );
        // 12-hex MAC suffix extraction works for vendor IDs.
        assert_eq!(
            match_bt_device_addr(&devices, None, "sony:DEADBEEFCAFE", "Unknown"),
            Some(0xDEAD_BEEF_CAFE)
        );
        // Case-insensitive name fallback when ID doesn't match.
        assert_eq!(
            match_bt_device_addr(&devices, None, "hid:1234", "dualsense wireless controller"),
            Some(0xAABB_CCDD_EEFF)
        );
        // No match returns None.
        assert_eq!(
            match_bt_device_addr(&devices, None, "hid:9999", "Other"),
            None
        );

        let mut trk = BtGamepadIdleTracker::new();
        let t0 = Instant::now();
        assert!(!trk.tick_at(15, false, || 1, t0));
        assert!(!trk.tick_at(15, true, || 1, t0 + std::time::Duration::from_secs(600)));
        // Input change resets idle timer
        assert!(!trk.tick_at(15, true, || 2, t0 + std::time::Duration::from_secs(890)));
        assert!(!trk.tick_at(15, true, || 2, t0 + std::time::Duration::from_secs(1500)));
        // Triggers once 15 full minutes pass with unchanged input
        assert!(trk.tick_at(15, true, || 2, t0 + std::time::Duration::from_secs(1795)));
        // Cooldown prevents repeated fire
        assert!(!trk.tick_at(15, true, || 2, t0 + std::time::Duration::from_secs(1810)));
    }

    #[test]
    fn idle_timer_starts_fresh_after_reenabling_with_unchanged_input() {
        let mut tracker = BtGamepadIdleTracker::new();
        let start = Instant::now();
        let at = |secs| start + std::time::Duration::from_secs(secs);
        assert!(!tracker.tick_at(15, true, || 42, start));
        assert!(!tracker.tick_at(0, true, || panic!("disabled"), at(2)));
        assert!(!tracker.tick_at(15, true, || 42, at(1000)));
        assert!(!tracker.tick_at(15, true, || 42, at(1895)));
        assert!(tracker.tick_at(15, true, || 42, at(1900)));
        assert!(!tracker.tick_at(15, false, || panic!("disconnected"), at(2000)));
        assert!(!tracker.tick_at(15, true, || 42, at(3000)));
    }
}
