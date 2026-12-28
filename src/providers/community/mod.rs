use std::collections::HashSet;

use crate::hid_util::HidDeviceEntry;
use crate::model::DeviceBattery;

mod headsets;
mod keyboards;
mod mice;

const VID_ENDGAME_GEAR: u16 = 0x3367;
const VID_FINALMOUSE: u16 = 0x361D;
const VID_YICHIP_AKKO: u16 = 0x3151;
const VID_KEYCHRON: u16 = 0x3434;
const VID_APPLE_USB: u16 = 0x05AC;
const VID_APPLE_BT: u16 = 0x004C;
const VID_NUPHY: u16 = 0x19F5;
const VID_HARMAN: u16 = 0x0ECB;
const VID_VGN: u16 = 0x391D;
const VID_LOGITECH_ASTRO: u16 = 0x046D;
const VID_JABRA: u16 = 0x0B0E;
const VID_ALIENWARE: u16 = 0x413C;

pub fn poll_community(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let jbl_810_receivers = hid_devices
        .iter()
        .filter(|e| e.vid == VID_HARMAN && e.pid == 0x2069)
        .map(HidDeviceEntry::physical_key)
        .collect::<HashSet<_>>()
        .len();
    let jbl_810_usb_present = hid_devices
        .iter()
        .any(|e| e.vid == VID_HARMAN && e.pid == 0x206A);

    for entry in hid_devices {
        if super::oem::claims_collection(entry) || super::sonix::matches(entry) {
            continue;
        }
        if seen.contains(entry.physical_key()) {
            continue;
        }
        let dev = match entry.vid {
            VID_ENDGAME_GEAR if matches!(entry.usage_page, 0xFF01 | 0xFF02) => {
                mice::poll_endgame_gear(entry)
            }
            VID_FINALMOUSE if entry.usage_page == 0xFF00 && entry.usage == 0x0001 => {
                mice::poll_finalmouse(entry)
            }
            VID_YICHIP_AKKO if entry.usage_page == 0xFFFF => {
                if matches!(entry.pid, 0x5007 | 0x402D)
                    || entry.product.to_ascii_lowercase().contains("ajazz 2.4g 8k")
                {
                    mice::poll_ajazz_8k_receiver(entry)
                } else {
                    keyboards::poll_yichip_3151(entry)
                }
            }
            VID_KEYCHRON => match mice::keychron_8k_connection(entry.pid) {
                Some(connection) if mice::is_keychron_8k_collection(entry) => {
                    mice::poll_keychron_mouse(entry, Some(connection))
                }
                Some(_) => None,
                None if entry.usage_page >= 0xFF00 => {
                    if mice::is_keychron_mouse_name(&entry.product) {
                        mice::poll_keychron_mouse(entry, None)
                    } else {
                        keyboards::poll_keychron_kb(entry)
                    }
                }
                None => None,
            },
            VID_APPLE_USB | VID_APPLE_BT
                if entry.usage_page >= 0xFF00 || entry.feature_len >= 2 =>
            {
                keyboards::poll_apple_magic(entry)
            }
            VID_NUPHY if entry.usage_page >= 0xFF00 => keyboards::poll_nuphy(entry),
            VID_HARMAN => {
                headsets::poll_jbl_quantum(entry, jbl_810_receivers == 1 && jbl_810_usb_present)
            }
            VID_VGN => mice::poll_vgn_dragonfly_turbo(entry),
            VID_LOGITECH_ASTRO => headsets::poll_astro_a50_x(entry),
            VID_JABRA => headsets::poll_jabra_gn(entry),
            VID_ALIENWARE => headsets::poll_alienware_aw920h(entry),
            _ => None,
        };
        if let Some(d) = dev {
            seen.insert(entry.physical_key());
            out.push(d);
        }
    }

    out
}
