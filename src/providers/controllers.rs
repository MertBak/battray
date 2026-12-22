use std::collections::HashSet;
use std::mem::zeroed;
use std::time::Instant;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::UI::Input::XboxController::{
    BATTERY_DEVTYPE_GAMEPAD, BATTERY_LEVEL_EMPTY, BATTERY_LEVEL_FULL, BATTERY_LEVEL_LOW,
    BATTERY_LEVEL_MEDIUM, BATTERY_TYPE_ALKALINE, BATTERY_TYPE_NIMH, XINPUT_BATTERY_INFORMATION,
    XInputGetBatteryInformation,
};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const NINTENDO_VID: u16 = 0x057E;
const SWITCH_PRO_PID: u16 = 0x2009;

fn is_switch_pro(dev: &HidDeviceEntry) -> bool {
    dev.vid == NINTENDO_VID && dev.pid == SWITCH_PRO_PID
}

pub(super) fn is_gamepad(dev: &HidDeviceEntry) -> bool {
    matches!((dev.usage_page, dev.usage), (1, 4 | 5))
        || is_switch_pro(dev)
        || super::sony::controller_name(dev).is_some()
        || super::vendor_gamepads::supports(dev)
        || super::oem::gamesir_model(dev).is_some()
}

fn map_xinput_battery_level(battery_type: u8, battery_level: u8) -> Option<u8> {
    if battery_type != BATTERY_TYPE_ALKALINE && battery_type != BATTERY_TYPE_NIMH {
        return None;
    }
    let pct = match battery_level {
        BATTERY_LEVEL_EMPTY => 5,
        BATTERY_LEVEL_LOW => 25,
        BATTERY_LEVEL_MEDIUM => 65,
        BATTERY_LEVEL_FULL => 100,
        _ => return None,
    };
    Some(pct)
}

fn poll_xinput_controllers() -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    for user_idx in 0u32..4 {
        let mut info: XINPUT_BATTERY_INFORMATION = unsafe { zeroed() };
        let rc =
            unsafe { XInputGetBatteryInformation(user_idx, BATTERY_DEVTYPE_GAMEPAD, &mut info) };
        if rc != ERROR_SUCCESS {
            continue;
        }
        let Some(pct) = map_xinput_battery_level(info.BatteryType, info.BatteryLevel) else {
            continue;
        };
        let name = if user_idx == 0 {
            "Xbox Wireless Controller".to_string()
        } else {
            format!("Xbox Wireless Controller #{}", user_idx + 1)
        };
        out.push(DeviceBattery {
            id: format!("xinput:{}", user_idx),
            name,
            kind: DeviceKind::Gamepad,
            connection: ConnectionType::Wireless24G,
            percent: Some(pct),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        });
    }
    out
}

fn parse_switch_pro_packet(resp: &[u8]) -> Option<(Option<u8>, ChargeStatus)> {
    if resp.len() < 3 || (resp[0] != 0x30 && resp[0] != 0x21) {
        return None;
    }
    let nibble = (resp[2] >> 4) & 0x0F;
    let charging = (nibble & 0x01) != 0;
    let step = nibble & 0x0E;
    let pct = match step {
        8 => 100,
        6 => 70,
        4 => 35,
        2 => 10,
        0 => 0,
        _ => return None,
    };
    let status = if charging {
        if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Charging
        }
    } else {
        ChargeStatus::Discharging
    };
    Some((Some(pct), status))
}

fn poll_switch_pro(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen_paths = HashSet::new();

    for dev in hid_devices {
        if !is_switch_pro(dev) || dev.input_len < 3 {
            continue;
        }
        let path_lower = dev.path_str.to_ascii_lowercase();
        let is_bt = path_lower.contains("bth") || path_lower.contains("00001124");
        let id_key = if is_bt {
            "nintendo:2009:bt"
        } else {
            "nintendo:2009:usb"
        };
        if seen_paths.contains(dev.physical_key()) {
            continue;
        }

        let Some(handle) = HidHandle::open_read(&dev.path, true) else {
            continue;
        };
        handle.flush_queue();

        let mut buf = vec![0u8; dev.input_len as usize];
        let mut reading = None;
        for _ in 0..4 {
            let Some(n) = handle.read_overlapped(&mut buf, 220) else {
                break;
            };
            if let Some(parsed) = parse_switch_pro_packet(&buf[..n]) {
                reading = Some(parsed);
                break;
            }
        }
        let Some((percent, status)) = reading else {
            continue;
        };

        seen_paths.insert(dev.physical_key());
        let name = if !dev.product.is_empty() {
            dev.product.clone()
        } else {
            "Nintendo Switch Pro Controller".to_string()
        };
        out.push(DeviceBattery {
            id: dev.stable_id(id_key.to_string()),
            name,
            kind: DeviceKind::Gamepad,
            connection: if is_bt {
                ConnectionType::Bluetooth
            } else {
                ConnectionType::Usb
            },
            percent,
            status,
            container_id: dev.container_id.clone(),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        });
    }

    out
}

pub fn poll_controllers(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = poll_switch_pro(hid_devices);
    out.extend(poll_xinput_controllers());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_xinput_alkaline_and_nimh_levels() {
        assert_eq!(
            map_xinput_battery_level(BATTERY_TYPE_ALKALINE, BATTERY_LEVEL_FULL),
            Some(100)
        );
        assert_eq!(
            map_xinput_battery_level(BATTERY_TYPE_NIMH, BATTERY_LEVEL_MEDIUM),
            Some(65)
        );
        assert_eq!(
            map_xinput_battery_level(BATTERY_TYPE_ALKALINE, BATTERY_LEVEL_LOW),
            Some(25)
        );
        assert_eq!(map_xinput_battery_level(0, BATTERY_LEVEL_FULL), None);
    }

    #[test]
    fn parses_switch_pro_report_0x30() {
        // High nibble 0x6 -> 70%, discharging
        let pkt = [0x30, 0x00, 0x60];
        assert_eq!(
            parse_switch_pro_packet(&pkt),
            Some((Some(70), ChargeStatus::Discharging))
        );

        // High nibble 0x5 -> step 4 (35%) + charging bit 1
        let chg = [0x30, 0x00, 0x50];
        assert_eq!(
            parse_switch_pro_packet(&chg),
            Some((Some(35), ChargeStatus::Charging))
        );
    }
}
