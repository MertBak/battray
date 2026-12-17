use std::collections::{HashMap, HashSet};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_NCRENDERING_ENABLED, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, Arc, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, ClientToScreen, CreateCompatibleDC, CreateDIBSection, CreatePen,
    CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, Ellipse, EnumDisplayMonitors,
    FW_SEMIBOLD, GetDC, GetMonitorInfoW, GetStockObject, GetTextExtentPoint32W, GetWindowRgnBox,
    HDC, HMONITOR, HOLLOW_BRUSH, LineTo, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
    MonitorFromWindow, MoveToEx, PS_SOLID, ReleaseDC, RoundRect, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, FindWindowExW, GA_PARENT,
    GW_CHILD, GW_HWNDNEXT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GWLP_USERDATA, GetAncestor,
    GetClassNameW, GetClientRect, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, HWND_TOP, HWND_TOPMOST, IDC_HAND,
    IsWindow, IsWindowVisible, KillTimer, LoadCursorW, PostMessageW, RegisterClassW, SW_HIDE,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetCursor, SetParent, SetTimer, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, ShowWindow,
    ULW_ALPHA, UpdateLayeredWindow, WINDOWPOS, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONUP, WM_TIMER, WM_WINDOWPOSCHANGING, WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{
    AppConfig, TaskbarPosition, TaskbarScale, TaskbarStyle, is_system_light_theme,
};
use crate::i18n::{format_charge_eta, format_duration_short, format_eta, format_percent, tr};
use crate::icon::battery_bar_rgb;
use crate::model::{ChargeStatus, DeviceBattery, DeviceKind};

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_HOVER_TIP: usize = 101;
const SW_SHOWNOACTIVATE: i32 = 4;

pub const WM_APP_BAR_LEFT_CLICK: u32 = 0x8000 + 30;
pub const WM_APP_BAR_RIGHT_CLICK: u32 = 0x8000 + 31;
pub const WM_APP_BAR_MIDDLE_CLICK: u32 = 0x8000 + 32;

const BAR_CLASS_NAME: &str = "BatTrayTaskbarWidgetClass";
const TIP_CLASS_NAME: &str = "BatTrayHoverTipClass";

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Premultiplied 32-bit BGRA software canvas for crisp per-pixel transparent rendering.
struct Canvas {
    w: i32,
    h: i32,
    /// BGRA bytes (premultiplied alpha)
    buf: Vec<u8>,
}

impl Canvas {
    fn new(w: i32, h: i32) -> Self {
        Self {
            w,
            h,
            buf: vec![0u8; (w * h * 4) as usize],
        }
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8, a: u8) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a == 0 {
            return;
        }
        let off = ((y * self.w + x) * 4) as usize;
        let sa = a as u32;
        let inv = 255 - sa;

        let sr = (r as u32 * sa + 127) / 255;
        let sg = (g as u32 * sa + 127) / 255;
        let sb = (b as u32 * sa + 127) / 255;

        let db = self.buf[off] as u32;
        let dg = self.buf[off + 1] as u32;
        let dr = self.buf[off + 2] as u32;
        let da = self.buf[off + 3] as u32;

        self.buf[off] = (sb + (db * inv + 127) / 255).min(255) as u8;
        self.buf[off + 1] = (sg + (dg * inv + 127) / 255).min(255) as u8;
        self.buf[off + 2] = (sr + (dr * inv + 127) / 255).min(255) as u8;
        self.buf[off + 3] = (sa + (da * inv + 127) / 255).min(255) as u8;
    }

    /// Anti-aliased rounded rectangle using signed distance field coverage.
    #[allow(clippy::too_many_arguments)]
    fn fill_rounded_rect(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        radius: f32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    ) {
        let half_w = (x1 - x0) * 0.5;
        let half_h = (y1 - y0) * 0.5;
        if half_w <= 0.0 || half_h <= 0.0 {
            return;
        }
        let rad = radius.min(half_w).min(half_h);
        let cx = x0 + half_w;
        let cy = y0 + half_h;
        let bx = half_w - rad;
        let by = half_h - rad;

        let min_x = (x0.floor() as i32 - 1).max(0);
        let max_x = (x1.ceil() as i32 + 1).min(self.w - 1);
        let min_y = (y0.floor() as i32 - 1).max(0);
        let max_y = (y1.ceil() as i32 + 1).min(self.h - 1);

        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let dx = ((px as f32 + 0.5) - cx).abs() - bx;
                let dy = ((py as f32 + 0.5) - cy).abs() - by;
                let outside = (dx.max(0.0).hypot(dy.max(0.0))) + dx.max(dy).min(0.0) - rad;
                let cov = (0.5 - outside).clamp(0.0, 1.0);
                if cov > 0.004 {
                    let pa = ((a as f32) * cov).round() as u8;
                    self.blend_px(px, py, r, g, b, pa);
                }
            }
        }
    }

    /// Anti-aliased 1px rounded outline stroke.
    #[allow(clippy::too_many_arguments)]
    fn stroke_rounded_rect(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        radius: f32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    ) {
        let half_w = (x1 - x0) * 0.5;
        let half_h = (y1 - y0) * 0.5;
        if half_w <= 0.0 || half_h <= 0.0 {
            return;
        }
        let rad = radius.min(half_w).min(half_h);
        let cx = x0 + half_w;
        let cy = y0 + half_h;
        let bx = half_w - rad;
        let by = half_h - rad;

        let min_x = (x0.floor() as i32 - 1).max(0);
        let max_x = (x1.ceil() as i32 + 1).min(self.w - 1);
        let min_y = (y0.floor() as i32 - 1).max(0);
        let max_y = (y1.ceil() as i32 + 1).min(self.h - 1);

        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let dx = ((px as f32 + 0.5) - cx).abs() - bx;
                let dy = ((py as f32 + 0.5) - cy).abs() - by;
                let sdf = (dx.max(0.0).hypot(dy.max(0.0))) + dx.max(dy).min(0.0) - rad;
                let dist_to_edge = (sdf + 0.5).abs();
                let cov = (1.0 - dist_to_edge).clamp(0.0, 1.0);
                if cov > 0.004 {
                    let pa = ((a as f32) * cov).round() as u8;
                    self.blend_px(px, py, r, g, b, pa);
                }
            }
        }
    }

    /// Per-pixel SDF anti-aliased translucent glass capsule with top-half sheen and specular rim.
    #[allow(clippy::too_many_arguments)]
    fn draw_glass_capsule(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        radius: f32,
        light: bool,
        glass_effect: bool,
    ) {
        let half_w = (x1 - x0) * 0.5;
        let half_h = (y1 - y0) * 0.5;
        if half_w <= 0.0 || half_h <= 0.0 {
            return;
        }
        let rad = radius.min(half_w).min(half_h);
        let cx = x0 + half_w;
        let cy = y0 + half_h;
        let bx = half_w - rad;
        let by = half_h - rad;
        let height = (y1 - y0).max(1.0);

        let (br, bg, bb, base_a) = if light {
            (
                246u8,
                248u8,
                252u8,
                if glass_effect { 156.0f32 } else { 204.0f32 },
            )
        } else {
            (
                14u8,
                15u8,
                20u8,
                if glass_effect { 122.0f32 } else { 168.0f32 },
            )
        };

        let min_x = (x0.floor() as i32 - 1).max(0);
        let max_x = (x1.ceil() as i32 + 1).min(self.w - 1);
        let min_y = (y0.floor() as i32 - 1).max(0);
        let max_y = (y1.ceil() as i32 + 1).min(self.h - 1);

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            let rel_y = ((fy - y0) / height).clamp(0.0, 1.0);
            let sheen_t = (1.0 - rel_y / 0.45).clamp(0.0, 1.0);
            let sheen_a = if light {
                48.0 * sheen_t
            } else {
                18.0 * sheen_t
            };

            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let dx = (fx - cx).abs() - bx;
                let dy = (fy - cy).abs() - by;
                let sdf = (dx.max(0.0).hypot(dy.max(0.0))) + dx.max(dy).min(0.0) - rad;

                let fill_cov = (0.5 - sdf).clamp(0.0, 1.0);
                if fill_cov > 0.004 {
                    self.blend_px(px, py, br, bg, bb, (base_a * fill_cov).round() as u8);
                    if sheen_a > 0.5 {
                        self.blend_px(px, py, 255, 255, 255, (sheen_a * fill_cov).round() as u8);
                    }
                }

                let rim_cov = (1.0 - (sdf + 0.5).abs()).clamp(0.0, 1.0);
                if rim_cov > 0.004 {
                    if light {
                        let top_rim = 140.0 * (1.0 - rel_y).clamp(0.0, 1.0);
                        if top_rim > 1.0 {
                            self.blend_px(px, py, 255, 255, 255, (top_rim * rim_cov).round() as u8);
                        }
                        self.blend_px(px, py, 0, 0, 0, (26.0 * rim_cov).round() as u8);
                    } else {
                        let rim_a = 30.0 + 24.0 * (1.0 - rel_y);
                        self.blend_px(px, py, 255, 255, 255, (rim_a * rim_cov).round() as u8);
                    }
                }
            }
        }
    }

    /// Composite a grayscale alpha coverage mask rendered by GDI (black bg, white fg)
    /// onto our premultiplied RGBA canvas in the exact target color.
    #[allow(clippy::too_many_arguments)]
    fn blit_mask_rect(
        &mut self,
        mask_bgra: &[u8],
        mask_w: i32,
        mask_h: i32,
        dst_x: i32,
        dst_y: i32,
        r: u8,
        g: u8,
        b: u8,
        opacity: u8,
    ) {
        if mask_w <= 0 || mask_h <= 0 {
            return;
        }
        let needed = (mask_w as usize)
            .saturating_mul(mask_h as usize)
            .saturating_mul(4);
        if mask_bgra.len() < needed {
            return;
        }
        let op = opacity as u32;
        for y in 0..mask_h {
            for x in 0..mask_w {
                let off = ((y * mask_w + x) * 4) as usize;
                // Average luminance of white-on-black GDI output gives smooth alpha coverage
                let lum = mask_bgra[off + 1] as u32;
                if lum > 0 {
                    let a = ((lum * op + 127) / 255) as u8;
                    self.blend_px(dst_x + x, dst_y + y, r, g, b, a);
                }
            }
        }
    }
}

/// Render GDI drawing commands in white-on-black into a temporary top-down DIB and return BGRA bytes.
/// Used to extract clean anti-aliased alpha masks for Segoe UI text and crisp 2x-supersampled vector icons!
unsafe fn render_gdi_mask<F: FnOnce(*mut std::ffi::c_void, i32, i32)>(
    w: i32,
    h: i32,
    draw: F,
) -> Vec<u8> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    unsafe {
        let screen_dc = GetDC(null_mut());
        let mem_dc = CreateCompatibleDC(screen_dc);
        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut std::ffi::c_void = null_mut();
        let hbm = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        ReleaseDC(null_mut(), screen_dc);
        if hbm.is_null() || bits.is_null() {
            DeleteDC(mem_dc);
            return Vec::new();
        }

        let old_bm = SelectObject(mem_dc, hbm);
        let byte_len = (w * h * 4) as usize;
        std::ptr::write_bytes(bits as *mut u8, 0, byte_len);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        draw(mem_dc, w, h);

        let out = std::slice::from_raw_parts(bits as *const u8, byte_len).to_vec();
        SelectObject(mem_dc, old_bm);
        DeleteObject(hbm);
        DeleteDC(mem_dc);
        out
    }
}

/// Downsample a 2x-supersampled grayscale mask into a smooth 1x anti-aliased mask.
fn downsample_2x(src: &[u8], w2: i32, h2: i32) -> Vec<u8> {
    if w2 < 2 || h2 < 2 {
        return Vec::new();
    }
    let needed = (w2 as usize).saturating_mul(h2 as usize).saturating_mul(4);
    if src.len() < needed {
        return Vec::new();
    }
    let w = w2 / 2;
    let h = h2 / 2;
    let mut dst = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let off = (((y * 2 + dy) * w2 + (x * 2 + dx)) * 4) as usize;
                    sum += src[off + 1] as u32;
                }
            }
            let avg = (sum / 4) as u8;
            let doff = ((y * w + x) * 4) as usize;
            dst[doff] = avg;
            dst[doff + 1] = avg;
            dst[doff + 2] = avg;
            dst[doff + 3] = 255;
        }
    }
    dst
}

/// Render a 2x-supersampled crisp vector device icon (Mouse / Headset / Gamepad / Bluetooth / etc.)
fn render_icon_mask(icon_px: i32, kind: DeviceKind) -> Vec<u8> {
    let w2 = icon_px * 2;
    let h2 = icon_px * 2;
    let raw2 = unsafe {
        render_gdi_mask(w2, h2, |hdc, w, h| {
            let cx = w / 2;
            let cy = h / 2;
            let s = |v: i32| ((v as f32) * (w as f32) / 36.0).round() as i32;
            let white = 0x00FFFFFFu32;
            let stroke = s(3).max(2);
            let pen = CreatePen(PS_SOLID, stroke, white);
            let fill = CreateSolidBrush(white);
            let hollow = GetStockObject(HOLLOW_BRUSH);
            let old_p = SelectObject(hdc, pen);
            let old_b = SelectObject(hdc, hollow);

            match kind {
                DeviceKind::Mouse => {
                    // Sleek wireless mouse silhouette + scroll wheel
                    RoundRect(
                        hdc,
                        cx - s(9),
                        cy - s(13),
                        cx + s(9),
                        cy + s(13),
                        s(16),
                        s(16),
                    );
                    MoveToEx(hdc, cx, cy - s(8), null_mut());
                    LineTo(hdc, cx, cy - s(2));
                }
                DeviceKind::Headset => {
                    // Top headband arc + rounded earcups
                    Arc(
                        hdc,
                        cx - s(12),
                        cy - s(12),
                        cx + s(12),
                        cy + s(10),
                        cx + s(12),
                        cy - s(1),
                        cx - s(12),
                        cy - s(1),
                    );
                    SelectObject(hdc, fill);
                    RoundRect(
                        hdc,
                        cx - s(14),
                        cy - s(1),
                        cx - s(8),
                        cy + s(11),
                        s(5),
                        s(5),
                    );
                    RoundRect(
                        hdc,
                        cx + s(8),
                        cy - s(1),
                        cx + s(14),
                        cy + s(11),
                        s(5),
                        s(5),
                    );
                }
                DeviceKind::Gamepad => {
                    // Gamepad contour + D-pad + face buttons
                    RoundRect(
                        hdc,
                        cx - s(14),
                        cy - s(8),
                        cx + s(14),
                        cy + s(9),
                        s(13),
                        s(13),
                    );
                    MoveToEx(hdc, cx - s(10), cy, null_mut());
                    LineTo(hdc, cx - s(3), cy);
                    MoveToEx(hdc, cx - s(7), cy - s(3), null_mut());
                    LineTo(hdc, cx - s(7), cy + s(4));
                    SelectObject(hdc, fill);
                    Ellipse(hdc, cx + s(3), cy - s(4), cx + s(8), cy + s(1));
                    Ellipse(hdc, cx + s(7), cy + s(1), cx + s(12), cy + s(6));
                }
                DeviceKind::Keyboard => {
                    RoundRect(
                        hdc,
                        cx - s(14),
                        cy - s(8),
                        cx + s(14),
                        cy + s(8),
                        s(5),
                        s(5),
                    );
                    MoveToEx(hdc, cx - s(9), cy - s(2), null_mut());
                    LineTo(hdc, cx + s(9), cy - s(2));
                    MoveToEx(hdc, cx - s(6), cy + s(3), null_mut());
                    LineTo(hdc, cx + s(6), cy + s(3));
                }
                DeviceKind::Speaker => {
                    RoundRect(
                        hdc,
                        cx - s(9),
                        cy - s(12),
                        cx + s(9),
                        cy + s(12),
                        s(5),
                        s(5),
                    );
                    Ellipse(hdc, cx - s(5), cy, cx + s(5), cy + s(9));
                    SelectObject(hdc, fill);
                    Ellipse(hdc, cx - s(2), cy - s(8), cx + s(2), cy - s(4));
                }
                DeviceKind::Phone => {
                    RoundRect(
                        hdc,
                        cx - s(8),
                        cy - s(13),
                        cx + s(8),
                        cy + s(13),
                        s(5),
                        s(5),
                    );
                    MoveToEx(hdc, cx - s(3), cy + s(9), null_mut());
                    LineTo(hdc, cx + s(3), cy + s(9));
                }
                DeviceKind::Bluetooth => {
                    MoveToEx(hdc, cx - s(6), cy - s(6), null_mut());
                    LineTo(hdc, cx + s(6), cy + s(6));
                    LineTo(hdc, cx, cy + s(12));
                    LineTo(hdc, cx, cy - s(12));
                    LineTo(hdc, cx + s(6), cy - s(6));
                    LineTo(hdc, cx - s(6), cy + s(6));
                }
                DeviceKind::Laptop => {
                    RoundRect(hdc, cx - s(9), cy - s(8), cx + s(9), cy + s(4), s(3), s(3));
                    MoveToEx(hdc, cx - s(12), cy + s(7), null_mut());
                    LineTo(hdc, cx + s(12), cy + s(7));
                }
                DeviceKind::Ups => {
                    RoundRect(
                        hdc,
                        cx - s(8),
                        cy - s(10),
                        cx + s(8),
                        cy + s(10),
                        s(4),
                        s(4),
                    );
                    MoveToEx(hdc, cx + s(1), cy - s(6), null_mut());
                    LineTo(hdc, cx - s(3), cy);
                    LineTo(hdc, cx + s(2), cy);
                    LineTo(hdc, cx - s(1), cy + s(6));
                }
            }

            SelectObject(hdc, old_p);
            SelectObject(hdc, old_b);
            DeleteObject(pen);
            DeleteObject(fill);
        })
    };
    downsample_2x(&raw2, w2, h2)
}

fn render_text_mask(
    w: i32,
    h: i32,
    font_px: i32,
    text: &str,
    centered: bool,
    face: &str,
    fit_number: bool,
) -> Vec<u8> {
    let text_w = to_wide(text);
    let len = (text_w.len() - 1) as i32;
    unsafe {
        render_gdi_mask(w, h, |hdc, cw, ch| {
            let create =
                |px| crate::font::create(face, px, FW_SEMIBOLD as i32, ANTIALIASED_QUALITY as u32);
            let mut font = create(font_px);
            let old_f = SelectObject(hdc, font);
            let mut width: SIZE = zeroed();
            if fit_number
                && GetTextExtentPoint32W(hdc, text_w.as_ptr(), len, &mut width) != 0
                && width.cx > cw
            {
                let smaller = create((font_px * cw / width.cx).max(1));
                if !smaller.is_null() {
                    SelectObject(hdc, smaller);
                    DeleteObject(font);
                    font = smaller;
                }
            }
            SetTextColor(hdc, 0x00FFFFFF);
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: cw,
                bottom: ch,
            };
            let align = if centered { DT_CENTER } else { DT_LEFT };
            DrawTextW(
                hdc,
                text_w.as_ptr(),
                len,
                &mut rc,
                align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(hdc, old_f);
            DeleteObject(font);
        })
    }
}

/// Measure a single line with the same GDI font used by the hover tooltip.
/// This avoids underestimating CJK glyphs, which are wider than Latin characters.
fn measure_text_width(text: &str, font_px: i32, face: &str) -> i32 {
    let wide = to_wide(text);
    let len = (wide.len() - 1) as i32;
    if len <= 0 {
        return 0;
    }
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return text.chars().count() as i32 * font_px;
        }
        let font = crate::font::create(
            face,
            font_px,
            FW_SEMIBOLD as i32,
            ANTIALIASED_QUALITY as u32,
        );
        if font.is_null() {
            DeleteDC(dc);
            return text.chars().count() as i32 * font_px;
        }
        let old = SelectObject(dc, font);
        let mut size: SIZE = zeroed();
        let ok = GetTextExtentPoint32W(dc, wide.as_ptr(), len, &mut size) != 0;
        SelectObject(dc, old);
        DeleteObject(font);
        DeleteDC(dc);
        if ok {
            size.cx
        } else {
            text.chars().count() as i32 * font_px
        }
    }
}

struct BarState {
    owner_hwnd: HWND,
    docked_parent: HWND,
    devices: Vec<DeviceBattery>,
    device_captions: Vec<Option<String>>,
    layout_count: usize,
    enabled: bool,
    style: TaskbarStyle,
    monochrome: bool,
    low_battery_threshold: u8,
    device_thresholds: HashMap<String, u8>,
    position: TaskbarPosition,
    offset_px: i32,
    monitor_idx: u8,
    bar_scale: TaskbarScale,
    ui_font: String,
    effective_scale: f32,
    has_backdrop: bool,
    dock_edge: DockEdge,
    pill_bg: bool,
    glass_effect: bool,
    pulse_phase: bool,
    visible: bool,
    hovered_chip: Option<usize>,
    tracking_mouse: bool,
    chip_rects: Vec<RECT>,
    last_w: i32,
    last_h: i32,
    last_x: i32,
    last_y: i32,
    last_light: bool,
    last_style: TaskbarStyle,
    last_monochrome: bool,
    last_low_thresh: u8,
    last_position: TaskbarPosition,
    last_offset_px: i32,
    last_monitor: u8,
    last_scale: TaskbarScale,
    last_effective_scale_pct: i32,
    last_has_backdrop: bool,
    last_dock_edge: DockEdge,
    last_pill_bg: bool,
    last_glass_effect: bool,
    tip_hwnd: HWND,
    tip_visible: bool,
}

pub struct TaskbarWidget {
    pub hwnd: HWND,
    state: Box<BarState>,
}

impl TaskbarWidget {
    pub fn new(owner_hwnd: HWND, enabled: bool) -> Option<Self> {
        unsafe {
            let hinst = GetModuleHandleW(null());
            let class_w = to_wide(BAR_CLASS_NAME);
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(bar_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_HAND),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_w.as_ptr(),
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                class_w.as_ptr(),
                to_wide("BatTrayBar").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if hwnd.is_null() {
                return None;
            }

            // The first redraw selects a specific monitor before choosing the shell.
            let docked_parent = null_mut();

            let tip_class_w = to_wide(TIP_CLASS_NAME);
            let tip_wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(DefWindowProcW),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: tip_class_w.as_ptr(),
            };
            RegisterClassW(&tip_wc);
            let tip_hwnd = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_LAYERED,
                tip_class_w.as_ptr(),
                to_wide("BatTrayTip").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );

            let mut state = Box::new(BarState {
                owner_hwnd,
                docked_parent,
                devices: Vec::new(),
                device_captions: Vec::new(),
                layout_count: 0,
                enabled,
                style: TaskbarStyle::Full,
                monochrome: false,
                low_battery_threshold: 20,
                device_thresholds: HashMap::new(),
                position: TaskbarPosition::Right,
                offset_px: 0,
                monitor_idx: 0,
                bar_scale: TaskbarScale::Normal,
                ui_font: crate::font::DEFAULT_FACE.to_owned(),
                effective_scale: 1.0,
                has_backdrop: true,
                dock_edge: DockEdge::Bottom,
                pill_bg: true,
                glass_effect: false,
                pulse_phase: false,
                visible: false,
                hovered_chip: None,
                tracking_mouse: false,
                chip_rects: Vec::new(),
                last_w: 0,
                last_h: 0,
                last_x: i32::MIN,
                last_y: i32::MIN,
                last_light: is_system_light_theme(),
                last_style: TaskbarStyle::Full,
                last_monochrome: false,
                last_low_thresh: 20,
                last_position: TaskbarPosition::Right,
                last_offset_px: 0,
                last_monitor: 0,
                last_scale: TaskbarScale::Normal,
                last_effective_scale_pct: 100,
                last_has_backdrop: true,
                last_dock_edge: DockEdge::Bottom,
                last_pill_bg: true,
                last_glass_effect: false,
                tip_hwnd,
                tip_visible: false,
            });

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut BarState) as isize);

            Some(Self { hwnd, state })
        }
    }

    pub fn is_alive(&self) -> bool {
        !self.hwnd.is_null() && unsafe { IsWindow(self.hwnd) != 0 }
    }

    pub fn set_appearance(&mut self, config: &AppConfig) {
        self.state.enabled = config.show_taskbar_bar;
        self.state.style = config.taskbar_style;
        self.state.bar_scale = config.taskbar_scale;
        self.state.ui_font.clone_from(&config.ui_font);
        self.state.pill_bg = config.taskbar_pill_bg;
        self.state.glass_effect = config.glass_effect;
        self.state.monochrome = config.monochrome_bar;
        self.state.low_battery_threshold = config.low_battery_threshold;
        self.state
            .device_thresholds
            .clone_from(&config.device_thresholds);
        self.state.position = config.taskbar_position;
        self.state.offset_px = config.taskbar_offset_px.clamp(-200, 200);
        self.state.monitor_idx = config.taskbar_monitor;
        if config.show_taskbar_bar {
            self.redraw_and_anchor(true);
        } else {
            self.hide();
        }
    }

    pub fn update_devices(&mut self, devices: &[DeviceBattery]) {
        self.state.device_captions = device_captions(&devices[..devices.len().min(5)]);
        self.state.devices = devices.to_vec();
        self.redraw_and_anchor(true);
        if self.state.tip_visible {
            if let Some(idx) = self.state.hovered_chip
                && idx < self.state.devices.len()
            {
                show_hover_tooltip(self.hwnd, &mut self.state, idx);
            } else {
                hide_hover_tooltip(self.hwnd, &mut self.state);
            }
        }
    }

    pub fn tick_anchor(&mut self) {
        if !self.state.enabled || !self.is_alive() {
            return;
        }
        let light = is_system_light_theme();
        let theme_changed = light != self.state.last_light;
        let has_critical = self
            .state
            .devices
            .iter()
            .take(self.state.layout_count)
            .any(|d| {
                !d.is_charging() && !d.is_inactive() && matches!(d.percent, Some(p) if p <= 10)
            });
        if has_critical {
            self.state.pulse_phase = !self.state.pulse_phase;
        } else {
            self.state.pulse_phase = false;
        }
        self.redraw_and_anchor(theme_changed || has_critical);
    }

    /// Ultra-fast Z-order guard triggered immediately by WinEvent hook.
    pub fn reassert_zorder(&mut self) {
        if !self.state.enabled || !self.is_alive() {
            return;
        }
        if !self.state.docked_parent.is_null() {
            unsafe {
                if IsWindow(self.state.docked_parent) != 0
                    && GetWindow(self.state.docked_parent, GW_CHILD) != self.hwnd
                {
                    SetWindowPos(
                        self.hwnd,
                        HWND_TOP,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
            }
            return;
        }
        let Some(anchor) = find_taskbar_for_monitor(self.state.monitor_idx) else {
            self.hide();
            return;
        };
        if anchor.is_explorer {
            if is_fullscreen_active(anchor.hwnd) || is_taskbar_hidden(anchor.hwnd, &anchor.tb_rc) {
                self.hide();
                return;
            }
        } else if is_fullscreen_active(anchor.hwnd) {
            self.hide();
            return;
        }
        if !self.state.visible {
            self.redraw_and_anchor(false);
            return;
        }
        if anchor.hwnd.is_null() || !is_window_above(self.hwnd, anchor.hwnd) {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
        }
    }

    pub fn hide(&mut self) {
        hide_hover_tooltip(self.hwnd, &mut self.state);
        if self.state.visible && self.is_alive() {
            self.state.visible = false;
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn is_visible(&self) -> bool {
        self.is_alive() && unsafe { IsWindowVisible(self.hwnd) != 0 }
    }

    fn redraw_and_anchor(&mut self, force_redraw: bool) {
        if !self.state.enabled || !self.is_alive() {
            self.hide();
            return;
        }

        let Some(anchor) = find_taskbar_for_monitor(self.state.monitor_idx) else {
            self.hide();
            return;
        };
        let (tb_hwnd, tb_rc, tray_rc, left_rc, dpi) = (
            anchor.hwnd,
            anchor.tb_rc,
            anchor.tray_rc,
            anchor.left_rc,
            anchor.dpi,
        );

        let parent = if anchor.is_explorer {
            tb_hwnd
        } else {
            null_mut()
        };
        if self.state.docked_parent != parent {
            if !self.state.docked_parent.is_null() {
                undock_from_taskbar(self.hwnd);
                self.state.docked_parent = null_mut();
            }
            if !parent.is_null() {
                self.state.docked_parent = try_dock_into_taskbar(self.hwnd, parent);
            }
        }

        let is_docked = !self.state.docked_parent.is_null();

        // When natively docked inside Explorer's Shell_TrayWnd, DWM automatically handles fullscreen & auto-hide.
        // In floating mode (e.g. rustyfiles dock / shell replacement), guard fullscreen ourselves.
        if !is_docked
            && (is_fullscreen_active(tb_hwnd)
                || (anchor.is_explorer && is_taskbar_hidden(tb_hwnd, &tb_rc)))
        {
            self.hide();
            return;
        }

        let scale = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
        let sf = self.state.bar_scale.factor();
        let use_unified_capsule =
            !is_docked && self.state.pill_bg && (!anchor.has_backdrop || self.state.glass_effect);
        let count = self.state.devices.len().min(5);
        let style = self.state.style;
        let offset_scaled = scale(self.state.offset_px);

        let (bar_w, bar_h, screen_x, screen_y, effective_scale, layout_count) = if anchor
            .dock_edge
            .is_vertical()
        {
            let tb_w = (tb_rc.right - tb_rc.left).max(1);
            let dock_scale = (tb_w as f32 / scale(56).max(1) as f32).clamp(0.65, 1.30);
            let eff = sf * dock_scale;
            let bar_w = if !anchor.has_backdrop {
                (((tb_w as f32) * sf).round() as i32).clamp(scale(42), scale(88))
            } else {
                ((((tb_w - scale(4)).max(scale(42)) as f32) * sf).round() as i32)
                    .clamp(scale(42), tb_w.max(scale(42)))
            }
            .min(tb_w);
            let (_, chip_h) = vertical_chip_metrics(style, &self.state.device_captions, scale, eff);
            let pad_y = scale(if use_unified_capsule { 9 } else { 4 });
            let chip_gap = scale(4);
            let start = if left_rc.bottom > tb_rc.top && left_rc.bottom < tb_rc.bottom - scale(60) {
                left_rc.bottom + scale(8)
            } else {
                tb_rc.top + scale(8)
            };
            let end = if tray_rc.top > tb_rc.top + scale(60) && tray_rc.top < tb_rc.bottom {
                tray_rc.top - scale(8)
            } else {
                tb_rc.bottom - scale(8)
            };
            let (start, end) = if !anchor.is_explorer
                && start > end
                && left_rc.top == tray_rc.top
                && left_rc.bottom == tray_rc.bottom
            {
                // A single rustyfiles island can be both the top and bottom anchor.
                // On a full-height dock it acts as the alignment band.
                single_island_span(
                    tb_rc.top + scale(8),
                    tb_rc.bottom - scale(8),
                    end,
                    start,
                    if count == 0 {
                        scale(20)
                    } else {
                        chip_h + 2 * pad_y
                    },
                    self.state.position,
                )
            } else {
                (start, end)
            };
            let (start, end) = span_around_islands(
                start,
                end,
                anchor.interior_islands,
                scale(8),
                if count == 0 {
                    scale(20)
                } else {
                    chip_h + 2 * pad_y
                },
                self.state.position,
            );
            let available = end - start;
            let (extent, shown) =
                fit_chip_extent(available, pad_y, chip_gap, (0..count).map(|_| chip_h));
            let bar_h = if count == 0 {
                scale(48).min(available)
            } else {
                extent
            };
            let base = match self.state.position {
                TaskbarPosition::Right => end - bar_h,
                TaskbarPosition::Left => start,
            };
            let sy = apply_axis_offset(base, offset_scaled, start, end - bar_h);
            let sx = tb_rc.left + (tb_w - bar_w) / 2;
            (bar_w, bar_h, sx, sy, eff, shown)
        } else {
            let tb_h = (tb_rc.bottom - tb_rc.top).max(1);
            let dock_scale = if anchor.is_explorer {
                1.0
            } else {
                (tb_h as f32 / scale(48).max(1) as f32).clamp(0.62, 1.35)
            };
            let eff = sf * dock_scale;
            let bar_h = if anchor.is_explorer {
                let ref_h = tb_h.min(scale(48));
                let raw_bar_h = (((ref_h - scale(10)) as f32) * sf).round() as i32;
                raw_bar_h.clamp(scale(24), (tb_h - 4).max(scale(24)))
            } else if !anchor.has_backdrop {
                (((tb_h as f32) * sf).round() as i32).clamp(scale(20), tb_h.max(scale(20)))
            } else {
                ((((tb_h - scale(4)).max(scale(20)) as f32) * sf).round() as i32)
                    .clamp(scale(20), tb_h.max(scale(20)))
            }
            .min(tb_h);
            let chip_gap = scale(if style == TaskbarStyle::Full { 6 } else { 4 });
            let pad_x = if use_unified_capsule && !anchor.has_backdrop {
                scale(11)
            } else if use_unified_capsule {
                scale(6)
            } else {
                scale(2)
            };
            let start = if left_rc.right > tb_rc.left && left_rc.right < tb_rc.right - scale(60) {
                left_rc.right + scale(8)
            } else {
                tb_rc.left + scale(8)
            };
            let end = if tray_rc.left > tb_rc.left + scale(60) && tray_rc.left < tb_rc.right {
                tray_rc.left - scale(8)
            } else if anchor.is_explorer && self.state.monitor_idx == 0 {
                tb_rc.right - scale(180)
            } else {
                tb_rc.right - scale(8)
            };
            let chip_widths = self
                .state
                .devices
                .iter()
                .zip(&self.state.device_captions)
                .map(|(device, caption)| {
                    chip_width_for(device, caption.is_some(), dpi, style, eff)
                });
            let first_chip = chip_widths
                .clone()
                .next()
                .map_or(scale(20), |width| width + 2 * pad_x);
            let (start, end) = span_around_islands(
                start,
                end,
                anchor.interior_islands,
                scale(8),
                first_chip,
                self.state.position,
            );
            let available = end - start;
            let (extent, shown) = fit_chip_extent(available, pad_x, chip_gap, chip_widths);
            let bar_w = if count == 0 {
                (((scale(74) as f32) * dock_scale).round() as i32).min(available)
            } else {
                extent
            };
            let base = match self.state.position {
                TaskbarPosition::Right => end - bar_w,
                TaskbarPosition::Left => start,
            };
            let sx = apply_axis_offset(base, offset_scaled, start, end - bar_w);
            let sy = tb_rc.top + (tb_h - bar_h) / 2;
            (bar_w, bar_h, sx, sy, eff, shown)
        };
        if bar_w < scale(20) || bar_h < scale(20) {
            self.state.layout_count = 0;
            self.hide();
            return;
        }
        let count_changed = self.state.layout_count != layout_count;
        self.state.layout_count = layout_count;
        if self
            .state
            .hovered_chip
            .is_some_and(|index| index >= layout_count)
        {
            self.state.hovered_chip = None;
            hide_hover_tooltip(self.hwnd, &mut self.state);
        }
        self.state.effective_scale = effective_scale;
        self.state.has_backdrop = anchor.has_backdrop;
        self.state.dock_edge = anchor.dock_edge;

        let (x, y) = if is_docked {
            (screen_x - tb_rc.left, screen_y - tb_rc.top)
        } else {
            (screen_x, screen_y)
        };

        let light = is_system_light_theme();
        let geom_changed = x != self.state.last_x
            || y != self.state.last_y
            || bar_w != self.state.last_w
            || bar_h != self.state.last_h;
        let was_visible = self.state.visible && unsafe { IsWindowVisible(self.hwnd) != 0 };

        unsafe {
            let need_show = !was_visible;
            let need_z = if is_docked {
                GetWindow(tb_hwnd, GW_CHILD) != self.hwnd
            } else {
                tb_hwnd.is_null() || !is_window_above(self.hwnd, tb_hwnd)
            };
            if need_show || geom_changed || need_z {
                let mut flags = SWP_NOACTIVATE;
                if need_show {
                    flags |= SWP_SHOWWINDOW;
                }
                if !geom_changed {
                    flags |= SWP_NOMOVE | SWP_NOSIZE;
                }
                let insert_after = if is_docked { HWND_TOP } else { HWND_TOPMOST };
                SetWindowPos(self.hwnd, insert_after, x, y, bar_w, bar_h, flags);
            }
            self.state.visible = true;
        }

        let eff_pct = (effective_scale * 100.0).round() as i32;
        let appearance_changed = self.state.style != self.state.last_style
            || self.state.bar_scale != self.state.last_scale
            || eff_pct != self.state.last_effective_scale_pct
            || anchor.has_backdrop != self.state.last_has_backdrop
            || anchor.dock_edge != self.state.last_dock_edge
            || self.state.pill_bg != self.state.last_pill_bg
            || self.state.glass_effect != self.state.last_glass_effect
            || self.state.monochrome != self.state.last_monochrome
            || self.state.low_battery_threshold != self.state.last_low_thresh
            || self.state.position != self.state.last_position
            || self.state.offset_px != self.state.last_offset_px
            || self.state.monitor_idx != self.state.last_monitor;
        if force_redraw
            || count_changed
            || geom_changed
            || !was_visible
            || light != self.state.last_light
            || appearance_changed
        {
            self.state.last_x = x;
            self.state.last_y = y;
            self.state.last_w = bar_w;
            self.state.last_h = bar_h;
            self.state.last_light = light;
            self.state.last_style = self.state.style;
            self.state.last_scale = self.state.bar_scale;
            self.state.last_effective_scale_pct = eff_pct;
            self.state.last_has_backdrop = anchor.has_backdrop;
            self.state.last_dock_edge = anchor.dock_edge;
            self.state.last_pill_bg = self.state.pill_bg;
            self.state.last_glass_effect = self.state.glass_effect;
            self.state.last_monochrome = self.state.monochrome;
            self.state.last_low_thresh = self.state.low_battery_threshold;
            self.state.last_position = self.state.position;
            self.state.last_offset_px = self.state.offset_px;
            self.state.last_monitor = self.state.monitor_idx;
            paint_layered_bar(
                self.hwnd,
                &mut self.state,
                x,
                y,
                bar_w,
                bar_h,
                dpi,
                light,
                is_docked,
            );
        }
    }
}

impl Drop for TaskbarWidget {
    fn drop(&mut self) {
        if !self.state.tip_hwnd.is_null() && unsafe { IsWindow(self.state.tip_hwnd) != 0 } {
            unsafe {
                DestroyWindow(self.state.tip_hwnd);
            }
        }
        if self.is_alive() {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                if !self.state.docked_parent.is_null() {
                    SetParent(self.hwnd, null_mut());
                }
                DestroyWindow(self.hwnd);
            }
        }
    }
}

/// Embed our layered widget directly as a `WS_CHILD` of `Shell_TrayWnd` (same proven technique
/// used by TrafficMonitor on Windows 11). Living inside `Shell_TrayWnd`'s own DWM Z-order band
/// ensures the widget never disappears when Volume, Network, Notifications, or Start Menu open.
fn try_dock_into_taskbar(hwnd: HWND, tb: HWND) -> HWND {
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let child_style = (style & !WS_POPUP) | WS_CHILD | WS_CLIPSIBLINGS;
        SetWindowLongW(hwnd, GWL_STYLE, child_style as i32);

        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongW(hwnd, GWL_EXSTYLE, (ex & !WS_EX_TOPMOST) as i32);
        SetParent(hwnd, tb);
        if GetAncestor(hwnd, GA_PARENT) != tb {
            SetWindowLongW(hwnd, GWL_STYLE, style as i32);
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
            return null_mut();
        }
        tb
    }
}

fn undock_from_taskbar(hwnd: HWND) {
    unsafe {
        SetParent(hwnd, null_mut());
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        SetWindowLongW(
            hwnd,
            GWL_STYLE,
            ((style & !(WS_CHILD | WS_CLIPSIBLINGS)) | WS_POPUP) as i32,
        );
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongW(hwnd, GWL_EXSTYLE, (ex | WS_EX_TOPMOST) as i32);
    }
}

/// Returns true iff `upper` currently sits above `lower` in Windows Z-order.
fn is_window_above(upper: HWND, lower: HWND) -> bool {
    unsafe {
        let mut cur = GetWindow(upper, GW_HWNDNEXT);
        let mut steps = 0;
        while !cur.is_null() && steps < 64 {
            if cur == lower {
                return true;
            }
            cur = GetWindow(cur, GW_HWNDNEXT);
            steps += 1;
        }
        false
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DockEdge {
    Bottom,
    Top,
    Right,
    Left,
}

impl DockEdge {
    fn is_vertical(self) -> bool {
        matches!(self, DockEdge::Left | DockEdge::Right)
    }
}

#[derive(Clone, Copy)]
struct TaskbarAnchor {
    hwnd: HWND,
    tb_rc: RECT,
    tray_rc: RECT,
    left_rc: RECT,
    interior_islands: Option<(i32, i32)>,
    dpi: u32,
    is_explorer: bool,
    has_backdrop: bool,
    dock_edge: DockEdge,
}

#[derive(Clone, Copy)]
struct RustyDockWin {
    hwnd: HWND,
    glass: RECT,
    is_backdrop: bool,
    edge: DockEdge,
}

fn single_island_span(
    band_start: i32,
    band_end: i32,
    before_end: i32,
    after_start: i32,
    min_extent: i32,
    position: TaskbarPosition,
) -> (i32, i32) {
    let before_fits = before_end - band_start >= min_extent;
    let after_fits = band_end - after_start >= min_extent;
    match (before_fits, after_fits, position) {
        (true, false, _) | (true, true, TaskbarPosition::Right) => (band_start, before_end),
        (false, true, _) | (true, true, TaskbarPosition::Left) => (after_start, band_end),
        (false, false, _) if before_end <= band_start && after_start >= band_end => {
            (band_start, band_end)
        }
        (false, false, _) => (band_start, before_end),
    }
}

fn span_around_islands(
    start: i32,
    end: i32,
    islands: Option<(i32, i32)>,
    padding: i32,
    first_chip: i32,
    position: TaskbarPosition,
) -> (i32, i32) {
    let Some((leading, trailing)) = islands else {
        return (start, end);
    };
    let before = (start, end.min(leading - padding));
    let after = (start.max(trailing + padding), end);
    let (preferred, fallback) = if position == TaskbarPosition::Right {
        (after, before)
    } else {
        (before, after)
    };
    if preferred.1 - preferred.0 >= first_chip {
        preferred
    } else if fallback.1 - fallback.0 >= first_chip {
        fallback
    } else {
        (start, start)
    }
}

fn interior_island_range(
    items: &[RustyDockWin],
    leading: Option<RustyDockWin>,
    trailing: Option<RustyDockWin>,
    min_width: i32,
    min_height: i32,
    vertical: bool,
) -> Option<(i32, i32)> {
    items
        .iter()
        .filter(|item| {
            !item.is_backdrop
                && leading.is_none_or(|outer| outer.hwnd != item.hwnd)
                && trailing.is_none_or(|outer| outer.hwnd != item.hwnd)
                && item.glass.right - item.glass.left >= min_width
                && item.glass.bottom - item.glass.top >= min_height
        })
        .map(|item| {
            if vertical {
                (item.glass.top, item.glass.bottom)
            } else {
                (item.glass.left, item.glass.right)
            }
        })
        .reduce(|(low, high), (start, end)| (low.min(start), high.max(end)))
}

fn fit_chip_extent(
    available: i32,
    padding: i32,
    gap: i32,
    sizes: impl IntoIterator<Item = i32>,
) -> (i32, usize) {
    let mut extent = padding * 2;
    let mut count = 0;
    for size in sizes {
        let next = extent + size + if count == 0 { 0 } else { gap };
        if next > available {
            break;
        }
        extent = next;
        count += 1;
    }
    (if count == 0 { 0 } else { extent }, count)
}

fn apply_axis_offset(base: i32, offset_scaled: i32, min_pos: i32, max_pos: i32) -> i32 {
    if max_pos <= min_pos {
        return min_pos;
    }
    base.saturating_add(offset_scaled).clamp(min_pos, max_pos)
}

fn build_rustyfiles_anchor(
    mon: RECT,
    work: RECT,
    dpi: u32,
    items: &[RustyDockWin],
) -> Option<TaskbarAnchor> {
    if items.is_empty() {
        return None;
    }
    let scale = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
    let mon_w = (mon.right - mon.left).max(1);

    let dominant_edge = if let Some(bd) = items.iter().find(|w| w.is_backdrop) {
        bd.edge
    } else if let Some(wide) = items
        .iter()
        .find(|w| !w.edge.is_vertical() && (w.glass.right - w.glass.left) >= (mon_w * 40) / 100)
    {
        wide.edge
    } else {
        [
            DockEdge::Bottom,
            DockEdge::Top,
            DockEdge::Right,
            DockEdge::Left,
        ]
        .into_iter()
        .max_by_key(|&e| {
            let cnt = items
                .iter()
                .filter(|w| !w.is_backdrop && w.edge == e)
                .count();
            let prio = match e {
                DockEdge::Bottom => 3,
                DockEdge::Top => 2,
                DockEdge::Right => 1,
                DockEdge::Left => 0,
            };
            (cnt, prio)
        })
        .unwrap_or(DockEdge::Bottom)
    };

    let edge_items: Vec<RustyDockWin> = items
        .iter()
        .copied()
        .filter(|w| w.edge == dominant_edge)
        .collect();
    if edge_items.is_empty() {
        return None;
    }
    let backdrop = edge_items.iter().copied().find(|w| w.is_backdrop);

    if dominant_edge.is_vertical() {
        let bottom_island = edge_items
            .iter()
            .copied()
            .filter(|w| !w.is_backdrop && w.glass.bottom >= mon.top + scale(100))
            .max_by_key(|w| w.glass.bottom);
        let top_island = edge_items
            .iter()
            .copied()
            .filter(|w| !w.is_backdrop && w.glass.top <= mon.bottom - scale(100))
            .min_by_key(|w| w.glass.top);
        let any_island = edge_items.iter().copied().find(|w| !w.is_backdrop);

        let col_rect = any_island.or(backdrop).map(|w| w.glass)?;
        let tb_rc = RECT {
            left: col_rect.left,
            top: mon.top,
            right: col_rect.right,
            bottom: mon.bottom,
        };
        let ref_hwnd = bottom_island
            .or(top_island)
            .or(any_island)
            .or(backdrop)
            .map(|w| w.hwnd)
            .unwrap_or(null_mut());
        return Some(TaskbarAnchor {
            hwnd: ref_hwnd,
            tb_rc,
            tray_rc: bottom_island
                .map(|w| w.glass)
                .unwrap_or(unsafe { zeroed() }),
            left_rc: top_island.map(|w| w.glass).unwrap_or(unsafe { zeroed() }),
            interior_islands: interior_island_range(
                &edge_items,
                top_island,
                bottom_island,
                scale(18),
                scale(24),
                true,
            ),
            dpi,
            is_explorer: false,
            has_backdrop: backdrop.is_some(),
            dock_edge: dominant_edge,
        });
    }

    let right_island = edge_items
        .iter()
        .copied()
        .filter(|w| {
            let gw = w.glass.right - w.glass.left;
            let gh = w.glass.bottom - w.glass.top;
            !w.is_backdrop
                && gw >= scale(24)
                && gh >= scale(18)
                && w.glass.right >= mon.right - scale(80)
                && gw < (mon_w * 60) / 100
        })
        .max_by_key(|w| w.glass.right);
    let left_island = edge_items
        .iter()
        .copied()
        .filter(|w| {
            let gw = w.glass.right - w.glass.left;
            let gh = w.glass.bottom - w.glass.top;
            !w.is_backdrop
                && gw >= scale(24)
                && gh >= scale(18)
                && w.glass.left <= mon.left + scale(80)
                && gw < (mon_w * 60) / 100
        })
        .min_by_key(|w| w.glass.left);
    let any_island = edge_items
        .iter()
        .copied()
        .find(|w| !w.is_backdrop && (w.glass.right - w.glass.left) >= scale(24));

    let side_band = right_island.or(left_island).map(|w| w.glass);
    let tb_rc = if let Some(sr) = side_band {
        RECT {
            left: mon.left,
            top: sr.top,
            right: mon.right,
            bottom: sr.bottom,
        }
    } else if let Some(bd) = backdrop {
        bd.glass
    } else if dominant_edge == DockEdge::Top && work.top > mon.top && work.top < mon.bottom {
        RECT {
            left: mon.left,
            top: mon.top,
            right: mon.right,
            bottom: work.top,
        }
    } else if work.bottom < mon.bottom && work.bottom > mon.top {
        RECT {
            left: mon.left,
            top: work.bottom,
            right: mon.right,
            bottom: mon.bottom,
        }
    } else {
        let isl = any_island?;
        RECT {
            left: mon.left,
            top: isl.glass.top,
            right: mon.right,
            bottom: isl.glass.bottom,
        }
    };

    let ref_hwnd = right_island
        .or(left_island)
        .or(any_island)
        .or(backdrop)
        .map(|w| w.hwnd)
        .unwrap_or(null_mut());

    Some(TaskbarAnchor {
        hwnd: ref_hwnd,
        tb_rc,
        tray_rc: right_island.map(|w| w.glass).unwrap_or(unsafe { zeroed() }),
        left_rc: left_island.map(|w| w.glass).unwrap_or(unsafe { zeroed() }),
        interior_islands: interior_island_range(
            &edge_items,
            left_island,
            right_island,
            scale(24),
            scale(18),
            false,
        ),
        dpi,
        is_explorer: false,
        has_backdrop: backdrop.is_some(),
        dock_edge: dominant_edge,
    })
}

fn visible_window_rect(hwnd: HWND, win_rc: &RECT) -> RECT {
    let mut rgn_rc: RECT = unsafe { zeroed() };
    let rgn_kind = unsafe { GetWindowRgnBox(hwnd, &mut rgn_rc) };
    if rgn_kind >= 2 && (rgn_rc.right - rgn_rc.left) > 4 && (rgn_rc.bottom - rgn_rc.top) > 4 {
        RECT {
            left: win_rc.left + rgn_rc.left,
            top: win_rc.top + rgn_rc.top,
            right: win_rc.left + rgn_rc.right,
            bottom: win_rc.top + rgn_rc.bottom,
        }
    } else {
        *win_rc
    }
}

fn dock_window_lies_in_band(
    edge: DockEdge,
    glass: &RECT,
    monitor: &RECT,
    work: &RECT,
    dpi: u32,
) -> bool {
    let scale = |value: i32| ((value as f32) * (dpi as f32) / 96.0).round() as i32;
    let tolerance = scale(12);
    let fallback = scale(80);

    // The caller bounds the outer edge and checks overlap along the monitor.
    // With no reserved work area, the dock can still be visible or auto-hidden.
    match edge {
        DockEdge::Bottom => {
            let inner = if work.bottom < monitor.bottom {
                work.bottom
            } else {
                monitor.bottom - fallback
            };
            glass.bottom > inner - tolerance
        }
        DockEdge::Top => {
            let inner = if work.top > monitor.top {
                work.top
            } else {
                monitor.top + fallback
            };
            glass.top < inner + tolerance
        }
        DockEdge::Right => {
            let inner = if work.right < monitor.right {
                work.right
            } else {
                monitor.right - fallback
            };
            glass.right > inner - tolerance
        }
        DockEdge::Left => {
            let inner = if work.left > monitor.left {
                work.left
            } else {
                monitor.left + fallback
            };
            glass.left < inner + tolerance
        }
    }
}

fn rustyfiles_dock_edge(
    monitor: &RECT,
    work: &RECT,
    glass: &RECT,
    dpi: u32,
    dock_frame: bool,
) -> Option<DockEdge> {
    if !dock_frame {
        return None;
    }
    let scale = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
    let glass_h = glass.bottom - glass.top;
    let glass_w = glass.right - glass.left;
    let overlaps_x = glass.left.max(monitor.left) < glass.right.min(monitor.right);
    let overlaps_y = glass.top.max(monitor.top) < glass.bottom.min(monitor.bottom);
    let overshoot = scale(180);
    let is_bottom = overlaps_x
        && dock_window_lies_in_band(DockEdge::Bottom, glass, monitor, work, dpi)
        && glass_w >= scale(24)
        && glass_h >= scale(18)
        && glass_h <= scale(180)
        && (glass.bottom <= monitor.bottom + scale(12) || glass.top >= monitor.bottom - 4)
        && (monitor.bottom - scale(220)..=monitor.bottom + overshoot).contains(&glass.top);
    let is_top = overlaps_x
        && dock_window_lies_in_band(DockEdge::Top, glass, monitor, work, dpi)
        && glass_w >= scale(24)
        && glass_h >= scale(18)
        && glass_h <= scale(180)
        && (glass.top >= monitor.top - scale(12) || glass.bottom <= monitor.top + 4)
        && (monitor.top - overshoot..=monitor.top + scale(220)).contains(&glass.bottom);
    let is_right = overlaps_y
        && dock_window_lies_in_band(DockEdge::Right, glass, monitor, work, dpi)
        && glass_w >= scale(24)
        && glass_w <= scale(180)
        && glass_h >= scale(24)
        && (glass.right <= monitor.right + scale(12) || glass.left >= monitor.right - 4)
        && (monitor.right - scale(220)..=monitor.right + overshoot).contains(&glass.left)
        && (glass_h > glass_w
            || (glass.bottom < monitor.bottom - scale(180)
                && glass.top > monitor.top + scale(180)));
    let is_left = overlaps_y
        && dock_window_lies_in_band(DockEdge::Left, glass, monitor, work, dpi)
        && glass_w >= scale(24)
        && glass_w <= scale(180)
        && glass_h >= scale(24)
        && (glass.left >= monitor.left - scale(12) || glass.right <= monitor.left + 4)
        && (monitor.left - overshoot..=monitor.left + scale(220)).contains(&glass.right)
        && (glass_h > glass_w
            || (glass.bottom < monitor.bottom - scale(180)
                && glass.top > monitor.top + scale(180)));

    if is_bottom && !is_right && !is_left {
        Some(DockEdge::Bottom)
    } else if is_top && !is_right && !is_left {
        Some(DockEdge::Top)
    } else if is_right && (glass_h >= glass_w || (!is_bottom && !is_top)) {
        Some(DockEdge::Right)
    } else if is_left && (glass_h >= glass_w || (!is_bottom && !is_top)) {
        Some(DockEdge::Left)
    } else if is_bottom {
        Some(DockEdge::Bottom)
    } else if is_top {
        Some(DockEdge::Top)
    } else {
        None
    }
}

fn enumerate_rustyfiles_taskbars() -> (Vec<TaskbarAnchor>, HashSet<isize>) {
    struct MonBucket {
        is_primary: bool,
        mon: RECT,
        work: RECT,
        dpi: u32,
        items: Vec<RustyDockWin>,
    }
    struct Collect {
        buckets: HashMap<isize, MonBucket>,
        pid_cache: HashMap<u32, bool>,
        hidden_monitors: HashSet<isize>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
        let state = unsafe { &mut *(lparam as *mut Collect) };
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if (ex & (WS_EX_TOPMOST | WS_EX_TOOLWINDOW)) != (WS_EX_TOPMOST | WS_EX_TOOLWINDOW) {
            return 1;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == 0 {
            return 1;
        }
        let is_rf = *state
            .pid_cache
            .entry(pid)
            .or_insert_with(|| window_exe_name(hwnd).as_deref() == Some("rustyfiles.exe"));
        if !is_rf {
            return 1;
        }
        let mut cloaked = 0u32;
        if unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32) as *mut _,
                size_of::<u32>() as u32,
            )
        } == 0
            && cloaked != 0
        {
            return 1;
        }
        let mut cls_buf = [0u16; 64];
        let clen = unsafe { GetClassNameW(hwnd, cls_buf.as_mut_ptr(), cls_buf.len() as i32) };
        let cls = if clen > 0 {
            String::from_utf16_lossy(&cls_buf[..clen as usize])
        } else {
            String::new()
        };
        let is_backdrop = matches!(
            cls.as_str(),
            "rustyfiles.DockBackdropGlass" | "rustyfiles.DockBackdropLayered"
        );
        // The host gives every island a custom hit region and turns off DWM's
        // non-client rendering. Ordinary GPUI windows share its window class.
        if !is_backdrop {
            let mut region: RECT = unsafe { zeroed() };
            let mut nc_enabled = 1u32;
            let has_island_frame = (ex & WS_EX_NOACTIVATE) != 0
                && unsafe { GetWindow(hwnd, GW_OWNER) }.is_null()
                && unsafe { GetWindowRgnBox(hwnd, &mut region) } > 1
                && unsafe {
                    DwmGetWindowAttribute(
                        hwnd,
                        DWMWA_NCRENDERING_ENABLED as u32,
                        (&mut nc_enabled as *mut u32).cast(),
                        size_of::<u32>() as u32,
                    )
                } == 0
                && nc_enabled == 0;
            if !has_island_frame
                || matches!(
                    cls.as_str(),
                    "rustyfiles.DockGap"
                        | "rustyfiles.DockCorner"
                        | "Shell_TrayWnd"
                        | "Shell_SecondaryTrayWnd"
                )
            {
                return 1;
            }
        }
        let mut win_rc: RECT = unsafe { zeroed() };
        if unsafe { GetWindowRect(hwnd, &mut win_rc) } == 0 {
            return 1;
        }
        let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut mi: MONITORINFO = unsafe { zeroed() };
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut mi) } == 0 {
            return 1;
        }
        let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
        let glass = visible_window_rect(hwnd, &win_rc);
        let glass_h = glass.bottom - glass.top;
        let glass_w = glass.right - glass.left;
        // rustyfiles' island retains the invisible resize frame. Its flyouts
        // explicitly remove that frame, despite sharing the same window styles.
        let mut client: RECT = unsafe { zeroed() };
        let mut origin: POINT = unsafe { zeroed() };
        let dock_frame = is_backdrop
            || (unsafe {
                GetClientRect(hwnd, &mut client) != 0 && ClientToScreen(hwnd, &mut origin) != 0
            } && (origin.x != win_rc.left
                || origin.y != win_rc.top
                || origin.x + client.right != win_rc.right
                || origin.y + client.bottom != win_rc.bottom));
        let edge = rustyfiles_dock_edge(&mi.rcMonitor, &mi.rcWork, &glass, dpi, dock_frame);
        let hidden = unsafe { IsWindowVisible(hwnd) } == 0
            || glass.top >= mi.rcMonitor.bottom - 4
            || glass.bottom <= mi.rcMonitor.top + 4
            || glass.left >= mi.rcMonitor.right - 4
            || glass.right <= mi.rcMonitor.left + 4;
        if hidden {
            // Hidden rustyfiles flyouts can share the dock islands' Win32 styles.
            if edge.is_some() {
                state.hidden_monitors.insert(hmon as isize);
            }
            return 1;
        }
        let Some(edge) = edge else {
            return 1;
        };
        let mon_w = (mi.rcMonitor.right - mi.rcMonitor.left).max(1);
        let mon_h = (mi.rcMonitor.bottom - mi.rcMonitor.top).max(1);
        let is_backdrop = is_backdrop
            || (!edge.is_vertical() && glass_w >= (mon_w * 85) / 100)
            || (edge.is_vertical() && glass_h >= (mon_h * 75) / 100);

        let entry = state.buckets.entry(hmon as isize).or_insert(MonBucket {
            is_primary: (mi.dwFlags & 1) != 0,
            mon: mi.rcMonitor,
            work: mi.rcWork,
            dpi,
            items: Vec::new(),
        });
        entry.items.push(RustyDockWin {
            hwnd,
            glass,
            is_backdrop,
            edge,
        });
        1
    }

    let mut collect = Collect {
        buckets: HashMap::new(),
        pid_cache: HashMap::new(),
        hidden_monitors: HashSet::new(),
    };
    unsafe {
        EnumWindows(Some(enum_cb), &mut collect as *mut _ as LPARAM);
    }

    let mut buckets: Vec<MonBucket> = collect.buckets.into_values().collect();
    buckets.sort_by_key(|b| (!b.is_primary, b.mon.left, b.mon.top));
    let anchors = buckets
        .into_iter()
        .filter_map(|b| build_rustyfiles_anchor(b.mon, b.work, b.dpi, &b.items))
        .collect();
    (anchors, collect.hidden_monitors)
}

fn find_taskbar_anchor() -> Option<(HWND, RECT, RECT, u32)> {
    unsafe {
        let cls = to_wide("Shell_TrayWnd");
        let mut prev: HWND = null_mut();
        loop {
            let tb = FindWindowExW(null_mut(), prev, cls.as_ptr(), null());
            if tb.is_null() {
                return None;
            }
            prev = tb;
            if !is_explorer_window(tb) || IsWindowVisible(tb) == 0 {
                continue;
            }
            let mut tb_rc: RECT = zeroed();
            if GetWindowRect(tb, &mut tb_rc) == 0 {
                continue;
            }
            if (tb_rc.right - tb_rc.left) <= 0 || (tb_rc.bottom - tb_rc.top) <= 0 {
                continue;
            }
            let tray = FindWindowExW(tb, null_mut(), to_wide("TrayNotifyWnd").as_ptr(), null());
            let mut tray_rc: RECT = zeroed();
            if !tray.is_null() {
                GetWindowRect(tray, &mut tray_rc);
            }
            let dpi = GetDpiForWindow(tb).max(96);
            return Some((tb, tb_rc, tray_rc, dpi));
        }
    }
}

fn enumerate_taskbars() -> Vec<TaskbarAnchor> {
    let mut out = Vec::new();
    if let Some((hwnd, tb_rc, tray_rc, dpi)) = find_taskbar_anchor() {
        out.push(TaskbarAnchor {
            hwnd,
            tb_rc,
            tray_rc,
            left_rc: unsafe { zeroed() },
            interior_islands: None,
            dpi,
            is_explorer: true,
            has_backdrop: true,
            dock_edge: explorer_edge(hwnd, &tb_rc),
        });
    }
    unsafe {
        let sec_cls = to_wide("Shell_SecondaryTrayWnd");
        let mut prev: HWND = null_mut();
        let mut secondaries = Vec::new();
        loop {
            let h = FindWindowExW(null_mut(), prev, sec_cls.as_ptr(), null());
            if h.is_null() {
                break;
            }
            prev = h;
            if !is_explorer_window(h) || IsWindowVisible(h) == 0 {
                continue;
            }
            let mut rc: RECT = zeroed();
            if GetWindowRect(h, &mut rc) != 0
                && (rc.right - rc.left) > 0
                && (rc.bottom - rc.top) > 0
            {
                let dpi = GetDpiForWindow(h).max(96);
                secondaries.push(TaskbarAnchor {
                    hwnd: h,
                    tb_rc: rc,
                    tray_rc: zeroed::<RECT>(),
                    left_rc: zeroed::<RECT>(),
                    interior_islands: None,
                    dpi,
                    is_explorer: true,
                    has_backdrop: true,
                    dock_edge: explorer_edge(h, &rc),
                });
            }
        }
        secondaries.sort_by_key(|a| a.tb_rc.left);
        out.extend(secondaries);
    }
    out
}

fn enumerate_monitor_fallback_anchors() -> Vec<TaskbarAnchor> {
    unsafe extern "system" fn mon_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> i32 {
        let out = unsafe { &mut *(lparam as *mut Vec<(bool, RECT, RECT)>) };
        let mut mi: MONITORINFO = unsafe { zeroed() };
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
            let is_primary = (mi.dwFlags & 1) != 0;
            out.push((is_primary, mi.rcMonitor, mi.rcWork));
        }
        1
    }

    let mut raw: Vec<(bool, RECT, RECT)> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(mon_cb),
            &mut raw as *mut _ as LPARAM,
        );
    }
    raw.sort_by_key(|(is_primary, mon, _)| (!*is_primary, mon.left, mon.top));

    let dpi = unsafe { GetDpiForSystem().max(96) };
    let band_h = ((48.0 * dpi as f32) / 96.0).round() as i32;
    raw.into_iter()
        .map(|(_, mon, wa)| {
            let tb_rc = if wa.bottom < mon.bottom && wa.bottom > mon.top {
                RECT {
                    left: mon.left,
                    top: wa.bottom,
                    right: mon.right,
                    bottom: mon.bottom,
                }
            } else {
                RECT {
                    left: wa.left,
                    top: (wa.bottom - band_h).max(wa.top),
                    right: wa.right,
                    bottom: wa.bottom,
                }
            };
            TaskbarAnchor {
                hwnd: null_mut(),
                tb_rc,
                tray_rc: unsafe { zeroed() },
                left_rc: unsafe { zeroed() },
                interior_islands: None,
                dpi,
                is_explorer: false,
                has_backdrop: true,
                dock_edge: DockEdge::Bottom,
            }
        })
        .collect()
}

fn explorer_edge(hwnd: HWND, taskbar: &RECT) -> DockEdge {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info: MONITORINFO = unsafe { zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return DockEdge::Bottom;
    }
    dock_edge_for_rect(&info.rcMonitor, taskbar)
}

fn dock_edge_for_rect(monitor: &RECT, taskbar: &RECT) -> DockEdge {
    if taskbar.right - taskbar.left < taskbar.bottom - taskbar.top {
        if (taskbar.left - monitor.left).abs() <= (monitor.right - taskbar.right).abs() {
            DockEdge::Left
        } else {
            DockEdge::Right
        }
    } else if (taskbar.top - monitor.top).abs() < (monitor.bottom - taskbar.bottom).abs() {
        DockEdge::Top
    } else {
        DockEdge::Bottom
    }
}

fn find_taskbar_for_monitor(monitor_idx: u8) -> Option<TaskbarAnchor> {
    let monitors = enumerate_monitor_fallback_anchors();
    let fallback = *monitors
        .get(monitor_idx as usize)
        .or_else(|| monitors.first())?;
    let monitor = unsafe { MonitorFromRect(&fallback.tb_rc, MONITOR_DEFAULTTONEAREST) };
    let on_monitor = |anchor: &TaskbarAnchor| unsafe {
        MonitorFromWindow(anchor.hwnd, MONITOR_DEFAULTTONEAREST) == monitor
    };
    let (rustyfiles, hidden_monitors) = enumerate_rustyfiles_taskbars();
    if let Some(anchor) = rustyfiles.into_iter().find(on_monitor) {
        return Some(anchor);
    }
    if hidden_monitors.contains(&(monitor as isize)) {
        return None;
    }
    enumerate_taskbars()
        .into_iter()
        .find(on_monitor)
        .or(Some(fallback))
}

pub fn taskbar_monitor_count() -> usize {
    enumerate_monitor_fallback_anchors().len().max(1)
}

pub fn is_fullscreen_game_active() -> bool {
    is_fullscreen_active(null_mut())
}

fn is_taskbar_hidden(tb_hwnd: HWND, tb_rc: &RECT) -> bool {
    unsafe {
        let hmon = MonitorFromWindow(tb_hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return false;
        }
        // Bottom auto-hidden taskbar slides almost completely below monitor bottom
        tb_rc.top >= mi.rcMonitor.bottom - 4
            || tb_rc.bottom <= mi.rcMonitor.top + 4
            || tb_rc.left >= mi.rcMonitor.right - 4
            || tb_rc.right <= mi.rcMonitor.left + 4
    }
}

fn window_exe_name(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if hproc.is_null() {
            return None;
        }
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(hproc);
        if !ok || len == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/'])
            .next()
            .map(|s| s.to_ascii_lowercase())
    }
}

pub(crate) fn is_shell_exe_name(exe: &str) -> bool {
    matches!(
        exe,
        "explorer.exe"
            | "shellhost.exe"
            | "shellexperiencehost.exe"
            | "startmenuexperiencehost.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "widgets.exe"
            | "textinputhost.exe"
            | "lockapp.exe"
            | "battray.exe"
            | "rustyfiles.exe"
            | "rustyfiles-shellguard.exe"
    )
}

fn is_explorer_window(hwnd: HWND) -> bool {
    window_exe_name(hwnd).as_deref() == Some("explorer.exe")
}

fn is_windows_shell_process(hwnd: HWND) -> bool {
    window_exe_name(hwnd).is_some_and(|exe| is_shell_exe_name(&exe))
}

fn is_fullscreen_active(tb_hwnd: HWND) -> bool {
    unsafe {
        // Only honor true exclusive D3D fullscreen / presentation mode — intentionally ignore
        // QUNS_BUSY, which Windows 11 triggers falsely when Quick Settings (Volume/Network)
        // or Notification Center shell flyouts are open.
        let mut state = 0i32;
        if SHQueryUserNotificationState(&mut state) == 0
            && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
        {
            return true;
        }

        // Catch borderless-fullscreen games/video players covering the taskbar's monitor,
        // while never hiding for Windows 11 shell flyouts (Volume, Ethernet/Wi-Fi, Notifications, Start).
        let fg = GetForegroundWindow();
        if fg.is_null() || fg == tb_hwnd || IsWindowVisible(fg) == 0 {
            return false;
        }

        let ex_style = GetWindowLongW(fg, GWL_EXSTYLE) as u32;
        if (ex_style & (WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)) != 0 {
            return false;
        }

        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            fg,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32) as *mut _,
            size_of::<u32>() as u32,
        ) == 0
            && cloaked != 0
        {
            return false;
        }

        if is_windows_shell_process(fg) {
            return false;
        }

        let mut cls_buf = [0u16; 64];
        let clen = GetClassNameW(fg, cls_buf.as_mut_ptr(), cls_buf.len() as i32);
        if clen > 0 {
            let cls = String::from_utf16_lossy(&cls_buf[..clen as usize]);
            if matches!(
                cls.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
                    | "TopLevelWindowForOverflowXamlIsland"
                    | "Windows.UI.Core.CoreWindow"
                    | "Xaml_WindowedPopupClass"
                    | "ControlCenterWindow"
                    | "BatTrayPopupWndClass"
                    | "BatTrayTaskbarWidgetClass"
            ) {
                return false;
            }
        }

        let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if !tb_hwnd.is_null() {
            let tb_mon = MonitorFromWindow(tb_hwnd, MONITOR_DEFAULTTONEAREST);
            if fg_mon != tb_mon {
                return false;
            }
        }

        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let mut fg_rc: RECT = zeroed();
        if GetMonitorInfoW(fg_mon, &mut mi) != 0 && GetWindowRect(fg, &mut fg_rc) != 0 {
            let m = mi.rcMonitor;
            return fg_rc.left <= m.left
                && fg_rc.top <= m.top
                && fg_rc.right >= m.right
                && fg_rc.bottom >= m.bottom;
        }
        false
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_layered_bar(
    hwnd: HWND,
    state: &mut BarState,
    win_x: i32,
    win_y: i32,
    w: i32,
    h: i32,
    dpi: u32,
    light: bool,
    is_docked: bool,
) {
    let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
    let mut canvas = Canvas::new(w, h);
    state.chip_rects.clear();

    let count = state.layout_count;
    let style = state.style;
    let compact = style != TaskbarStyle::Full;
    let low_thresh = state.low_battery_threshold;
    let is_floating_island = !is_docked && !state.has_backdrop;
    let use_unified_capsule =
        !is_docked && state.pill_bg && (!state.has_backdrop || state.glass_effect);
    let pad_x = if use_unified_capsule && is_floating_island {
        s(11)
    } else if use_unified_capsule {
        s(6)
    } else {
        s(2)
    };
    let chip_gap = s(if compact { 4 } else { 6 });
    let capsule_radius = if use_unified_capsule && is_floating_island {
        let min_dim = if state.dock_edge.is_vertical() { w } else { h };
        (min_dim as f32 * 0.5).min(s(22) as f32)
    } else if use_unified_capsule {
        (s(9) as f32).min(w.min(h) as f32 * 0.5)
    } else {
        s(7) as f32
    };
    let radius = if use_unified_capsule {
        s(8) as f32
    } else {
        capsule_radius
    };

    if use_unified_capsule {
        canvas.draw_glass_capsule(
            0.5,
            0.5,
            w as f32 - 0.5,
            h as f32 - 0.5,
            capsule_radius,
            light,
            state.glass_effect,
        );
    }

    if count == 0 {
        let r = RECT {
            left: if state.dock_edge.is_vertical() {
                s(2)
            } else {
                pad_x
            },
            top: if state.dock_edge.is_vertical() {
                s(6)
            } else {
                s(1)
            },
            right: w - if state.dock_edge.is_vertical() {
                s(2)
            } else {
                pad_x
            },
            bottom: h - if state.dock_edge.is_vertical() {
                s(6)
            } else {
                s(1)
            },
        };
        state.chip_rects.push(r);
        let hovered = state.hovered_chip == Some(0);
        if !use_unified_capsule || hovered {
            draw_chip_bg(
                &mut canvas,
                &r,
                radius,
                light,
                hovered,
                false,
                false,
                state.pill_bg && !use_unified_capsule,
                is_floating_island && !use_unified_capsule,
                state.glass_effect,
            );
        }
        let empty_lbl = if state.dock_edge.is_vertical() {
            "BT"
        } else {
            "BatTray"
        };
        let mask = render_text_mask(
            r.right - r.left,
            r.bottom - r.top,
            s(12),
            empty_lbl,
            true,
            &state.ui_font,
            false,
        );
        let (tr, tg, tb) = if light { (45, 45, 55) } else { (220, 222, 230) };
        canvas.blit_mask_rect(
            &mask,
            r.right - r.left,
            r.bottom - r.top,
            r.left,
            r.top,
            tr,
            tg,
            tb,
            220,
        );
    } else if state.dock_edge.is_vertical() {
        let sf = state.effective_scale;
        let pad_y = if use_unified_capsule { s(9) } else { s(4) };
        let v_gap = s(4);
        let (caption_h, chip_h) = vertical_chip_metrics(style, &state.device_captions, s, sf);
        let icon_sz = ((s(if compact { 14 } else { 15 }) as f32) * sf)
            .round()
            .clamp(10.0, (w - s(10)).max(10) as f32) as i32;
        let font_px = ((s(12) as f32) * sf)
            .round()
            .clamp(9.0, (w - s(10)).max(9) as f32) as i32;
        let mut cursor_y = pad_y;

        for (i, dev) in state.devices.iter().take(count).enumerate() {
            let r = RECT {
                left: s(3),
                top: cursor_y,
                right: w - s(3),
                bottom: cursor_y + chip_h,
            };
            cursor_y += chip_h + v_gap;
            state.chip_rects.push(r);

            let dev_low_thresh = state
                .device_thresholds
                .get(&dev.id)
                .copied()
                .unwrap_or(low_thresh);
            let is_low = !dev.is_charging()
                && !dev.is_inactive()
                && matches!(dev.percent, Some(p) if p <= dev_low_thresh);
            let is_critical_pulse = state.pulse_phase
                && !dev.is_charging()
                && !dev.is_inactive()
                && matches!(dev.percent, Some(p) if p <= 10);
            let hovered = state.hovered_chip == Some(i);
            if !use_unified_capsule || hovered || is_low {
                draw_chip_bg(
                    &mut canvas,
                    &r,
                    radius,
                    light,
                    hovered,
                    is_low,
                    is_critical_pulse,
                    state.pill_bg && !use_unified_capsule,
                    is_floating_island && !use_unified_capsule,
                    state.glass_effect,
                );
            }
            if use_unified_capsule && i + 1 < count {
                let sep_y = (r.bottom + v_gap / 2) as f32;
                let sep_w = (w as f32 * 0.56).max(s(16) as f32);
                let sep_x0 = (w as f32 - sep_w) * 0.5;
                let (sr, sg, sb, sa) = if light {
                    (0, 0, 0, 24)
                } else {
                    (255, 255, 255, 32)
                };
                canvas.fill_rounded_rect(
                    sep_x0,
                    sep_y - 0.5,
                    sep_x0 + sep_w,
                    sep_y + 0.5,
                    0.5,
                    sr,
                    sg,
                    sb,
                    sa,
                );
            }

            let (br, bg_c, bb) = if state.monochrome && !is_low {
                if light { (36, 36, 44) } else { (236, 238, 244) }
            } else {
                battery_bar_rgb(dev.percent, dev.status)
            };
            let label = match dev.percent {
                Some(p) if dev.is_charging() => format!("⚡{}", format_percent(p)),
                Some(p) => format_percent(p),
                None => "—".to_string(),
            };
            let (tr, tg, tb, ta) = if is_low {
                if light {
                    (220, 38, 38, 255)
                } else {
                    (252, 165, 165, 255)
                }
            } else if dev.is_inactive() {
                if light {
                    (110, 115, 128, 210)
                } else {
                    (170, 175, 188, 210)
                }
            } else if dev.is_charging() && !state.monochrome {
                if light {
                    (2, 132, 199, 255)
                } else {
                    (125, 211, 252, 255)
                }
            } else if light {
                (24, 24, 28, 255)
            } else {
                (248, 248, 252, 255)
            };

            if let Some(caption) = &state.device_captions[i] {
                let width = (r.right - r.left - s(4)).max(1);
                let mask = render_text_mask(
                    width,
                    caption_h,
                    font_px.min(caption_h - 1),
                    caption,
                    true,
                    &state.ui_font,
                    true,
                );
                canvas.blit_mask_rect(
                    &mask,
                    width,
                    caption_h,
                    r.left + s(2),
                    r.top + s(1),
                    tr,
                    tg,
                    tb,
                    ta,
                );
            }
            let r = RECT {
                top: r.top + caption_h,
                ..r
            };

            if style == TaskbarStyle::PercentOnly {
                let txt_w = (r.right - r.left - s(4)).max(s(22));
                let txt_h = (r.bottom - r.top - s(2)).max(s(14));
                let txt_mask =
                    render_text_mask(txt_w, txt_h, font_px, &label, true, &state.ui_font, true);
                canvas.blit_mask_rect(
                    &txt_mask,
                    txt_w,
                    txt_h,
                    r.left + s(2),
                    r.top + s(1),
                    tr,
                    tg,
                    tb,
                    ta,
                );
                continue;
            }

            let icon_x = (w - icon_sz) / 2;
            let icon_y = r.top + s(3);
            let icon_mask = render_icon_mask(icon_sz, dev.kind);
            let (ir, ig, ib, ia) = if is_low {
                (248, 113, 113, 255)
            } else if dev.is_inactive() {
                if light {
                    (110, 115, 128, 200)
                } else {
                    (165, 170, 184, 200)
                }
            } else if dev.is_charging() && !state.monochrome {
                (56, 189, 248, 255)
            } else if light {
                (28, 28, 34, 245)
            } else {
                (244, 244, 248, 245)
            };
            canvas.blit_mask_rect(&icon_mask, icon_sz, icon_sz, icon_x, icon_y, ir, ig, ib, ia);

            let txt_y = icon_y + icon_sz + s(1);
            let bar_reserve = if style == TaskbarStyle::Full {
                s(5)
            } else {
                s(1)
            };
            let txt_w = (r.right - r.left - s(4)).max(s(22));
            let txt_h = (r.bottom - bar_reserve - txt_y).max(s(12));
            let txt_mask =
                render_text_mask(txt_w, txt_h, font_px, &label, true, &state.ui_font, true);
            canvas.blit_mask_rect(
                &txt_mask,
                txt_w,
                txt_h,
                r.left + s(2),
                txt_y,
                tr,
                tg,
                tb,
                ta,
            );

            if style == TaskbarStyle::Full {
                let bar_x0 = (r.left + s(6)) as f32;
                let bar_x1 = (r.right - s(6)) as f32;
                let bar_y1 = (r.bottom - s(2)) as f32;
                let bar_y0 = bar_y1 - s(2).max(2) as f32;
                let (tkr, tkg, tkb, tka) = if light {
                    (0, 0, 0, 38)
                } else {
                    (255, 255, 255, 42)
                };
                canvas.fill_rounded_rect(bar_x0, bar_y0, bar_x1, bar_y1, 1.0, tkr, tkg, tkb, tka);
                if let Some(p) = dev.percent {
                    let full_w = bar_x1 - bar_x0;
                    let fill_w = (full_w * (p as f32 / 100.0)).max(3.0).min(full_w);
                    canvas.fill_rounded_rect(
                        bar_x0,
                        bar_y0,
                        bar_x0 + fill_w,
                        bar_y1,
                        1.0,
                        br,
                        bg_c,
                        bb,
                        245,
                    );
                }
            }
        }
    } else {
        let sf = state.effective_scale;
        let icon_sz = ((s(if compact { 16 } else { 17 }) as f32) * sf).round() as i32;
        let icon_sz = icon_sz.clamp(11, (h - s(6)).max(11));
        let font_px = ((s(13) as f32) * sf).round() as i32;
        let font_px = font_px.clamp(9, (h - s(8)).max(9));
        let mut cursor_x = pad_x;

        for (i, dev) in state.devices.iter().take(count).enumerate() {
            let caption = state.device_captions[i].as_deref();
            let chip_w = chip_width_for(dev, caption.is_some(), dpi, style, sf);
            let r = RECT {
                left: cursor_x,
                top: s(1),
                right: cursor_x + chip_w,
                bottom: h - s(1),
            };
            cursor_x += chip_w + chip_gap;
            state.chip_rects.push(r);

            let dev_low_thresh = state
                .device_thresholds
                .get(&dev.id)
                .copied()
                .unwrap_or(low_thresh);
            let is_low = !dev.is_charging()
                && !dev.is_inactive()
                && matches!(dev.percent, Some(p) if p <= dev_low_thresh);
            let is_critical_pulse = state.pulse_phase
                && !dev.is_charging()
                && !dev.is_inactive()
                && matches!(dev.percent, Some(p) if p <= 10);
            let hovered = state.hovered_chip == Some(i);
            if !use_unified_capsule || hovered || is_low {
                let chip_r = if use_unified_capsule {
                    RECT {
                        left: r.left,
                        top: s(4),
                        right: r.right,
                        bottom: h - s(4),
                    }
                } else {
                    r
                };
                draw_chip_bg(
                    &mut canvas,
                    &chip_r,
                    radius,
                    light,
                    hovered,
                    is_low,
                    is_critical_pulse,
                    state.pill_bg && !use_unified_capsule,
                    is_floating_island && !use_unified_capsule,
                    state.glass_effect,
                );
            }
            if use_unified_capsule && i + 1 < count {
                let sep_x = (r.right + chip_gap / 2) as f32;
                let sep_h = (h as f32 * 0.44).max(s(12) as f32);
                let sep_y0 = (h as f32 - sep_h) * 0.5;
                let (sr, sg, sb, sa) = if light {
                    (0, 0, 0, 24)
                } else {
                    (255, 255, 255, 32)
                };
                canvas.fill_rounded_rect(
                    sep_x - 0.5,
                    sep_y0,
                    sep_x + 0.5,
                    sep_y0 + sep_h,
                    0.5,
                    sr,
                    sg,
                    sb,
                    sa,
                );
            }

            let (br, bg_c, bb) = if state.monochrome && !is_low {
                if light { (36, 36, 44) } else { (236, 238, 244) }
            } else {
                battery_bar_rgb(dev.percent, dev.status)
            };

            let label = match dev.percent {
                Some(p) if dev.is_charging() => format!("⚡{}", format_percent(p)),
                Some(p) => format_percent(p),
                None => "—".to_string(),
            };
            let (tr, tg, tb, ta) = if is_low {
                if light {
                    (220, 38, 38, 255)
                } else {
                    (252, 165, 165, 255)
                }
            } else if dev.is_inactive() {
                if light {
                    (110, 115, 128, 210)
                } else {
                    (170, 175, 188, 210)
                }
            } else if dev.is_charging() && !state.monochrome {
                if light {
                    (2, 132, 199, 255)
                } else {
                    (125, 211, 252, 255)
                }
            } else if light {
                (24, 24, 28, 255)
            } else {
                (248, 248, 252, 255)
            };

            let label = match caption {
                Some(caption) => format!("{caption}  {label}"),
                None => label,
            };
            if style == TaskbarStyle::PercentOnly {
                let txt_w = (r.right - r.left - s(6)).max(s(22));
                let txt_h = (r.bottom - r.top - s(2)).max(s(14));
                let txt_mask =
                    render_text_mask(txt_w, txt_h, font_px, &label, true, &state.ui_font, true);
                canvas.blit_mask_rect(
                    &txt_mask,
                    txt_w,
                    txt_h,
                    r.left + s(3),
                    r.top + s(1),
                    tr,
                    tg,
                    tb,
                    ta,
                );
                continue;
            }

            // Device vector icon on the left side of the chip
            let icon_x = r.left + s(if compact { 6 } else { 7 });
            let bottom_reserve = if compact { 0 } else { s(4) };
            let icon_y = r.top + (r.bottom - r.top - bottom_reserve - icon_sz) / 2;
            let icon_mask = render_icon_mask(icon_sz, dev.kind);
            let (ir, ig, ib, ia) = if is_low {
                (248, 113, 113, 255)
            } else if dev.is_inactive() {
                if light {
                    (110, 115, 128, 200)
                } else {
                    (165, 170, 184, 200)
                }
            } else if dev.is_charging() && !state.monochrome {
                (56, 189, 248, 255)
            } else if light {
                (28, 28, 34, 245)
            } else {
                (244, 244, 248, 245)
            };
            canvas.blit_mask_rect(&icon_mask, icon_sz, icon_sz, icon_x, icon_y, ir, ig, ib, ia);

            // Live percentage text to the right of the icon
            let txt_x = icon_x + icon_sz + s(if compact { 4 } else { 5 });
            let txt_w = (r.right - s(if compact { 4 } else { 6 }) - txt_x).max(s(22));
            let txt_h = (r.bottom - r.top - if compact { s(2) } else { s(5) }).max(s(14));
            let txt_mask =
                render_text_mask(txt_w, txt_h, font_px, &label, false, &state.ui_font, true);
            canvas.blit_mask_rect(&txt_mask, txt_w, txt_h, txt_x, r.top + s(1), tr, tg, tb, ta);

            // Crisp bottom battery level bar inside the chip (Full style only)
            if style == TaskbarStyle::Full {
                let bar_x0 = (r.left + s(7)) as f32;
                let bar_x1 = (r.right - s(7)) as f32;
                let bar_y1 = (r.bottom - s(if use_unified_capsule { 5 } else { 3 })) as f32;
                let bar_y0 = bar_y1 - s(3).max(2) as f32;
                let (tkr, tkg, tkb, tka) = if light {
                    (0, 0, 0, 38)
                } else {
                    (255, 255, 255, 42)
                };
                canvas.fill_rounded_rect(bar_x0, bar_y0, bar_x1, bar_y1, 1.5, tkr, tkg, tkb, tka);
                if let Some(p) = dev.percent {
                    let full_w = bar_x1 - bar_x0;
                    let fill_w = (full_w * (p as f32 / 100.0)).max(3.0).min(full_w);
                    canvas.fill_rounded_rect(
                        bar_x0,
                        bar_y0,
                        bar_x0 + fill_w,
                        bar_y1,
                        1.5,
                        br,
                        bg_c,
                        bb,
                        245,
                    );
                }
            }
        }
    }

    // Push premultiplied BGRA pixels to the OS via UpdateLayeredWindow (zero flicker, true per-pixel alpha!)
    unsafe {
        let screen_dc = GetDC(null_mut());
        let mem_dc = CreateCompatibleDC(screen_dc);

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut std::ffi::c_void = null_mut();
        let hbm = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !hbm.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(canvas.buf.as_ptr(), bits as *mut u8, canvas.buf.len());
            let old_bm = SelectObject(mem_dc, hbm);

            let dst_pt = POINT { x: win_x, y: win_y };
            let src_pt = POINT { x: 0, y: 0 };
            let sz = SIZE { cx: w, cy: h };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            // For WS_CHILD layered windows, pass pptDst = NULL so UpdateLayeredWindow updates
            // only the alpha surface while SetWindowPos owns the child's taskbar coordinates.
            let ppt_dst = if is_docked {
                null()
            } else {
                &dst_pt as *const POINT
            };
            let hdc_dst = if is_docked { null_mut() } else { screen_dc };

            UpdateLayeredWindow(
                hwnd, hdc_dst, ppt_dst, &sz, mem_dc, &src_pt, 0, &blend, ULW_ALPHA,
            );

            SelectObject(mem_dc, old_bm);
            DeleteObject(hbm);
        }

        DeleteDC(mem_dc);
        ReleaseDC(null_mut(), screen_dc);
    }
}

fn device_captions(devices: &[DeviceBattery]) -> Vec<Option<String>> {
    let candidates: Vec<String> = devices
        .iter()
        .map(|device| {
            let words = device.name.split(|c: char| !c.is_alphanumeric());
            let short_word = words.clone().find(|word| {
                (2..=3).contains(&word.chars().count())
                    && word.chars().any(char::is_uppercase)
                    && !word.chars().any(char::is_lowercase)
            });
            short_word
                .or_else(|| {
                    words
                        .clone()
                        .find(|word| word.chars().any(char::is_alphabetic))
                })
                .unwrap_or_default()
                .chars()
                .flat_map(char::to_uppercase)
                .take(3)
                .collect()
        })
        .collect();

    devices
        .iter()
        .enumerate()
        .map(|(index, device)| {
            let mut peers = devices
                .iter()
                .enumerate()
                .filter(|(i, peer)| *i != index && peer.kind == device.kind)
                .peekable();
            peers.peek()?;
            let (mut collides, mut number) = (candidates[index].is_empty(), 1);
            for (peer_index, peer) in peers {
                collides |= candidates[peer_index] == candidates[index];
                number += usize::from(peer.id < device.id);
            }
            Some(if collides {
                number.to_string()
            } else {
                candidates[index].clone()
            })
        })
        .collect()
}

fn vertical_chip_metrics(
    style: TaskbarStyle,
    captions: &[Option<String>],
    scale: impl Fn(i32) -> i32,
    effective_scale: f32,
) -> (i32, i32) {
    let base = match style {
        TaskbarStyle::PercentOnly => 26,
        TaskbarStyle::Compact => 38,
        TaskbarStyle::Full => 44,
    };
    let scaled = |v| ((scale(v) as f32) * effective_scale).round() as i32;
    let caption_h = if captions.iter().any(Option::is_some) {
        scaled(12).max(scale(9))
    } else {
        0
    };
    (caption_h, scaled(base) + caption_h)
}

fn chip_width_for(
    dev: &DeviceBattery,
    has_caption: bool,
    dpi: u32,
    style: TaskbarStyle,
    scale_factor: f32,
) -> i32 {
    let sf = scale_factor;
    let caption_space = if has_caption { 34 } else { 0 };
    if style == TaskbarStyle::PercentOnly {
        let base = match dev.percent {
            Some(p) if p >= 100 => 48,
            Some(p) if p >= 10 => 42,
            Some(_) => 36,
            None => 32,
        };
        let extra = if dev.is_charging() { 14 } else { 0 };
        return ((((base + extra + caption_space) as f32) * sf) * (dpi as f32) / 96.0).round()
            as i32;
    }
    let base = match dev.percent {
        Some(p) if p >= 100 => 78,
        Some(p) if p >= 10 => 70,
        Some(_) => 62,
        None => 56,
    };
    let compact_adj = if style == TaskbarStyle::Compact {
        -8
    } else {
        0
    };
    let extra = if dev.is_charging() { 16 } else { 0 };
    ((((base + compact_adj + extra + caption_space) as f32) * sf) * (dpi as f32) / 96.0).round()
        as i32
}

#[allow(clippy::too_many_arguments)]
fn draw_chip_bg(
    canvas: &mut Canvas,
    r: &RECT,
    radius: f32,
    light: bool,
    hovered: bool,
    is_low: bool,
    is_critical_pulse: bool,
    show_pill_bg: bool,
    is_floating_island: bool,
    glass_style: bool,
) {
    if !show_pill_bg && !hovered && !is_low {
        return;
    }
    let (fr, fg, fb, fa) = if is_low {
        if is_critical_pulse {
            (239, 68, 68, 72)
        } else if hovered {
            (239, 68, 68, 52)
        } else if is_floating_island {
            (46, 24, 28, 210)
        } else {
            (239, 68, 68, 34)
        }
    } else if is_floating_island {
        match (light, hovered) {
            (false, false) => (26, 28, 36, 210),
            (false, true) => (38, 42, 54, 228),
            (true, false) => (246, 248, 252, 220),
            (true, true) => (234, 238, 246, 236),
        }
    } else if glass_style {
        match (light, hovered) {
            (false, false) => (255, 255, 255, 26),
            (false, true) => (255, 255, 255, 48),
            (true, false) => (255, 255, 255, 86),
            (true, true) => (255, 255, 255, 118),
        }
    } else {
        match (light, hovered) {
            (false, false) => (255, 255, 255, 16),
            (false, true) => (255, 255, 255, 34),
            (true, false) => (0, 0, 0, 12),
            (true, true) => (0, 0, 0, 26),
        }
    };
    let (br, bg, bb, ba) = if is_low {
        (
            248,
            113,
            113,
            if is_critical_pulse {
                185
            } else if hovered {
                130
            } else {
                90
            },
        )
    } else if is_floating_island {
        if light {
            (0, 0, 0, if hovered { 48 } else { 32 })
        } else {
            (255, 255, 255, if hovered { 58 } else { 40 })
        }
    } else if glass_style {
        if light {
            (0, 0, 0, if hovered { 46 } else { 32 })
        } else {
            (255, 255, 255, if hovered { 92 } else { 68 })
        }
    } else if light {
        (0, 0, 0, if hovered { 34 } else { 18 })
    } else {
        (255, 255, 255, if hovered { 42 } else { 22 })
    };
    canvas.fill_rounded_rect(
        r.left as f32,
        r.top as f32,
        r.right as f32,
        r.bottom as f32,
        radius,
        fr,
        fg,
        fb,
        fa,
    );
    canvas.stroke_rounded_rect(
        r.left as f32,
        r.top as f32,
        r.right as f32,
        r.bottom as f32,
        radius,
        br,
        bg,
        bb,
        ba,
    );
}

pub(crate) fn format_tooltip_lines(dev: &DeviceBattery) -> (String, String) {
    let s = tr();
    let pct_str = match dev.percent {
        Some(p) if dev.is_inactive() => format!("~{}", format_percent(p)),
        Some(p) => format_percent(p),
        None => "—".to_string(),
    };
    let mut sub = match dev.status {
        ChargeStatus::Charging => {
            if let Some(eta) = dev.eta_minutes {
                format!("⚡ {} · {}", pct_str, format_charge_eta(eta))
            } else {
                format!("⚡ {} · {}", pct_str, s.charging)
            }
        }
        ChargeStatus::Full => format!("✓ {} · {}", pct_str, s.full),
        ChargeStatus::Sleeping => format!("{} · {}", pct_str, s.sleeping),
        ChargeStatus::Discharging => {
            if let Some(eta) = dev.eta_minutes {
                format!("{} · {}", pct_str, format_eta(eta))
            } else {
                pct_str
            }
        }
        ChargeStatus::Paused => format!("{pct_str} · {}", s.polling_paused),
        ChargeStatus::Disconnected => s.device_disconnected.to_owned(),
        ChargeStatus::Unknown => pct_str,
    };
    if !dev.is_charging()
        && let Some(mins) = dev.since_charge_mins
    {
        sub.push_str(&format!(
            " · {}: {}",
            s.since_charge_prefix,
            format_duration_short(mins)
        ));
    }
    (dev.name.clone(), sub)
}

fn compute_tooltip_pos(
    dock_edge: DockEdge,
    bar_rc: RECT,
    chip_rc: RECT,
    mon: RECT,
    w: i32,
    h: i32,
    gap: i32,
) -> (i32, i32) {
    let chip_cx = bar_rc.left + (chip_rc.left + chip_rc.right) / 2;
    let chip_cy = bar_rc.top + (chip_rc.top + chip_rc.bottom) / 2;
    let min_x = mon.left + gap;
    let max_x = (mon.right - w - gap).max(min_x);
    let min_y = mon.top + gap;
    let max_y = (mon.bottom - h - gap).max(min_y);
    match dock_edge {
        DockEdge::Bottom => {
            let x = (chip_cx - w / 2).clamp(min_x, max_x);
            let above_y = bar_rc.top - h - gap;
            let y = if above_y >= min_y {
                above_y
            } else {
                (bar_rc.bottom + gap).clamp(min_y, max_y)
            };
            (x, y)
        }
        DockEdge::Top => {
            let x = (chip_cx - w / 2).clamp(min_x, max_x);
            let below_y = bar_rc.bottom + gap;
            let y = if below_y + h <= mon.bottom - gap {
                below_y
            } else {
                (bar_rc.top - h - gap).clamp(min_y, max_y)
            };
            (x, y)
        }
        DockEdge::Right => {
            let y = (chip_cy - h / 2).clamp(min_y, max_y);
            let left_x = bar_rc.left - w - gap;
            let x = if left_x >= min_x {
                left_x
            } else {
                (bar_rc.right + gap).clamp(min_x, max_x)
            };
            (x, y)
        }
        DockEdge::Left => {
            let y = (chip_cy - h / 2).clamp(min_y, max_y);
            let right_x = bar_rc.right + gap;
            let x = if right_x + w <= mon.right - gap {
                right_x
            } else {
                (bar_rc.left - w - gap).clamp(min_x, max_x)
            };
            (x, y)
        }
    }
}

fn hide_hover_tooltip(bar_hwnd: HWND, state: &mut BarState) {
    unsafe {
        KillTimer(bar_hwnd, TIMER_HOVER_TIP);
    }
    if state.tip_visible && !state.tip_hwnd.is_null() {
        state.tip_visible = false;
        unsafe {
            ShowWindow(state.tip_hwnd, SW_HIDE);
        }
    }
}

fn show_hover_tooltip(bar_hwnd: HWND, state: &mut BarState, chip_idx: usize) {
    if state.tip_hwnd.is_null() {
        return;
    }
    let Some(dev) = state.devices.get(chip_idx) else {
        hide_hover_tooltip(bar_hwnd, state);
        return;
    };
    let Some(chip_rc) = state.chip_rects.get(chip_idx).copied() else {
        hide_hover_tooltip(bar_hwnd, state);
        return;
    };
    let dpi = unsafe { GetDpiForWindow(bar_hwnd).max(96) };
    let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
    let (line1, line2) = format_tooltip_lines(dev);
    let badge_w = if dev.percent.is_some() { s(44) } else { 0 };
    let title_need =
        measure_text_width(&line1, s(12), &state.ui_font) + s(15) + s(12) + badge_w + s(8);
    let sub_need = measure_text_width(&line2, s(11), &state.ui_font) + s(15) + s(10) + s(8);
    let w = title_need.max(sub_need).clamp(s(170), s(320));
    let h = s(60);

    let light = state.last_light;
    let mut canvas = Canvas::new(w, h);
    let (bg_r, bg_g, bg_b, bg_a) = if light {
        (248, 249, 252, 246)
    } else {
        (26, 28, 35, 246)
    };
    let (bd_r, bd_g, bd_b, bd_a) = if light {
        (190, 195, 208, 220)
    } else {
        (72, 76, 92, 220)
    };
    canvas.fill_rounded_rect(
        0.0,
        0.0,
        w as f32,
        h as f32,
        s(8) as f32,
        bg_r,
        bg_g,
        bg_b,
        bg_a,
    );
    canvas.stroke_rounded_rect(
        0.0,
        0.0,
        w as f32,
        h as f32,
        s(8) as f32,
        bd_r,
        bd_g,
        bd_b,
        bd_a,
    );

    let (ar, ag, ab) = battery_bar_rgb(dev.percent, dev.status);
    canvas.fill_rounded_rect(
        s(6) as f32,
        s(8) as f32,
        s(9) as f32,
        (h - s(8)) as f32,
        1.5,
        ar,
        ag,
        ab,
        245,
    );

    let txt_x = s(15);
    let pct_badge_w = if dev.percent.is_some() { s(44) } else { 0 };
    let name_w = (w - txt_x - s(12) - pct_badge_w).max(s(60));
    let sub_w = (w - txt_x - s(10)).max(s(60));
    let m1 = render_text_mask(name_w, s(18), s(12), &line1, false, &state.ui_font, false);
    let m2 = render_text_mask(sub_w, s(16), s(11), &line2, false, &state.ui_font, false);
    let (t1r, t1g, t1b) = if light { (24, 24, 28) } else { (244, 245, 248) };
    let (t2r, t2g, t2b) = if light { (82, 86, 96) } else { (172, 176, 190) };
    canvas.blit_mask_rect(&m1, name_w, s(18), txt_x, s(7), t1r, t1g, t1b, 255);
    if let Some(pct) = dev.percent {
        let pct_txt = format_percent(pct);
        let pm = render_text_mask(
            pct_badge_w,
            s(18),
            s(12),
            &pct_txt,
            true,
            &state.ui_font,
            true,
        );
        canvas.blit_mask_rect(
            &pm,
            pct_badge_w,
            s(18),
            w - s(8) - pct_badge_w,
            s(7),
            ar,
            ag,
            ab,
            255,
        );
    }
    canvas.blit_mask_rect(&m2, sub_w, s(16), txt_x, s(25), t2r, t2g, t2b, 255);

    // Mini battery progress bar along bottom of hover preview
    let bar_x0 = txt_x as f32;
    let bar_x1 = (w - s(10)) as f32;
    let bar_y0 = s(46) as f32;
    let bar_y1 = s(51) as f32;
    let (tkr, tkg, tkb, tka) = if light {
        (0, 0, 0, 34)
    } else {
        (255, 255, 255, 38)
    };
    canvas.fill_rounded_rect(bar_x0, bar_y0, bar_x1, bar_y1, 2.5, tkr, tkg, tkb, tka);
    if let Some(p) = dev.percent {
        let full_w = bar_x1 - bar_x0;
        let fill_w = (full_w * (p as f32 / 100.0)).max(4.0).min(full_w);
        canvas.fill_rounded_rect(
            bar_x0,
            bar_y0,
            bar_x0 + fill_w,
            bar_y1,
            2.5,
            ar,
            ag,
            ab,
            245,
        );
    }

    unsafe {
        let mut bar_rc: RECT = zeroed();
        if GetWindowRect(bar_hwnd, &mut bar_rc) == 0 {
            return;
        }
        let hmon = MonitorFromWindow(bar_hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(hmon, &mut mi);
        let (x, y) =
            compute_tooltip_pos(state.dock_edge, bar_rc, chip_rc, mi.rcMonitor, w, h, s(6));

        let screen_dc = GetDC(null_mut());
        let mem_dc = CreateCompatibleDC(screen_dc);
        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut core::ffi::c_void = null_mut();
        let hbm = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !hbm.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(canvas.buf.as_ptr(), bits as *mut u8, canvas.buf.len());
            let old_bm = SelectObject(mem_dc, hbm);
            let dst_pt = POINT { x, y };
            let src_pt = POINT { x: 0, y: 0 };
            let sz = SIZE { cx: w, cy: h };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                state.tip_hwnd,
                screen_dc,
                &dst_pt,
                &sz,
                mem_dc,
                &src_pt,
                0,
                &blend,
                ULW_ALPHA,
            );
            SelectObject(mem_dc, old_bm);
            DeleteObject(hbm);
        }
        DeleteDC(mem_dc);
        ReleaseDC(null_mut(), screen_dc);

        ShowWindow(state.tip_hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(
            state.tip_hwnd,
            HWND_TOPMOST,
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
        state.tip_visible = true;
    }
}

unsafe extern "system" fn bar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING && lparam != 0 {
        unsafe {
            let wp = &mut *(lparam as *mut WINDOWPOS);
            if wp.flags & (SWP_NOZORDER | SWP_HIDEWINDOW) == 0 && IsWindowVisible(hwnd) != 0 {
                wp.hwndInsertAfter = if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CHILD != 0 {
                    HWND_TOP
                } else {
                    HWND_TOPMOST
                };
            }
        }
        return 0;
    }
    if !matches!(
        msg,
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_TIMER | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP
    ) {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BarState };
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };

    match msg {
        WM_MOUSEMOVE => {
            if !state.tracking_mouse {
                state.tracking_mouse = true;
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    TrackMouseEvent(&mut tme);
                }
            }
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let hit = state
                .chip_rects
                .iter()
                .position(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
            unsafe {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            }
            if hit != state.hovered_chip {
                state.hovered_chip = hit;
                if let Some(idx) = hit {
                    if state.tip_visible {
                        show_hover_tooltip(hwnd, state, idx);
                    } else {
                        unsafe {
                            SetTimer(hwnd, TIMER_HOVER_TIP, 220, None);
                        }
                    }
                } else {
                    hide_hover_tooltip(hwnd, state);
                }
                let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
                let x0 = state.last_x;
                let y0 = state.last_y;
                let w = state.last_w;
                let h = state.last_h;
                let light = state.last_light;
                if w > 0 && h > 0 {
                    let is_docked = !state.docked_parent.is_null();
                    paint_layered_bar(hwnd, state, x0, y0, w, h, dpi, light, is_docked);
                }
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_HOVER_TIP {
                unsafe {
                    KillTimer(hwnd, TIMER_HOVER_TIP);
                }
                if let Some(idx) = state.hovered_chip {
                    show_hover_tooltip(hwnd, state, idx);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            hide_hover_tooltip(hwnd, state);
            if state.hovered_chip.is_some() {
                state.hovered_chip = None;
                let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
                let x0 = state.last_x;
                let y0 = state.last_y;
                let w = state.last_w;
                let h = state.last_h;
                let light = state.last_light;
                if w > 0 && h > 0 {
                    let is_docked = !state.docked_parent.is_null();
                    paint_layered_bar(hwnd, state, x0, y0, w, h, dpi, light, is_docked);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            hide_hover_tooltip(hwnd, state);
            unsafe {
                PostMessageW(state.owner_hwnd, WM_APP_BAR_LEFT_CLICK, 0, 0);
            }
            0
        }
        WM_RBUTTONUP => {
            hide_hover_tooltip(hwnd, state);
            unsafe {
                PostMessageW(state.owner_hwnd, WM_APP_BAR_RIGHT_CLICK, 0, 0);
            }
            0
        }
        WM_MBUTTONUP => {
            hide_hover_tooltip(hwnd, state);
            unsafe {
                PostMessageW(state.owner_hwnd, WM_APP_BAR_MIDDLE_CLICK, 0, 0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn single_rustyfiles_island_keeps_vertical_placement_available() {
        assert_eq!(
            single_island_span(8, 592, 100, 360, 20, TaskbarPosition::Right),
            (8, 100)
        );
        assert_eq!(
            single_island_span(8, 592, 100, 360, 20, TaskbarPosition::Left),
            (360, 592)
        );
        assert_eq!(
            single_island_span(8, 592, 4, 596, 20, TaskbarPosition::Right),
            (8, 592)
        );
    }

    #[test]
    fn middle_island_leaves_two_separate_widget_slots() {
        assert_eq!(
            span_around_islands(128, 992, Some((480, 840)), 8, 105, TaskbarPosition::Right),
            (848, 992)
        );
        assert_eq!(
            span_around_islands(128, 992, Some((480, 840)), 8, 105, TaskbarPosition::Left),
            (128, 472)
        );
        assert_eq!(
            span_around_islands(128, 992, Some((480, 840)), 8, 210, TaskbarPosition::Right),
            (128, 472)
        );
        assert_eq!(
            span_around_islands(128, 992, Some((130, 990)), 8, 105, TaskbarPosition::Right),
            (128, 128)
        );
    }

    #[test]
    fn partial_bar_reserves_only_the_extent_it_renders() {
        assert_eq!(fit_chip_extent(350, 10, 4, [115; 5]), (254, 2));
        assert_eq!(fit_chip_extent(42, 4, 4, [44; 2]), (0, 0));
        assert_eq!(fit_chip_extent(104, 4, 4, [44; 2]), (100, 2));
    }

    use super::*;

    #[test]
    fn captions_distinguish_same_kind_devices_and_follow_aliases() {
        let mouse = |id: &str, name: &str| DeviceBattery {
            id: id.into(),
            name: name.into(),
            kind: DeviceKind::Mouse,
            connection: crate::model::ConnectionType::Wireless24G,
            percent: Some(50),
            status: crate::model::ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: std::time::Instant::now(),
        };
        let mut devices = [
            mouse("mx", "Logitech MX Master"),
            mouse("pro", "PRO"),
            DeviceBattery {
                kind: DeviceKind::Headset,
                ..mouse("headset", "PRO")
            },
        ];
        assert_eq!(
            device_captions(&devices),
            [Some("MX".into()), Some("PRO".into()), None],
        );

        devices[1].name = "MX".into();
        assert_eq!(
            device_captions(&devices),
            [Some("1".into()), Some("2".into()), None]
        );
        devices.swap(0, 1);
        assert_eq!(
            device_captions(&devices),
            [Some("2".into()), Some("1".into()), None]
        );
        assert_eq!(device_captions(&devices[..1]), [None]);

        for style in [
            TaskbarStyle::PercentOnly,
            TaskbarStyle::Compact,
            TaskbarStyle::Full,
        ] {
            let bare = chip_width_for(&devices[0], false, 144, style, 0.8);
            assert!(chip_width_for(&devices[0], true, 144, style, 0.8) > bare);
            let (no_caption, base_height) = vertical_chip_metrics(style, &[None], |v| v * 2, 0.8);
            let (caption_height, labelled_height) =
                vertical_chip_metrics(style, &device_captions(&devices), |v| v * 2, 0.8);
            assert_eq!(no_caption, 0);
            assert!(caption_height > 0);
            assert_eq!(labelled_height, base_height + caption_height);
        }
    }

    use crate::model::{BatteryEta, ConnectionType};
    use std::time::Instant;

    #[test]
    fn formats_hover_tooltip_lines() {
        let disch = DeviceBattery {
            id: "razer:00c1".into(),
            name: "Razer Viper V3 Pro".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: Some(54),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: Some(BatteryEta::Measured(120)),
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        let (l1, l2) = format_tooltip_lines(&disch);
        assert_eq!(l1, "Razer Viper V3 Pro");
        assert!(l2.contains("54"));

        let chg = DeviceBattery {
            status: ChargeStatus::Charging,
            eta_minutes: Some(BatteryEta::Estimated(20)),
            ..disch.clone()
        };
        let (_, c2) = format_tooltip_lines(&chg);
        assert!(c2.starts_with('⚡'));

        let sleepy = DeviceBattery {
            status: ChargeStatus::Sleeping,
            eta_minutes: None,
            since_charge_mins: Some(150),
            ..disch
        };
        let (_, s2) = format_tooltip_lines(&sleepy);
        assert!(s2.contains(&format!("~{}", format_percent(54))));
        assert!(s2.contains(&format_duration_short(150)));
    }

    #[test]
    fn recognizes_rustyfiles_as_shell_process() {
        assert!(is_shell_exe_name("rustyfiles.exe"));
        assert!(is_shell_exe_name("rustyfiles-shellguard.exe"));
        assert!(is_shell_exe_name("explorer.exe"));
        assert!(!is_shell_exe_name("game.exe"));
    }

    #[test]
    fn builds_rustyfiles_anchor_for_one_bar_and_three_island_dock() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let work_dock = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1000,
        };
        let left_glass = RECT {
            left: 12,
            top: 1028,
            right: 280,
            bottom: 1076,
        };
        let mid_glass = RECT {
            left: 720,
            top: 1004,
            right: 1200,
            bottom: 1076,
        };
        let right_glass = RECT {
            left: 1710,
            top: 1028,
            right: 1908,
            bottom: 1076,
        };
        let backdrop_glass = RECT {
            left: 0,
            top: 1000,
            right: 1920,
            bottom: 1080,
        };

        // 1. One Bar / MergeBar mode (backdrop + 3 islands)
        let one_bar = build_rustyfiles_anchor(
            mon,
            work_dock,
            96,
            &[
                RustyDockWin {
                    hwnd: 1 as HWND,
                    glass: backdrop_glass,
                    is_backdrop: true,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 2 as HWND,
                    glass: left_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 3 as HWND,
                    glass: mid_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 4 as HWND,
                    glass: right_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
            ],
        )
        .expect("one-bar anchor");
        assert!(!one_bar.is_explorer);
        assert!(one_bar.has_backdrop);
        assert_eq!(one_bar.tb_rc.top, 1028);
        assert_eq!(one_bar.tb_rc.bottom, 1076);
        assert_eq!(one_bar.tray_rc.left, 1710);
        assert_eq!(one_bar.left_rc.right, 280);
        assert_eq!(one_bar.interior_islands, Some((720, 1200)));
        assert_eq!(one_bar.hwnd, 4 as HWND);

        // 2. 3-Island floating dock mode (no backdrop, plus tiny 6x6 DockCorner that must be ignored)
        let corner_glass = RECT {
            left: 1914,
            top: 1074,
            right: 1920,
            bottom: 1080,
        };
        let three_island = build_rustyfiles_anchor(
            mon,
            work_dock,
            96,
            &[
                RustyDockWin {
                    hwnd: 2 as HWND,
                    glass: left_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 3 as HWND,
                    glass: mid_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 4 as HWND,
                    glass: right_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 5 as HWND,
                    glass: corner_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
            ],
        )
        .expect("3-island anchor");
        assert!(!three_island.has_backdrop);
        assert_eq!(three_island.tb_rc.top, 1028);
        assert_eq!(three_island.tb_rc.bottom, 1076);
        assert_eq!(three_island.tray_rc.left, 1710);
        assert_eq!(three_island.hwnd, 4 as HWND);

        // 3. Backdrop-only fallback
        let bd_only = build_rustyfiles_anchor(
            mon,
            work_dock,
            96,
            &[RustyDockWin {
                hwnd: 1 as HWND,
                glass: backdrop_glass,
                is_backdrop: true,
                edge: DockEdge::Bottom,
            }],
        )
        .expect("backdrop-only anchor");
        assert_eq!(bd_only.dock_edge, DockEdge::Bottom);
        assert_eq!(bd_only.tb_rc.top, 1000);
        assert_eq!(bd_only.tb_rc.bottom, 1080);
        assert_eq!(bd_only.hwnd, 1 as HWND);

        // 4. Right-edge vertical dock mode
        let v_top = RECT {
            left: 1860,
            top: 12,
            right: 1912,
            bottom: 240,
        };
        let v_bot = RECT {
            left: 1860,
            top: 860,
            right: 1912,
            bottom: 1068,
        };
        let vert = build_rustyfiles_anchor(
            mon,
            mon,
            96,
            &[
                RustyDockWin {
                    hwnd: 10 as HWND,
                    glass: v_top,
                    is_backdrop: false,
                    edge: DockEdge::Right,
                },
                RustyDockWin {
                    hwnd: 11 as HWND,
                    glass: v_bot,
                    is_backdrop: false,
                    edge: DockEdge::Right,
                },
            ],
        )
        .expect("vertical right-edge anchor");
        assert_eq!(vert.dock_edge, DockEdge::Right);
        assert_eq!(vert.tb_rc.left, 1860);
        assert_eq!(vert.tb_rc.right, 1912);
        assert_eq!(vert.tray_rc.top, 860);
        assert_eq!(vert.left_rc.bottom, 240);

        // 5. Left-edge vertical dock & Top-edge horizontal dock
        let left_v = build_rustyfiles_anchor(
            mon,
            mon,
            96,
            &[RustyDockWin {
                hwnd: 12 as HWND,
                glass: RECT {
                    left: 8,
                    top: 860,
                    right: 60,
                    bottom: 1068,
                },
                is_backdrop: false,
                edge: DockEdge::Left,
            }],
        )
        .expect("vertical left-edge anchor");
        assert_eq!(left_v.dock_edge, DockEdge::Left);
        assert_eq!(left_v.tb_rc.left, 8);
        assert_eq!(left_v.tb_rc.right, 60);

        let top_h = build_rustyfiles_anchor(
            mon,
            RECT {
                left: 0,
                top: 48,
                right: 1920,
                bottom: 1080,
            },
            96,
            &[RustyDockWin {
                hwnd: 13 as HWND,
                glass: RECT {
                    left: 1710,
                    top: 4,
                    right: 1908,
                    bottom: 48,
                },
                is_backdrop: false,
                edge: DockEdge::Top,
            }],
        )
        .expect("top-edge anchor");
        assert_eq!(top_h.dock_edge, DockEdge::Top);
        assert_eq!(top_h.tb_rc.top, 4);
        assert_eq!(top_h.tb_rc.bottom, 48);

        // 6. Tooltip placement across all 4 edges & axis offset clamping
        let chip = RECT {
            left: 0,
            top: 0,
            right: 60,
            bottom: 40,
        };
        let (_, ty_top) = compute_tooltip_pos(
            DockEdge::Top,
            RECT {
                left: 1500,
                top: 4,
                right: 1650,
                bottom: 48,
            },
            chip,
            mon,
            200,
            60,
            6,
        );
        assert_eq!(ty_top, 54);
        let (tx_left, _) = compute_tooltip_pos(
            DockEdge::Left,
            RECT {
                left: 8,
                top: 600,
                right: 60,
                bottom: 700,
            },
            chip,
            mon,
            200,
            60,
            6,
        );
        assert_eq!(tx_left, 66);

        assert_eq!(apply_axis_offset(500, -40, 100, 900), 460);
        assert_eq!(apply_axis_offset(110, -40, 100, 900), 100);
        assert_eq!(apply_axis_offset(890, 40, 100, 900), 900);
    }

    #[test]
    fn empty_or_short_masks_do_not_panic() {
        let mut canvas = Canvas::new(16, 16);
        canvas.blit_mask_rect(&[], 8, 8, 0, 0, 255, 255, 255, 255);
        canvas.blit_mask_rect(&[0u8; 4], 8, 8, 0, 0, 255, 255, 255, 255);
        canvas.blit_mask_rect(&[], 0, 0, 0, 0, 255, 255, 255, 255);

        assert!(downsample_2x(&[], 8, 8).is_empty());
        assert!(downsample_2x(&[0u8; 16], 8, 8).is_empty());
        assert!(downsample_2x(&[0u8; 16], 1, 1).is_empty());
    }

    #[test]
    fn explorer_detects_all_dock_edges_on_offset_monitor() {
        let monitor = RECT {
            left: -1920,
            top: -100,
            right: 0,
            bottom: 980,
        };
        let cases = [
            (
                RECT {
                    bottom: -52,
                    ..monitor
                },
                DockEdge::Top,
            ),
            (
                RECT {
                    top: 932,
                    ..monitor
                },
                DockEdge::Bottom,
            ),
            (
                RECT {
                    right: -1872,
                    ..monitor
                },
                DockEdge::Left,
            ),
            (
                RECT {
                    left: -48,
                    ..monitor
                },
                DockEdge::Right,
            ),
        ];
        for (bar, expected) in cases {
            assert_eq!(dock_edge_for_rect(&monitor, &bar), expected);
        }
    }
    #[test]
    fn rustyfiles_dock_geometry_rejects_an_interior_flyout_and_accepts_offscreen_islands() {
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        let flyout = RECT {
            left: 640,
            top: 542,
            right: 950,
            bottom: 700,
        };
        assert_eq!(
            rustyfiles_dock_edge(&monitor, &monitor, &flyout, 96, false),
            None
        );

        let offscreen_islands = [
            (
                RECT {
                    left: 640,
                    top: 1440,
                    right: 950,
                    bottom: 1490,
                },
                DockEdge::Bottom,
            ),
            (
                RECT {
                    left: 640,
                    top: -50,
                    right: 950,
                    bottom: 0,
                },
                DockEdge::Top,
            ),
            (
                RECT {
                    left: -50,
                    top: 542,
                    right: 0,
                    bottom: 700,
                },
                DockEdge::Left,
            ),
            (
                RECT {
                    left: 2560,
                    top: 542,
                    right: 2610,
                    bottom: 700,
                },
                DockEdge::Right,
            ),
        ];
        for (geometry, edge) in offscreen_islands {
            assert_eq!(
                rustyfiles_dock_edge(&monitor, &monitor, &geometry, 96, true),
                Some(edge)
            );
        }
    }

    #[test]
    fn floating_window_above_dock_band_cannot_replace_right_island() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1000,
        };
        let geometries = [
            (
                1 as HWND,
                RECT {
                    left: 12,
                    top: 1028,
                    right: 280,
                    bottom: 1076,
                },
            ),
            (
                2 as HWND,
                RECT {
                    left: 720,
                    top: 1028,
                    right: 1200,
                    bottom: 1076,
                },
            ),
            (
                3 as HWND,
                RECT {
                    left: 1710,
                    top: 1028,
                    right: 1908,
                    bottom: 1076,
                },
            ),
            // This window passes the old 220 px edge-distance test and extends
            // farther right than the real island, but sits above the dock band.
            (
                4 as HWND,
                RECT {
                    left: 1860,
                    top: 950,
                    right: 1920,
                    bottom: 982,
                },
            ),
        ];
        let items = geometries
            .into_iter()
            .filter_map(|(hwnd, glass)| {
                rustyfiles_dock_edge(&mon, &work, &glass, 96, true).map(|edge| RustyDockWin {
                    hwnd,
                    glass,
                    is_backdrop: false,
                    edge,
                })
            })
            .collect::<Vec<_>>();

        let anchor = build_rustyfiles_anchor(mon, work, 96, &items).expect("dock anchor");
        assert_eq!(anchor.tray_rc.left, 1710);
        assert_eq!(anchor.hwnd, 3 as HWND);
    }

    #[test]
    fn dock_band_accepts_four_edges_and_offscreen_islands_at_high_dpi() {
        let monitor = RECT {
            left: -1920,
            top: -1080,
            right: 0,
            bottom: 0,
        };
        let work = RECT {
            left: -1848,
            top: -1008,
            right: -72,
            bottom: -72,
        };
        let windows = [
            (
                DockEdge::Bottom,
                RECT {
                    left: -700,
                    top: -72,
                    right: -300,
                    bottom: -4,
                },
                RECT {
                    left: -700,
                    top: -240,
                    right: -300,
                    bottom: -160,
                },
            ),
            (
                DockEdge::Top,
                RECT {
                    left: -700,
                    top: -1076,
                    right: -300,
                    bottom: -1008,
                },
                RECT {
                    left: -700,
                    top: -880,
                    right: -300,
                    bottom: -800,
                },
            ),
            (
                DockEdge::Right,
                RECT {
                    left: -72,
                    top: -700,
                    right: -4,
                    bottom: -300,
                },
                RECT {
                    left: -240,
                    top: -700,
                    right: -160,
                    bottom: -300,
                },
            ),
            (
                DockEdge::Left,
                RECT {
                    left: -1916,
                    top: -700,
                    right: -1848,
                    bottom: -300,
                },
                RECT {
                    left: -1760,
                    top: -700,
                    right: -1680,
                    bottom: -300,
                },
            ),
        ];
        for (edge, island, floating) in windows {
            assert_eq!(
                rustyfiles_dock_edge(&monitor, &work, &island, 144, true),
                Some(edge)
            );
            assert_eq!(
                rustyfiles_dock_edge(&monitor, &work, &floating, 144, true),
                None
            );
        }
        let hidden_bottom = RECT {
            left: -700,
            top: 4,
            right: -300,
            bottom: 72,
        };
        assert_eq!(
            rustyfiles_dock_edge(&monitor, &monitor, &hidden_bottom, 144, true),
            Some(DockEdge::Bottom)
        );
    }

    #[test]
    fn rustyfiles_glass_band_anchors_on_all_four_edges_at_high_dpi() {
        let mon = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let cases = [
            (RECT { bottom: 72, ..mon }, DockEdge::Top),
            (RECT { top: 1008, ..mon }, DockEdge::Bottom),
            (
                RECT {
                    right: -1836,
                    ..mon
                },
                DockEdge::Left,
            ),
            (RECT { left: -84, ..mon }, DockEdge::Right),
        ];
        for (glass, edge) in cases {
            let anchor = build_rustyfiles_anchor(
                mon,
                mon,
                144,
                &[RustyDockWin {
                    hwnd: null_mut(),
                    glass,
                    is_backdrop: true,
                    edge,
                }],
            )
            .expect("glass dock should produce an anchor");
            assert_eq!(anchor.dock_edge, edge);
            assert_eq!(anchor.dpi, 144);
            assert!(anchor.has_backdrop);
            assert!(!anchor.is_explorer);
            assert_eq!(
                (
                    anchor.tb_rc.left,
                    anchor.tb_rc.top,
                    anchor.tb_rc.right,
                    anchor.tb_rc.bottom
                ),
                (glass.left, glass.top, glass.right, glass.bottom)
            );
        }
    }

    #[test]
    fn taskbar_renders_battery_percent_with_all_font_presets() {
        for face in crate::font::PRESETS {
            let bitmap = render_text_mask(26, 22, 15, "100%", true, face, true);
            assert_eq!(bitmap.len(), 26 * 22 * 4);
            assert!(
                bitmap.iter().any(|&channel| channel > 0),
                "empty text mask for {face}"
            );
        }
    }
    #[test]
    fn audit_rustyfiles_flyout_near_taskbar_is_not_a_dock() {
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        // Same dimensions as the observed 310x158 flyout, now near the bottom edge.
        let flyout = RECT {
            left: 640,
            top: 1240,
            right: 950,
            bottom: 1398,
        };
        assert_eq!(
            rustyfiles_dock_edge(&monitor, &monitor, &flyout, 96, false),
            None
        );
    }

    #[test]
    fn audit_offscreen_dock_does_not_match_a_different_monitors_perpendicular_edge() {
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let offscreen = RECT {
            left: 2000,
            top: 1100,
            right: 2080,
            bottom: 1140,
        };
        assert_eq!(
            rustyfiles_dock_edge(&monitor, &monitor, &offscreen, 96, true),
            None
        );
    }
}
