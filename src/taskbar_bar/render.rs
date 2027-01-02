use super::*;
use windows_sys::Win32::Graphics::Gdi::{FW_BOLD, GdiFlush, HBITMAP, HGDIOBJ};

struct DibSurface {
    screen_dc: HDC,
    mem_dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    len: usize,
}

impl DibSurface {
    fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        if len > isize::MAX as usize {
            return None;
        }
        unsafe {
            let screen_dc = GetDC(null_mut());
            if screen_dc.is_null() {
                return None;
            }
            let mut surface = Self {
                screen_dc,
                mem_dc: null_mut(),
                bitmap: null_mut(),
                previous: null_mut(),
                bits: null_mut(),
                len,
            };
            surface.mem_dc = CreateCompatibleDC(screen_dc);
            if surface.mem_dc.is_null() {
                return None;
            }
            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w;
            bmi.bmiHeader.biHeight = -h;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            let mut bits = null_mut();
            surface.bitmap =
                CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if surface.bitmap.is_null() || bits.is_null() {
                return None;
            }
            surface.bits = bits.cast();
            let previous = SelectObject(surface.mem_dc, surface.bitmap);
            if previous.is_null() || previous as isize == -1 {
                return None;
            }
            surface.previous = previous;
            Some(surface)
        }
    }

    // The exclusive borrow prevents simultaneous access to the owned DIB bytes in Rust.
    fn pixels(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.len) }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.mem_dc, self.previous);
            }
            if !self.mem_dc.is_null() {
                DeleteDC(self.mem_dc);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            ReleaseDC(null_mut(), self.screen_dc);
        }
    }
}

/// Premultiplied 32-bit BGRA software canvas for crisp per-pixel transparent rendering.
pub(super) struct Canvas {
    w: i32,
    h: i32,
    /// BGRA bytes (premultiplied alpha)
    buf: Vec<u8>,
}

impl Canvas {
    pub(super) fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let len = w.checked_mul(h)?.checked_mul(4)? as usize;
        let mut buf = Vec::new();
        buf.try_reserve_exact(len).ok()?;
        buf.resize(len, 0);
        Some(Self { w, h, buf })
    }

    pub(super) fn present(&self, hwnd: HWND, x: i32, y: i32, docked: bool) -> bool {
        let Some(mut surface) = DibSurface::new(self.w, self.h) else {
            return false;
        };
        surface.pixels().copy_from_slice(&self.buf);
        let dst = POINT { x, y };
        let src = POINT { x: 0, y: 0 };
        let size = SIZE {
            cx: self.w,
            cy: self.h,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // The child's position is owned by SetWindowPos; do not pass screen coordinates.
        let dst_ptr = if docked { null() } else { &dst };
        let dst_dc = if docked {
            null_mut()
        } else {
            surface.screen_dc
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                dst_dc,
                dst_ptr,
                &size,
                surface.mem_dc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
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

    /// Antialiased circular progress ring starting at 12 o'clock and sweeping clockwise.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stroke_ring_arc(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        thickness: f32,
        fraction: f32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    ) {
        let half_t = thickness * 0.5;
        let outer = radius + half_t + 1.0;
        let min_x = (cx - outer).floor().max(0.0) as i32;
        let max_x = (cx + outer).ceil().min((self.w - 1) as f32) as i32;
        let min_y = (cy - outer).floor().max(0.0) as i32;
        let max_y = (cy + outer).ceil().min((self.h - 1) as f32) as i32;
        let sweep = fraction.clamp(0.0, 1.0) * std::f32::consts::TAU;
        if sweep <= 0.001 {
            return;
        }
        let full = sweep >= std::f32::consts::TAU - 0.002;
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let dx = (px as f32 + 0.5) - cx;
                let dy = (py as f32 + 0.5) - cy;
                let dist = dx.hypot(dy);
                let ring_d = (dist - radius).abs() - half_t;
                let cov = (0.5 - ring_d).clamp(0.0, 1.0);
                if cov <= 0.004 {
                    continue;
                }
                if !full {
                    let mut angle = dy.atan2(dx) + std::f32::consts::FRAC_PI_2;
                    if angle < 0.0 {
                        angle += std::f32::consts::TAU;
                    }
                    if angle > sweep {
                        continue;
                    }
                }
                let pa = ((a as f32) * cov).round() as u8;
                self.blend_px(px, py, r, g, b, pa);
            }
        }
    }

    /// Anti-aliased rounded rectangle using signed distance field coverage.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fill_rounded_rect(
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
    pub(super) fn stroke_rounded_rect(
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
        opacity_pct: u8,
        addon: Option<TaskbarTheme>,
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

        let rf_bg = crate::rustyfiles_sync::load_rustyfiles_theme(!light)
            .filter(|rf| (!rf.dark) == light)
            .and_then(|rf| rf.window_bg);
        let op = f32::from(opacity_pct.clamp(50, 100)) / 100.0;
        let (br, bg, bb, base_a) = if let Some(theme) = addon {
            let c = theme.capsule;
            (c.0, c.1, c.2, f32::from(c.3) * op)
        } else if light {
            let (r, g, b) = rf_bg.unwrap_or((246, 248, 252));
            (
                r,
                g,
                b,
                (if glass_effect { 156.0f32 } else { 204.0f32 }) * op,
            )
        } else {
            let (r, g, b) = rf_bg.unwrap_or((14, 15, 20));
            (
                r,
                g,
                b,
                (if glass_effect { 122.0f32 } else { 168.0f32 }) * op,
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
            let sheen_a = if addon.is_some() {
                (if light { 16.0 } else { 5.0 }) * sheen_t * op
            } else {
                (if light {
                    48.0 * sheen_t
                } else {
                    18.0 * sheen_t
                }) * op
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
                    if let Some(theme) = addon {
                        let rim_a = f32::from(theme.border.3).max(32.0) * op * rim_cov;
                        self.blend_px(
                            px,
                            py,
                            theme.border.0,
                            theme.border.1,
                            theme.border.2,
                            rim_a.round().clamp(0.0, 255.0) as u8,
                        );
                    } else if light {
                        let top_rim = 140.0 * (1.0 - rel_y).clamp(0.0, 1.0) * op;
                        if top_rim > 1.0 {
                            self.blend_px(px, py, 255, 255, 255, (top_rim * rim_cov).round() as u8);
                        }
                        self.blend_px(px, py, 0, 0, 0, (26.0 * op * rim_cov).round() as u8);
                    } else {
                        let rim_a = (30.0 + 24.0 * (1.0 - rel_y)) * op;
                        self.blend_px(px, py, 255, 255, 255, (rim_a * rim_cov).round() as u8);
                    }
                }
            }
        }
    }

    /// Composite a grayscale alpha coverage mask rendered by GDI (black bg, white fg)
    /// onto our premultiplied RGBA canvas in the exact target color.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_mask_rect(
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
                // The coverage mask is grayscale, so any color channel works.
                let lum = mask_bgra[off + 1] as u32;
                if lum > 0 {
                    let a = ((lum * op + 127) / 255) as u8;
                    self.blend_px(dst_x + x, dst_y + y, r, g, b, a);
                }
            }
        }
    }
}

// GDI's shape primitives have binary coverage. Small text also loses detail
// when hinted at the final size. Sample both above the monitor's native grid
// and composite a single coverage value per pixel on the transparent taskbar.
const ICON_SAMPLES: i32 = 8;
const TEXT_SAMPLES: i32 = 4;

fn render_gdi_mask<const N: i32>(w: i32, h: i32, draw: impl FnOnce(HDC, i32, i32)) -> Vec<u8> {
    let (Some(w), Some(h)) = (w.checked_mul(N), h.checked_mul(N)) else {
        return Vec::new();
    };
    let Some(mut surface) = DibSurface::new(w, h) else {
        return Vec::new();
    };
    surface.pixels().fill(0);
    unsafe {
        SetBkMode(surface.mem_dc, TRANSPARENT as i32);
    }
    draw(surface.mem_dc, w, h);
    // Synchronize the GDI drawing batch before accessing the DIB's memory.
    if unsafe { GdiFlush() } == 0 {
        return Vec::new();
    }
    downsample_mask::<N>(surface.pixels(), w, h)
}

pub(super) fn downsample_mask<const N: i32>(src: &[u8], src_w: i32, src_h: i32) -> Vec<u8> {
    if N <= 0 || src_w < N || src_h < N {
        return Vec::new();
    }
    let needed = (src_w as usize)
        .saturating_mul(src_h as usize)
        .saturating_mul(4);
    if src.len() < needed {
        return Vec::new();
    }
    let w = (src_w / N) as usize;
    let h = (src_h / N) as usize;
    let n = N as usize;
    let area = (N * N) as u32;
    let mut dst = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0u32;
            for dy in 0..n {
                for dx in 0..n {
                    let off = ((y * n + dy) * src_w as usize + x * n + dx) * 4;
                    sum += src[off + 1] as u32;
                }
            }
            let avg = ((sum + area / 2) / area) as u8;
            let doff = (y * w + x) * 4;
            dst[doff] = avg;
            dst[doff + 1] = avg;
            dst[doff + 2] = avg;
            dst[doff + 3] = 255;
        }
    }
    dst
}

/// Render the device silhouette at the requested monitor pixel size.
fn render_icon_mask(icon_px: i32, kind: DeviceKind, dev_name: &str) -> Vec<u8> {
    let is_earbuds = crate::rustyfiles_sync::is_earbuds_name(dev_name, kind);
    unsafe {
        render_gdi_mask::<ICON_SAMPLES>(icon_px, icon_px, |hdc, w, h| {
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

            if is_earbuds {
                SelectObject(hdc, fill);
                // Left earbud head + stem
                Ellipse(hdc, cx - s(13), cy - s(11), cx - s(3), cy - s(1));
                MoveToEx(hdc, cx - s(9), cy - s(3), null_mut());
                LineTo(hdc, cx - s(8), cy + s(11));
                // Right earbud head + stem
                Ellipse(hdc, cx + s(3), cy - s(11), cx + s(13), cy - s(1));
                MoveToEx(hdc, cx + s(9), cy - s(3), null_mut());
                LineTo(hdc, cx + s(8), cy + s(11));
            } else {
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
            }

            SelectObject(hdc, old_p);
            SelectObject(hdc, old_b);
            DeleteObject(pen);
            DeleteObject(fill);
        })
    }
}

pub(super) fn render_text_mask(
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
        render_gdi_mask::<TEXT_SAMPLES>(w, h, |hdc, cw, ch| {
            let font_px = font_px * TEXT_SAMPLES;
            // Preserve the weight of the small percentage labels after filtering.
            let weight = if fit_number { FW_BOLD } else { FW_SEMIBOLD };
            let create =
                |px| crate::font::create(face, px, weight as i32, ANTIALIASED_QUALITY as u32);
            let mut font = create(font_px);
            if font.is_null() {
                return;
            }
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
pub(super) fn measure_text_width(text: &str, font_px: i32, face: &str) -> i32 {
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
            font_px * TEXT_SAMPLES,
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
            (size.cx + TEXT_SAMPLES - 1) / TEXT_SAMPLES
        } else {
            text.chars().count() as i32 * font_px
        }
    }
}

struct ChipPalette {
    bar_rgb: (u8, u8, u8),
    text_rgba: (u8, u8, u8, u8),
    percent_only_rgba: (u8, u8, u8, u8),
    icon_rgba: (u8, u8, u8, u8),
    label: String,
}

fn resolve_chip_palette(
    dev: &DeviceBattery,
    state: &BarState,
    is_low: bool,
    light: bool,
) -> ChipPalette {
    if let Some(theme) = state.addon_theme {
        let label = match dev.percent {
            Some(p) => format_percent(p),
            None => "-".to_string(),
        };
        let inactive = dev.is_inactive();
        let brand = (state.brand_colors && !is_low && !inactive)
            .then(|| {
                brand_color_rgb_with_override(
                    &dev.name,
                    &dev.id,
                    state.device_colors.get(&dev.id).copied(),
                    light,
                )
            })
            .flatten();
        let meter = theme.meter_rgb(
            dev.percent,
            dev.status,
            state.color_red_pct,
            state.color_yellow_pct,
        );
        let bar_rgb = if is_low {
            theme.danger
        } else if let Some(rgb) = brand {
            rgb
        } else if state.monochrome {
            theme.text
        } else {
            meter
        };
        let text_rgb = if is_low {
            theme.danger
        } else if inactive {
            theme.text_muted
        } else {
            theme.text
        };
        let text_rgba = (
            text_rgb.0,
            text_rgb.1,
            text_rgb.2,
            if inactive { 210 } else { 255 },
        );
        let icon_rgb = if is_low {
            theme.danger
        } else if inactive {
            theme.text_muted
        } else if let Some(rgb) = brand {
            rgb
        } else {
            theme.text
        };
        return ChipPalette {
            bar_rgb,
            text_rgba,
            percent_only_rgba: text_rgba,
            icon_rgba: (
                icon_rgb.0,
                icon_rgb.1,
                icon_rgb.2,
                if inactive { 200 } else { 245 },
            ),
            label,
        };
    }
    let brand = (state.brand_colors && !is_low && !dev.is_inactive())
        .then(|| {
            brand_color_rgb_with_override(
                &dev.name,
                &dev.id,
                state.device_colors.get(&dev.id).copied(),
                light,
            )
        })
        .flatten();
    let bar_rgb = if is_low {
        (239, 68, 68)
    } else if let Some(rgb) = brand {
        rgb
    } else if state.monochrome {
        if light { (36, 36, 44) } else { (236, 238, 244) }
    } else {
        battery_bar_rgb(dev.percent, dev.status)
    };
    let label = match dev.percent {
        Some(p) => format_percent(p),
        None => "—".to_string(),
    };
    let text_rgba = if is_low {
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
    let percent_only_rgba = if !dev.is_charging()
        && let Some((cr, cg, cb)) = brand
    {
        (cr, cg, cb, 255)
    } else {
        text_rgba
    };
    let icon_rgba = if is_low {
        (248, 113, 113, 255)
    } else if dev.is_inactive() {
        if light {
            (110, 115, 128, 200)
        } else {
            (165, 170, 184, 200)
        }
    } else if let Some((cr, cg, cb)) = brand {
        (cr, cg, cb, 255)
    } else if dev.is_charging() && !state.monochrome {
        if light {
            (2, 132, 199, 255)
        } else {
            (56, 189, 248, 255)
        }
    } else if light {
        (28, 28, 34, 245)
    } else {
        (244, 244, 248, 245)
    };
    ChipPalette {
        bar_rgb,
        text_rgba,
        percent_only_rgba,
        icon_rgba,
        label,
    }
}

fn chip_flags(dev: &DeviceBattery, state: &BarState) -> (bool, bool) {
    let dev_low_thresh = state
        .device_thresholds
        .get(&dev.id)
        .copied()
        .unwrap_or(state.low_battery_threshold);
    let is_low = !dev.is_charging()
        && !dev.is_inactive()
        && matches!(dev.percent, Some(p) if p <= dev_low_thresh);
    let is_critical_pulse = state.pulse_phase
        && !dev.is_charging()
        && !dev.is_inactive()
        && matches!(dev.percent, Some(p) if p <= 10);
    (is_low, is_critical_pulse)
}

#[allow(clippy::too_many_arguments)]
fn paint_ring_chip_content(
    canvas: &mut Canvas,
    dev: &DeviceBattery,
    state: &BarState,
    frame_time: Instant,
    palette: &ChipPalette,
    rcx: f32,
    rcy: f32,
    rad: f32,
    thick: f32,
    max_icon_sz: i32,
    light: bool,
) {
    let (tkr, tkg, tkb, tka) = if let Some(theme) = state.addon_theme {
        theme.track
    } else if light {
        (0, 0, 0, 44)
    } else {
        (255, 255, 255, 50)
    };
    canvas.stroke_ring_arc(rcx, rcy, rad, thick, 1.0, tkr, tkg, tkb, tka);
    if let Some(p) = dev.percent {
        let level = state
            .fill_transitions
            .get(&dev.id)
            .map_or(f32::from(p), |t| t.value(frame_time));
        let (br, bg_c, bb) = palette.bar_rgb;
        if dev.status == ChargeStatus::Charging
            && state.animations.enabled()
            && let Some(epoch) = state.charge_breath_epoch
        {
            let b = super::animation::charge_breath_factor(epoch, frame_time);
            let halo_alpha = (18.0 + 48.0 * b).round().clamp(0.0, 255.0) as u8;
            canvas.stroke_ring_arc(
                rcx,
                rcy,
                rad,
                thick + 2.2,
                level / 100.0,
                br,
                bg_c,
                bb,
                halo_alpha,
            );
            let lift = 0.28 * b;
            let ar = (f32::from(br) + (255.0 - f32::from(br)) * lift)
                .round()
                .min(255.0) as u8;
            let ag = (f32::from(bg_c) + (255.0 - f32::from(bg_c)) * lift)
                .round()
                .min(255.0) as u8;
            let ab = (f32::from(bb) + (255.0 - f32::from(bb)) * lift)
                .round()
                .min(255.0) as u8;
            let arc_alpha = (185.0 + 70.0 * b).round().clamp(0.0, 255.0) as u8;
            canvas.stroke_ring_arc(rcx, rcy, rad, thick, level / 100.0, ar, ag, ab, arc_alpha);
        } else {
            canvas.stroke_ring_arc(rcx, rcy, rad, thick, level / 100.0, br, bg_c, bb, 245);
        }
    }
    let inner_sz = ((rad * 1.15).round() as i32).clamp(10, max_icon_sz);
    let icon_mask = render_icon_mask(inner_sz, dev.kind, &dev.name);
    let (ir, ig, ib, ia) = palette.icon_rgba;
    let ix = (rcx - inner_sz as f32 * 0.5).round() as i32;
    let iy = (rcy - inner_sz as f32 * 0.5).round() as i32;
    canvas.blit_mask_rect(&icon_mask, inner_sz, inner_sz, ix, iy, ir, ig, ib, ia);
}

#[allow(clippy::too_many_arguments)]
fn paint_battery_bar(
    canvas: &mut Canvas,
    dev: &DeviceBattery,
    state: &BarState,
    frame_time: Instant,
    bar_x0: f32,
    bar_y0: f32,
    bar_x1: f32,
    bar_y1: f32,
    _bar_radius: f32,
    light: bool,
    bar_rgb: (u8, u8, u8),
) {
    // Segmented Swiss hardware meter matching the popup flyout.
    const SEGMENTS: usize = 8;
    let total_w = (bar_x1 - bar_x0).max(SEGMENTS as f32);
    let gap = if total_w >= 26.0 { 1.5 } else { 1.0 };
    let seg_w = ((total_w - gap * (SEGMENTS - 1) as f32) / SEGMENTS as f32).max(1.0);
    let seg_r = ((bar_y1 - bar_y0) * 0.25).clamp(0.5, 1.2);
    let (tkr, tkg, tkb, tka) = if let Some(theme) = state.addon_theme {
        theme.track
    } else if light {
        (0, 0, 0, 38)
    } else {
        (255, 255, 255, 40)
    };
    let filled = dev.percent.map_or(0, |p| {
        let level = state
            .fill_transitions
            .get(&dev.id)
            .map_or(f32::from(p), |t| t.value(frame_time));
        let count = ((level / 100.0) * SEGMENTS as f32).round() as usize;
        count.clamp(usize::from(p > 0), SEGMENTS)
    });
    let (br, bg_c, bb) = bar_rgb;
    for i in 0..SEGMENTS {
        let x0 = bar_x0 + i as f32 * (seg_w + gap);
        let x1 = (x0 + seg_w).min(bar_x1);
        let (r, g, b, a) = if i < filled {
            (br, bg_c, bb, 245)
        } else {
            (tkr, tkg, tkb, tka)
        };
        canvas.fill_rounded_rect(x0, bar_y0, x1, bar_y1, seg_r, r, g, b, a);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_vertical_battery_cell(
    canvas: &mut Canvas,
    dev: &DeviceBattery,
    state: &BarState,
    frame_time: Instant,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    light: bool,
    bar_rgb: (u8, u8, u8),
) {
    let nub_h = 2.0f32.min(h * 0.14);
    let nub_w = (w * 0.48).max(3.0);
    let body_y = y + nub_h + 1.0;
    let body_h = (h - nub_h - 1.0).max(6.0);
    let (or, og, ob, oa) = if let Some(theme) = state.addon_theme {
        (
            theme.text_muted.0,
            theme.text_muted.1,
            theme.text_muted.2,
            110,
        )
    } else if light {
        (0, 0, 0, 92)
    } else {
        (255, 255, 255, 110)
    };
    let (tr, tg, tb, ta) = if let Some(theme) = state.addon_theme {
        theme.track
    } else if light {
        (0, 0, 0, 26)
    } else {
        (255, 255, 255, 28)
    };
    let nub_x0 = x + (w - nub_w) * 0.5;
    canvas.fill_rounded_rect(nub_x0, y, nub_x0 + nub_w, y + nub_h, 1.0, or, og, ob, oa);
    canvas.fill_rounded_rect(x, body_y, x + w, body_y + body_h, 2.0, tr, tg, tb, ta);
    canvas.stroke_rounded_rect(x, body_y, x + w, body_y + body_h, 2.0, or, og, ob, oa);
    if let Some(p) = dev.percent {
        let level = state
            .fill_transitions
            .get(&dev.id)
            .map_or(f32::from(p), |t| t.value(frame_time));
        let frac = (level / 100.0).clamp(0.0, 1.0);
        let pad = 1.5f32;
        let inner_h = (body_h - pad * 2.0).max(1.0);
        let fill_h = (inner_h * frac).max(if p > 0 { 1.5 } else { 0.0 });
        if fill_h > 0.1 {
            let (br, bg, bb) = bar_rgb;
            canvas.fill_rounded_rect(
                x + pad,
                body_y + body_h - pad - fill_h,
                x + w - pad,
                body_y + body_h - pad,
                1.0,
                br,
                bg,
                bb,
                245,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_horizontal_battery_cell(
    canvas: &mut Canvas,
    dev: &DeviceBattery,
    state: &BarState,
    frame_time: Instant,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    light: bool,
    bar_rgb: (u8, u8, u8),
) {
    let nub_w = 2.0f32.min(w * 0.14);
    let nub_h = (h * 0.48).max(3.0);
    let body_w = (w - nub_w - 1.0).max(6.0);
    let (or, og, ob, oa) = if let Some(theme) = state.addon_theme {
        (
            theme.text_muted.0,
            theme.text_muted.1,
            theme.text_muted.2,
            110,
        )
    } else if light {
        (0, 0, 0, 92)
    } else {
        (255, 255, 255, 110)
    };
    let (tr, tg, tb, ta) = if let Some(theme) = state.addon_theme {
        theme.track
    } else if light {
        (0, 0, 0, 26)
    } else {
        (255, 255, 255, 28)
    };
    let nub_y0 = y + (h - nub_h) * 0.5;
    canvas.fill_rounded_rect(
        x + body_w + 1.0,
        nub_y0,
        x + w,
        nub_y0 + nub_h,
        1.0,
        or,
        og,
        ob,
        oa,
    );
    canvas.fill_rounded_rect(x, y, x + body_w, y + h, 2.0, tr, tg, tb, ta);
    canvas.stroke_rounded_rect(x, y, x + body_w, y + h, 2.0, or, og, ob, oa);
    if let Some(p) = dev.percent {
        let level = state
            .fill_transitions
            .get(&dev.id)
            .map_or(f32::from(p), |t| t.value(frame_time));
        let frac = (level / 100.0).clamp(0.0, 1.0);
        let pad = 1.5f32;
        let inner_w = (body_w - pad * 2.0).max(1.0);
        let fill_w = (inner_w * frac).max(if p > 0 { 1.5 } else { 0.0 });
        if fill_w > 0.1 {
            let (br, bg, bb) = bar_rgb;
            canvas.fill_rounded_rect(
                x + pad,
                y + pad,
                x + pad + fill_w,
                y + h - pad,
                1.0,
                br,
                bg,
                bb,
                245,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_horizontal_caption(
    canvas: &mut Canvas,
    state: &BarState,
    r: RECT,
    avail_h: i32,
    caption: Option<&str>,
    sf: f32,
    font_px: i32,
    rgba: (u8, u8, u8, u8),
    s: &dyn Fn(i32) -> i32,
) -> i32 {
    let Some(cap) = caption else {
        return r.left;
    };
    let cap_space = ((s(34) as f32) * sf).round() as i32;
    let cw = (cap_space - s(2)).max(14);
    let ch = (avail_h - s(2)).max(s(12));
    let cmask = render_text_mask(
        cw,
        ch,
        (font_px - s(2)).max(9),
        cap,
        true,
        &state.ui_font,
        true,
    );
    canvas.blit_mask_rect(
        &cmask,
        cw,
        ch,
        r.left + s(2),
        r.top + s(1),
        rgba.0,
        rgba.1,
        rgba.2,
        rgba.3,
    );
    r.left + cap_space
}

struct BarLayout<'a> {
    w: i32,
    h: i32,
    dpi: u32,
    count: usize,
    metrics: BarMetrics,
    radius: f32,
    light: bool,
    frame_time: Instant,
    s: &'a dyn Fn(i32) -> i32,
}

fn draw_chip_bg(
    canvas: &mut Canvas,
    r: &RECT,
    hovered: bool,
    is_low: bool,
    is_critical_pulse: bool,
    state: &BarState,
    layout: &BarLayout<'_>,
) {
    let show_pill_bg = state.pill_bg && !layout.metrics.use_unified_capsule;
    let is_floating_island =
        layout.metrics.is_floating_island && !layout.metrics.use_unified_capsule;
    if !show_pill_bg && !hovered && !is_low {
        return;
    }
    if let Some(theme) = state.addon_theme {
        let op = f32::from(state.bar_opacity_pct.clamp(50, 100)) / 100.0;
        let (fill, border) = if is_low {
            let fa = if is_critical_pulse {
                72
            } else if hovered {
                52
            } else {
                34
            };
            let ba = if is_critical_pulse {
                185
            } else if hovered {
                130
            } else {
                90
            };
            (
                (theme.danger.0, theme.danger.1, theme.danger.2, fa),
                (theme.danger.0, theme.danger.1, theme.danger.2, ba),
            )
        } else if hovered {
            (theme.capsule_hover, theme.border_hover)
        } else {
            (theme.capsule, theme.border)
        };
        let scale = |a: u8| -> u8 {
            if is_low {
                a
            } else {
                (f32::from(a) * op).round().clamp(0.0, 255.0) as u8
            }
        };
        canvas.fill_rounded_rect(
            r.left as f32,
            r.top as f32,
            r.right as f32,
            r.bottom as f32,
            layout.radius,
            fill.0,
            fill.1,
            fill.2,
            scale(fill.3),
        );
        canvas.stroke_rounded_rect(
            r.left as f32,
            r.top as f32,
            r.right as f32,
            r.bottom as f32,
            layout.radius,
            border.0,
            border.1,
            border.2,
            scale(border.3),
        );
        return;
    }
    let light = layout.light;
    let glass_style = state.glass_effect;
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
            (false, false) => (15, 15, 17, 220),
            (false, true) => (29, 29, 33, 232),
            (true, false) => (244, 243, 239, 226),
            (true, true) => (229, 227, 219, 238),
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
    let (fa, ba) = if is_low {
        (fa, ba)
    } else {
        let op = f32::from(state.bar_opacity_pct.clamp(50, 100)) / 100.0;
        (
            (f32::from(fa) * op).round().clamp(0.0, 255.0) as u8,
            (f32::from(ba) * op).round().clamp(0.0, 255.0) as u8,
        )
    };
    canvas.fill_rounded_rect(
        r.left as f32,
        r.top as f32,
        r.right as f32,
        r.bottom as f32,
        layout.radius,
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
        layout.radius,
        br,
        bg,
        bb,
        ba,
    );
}

fn paint_empty_chip(canvas: &mut Canvas, state: &mut BarState, layout: &BarLayout<'_>) {
    let s = layout.s;
    let r = RECT {
        left: if state.dock_edge.is_vertical() {
            s(2)
        } else {
            layout.metrics.pad_x
        },
        top: if state.dock_edge.is_vertical() {
            s(6)
        } else {
            s(1)
        },
        right: layout.w
            - if state.dock_edge.is_vertical() {
                s(2)
            } else {
                layout.metrics.pad_x
            },
        bottom: layout.h
            - if state.dock_edge.is_vertical() {
                s(6)
            } else {
                s(1)
            },
    };
    state.chip_rects.push(r);
    let hovered = state.hovered_chip == Some(0);
    if !layout.metrics.use_unified_capsule || hovered {
        draw_chip_bg(canvas, &r, hovered, false, false, state, layout);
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
    let (tr, tg, tb) = if let Some(theme) = state.addon_theme {
        theme.text
    } else if layout.light {
        (45, 45, 55)
    } else {
        (220, 222, 230)
    };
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
}

fn paint_vertical_chips(canvas: &mut Canvas, state: &mut BarState, layout: &BarLayout<'_>) {
    let s = layout.s;
    let style = state.style;
    let compact = style != TaskbarStyle::Full;
    let sf = state.effective_scale;
    let pad_y = layout.metrics.pad_y;
    let v_gap = layout.metrics.v_gap;
    let (caption_h, chip_h) = vertical_chip_metrics(style, &state.device_captions, s, sf);
    let icon_sz = ((s(if compact { 14 } else { 15 }) as f32) * sf)
        .round()
        .clamp(10.0, (layout.w - s(10)).max(10) as f32) as i32;
    let font_px = ((s(12) as f32) * sf)
        .round()
        .clamp(9.0, (layout.w - s(10)).max(9) as f32) as i32;
    let mut cursor_y = pad_y;

    for (i, dev) in state.devices.iter().take(layout.count).enumerate() {
        let r = RECT {
            left: s(3),
            top: cursor_y,
            right: layout.w - s(3),
            bottom: cursor_y + chip_h,
        };
        cursor_y += chip_h + v_gap;
        state.chip_rects.push(r);

        let (is_low, is_critical_pulse) = chip_flags(dev, state);
        let hovered = state.hovered_chip == Some(i);
        if !layout.metrics.use_unified_capsule || hovered || is_low {
            draw_chip_bg(
                canvas,
                &r,
                hovered,
                is_low,
                is_critical_pulse,
                state,
                layout,
            );
        }
        if layout.metrics.use_unified_capsule && i + 1 < layout.count {
            let sep_y = (r.bottom + v_gap / 2) as f32;
            let sep_w = (layout.w as f32 * 0.56).max(s(16) as f32);
            let sep_x0 = (layout.w as f32 - sep_w) * 0.5;
            let (sr, sg, sb, sa) = if let Some(theme) = state.addon_theme {
                theme.track
            } else if layout.light {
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

        let palette = resolve_chip_palette(dev, state, is_low, layout.light);
        let (tr, tg, tb, ta) = palette.text_rgba;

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

        if style == TaskbarStyle::Ring {
            let avail_w = r.right - r.left;
            let avail_h = r.bottom - r.top;
            let rcx = r.left as f32 + avail_w as f32 * 0.5;
            let rcy = r.top as f32 + avail_h as f32 * 0.5;
            let rad = (avail_w.min(avail_h) as f32 * 0.40).max(8.0);
            let thick = if state.thin_ring {
                (1.25 * (layout.dpi as f32 / 96.0) * sf).max(1.25)
            } else {
                (s(2) as f32 * sf).max(2.0)
            };
            paint_ring_chip_content(
                canvas,
                dev,
                state,
                layout.frame_time,
                &palette,
                rcx,
                rcy,
                rad,
                thick,
                icon_sz,
                layout.light,
            );
            continue;
        }

        if style == TaskbarStyle::Stacked {
            let icon_x = (layout.w - icon_sz) / 2;
            let icon_y = r.top + s(2);
            let icon_mask = render_icon_mask(icon_sz, dev.kind, &dev.name);
            let (ir, ig, ib, ia) = palette.icon_rgba;
            canvas.blit_mask_rect(&icon_mask, icon_sz, icon_sz, icon_x, icon_y, ir, ig, ib, ia);
            let num_label = dev
                .percent
                .map_or_else(|| "—".to_string(), |p| p.to_string());
            let txt_y = icon_y + icon_sz;
            let txt_w = (r.right - r.left - s(4)).max(s(20));
            let txt_h = (r.bottom - txt_y).max(s(10));
            let num_font = font_px.clamp(9, txt_h);
            let txt_mask = render_text_mask(
                txt_w,
                txt_h,
                num_font,
                &num_label,
                true,
                &state.ui_font,
                true,
            );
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
            continue;
        }

        if style == TaskbarStyle::Bar {
            let icon_x = (layout.w - icon_sz) / 2;
            let icon_y = r.top + s(3);
            let icon_mask = render_icon_mask(icon_sz, dev.kind, &dev.name);
            let (ir, ig, ib, ia) = palette.icon_rgba;
            canvas.blit_mask_rect(&icon_mask, icon_sz, icon_sz, icon_x, icon_y, ir, ig, ib, ia);
            let bw = ((r.right - r.left - s(12)).max(14)) as f32;
            let bh = s(8).max(6) as f32;
            let bx = r.left as f32 + ((r.right - r.left) as f32 - bw) * 0.5;
            let by = (icon_y + icon_sz + s(3)) as f32;
            paint_horizontal_battery_cell(
                canvas,
                dev,
                state,
                layout.frame_time,
                bx,
                by,
                bw,
                bh,
                layout.light,
                palette.bar_rgb,
            );
            continue;
        }

        if style == TaskbarStyle::PercentOnly {
            let txt_w = (r.right - r.left - s(4)).max(s(22));
            let txt_h = (r.bottom - r.top - s(2)).max(s(14));
            let txt_mask = render_text_mask(
                txt_w,
                txt_h,
                font_px,
                &palette.label,
                true,
                &state.ui_font,
                true,
            );
            let (pr, pg, pb, pa) = palette.percent_only_rgba;
            canvas.blit_mask_rect(
                &txt_mask,
                txt_w,
                txt_h,
                r.left + s(2),
                r.top + s(1),
                pr,
                pg,
                pb,
                pa,
            );
            continue;
        }

        let icon_x = (layout.w - icon_sz) / 2;
        let icon_y = r.top + s(3);
        let icon_mask = render_icon_mask(icon_sz, dev.kind, &dev.name);
        let (ir, ig, ib, ia) = palette.icon_rgba;
        canvas.blit_mask_rect(&icon_mask, icon_sz, icon_sz, icon_x, icon_y, ir, ig, ib, ia);

        let txt_y = icon_y + icon_sz + s(1);
        let bar_reserve = if style == TaskbarStyle::Full {
            s(5)
        } else {
            s(1)
        };
        let txt_w = (r.right - r.left - s(4)).max(s(22));
        let txt_h = (r.bottom - bar_reserve - txt_y).max(s(12));
        let txt_mask = render_text_mask(
            txt_w,
            txt_h,
            font_px,
            &palette.label,
            true,
            &state.ui_font,
            true,
        );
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
            let bar_y1 = (r.bottom - s(2)) as f32;
            paint_battery_bar(
                canvas,
                dev,
                state,
                layout.frame_time,
                (r.left + s(6)) as f32,
                bar_y1 - s(2).max(2) as f32,
                (r.right - s(6)) as f32,
                bar_y1,
                1.0,
                layout.light,
                palette.bar_rgb,
            );
        }
    }
}

fn paint_horizontal_chips(canvas: &mut Canvas, state: &mut BarState, layout: &BarLayout<'_>) {
    let s = layout.s;
    let style = state.style;
    let compact = style != TaskbarStyle::Full;
    let sf = state.effective_scale;
    let icon_sz = ((s(if compact { 16 } else { 17 }) as f32) * sf).round() as i32;
    let icon_sz = icon_sz.clamp(11, (layout.h - s(6)).max(11));
    let font_px = ((s(13) as f32) * sf).round() as i32;
    let font_px = font_px.clamp(9, (layout.h - s(8)).max(9));
    let mut cursor_x = layout.metrics.pad_x;

    for (i, dev) in state.devices.iter().take(layout.count).enumerate() {
        let caption = state.device_captions[i].as_deref();
        let chip_w = chip_width_for(dev, caption.is_some(), layout.dpi, style, state.spacing, sf);
        let r = RECT {
            left: cursor_x,
            top: s(1),
            right: cursor_x + chip_w,
            bottom: layout.h - s(1),
        };
        cursor_x += chip_w + layout.metrics.h_gap;
        state.chip_rects.push(r);

        let (is_low, is_critical_pulse) = chip_flags(dev, state);
        let hovered = state.hovered_chip == Some(i);
        if !layout.metrics.use_unified_capsule || hovered || is_low {
            let chip_r = if layout.metrics.use_unified_capsule {
                RECT {
                    left: r.left,
                    top: s(4),
                    right: r.right,
                    bottom: layout.h - s(4),
                }
            } else {
                r
            };
            draw_chip_bg(
                canvas,
                &chip_r,
                hovered,
                is_low,
                is_critical_pulse,
                state,
                layout,
            );
        }
        if layout.metrics.use_unified_capsule && i + 1 < layout.count {
            let sep_x = (r.right + layout.metrics.h_gap / 2) as f32;
            let sep_h = (layout.h as f32 * 0.44).max(s(12) as f32);
            let sep_y0 = (layout.h as f32 - sep_h) * 0.5;
            let (sr, sg, sb, sa) = if let Some(theme) = state.addon_theme {
                theme.track
            } else if layout.light {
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

        let palette = resolve_chip_palette(dev, state, is_low, layout.light);
        let (tr, tg, tb, ta) = palette.text_rgba;
        let label = match caption {
            Some(caption) => format!("{caption}  {}", palette.label),
            None => palette.label.clone(),
        };

        if style == TaskbarStyle::Ring {
            let avail_h = r.bottom - r.top;
            let avail_w = r.right - r.left;
            let rcy = r.top as f32 + avail_h as f32 * 0.5;
            let rcx = if caption.is_some() {
                r.right as f32 - avail_h as f32 * 0.5
            } else {
                r.left as f32 + avail_w as f32 * 0.5
            };
            let thick = if state.thin_ring {
                (1.25 * (layout.dpi as f32 / 96.0) * sf).max(1.25)
            } else {
                (s(2) as f32 * sf).max(2.0)
            };
            let rad = if caption.is_some() {
                (avail_h as f32 * 0.39).max(8.0)
            } else {
                (avail_h as f32 * 0.39)
                    .min(avail_w as f32 * 0.5 - thick * 0.5 - 0.5)
                    .max(8.0)
            };
            paint_ring_chip_content(
                canvas,
                dev,
                state,
                layout.frame_time,
                &palette,
                rcx,
                rcy,
                rad,
                thick,
                icon_sz,
                layout.light,
            );
            if let Some(cap) = caption {
                let cw = (rcx - rad - r.left as f32).max(s(14) as f32) as i32;
                let ch = (avail_h - s(2)).max(s(12));
                let cmask = render_text_mask(
                    cw,
                    ch,
                    (font_px - s(2)).max(9),
                    cap,
                    true,
                    &state.ui_font,
                    true,
                );
                canvas.blit_mask_rect(&cmask, cw, ch, r.left + s(2), r.top + s(1), tr, tg, tb, ta);
            }
            continue;
        }

        if style == TaskbarStyle::Stacked {
            let avail_h = (r.bottom - r.top).max(16);
            let col_left = paint_horizontal_caption(
                canvas,
                state,
                r,
                avail_h,
                caption,
                sf,
                font_px,
                (tr, tg, tb, ta),
                s,
            );
            let col_w = (r.right - col_left).max(12);
            let stack_icon_sz =
                ((avail_h as f32 * 0.46).round() as i32).clamp(10, (avail_h - 11).max(10));
            let icon_x = col_left + (col_w - stack_icon_sz) / 2;
            let icon_y = r.top + s(1).max(1);
            let icon_mask = render_icon_mask(stack_icon_sz, dev.kind, &dev.name);
            let (ir, ig, ib, ia) = palette.icon_rgba;
            canvas.blit_mask_rect(
                &icon_mask,
                stack_icon_sz,
                stack_icon_sz,
                icon_x,
                icon_y,
                ir,
                ig,
                ib,
                ia,
            );
            let num_label = dev
                .percent
                .map_or_else(|| "—".to_string(), |p| p.to_string());
            let txt_y = icon_y + stack_icon_sz;
            let txt_h = (r.bottom - txt_y).max(s(10));
            let num_font_px = ((avail_h as f32 * 0.36).round() as i32).clamp(9, txt_h);
            let txt_mask = render_text_mask(
                col_w,
                txt_h,
                num_font_px,
                &num_label,
                true,
                &state.ui_font,
                true,
            );
            canvas.blit_mask_rect(&txt_mask, col_w, txt_h, col_left, txt_y, tr, tg, tb, ta);
            continue;
        }

        if style == TaskbarStyle::Bar {
            let avail_h = (r.bottom - r.top).max(16);
            let col_left = paint_horizontal_caption(
                canvas,
                state,
                r,
                avail_h,
                caption,
                sf,
                font_px,
                (tr, tg, tb, ta),
                s,
            );
            let cell_w = (s(8) as f32 * sf).round().clamp(6.0, 12.0);
            let cell_h = (avail_h as f32 * 0.62).round().clamp(14.0, 28.0);
            let gap = s(4).max(2);
            let content_w = icon_sz + gap + cell_w.round() as i32;
            let col_w = (r.right - col_left).max(12);
            let icon_x = col_left + (col_w - content_w) / 2;
            let icon_y = r.top + (avail_h - icon_sz) / 2;
            let icon_mask = render_icon_mask(icon_sz, dev.kind, &dev.name);
            let (ir, ig, ib, ia) = palette.icon_rgba;
            canvas.blit_mask_rect(&icon_mask, icon_sz, icon_sz, icon_x, icon_y, ir, ig, ib, ia);
            let bx = (icon_x + icon_sz + gap) as f32;
            let by = r.top as f32 + (avail_h as f32 - cell_h) * 0.5;
            paint_vertical_battery_cell(
                canvas,
                dev,
                state,
                layout.frame_time,
                bx,
                by,
                cell_w,
                cell_h,
                layout.light,
                palette.bar_rgb,
            );
            continue;
        }

        if style == TaskbarStyle::PercentOnly {
            let txt_w = (r.right - r.left - s(6)).max(s(22));
            let txt_h = (r.bottom - r.top - s(2)).max(s(14));
            let txt_mask =
                render_text_mask(txt_w, txt_h, font_px, &label, true, &state.ui_font, true);
            let (pr, pg, pb, pa) = palette.percent_only_rgba;
            canvas.blit_mask_rect(
                &txt_mask,
                txt_w,
                txt_h,
                r.left + s(3),
                r.top + s(1),
                pr,
                pg,
                pb,
                pa,
            );
            continue;
        }

        let icon_x = r.left + s(if compact { 6 } else { 7 });
        let bottom_reserve = if compact { 0 } else { s(4) };
        let icon_y = r.top + (r.bottom - r.top - bottom_reserve - icon_sz + 1) / 2;
        let icon_mask = render_icon_mask(icon_sz, dev.kind, &dev.name);
        let (ir, ig, ib, ia) = palette.icon_rgba;
        canvas.blit_mask_rect(&icon_mask, icon_sz, icon_sz, icon_x, icon_y, ir, ig, ib, ia);

        let txt_x = icon_x + icon_sz + s(if compact { 4 } else { 5 });
        let txt_w = (r.right - s(if compact { 4 } else { 6 }) - txt_x).max(s(22));
        let txt_h = (r.bottom - r.top - if compact { s(2) } else { s(5) }).max(s(14));
        let txt_mask = render_text_mask(txt_w, txt_h, font_px, &label, false, &state.ui_font, true);
        let txt_y = r.top + if compact { s(1) } else { 0 };
        canvas.blit_mask_rect(&txt_mask, txt_w, txt_h, txt_x, txt_y, tr, tg, tb, ta);

        if style == TaskbarStyle::Full {
            let bar_y1 = (r.bottom
                - s(if layout.metrics.use_unified_capsule {
                    5
                } else {
                    3
                })) as f32;
            paint_battery_bar(
                canvas,
                dev,
                state,
                layout.frame_time,
                (r.left + s(7)) as f32,
                bar_y1 - s(3).max(2) as f32,
                (r.right - s(7)) as f32,
                bar_y1,
                1.5,
                layout.light,
                palette.bar_rgb,
            );
        }
    }
}

pub(super) fn capsule_radius_for(
    metrics: BarMetrics,
    w: i32,
    h: i32,
    vertical: bool,
    scale: &impl Fn(i32) -> i32,
) -> f32 {
    if metrics.use_unified_capsule {
        let min_dim = if vertical { w } else { h };
        (min_dim as f32 * 0.5).min(scale(22) as f32)
    } else {
        scale(4) as f32
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_layered_bar(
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
    state.chip_rects.clear();
    let Some(mut canvas) = Canvas::new(w, h) else {
        state.visible = false;
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
        return;
    };

    let metrics = BarMetrics::compute(
        is_docked,
        state.has_backdrop,
        state.pill_bg,
        state.style,
        state.spacing,
        &s,
    );
    let addon_theme = state.addon_theme;
    let capsule_radius = capsule_radius_for(metrics, w, h, state.dock_edge.is_vertical(), &s);
    let radius = s(4) as f32;

    if metrics.use_unified_capsule {
        canvas.draw_glass_capsule(
            0.5,
            0.5,
            w as f32 - 0.5,
            h as f32 - 0.5,
            capsule_radius,
            light,
            state.glass_effect,
            state.bar_opacity_pct,
            addon_theme,
        );
    }

    let layout = BarLayout {
        w,
        h,
        dpi,
        count: state.layout_count,
        metrics,
        radius,
        light,
        frame_time: Instant::now(),
        s: &s,
    };

    if layout.count == 0 {
        paint_empty_chip(&mut canvas, state, &layout);
    } else if state.dock_edge.is_vertical() {
        paint_vertical_chips(&mut canvas, state, &layout);
    } else {
        paint_horizontal_chips(&mut canvas, state, &layout);
    }

    if !canvas.present(hwnd, win_x, win_y, is_docked) {
        state.visible = false;
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub(crate) fn brand_color_rgb_with_override(
    name: &str,
    id: &str,
    custom: Option<crate::config::DeviceBrandColor>,
    light: bool,
) -> Option<(u8, u8, u8)> {
    custom
        .map(|c| c.rgb(light))
        .or_else(|| brand_color_rgb_for_device(name, id, light))
}

/// Optional brand accent color, checking display name first then falling back to device ID
/// so renamed devices still match provider prefixes (`razer:`, `steelseries:`, etc.).
pub(crate) fn brand_color_rgb_for_device(
    name: &str,
    id: &str,
    light: bool,
) -> Option<(u8, u8, u8)> {
    brand_color_rgb(name, light).or_else(|| brand_color_rgb(id, light))
}

/// Optional brand accent color for peripheral makers (tuned separately for dark & light taskbars).
pub(crate) fn brand_color_rgb(name: &str, light: bool) -> Option<(u8, u8, u8)> {
    let l = name.to_ascii_lowercase();
    let (dark_rgb, light_rgb) = if l.contains("razer") {
        ((68, 214, 44), (22, 163, 74))
    } else if l.contains("logitech")
        || l.contains("g pro")
        || l.contains("g502")
        || l.contains("g915")
        || l.contains("g305")
        || l.contains("mx ")
        || l.contains("astro")
    {
        ((0, 184, 252), (2, 132, 199))
    } else if l.contains("steelseries") || l.contains("arctis") {
        ((255, 118, 40), (234, 88, 12))
    } else if l.contains("corsair") {
        ((250, 204, 21), (202, 138, 4))
    } else if l.contains("hyperx")
        || l.contains("asus")
        || l.contains("rog ")
        || l.contains("zowie")
        || l.contains("wlmouse")
    {
        ((248, 82, 82), (220, 38, 38))
    } else if l.contains("dualsense")
        || l.contains("dualshock")
        || l.contains("playstation")
        || l.contains("pulse explore")
        || l.contains("sony")
    {
        ((96, 165, 250), (37, 99, 235))
    } else if l.contains("xbox") {
        ((74, 222, 128), (16, 124, 16))
    } else if l.contains("8bitdo") || l.contains("lamzu") || l.contains("pulsar") {
        ((192, 132, 252), (126, 34, 206))
    } else if l.contains("cooler master")
        || l.contains("coolermaster")
        || l.contains("mm731")
        || l.contains("mm712")
        || l.contains("2516:")
    {
        ((168, 85, 247), (126, 34, 206))
    } else if l.contains("apple") || l.contains("airpods") || l.contains("magic ") {
        ((226, 232, 240), (51, 65, 85))
    } else if l.contains("jbl") || l.contains("jabra") {
        ((251, 146, 60), (234, 88, 12))
    } else if l.contains("soundcore") || l.contains("anker") {
        ((0, 174, 255), (2, 132, 199))
    } else if l.contains("sennheiser")
        || l.contains("epos")
        || l.contains("samsung")
        || l.contains("galaxy buds")
    {
        ((96, 165, 250), (29, 78, 216))
    } else if l.contains("beats") {
        ((248, 82, 82), (220, 38, 38))
    } else if l.contains("bose") {
        ((203, 213, 225), (71, 85, 105))
    } else if l.contains("wooting") {
        ((250, 204, 21), (202, 138, 4))
    } else if l.contains("alienware")
        || l.contains("roccat")
        || l.contains("vgn")
        || l.contains("atk")
        || l.contains("attack shark")
        || l.contains("attackshark")
        || l.contains("mchose")
        || l.contains("nuphy")
        || l.contains("endgame")
    {
        ((45, 212, 191), (13, 148, 136))
    } else if l.contains("turtle beach") || l.contains("turtlebeach") {
        ((74, 222, 128), (22, 163, 74))
    } else if l.contains("finalmouse")
        || l.contains("keychron")
        || l.contains("aula")
        || l.contains("gamesir")
        || l.contains("flydigi")
        || l.contains("mojhon")
    {
        ((56, 189, 248), (14, 116, 144))
    } else {
        return None;
    };
    Some(if light { light_rgb } else { dark_rgb })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_is_rounded_once_and_stays_grayscale() {
        let mut mask = [0u8; 8 * 4 * 4];
        for pixel in mask.as_chunks_mut::<4>().0.iter_mut().take(4) {
            pixel[..3].fill(255);
        }
        assert_eq!(
            downsample_mask::<4>(&mask, 8, 4),
            [64, 64, 64, 255, 0, 0, 0, 255]
        );
    }

    #[test]
    fn small_icons_keep_smooth_edges_at_both_taskbar_dpis() {
        for size in [16, 17, 21] {
            for kind in [DeviceKind::Mouse, DeviceKind::Headset, DeviceKind::Phone] {
                let mask = render_icon_mask(size, kind, "");
                assert_eq!(mask.len(), (size * size * 4) as usize);
                let coverage: HashSet<_> = mask.as_chunks::<4>().0.iter().map(|px| px[1]).collect();
                assert!(coverage.len() > 5, "{kind:?} at {size}px");
            }
        }
    }

    #[test]
    fn brand_colors_and_ring_arc_render() {
        assert_eq!(
            brand_color_rgb("Razer Viper V3 Pro", false),
            Some((68, 214, 44))
        );
        assert_eq!(
            brand_color_rgb("Arctis Nova 7 Gen 2", false),
            Some((255, 118, 40))
        );
        assert_eq!(
            brand_color_rgb("soundcore Boom 2", false),
            Some((0, 174, 255))
        );
        assert_eq!(
            brand_color_rgb_for_device("My Mouse", "razer:1532:00C0", false),
            Some((68, 214, 44))
        );
        assert_eq!(
            brand_color_rgb("Cooler Master MM731", false),
            Some((168, 85, 247))
        );
        assert_eq!(
            brand_color_rgb("Cooler Master MM731", true),
            Some((126, 34, 206))
        );
        assert_eq!(
            brand_color_rgb_for_device("My Mouse", "oem:2516:01b7", false),
            Some((168, 85, 247))
        );
        assert_eq!(brand_color_rgb("Unknown Generic Mouse", false), None);
        assert_eq!(
            brand_color_rgb_with_override(
                "Unknown Generic Mouse",
                "hid:kb1",
                Some(crate::config::DeviceBrandColor::Purple),
                false
            ),
            Some((168, 85, 247))
        );
        assert_eq!(
            brand_color_rgb_with_override(
                "Razer Viper V3 Pro",
                "razer:1532:00C0",
                Some(crate::config::DeviceBrandColor::Pink),
                true
            ),
            Some((219, 39, 119))
        );
        assert_eq!(
            brand_color_rgb_with_override("Razer Viper V3 Pro", "razer:1532:00C0", None, false),
            Some((68, 214, 44))
        );

        let mut c = Canvas::new(40, 40).expect("canvas");
        c.stroke_ring_arc(20.0, 20.0, 14.0, 3.0, 0.5, 68, 214, 44, 255);
        // Top of the ring (12 o'clock) must have alpha; center and bottom-left must be clear.
        let alpha_at = |x: i32, y: i32| c.buf[((y * 40 + x) * 4 + 3) as usize];
        assert!(alpha_at(20, 6) > 0);
        assert_eq!(alpha_at(20, 20), 0);
        assert_eq!(alpha_at(6, 20), 0);
    }

    #[test]
    fn charging_palette_uses_sky_blue_on_dark_and_light_taskbars() {
        let dev = DeviceBattery {
            id: "test:dualsense".into(),
            name: "DualSense Wireless Controller".into(),
            kind: DeviceKind::Gamepad,
            connection: crate::model::ConnectionType::Bluetooth,
            percent: Some(65),
            status: ChargeStatus::Charging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        let state = BarState {
            owner_hwnd: std::ptr::null_mut(),
            docked_parent: std::ptr::null_mut(),
            floating: Default::default(),
            devices: Vec::new(),
            device_captions: Vec::new(),
            layout_count: 0,
            enabled: true,
            style: TaskbarStyle::Ring,
            monochrome: false,
            brand_colors: false,
            low_battery_threshold: 20,
            device_thresholds: std::collections::HashMap::new(),
            device_colors: std::collections::HashMap::new(),
            position: TaskbarPosition::Right,
            offset_px: 0,
            monitor_idx: 0,
            bar_scale: TaskbarScale::Normal,
            spacing: TaskbarSpacing::Normal,
            match_primary_size: false,
            taskbar_tone: TaskbarTone::Auto,
            thin_ring: false,
            bar_opacity_pct: 100,
            color_red_pct: 20,
            color_yellow_pct: 50,
            ui_font: crate::font::DEFAULT_FACE.to_owned(),
            effective_scale: 1.0,
            has_backdrop: true,
            dock_edge: DockEdge::Bottom,
            pill_bg: true,
            glass_effect: false,
            pulse_phase: false,
            animations: crate::config::AnimationPref::System,
            fill_transitions: std::collections::HashMap::new(),
            charge_breath_epoch: None,
            visible: false,
            hovered_chip: None,
            tracking_mouse: false,
            chip_rects: Vec::new(),
            last_geom: None,
            follow: None,
            island_missing_since: None,
            last_appearance: None,
            tip_hwnd: std::ptr::null_mut(),
            tip_visible: false,
            addon_theme: None,
            addon_generation: 0,
        };
        let dark = resolve_chip_palette(&dev, &state, false, false);
        assert_eq!(dark.bar_rgb, (56, 189, 248));
        assert_eq!(dark.icon_rgba, (56, 189, 248, 255));
        assert_eq!(dark.text_rgba, (125, 211, 252, 255));

        let light = resolve_chip_palette(&dev, &state, false, true);
        assert_eq!(light.icon_rgba, (2, 132, 199, 255));
        assert_eq!(light.text_rgba, (2, 132, 199, 255));
    }

    #[test]
    fn stacked_and_bar_layouts_paint_nonzero_alpha() {
        let dev = DeviceBattery {
            id: "test:mouse".into(),
            name: "Wireless Mouse".into(),
            kind: DeviceKind::Mouse,
            connection: crate::model::ConnectionType::Wireless24G,
            percent: Some(39),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        let s = |v: i32| v;
        for style in [TaskbarStyle::Stacked, TaskbarStyle::Bar] {
            let mut state = BarState {
                owner_hwnd: std::ptr::null_mut(),
                docked_parent: std::ptr::null_mut(),
                floating: Default::default(),
                devices: vec![dev.clone()],
                device_captions: vec![None],
                layout_count: 1,
                enabled: true,
                style,
                monochrome: false,
                brand_colors: false,
                low_battery_threshold: 20,
                device_thresholds: std::collections::HashMap::new(),
                device_colors: std::collections::HashMap::new(),
                position: TaskbarPosition::Right,
                offset_px: 0,
                monitor_idx: 0,
                bar_scale: TaskbarScale::Normal,
                spacing: TaskbarSpacing::Normal,
                match_primary_size: false,
                taskbar_tone: TaskbarTone::Auto,
                thin_ring: false,
                bar_opacity_pct: 100,
                color_red_pct: 20,
                color_yellow_pct: 50,
                ui_font: crate::font::DEFAULT_FACE.to_owned(),
                effective_scale: 1.0,
                has_backdrop: true,
                dock_edge: DockEdge::Bottom,
                pill_bg: false,
                glass_effect: false,
                pulse_phase: false,
                animations: crate::config::AnimationPref::Off,
                fill_transitions: std::collections::HashMap::new(),
                charge_breath_epoch: None,
                visible: false,
                hovered_chip: None,
                tracking_mouse: false,
                chip_rects: Vec::new(),
                last_geom: None,
                follow: None,
                island_missing_since: None,
                last_appearance: None,
                tip_hwnd: std::ptr::null_mut(),
                tip_visible: false,
                addon_theme: None,
                addon_generation: 0,
            };
            let w = chip_width_for(&dev, false, 96, style, state.spacing, 1.0) + 8;
            let h = 38;
            let mut canvas = Canvas::new(w, h).expect("canvas");
            let metrics = BarMetrics::compute(true, true, false, style, state.spacing, &s);
            let layout = BarLayout {
                w,
                h,
                dpi: 96,
                count: 1,
                metrics,
                radius: 4.0,
                light: false,
                frame_time: Instant::now(),
                s: &s,
            };
            paint_horizontal_chips(&mut canvas, &mut state, &layout);
            assert!(
                canvas.buf.as_chunks::<4>().0.iter().any(|px| px[3] > 0),
                "{style:?} horizontal render produced empty canvas"
            );
        }
    }

    #[test]
    fn monochrome_and_custom_colors_respect_low_battery_and_addon_theme() {
        let dev = DeviceBattery {
            id: "test:mouse".into(),
            name: "Wireless Mouse".into(),
            kind: DeviceKind::Mouse,
            connection: crate::model::ConnectionType::Wireless24G,
            percent: Some(25),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        let addon_theme = TaskbarTheme::for_look(&crate::addon_look::Look::builtin(
            crate::addon_look::ThemeKind::Dark,
        ));
        let mut state = BarState {
            owner_hwnd: std::ptr::null_mut(),
            docked_parent: std::ptr::null_mut(),
            floating: Default::default(),
            devices: vec![dev.clone()],
            device_captions: vec![None],
            layout_count: 1,
            enabled: true,
            style: TaskbarStyle::Ring,
            monochrome: true,
            brand_colors: false,
            low_battery_threshold: 30,
            device_thresholds: std::collections::HashMap::new(),
            device_colors: std::collections::HashMap::new(),
            position: TaskbarPosition::Right,
            offset_px: 0,
            monitor_idx: 0,
            bar_scale: TaskbarScale::Normal,
            spacing: TaskbarSpacing::Normal,
            match_primary_size: false,
            taskbar_tone: TaskbarTone::Auto,
            thin_ring: false,
            bar_opacity_pct: 100,
            color_red_pct: 20,
            color_yellow_pct: 50,
            ui_font: crate::font::DEFAULT_FACE.to_owned(),
            effective_scale: 1.0,
            has_backdrop: true,
            dock_edge: DockEdge::Bottom,
            pill_bg: true,
            glass_effect: false,
            pulse_phase: false,
            animations: crate::config::AnimationPref::Off,
            fill_transitions: std::collections::HashMap::new(),
            charge_breath_epoch: None,
            visible: false,
            hovered_chip: None,
            tracking_mouse: false,
            chip_rects: Vec::new(),
            last_geom: None,
            follow: None,
            island_missing_since: None,
            last_appearance: None,
            tip_hwnd: std::ptr::null_mut(),
            tip_visible: false,
            addon_theme: Some(addon_theme),
            addon_generation: 0,
        };

        // Add-on monochrome normal -> theme.text; low -> theme.danger.
        assert_eq!(
            resolve_chip_palette(&dev, &state, false, false).bar_rgb,
            addon_theme.text
        );
        assert_eq!(
            resolve_chip_palette(&dev, &state, true, false).bar_rgb,
            addon_theme.danger
        );

        // Add-on custom per-device color -> custom RGB when healthy, danger when low.
        state.brand_colors = true;
        state.monochrome = false;
        state
            .device_colors
            .insert(dev.id.clone(), crate::config::DeviceBrandColor::Teal);
        let expected_teal = crate::config::DeviceBrandColor::Teal.rgb(false);
        assert_eq!(
            resolve_chip_palette(&dev, &state, false, false).bar_rgb,
            expected_teal
        );
        assert_eq!(
            resolve_chip_palette(&dev, &state, true, false).bar_rgb,
            addon_theme.danger
        );

        // Classic monochrome low-battery at 25% (above color_red_pct=20) still forces red.
        state.addon_theme = None;
        state.brand_colors = false;
        state.monochrome = true;
        assert_eq!(
            resolve_chip_palette(&dev, &state, true, false).bar_rgb,
            (239, 68, 68)
        );
    }
}
