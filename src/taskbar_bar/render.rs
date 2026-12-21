use super::*;
use windows_sys::Win32::Graphics::Gdi::{GdiFlush, HBITMAP, HGDIOBJ};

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
        let (br, bg, bb, base_a) = if light {
            let (r, g, b) = rf_bg.unwrap_or((246, 248, 252));
            (r, g, b, if glass_effect { 156.0f32 } else { 204.0f32 })
        } else {
            let (r, g, b) = rf_bg.unwrap_or((14, 15, 20));
            (r, g, b, if glass_effect { 122.0f32 } else { 168.0f32 })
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
unsafe fn render_gdi_mask<F: FnOnce(HDC, i32, i32)>(w: i32, h: i32, draw: F) -> Vec<u8> {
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
    surface.pixels().to_vec()
}

pub(super) fn downsample_2x(src: &[u8], w2: i32, h2: i32) -> Vec<u8> {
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

/// Render a 2x-supersampled crisp vector device icon (Mouse / Headset / Earbuds / Gamepad / etc.)
fn render_icon_mask(icon_px: i32, kind: DeviceKind, dev_name: &str) -> Vec<u8> {
    let w2 = icon_px * 2;
    let h2 = icon_px * 2;
    let is_earbuds = crate::rustyfiles_sync::is_earbuds_name(dev_name, kind);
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
    };
    downsample_2x(&raw2, w2, h2)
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

    let count = state.layout_count;
    let frame_time = Instant::now();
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

            let brand = (state.brand_colors && !is_low && !dev.is_inactive())
                .then(|| brand_color_rgb_for_device(&dev.name, &dev.id, light))
                .flatten();
            let (br, bg_c, bb) = if let Some(rgb) = brand {
                rgb
            } else if state.monochrome && !is_low {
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

            if style == TaskbarStyle::Ring {
                let avail_w = r.right - r.left;
                let avail_h = r.bottom - r.top;
                let rcx = r.left as f32 + avail_w as f32 * 0.5;
                let rcy = r.top as f32 + avail_h as f32 * 0.5;
                let rad = (avail_w.min(avail_h) as f32 * 0.40).max(8.0);
                let thick = (s(2) as f32 * state.effective_scale).max(2.0);
                let (tkr, tkg, tkb, tka) = if light {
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
                    canvas.stroke_ring_arc(rcx, rcy, rad, thick, level / 100.0, br, bg_c, bb, 245);
                }
                let inner_sz = ((rad * 1.15).round() as i32).clamp(10, icon_sz);
                let icon_mask = render_icon_mask(inner_sz, dev.kind, &dev.name);
                let (ir, ig, ib, ia) = if is_low {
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
                    (56, 189, 248, 255)
                } else if light {
                    (28, 28, 34, 245)
                } else {
                    (244, 244, 248, 245)
                };
                let ix = (rcx - inner_sz as f32 * 0.5).round() as i32;
                let iy = (rcy - inner_sz as f32 * 0.5).round() as i32;
                canvas.blit_mask_rect(&icon_mask, inner_sz, inner_sz, ix, iy, ir, ig, ib, ia);
                continue;
            }

            if style == TaskbarStyle::PercentOnly {
                let txt_w = (r.right - r.left - s(4)).max(s(22));
                let txt_h = (r.bottom - r.top - s(2)).max(s(14));
                let txt_mask =
                    render_text_mask(txt_w, txt_h, font_px, &label, true, &state.ui_font, true);
                let (pr, pg, pb, pa) = if !dev.is_charging()
                    && let Some((cr, cg, cb)) = brand
                {
                    (cr, cg, cb, 255)
                } else {
                    (tr, tg, tb, ta)
                };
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

            let icon_x = (w - icon_sz) / 2;
            let icon_y = r.top + s(3);
            let icon_mask = render_icon_mask(icon_sz, dev.kind, &dev.name);
            let (ir, ig, ib, ia) = if is_low {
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
                    let level = state
                        .fill_transitions
                        .get(&dev.id)
                        .map_or(f32::from(p), |t| t.value(frame_time));
                    let fill_w = (full_w * (level / 100.0)).max(3.0).min(full_w);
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

            let brand = (state.brand_colors && !is_low && !dev.is_inactive())
                .then(|| brand_color_rgb_for_device(&dev.name, &dev.id, light))
                .flatten();
            let (br, bg_c, bb) = if let Some(rgb) = brand {
                rgb
            } else if state.monochrome && !is_low {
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
            if style == TaskbarStyle::Ring {
                let avail_h = r.bottom - r.top;
                let avail_w = r.right - r.left;
                let rcy = r.top as f32 + avail_h as f32 * 0.5;
                let rcx = if caption.is_some() {
                    r.right as f32 - avail_h as f32 * 0.5
                } else {
                    r.left as f32 + avail_w as f32 * 0.5
                };
                let rad = (avail_h as f32 * 0.39).max(8.0);
                let thick = (s(2) as f32 * state.effective_scale).max(2.0);
                let (tkr, tkg, tkb, tka) = if light {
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
                    canvas.stroke_ring_arc(rcx, rcy, rad, thick, level / 100.0, br, bg_c, bb, 245);
                }
                let inner_sz = ((rad * 1.15).round() as i32).clamp(10, icon_sz);
                let icon_mask = render_icon_mask(inner_sz, dev.kind, &dev.name);
                let (ir, ig, ib, ia) = if is_low {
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
                    (56, 189, 248, 255)
                } else if light {
                    (28, 28, 34, 245)
                } else {
                    (244, 244, 248, 245)
                };
                let ix = (rcx - inner_sz as f32 * 0.5).round() as i32;
                let iy = (rcy - inner_sz as f32 * 0.5).round() as i32;
                canvas.blit_mask_rect(&icon_mask, inner_sz, inner_sz, ix, iy, ir, ig, ib, ia);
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
                    canvas.blit_mask_rect(
                        &cmask,
                        cw,
                        ch,
                        r.left + s(2),
                        r.top + s(1),
                        tr,
                        tg,
                        tb,
                        ta,
                    );
                }
                continue;
            }

            if style == TaskbarStyle::PercentOnly {
                let txt_w = (r.right - r.left - s(6)).max(s(22));
                let txt_h = (r.bottom - r.top - s(2)).max(s(14));
                let txt_mask =
                    render_text_mask(txt_w, txt_h, font_px, &label, true, &state.ui_font, true);
                let (pr, pg, pb, pa) = if !dev.is_charging()
                    && let Some((cr, cg, cb)) = brand
                {
                    (cr, cg, cb, 255)
                } else {
                    (tr, tg, tb, ta)
                };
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

            // Device vector icon on the left side of the chip
            let icon_x = r.left + s(if compact { 6 } else { 7 });
            let bottom_reserve = if compact { 0 } else { s(4) };
            let icon_y = r.top + (r.bottom - r.top - bottom_reserve - icon_sz) / 2;
            let icon_mask = render_icon_mask(icon_sz, dev.kind, &dev.name);
            let (ir, ig, ib, ia) = if is_low {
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
                    let level = state
                        .fill_transitions
                        .get(&dev.id)
                        .map_or(f32::from(p), |t| t.value(frame_time));
                    let fill_w = (full_w * (level / 100.0)).max(3.0).min(full_w);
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

    if !canvas.present(hwnd, win_x, win_y, is_docked) {
        state.visible = false;
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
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
        assert_eq!(brand_color_rgb("Unknown Generic Mouse", false), None);

        let mut c = Canvas::new(40, 40).expect("canvas");
        c.stroke_ring_arc(20.0, 20.0, 14.0, 3.0, 0.5, 68, 214, 44, 255);
        // Top of the ring (12 o'clock) must have alpha; center and bottom-left must be clear.
        let alpha_at = |x: i32, y: i32| c.buf[((y * 40 + x) * 4 + 3) as usize];
        assert!(alpha_at(20, 6) > 0);
        assert_eq!(alpha_at(20, 20), 0);
        assert_eq!(alpha_at(6, 20), 0);
    }
}
