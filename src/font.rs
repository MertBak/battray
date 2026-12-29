use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, GetTextFaceW, HFONT, LF_FACESIZE,
    LOGFONTW, SelectObject,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CF_ENABLEHOOK, CF_FORCEFONTEXIST, CF_INITTOLOGFONTSTRUCT, CF_NOVERTFONTS, CF_SCALABLEONLY,
    CF_SCREENFONTS, CHOOSEFONTW, ChooseFontW,
};

use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetDlgItem, WM_INITDIALOG};

pub const DEFAULT_FACE: &str = "Segoe UI";
pub const PRESETS: [&str; 7] = [
    DEFAULT_FACE,
    "Arial",
    "Tahoma",
    "Verdana",
    "Georgia",
    "Consolas",
    "Microsoft YaHei UI",
];

pub fn family_name(name: &str) -> Option<&str> {
    let name = name.trim();
    (!name.is_empty()
        && !name.starts_with('@')
        && !name.chars().any(char::is_control)
        && name.encode_utf16().count() < LF_FACESIZE as usize)
        .then_some(name)
}

unsafe extern "system" fn family_dialog_hook(hwnd: HWND, msg: u32, _: WPARAM, _: LPARAM) -> usize {
    // Stock ChooseFont control IDs from dlgs.h (cmb2 and cmb3).
    if msg == WM_INITDIALOG {
        const STYLE_COMBO: i32 = 0x0471;
        const SIZE_COMBO: i32 = 0x0472;
        unsafe {
            EnableWindow(GetDlgItem(hwnd, STYLE_COMBO), 0);
            EnableWindow(GetDlgItem(hwnd, SIZE_COMBO), 0);
        }
    }
    0
}

pub fn choose_family(owner: HWND, current: &str) -> Option<String> {
    unsafe {
        let mut log_font: LOGFONTW = zeroed();
        log_font.lfHeight = -13;
        log_font.lfWeight = 400;
        log_font.lfCharSet = 1; // DEFAULT_CHARSET
        for (dest, unit) in log_font.lfFaceName[..LF_FACESIZE as usize - 1]
            .iter_mut()
            .zip(current.encode_utf16())
        {
            *dest = unit;
        }
        let mut dialog: CHOOSEFONTW = zeroed();
        dialog.lStructSize = size_of::<CHOOSEFONTW>() as u32;
        dialog.hwndOwner = owner;
        dialog.lpLogFont = &mut log_font;
        dialog.lpfnHook = Some(family_dialog_hook);
        dialog.Flags = CF_SCREENFONTS
            | CF_INITTOLOGFONTSTRUCT
            | CF_FORCEFONTEXIST
            | CF_ENABLEHOOK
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

/// Returns `face` when GDI can actually select a font with that family name,
/// otherwise the default interface face. RustyFiles can offer fonts it ships
/// privately (not installed system-wide); handing those to GDI silently picks
/// an arbitrary substitute, which looks broken next to RustyFiles.
pub fn resolve_available(face: &str) -> String {
    let Some(name) = family_name(face) else {
        return DEFAULT_FACE.to_owned();
    };
    if name.eq_ignore_ascii_case(DEFAULT_FACE) {
        return DEFAULT_FACE.to_owned();
    }
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let key = name.to_ascii_lowercase();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(&installed) = guard.get(&key)
    {
        return if installed {
            name.to_owned()
        } else {
            DEFAULT_FACE.to_owned()
        };
    }
    let installed = unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            true
        } else {
            let font = create(name, 16, 400, 0);
            let ok = if font.is_null() {
                false
            } else {
                let old = SelectObject(dc, font);
                let mut buf = [0u16; 64];
                let n = GetTextFaceW(dc, buf.len() as i32, buf.as_mut_ptr());
                if !old.is_null() && old as isize != -1 {
                    SelectObject(dc, old);
                }
                DeleteObject(font);
                if n > 0 {
                    let used = (n as usize).saturating_sub(1).min(buf.len());
                    let actual = String::from_utf16_lossy(&buf[..used]);
                    actual.eq_ignore_ascii_case(name)
                } else {
                    false
                }
            };
            DeleteDC(dc);
            ok
        }
    };
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, installed);
    }
    if installed {
        name.to_owned()
    } else {
        DEFAULT_FACE.to_owned()
    }
}
