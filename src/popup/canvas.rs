use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
};

/// 32-bit top-down DIB backing surface for anti-aliased SDF rendering combined
/// with ClearType `DrawTextW` on the same memory DC.
pub(crate) struct PopupSurface {
    mem_dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl PopupSurface {
    pub(crate) fn new(ref_dc: HDC, w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        if len > isize::MAX as usize {
            return None;
        }
        unsafe {
            let mem_dc = windows_sys::Win32::Graphics::Gdi::CreateCompatibleDC(ref_dc);
            if mem_dc.is_null() {
                return None;
            }
            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w;
            bmi.bmiHeader.biHeight = -h; // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(ref_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                return None;
            }
            let previous = SelectObject(mem_dc, bitmap);
            if previous.is_null() || previous as isize == -1 {
                DeleteObject(bitmap);
                DeleteDC(mem_dc);
                return None;
            }
            Some(Self {
                mem_dc,
                bitmap,
                previous,
                bits: bits.cast(),
                w,
                h,
            })
        }
    }

    /// A surface independent of any window DC (for DirectComposition painting
    /// and the translucent dual-ground passes).
    pub(crate) fn new_screen(w: i32, h: i32) -> Option<Self> {
        unsafe {
            let screen = GetDC(null_mut());
            if screen.is_null() {
                return None;
            }
            let surface = Self::new(screen, w, h);
            ReleaseDC(null_mut(), screen);
            surface
        }
    }

    /// Tightly packed top-down BGRA pixels (`w * h * 4` bytes).
    pub(crate) fn pixels(&self) -> &[u8] {
        let Some(len) = (self.w as usize)
            .checked_mul(self.h as usize)
            .and_then(|px| px.checked_mul(4))
        else {
            return &[];
        };
        if self.bits.is_null() {
            &[]
        } else {
            unsafe {
                windows_sys::Win32::Graphics::Gdi::GdiFlush();
                std::slice::from_raw_parts(self.bits, len)
            }
        }
    }

    pub(crate) fn canvas(&mut self) -> PopupCanvas<'_> {
        PopupCanvas {
            hdc: self.mem_dc,
            buf: Some(CanvasBuf {
                bits: self.bits,
                w: self.w,
                h: self.h,
                clip: RECT {
                    left: 0,
                    top: 0,
                    right: self.w,
                    bottom: self.h,
                },
                _marker: std::marker::PhantomData,
            }),
        }
    }
}

impl Drop for PopupSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.mem_dc, self.previous);
            }
            DeleteObject(self.bitmap);
            DeleteDC(self.mem_dc);
        }
    }
}

struct CanvasBuf<'a> {
    bits: *mut u8,
    w: i32,
    h: i32,
    clip: RECT,
    _marker: std::marker::PhantomData<&'a mut [u8]>,
}

/// Drawing context pairing a Win32 `HDC` (for ClearType text) with an optional
/// 32-bit BGRA pixel buffer for SDF anti-aliased geometry.
pub(crate) struct PopupCanvas<'a> {
    hdc: HDC,
    buf: Option<CanvasBuf<'a>>,
}

impl PopupCanvas<'_> {
    /// Headless wrapper for unit tests that only supply a `CreateCompatibleDC`.
    #[cfg(test)]
    pub(super) fn headless(hdc: HDC) -> Self {
        Self { hdc, buf: None }
    }

    #[inline]
    pub(crate) fn hdc(&self) -> HDC {
        self.hdc
    }

    pub(super) fn clip_rect(&self) -> Option<RECT> {
        self.buf.as_ref().map(|b| b.clip)
    }

    pub(super) fn set_clip(&mut self, rect: RECT) {
        if let Some(ref mut b) = self.buf {
            b.clip = RECT {
                left: rect.left.clamp(0, b.w),
                top: rect.top.clamp(0, b.h),
                right: rect.right.clamp(0, b.w),
                bottom: rect.bottom.clamp(0, b.h),
            };
        }
    }

    pub(super) fn restore_clip(&mut self, prev: Option<RECT>) {
        if let (Some(b), Some(clip)) = (self.buf.as_mut(), prev) {
            b.clip = clip;
        }
    }

    #[inline]
    fn flush_gdi(&self) {
        if self.buf.is_some() {
            unsafe {
                GdiFlush();
            }
        }
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8, alpha: f32) {
        let Some(ref mut buf) = self.buf else {
            return;
        };
        if x < buf.clip.left || x >= buf.clip.right || y < buf.clip.top || y >= buf.clip.bottom {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.002 {
            return;
        }
        let off = ((y * buf.w + x) * 4) as usize;
        unsafe {
            let p = buf.bits.add(off);
            let inv = 1.0 - a;
            let db = *p as f32;
            let dg = *p.add(1) as f32;
            let dr = *p.add(2) as f32;
            *p = (b as f32 * a + db * inv).round().clamp(0.0, 255.0) as u8;
            *p.add(1) = (g as f32 * a + dg * inv).round().clamp(0.0, 255.0) as u8;
            *p.add(2) = (r as f32 * a + dr * inv).round().clamp(0.0, 255.0) as u8;
            *p.add(3) = 255;
        }
    }

    pub(crate) fn fill_rect(&mut self, r: &RECT, color: COLORREF) {
        let Some(ref buf) = self.buf else {
            return;
        };
        self.flush_gdi();
        let x0 = r.left.max(buf.clip.left);
        let x1 = r.right.min(buf.clip.right);
        let y0 = r.top.max(buf.clip.top);
        let y1 = r.bottom.min(buf.clip.bottom);
        let cr = (color & 0xFF) as u8;
        let cg = ((color >> 8) & 0xFF) as u8;
        let cb = ((color >> 16) & 0xFF) as u8;
        let w = buf.w;
        let bits = buf.bits;
        unsafe {
            for y in y0..y1 {
                let row = bits.add((y * w) as usize * 4);
                for x in x0..x1 {
                    let p = row.add(x as usize * 4);
                    *p = cb;
                    *p.add(1) = cg;
                    *p.add(2) = cr;
                    *p.add(3) = 255;
                }
            }
        }
    }

    pub(super) fn fill_round_rect(&mut self, r: &RECT, radius: f32, color: COLORREF) {
        self.draw_round_box_f(
            r.left as f32,
            r.top as f32,
            r.right as f32,
            r.bottom as f32,
            radius,
            color,
            None,
        );
    }

    pub(crate) fn draw_round_box(
        &mut self,
        r: &RECT,
        radius: f32,
        fill: COLORREF,
        border: Option<COLORREF>,
    ) {
        self.draw_round_box_f(
            r.left as f32,
            r.top as f32,
            r.right as f32,
            r.bottom as f32,
            radius,
            fill,
            border,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_round_box_f(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        radius: f32,
        fill: COLORREF,
        border: Option<COLORREF>,
    ) {
        let Some(ref buf) = self.buf else {
            return;
        };
        let hw = (x1 - x0) * 0.5;
        let hh = (y1 - y0) * 0.5;
        if hw <= 0.0 || hh <= 0.0 {
            return;
        }
        self.flush_gdi();
        let rad = radius.max(0.0).min(hw).min(hh);
        let cx = x0 + hw;
        let cy = y0 + hh;
        let bx = hw - rad;
        let by = hh - rad;

        let min_x = (x0.floor() as i32 - 1).max(buf.clip.left);
        let max_x = (x1.ceil() as i32 + 1).min(buf.clip.right - 1);
        let min_y = (y0.floor() as i32 - 1).max(buf.clip.top);
        let max_y = (y1.ceil() as i32 + 1).min(buf.clip.bottom - 1);

        let fr = (fill & 0xFF) as u8;
        let fg = ((fill >> 8) & 0xFF) as u8;
        let fb = ((fill >> 16) & 0xFF) as u8;
        let border_rgb = border.map(|c| {
            (
                (c & 0xFF) as u8,
                ((c >> 8) & 0xFF) as u8,
                ((c >> 16) & 0xFF) as u8,
            )
        });

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let dx = (fx - cx).abs() - bx;
                let dy = (fy - cy).abs() - by;
                let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - rad;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.002 {
                    continue;
                }
                if let Some((br, bg, bb)) = border_rgb {
                    // Crisp 1px inset anti-aliased border band
                    let inner_cov = (0.5 - (d + 1.0)).clamp(0.0, 1.0);
                    let border_cov = (cov - inner_cov).clamp(0.0, 1.0);
                    if inner_cov > 0.002 {
                        self.blend_px(px, py, fr, fg, fb, inner_cov);
                    }
                    if border_cov > 0.002 {
                        self.blend_px(px, py, br, bg, bb, border_cov);
                    }
                } else {
                    self.blend_px(px, py, fr, fg, fb, cov);
                }
            }
        }
    }

    pub(super) fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: COLORREF) {
        let Some(ref buf) = self.buf else {
            return;
        };
        if radius <= 0.0 {
            return;
        }
        self.flush_gdi();
        let min_x = (cx - radius - 1.5).floor().max(buf.clip.left as f32) as i32;
        let max_x = (cx + radius + 1.5).ceil().min((buf.clip.right - 1) as f32) as i32;
        let min_y = (cy - radius - 1.5).floor().max(buf.clip.top as f32) as i32;
        let max_y = (cy + radius + 1.5).ceil().min((buf.clip.bottom - 1) as f32) as i32;
        let cr = (color & 0xFF) as u8;
        let cg = ((color >> 8) & 0xFF) as u8;
        let cb = ((color >> 16) & 0xFF) as u8;
        for py in min_y..=max_y {
            let dy = py as f32 + 0.5 - cy;
            for px in min_x..=max_x {
                let dx = px as f32 + 0.5 - cx;
                let d = dx.hypot(dy) - radius;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.002 {
                    self.blend_px(px, py, cr, cg, cb, cov);
                }
            }
        }
    }

    pub(super) fn stroke_circle(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        thickness: f32,
        color: COLORREF,
    ) {
        self.draw_arc(cx, cy, radius, 0.0, std::f32::consts::TAU, thickness, color);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_arc(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        start_rad: f32,
        sweep_rad: f32,
        thickness: f32,
        color: COLORREF,
    ) {
        let Some(ref buf) = self.buf else {
            return;
        };
        if radius <= 0.0 || thickness <= 0.0 || sweep_rad.abs() <= 0.001 {
            return;
        }
        self.flush_gdi();
        let half_t = thickness * 0.5;
        let outer = radius + half_t + 1.5;
        let min_x = (cx - outer).floor().max(buf.clip.left as f32) as i32;
        let max_x = (cx + outer).ceil().min((buf.clip.right - 1) as f32) as i32;
        let min_y = (cy - outer).floor().max(buf.clip.top as f32) as i32;
        let max_y = (cy + outer).ceil().min((buf.clip.bottom - 1) as f32) as i32;
        let cr = (color & 0xFF) as u8;
        let cg = ((color >> 8) & 0xFF) as u8;
        let cb = ((color >> 16) & 0xFF) as u8;
        let tau = std::f32::consts::TAU;
        let full = sweep_rad.abs() >= tau - 0.002;
        let end_rad = start_rad + sweep_rad;
        let (sx, sy) = (cx + radius * start_rad.cos(), cy + radius * start_rad.sin());
        let (ex, ey) = (cx + radius * end_rad.cos(), cy + radius * end_rad.sin());

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            let dy = fy - cy;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let dx = fx - cx;
                let dist = dx.hypot(dy);
                let ring_d = (dist - radius).abs() - half_t;
                let cov = if full {
                    (0.5 - ring_d).clamp(0.0, 1.0)
                } else {
                    let mut ang = dy.atan2(dx) - start_rad;
                    ang = ang.rem_euclid(tau);
                    if ang <= sweep_rad {
                        (0.5 - ring_d).clamp(0.0, 1.0)
                    } else {
                        // Round end caps at arc start and end
                        let ds = (fx - sx).hypot(fy - sy) - half_t;
                        let de = (fx - ex).hypot(fy - ey) - half_t;
                        (0.5 - ds.min(de)).clamp(0.0, 1.0)
                    }
                };
                if cov > 0.002 {
                    self.blend_px(px, py, cr, cg, cb, cov);
                }
            }
        }
    }

    pub(super) fn draw_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: f32,
        color: COLORREF,
    ) {
        let Some(ref buf) = self.buf else {
            return;
        };
        if thickness <= 0.0 {
            return;
        }
        self.flush_gdi();
        let half_t = thickness * 0.5;
        let pad = half_t + 1.5;
        let min_x = (x0.min(x1) - pad).floor().max(buf.clip.left as f32) as i32;
        let max_x = (x0.max(x1) + pad).ceil().min((buf.clip.right - 1) as f32) as i32;
        let min_y = (y0.min(y1) - pad).floor().max(buf.clip.top as f32) as i32;
        let max_y = (y0.max(y1) + pad).ceil().min((buf.clip.bottom - 1) as f32) as i32;
        let cr = (color & 0xFF) as u8;
        let cg = ((color >> 8) & 0xFF) as u8;
        let cb = ((color >> 16) & 0xFF) as u8;

        let vx = x1 - x0;
        let vy = y1 - y0;
        let len_sq = vx * vx + vy * vy;

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let t = if len_sq > 0.0001 {
                    (((fx - x0) * vx + (fy - y0) * vy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let cx = x0 + t * vx;
                let cy = y0 + t * vy;
                let d = (fx - cx).hypot(fy - cy) - half_t;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.002 {
                    self.blend_px(px, py, cr, cg, cb, cov);
                }
            }
        }
    }

    pub(super) fn draw_polyline(&mut self, pts: &[(f32, f32)], thickness: f32, color: COLORREF) {
        for win in pts.windows(2) {
            self.draw_line(win[0].0, win[0].1, win[1].0, win[1].1, thickness, color);
        }
    }

    pub(super) fn fill_area_under_polyline(
        &mut self,
        pts: &[(f32, f32)],
        bottom_y: f32,
        color: COLORREF,
        top_alpha: f32,
    ) {
        if pts.len() < 2 {
            return;
        }
        let Some(ref buf) = self.buf else {
            return;
        };
        self.flush_gdi();
        let cr = (color & 0xFF) as u8;
        let cg = ((color >> 8) & 0xFF) as u8;
        let cb = ((color >> 16) & 0xFF) as u8;
        let clip_top = buf.clip.top;
        let clip_bot = buf.clip.bottom;
        let clip_left = buf.clip.left;
        let clip_right = buf.clip.right;

        for win in pts.windows(2) {
            let (x0, y0) = win[0];
            let (x1, y1) = win[1];
            let dx = x1 - x0;
            if dx.abs() < 0.01 {
                continue;
            }
            let min_x = x0.min(x1).floor().max(clip_left as f32) as i32;
            let max_x = x0.max(x1).ceil().min((clip_right - 1) as f32) as i32;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                if fx < x0.min(x1) || fx > x0.max(x1) {
                    continue;
                }
                let t = ((fx - x0) / dx).clamp(0.0, 1.0);
                let top_y = y0 + t * (y1 - y0);
                let span = (bottom_y - top_y).max(1.0);
                let sy = top_y.floor().max(clip_top as f32) as i32;
                let ey = bottom_y.ceil().min((clip_bot - 1) as f32) as i32;
                for py in sy..=ey {
                    let fy = py as f32 + 0.5;
                    if fy < top_y || fy > bottom_y {
                        continue;
                    }
                    let rel = 1.0 - ((fy - top_y) / span).clamp(0.0, 1.0);
                    let a = top_alpha * rel * rel;
                    if a > 0.002 {
                        self.blend_px(px, py, cr, cg, cb, a);
                    }
                }
            }
        }
    }
}
