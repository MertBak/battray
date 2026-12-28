use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::core::GUID;

use crate::model::{BatteryParts, ChargeStatus};

const APPLE_COMPANY_ID: u16 = 0x004C;
const MIN_RSSI_DBM: i16 = -80;

const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
const IID_IAGILE_OBJECT: GUID = GUID::from_u128(0x94EA2B94_E9CC_49E0_C0FF_EE64CA8F5B90);
const IID_WATCHER: GUID = GUID::from_u128(0xA6AC336F_F3D3_4297_8D6C_C81EA6623F40);
const IID_RECEIVED_HANDLER: GUID = GUID::from_u128(0x90EB4ECA_D465_5EA0_A61C_033C8C5ECEF2);
const IID_BUFFER_BYTE_ACCESS: GUID = GUID::from_u128(0x905A0FEF_BC53_11DF_8C49_001E4FC686DA);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AppleBleReading {
    pub model_id: u16,
    pub rssi: i16,
    pub percent: u8,
    pub status: ChargeStatus,
    pub parts: Option<BatteryParts>,
}

pub(super) fn is_apple_audio_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.contains("airpods") || lower.contains("beats") || lower.contains("powerbeats")
}

fn is_single_battery_model(model_id: u16) -> bool {
    matches!(
        model_id,
        0x0A20 // AirPods Max (Lightning)
            | 0x1F20 // AirPods Max (USB-C)
            | 0x0320 // Powerbeats3
            | 0x0520 // BeatsX
            | 0x0620 // Beats Solo3
            | 0x0920 // Beats Studio3
            | 0x0C20 // Beats Solo Pro
            | 0x1020 // Beats Flex
            | 0x1720 // Beats Studio Pro
            | 0x2620 // Beats Solo 4
    )
}

fn is_earbuds_model(model_id: u16) -> bool {
    matches!(
        model_id,
        0x0220 // AirPods 1
            | 0x0F20 // AirPods 2
            | 0x1320 // AirPods 3
            | 0x1920 // AirPods 4
            | 0x1B20 // AirPods 4 (ANC)
            | 0x0E20 // AirPods Pro 1
            | 0x1420 // AirPods Pro 2 (Lightning)
            | 0x2420 // AirPods Pro 2 (USB-C)
            | 0x0B20 // Powerbeats Pro
            | 0x1120 // Beats Studio Buds
            | 0x1220 // Beats Fit Pro
            | 0x1620 // Beats Studio Buds +
            | 0x2520 // Beats Solo Buds
            | 0x1D20 // Powerbeats Pro 2
    )
}

fn is_beats_model(model_id: u16) -> bool {
    matches!(
        model_id,
        0x0320
            | 0x0520
            | 0x0620
            | 0x0920
            | 0x0B20
            | 0x0C20
            | 0x1020
            | 0x1120
            | 0x1220
            | 0x1620
            | 0x1720
            | 0x1D20
            | 0x2520
            | 0x2620
    )
}

fn is_airpods_pro_model(model_id: u16) -> bool {
    matches!(model_id, 0x0E20 | 0x1420 | 0x2420)
}

fn is_airpods_max_model(model_id: u16) -> bool {
    matches!(model_id, 0x0A20 | 0x1F20)
}

fn decode_nibble(raw: u8, charging: bool) -> Option<(u8, bool)> {
    (raw <= 10).then_some((raw * 10, charging))
}

fn charge_status(percent: u8, charging: bool) -> ChargeStatus {
    match (charging, percent) {
        (false, _) => ChargeStatus::Discharging,
        (true, 100) => ChargeStatus::Full,
        (true, _) => ChargeStatus::Charging,
    }
}

/// Parse an Apple Continuity Proximity Pairing (type `0x07`) BLE manufacturer payload.
pub(super) fn parse_continuity_proximity(data: &[u8], rssi: i16) -> Option<AppleBleReading> {
    if data.len() < 27 || data[0] != 0x07 || data[1] < 0x19 {
        return None;
    }
    let model_id = u16::from_be_bytes([data[3], data[4]]);
    let single = is_single_battery_model(model_id);
    if !single && !is_earbuds_model(model_id) {
        return None;
    }

    let chg = data[7] >> 4;
    if single {
        let (percent, charging) = decode_nibble(data[6] & 0x0F, (chg & 0x01) != 0)
            .or_else(|| decode_nibble(data[6] >> 4, (chg & 0x02) != 0))?;
        return Some(AppleBleReading {
            model_id,
            rssi,
            percent,
            status: charge_status(percent, charging),
            parts: None,
        });
    }

    let left_broadcasting = (data[5] & 0x20) != 0;
    let (left_raw, right_raw) = if left_broadcasting {
        (data[6] & 0x0F, data[6] >> 4)
    } else {
        (data[6] >> 4, data[6] & 0x0F)
    };
    let (left_chg, right_chg) = if left_broadcasting {
        ((chg & 0x01) != 0, (chg & 0x02) != 0)
    } else {
        ((chg & 0x02) != 0, (chg & 0x01) != 0)
    };
    let case_raw = data[7] & 0x0F;
    let case_chg = (chg & 0x04) != 0;

    let parts = BatteryParts {
        left: decode_nibble(left_raw, left_chg),
        right: decode_nibble(right_raw, right_chg),
        case: decode_nibble(case_raw, case_chg),
    };
    let (percent, charging) = parts.lowest_earbud().or(parts.case)?;
    Some(AppleBleReading {
        model_id,
        rssi,
        percent,
        status: charge_status(percent, charging),
        parts: Some(parts),
    })
}

fn select_best_reading(
    readings: &[AppleBleReading],
    device_name: &str,
) -> Option<(u8, ChargeStatus, Option<BatteryParts>)> {
    let lower = device_name.trim().to_ascii_lowercase();
    let want_max = lower.contains("max");
    let want_beats = lower.contains("beats") || lower.contains("powerbeats");
    let want_pro = !want_beats && lower.contains("pro");

    let best = readings
        .iter()
        .filter(|r| r.rssi >= MIN_RSSI_DBM)
        .filter(|r| {
            if want_max {
                is_airpods_max_model(r.model_id)
            } else if want_beats {
                is_beats_model(r.model_id)
            } else if want_pro {
                is_airpods_pro_model(r.model_id)
            } else {
                !is_beats_model(r.model_id)
            }
        })
        .max_by_key(|r| r.rssi)?;
    Some((best.percent, best.status, best.parts))
}

#[repr(C)]
struct ComObject {
    lp_vtbl: *const c_void,
}

unsafe fn vtbl_fn<F: Copy>(obj: *mut ComObject, slot: usize) -> F {
    let vtbl = unsafe { (*obj).lp_vtbl as *const *const c_void };
    let ptr = unsafe { *vtbl.add(slot) };
    unsafe { std::mem::transmute_copy(&ptr) }
}

unsafe fn com_release(obj: *mut ComObject) {
    if !obj.is_null() {
        let release: extern "system" fn(*mut ComObject) -> u32 = unsafe { vtbl_fn(obj, 2) };
        release(obj);
    }
}

unsafe fn com_qi(obj: *mut ComObject, iid: &GUID) -> *mut ComObject {
    let qi: extern "system" fn(*mut ComObject, *const GUID, *mut *mut c_void) -> i32 =
        unsafe { vtbl_fn(obj, 0) };
    let mut out: *mut c_void = null_mut();
    if qi(obj, iid, &mut out) >= 0 {
        out as *mut ComObject
    } else {
        null_mut()
    }
}

#[repr(C)]
struct HandlerVtbl {
    query_interface:
        unsafe extern "system" fn(*mut ReceivedHandler, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut ReceivedHandler) -> u32,
    release: unsafe extern "system" fn(*mut ReceivedHandler) -> u32,
    invoke: unsafe extern "system" fn(*mut ReceivedHandler, *mut ComObject, *mut ComObject) -> i32,
}

#[repr(C)]
struct ReceivedHandler {
    vtbl: *const HandlerVtbl,
    refs: AtomicU32,
    results: Arc<Mutex<Vec<AppleBleReading>>>,
}

const HANDLER_VTBL: HandlerVtbl = HandlerVtbl {
    query_interface: handler_qi,
    add_ref: handler_add_ref,
    release: handler_release,
    invoke: handler_invoke,
};

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

unsafe extern "system" fn handler_qi(
    this: *mut ReceivedHandler,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() || iid.is_null() {
        return -2147467261; // E_POINTER
    }
    let id = unsafe { &*iid };
    if guid_eq(id, &IID_IUNKNOWN)
        || guid_eq(id, &IID_RECEIVED_HANDLER)
        || guid_eq(id, &IID_IAGILE_OBJECT)
    {
        unsafe {
            *out = this as *mut c_void;
            handler_add_ref(this);
        }
        0 // S_OK
    } else {
        unsafe { *out = null_mut() };
        -2147467262 // E_NOINTERFACE
    }
}

unsafe extern "system" fn handler_add_ref(this: *mut ReceivedHandler) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn handler_release(this: *mut ReceivedHandler) -> u32 {
    let prev = unsafe { (*this).refs.fetch_sub(1, Ordering::Release) };
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        unsafe {
            drop(Box::from_raw(this));
        }
    }
    prev - 1
}

unsafe extern "system" fn handler_invoke(
    this: *mut ReceivedHandler,
    _sender: *mut ComObject,
    args: *mut ComObject,
) -> i32 {
    if args.is_null() {
        return 0;
    }
    let get_rssi: extern "system" fn(*mut ComObject, *mut i16) -> i32 = unsafe { vtbl_fn(args, 6) };
    let mut rssi = i16::MIN;
    if get_rssi(args, &mut rssi) < 0 || rssi < MIN_RSSI_DBM {
        return 0;
    }

    let get_adv: extern "system" fn(*mut ComObject, *mut *mut ComObject) -> i32 =
        unsafe { vtbl_fn(args, 10) };
    let mut adv: *mut ComObject = null_mut();
    if get_adv(args, &mut adv) < 0 || adv.is_null() {
        return 0;
    }

    let get_mfg: extern "system" fn(*mut ComObject, u16, *mut *mut ComObject) -> i32 =
        unsafe { vtbl_fn(adv, 13) };
    let mut list: *mut ComObject = null_mut();
    let hr = get_mfg(adv, APPLE_COMPANY_ID, &mut list);
    unsafe { com_release(adv) };
    if hr < 0 || list.is_null() {
        return 0;
    }

    let get_size: extern "system" fn(*mut ComObject, *mut u32) -> i32 = unsafe { vtbl_fn(list, 7) };
    let get_at: extern "system" fn(*mut ComObject, u32, *mut *mut ComObject) -> i32 =
        unsafe { vtbl_fn(list, 6) };
    let mut count = 0u32;
    if get_size(list, &mut count) >= 0 {
        for i in 0..count.min(16) {
            let mut item: *mut ComObject = null_mut();
            if get_at(list, i, &mut item) < 0 || item.is_null() {
                continue;
            }
            let get_data: extern "system" fn(*mut ComObject, *mut *mut ComObject) -> i32 =
                unsafe { vtbl_fn(item, 8) };
            let mut buffer: *mut ComObject = null_mut();
            if get_data(item, &mut buffer) >= 0 && !buffer.is_null() {
                let get_len: extern "system" fn(*mut ComObject, *mut u32) -> i32 =
                    unsafe { vtbl_fn(buffer, 7) };
                let mut len = 0u32;
                if get_len(buffer, &mut len) >= 0 && (27..=256).contains(&len) {
                    let access = unsafe { com_qi(buffer, &IID_BUFFER_BYTE_ACCESS) };
                    if !access.is_null() {
                        let get_ptr: extern "system" fn(*mut ComObject, *mut *mut u8) -> i32 =
                            unsafe { vtbl_fn(access, 3) };
                        let mut ptr: *mut u8 = null_mut();
                        if get_ptr(access, &mut ptr) >= 0 && !ptr.is_null() {
                            let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
                            if let Some(reading) = parse_continuity_proximity(bytes, rssi)
                                && let Ok(mut guard) = unsafe { (*this).results.lock() }
                            {
                                guard.push(reading);
                            }
                        }
                        unsafe { com_release(access) };
                    }
                }
                unsafe { com_release(buffer) };
            }
            unsafe { com_release(item) };
        }
    }
    unsafe { com_release(list) };
    0
}

type RoInitFn = unsafe extern "system" fn(i32) -> i32;
type RoUninitFn = unsafe extern "system" fn();
type CreateStrRefFn =
    unsafe extern "system" fn(*const u16, u32, *mut [u64; 3], *mut *mut c_void) -> i32;
type RoActivateFn = unsafe extern "system" fn(*mut c_void, *mut *mut ComObject) -> i32;

struct CombaseApi {
    ro_init: RoInitFn,
    ro_uninit: RoUninitFn,
    create_str_ref: CreateStrRefFn,
    ro_activate: RoActivateFn,
}

static COMBASE_MOD: AtomicIsize = AtomicIsize::new(0);

fn load_combase() -> Option<CombaseApi> {
    unsafe {
        let mut hmod = COMBASE_MOD.load(Ordering::Relaxed) as *mut c_void;
        if hmod.is_null() {
            let name: Vec<u16> = "combase.dll\0".encode_utf16().collect();
            hmod = LoadLibraryW(name.as_ptr());
            if hmod.is_null() {
                return None;
            }
            COMBASE_MOD.store(hmod as isize, Ordering::Relaxed);
        }
        let ro_init = GetProcAddress(hmod, c"RoInitialize".as_ptr().cast())?;
        let ro_uninit = GetProcAddress(hmod, c"RoUninitialize".as_ptr().cast())?;
        let create_str_ref = GetProcAddress(hmod, c"WindowsCreateStringReference".as_ptr().cast())?;
        let ro_activate = GetProcAddress(hmod, c"RoActivateInstance".as_ptr().cast())?;
        Some(CombaseApi {
            ro_init: transmute::<unsafe extern "system" fn() -> isize, RoInitFn>(ro_init),
            ro_uninit: transmute::<unsafe extern "system" fn() -> isize, RoUninitFn>(ro_uninit),
            create_str_ref: transmute::<unsafe extern "system" fn() -> isize, CreateStrRefFn>(
                create_str_ref,
            ),
            ro_activate: transmute::<unsafe extern "system" fn() -> isize, RoActivateFn>(
                ro_activate,
            ),
        })
    }
}

fn scan_apple_ble_once() -> Vec<AppleBleReading> {
    let Some(api) = load_combase() else {
        return Vec::new();
    };
    let results = Arc::new(Mutex::new(Vec::<AppleBleReading>::new()));
    unsafe {
        let init_hr = (api.ro_init)(1); // RO_INIT_MULTITHREADED
        let should_uninit = init_hr >= 0;
        // RPC_E_CHANGED_MODE (0x80010106) means the thread is already initialized in STA.
        if init_hr < 0 && init_hr != -2147417850 {
            return Vec::new();
        }

        let class_name: Vec<u16> =
            "Windows.Devices.Bluetooth.Advertisement.BluetoothLEAdvertisementWatcher\0"
                .encode_utf16()
                .collect();
        let mut hstring_header = [0u64; 3];
        let mut hstring: *mut c_void = null_mut();
        let hr = (api.create_str_ref)(
            class_name.as_ptr(),
            (class_name.len() - 1) as u32,
            &mut hstring_header,
            &mut hstring,
        );
        if hr < 0 || hstring.is_null() {
            if should_uninit {
                (api.ro_uninit)();
            }
            return Vec::new();
        }

        let mut inspectable: *mut ComObject = null_mut();
        let act_hr = (api.ro_activate)(hstring, &mut inspectable);
        if act_hr < 0 || inspectable.is_null() {
            if should_uninit {
                (api.ro_uninit)();
            }
            return Vec::new();
        }

        let watcher = com_qi(inspectable, &IID_WATCHER);
        com_release(inspectable);
        if watcher.is_null() {
            if should_uninit {
                (api.ro_uninit)();
            }
            return Vec::new();
        }

        let put_mode: extern "system" fn(*mut ComObject, i32) -> i32 = vtbl_fn(watcher, 12);
        let _ = put_mode(watcher, 0); // BluetoothLEScanningMode::Passive

        let handler = Box::into_raw(Box::new(ReceivedHandler {
            vtbl: &HANDLER_VTBL,
            refs: AtomicU32::new(1),
            results: Arc::clone(&results),
        }));

        let add_received: extern "system" fn(
            *mut ComObject,
            *mut ReceivedHandler,
            *mut i64,
        ) -> i32 = vtbl_fn(watcher, 19);
        let remove_received: extern "system" fn(*mut ComObject, i64) -> i32 = vtbl_fn(watcher, 20);
        let start: extern "system" fn(*mut ComObject) -> i32 = vtbl_fn(watcher, 17);
        let stop: extern "system" fn(*mut ComObject) -> i32 = vtbl_fn(watcher, 18);

        let mut token = 0i64;
        if add_received(watcher, handler, &mut token) >= 0 && start(watcher) >= 0 {
            let start_time = Instant::now();
            let max_wait = Duration::from_millis(2200);
            while start_time.elapsed() < max_wait && !crate::hid_util::poll_stopped() {
                if !crate::hid_util::sleep_for_poll(100) {
                    break;
                }
                if start_time.elapsed() >= Duration::from_millis(600)
                    && results.lock().is_ok_and(|g| !g.is_empty())
                {
                    break;
                }
            }
            let _ = stop(watcher);
            let _ = remove_received(watcher, token);
        } else if token != 0 {
            let _ = remove_received(watcher, token);
        }

        handler_release(handler);
        com_release(watcher);
        if should_uninit {
            (api.ro_uninit)();
        }
    }

    results.lock().map(|g| g.clone()).unwrap_or_default()
}

struct CachedScan {
    checked_at: Instant,
    readings_at: Instant,
    readings: Vec<AppleBleReading>,
}

thread_local! {
    static SCAN_CACHE: RefCell<Option<CachedScan>> = const { RefCell::new(None) };
}

pub(super) fn read(name: &str) -> Option<(u8, ChargeStatus, Option<BatteryParts>)> {
    if !is_apple_audio_name(name) {
        return None;
    }
    let now = Instant::now();
    let readings = SCAN_CACHE.with_borrow_mut(|cache| {
        if let Some(entry) = cache
            .as_ref()
            .filter(|e| now.saturating_duration_since(e.checked_at) < Duration::from_secs(45))
        {
            return entry.readings.clone();
        }
        let fresh = scan_apple_ble_once();
        let after = Instant::now();
        let retained = if fresh.is_empty() {
            cache
                .as_ref()
                .filter(|e| {
                    !e.readings.is_empty()
                        && after.saturating_duration_since(e.readings_at) < Duration::from_secs(600)
                })
                .map(|e| (e.readings_at, e.readings.clone()))
        } else {
            None
        };
        let (readings_at, readings) = retained.unwrap_or((after, fresh));
        *cache = Some(CachedScan {
            checked_at: after,
            readings_at,
            readings: readings.clone(),
        });
        readings
    });
    select_best_reading(&readings, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_frame(model_be: u16, status: u8, batt: u8, case_chg: u8) -> [u8; 27] {
        let mut frame = [0u8; 27];
        frame[0] = 0x07;
        frame[1] = 0x19;
        frame[2] = 0x01;
        let [hi, lo] = model_be.to_be_bytes();
        frame[3] = hi;
        frame[4] = lo;
        frame[5] = status;
        frame[6] = batt;
        frame[7] = case_chg;
        frame
    }

    #[test]
    fn decodes_airpods_pro_normal_and_flipped_nibbles() {
        // Flip bit CLEAR -> low nibble is right (80%), high nibble is left (60%).
        // Charging bits: 0x01 = broadcasting (right), 0x02 = other (left), 0x04 = case.
        let frame = make_frame(0x1420, 0x00, 0x68, 0x77);
        let reading = parse_continuity_proximity(&frame, -55).expect("airpods pro 2");
        assert_eq!(select_best_reading(&[reading], "Beats Studio Pro"), None);
        assert!(select_best_reading(&[reading], "AirPods Pro").is_some());
        assert_eq!(reading.percent, 60);
        assert_eq!(reading.status, ChargeStatus::Charging);
        assert_eq!(
            reading.parts,
            Some(BatteryParts {
                left: Some((60, true)),
                right: Some((80, true)),
                case: Some((70, true)),
            })
        );

        // Flip bit SET (0x20) -> low nibble is left (30%, not charging), high nibble is right (90%, charging).
        // Case unavailable (0x0F).
        let flipped = make_frame(0x2420, 0x20, 0x93, 0x2F);
        let r2 = parse_continuity_proximity(&flipped, -60).expect("flipped pro 2");
        assert_eq!(r2.percent, 30);
        assert_eq!(r2.status, ChargeStatus::Discharging);
        assert_eq!(
            r2.parts,
            Some(BatteryParts {
                left: Some((30, false)),
                right: Some((90, true)),
                case: None,
            })
        );
    }

    #[test]
    fn decodes_single_battery_airpods_max_and_beats_fit_pro() {
        let max_frame = make_frame(0x0A20, 0x00, 0xF8, 0x0F);
        let max_r = parse_continuity_proximity(&max_frame, -50).expect("airpods max");
        assert_eq!(max_r.percent, 80);
        assert_eq!(max_r.status, ChargeStatus::Discharging);
        assert_eq!(max_r.parts, None);

        let full_charging = make_frame(0x1F20, 0x00, 0xFA, 0x1F);
        let full_r = parse_continuity_proximity(&full_charging, -48).expect("airpods max usb-c");
        assert_eq!(full_r.percent, 100);
        assert_eq!(full_r.status, ChargeStatus::Full);

        let beats = make_frame(0x1220, 0x20, 0x54, 0x09);
        let beats_r = parse_continuity_proximity(&beats, -62).expect("beats fit pro");
        assert_eq!(beats_r.percent, 40);
        assert_eq!(
            beats_r.parts,
            Some(BatteryParts {
                left: Some((40, false)),
                right: Some((50, false)),
                case: Some((90, false)),
            })
        );
    }

    #[test]
    fn rejects_invalid_or_unknown_models_and_selects_best_match() {
        assert_eq!(parse_continuity_proximity(&[0x07, 0x19], -50), None);
        assert_eq!(
            parse_continuity_proximity(&make_frame(0xFFFF, 0x00, 0x55, 0x05), -50),
            None
        );

        let pro = parse_continuity_proximity(&make_frame(0x1420, 0x20, 0x87, 0x09), -65).unwrap();
        let beats = parse_continuity_proximity(&make_frame(0x1220, 0x20, 0x44, 0x02), -45).unwrap();
        let weak = parse_continuity_proximity(&make_frame(0x1420, 0x20, 0x22, 0x02), -90).unwrap();

        let pick_pro = select_best_reading(&[pro, beats, weak], "AirPods Pro").unwrap();
        assert_eq!(pick_pro.0, 70);

        let pick_beats = select_best_reading(&[pro, beats], "Beats Fit Pro").unwrap();
        assert_eq!(pick_beats.0, 40);

        assert_eq!(select_best_reading(&[weak], "AirPods Pro"), None);
        assert!(is_apple_audio_name("Mert's AirPods Pro"));
        assert!(is_apple_audio_name("Powerbeats Pro"));
        assert!(!is_apple_audio_name("WH-1000XM5"));
    }
}
