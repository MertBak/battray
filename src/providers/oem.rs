use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

mod waizowl;

type Reading = (Option<u8>, ChargeStatus);

#[derive(Clone, Copy)]
enum Protocol {
    Blk,
    Xiberia,
    XiberiaK05S,
    Rainy75,
    MchoseAx5,
    MchoseV3,
    Aula,
    Sc900Pro,
    OgmProV2,
    DarkProject,
    Maxwell,
    Vaxee,
    MousePix(u8),
    Retro87,
    Darkrim,
    Inphic,
    AttackSharkX11,
    Areson,
    Gamesir,
    Machenike,
    Rapoo,
    Royuan,
    Nzxt,
    PulsarB4,
    PulsarFeinmann,
    PulseExplore,
    HasteOriginal,
    Haste2,
    Dart,
    Bitmouse,
    Fractal,
    Cherry,
    RoccatSyn,
    RoccatKone,
    Raigor,
    AtkNano,
    ZhuAudio,
    CoolerMaster,
    NinjutsoSoraV2,
    NinjutsoFeature06,
}

struct Profile {
    name: &'static str,
    kind: DeviceKind,
    connection: ConnectionType,
    protocol: Protocol,
}

pub(super) fn gamesir_model(dev: &HidDeviceEntry) -> Option<(&'static str, ConnectionType)> {
    match (dev.vid, dev.pid) {
        (0x3537, 0x103E | 0x1050) => {
            Some(("GameSir Wireless Controller", ConnectionType::Wireless24G))
        }
        (0x3537, 0x100E) => Some(("GameSir Super Nova", ConnectionType::Usb)),
        _ => None,
    }
}

fn profile(dev: &HidDeviceEntry) -> Option<Profile> {
    use ConnectionType::{Usb, Wireless24G};
    use DeviceKind::{Gamepad, Headset, Keyboard, Mouse};
    use Protocol::*;

    let (name, kind, connection, protocol) = match (dev.vid, dev.pid) {
        (0x1915, 0x0728) if dev.product.trim().eq_ignore_ascii_case("OGM 8K") => {
            ("Waizowl OGM Pro V2", Mouse, Wireless24G, OgmProV2)
        }
        (0x1915, 0x07A0) if dev.product.trim().eq_ignore_ascii_case("OGM V2") => {
            ("Waizowl OGM Pro V2", Mouse, Usb, OgmProV2)
        }
        (0x1915, 0xAE1C) => ("Ninjutso Sora V2", Mouse, Wireless24G, NinjutsoSoraV2),
        (0x1915, 0xAE11) => ("Ninjutso Sora V2", Mouse, Usb, NinjutsoSoraV2),
        (0x1915, 0xAE8A | 0xAE8C) => ("Ninjutso Sora V2 8K", Mouse, Wireless24G, NinjutsoSoraV2),
        (0x1915, 0xAE12 | 0xAE14 | 0xAE16) => ("Ninjutso Sora V2 8K", Mouse, Usb, NinjutsoSoraV2),
        (0x1915, 0xAC1C | 0xAD8C) => ("Sprime PM1", Mouse, Wireless24G, NinjutsoSoraV2),
        (0x1915, 0xAC11) => ("Sprime PM1", Mouse, Usb, NinjutsoSoraV2),
        (0x093A, 0xEB01) => (
            "Ninjutso Ten / Ten Air",
            Mouse,
            Wireless24G,
            NinjutsoFeature06,
        ),
        (0x093A, 0xE020) => ("Ninjutso Ten / Ten Air", Mouse, Usb, NinjutsoFeature06),
        (0x093A, 0xEB02) => ("Ninjutso Sora V3", Mouse, Wireless24G, NinjutsoFeature06),
        (0x093A, 0xE010) => ("Ninjutso Sora V3", Mouse, Usb, NinjutsoFeature06),
        (0x3837, 0x6009..=0x600A | 0x600D) => ("MCHOSE V9 Turbo", Headset, Wireless24G, Blk),
        (0x291D, 0x385D) => ("MCHOSE Wireless Headset", Headset, Wireless24G, Blk),
        (0x36F9, 0xC001)
            if dev
                .product
                .trim()
                .eq_ignore_ascii_case("XIBERIA K03S Wireless 7.1")
                && crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_00") =>
        {
            ("XIBERIA K03S Wireless 7.1", Headset, Wireless24G, Xiberia)
        }
        (0x36F9, 0xC001)
            if dev.product.trim().eq_ignore_ascii_case("K05S")
                && crate::diagnostics::interface_name(&dev.path_str) == "mi_00&col05" =>
        {
            ("XIBERIA K05S", Headset, Wireless24G, XiberiaK05S)
        }
        (0x320F, 0x5088)
            if dev
                .product
                .trim()
                .eq_ignore_ascii_case("Wireless Gaming Keyboard")
                && crate::diagnostics::interface_name(&dev.path_str) == "mi_02&col04" =>
        {
            ("Wobkey Rainy75", Keyboard, Wireless24G, Rainy75)
        }
        (0x5253, 0x1020)
            if (dev.product.trim().is_empty()
                || dev.product.to_ascii_lowercase().contains("mchose"))
                && crate::diagnostics::interface_name(&dev.path_str) == "mi_02&col02" =>
        {
            ("MCHOSE Wireless Mouse", Mouse, Wireless24G, MchoseAx5)
        }
        (0x3837, 0x1014 | 0x1016 | 0x1018) => {
            ("MCHOSE Wireless Mouse", Mouse, Wireless24G, MchoseV3)
        }
        (0x3837, 0x4026..=0x402A | 0x4030..=0x4038) => ("MCHOSE Mouse", Mouse, Usb, MchoseV3),
        (0x38A6, 0x0001) => ("AULA A7Pro", Headset, Wireless24G, Aula),
        (0x10D6, 0xB011) => ("Dark Project HS5 V2", Headset, Wireless24G, DarkProject),
        (0x3329, 0x4B18 | 0x4B19 | 0x4B28 | 0x4B29)
            if !dev.product.to_ascii_lowercase().ends_with("dongle") =>
        {
            ("Audeze Maxwell Wireless", Headset, Wireless24G, Maxwell)
        }
        (0x3329, 0x4B1A | 0x4B1E) => ("Audeze Maxwell", Headset, Usb, Maxwell),
        (0x0ECB, 0x20D9) => ("AKG N9 Hybrid", Headset, Wireless24G, Maxwell),
        // Several unrelated PixArt mice share these IDs. Only claim the named mouse.
        (0x093A, 0x522C | 0x622C) if dev.product.trim().eq_ignore_ascii_case("SC900PRO") => (
            SC900_NAME,
            Mouse,
            if dev.pid == 0x522C { Wireless24G } else { Usb },
            Sc900Pro,
        ),
        (0x3057, 0x1002 | 0x2001 | 0x2002) => ("VAXEE Wireless Mouse", Mouse, Wireless24G, Vaxee),
        (0x3057, 0x1011 | 0x1013..=0x1015) => ("VAXEE Mouse", Mouse, Usb, Vaxee),
        (0x372E, 0x1026 | 0x1033 | 0x103D | 0x1055) => {
            ("EWEADN Wireless Mouse", Mouse, Wireless24G, MousePix(0))
        }
        (0x372E, 0x1027 | 0x1029 | 0x105E | 0x108D) => ("EWEADN Mouse", Mouse, Usb, MousePix(0)),
        (0x372E, 0x1019) => ("Royal Kludge M3", Mouse, Wireless24G, MousePix(2)),
        (0x372E, 0x102A) => ("Royal Kludge M3", Mouse, Usb, MousePix(2)),
        (0x2DC8, 0x202E) if dev.product.to_ascii_lowercase().contains("retro 87") => {
            ("8BitDo Retro 87", Keyboard, Wireless24G, Retro87)
        }
        (0x2DC8, 0x2028) => ("8BitDo Retro 87", Keyboard, Usb, Retro87),
        (0x3654, 0x6901)
            if crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_03") =>
        {
            ("DARKRIM SHADOW", Mouse, Wireless24G, Darkrim)
        }
        (0x4C4A, 0x4558)
            if crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_03") =>
        {
            (
                "Gamepower Kai Titanium Ultra",
                Headset,
                Wireless24G,
                Darkrim,
            )
        }
        (0x1D57, 0xFA60 | 0xFA55 | 0xFA61)
            if crate::diagnostics::interface_name(&dev.path_str) == "mi_02&col03" =>
        {
            (
                "Attack Shark X11",
                Mouse,
                if dev.pid == 0xFA60 { Wireless24G } else { Usb },
                AttackSharkX11,
            )
        }
        (0x1D57, 0xFA65)
            if crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_02") =>
        {
            ("Inphic IN10 Wireless", Mouse, Wireless24G, Inphic)
        }
        (0x25A7, 0xFA07 | 0xFA08) => ("Redragon Wireless Mouse", Mouse, Wireless24G, Areson),
        (0x3537, _) => {
            let (name, connection) = gamesir_model(dev)?;
            (name, Gamepad, connection, Gamesir)
        }
        (0x248A, 0xFF4C | 0xFF4E) if dev.product.trim().eq_ignore_ascii_case("L7 Mix") => (
            "Machenike L7 Mix",
            Mouse,
            if dev.pid == 0xFF4C { Wireless24G } else { Usb },
            Machenike,
        ),
        (0x24AE, 0x1413) => ("Rapoo VT7", Mouse, Wireless24G, Rapoo),
        (0x24AE, 0x1417 | 0x1414) => ("Rapoo VT Wireless", Mouse, Wireless24G, Rapoo),
        (0x24AE, 0x4617 | 0x4614) => ("Rapoo VT", Mouse, Usb, Rapoo),
        (0x3151, 0x4011)
            if dev
                .product
                .trim()
                .eq_ignore_ascii_case("ROYUAN MonsGeek 2.4G Wireless Keyboard") =>
        {
            ("MonsGeek Wireless Keyboard", Keyboard, Wireless24G, Royuan)
        }
        (0x3151, 0x5009) if dev.product.trim().eq_ignore_ascii_case("RT80") => {
            ("EPOMAKER RT80", Keyboard, Wireless24G, Royuan)
        }
        (0x1E71, 0x2101) => ("NZXT Lift Elite Wireless", Mouse, Wireless24G, Nzxt),
        (0x1E71, 0x2129) => ("NZXT Lift Elite Wireless", Mouse, Usb, Nzxt),
        (0x3710, 0x5405) => ("Pulsar PRO Dongle", Mouse, Wireless24G, PulsarB4),
        (0x3710, 0x7401) => ("Pulsar ZYWOO The Chosen X", Mouse, Usb, PulsarB4),
        (0x3710, 0x5404)
            if crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_03") =>
        {
            ("Pulsar Feinmann FO1", Mouse, Wireless24G, PulsarFeinmann)
        }
        (0x054C, 0x0ECC) => ("Sony PULSE Explore", Headset, Wireless24G, PulseExplore),
        (0x03F0, 0x028E) => (
            "HyperX Pulsefire Haste Wireless",
            Mouse,
            Wireless24G,
            HasteOriginal,
        ),
        (0x03F0, 0x048E) => ("HyperX Pulsefire Haste Wireless", Mouse, Usb, HasteOriginal),
        (0x03F0, 0x0AB5) => (
            "HyperX Pulsefire Haste 2 Core Wireless",
            Mouse,
            Wireless24G,
            Haste2,
        ),
        (0x03F0, 0x0F98) => (
            "HyperX Pulsefire Haste 2 Wireless",
            Mouse,
            Wireless24G,
            Haste2,
        ),
        (0x03F0, 0x0D97) => ("HyperX Pulsefire Haste 2 Wireless", Mouse, Usb, Haste2),
        (0x0951, 0x16E1) => ("HyperX Pulsefire Dart", Mouse, Wireless24G, Dart),
        (0x373B, 0x1216) => ("VXE NearLink Wireless Mouse", Mouse, Wireless24G, Bitmouse),
        (0x373B, 0x124C) => ("VXE NearLink Mouse", Mouse, Usb, Bitmouse),
        (0x373B, 0x124F | 0x1155) => ("ATK Zero", Mouse, Wireless24G, Bitmouse),
        (0x373B, 0x1154) => ("ATK Zero", Mouse, Usb, Bitmouse),
        (0x36BC, 1) => ("Fractal Scape", Headset, Wireless24G, Fractal),
        (0x36BC, 0x2001) => ("Fractal Scape", Headset, Usb, Fractal),
        (0x046A, 0x00EA) => ("CHERRY MX 3.0S Wireless", Keyboard, Wireless24G, Cherry),
        (0x046A, 0x00E3) => ("CHERRY MX 3.0S Wireless", Keyboard, Usb, Cherry),
        (0x046A, 0x01B7) => (
            "CHERRY MX-LP 2.1 Compact Wireless",
            Keyboard,
            Wireless24G,
            Cherry,
        ),
        (0x046A, 0x01B2) => ("CHERRY MX-LP 2.1 Compact Wireless", Keyboard, Usb, Cherry),
        (0x1E7D, 0x3A3F) => ("ROCCAT Syn Max Air", Headset, Wireless24G, RoccatSyn),
        (0x1E7D, 0x2C8E) => ("ROCCAT Kone Pro Air", Mouse, Wireless24G, RoccatKone),
        (0x1E7D, 0x2C92) => ("ROCCAT Kone Pro Air", Mouse, Usb, RoccatKone),
        (0x1EA7, 0x0064 | 0x0066) => ("Fantech Raigor Wireless Mouse", Mouse, Wireless24G, Raigor),
        (0x32C2, 0x0064 | 0x0066) if dev.product.trim().eq_ignore_ascii_case("2.4G Mouse") => {
            ("2.4 GHz Wireless Mouse", Mouse, Wireless24G, Raigor)
        }
        (0x373B, 0x1178) => ("ATK 8K Nano Mouse", Mouse, Wireless24G, AtkNano),
        (0x3654, 0x5055) => ("ZhuAudio ZG4", Headset, Wireless24G, ZhuAudio),
        (0x2516, 0x01B7) => (
            "Cooler Master Wireless Mouse",
            Mouse,
            Wireless24G,
            CoolerMaster,
        ),
        (0x2516, 0x0167) => ("Cooler Master MM731", Mouse, Usb, CoolerMaster),
        (0x2516, 0x0169) => ("Cooler Master MM712", Mouse, Usb, CoolerMaster),
        _ => return None,
    };

    let qualifies = match protocol {
        Blk => {
            matches!(dev.usage_page, 0xFF90 | 0xFF82)
                && dev.usage == 1
                && (dev.input_len, dev.output_len) == (64, 64)
        }
        Xiberia | XiberiaK05S | Aula | DarkProject => interrupt_collection(dev, 0xFF90, 1, 64),
        Rainy75 => interrupt_collection(dev, 0xFF1C, 0x92, 64),
        MchoseAx5 => interrupt_collection(dev, 0xFF01, 1, 65) && dev.feature_len == 65,
        MchoseV3 => interrupt_collection(dev, 0xFF01, 1, 64),
        Maxwell => interrupt_collection(dev, 0xFF13, 1, 62),
        Vaxee => (dev.usage_page, dev.usage, dev.feature_len) == (0xFF05, 1, 64),
        Sc900Pro => interrupt_collection(dev, 0xFF05, 1, 33) && dev.feature_len == 9,
        OgmProV2 => {
            interrupt_collection(dev, 0xFF0A, 1, 65)
                && dev.feature_len == 0
                && crate::diagnostics::interface_name(&dev.path_str) == "mi_03"
        }
        MousePix(_) => (dev.usage_page, dev.usage, dev.feature_len) == (0xFF00, 1, 64),
        Retro87 => interrupt_collection(dev, 0xFFA0, 1, 64),
        Darkrim => interrupt_collection(dev, 0xFF02, 2, 65),
        Inphic => (dev.usage_page, dev.usage, dev.input_len) == (0x000A, 0, 5),
        AttackSharkX11 => {
            (
                dev.usage_page,
                dev.usage,
                dev.input_len,
                dev.output_len,
                dev.feature_len,
            ) == (0x000A, 0, 5, 0, 0)
        }
        Areson => {
            (dev.usage_page, dev.usage, dev.feature_len) == (0xFF02, 2, 17)
                && crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_01&col07")
        }
        Gamesir => {
            (
                dev.usage_page,
                dev.usage,
                dev.input_len,
                dev.output_len,
                dev.feature_len,
            ) == (0xFFA0, 1, 64, 32, 0)
        }
        Machenike => {
            (
                dev.usage_page,
                dev.usage,
                dev.input_len,
                dev.output_len,
                dev.feature_len,
            ) == (0x008C, 1, 33, 33, 1001)
        }
        Rapoo => {
            (dev.usage_page, dev.usage) == (0xFF00, 2)
                && matches!(dev.input_len, 13 | 16 | 19)
                && dev.input_len == dev.output_len
        }
        Royuan => (dev.usage_page, dev.usage, dev.feature_len) == (0xFFFF, 2, 65),
        Nzxt => {
            (dev.usage_page, dev.usage) == (0xFFCA, 1)
                && matches!((dev.input_len, dev.output_len), (64, 64) | (65, 65))
        }
        PulsarB4 => interrupt_collection(dev, 1, 0, 65),
        PulsarFeinmann => interrupt_collection(dev, 0xFFFF, 1, 65) && dev.feature_len == 65,
        PulseExplore => {
            (dev.usage_page, dev.usage) == (0xFF01, 0x20) && (56..=128).contains(&dev.feature_len)
        }
        HasteOriginal | Dart => {
            interrupt_collection(dev, 0xFF00, 1, 65)
                && crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_02")
        }
        Haste2 => interrupt_collection(dev, 0xFF00, 1, 64),
        Bitmouse => interrupt_collection(dev, 0xFF05, 1, 64),
        Fractal => interrupt_collection(dev, 0xFF00, 1, 64),
        Cherry => interrupt_collection(dev, 0xFF1C, 0x92, 64),
        RoccatSyn => {
            interrupt_collection(dev, 0xFF00, 1, 65)
                && crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_00")
        }
        RoccatKone if dev.pid == 0x2C8E => interrupt_collection(dev, 0xFF00, 1, 65),
        RoccatKone => {
            interrupt_collection(dev, 0xFF13, 1, 65)
                && crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_01")
        }
        Raigor => interrupt_collection(dev, 0xFFB5, 1, 8) && dev.feature_len == 0,
        AtkNano => interrupt_collection(dev, 0xFF10, 1, 65) && dev.feature_len == 9,
        ZhuAudio => interrupt_collection(dev, 0xFF05, 1, 64) && dev.feature_len == 0,
        CoolerMaster => {
            (dev.usage_page, dev.usage, dev.feature_len) == (0xFF0A, 1, 0)
                && matches!((dev.input_len, dev.output_len), (33, 33) | (65, 65))
                && crate::diagnostics::interface_name(&dev.path_str).starts_with("mi_03")
        }
        NinjutsoSoraV2 => (dev.usage_page, dev.usage) == (0xFFA0, 1) && dev.feature_len >= 32,
        NinjutsoFeature06 => (dev.usage_page, dev.usage, dev.feature_len) == (0xFF01, 1, 16),
    };
    qualifies.then_some(Profile {
        name,
        kind,
        connection,
        protocol,
    })
}

fn interrupt_collection(dev: &HidDeviceEntry, page: u16, usage: u16, bytes: u16) -> bool {
    (dev.usage_page, dev.usage, dev.input_len, dev.output_len) == (page, usage, bytes, bytes)
}

fn powered(percent: u8) -> ChargeStatus {
    if percent == 100 {
        ChargeStatus::Full
    } else {
        ChargeStatus::Charging
    }
}

pub(super) fn read_interrupt<T>(
    handle: &HidHandle,
    input: &mut [u8],
    deadline: Instant,
    mut parse: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    for _ in 0..80 {
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        if remaining == 0 {
            break;
        }
        let len = handle.read_overlapped(input, remaining as u32)?;
        if let Some(reading) = parse(&input[..len]) {
            return Some(reading);
        }
    }
    None
}

pub(super) fn interrupt_query<T>(
    handle: &HidHandle,
    output: &[u8],
    input: &mut [u8],
    milliseconds: u64,
    parse: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    handle.flush_queue();
    if !handle.write_overlapped(output, 200) {
        return None;
    }
    read_interrupt(
        handle,
        input,
        Instant::now() + Duration::from_millis(milliseconds),
        parse,
    )
}

fn parse_blk(protocol: Protocol, report: &[u8]) -> Option<Reading> {
    let [0x55, 0x65, level, state, ..] = report else {
        return None;
    };
    if report.len() != 64 {
        return None;
    }
    let level = *level;
    let state = *state;
    match protocol {
        Protocol::DarkProject if level == 1 && (1..=100).contains(&state) => {
            Some((Some(state), ChargeStatus::Unknown))
        }
        Protocol::Blk | Protocol::XiberiaK05S if state == 0x1A => {
            Some((None, ChargeStatus::Sleeping))
        }
        _ if level > 100 => None,
        Protocol::Xiberia | Protocol::XiberiaK05S if state == 0 && level > 1 => {
            Some((None, ChargeStatus::Charging))
        }
        Protocol::Blk | Protocol::Xiberia | Protocol::XiberiaK05S | Protocol::Aula
            if state == 2 =>
        {
            Some((Some(level), ChargeStatus::Discharging))
        }
        Protocol::Aula if state == 0 && level > 1 => Some((Some(level), powered(level))),
        Protocol::Blk if state == 3 => Some((Some(level), ChargeStatus::Charging)),
        Protocol::Blk | Protocol::XiberiaK05S if state == 4 => {
            Some((Some(level), ChargeStatus::Full))
        }
        _ => None,
    }
}

fn read_blk(handle: &HidHandle, protocol: Protocol) -> Option<Reading> {
    let mut query = [0; 64];
    query[..3].copy_from_slice(&[0x55, 0x65, 1]);
    interrupt_query(handle, &query, &mut [0; 64], 550, |report| {
        parse_blk(protocol, report)
    })
}

fn parse_maxwell(report: &[u8]) -> Option<u8> {
    let [0x07, new_len, _route, rest @ ..] = report else {
        return None;
    };
    let fresh = rest.get(..usize::from(*new_len))?;
    fresh.windows(9).find_map(|window| match window {
        [5, 0x5D, 5, 0, 0xD6, 0x0C, 0, 0, level @ 0..=100] => Some(*level),
        _ => None,
    })
}

fn read_maxwell(handle: &HidHandle, audeze_wired: bool) -> Option<Reading> {
    let mut query = [0; 62];
    query[..9].copy_from_slice(&[6, 7, 0x80, 5, 0x5A, 3, 0, 0xD6, 0x0C]);
    handle.flush_queue();
    if !handle.write_overlapped(&query, 200) {
        return None;
    }
    for _ in 0..8 {
        if !crate::hid_util::sleep_for_poll(60) {
            break;
        }
        let mut reply = [0; 62];
        reply[0] = 7;
        if handle.get_input_report(&mut reply)
            && let Some(percent) = parse_maxwell(&reply)
        {
            let status = if audeze_wired {
                powered(percent)
            } else {
                ChargeStatus::Unknown
            };
            return Some((Some(percent), status));
        }
    }
    None
}

fn feature_query<const N: usize>(
    handle: &HidHandle,
    mut request: [u8; N],
    delay_ms: u64,
) -> Option<[u8; N]> {
    let id = request[0];
    if !handle.set_feature(&request) {
        return None;
    }
    if !crate::hid_util::sleep_for_poll(delay_ms) {
        return None;
    }
    request.fill(0);
    request[0] = id;
    handle.get_feature(&mut request).then_some(request)
}

fn vaxee_value(report: &[u8], command: u8) -> Option<u8> {
    let [0x0E, 0xA5, echoed, _, 1, value, ..] = report else {
        return None;
    };
    (*echoed == command).then_some(*value)
}

fn read_vaxee(handle: &HidHandle) -> Option<Reading> {
    let query = |command| {
        let mut request = [0; 64];
        request[..5].copy_from_slice(&[0x0E, 0xA5, command, 1, 1]);
        vaxee_value(&feature_query(handle, request, 100)?, command)
    };
    let level = query(0x0B).or_else(|| query(0x0B)).filter(|v| *v <= 20)? * 5;
    let status = match query(0x10) {
        Some(0) => ChargeStatus::Discharging,
        Some(_) => powered(level),
        None => ChargeStatus::Unknown,
    };
    Some((Some(level), status))
}

fn mousepix_value(report: &[u8], sequence: u8) -> Option<u8> {
    let [3, 0x50, 0, size, echo, 1, payload @ ..] = report else {
        return None;
    };
    (*echo == sequence && *size > 0 && usize::from(*size) <= payload.len()).then(|| payload[0])
}

fn read_mousepix(handle: &HidHandle, seq: u8, receiver: bool) -> Option<Reading> {
    let query = |command, page| {
        let mut request = [0; 64];
        request[..7].copy_from_slice(&[3, 0, 0x50, 0, seq, command, page]);
        request[1] = request[2..7]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        mousepix_value(&feature_query(handle, request, 45)?, seq)
    };
    if receiver {
        match query(0x47, 0) {
            Some(0) => return Some((None, ChargeStatus::Disconnected)),
            Some(1) => {}
            _ => return None,
        }
    }
    let packed = query(0x4F, 0x81)?;
    decode_packed_percent(packed)
}

fn decode_packed_percent(value: u8) -> Option<Reading> {
    let level = value & 0x7F;
    if level > 100 {
        return None;
    }
    let status = if value & 0x80 != 0 {
        powered(level)
    } else {
        ChargeStatus::Discharging
    };
    Some((Some(level), status))
}

pub(super) const SC900_NAME: &str = "AULA SC900 Pro";

pub(super) fn sc900_receiver(dev: &HidDeviceEntry) -> bool {
    dev.vid == 0x093A
        && dev.pid == 0x522C
        && matches!(profile(dev).map(|s| s.protocol), Some(Protocol::Sc900Pro))
}

// SC900 Pro status input (#47). Byte 2 carries DPI/rate settings, not the level.
pub(super) fn parse_sc900_pro(report: &[u8]) -> Option<Reading> {
    let [0x09, packed, ..] = report else {
        return None;
    };
    if report.len() != 33 || packed & 0x7F == 0 {
        return None;
    }
    decode_packed_percent(*packed)
}

fn read_sc900_pro(dev: &HidDeviceEntry) -> Option<Reading> {
    let handle = HidHandle::open_read(&dev.path, true)?;
    let receiver = sc900_receiver(dev);
    // One-shot probes have no background listener. Ask for the same input
    // report using standard HID GET_REPORT before waiting for a passive push.
    if receiver {
        let mut report = [0; 33];
        report[0] = 9;
        if handle.get_input_report(&mut report)
            && let Some(reading) = parse_sc900_pro(&report)
        {
            crate::diagnostics::protocol_result(&dev.path, || {
                format!("SC900 Pro snapshot=09 {:02X} {:02X}", report[1], report[2])
            });
            return Some(reading);
        }
    }
    let mut sample = None;
    let reading = read_interrupt(
        &handle,
        &mut [0; 33],
        Instant::now() + Duration::from_millis(if receiver { 5000 } else { 2200 }),
        |report| {
            if let [0x09, level, settings, ..] = report {
                sample = Some((*level, *settings));
            }
            parse_sc900_pro(report)
        },
    );
    crate::diagnostics::protocol_result(&dev.path, || match sample {
        Some((a, b)) => format!("SC900 Pro input=09 {a:02X} {b:02X}"),
        None => "SC900 Pro no status input".into(),
    });
    reading
}

fn retro_value(report: &[u8], command: u8, len: u8) -> Option<u8> {
    let [2, 4, 3, echoed, size, _, _, _, _, _, value, ..] = report else {
        return None;
    };
    (*echoed == command && *size == len && report.len() == 64).then_some(*value)
}

fn read_retro87(handle: &HidHandle, receiver: bool) -> Option<Reading> {
    let query = |command, size| {
        let mut request = [0; 64];
        request[..3].copy_from_slice(&[0x81, 4, command]);
        interrupt_query(handle, &request, &mut [0; 64], 300, |report| {
            retro_value(report, command, size)
        })
    };
    if receiver {
        match query(0x0B, 1)? {
            0 => return Some((None, ChargeStatus::Disconnected)),
            1 => {}
            _ => return None,
        }
    }
    let level = query(0x0A, 6)?;
    (level <= 100).then_some((Some(level), ChargeStatus::Unknown))
}

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |mut crc, &byte| {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let high = crc & 0x8000 != 0;
            crc <<= 1;
            if high {
                crc ^= 0x1021;
            }
        }
        crc
    })
}

fn build_darkrim_request(seq: u8, sub: u8, more: u8) -> [u8; 65] {
    let mut request = [0; 65];
    request[1..12].copy_from_slice(&[0xFE, seq, 0x10, 0, sub, 0, more, 2, 0, 1, 0]);
    let crc = crc16(&request[1..12]).to_be_bytes();
    request[12..14].copy_from_slice(&crc);
    request
}

fn parse_darkrim_seq(report: &[u8], expected_seq: u8) -> Option<Reading> {
    if report.len() < 12
        || report[0] != 0
        || report[1] != 0xFE
        || report[2] != expected_seq
        || !matches!(report[3], 0x10 | 0x11)
        || !matches!(report[5], 2 | 3)
    {
        return None;
    }
    let payload_len = usize::from(u16::from_le_bytes([report[8], report[9]]));
    if payload_len == 0 || 10 + payload_len + 2 > report.len() {
        return None;
    }
    let expected_crc = u16::from_be_bytes([report[10 + payload_len], report[11 + payload_len]]);
    if crc16(&report[1..10 + payload_len]) != expected_crc {
        return None;
    }
    let payload = &report[10..10 + payload_len];
    let mut i = 0;
    while i + 2 <= payload.len() {
        let t = payload[i];
        let ln = usize::from(payload[i + 1]);
        if i + 2 + ln > payload.len() {
            break;
        }
        if t == 1 && ln >= 1 {
            return decode_packed_percent(payload[i + 2]);
        }
        i += 2 + ln;
    }
    None
}

#[cfg(test)]
fn parse_darkrim(report: &[u8]) -> Option<Reading> {
    parse_darkrim_seq(report, 3)
}

fn read_darkrim(handle: &HidHandle) -> Option<Reading> {
    let mut input = [0; 65];
    for (seq, sub, more) in [(3u8, 1u8, 1u8), (0, 2, 0)] {
        let request = build_darkrim_request(seq, sub, more);
        if let Some(reading) = interrupt_query(handle, &request, &mut input, 450, |r| {
            parse_darkrim_seq(r, seq)
        }) {
            return Some(reading);
        }
    }
    None
}

fn parse_inphic(report: &[u8]) -> Option<(&'static str, Reading)> {
    let [3, model, 0x41, state, level @ 0..=100] = report else {
        return None;
    };
    let name = match model {
        0x73 => "Inphic IN10R MAX",
        0x74 => "Inphic IN10 MAX",
        _ => return None,
    };
    let status = match state {
        1 => ChargeStatus::Discharging,
        2 if *level == 100 => ChargeStatus::Full,
        3 => powered(*level),
        _ => return None,
    };
    Some((name, (Some(*level), status)))
}

fn read_inphic(dev: &HidDeviceEntry) -> Option<(&'static str, Reading)> {
    let handle = HidHandle::open_read(&dev.path, true)?;
    let deadline = Instant::now() + Duration::from_millis(8700);
    let mut previous = None;
    read_interrupt(&handle, &mut [0; 5], deadline, |report| {
        let reading = parse_inphic(report)?;
        if reading.1.0 != Some(100) || previous == Some(reading) {
            return Some(reading);
        }
        previous = Some(reading);
        None
    })
}

fn parse_attack_shark_x11(report: &[u8]) -> Option<Reading> {
    let [3, 0x55, 0x40, state, level @ 0..=100] = report else {
        return None;
    };
    let status = match state {
        1 => ChargeStatus::Discharging,
        2 => ChargeStatus::Unknown, // External power, but charge completion is not confirmed.
        3 => ChargeStatus::Charging,
        _ => return None,
    };
    Some((Some(*level), status))
}

fn parse_attack_shark_x6(report: &[u8]) -> Option<Reading> {
    let [3, 0x10, 0x40, state, level @ 0..=10] = report else {
        return None;
    };
    let percent = *level * 10;
    let status = match state {
        1 => ChargeStatus::Discharging,
        2 => {
            if percent >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Unknown
            }
        }
        3 => ChargeStatus::Charging,
        _ => return None,
    };
    Some((Some(percent), status))
}

fn parse_attack_shark(report: &[u8]) -> Option<(&'static str, Reading)> {
    if let Some(reading) = parse_attack_shark_x11(report) {
        return Some(("Attack Shark X11", reading));
    }
    if let Some(reading) = parse_attack_shark_x6(report) {
        return Some(("Attack Shark X6", reading));
    }
    None
}

fn read_attack_shark(dev: &HidDeviceEntry) -> Option<(&'static str, Reading)> {
    let handle = HidHandle::open_read(&dev.path, true)?;
    let mut previous = None;
    read_interrupt(
        &handle,
        &mut [0; 5],
        Instant::now() + Duration::from_millis(8700),
        |report| {
            // X11 sends a single false 100% after connection before actual readings.
            let reading = parse_attack_shark(report);
            let confirmed = reading.is_some() && reading == previous;
            previous = reading;
            if confirmed { reading } else { None }
        },
    )
}

fn parse_areson(packet: &[u8]) -> Option<Reading> {
    let [9, 4, 0, 0, 0, 2, level @ 0..=10, charge, ..] = packet else {
        return None;
    };
    if packet.len() != 17 || packet.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0x55 {
        return None;
    }
    let percent = level * 10;
    Some((
        Some(percent),
        if *charge == 0 {
            ChargeStatus::Discharging
        } else {
            powered(percent)
        },
    ))
}

fn read_areson(dev: &HidDeviceEntry, entries: &[HidDeviceEntry]) -> Option<Reading> {
    let container = dev.container_id.as_deref()?;
    let input = entries.iter().find(|entry| {
        entry.container_id.as_deref() == Some(container)
            && (
                entry.vid,
                entry.pid,
                entry.usage_page,
                entry.usage,
                entry.input_len,
            ) == (dev.vid, dev.pid, 0xFF01, 0, 17)
            && crate::diagnostics::interface_name(&entry.path_str).starts_with("mi_01&col05")
    })?;
    let reader = HidHandle::open_read(&input.path, true)?;
    let writer = HidHandle::open_feature(&dev.path)?;
    let mut query = [0; 17];
    query[..2].copy_from_slice(&[8, 4]);
    query[16] = 0x49;
    reader.flush_queue();
    if !writer.set_feature(&query) {
        return None;
    }
    read_interrupt(
        &reader,
        &mut [0; 17],
        Instant::now() + Duration::from_millis(900),
        parse_areson,
    )
}

fn parse_gamesir(report: &[u8]) -> Option<Reading> {
    let [6, size, 0x0A, 1, ..] = report else {
        return None;
    };
    if report.len() != 64 || !(14..=63).contains(size) {
        return None;
    }
    Some(match report[13] {
        0xFF => (None, ChargeStatus::Charging),
        value => (Some(value.min(100)), ChargeStatus::Discharging),
    })
}

fn read_gamesir(handle: &HidHandle) -> Option<Reading> {
    let mut query = [0; 32];
    query[..4].copy_from_slice(&[7, 3, 0x0A, 1]);
    interrupt_query(handle, &query, &mut [0; 64], 400, parse_gamesir)
}

fn parse_machenike(report: &[u8], receiver: bool) -> Option<Reading> {
    let [
        0x51,
        6,
        _,
        _,
        0x8A,
        0x24,
        0x4E,
        0xFF,
        _,
        _,
        mode,
        level,
        charge,
        ..,
    ] = report
    else {
        return None;
    };
    if report.len() != 21 || mode & 7 != u8::from(receiver) {
        return None;
    }
    if receiver && mode & 8 == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    if *level > 100 || *charge > 1 {
        return None;
    }
    Some((
        Some(*level),
        if *charge == 0 {
            ChargeStatus::Discharging
        } else {
            powered(*level)
        },
    ))
}

fn read_machenike(handle: &HidHandle, receiver: bool) -> Option<Reading> {
    let mut query = [0; 21];
    query[..2].copy_from_slice(&[0x51, 6]);
    parse_machenike(&feature_query(handle, query, 10)?, receiver)
}

pub(super) fn rapoo_receiver(dev: &HidDeviceEntry) -> bool {
    dev.vid == 0x24AE
        && matches!(dev.pid, 0x1413 | 0x1414 | 0x1417)
        && (dev.usage_page, dev.usage) == (0xFF00, 2)
        && matches!(dev.input_len, 13 | 16 | 19)
        && dev.input_len == dev.output_len
}

pub(super) fn parse_rapoo(report: &[u8], receiver: bool) -> Option<Reading> {
    let [7, mode, _, _, _, _, _, state, level @ 0..=100, ..] = report else {
        return None;
    };
    if mode & 0x0F != if receiver { 0 } else { 2 } {
        return None;
    }
    match state {
        1 => Some((Some(*level), ChargeStatus::Discharging)),
        2 if !receiver && *level <= 1 => Some((None, ChargeStatus::Charging)),
        2 => Some((Some(*level), powered(*level))),
        _ => None,
    }
}

fn read_rapoo(dev: &HidDeviceEntry, receiver: bool) -> Option<Reading> {
    let handle = HidHandle::open_read(&dev.path, true)?;
    let mut reply = vec![0; usize::from(dev.input_len)];
    read_interrupt(
        &handle,
        &mut reply,
        Instant::now() + Duration::from_millis(400),
        |report| parse_rapoo(report, receiver),
    )
}

pub(super) fn parse_royuan(report: &[u8]) -> Option<Reading> {
    let [0, response, percent @ 1..=100, _, _, _, 1, ..] = report else {
        return None;
    };
    (*response != 0).then_some((Some(*percent), ChargeStatus::Unknown))
}

fn read_royuan(path: &[u16], handle: &HidHandle) -> Option<Reading> {
    let mut query = [0; 65];
    query[1] = 0xF7;
    query[8] = 8;
    let report = feature_query(handle, query, 20)?;
    let parsed = parse_royuan(&report);
    if parsed.is_none() {
        let hex: Vec<String> = report.iter().take(10).map(|b| format!("{b:02X}")).collect();
        crate::diagnostics::protocol_result(path, || format!("Royuan rx={}", hex.join(" ")));
    }
    parsed
}

fn parse_nzxt(report: &[u8]) -> Option<Reading> {
    let reply = report.strip_prefix(&[0]).unwrap_or(report);
    if !reply.starts_with(&[0x4E, 2, 0x97]) || reply.len() < 23 {
        return None;
    }
    let percent = u16::from_le_bytes([reply[17], reply[18]]);
    if percent > 100 {
        return None;
    }
    let percent = percent as u8;
    Some((
        Some(percent),
        if reply[22] & 1 != 0 {
            powered(percent)
        } else {
            ChargeStatus::Discharging
        },
    ))
}

fn read_nzxt(dev: &HidDeviceEntry, handle: &HidHandle) -> Option<Reading> {
    let mut request = vec![0; usize::from(dev.output_len)];
    let offset = usize::from(dev.output_len == 65);
    request[offset..offset + 5].copy_from_slice(&[0x4E, 2, 0x81, 0, 0xB0]);
    let mut reply = vec![0; usize::from(dev.input_len)];
    interrupt_query(handle, &request, &mut reply, 550, parse_nzxt)
}

fn parse_pulsar_b4(report: &[u8]) -> Option<Reading> {
    let reply = report.strip_prefix(&[0]).unwrap_or(report);
    let [0xB4, level @ 0..=100, _, _, _, 0x40, charging @ 0..=1, ..] = reply else {
        return None;
    };
    Some((
        Some(*level),
        if *charging == 0 {
            ChargeStatus::Discharging
        } else {
            powered(*level)
        },
    ))
}

fn read_pulsar_b4(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 65];
    request[1] = 0xB4;
    interrupt_query(handle, &request, &mut [0; 65], 700, parse_pulsar_b4)
}

fn read_pulsar_feinmann(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 65];
    request[2..5].copy_from_slice(&[8, 0x81, 1]);
    request[63] = 0x8A;
    if !handle.set_feature(&request) {
        return None;
    }
    for _ in 0..6 {
        if !crate::hid_util::sleep_for_poll(50) {
            return None;
        }
        let mut reply = [0; 65];
        if !handle.get_feature(&mut reply) {
            break;
        }
        if reply[..5] == [0, 1, 8, 0x81, 1] && (1..=100).contains(&reply[7]) {
            return Some((Some(reply[7]), ChargeStatus::Unknown));
        }
    }
    None
}

fn read_pulse_explore(handle: &HidHandle, feature_len: u16) -> Option<Reading> {
    let mut report = vec![0; usize::from(feature_len)];
    for report_id in [0x82, 0xA0, 0xB0] {
        report.fill(0);
        report[0] = report_id;
        if !handle.get_feature(&mut report) || report[0] != report_id {
            return None;
        }
    }
    let sides = report[55];
    let level = [sides & 0x0F, sides >> 4]
        .into_iter()
        .filter(|level| *level > 0)
        .min()?;
    Some((
        Some((u16::from(level) * 100 / 15) as u8),
        ChargeStatus::Unknown,
    ))
}

fn parse_hyperx_mouse(report: &[u8], protocol: Protocol) -> Option<Reading> {
    let (percent, state) = match (protocol, report) {
        (Protocol::HasteOriginal, [0, 0x51, _, _, _, pct @ 1..=100, state, ..]) => (*pct, *state),
        (Protocol::Dart, [0, 0x51, 0, 0, 3, pct @ 0..=100, state, ..]) => (*pct, *state),
        (Protocol::Dart, [0, 0x51, 0, 2, 0xEC, ..]) => return Some((None, ChargeStatus::Sleeping)),
        (Protocol::Haste2, [0x51, 2, pct @ 0..=100, state, ..]) => (*pct, *state),
        _ => return None,
    };
    let status = match state {
        0 => ChargeStatus::Discharging,
        1 => powered(percent),
        2 if !matches!(protocol, Protocol::Dart) => ChargeStatus::Full,
        _ => return None,
    };
    Some((Some(percent), status))
}

fn read_hyperx_mouse(handle: &HidHandle, protocol: Protocol, receiver: bool) -> Option<Reading> {
    if matches!(protocol, Protocol::Haste2) {
        let mut request = [0; 64];
        if receiver {
            request[..2].copy_from_slice(&[0x52, 1]);
            if interrupt_query(handle, &request, &mut [0; 64], 450, |reply| match reply {
                [0x53, 1, link @ 0..=1, ..] => Some(*link),
                _ => None,
            }) == Some(0)
            {
                return Some((None, ChargeStatus::Sleeping));
            }
        }
        request[..2].copy_from_slice(&[0x50, 2]);
        return (0..3).find_map(|_| {
            interrupt_query(handle, &request, &mut [0; 64], 350, |reply| {
                parse_hyperx_mouse(reply, protocol)
            })
        });
    }
    let mut request = [0; 65];
    request[1] = 0x51;
    interrupt_query(handle, &request, &mut [0; 65], 800, |reply| {
        parse_hyperx_mouse(reply, protocol)
    })
}

fn read_bitmouse(handle: &HidHandle, zero: bool, receiver: bool) -> Option<Reading> {
    let query = |cmd| {
        let target = u8::from(!zero || receiver);
        let mut request = [0; 64];
        request[..8].copy_from_slice(&[8, 0, 0x72, 2, 0, target, cmd, 1]);
        request[1] = if zero {
            0x7D
        } else {
            request[2..8]
                .iter()
                .fold(0u8, |sum, &byte| sum.wrapping_add(byte))
        };
        interrupt_query(handle, &request, &mut [0; 64], 700, |reply| match reply {
            [8, 0x72, status, _, 0, echo, 1, value, ..]
                if *echo == cmd && (if zero { *status == 0 } else { *status != 0xFF }) =>
            {
                Some(*value)
            }
            _ => None,
        })
    };
    let percent = query(7).filter(|n| *n <= 100)?;
    let charging = match (zero, receiver) {
        (true, true) => None,
        (true, false) => query(8).map(|n| n == 2),
        (false, _) => query(0x0F).filter(|n| *n <= 1).map(|n| n == 1),
    };
    let status = match charging {
        Some(true) => powered(percent),
        Some(false) => ChargeStatus::Discharging,
        None => ChargeStatus::Unknown,
    };
    Some((Some(percent), status))
}

fn read_fractal(handle: &HidHandle, receiver: bool) -> Option<Reading> {
    let query = |recipient| {
        let mut request = [0; 64];
        request[..3].copy_from_slice(&[2, recipient, 0x21]);
        interrupt_query(handle, &request, &mut [0; 64], 850, |reply| {
            if !reply.starts_with(&[2, recipient, 0x21]) {
                return None;
            }
            Some((*reply.get(4)?, *reply.get(15)?, *reply.get(23)?))
        })
    };
    if receiver && query(0x11)?.0 != 1 {
        return Some((None, ChargeStatus::Disconnected));
    }
    let (_, percent, powered_state) = query(0xF1)?;
    if percent > 100 || powered_state > 1 {
        return None;
    }
    Some((
        Some(percent),
        if powered_state == 1 {
            powered(percent)
        } else {
            ChargeStatus::Discharging
        },
    ))
}

fn parse_cherry(report: &[u8]) -> Option<Reading> {
    let [4, _, _, 0x1A, _, _, _, _, percent @ 0..=100, charge, ..] = report else {
        return None;
    };
    Some((
        Some(*percent),
        if *charge != 0 {
            powered(*percent)
        } else {
            ChargeStatus::Discharging
        },
    ))
}

fn read_cherry(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 64];
    request[..8].copy_from_slice(&[4, 0x72, 0, 0x1A, 3, 0, 0, 0x55]);
    interrupt_query(handle, &request, &mut [0; 64], 950, parse_cherry)
}

fn parse_rainy75(report: &[u8]) -> Option<Reading> {
    if report.len() != 64 || !report.starts_with(&[4, 0, 0, 0x1A, 6, 0, 0, 0]) || report[9] > 1 {
        return None;
    }
    parse_cherry(report)
}

fn read_rainy75(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 64];
    request[..5].copy_from_slice(&[4, 0, 0, 0x1A, 6]);
    // The receiver only answers during short recurring radio windows (#22).
    let deadline = Instant::now() + Duration::from_millis(5400);
    while Instant::now() < deadline {
        if crate::hid_util::poll_stopped() {
            break;
        }
        if let Some(reading) = interrupt_query(handle, &request, &mut [0; 64], 150, parse_rainy75) {
            return Some(reading);
        }
        if !crate::hid_util::sleep_for_poll(20) {
            break;
        }
    }
    None
}

fn parse_mchose_ax5(report: &[u8]) -> Option<Reading> {
    if report.len() != 65 || !report.starts_with(&[0x11, 0xF9]) {
        return None;
    }
    let vid = u16::from_le_bytes([!report[2], !report[3]]);
    let pid = u16::from_le_bytes([!report[4], !report[5]]);
    let flags = !report[10];
    let percent = !report[11];
    let charge = !report[12];
    if !matches!(vid, 0x5253 | 0x3837)
        || pid == 0
        || flags & 0x0F != 9
        || percent > 100
        || charge > 1
    {
        return None;
    }
    Some((
        Some(percent),
        if charge == 1 {
            powered(percent)
        } else {
            ChargeStatus::Discharging
        },
    ))
}

fn read_mchose_ax5(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0; 65];
    request[0] = 0x11;
    request[1..21].fill(0xFF);
    request[1] = 0xF9;
    for _ in 0..3 {
        if !handle.set_feature(&request) {
            return None;
        }
        if !crate::hid_util::sleep_for_poll(120) {
            return None;
        }
        let mut reply = [0; 65];
        reply[0] = 0x11;
        if handle.get_feature(&mut reply)
            && let Some(reading) = parse_mchose_ax5(&reply)
        {
            return Some(reading);
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MchoseV3Reply {
    Reading(Reading),
    BusySleeping,
}

fn build_mchose_v3_info_query() -> [u8; 64] {
    let mut frame = [0u8; 64];
    // MCHOSE V3 M-frame: [0x4D, version=0x01, flags=0x01 (XOR), len=0, cmd=0x0900 LE, biz=0, seq=0, xor]
    frame[..9].copy_from_slice(&[0x4D, 0x01, 0x01, 0x00, 0x00, 0x09, 0x00, 0x00, 0x08]);
    frame
}

fn parse_mchose_v3_info(report: &[u8]) -> Option<MchoseV3Reply> {
    for off in [0usize, 1] {
        if report.len() < off + 8 || report[off] != 0x4D || report[off + 1] != 0x01 {
            continue;
        }
        let declared = report[off + 3] as usize;
        if report.len() < off + 8 + declared {
            continue;
        }
        let cmd = u16::from_le_bytes([report[off + 4], report[off + 5]]);
        if cmd != 0x0900 {
            continue;
        }
        let payload = &report[off + 8..off + 8 + declared];
        if declared < 14 {
            return (payload.first() == Some(&0xFF)).then_some(MchoseV3Reply::BusySleeping);
        }
        let connect = payload[10];
        let charge = payload[11];
        let percent = payload[12];
        if connect == 0 || percent == 0 {
            return Some(MchoseV3Reply::Reading((None, ChargeStatus::Sleeping)));
        }
        if (1..=100).contains(&percent) {
            let status = if charge == 1 {
                powered(percent)
            } else {
                ChargeStatus::Discharging
            };
            return Some(MchoseV3Reply::Reading((Some(percent), status)));
        }
        return None;
    }
    None
}

fn read_mchose_v3(dev: &HidDeviceEntry) -> Option<Reading> {
    let handle = HidHandle::open_rw_overlapped(&dev.path)?;
    let req = build_mchose_v3_info_query();
    let mut saw_busy = false;
    let mut result = None;
    for attempt in 0..3 {
        if attempt > 0 && !crate::hid_util::sleep_for_poll(50) {
            break;
        }
        handle.flush_queue();
        if !handle.write_overlapped(&req, 350) {
            break;
        }
        let mut resp = [0u8; 64];
        let mut retry = false;
        for _ in 0..6 {
            let Some(n) = handle.read_overlapped(&mut resp, 350) else {
                break;
            };
            match parse_mchose_v3_info(&resp[..n]) {
                Some(MchoseV3Reply::Reading(reading)) => {
                    result = Some(reading);
                    break;
                }
                Some(MchoseV3Reply::BusySleeping) => {
                    saw_busy = true;
                    retry = true;
                    break;
                }
                None => continue,
            }
        }
        if result.is_some() || !retry {
            break;
        }
    }
    let reading = result.or_else(|| saw_busy.then_some((None, ChargeStatus::Sleeping)));
    crate::diagnostics::protocol_result(&dev.path, || match reading {
        Some((Some(pct), status)) => format!("MCHOSE V3 4D/0900 {pct}% {status:?}"),
        Some((None, ChargeStatus::Sleeping)) => "MCHOSE V3 4D/0900 sleeping/busy".into(),
        _ => "MCHOSE V3 4D/0900: no matching reply".into(),
    });
    reading
}

fn parse_roccat_kone(report: &[u8]) -> Option<Reading> {
    match report {
        [0, 0x90, 0x0A, 4, 0, 0, percent @ 0..=100, ..] => {
            Some((Some(*percent), ChargeStatus::Unknown))
        }
        [0, 0x90, 0x0A, 3, ..] => Some((None, ChargeStatus::Sleeping)),
        _ => None,
    }
}

fn read_roccat(handle: &HidHandle, headset: bool) -> Option<Reading> {
    let mut query = [0; 65];
    if headset {
        query[..5].copy_from_slice(&[0, 0x8A, 7, 6, 1]);
        interrupt_query(handle, &query, &mut [0; 65], 1100, |report| match report {
            [0, 0x8A, 0x83, 6, 2, level, _, _, _, _, _, state, ..] => match state {
                0 if *level <= 5 => Some((Some(*level * 20), ChargeStatus::Discharging)),
                1 if *level <= 6 => Some((None, ChargeStatus::Charging)),
                _ => None,
            },
            _ => None,
        })
    } else {
        query[..3].copy_from_slice(&[0, 0x90, 0x0A]);
        interrupt_query(handle, &query, &mut [0; 65], 700, parse_roccat_kone)
    }
}

fn parse_raigor(report: &[u8]) -> Option<Reading> {
    let level = match report {
        [0xB5, 5, 0x94, 4, _, _, percent @ 1..=100, _]
        | [0xB5, 0x67, _, _, _, _, _, percent @ 1..=100] => *percent,
        _ => return None,
    };
    Some((Some(level), ChargeStatus::Unknown))
}

fn read_atk_nano(handle: &HidHandle) -> Option<Reading> {
    handle.flush_queue();
    if !handle.set_feature(&[0, 0x82, 0, 0, 0, 0, 0, 0, 0]) {
        return None;
    }
    read_interrupt(
        handle,
        &mut [0; 65],
        Instant::now() + Duration::from_millis(700),
        |report| match report {
            [0, 0x82, _, _, _, _, _, _, _, _, 0, ..] => Some((None, ChargeStatus::Sleeping)),
            [0, 0x82, _, _, _, _, _, _, _, value, _, ..] if (value & 0x7F) > 0 => {
                decode_packed_percent(*value)
            }
            _ => None,
        },
    )
}

fn parse_zhuaudio(report: &[u8]) -> Option<Reading> {
    if report.len() < 14
        || !report.starts_with(&[0xCE, 0xEA, 0x80, 0x00, 0x08, 0x00, 0xFF])
        || !matches!(report[7], 0x08 | 0x0A)
        || report[8] != 0x04
        || report[9] != 0x07
        || report[13] != 0xAA
    {
        return None;
    }
    decode_packed_percent(report[10])
}

fn read_zhuaudio(handle: &HidHandle) -> Option<Reading> {
    let mut request = [0u8; 64];
    request[..12].copy_from_slice(&[
        0xCD, 0xEE, 0x80, 0x00, 0x06, 0x00, 0xFF, 0x08, 0x02, 0xFE, 0x07, 0xAA,
    ]);
    interrupt_query(handle, &request, &mut [0; 64], 800, parse_zhuaudio)
}

fn cooler_master_model_name(pid: u16, model: u8) -> &'static str {
    match (pid, model) {
        (0x0167, _) | (0x01B7, 0x70) => "Cooler Master MM731",
        (0x0169, _) | (0x01B7, 0x50) => "Cooler Master MM712",
        _ => "Cooler Master Wireless Mouse",
    }
}

fn parse_cooler_master(pid: u16, report: &[u8]) -> Option<(&'static str, Reading)> {
    let payload = report.strip_prefix(&[0x00]).unwrap_or(report);
    if payload.len() < 13 || payload[0] != 0x47 || payload[1] != 0x81 || payload[10] > 100 {
        return None;
    }
    let percent = (1..=100).contains(&payload[10]).then_some(payload[10]);
    let charging = payload[11] != 0;
    let status = match (percent, charging) {
        (Some(pct), true) => powered(pct),
        (Some(_), false) => ChargeStatus::Discharging,
        (None, true) => ChargeStatus::Charging,
        (None, false) => ChargeStatus::Sleeping,
    };
    Some((cooler_master_model_name(pid, payload[2]), (percent, status)))
}

fn read_cooler_master(dev: &HidDeviceEntry, handle: &HidHandle) -> Option<(&'static str, Reading)> {
    let mut out_buf = vec![0u8; usize::from(dev.output_len).max(4)];
    out_buf[..4].copy_from_slice(&[0x00, 0x46, 0x81, 0x00]);
    let mut in_buf = vec![0u8; usize::from(dev.input_len).max(33)];
    interrupt_query(handle, &out_buf, &mut in_buf, 600, |report| {
        parse_cooler_master(dev.pid, report)
    })
}

fn parse_ninjutso_sora_v2(report: &[u8], cable: bool, is_8k: bool) -> Option<Reading> {
    if report.len() < 13 || report[0] != 0x05 || report[1] != 0x15 || report[9] > 100 {
        return None;
    }
    let charging = report[10] != 0;
    let full = report[11] != 0;
    let online = cable || report[12] != 0 || (is_8k && charging);
    if !online {
        return Some((None, ChargeStatus::Sleeping));
    }
    let percent = if report[9] == 0 { 100 } else { report[9] };
    let status = if full || (percent == 100 && (charging || cable)) {
        ChargeStatus::Full
    } else if charging || cable {
        ChargeStatus::Charging
    } else {
        ChargeStatus::Discharging
    };
    Some((Some(percent), status))
}

fn read_ninjutso_sora_v2(dev: &HidDeviceEntry, handle: &HidHandle, cable: bool) -> Option<Reading> {
    let is_8k = matches!(dev.pid, 0xAE8A | 0xAE8C | 0xAE12 | 0xAE14 | 0xAE16 | 0xAD8C);
    let mut request = [0u8; 32];
    request[0] = 0x05;
    request[1] = 0x15;
    request[4] = 0x01;
    let mut last_raw: Option<[u8; 32]> = None;
    let mut saw_sleeping = false;
    for attempt in 0..4 {
        if attempt > 0 && !crate::hid_util::sleep_for_poll(90) {
            break;
        }
        if !handle.set_feature(&request) {
            break;
        }
        if !crate::hid_util::sleep_for_poll(20) {
            break;
        }
        let mut reply = [0u8; 32];
        reply[0] = 0x05;
        if handle.get_feature(&mut reply) {
            last_raw = Some(reply);
            if let Some(reading) = parse_ninjutso_sora_v2(&reply, cable, is_8k) {
                if reading.1 == ChargeStatus::Sleeping {
                    saw_sleeping = true;
                    continue;
                }
                return Some(reading);
            }
        }
    }
    if saw_sleeping {
        return Some((None, ChargeStatus::Sleeping));
    }
    crate::diagnostics::protocol_result(&dev.path, || match last_raw {
        Some(raw) => {
            let hex: Vec<String> = raw.iter().take(16).map(|b| format!("{b:02X}")).collect();
            format!("Ninjutso Sora V2 rx={}", hex.join(" "))
        }
        None => "Ninjutso Sora V2: no feature reply".into(),
    });
    None
}

fn parse_ninjutso_feature06(report: &[u8], cmd: u8) -> Option<u8> {
    (report.len() == 16 && report[0] == 0x06 && report[1] == cmd).then_some(report[8])
}

fn query_ninjutso_feature06(handle: &HidHandle, cmd: u8) -> Option<u8> {
    let mut request = [0u8; 16];
    request[0] = 0x06;
    request[1] = cmd;
    request[4] = 0x01;
    if !handle.set_feature(&request) {
        return None;
    }
    for _ in 0..3 {
        if !crate::hid_util::sleep_for_poll(30) {
            return None;
        }
        let mut reply = [0u8; 16];
        reply[0] = 0x06;
        if handle.get_feature(&mut reply)
            && let Some(val) = parse_ninjutso_feature06(&reply, cmd)
        {
            return Some(val);
        }
    }
    None
}

fn read_ninjutso_feature06(dev: &HidDeviceEntry, handle: &HidHandle) -> Option<Reading> {
    let is_sora_v3 = matches!(dev.pid, 0xEB02 | 0xE010);
    let is_wired = matches!(dev.pid, 0xE010 | 0xE020);
    if !is_wired && !is_sora_v3 && query_ninjutso_feature06(handle, 0x13)? == 0 {
        return Some((None, ChargeStatus::Sleeping));
    }
    let level =
        query_ninjutso_feature06(handle, 0x12).filter(|&v| v <= 100 && (!is_sora_v3 || v > 0))?;
    let charging = query_ninjutso_feature06(handle, 0x11)? != 0;
    let status = if charging {
        powered(level)
    } else {
        ChargeStatus::Discharging
    };
    Some((Some(level), status))
}

fn read_device(
    dev: &HidDeviceEntry,
    spec: &Profile,
    entries: &[HidDeviceEntry],
) -> Option<(&'static str, Reading)> {
    use Protocol::*;
    if matches!(spec.protocol, Inphic) {
        return read_inphic(dev);
    }
    if matches!(spec.protocol, AttackSharkX11) {
        return read_attack_shark(dev);
    }
    if matches!(spec.protocol, CoolerMaster) {
        return read_cooler_master(dev, &HidHandle::open_rw_overlapped(&dev.path)?);
    }
    let receiver = spec.connection == ConnectionType::Wireless24G;
    let reading = match spec.protocol {
        Sc900Pro => read_sc900_pro(dev),
        Areson => read_areson(dev, entries),
        Rapoo => read_rapoo(dev, receiver),
        Machenike => read_machenike(&HidHandle::open_feature(&dev.path)?, receiver),
        Royuan => read_royuan(&dev.path, &HidHandle::open_feature(&dev.path)?),
        PulsarFeinmann => read_pulsar_feinmann(&HidHandle::open_feature(&dev.path)?),
        PulseExplore => read_pulse_explore(&HidHandle::open_feature(&dev.path)?, dev.feature_len),
        Vaxee => read_vaxee(&HidHandle::open_feature(&dev.path)?),
        MchoseAx5 => read_mchose_ax5(&HidHandle::open_feature(&dev.path)?),
        MchoseV3 => read_mchose_v3(dev),
        MousePix(seq) => read_mousepix(&HidHandle::open_feature(&dev.path)?, seq, receiver),
        NinjutsoSoraV2 => {
            read_ninjutso_sora_v2(dev, &HidHandle::open_feature(&dev.path)?, !receiver)
        }
        NinjutsoFeature06 => read_ninjutso_feature06(dev, &HidHandle::open_feature(&dev.path)?),
        protocol => {
            let handle = HidHandle::open_rw_overlapped(&dev.path)?;
            match protocol {
                OgmProV2 => waizowl::read(dev, &handle, receiver),
                Blk | Xiberia | XiberiaK05S | Aula | DarkProject => read_blk(&handle, protocol),
                Rainy75 => read_rainy75(&handle),
                Maxwell => read_maxwell(&handle, !receiver),
                Gamesir => read_gamesir(&handle),
                Nzxt => read_nzxt(dev, &handle),
                HasteOriginal | Haste2 | Dart => read_hyperx_mouse(&handle, protocol, receiver),
                PulsarB4 => read_pulsar_b4(&handle),
                Raigor => interrupt_query(
                    &handle,
                    &[0xB5, 5, 0, 0, 0, 0, 0, 0],
                    &mut [0; 8],
                    1100,
                    parse_raigor,
                ),
                AtkNano => read_atk_nano(&handle),
                Bitmouse => read_bitmouse(&handle, !matches!(dev.pid, 0x1216 | 0x124C), receiver),
                Fractal => read_fractal(&handle, receiver),
                Cherry => read_cherry(&handle),
                RoccatSyn | RoccatKone => read_roccat(&handle, matches!(protocol, RoccatSyn)),
                Retro87 => read_retro87(&handle, receiver),
                Darkrim => read_darkrim(&handle),
                ZhuAudio => read_zhuaudio(&handle),
                _ => None,
            }
        }
    };
    Some((spec.name, reading?))
}

pub(super) fn claims_collection(device: &HidDeviceEntry) -> bool {
    profile(device).is_some()
}

fn display_name<'a>(entry: &'a HidDeviceEntry, spec: &Profile, fallback: &'a str) -> &'a str {
    if matches!(spec.protocol, Protocol::MchoseAx5 | Protocol::MchoseV3) {
        let trimmed = entry.product.trim();
        if !trimmed.is_empty() {
            return trimmed;
        }
    }
    fallback
}

fn recent_sc900_level(
    entry: &HidDeviceEntry,
    history: &crate::history::BatteryHistory,
    now: u64,
) -> Option<u8> {
    let key = format!(
        "device:hid:{:016x}",
        crate::hid_util::physical_id_hash(entry.physical_key())
    );
    history.last_known_percent(&key, now, super::wake_events::SC900_MAX_AGE.as_secs())
}

pub fn poll(
    hid: &[HidDeviceEntry],
    watchers: &super::wake_events::Watchers,
    one_shot: bool,
) -> Vec<DeviceBattery> {
    poll_with(hid, |entry, spec, entries| {
        if sc900_receiver(entry)
            && let Some(stream) = watchers.sc900_stream(entry)
        {
            let now = Instant::now();
            let sample = stream.latest(now);
            crate::diagnostics::listener_result(&entry.path, || match sample {
                Some((at, value, settings)) => format!(
                    "SC900 Pro input=09 {value:02X} {settings:02X} age={}s",
                    now.saturating_duration_since(at).as_secs()
                ),
                None => "SC900 Pro waiting for input 09".into(),
            });
            let (at, value, _) = sample?;
            return Some((spec.name, decode_packed_percent(value)?, at));
        }
        if rapoo_receiver(entry)
            && let Some(stream) = watchers.rapoo_stream(entry)
        {
            let now = Instant::now();
            let sample = stream.latest(now);
            crate::diagnostics::listener_result(&entry.path, || match sample {
                Some((at, state, level)) => format!(
                    "Rapoo input=07 state={state} level={level}% age={}s",
                    now.saturating_duration_since(at).as_secs()
                ),
                None => "Rapoo waiting for input 07".into(),
            });
            let (at, state, level) = sample?;
            let reading = match state {
                1 => (Some(level), ChargeStatus::Discharging),
                2 => (Some(level), powered(level)),
                _ => return None,
            };
            return Some((spec.name, reading, at));
        }
        let result = read_device(entry, spec, entries);
        // CLI probes have no in-memory listener. Never write the tray's history
        // or pass a previous sample off as a live discharging measurement.
        if result.is_none()
            && one_shot
            && sc900_receiver(entry)
            && !crate::hid_util::poll_stopped()
            && let Some(pct) = recent_sc900_level(
                entry,
                &crate::history::BatteryHistory::load(),
                crate::unix_now_secs(),
            )
        {
            crate::diagnostics::protocol_result(&entry.path, || {
                "SC900 Pro last known (history, <=15 min)".into()
            });
            return Some((
                spec.name,
                (Some(pct), ChargeStatus::Sleeping),
                Instant::now(),
            ));
        }
        let (name, reading) = result?;
        Some((name, reading, Instant::now()))
    })
}

fn poll_with(
    hid: &[HidDeviceEntry],
    mut read: impl FnMut(
        &HidDeviceEntry,
        &Profile,
        &[HidDeviceEntry],
    ) -> Option<(&'static str, Reading, Instant)>,
) -> Vec<DeviceBattery> {
    let mut seen = HashSet::new();
    let mut devices = Vec::new();
    for entry in hid {
        let Some(spec) = profile(entry) else { continue };
        if seen.contains(entry.physical_key()) {
            continue;
        }
        let Some((name, (percent, status), last_seen)) = read(entry, &spec, hid) else {
            continue;
        };
        seen.insert(entry.physical_key());
        devices.push(DeviceBattery {
            id: entry.stable_id(format!("oem:{:04x}:{:04x}", entry.vid, entry.pid)),
            name: display_name(entry, &spec, name).into(),
            kind: spec.kind,
            connection: spec.connection,
            percent,
            status,
            container_id: entry.container_id.clone(),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen,
        });
    }
    devices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sc900_entry() -> HidDeviceEntry {
        HidDeviceEntry {
            path: Vec::new(),
            path_str: "mi_03".into(),
            vid: 0x093A,
            pid: 0x522C,
            usage_page: 0xFF05,
            usage: 1,
            input_len: 33,
            output_len: 33,
            feature_len: 9,
            product: "SC900PRO".into(),
            container_id: None,
        }
    }

    #[test]
    fn sc900_cli_history_is_time_bounded_and_receiver_specific() {
        let mut entry = sc900_entry();
        let mut history = crate::history::BatteryHistory::ephemeral();
        let key = format!(
            "device:hid:{:016x}",
            crate::hid_util::physical_id_hash("mi_03")
        );
        history.record_and_compute(
            &key,
            DeviceKind::Mouse,
            SC900_NAME,
            10_000,
            Some(77),
            ChargeStatus::Discharging,
        );
        assert_eq!(recent_sc900_level(&entry, &history, 10_180), Some(77));
        assert_eq!(recent_sc900_level(&entry, &history, 10_901), None);
        assert_eq!(recent_sc900_level(&entry, &history, 9_999), None);
        entry.container_id = Some("unrelated".into());
        assert_eq!(recent_sc900_level(&entry, &history, 10_180), None);
    }

    #[test]
    fn sc900_pro_matches_the_reported_receiver_and_excludes_shared_ids() {
        let mut entry = sc900_entry();
        let spec = profile(&entry).unwrap();
        assert_eq!(spec.kind, DeviceKind::Mouse);
        assert_eq!(spec.connection, ConnectionType::Wireless24G);
        entry.product = "Other mouse".into();
        assert!(!claims_collection(&entry));
        entry.product = "sc900pro".into();
        entry.pid = 0x622C;
        assert_eq!(profile(&entry).unwrap().connection, ConnectionType::Usb);
        entry.feature_len = 64;
        assert!(!claims_collection(&entry));
        entry.feature_len = 9;
        for page in [0xFF00, 0xFF01, 1] {
            entry.usage_page = page;
            assert!(!claims_collection(&entry));
        }
    }

    #[test]
    fn sc900_hardware_samples_from_issue_47() {
        let mut input = [0; 33];
        input[..3].copy_from_slice(&[9, 0x4D, 0x30]);
        assert_eq!(
            parse_sc900_pro(&input),
            Some((Some(77), ChargeStatus::Discharging))
        );
        input[..3].copy_from_slice(&[9, 0xC8, 0x36]);
        assert_eq!(
            parse_sc900_pro(&input),
            Some((Some(72), ChargeStatus::Charging))
        );
    }

    #[test]
    fn sc900_pro_validates_input_and_ignores_dpi_changes() {
        let mut report = [0; 33];
        report[0] = 9;
        for level in 1..=100 {
            for settings in [0x00, 0x12, 0x43] {
                report[2] = settings;
                report[1] = level;
                assert_eq!(
                    parse_sc900_pro(&report),
                    Some((Some(level), ChargeStatus::Discharging))
                );
                report[1] |= 0x80;
                let status = if level == 100 {
                    ChargeStatus::Full
                } else {
                    ChargeStatus::Charging
                };
                assert_eq!(parse_sc900_pro(&report), Some((Some(level), status)));
            }
        }
        for invalid in [0, 101, 127, 128, 229, 255] {
            report[1] = invalid;
            assert_eq!(parse_sc900_pro(&report), None);
        }
        report[1] = 57;
        assert_eq!(parse_sc900_pro(&report[..32]), None);
        report[0] = 8;
        assert_eq!(parse_sc900_pro(&report), None);
    }

    #[test]
    fn blk_decoding_uses_model_specific_states() {
        let mut packet = [0; 64];
        packet[..4].copy_from_slice(&[0x55, 0x65, 45, 2]);
        assert_eq!(
            parse_blk(Protocol::Xiberia, &packet),
            Some((Some(45), ChargeStatus::Discharging))
        );
        packet[3] = 0;
        assert_eq!(
            parse_blk(Protocol::Xiberia, &packet),
            Some((None, ChargeStatus::Charging))
        );
        assert_eq!(
            parse_blk(Protocol::Aula, &packet),
            Some((Some(45), ChargeStatus::Charging))
        );
        packet[2] = 1;
        assert_eq!(parse_blk(Protocol::Blk, &packet), None);
        assert_eq!(parse_blk(Protocol::Xiberia, &packet), None);
    }

    #[test]
    fn maxwell_requires_a_fresh_result_not_an_acknowledgement() {
        let reply = [7, 9, 0x80, 5, 0x5D, 5, 0, 0xD6, 0x0C, 0, 0, 71];
        assert_eq!(parse_maxwell(&reply), Some(71));
        let mut stale = reply;
        stale[1] = 0;
        assert_eq!(parse_maxwell(&stale), None);
        let mut ack = reply;
        ack[4] = 0x5B;
        assert_eq!(parse_maxwell(&ack), None);
    }

    #[test]
    fn split_areson_and_controller_packets_require_matching_status_frames() {
        let mut areson = [9, 4, 0, 0, 0, 2, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x3E];
        assert_eq!(
            parse_areson(&areson),
            Some((Some(80), ChargeStatus::Discharging))
        );
        areson[6] -= 1;
        assert_eq!(parse_areson(&areson), None);
        let mut pad = [0; 64];
        pad[..4].copy_from_slice(&[6, 14, 0x0A, 1]);
        pad[13] = 255;
        assert_eq!(parse_gamesir(&pad), Some((None, ChargeStatus::Charging)));
        pad[3] = 2;
        assert_eq!(parse_gamesir(&pad), None);
    }

    #[test]
    fn refuses_old_machenike_receiver_data_and_checks_rapoo_transport() {
        let mut reply = [0; 21];
        reply[..13].copy_from_slice(&[0x51, 6, 1, 0, 0x8A, 0x24, 0x4E, 0xFF, 5, 1, 9, 64, 0]);
        assert_eq!(
            parse_machenike(&reply, true),
            Some((Some(64), ChargeStatus::Discharging))
        );
        reply[10] = 1;
        assert_eq!(
            parse_machenike(&reply, true),
            Some((None, ChargeStatus::Sleeping))
        );
        assert_eq!(parse_machenike(&reply, false), None);
        let rapoo = [7, 0x20, 3, 0x20, 3, 0x20, 3, 1, 25];
        assert_eq!(
            parse_rapoo(&rapoo, true),
            Some((Some(25), ChargeStatus::Discharging))
        );
        assert_eq!(parse_rapoo(&rapoo, false), None);
    }

    #[test]
    fn rapoo_vt7_matches_receiver_and_decodes_issue_70_capture() {
        let entry = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_24ae&pid_1413&mi_01&col09#test".into(),
            vid: 0x24AE,
            pid: 0x1413,
            usage_page: 0xFF00,
            usage: 2,
            input_len: 19,
            output_len: 19,
            feature_len: 0,
            product: "Rapoo Gaming Device".into(),
            container_id: Some("rapoo-vt7".into()),
        };
        assert!(rapoo_receiver(&entry));
        let spec = profile(&entry).unwrap();
        assert_eq!(spec.name, "Rapoo VT7");
        assert_eq!(spec.kind, DeviceKind::Mouse);
        assert_eq!(spec.connection, ConnectionType::Wireless24G);

        // Exact passive report captured from issue #70 (100%, Discharging).
        let capture = [
            0x07, 0x10, 0x02, 0x80, 0x0C, 0x80, 0x0C, 0x01, 0x64, 0x00, 0x03, 0x01, 0x00, 0x13,
            0x46, 0x11, 0x00, 0x01, 0xAD,
        ];
        assert_eq!(
            parse_rapoo(&capture, true),
            Some((Some(100), ChargeStatus::Discharging))
        );
    }

    #[test]
    fn epomaker_rt80_matches_royuan_profile_and_decodes_reply() {
        let entry = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_3151&pid_5009&mi_02#test".into(),
            vid: 0x3151,
            pid: 0x5009,
            usage_page: 0xFFFF,
            usage: 2,
            input_len: 0,
            output_len: 0,
            feature_len: 65,
            product: "RT80".into(),
            container_id: Some("rt80".into()),
        };
        let spec = profile(&entry).unwrap();
        assert_eq!(spec.name, "EPOMAKER RT80");
        assert_eq!(spec.kind, DeviceKind::Keyboard);
        assert_eq!(spec.connection, ConnectionType::Wireless24G);

        let mut reply = [0u8; 65];
        reply[..7].copy_from_slice(&[0x00, 0x01, 82, 0x00, 0x00, 0x00, 0x01]);
        assert_eq!(
            parse_royuan(&reply),
            Some((Some(82), ChargeStatus::Unknown))
        );
        reply[6] = 0;
        assert_eq!(parse_royuan(&reply), None);
    }

    #[test]
    fn lift_and_pulsar_ignore_acknowledgements_and_invalid_fields() {
        let mut lift = [0; 65];
        lift[1..4].copy_from_slice(&[0x4E, 2, 0x97]);
        lift[18] = 91;
        lift[23] = 1;
        assert_eq!(parse_nzxt(&lift), Some((Some(91), ChargeStatus::Charging)));
        lift[2] = 0xE5;
        assert_eq!(parse_nzxt(&lift), None);
        assert_eq!(
            parse_pulsar_b4(&[0, 0xB4, 100, 0, 0, 0x84, 0x40, 1]),
            Some((Some(100), ChargeStatus::Full))
        );
        assert_eq!(parse_pulsar_b4(&[0, 0xB4, 101, 0, 0, 0x84, 0x40, 1]), None);
    }

    #[test]
    fn hyperx_mouse_protocols_keep_distinct_report_layouts() {
        assert_eq!(
            parse_hyperx_mouse(&[0, 0x51, 0, 0, 3, 74, 0], Protocol::Dart),
            Some((Some(74), ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_hyperx_mouse(&[0, 0x51, 0, 2, 0xEC, 5, 0], Protocol::Dart),
            Some((None, ChargeStatus::Sleeping))
        );
        assert_eq!(
            parse_hyperx_mouse(&[0, 0x51, 0, 0, 0, 70, 1], Protocol::HasteOriginal),
            Some((Some(70), ChargeStatus::Charging))
        );
        assert_eq!(
            parse_hyperx_mouse(&[0x51, 2, 65, 0], Protocol::Haste2),
            Some((Some(65), ChargeStatus::Discharging))
        );
        assert_eq!(parse_hyperx_mouse(&[0x51, 2, 65, 0], Protocol::Dart), None);
    }

    #[test]
    fn attack_shark_x11_reads_only_its_battery_reports() {
        assert_eq!(
            parse_attack_shark_x11(&[3, 0x55, 0x40, 1, 85]),
            Some((Some(85), ChargeStatus::Discharging))
        );
        assert_eq!(
            parse_attack_shark_x11(&[3, 0x55, 0x40, 2, 85]),
            Some((Some(85), ChargeStatus::Unknown))
        );
        assert_eq!(
            parse_attack_shark_x11(&[3, 0x55, 0x40, 3, 100]),
            Some((Some(100), ChargeStatus::Charging))
        );
        for invalid in [
            [3, 0x55, 1, 0, 0],
            [3, 0x4E, 0x40, 1, 85],
            [3, 0x55, 0x40, 1, 101],
            [3, 0x55, 0x40, 0, 85],
        ] {
            assert_eq!(parse_attack_shark_x11(&invalid), None);
        }
        assert_eq!(
            parse_attack_shark(&[3, 0x10, 0x40, 1, 0x0A]),
            Some(("Attack Shark X6", (Some(100), ChargeStatus::Discharging)))
        );
        assert_eq!(
            parse_attack_shark(&[3, 0x10, 0x40, 1, 0x09]),
            Some(("Attack Shark X6", (Some(90), ChargeStatus::Discharging)))
        );
        assert_eq!(
            parse_attack_shark(&[3, 0x10, 0x40, 3, 0x06]),
            Some(("Attack Shark X6", (Some(60), ChargeStatus::Charging)))
        );
        assert_eq!(
            parse_attack_shark(&[3, 0x10, 0x40, 2, 0x0A]),
            Some(("Attack Shark X6", (Some(100), ChargeStatus::Full)))
        );
        assert_eq!(parse_attack_shark_x6(&[3, 0x10, 0x40, 1, 11]), None);
    }

    #[test]
    fn attack_shark_x11_claims_only_read_only_battery_collection() {
        let mut entry = HidDeviceEntry {
            path: Vec::new(),
            path_str: "mi_02&col03".into(),
            vid: 0x1D57,
            pid: 0xFA60,
            usage_page: 0x000A,
            usage: 0,
            input_len: 5,
            output_len: 0,
            feature_len: 0,
            product: "2.4G Wireless Device".into(),
            container_id: None,
        };
        let spec = profile(&entry).expect("X11 receiver");
        assert_eq!(spec.connection, ConnectionType::Wireless24G);
        entry.pid = 0xFA55;
        assert_eq!(
            profile(&entry).expect("X11 USB").connection,
            ConnectionType::Usb
        );
        entry.pid = 0xFA61;
        assert_eq!(
            profile(&entry).expect("X6 USB").connection,
            ConnectionType::Usb
        );
        entry.path_str = "mi_02&col04".into();
        assert!(!claims_collection(&entry));
        entry.path_str = "mi_02&col03".into();
        entry.feature_len = 64;
        assert!(!claims_collection(&entry));
    }

    #[test]
    fn issue_22_battery_packets() {
        let mut keyboard = [0; 64];
        keyboard[..10].copy_from_slice(&[4, 0, 0, 0x1A, 6, 0, 0, 0, 86, 0]);
        assert_eq!(
            parse_rainy75(&keyboard),
            Some((Some(86), ChargeStatus::Discharging))
        );
        keyboard[4] = 3;
        assert_eq!(parse_rainy75(&keyboard), None);

        let mut headset = [0; 64];
        headset[..4].copy_from_slice(&[0x55, 0x65, 100, 4]);
        assert_eq!(
            parse_blk(Protocol::XiberiaK05S, &headset),
            Some((Some(100), ChargeStatus::Full))
        );
        headset[3] = 0x1A;
        assert_eq!(
            parse_blk(Protocol::XiberiaK05S, &headset),
            Some((None, ChargeStatus::Sleeping))
        );

        let mut mouse = [0; 65];
        mouse[0] = 0x11;
        for (dest, decoded) in mouse[1..13]
            .iter_mut()
            .zip([6u8, 0x53, 0x52, 0x20, 0x10, 1, 2, 3, 4, 9, 61, 0])
        {
            *dest = !decoded;
        }
        assert_eq!(
            parse_mchose_ax5(&mouse),
            Some((Some(61), ChargeStatus::Discharging))
        );
        mouse[10] = !1;
        assert_eq!(parse_mchose_ax5(&mouse), None);
    }

    #[test]
    fn mchose_v3_matches_a7_v3_collection_and_parses_4d_info() {
        let mut entry = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_3837&pid_1018&mi_02&col02#test".into(),
            vid: 0x3837,
            pid: 0x1018,
            usage_page: 0xFF01,
            usage: 0x0001,
            input_len: 64,
            output_len: 64,
            feature_len: 64,
            product: "MCHOSE A7 V3".into(),
            container_id: None,
        };
        let spec = profile(&entry).expect("MCHOSE A7 V3 should match");
        assert!(matches!(spec.protocol, Protocol::MchoseV3));
        assert_eq!(display_name(&entry, &spec, spec.name), "MCHOSE A7 V3");

        entry.usage_page = 0xFF0B;
        entry.input_len = 61;
        entry.output_len = 61;
        assert!(!claims_collection(&entry));

        let q = build_mchose_v3_info_query();
        assert_eq!(
            &q[..9],
            &[0x4D, 0x01, 0x01, 0x00, 0x00, 0x09, 0x00, 0x00, 0x08]
        );
        assert!(q[9..].iter().all(|&b| b == 0));

        // 0x0900 reply with 14-byte payload: connect=1, charge=0, battery=96%
        let mut ok = [0u8; 64];
        ok[..8].copy_from_slice(&[0x4D, 0x01, 0x01, 14, 0x00, 0x09, 0x00, 0x00]);
        ok[8 + 10] = 1;
        ok[8 + 11] = 0;
        ok[8 + 12] = 96;
        assert_eq!(
            parse_mchose_v3_info(&ok),
            Some(MchoseV3Reply::Reading((
                Some(96),
                ChargeStatus::Discharging
            )))
        );

        // Charging at 72%
        ok[8 + 11] = 1;
        ok[8 + 12] = 72;
        assert_eq!(
            parse_mchose_v3_info(&ok),
            Some(MchoseV3Reply::Reading((Some(72), ChargeStatus::Charging)))
        );

        // Full at 100%
        ok[8 + 12] = 100;
        assert_eq!(
            parse_mchose_v3_info(&ok),
            Some(MchoseV3Reply::Reading((Some(100), ChargeStatus::Full)))
        );

        // Disconnected / sleeping (connectStatus == 0)
        ok[8 + 10] = 0;
        assert_eq!(
            parse_mchose_v3_info(&ok),
            Some(MchoseV3Reply::Reading((None, ChargeStatus::Sleeping)))
        );

        // 1-byte 0xFF busy/sleeping reply
        let mut busy = [0u8; 64];
        busy[..9].copy_from_slice(&[0x4D, 0x01, 0x01, 1, 0x00, 0x09, 0x00, 0x00, 0xFF]);
        assert_eq!(
            parse_mchose_v3_info(&busy),
            Some(MchoseV3Reply::BusySleeping)
        );

        // Unsolicited 0x0600 push frame ignored
        let mut push = [0u8; 64];
        push[..8].copy_from_slice(&[0x4D, 0x01, 0x01, 14, 0x00, 0x06, 0x00, 0x00]);
        assert_eq!(parse_mchose_v3_info(&push), None);

        // Offset-1 buffer (if leading report ID byte is prepended)
        let mut off1 = [0u8; 65];
        ok[8 + 10] = 1;
        ok[8 + 11] = 0;
        ok[8 + 12] = 88;
        off1[1..].copy_from_slice(&ok);
        assert_eq!(
            parse_mchose_v3_info(&off1),
            Some(MchoseV3Reply::Reading((
                Some(88),
                ChargeStatus::Discharging
            )))
        );
    }

    #[test]
    fn issue_22_claims_only_the_reported_vendor_collections() {
        let mut entry = HidDeviceEntry {
            path: Vec::new(),
            path_str: "mi_02&col04".into(),
            vid: 0x320F,
            pid: 0x5088,
            usage_page: 0xFF1C,
            usage: 0x92,
            input_len: 64,
            output_len: 64,
            feature_len: 0,
            product: "Wireless Gaming Keyboard".into(),
            container_id: None,
        };
        assert!(claims_collection(&entry));
        entry.usage_page = 0xFFEF;
        assert!(!claims_collection(&entry));
        entry.vid = 0x36F9;
        entry.pid = 0xC001;
        entry.product = "K05S".into();
        entry.path_str = "mi_00&col05".into();
        entry.usage_page = 0xFF90;
        entry.usage = 1;
        assert!(claims_collection(&entry));
        entry.usage_page = 0xFF82;
        assert!(!claims_collection(&entry));
        entry.vid = 0x5253;
        entry.pid = 0x1020;
        entry.product = "MCHOSE AX5 V2".into();
        entry.path_str = "mi_02&col02".into();
        entry.usage_page = 0xFF01;
        entry.input_len = 65;
        entry.output_len = 65;
        entry.feature_len = 65;
        assert!(claims_collection(&entry));
        let ax5_spec = profile(&entry).unwrap();
        assert_eq!(
            display_name(&entry, &ax5_spec, ax5_spec.name),
            "MCHOSE AX5 V2"
        );

        entry.product = "MCHOSE L7 Ultra".into();
        assert!(claims_collection(&entry));
        let l7_spec = profile(&entry).unwrap();
        assert_eq!(
            display_name(&entry, &l7_spec, l7_spec.name),
            "MCHOSE L7 Ultra"
        );

        entry.product = String::new();
        assert!(claims_collection(&entry));
        let empty_spec = profile(&entry).unwrap();
        assert_eq!(
            display_name(&entry, &empty_spec, empty_spec.name),
            "MCHOSE Wireless Mouse"
        );

        entry.product = "Other Vendor Device".into();
        assert!(!claims_collection(&entry));

        entry.product = "MCHOSE L7 Ultra".into();
        entry.usage_page = 0xFF0B;
        assert!(!claims_collection(&entry));
    }

    #[test]
    fn cherry_and_roccat_ignore_unrelated_reports() {
        assert_eq!(
            parse_cherry(&[4, 0, 0, 0x1A, 0, 0, 0, 0, 92, 1]),
            Some((Some(92), ChargeStatus::Charging))
        );
        assert_eq!(parse_cherry(&[4, 0, 0, 0xAA, 0, 0, 0, 0, 92, 1]), None);
        assert_eq!(
            parse_roccat_kone(&[0, 0x90, 0x0A, 4, 0, 0, 55]),
            Some((Some(55), ChargeStatus::Unknown))
        );
        assert_eq!(
            parse_roccat_kone(&[0, 0x90, 0x0A, 3, 0, 0, 55]),
            Some((None, ChargeStatus::Sleeping))
        );
    }

    #[test]
    fn raigor_reads_only_the_battery_page_or_a_radio_announcement() {
        assert_eq!(
            parse_raigor(&[0xB5, 5, 0x94, 4, 0x35, 9, 64, 0x38]),
            Some((Some(64), ChargeStatus::Unknown))
        );
        assert_eq!(parse_raigor(&[0xB5, 5, 0x90, 4, 0x35, 9, 64, 0x38]), None);
        assert_eq!(
            parse_raigor(&[0xB5, 0x67, 0, 0, 0, 0, 0, 57]),
            Some((Some(57), ChargeStatus::Unknown))
        );
    }

    #[test]
    fn validates_framing_and_checksums() {
        let mut darkrim = [0, 0xFE, 3, 0x10, 0, 2, 0, 0, 3, 0, 1, 1, 0x28, 0x96, 0x0D];
        assert_eq!(
            parse_darkrim(&darkrim),
            Some((Some(40), ChargeStatus::Discharging))
        );
        darkrim[12] ^= 0x80;
        assert_eq!(parse_darkrim(&darkrim), None);
        assert_eq!(mousepix_value(&[3, 0x50, 0, 1, 2, 1, 0x5E], 2), Some(94));
        assert_eq!(mousepix_value(&[3, 0x50, 0, 2, 2, 1, 0x5E], 2), None);
        assert_eq!(vaxee_value(&[0x0E, 0xA5, 0x0B, 1, 1, 14], 0x0B), Some(14));
        assert_eq!(
            parse_inphic(&[3, 0x73, 0x41, 1, 100]),
            Some(("Inphic IN10R MAX", (Some(100), ChargeStatus::Discharging)))
        );
        let mut retro = [0; 64];
        retro[..5].copy_from_slice(&[2, 4, 3, 0x0A, 6]);
        retro[10] = 73;
        assert_eq!(retro_value(&retro, 0x0A, 6), Some(73));
        assert_eq!(retro_value(&retro, 0x0B, 1), None);
    }

    #[test]
    fn darkrim_jieli_supports_kai_titanium_and_multi_tlv() {
        let req = build_darkrim_request(3, 1, 1);
        assert_eq!(
            &req[1..14],
            &[0xFE, 3, 0x10, 0, 1, 0, 1, 2, 0, 1, 0, 0x9B, 0x15]
        );

        let mut reply = [0u8; 65];
        reply[1..16].copy_from_slice(&[
            0xFE, 0, 0x11, 0, 2, 0, 0, 6, 0, 0x06, 0x01, 0x04, 0x01, 0x01, 0x46,
        ]);
        let crc = crc16(&reply[1..16]).to_be_bytes();
        reply[16..18].copy_from_slice(&crc);
        assert_eq!(
            parse_darkrim_seq(&reply, 0),
            Some((Some(70), ChargeStatus::Discharging))
        );
        reply[15] ^= 0x01;
        assert_eq!(parse_darkrim_seq(&reply, 0), None);

        let dev = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_4c4a&pid_4558&mi_03#test".into(),
            vid: 0x4C4A,
            pid: 0x4558,
            usage_page: 0xFF02,
            usage: 0x0002,
            input_len: 65,
            output_len: 65,
            feature_len: 0,
            product: "KAI TITANIUM ULTRA_2.4G".into(),
            container_id: None,
        };
        let p = profile(&dev).expect("KAI TITANIUM ULTRA profile");
        assert_eq!(p.name, "Gamepower Kai Titanium Ultra");
        assert_eq!(p.kind, DeviceKind::Headset);
        assert_eq!(p.connection, ConnectionType::Wireless24G);
        assert!(matches!(p.protocol, Protocol::Darkrim));
    }

    #[test]
    fn zhuaudio_zg4_collection_and_reply_decoding() {
        let mut dev = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_3654&pid_5055&mi_04&col03#test".into(),
            vid: 0x3654,
            pid: 0x5055,
            usage_page: 0xFF05,
            usage: 0x0001,
            input_len: 64,
            output_len: 64,
            feature_len: 0,
            product: "ZhuAudio ZG4".into(),
            container_id: None,
        };
        let p = profile(&dev).expect("ZhuAudio ZG4 profile");
        assert_eq!(p.name, "ZhuAudio ZG4");
        assert_eq!(p.kind, DeviceKind::Headset);
        assert_eq!(p.connection, ConnectionType::Wireless24G);
        assert!(matches!(p.protocol, Protocol::ZhuAudio));

        for (up, u, in_len, out_len) in [
            (0x000B, 0x0005, 3, 3),
            (0x000C, 0x0001, 3, 0),
            (0xFF02, 0x0002, 65, 65),
            (0xFF02, 0x0002, 64, 64),
        ] {
            dev.usage_page = up;
            dev.usage = u;
            dev.input_len = in_len;
            dev.output_len = out_len;
            assert!(profile(&dev).is_none());
        }

        // ACK frame must be skipped.
        let mut ack = [0u8; 64];
        ack[..11].copy_from_slice(&[
            0xCE, 0xEA, 0x80, 0x00, 0x05, 0x00, 0xFF, 0x08, 0x01, 0xFC, 0xAA,
        ]);
        assert_eq!(parse_zhuaudio(&ack), None);

        let mut reply = [0u8; 64];
        reply[..14].copy_from_slice(&[
            0xCE, 0xEA, 0x80, 0x00, 0x08, 0x00, 0xFF, 0x08, 0x04, 0x07, 0x46, 0x00, 0x00, 0xAA,
        ]);
        assert_eq!(
            parse_zhuaudio(&reply),
            Some((Some(70), ChargeStatus::Discharging))
        );
        reply[10] = 0xC6;
        assert_eq!(
            parse_zhuaudio(&reply),
            Some((Some(70), ChargeStatus::Charging))
        );
        reply[10] = 0xD0;
        assert_eq!(
            parse_zhuaudio(&reply),
            Some((Some(80), ChargeStatus::Charging))
        );
        reply[10] = 0x64;
        assert_eq!(
            parse_zhuaudio(&reply),
            Some((Some(100), ChargeStatus::Discharging))
        );
        reply[10] = 0xE4;
        assert_eq!(
            parse_zhuaudio(&reply),
            Some((Some(100), ChargeStatus::Full))
        );
        // Command 0x0A behaves the same as 0x08.
        reply[7] = 0x0A;
        assert_eq!(
            parse_zhuaudio(&reply),
            Some((Some(100), ChargeStatus::Full))
        );
        // Reject out-of-range percentage (> 100).
        reply[10] = 0x65;
        assert_eq!(parse_zhuaudio(&reply), None);
        // Reject missing trailing 0xAA marker.
        reply[10] = 0x46;
        reply[13] = 0x00;
        assert_eq!(parse_zhuaudio(&reply), None);
    }

    #[test]
    fn cooler_master_collection_and_reply_decoding() {
        let mut dev = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_2516&pid_01b7&mi_03#test".into(),
            vid: 0x2516,
            pid: 0x01B7,
            usage_page: 0xFF0A,
            usage: 0x0001,
            input_len: 33,
            output_len: 33,
            feature_len: 0,
            product: "Cooler Master Mice Dongle".into(),
            container_id: None,
        };
        let p = profile(&dev).expect("Cooler Master dongle profile");
        assert_eq!(p.kind, DeviceKind::Mouse);
        assert_eq!(p.connection, ConnectionType::Wireless24G);
        assert!(matches!(p.protocol, Protocol::CoolerMaster));

        dev.path_str = r"\\?\hid#vid_2516&pid_01b7&mi_04#test".into();
        assert!(profile(&dev).is_none());

        dev.path_str = r"\\?\hid#vid_2516&pid_01b7&mi_03#test".into();
        dev.usage_page = 0x0001;
        assert!(profile(&dev).is_none());

        dev.usage_page = 0xFF0A;
        dev.input_len = 65;
        dev.output_len = 65;
        dev.pid = 0x0167;
        assert_eq!(
            profile(&dev).expect("MM731 USB").connection,
            ConnectionType::Usb
        );
        dev.pid = 0x0169;
        assert_eq!(
            profile(&dev).expect("MM712 USB").connection,
            ConnectionType::Usb
        );

        let mut report = [0u8; 33];
        report[..4].copy_from_slice(&[0x00, 0x47, 0x81, 0x70]);
        report[11..14].copy_from_slice(&[78, 0, 1]);
        assert_eq!(
            parse_cooler_master(0x01B7, &report),
            Some(("Cooler Master MM731", (Some(78), ChargeStatus::Discharging)))
        );

        report[3] = 0x50;
        report[11..14].copy_from_slice(&[64, 1, 0]);
        assert_eq!(
            parse_cooler_master(0x01B7, &report),
            Some(("Cooler Master MM712", (Some(64), ChargeStatus::Charging)))
        );

        report[11] = 100;
        assert_eq!(
            parse_cooler_master(0x01B7, &report),
            Some(("Cooler Master MM712", (Some(100), ChargeStatus::Full)))
        );

        report[11..13].copy_from_slice(&[0, 0]);
        assert_eq!(
            parse_cooler_master(0x01B7, &report),
            Some(("Cooler Master MM712", (None, ChargeStatus::Sleeping)))
        );

        report[11] = 101;
        assert_eq!(parse_cooler_master(0x01B7, &report), None);

        report[1] = 0x46;
        report[11] = 50;
        assert_eq!(parse_cooler_master(0x01B7, &report), None);
    }

    #[test]
    fn ninjutso_sora_v2_and_feature06_profiles_and_packets() {
        let mut dev = HidDeviceEntry {
            path: Vec::new(),
            path_str: r"\\?\hid#vid_1915&pid_ae1c&mi_01&col04#test".into(),
            vid: 0x1915,
            pid: 0xAE1C,
            usage_page: 0xFFA0,
            usage: 0x0001,
            input_len: 0,
            output_len: 0,
            feature_len: 704,
            product: "Ninjutso Sora V2".into(),
            container_id: None,
        };
        let p = profile(&dev).expect("Ninjutso Sora V2 mi_01&col04");
        assert_eq!(p.name, "Ninjutso Sora V2");
        assert_eq!(p.kind, DeviceKind::Mouse);
        assert_eq!(p.connection, ConnectionType::Wireless24G);
        assert!(claims_collection(&dev));

        // Other interfaces on 1915:AE1C must not be claimed.
        dev.path_str = r"\\?\hid#vid_1915&pid_ae1c&mi_00#test".into();
        dev.usage_page = 0x0001;
        dev.usage = 0x0002;
        dev.input_len = 7;
        dev.feature_len = 0;
        assert!(!claims_collection(&dev));

        dev.path_str = r"\\?\hid#vid_1915&pid_ae1c&mi_01&col03#test".into();
        dev.usage_page = 0x000C;
        dev.usage = 0x0001;
        dev.input_len = 3;
        dev.feature_len = 0;
        assert!(!claims_collection(&dev));

        // USB, 8K, Sprime PM1, Ten / Ten Air, and Sora V3 mappings.
        dev.usage_page = 0xFFA0;
        dev.usage = 0x0001;
        dev.feature_len = 32;
        dev.pid = 0xAE11;
        assert_eq!(
            profile(&dev).expect("Sora V2 USB").connection,
            ConnectionType::Usb
        );
        dev.pid = 0xAE8C;
        assert_eq!(
            profile(&dev).expect("Sora V2 8K").name,
            "Ninjutso Sora V2 8K"
        );
        dev.pid = 0xAC1C;
        assert_eq!(profile(&dev).expect("Sprime PM1").name, "Sprime PM1");

        dev.vid = 0x093A;
        dev.usage_page = 0xFF01;
        dev.usage = 0x0001;
        dev.feature_len = 16;
        dev.pid = 0xEB01;
        assert_eq!(
            profile(&dev).expect("Ten / Ten Air").name,
            "Ninjutso Ten / Ten Air"
        );
        dev.pid = 0xE020;
        assert_eq!(
            profile(&dev).expect("Ten / Ten Air USB").connection,
            ConnectionType::Usb
        );
        dev.pid = 0xEB02;
        assert_eq!(profile(&dev).expect("Sora V3").name, "Ninjutso Sora V3");
        dev.pid = 0xE010;
        assert_eq!(
            profile(&dev).expect("Sora V3 USB").connection,
            ConnectionType::Usb
        );

        // Sora V2 report 0x05 / command 0x15 parsing.
        let mut r = [0u8; 32];
        r[0] = 0x05;
        r[1] = 0x15;
        r[9] = 66;
        r[10] = 0;
        r[11] = 0;
        r[12] = 1;
        assert_eq!(
            parse_ninjutso_sora_v2(&r, false, false),
            Some((Some(66), ChargeStatus::Discharging))
        );

        r[9] = 45;
        r[10] = 1;
        assert_eq!(
            parse_ninjutso_sora_v2(&r, false, false),
            Some((Some(45), ChargeStatus::Charging))
        );

        r[9] = 66;
        r[10] = 0;
        r[12] = 0;
        assert_eq!(
            parse_ninjutso_sora_v2(&r, false, false),
            Some((None, ChargeStatus::Sleeping))
        );

        // USB cable reports online=0 and 0 means 100%.
        r[9] = 0;
        r[10] = 1;
        r[11] = 1;
        r[12] = 0;
        assert_eq!(
            parse_ninjutso_sora_v2(&r, true, false),
            Some((Some(100), ChargeStatus::Full))
        );

        // Reject malformed replies.
        assert_eq!(parse_ninjutso_sora_v2(&r[..12], false, false), None);
        let mut bad = r;
        bad[0] = 0x04;
        assert_eq!(parse_ninjutso_sora_v2(&bad, false, false), None);
        let mut bad = r;
        bad[1] = 0x16;
        assert_eq!(parse_ninjutso_sora_v2(&bad, false, false), None);
        let mut bad = r;
        bad[9] = 101;
        assert_eq!(parse_ninjutso_sora_v2(&bad, false, false), None);

        // Feature report 0x06 parsing.
        let mut f6 = [0u8; 16];
        f6[0] = 0x06;
        f6[1] = 0x12;
        f6[8] = 71;
        assert_eq!(parse_ninjutso_feature06(&f6, 0x12), Some(71));
        assert_eq!(parse_ninjutso_feature06(&f6, 0x13), None);
        assert_eq!(parse_ninjutso_feature06(&f6[..15], 0x12), None);
    }
}
