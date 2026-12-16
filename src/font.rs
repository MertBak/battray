use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{CreateFontW, HFONT, LF_FACESIZE, LOGFONTW};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CF_FORCEFONTEXIST, CF_INITTOLOGFONTSTRUCT, CF_NOSIZESEL, CF_NOSTYLESEL, CF_NOVERTFONTS,
    CF_SCALABLEONLY, CF_SCREENFONTS, CHOOSEFONTW, ChooseFontW,
};

pub const DEFAULT_FACE: &str = "Segoe UI";
pub const PRESETS: [&str; 6] = [
    DEFAULT_FACE,
    "Arial",
    "Tahoma",
    "Verdana",
    "Georgia",
    "Consolas",
];

pub fn family_name(name: &str) -> Option<&str> {
    let name = name.trim();
    (!name.is_empty()
        && !name.starts_with('@')
        && !name.chars().any(char::is_control)
        && name.encode_utf16().count() < LF_FACESIZE as usize)
        .then_some(name)
}

pub fn choose_family(owner: HWND, current: &str) -> Option<String> {
    unsafe {
        let mut log_font: LOGFONTW = zeroed();
        log_font.lfHeight = -13;
        log_font.lfCharSet = 1; // DEFAULT_CHARSET
        for (dest, unit) in log_font.lfFaceName.iter_mut().zip(current.encode_utf16()) {
            *dest = unit;
        }
        let mut dialog: CHOOSEFONTW = zeroed();
        dialog.lStructSize = size_of::<CHOOSEFONTW>() as u32;
        dialog.hwndOwner = owner;
        dialog.lpLogFont = &mut log_font;
        dialog.Flags = CF_SCREENFONTS
            | CF_INITTOLOGFONTSTRUCT
            | CF_FORCEFONTEXIST
            | CF_NOSIZESEL
            | CF_NOSTYLESEL
            | CF_NOVERTFONTS
            | CF_SCALABLEONLY;
        if ChooseFontW(&mut dialog) == 0 {
            return None;
        }
        let len = log_font
            .lfFaceName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(log_font.lfFaceName.len());
        let name = String::from_utf16(&log_font.lfFaceName[..len]).ok()?;
        family_name(&name).map(str::to_owned)
    }
}

pub fn create(face: &str, height_px: i32, weight: i32, quality: u32) -> HFONT {
    let face: Vec<u16> = face.encode_utf16().chain([0]).collect();
    unsafe {
        CreateFontW(
            -height_px,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            quality,
            0,
            face.as_ptr(),
        )
    }
}
