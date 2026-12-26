use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, GetDC, ReleaseDC,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

use crate::model::{ChargeStatus, DeviceKind};

/// 4x7 crisp pixel glyphs for digits 0-9 (used for compact 3-digit "100")
const FONT_4X7: [[u8; 7]; 10] = [
    [0b0110, 0b1001, 0b1001, 0b1001, 0b1001, 0b1001, 0b0110], // 0
    [0b0010, 0b0110, 0b0010, 0b0010, 0b0010, 0b0010, 0b0111], // 1
    [0b0110, 0b1001, 0b0001, 0b0010, 0b0100, 0b1000, 0b1111], // 2
    [0b1110, 0b0001, 0b0001, 0b0110, 0b0001, 0b0001, 0b1110], // 3
    [0b1001, 0b1001, 0b1001, 0b1111, 0b0001, 0b0001, 0b0001], // 4
    [0b1111, 0b1000, 0b1000, 0b1110, 0b0001, 0b0001, 0b1110], // 5
    [0b0111, 0b1000, 0b1000, 0b1110, 0b1001, 0b1001, 0b0110], // 6
    [0b1111, 0b0001, 0b0010, 0b0010, 0b0100, 0b0100, 0b0100], // 7
    [0b0110, 0b1001, 0b1001, 0b0110, 0b1001, 0b1001, 0b0110], // 8
    [0b0110, 0b1001, 0b1001, 0b0111, 0b0001, 0b0001, 0b1110], // 9
];

/// 5x9 bold crisp pixel glyphs for digits 0-9 (primary 1-digit and 2-digit display)
const FONT_5X9: [[u8; 9]; 10] = [
    [
        0b01110, 0b11011, 0b11011, 0b11011, 0b11011, 0b11011, 0b11011, 0b11011, 0b01110,
    ], // 0
    [
        0b00110, 0b01110, 0b11110, 0b00110, 0b00110, 0b00110, 0b00110, 0b00110, 0b11111,
    ], // 1
    [
        0b01110, 0b11011, 0b00011, 0b00011, 0b00110, 0b01100, 0b11000, 0b11000, 0b11111,
    ], // 2
    [
        0b01110, 0b11011, 0b00011, 0b00011, 0b01110, 0b00011, 0b00011, 0b11011, 0b01110,
    ], // 3
    [
        0b00011, 0b00111, 0b01111, 0b11011, 0b11011, 0b11111, 0b00011, 0b00011, 0b00011,
    ], // 4
    [
        0b11111, 0b11000, 0b11000, 0b11110, 0b00011, 0b00011, 0b00011, 0b11011, 0b01110,
    ], // 5
    [
        0b01110, 0b11011, 0b11000, 0b11110, 0b11011, 0b11011, 0b11011, 0b11011, 0b01110,
    ], // 6
    [
        0b11111, 0b11011, 0b00011, 0b00110, 0b00110, 0b01100, 0b01100, 0b01100, 0b01100,
    ], // 7
    [
        0b01110, 0b11011, 0b11011, 0b11011, 0b01110, 0b11011, 0b11011, 0b11011, 0b01110,
    ], // 8
    [
        0b01110, 0b11011, 0b11011, 0b11011, 0b01111, 0b00011, 0b00011, 0b11011, 0b01110,
    ], // 9
];

/// 5x7 crisp percent sign for single-digit readings (e.g. "6%")
const GLYPH_PERCENT_5X7: [u8; 7] = [
    0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011,
];

/// 3x7 compact '1' for "100"
const GLYPH_ONE_3X7: [u8; 7] = [0b010, 0b110, 0b010, 0b010, 0b010, 0b010, 0b111];

#[derive(Clone, Copy)]
struct Rgba {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

impl Rgba {
    const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

static COLOR_RED_PCT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(20);
static COLOR_YELLOW_PCT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(50);

pub fn set_battery_color_thresholds(red_pct: u8, yellow_pct: u8) {
    let (red, yellow) = crate::config::normalize_color_thresholds(red_pct, yellow_pct);
    COLOR_RED_PCT.store(red, std::sync::atomic::Ordering::Relaxed);
    COLOR_YELLOW_PCT.store(yellow, std::sync::atomic::Ordering::Relaxed);
}

pub fn battery_bar_rgb_with_thresholds(
    percent: Option<u8>,
    status: ChargeStatus,
    red_pct: u8,
    yellow_pct: u8,
) -> (u8, u8, u8) {
    match status {
        ChargeStatus::Charging => (56, 189, 248), // Sky blue
        ChargeStatus::Full => (52, 211, 153),     // Emerald
        ChargeStatus::Sleeping | ChargeStatus::Disconnected | ChargeStatus::Paused => {
            (148, 163, 184)
        } // Slate gray
        _ => match percent {
            Some(p) if p <= red_pct => (239, 68, 68),    // Vibrant Red
            Some(p) if p < yellow_pct => (245, 158, 11), // Warm Amber
            Some(_) => (34, 197, 94),                    // Crisp Green
            None => (148, 163, 184),
        },
    }
}

pub fn battery_bar_rgb(percent: Option<u8>, status: ChargeStatus) -> (u8, u8, u8) {
    battery_bar_rgb_with_thresholds(
        percent,
        status,
        COLOR_RED_PCT.load(std::sync::atomic::Ordering::Relaxed),
        COLOR_YELLOW_PCT.load(std::sync::atomic::Ordering::Relaxed),
    )
}

pub fn kind_accent_rgb(kind: DeviceKind) -> (u8, u8, u8) {
    match kind {
        DeviceKind::Mouse => (167, 139, 250),    // Violet
        DeviceKind::Headset => (45, 212, 191),   // Teal
        DeviceKind::Gamepad => (96, 165, 250),   // Sky/Blue
        DeviceKind::Keyboard => (251, 191, 36),  // Gold
        DeviceKind::Speaker => (244, 114, 182),  // Pink
        DeviceKind::Phone => (56, 189, 248),     // Cyan
        DeviceKind::Bluetooth => (59, 130, 246), // Bluetooth Blue
        DeviceKind::Laptop => (56, 189, 248),    // Sky Cyan
        DeviceKind::Ups => (251, 146, 60),       // Amber Orange
    }
}

struct Grid16 {
    px: [Rgba; 16 * 16],
}

impl Grid16 {
    fn new() -> Self {
        Self {
            px: [Rgba::new(0, 0, 0, 0); 256],
        }
    }

    fn set(&mut self, x: i32, y: i32, c: Rgba) {
        if (0..16).contains(&x) && (0..16).contains(&y) {
            self.px[(y * 16 + x) as usize] = c;
        }
    }

    fn fill_rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, c: Rgba) {
        for y in y0..(y0 + h) {
            for x in x0..(x0 + w) {
                self.set(x, y, c);
            }
        }
    }

    fn draw_5x9(&mut self, digit: usize, x0: i32, y0: i32, c: Rgba) {
        let rows = FONT_5X9[digit.min(9)];
        for (dy, &row) in rows.iter().enumerate() {
            for dx in 0..5 {
                if (row & (1 << (4 - dx))) != 0 {
                    self.set(x0 + dx, y0 + dy as i32, c);
                }
            }
        }
    }

    fn draw_4x7(&mut self, digit: usize, x0: i32, y0: i32, c: Rgba) {
        let rows = FONT_4X7[digit.min(9)];
        for (dy, &row) in rows.iter().enumerate() {
            for dx in 0..4 {
                if (row & (1 << (3 - dx))) != 0 {
                    self.set(x0 + dx, y0 + dy as i32, c);
                }
            }
        }
    }

    fn draw_one_3x7(&mut self, x0: i32, y0: i32, c: Rgba) {
        for (dy, &row) in GLYPH_ONE_3X7.iter().enumerate() {
            for dx in 0..3 {
                if (row & (1 << (2 - dx))) != 0 {
                    self.set(x0 + dx, y0 + dy as i32, c);
                }
            }
        }
    }

    fn draw_percent_5x7(&mut self, x0: i32, y0: i32, c: Rgba) {
        for (dy, &row) in GLYPH_PERCENT_5X7.iter().enumerate() {
            for dx in 0..5 {
                if (row & (1 << (4 - dx))) != 0 {
                    self.set(x0 + dx, y0 + dy as i32, c);
                }
            }
        }
    }
}

/// Render a razor-sharp 32-bit ARGB Windows tray HICON at the exact target DPI icon size.
pub fn create_battery_icon(
    size: i32,
    percent: Option<u8>,
    status: ChargeStatus,
    kind_badge: Option<DeviceKind>,
    light_taskbar: bool,
) -> HICON {
    let size = size.clamp(16, 64);
    let mut g = Grid16::new();
    let (bar_r, bar_g, bar_b) = battery_bar_rgb(percent, status);
    let bar_col = Rgba::new(bar_r, bar_g, bar_b, 255);

    let text_col = if status == ChargeStatus::Charging {
        if light_taskbar {
            Rgba::new(2, 132, 199, 255)
        } else {
            Rgba::new(125, 211, 252, 255)
        }
    } else if matches!(
        percent,
        Some(p) if p <= COLOR_RED_PCT.load(std::sync::atomic::Ordering::Relaxed)
    ) && !matches!(
        status,
        ChargeStatus::Sleeping | ChargeStatus::Disconnected | ChargeStatus::Paused
    ) {
        if light_taskbar {
            Rgba::new(220, 38, 38, 255)
        } else {
            Rgba::new(252, 165, 165, 255)
        }
    } else if matches!(
        status,
        ChargeStatus::Sleeping | ChargeStatus::Disconnected | ChargeStatus::Paused
    ) {
        if light_taskbar {
            Rgba::new(100, 116, 139, 230)
        } else {
            Rgba::new(180, 190, 204, 230)
        }
    } else if light_taskbar {
        Rgba::new(20, 20, 24, 255)
    } else {
        Rgba::new(255, 255, 255, 255)
    };

    let track_col = if light_taskbar {
        Rgba::new(0, 0, 0, 58)
    } else {
        Rgba::new(255, 255, 255, 62)
    };

    // Optional top micro-indicator for multi-icon mode so each device type is distinguishable at a glance
    let digit_y = if let Some(kind) = kind_badge {
        let (kr, kg, kb) = kind_accent_rgb(kind);
        let kc = Rgba::new(kr, kg, kb, 255);
        g.fill_rect(4, 0, 8, 1, kc);
        2
    } else {
        1
    };

    match percent {
        Some(pct) => {
            let pct = pct.min(100);
            if pct >= 100 {
                // "100" using 3+1+4+1+4 = 13px centered at x=1
                let y = digit_y + 1;
                g.draw_one_3x7(1, y, text_col);
                g.draw_4x7(0, 5, y, text_col);
                g.draw_4x7(0, 10, y, text_col);
            } else if pct >= 10 {
                // Two bold 5x9 digits: 5 + 2 + 5 = 12px centered at x=2
                let d1 = (pct / 10) as usize;
                let d2 = (pct % 10) as usize;
                g.draw_5x9(d1, 2, digit_y, text_col);
                g.draw_5x9(d2, 9, digit_y, text_col);
            } else {
                // Single digit + compact %: 5 + 1 + 5 = 11px centered at x=2
                g.draw_5x9(pct as usize, 2, digit_y, text_col);
                let pct_col = Rgba::new(text_col.r, text_col.g, text_col.b, 205);
                g.draw_percent_5x7(9, digit_y + 2, pct_col);
            }

            // Bottom battery bar (x=1..15, y=12..15 -> 14px wide, 3px tall)
            g.fill_rect(1, 12, 14, 3, track_col);
            let fill_w = (((pct as f32) / 100.0) * 14.0).round() as i32;
            let fill_w = fill_w.clamp(1, 14);
            g.fill_rect(1, 12, fill_w, 3, bar_col);
        }
        None => {
            // Minimal sleek battery outline with dash (no active devices)
            let outline = if light_taskbar {
                Rgba::new(60, 60, 70, 220)
            } else {
                Rgba::new(210, 215, 225, 220)
            };
            // Battery body: x=1..14, y=4..12
            g.fill_rect(1, 4, 12, 1, outline);
            g.fill_rect(1, 11, 12, 1, outline);
            g.fill_rect(1, 4, 1, 8, outline);
            g.fill_rect(12, 4, 1, 8, outline);
            // Positive terminal cap
            g.fill_rect(13, 6, 2, 4, outline);
            // Subtle center dash
            g.fill_rect(5, 7, 4, 2, Rgba::new(outline.r, outline.g, outline.b, 160));
        }
    }

    build_hicon_from_grid(&g, size)
}

fn build_hicon_from_grid(grid: &Grid16, size: i32) -> HICON {
    unsafe {
        let hdc = GetDC(null_mut());

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = size;
        bmi.bmiHeader.biHeight = -size; // top-down DIB
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut std::ffi::c_void = null_mut();
        let hbm_color = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        ReleaseDC(null_mut(), hdc);

        if hbm_color.is_null() || bits.is_null() {
            return null_mut();
        }

        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);

        // Nearest-neighbor for exact integer multiples (16, 32, 48, 64) for ultra-crisp pixel edges,
        // and clean area/box sampling for fractional DPIs (20, 24)
        let exact_int = size % 16 == 0;
        for y in 0..size {
            for x in 0..size {
                let c = if exact_int {
                    let sx = (x * 16) / size;
                    let sy = (y * 16) / size;
                    grid.px[(sy * 16 + sx) as usize]
                } else {
                    // Sharp area-weighted sample over 2x2 subpixels so 125% (20px) and 150% (24px) look crisp
                    let mut r_acc = 0f32;
                    let mut g_acc = 0f32;
                    let mut b_acc = 0f32;
                    let mut a_acc = 0f32;
                    let inv = 16.0 / (size as f32);
                    for sy_sub in 0..2 {
                        for sx_sub in 0..2 {
                            let fx = ((x as f32) + 0.25 + 0.5 * (sx_sub as f32)) * inv;
                            let fy = ((y as f32) + 0.25 + 0.5 * (sy_sub as f32)) * inv;
                            let sx = (fx as i32).clamp(0, 15);
                            let sy = (fy as i32).clamp(0, 15);
                            let p = grid.px[(sy * 16 + sx) as usize];
                            let a = (p.a as f32) / 255.0;
                            r_acc += (p.r as f32) * a;
                            g_acc += (p.g as f32) * a;
                            b_acc += (p.b as f32) * a;
                            a_acc += a;
                        }
                    }
                    let a_avg = (a_acc / 4.0).clamp(0.0, 1.0);
                    if a_avg > 0.01 {
                        let inv_a = 1.0 / (a_acc.max(0.001));
                        Rgba::new(
                            (r_acc * inv_a).round().clamp(0.0, 255.0) as u8,
                            (g_acc * inv_a).round().clamp(0.0, 255.0) as u8,
                            (b_acc * inv_a).round().clamp(0.0, 255.0) as u8,
                            (a_avg * 255.0).round().clamp(0.0, 255.0) as u8,
                        )
                    } else {
                        Rgba::new(0, 0, 0, 0)
                    }
                };

                // BGRA layout for Win32 32bpp DIB
                let off = ((y * size + x) * 4) as usize;
                dst[off] = c.b;
                dst[off + 1] = c.g;
                dst[off + 2] = c.r;
                dst[off + 3] = c.a;
            }
        }

        // All-zero 1bpp AND mask so alpha channel drives transparency
        let mask_stride = (((size + 15) / 16) * 2) as usize;
        let mask_bytes = vec![0u8; mask_stride * (size as usize)];
        let hbm_mask = CreateBitmap(size, size, 1, 1, mask_bytes.as_ptr() as *const _);

        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&ii);

        DeleteObject(hbm_color);
        if !hbm_mask.is_null() {
            DeleteObject(hbm_mask);
        }

        hicon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_color_thresholds_respect_custom_boundaries() {
        let red = (239, 68, 68);
        let amber = (245, 158, 11);
        let green = (34, 197, 94);
        assert_eq!(
            battery_bar_rgb_with_thresholds(Some(25), ChargeStatus::Discharging, 20, 50),
            amber
        );
        assert_eq!(
            battery_bar_rgb_with_thresholds(Some(25), ChargeStatus::Discharging, 30, 60),
            red
        );
        assert_eq!(
            battery_bar_rgb_with_thresholds(Some(45), ChargeStatus::Discharging, 15, 40),
            green
        );
        assert_eq!(
            battery_bar_rgb_with_thresholds(Some(45), ChargeStatus::Discharging, 20, 50),
            amber
        );
    }
}
