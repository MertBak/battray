use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::Once;

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
    DeleteObject, EndPaint, FW_NORMAL, FW_SEMIBOLD, GetMonitorInfoW, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PAINTSTRUCT, SRCCOPY, SelectObject,
    SetBkMode, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetClientRect, GetCursorPos, GetWindowLongPtrW, HTCAPTION, IDC_ARROW, IDC_HAND, IsWindow,
    LoadCursorW, RegisterClassW, SPI_GETWORKAREA, SW_SHOW, SendMessageW, SetCursor,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, SystemParametersInfoW, WM_CLOSE,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY,
    WM_NCLBUTTONDOWN, WM_PAINT, WNDCLASSW, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_POPUP,
};

use crate::config::AppConfig;
use crate::history::{BatteryHealthTrend, DeviceStats, ONE_DAY_SECS, SEVEN_DAYS_SECS};
use crate::i18n::{
    connection_label, format_duration_short, format_percent, format_percent_for, tr,
};
use crate::model::DeviceBattery;
use crate::popup::canvas::PopupSurface;
use crate::popup::icons::{ChromeIcon, draw_chrome_icon};
use crate::popup::{
    ThemeColors, blend_color, create_ui_font, draw_pill_btn, draw_text, pt_in_rect, rgb,
    surface_theme,
};
use crate::to_wide;

const CHART_CLASS_NAME: &str = "BatTrayChartWindowClass";
const WM_MOUSELEAVE: u32 = 0x02A3;
const VK_ESCAPE: usize = 0x1B;
const BASE_WIDTH: i32 = 640;
const BASE_HEIGHT: i32 = 380;

static REGISTER_CHART_CLASS: Once = Once::new();

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChartHover {
    None,
    Range24h,
    Range7d,
    Close,
}

struct ChartState {
    hwnd: HWND,
    device_id: String,
    device: Option<DeviceBattery>,
    stats: DeviceStats,
    config: AppConfig,
    show_week: bool,
    hover_x: Option<i32>,
    hover_btn: ChartHover,
    rect_24h: RECT,
    rect_7d: RECT,
    rect_close: RECT,
    rect_plot: RECT,
    header_h: i32,
    tracking_mouse: bool,
}

impl Default for ChartState {
    fn default() -> Self {
        Self {
            hwnd: null_mut(),
            device_id: String::new(),
            device: None,
            stats: DeviceStats::default(),
            config: AppConfig::default(),
            show_week: true,
            hover_x: None,
            hover_btn: ChartHover::None,
            rect_24h: unsafe { zeroed() },
            rect_7d: unsafe { zeroed() },
            rect_close: unsafe { zeroed() },
            rect_plot: unsafe { zeroed() },
            header_h: 48,
            tracking_mouse: false,
        }
    }
}

/// Non-modal native DPI-aware battery history chart window.
///
/// Ownership stays strictly with `ChartWindow`: `WM_NCDESTROY` only clears
/// `GWLP_USERDATA` and `hwnd` (never frees the heap allocation), and `Drop`
/// destroys any live HWND before reclaiming the `Box`.
pub(crate) struct ChartWindow {
    state: *mut ChartState,
}

impl Default for ChartWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl ChartWindow {
    pub fn new() -> Self {
        Self {
            state: Box::into_raw(Box::new(ChartState::default())),
        }
    }

    pub fn is_open(&self) -> bool {
        let st = unsafe { &*self.state };
        !st.hwnd.is_null() && unsafe { IsWindow(st.hwnd) != 0 }
    }

    pub fn open_for(
        &mut self,
        device: &DeviceBattery,
        stats: Option<&DeviceStats>,
        cfg: &AppConfig,
    ) {
        {
            let st = unsafe { &mut *self.state };
            st.device_id = device.id.clone();
            st.device = Some(device.clone());
            st.stats = stats.cloned().unwrap_or_default();
            st.config = cfg.clone();
            st.show_week = true;
            st.hover_x = None;
            st.hover_btn = ChartHover::None;
        }
        let theme = surface_theme(cfg.theme, cfg.accent);
        if self.is_open() {
            let hwnd = unsafe { (*self.state).hwnd };
            apply_dwm_frame(hwnd, &theme);
            unsafe {
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
                InvalidateRect(hwnd, null(), 0);
            }
            return;
        }

        register_chart_class();
        let (x, y, w, h) = centered_window_rect();
        let title = to_wide(&format!("BatTray — {}", device.name));
        let class_w = to_wide(CHART_CLASS_NAME);
        let hinst = unsafe { GetModuleHandleW(null()) };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_APPWINDOW,
                class_w.as_ptr(),
                title.as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                null_mut(),
                null_mut(),
                hinst,
                null(),
            )
        };
        if hwnd.is_null() {
            return;
        }
        unsafe {
            (*self.state).hwnd = hwnd;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, self.state as isize);
        }
        apply_dwm_frame(hwnd, &theme);
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }

    pub fn update_data(
        &mut self,
        devices: &[DeviceBattery],
        stats: &HashMap<String, DeviceStats>,
        cfg: &AppConfig,
    ) {
        if !self.is_open() {
            return;
        }
        let hwnd = {
            let st = unsafe { &mut *self.state };
            st.config = cfg.clone();
            if let Some(dev) = devices.iter().find(|d| d.id == st.device_id) {
                st.device = Some(dev.clone());
                st.stats = stats.get(&dev.id).cloned().unwrap_or_default();
            }
            st.hwnd
        };
        let theme = surface_theme(cfg.theme, cfg.accent);
        apply_dwm_frame(hwnd, &theme);
        unsafe {
            InvalidateRect(hwnd, null(), 0);
        }
    }

    pub fn close(&mut self) {
        let hwnd = unsafe { (*self.state).hwnd };
        if !hwnd.is_null() && unsafe { IsWindow(hwnd) != 0 } {
            unsafe {
                DestroyWindow(hwnd);
            }
        }
        unsafe {
            (*self.state).hwnd = null_mut();
        }
    }
}

impl Drop for ChartWindow {
    fn drop(&mut self) {
        self.close();
        if !self.state.is_null() {
            unsafe {
                drop(Box::from_raw(self.state));
            }
            self.state = null_mut();
        }
    }
}

fn register_chart_class() {
    REGISTER_CHART_CLASS.call_once(|| {
        let class_w = to_wide(CHART_CLASS_NAME);
        let hinst = unsafe { GetModuleHandleW(null()) };
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(chart_wnd_proc),
            hInstance: hinst,
            hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
            lpszClassName: class_w.as_ptr(),
            ..unsafe { zeroed() }
        };
        unsafe {
            RegisterClassW(&wc);
        }
    });
}

fn centered_window_rect() -> (i32, i32, i32, i32) {
    let dpi = unsafe { GetDpiForSystem().max(96) };
    let scale = dpi as f32 / 96.0;
    let w = (BASE_WIDTH as f32 * scale).round() as i32;
    let h = (BASE_HEIGHT as f32 * scale).round() as i32;
    let mut pt: POINT = unsafe { zeroed() };
    unsafe {
        GetCursorPos(&mut pt);
    }
    let mut wa = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    if !hmon.is_null() {
        let mut mi: MONITORINFO = unsafe { zeroed() };
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut mi) != 0 } {
            wa = mi.rcWork;
        }
    } else {
        unsafe {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut wa).cast(), 0);
        }
    }
    let cw = (wa.right - wa.left).max(w);
    let ch = (wa.bottom - wa.top).max(h);
    let x = wa.left + (cw - w) / 2;
    let y = wa.top + (ch - h) / 2;
    (x, y, w, h)
}

fn apply_dwm_frame(hwnd: HWND, theme: &ThemeColors) {
    let dark: i32 = if theme.light { 0 } else { 1 };
    let corner: u32 = DWMWCP_ROUND as u32;
    let border: COLORREF = theme.card_border;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const dark).cast(),
            size_of::<i32>() as u32,
        );
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const corner).cast(),
            size_of::<u32>() as u32,
        );
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&raw const border).cast(),
            size_of::<COLORREF>() as u32,
        );
    }
}

fn current_local_secs_of_day() -> u32 {
    let mut st = unsafe { zeroed() };
    unsafe {
        GetLocalTime(&mut st);
    }
    u32::from(st.wHour) * 3600 + u32::from(st.wMinute) * 60 + u32::from(st.wSecond)
}

fn format_local_hhmm(sample_ts: u64, now_unix: u64, local_secs_of_day: u32) -> String {
    let delta = sample_ts as i64 - now_unix as i64;
    let secs = (i64::from(local_secs_of_day) + delta).rem_euclid(86_400) as u32;
    let hh = secs / 3600;
    let mm = (secs % 3600) / 60;
    format!("{hh:02}:{mm:02}")
}

fn nearest_sample(points: &[(u64, u8)], now: u64, span: u64, fraction: f64) -> Option<(u64, u8)> {
    let start = now.saturating_sub(span);
    let offset = (span as f64 * fraction.clamp(0.0, 1.0)).round() as u64;
    let sought = start.saturating_add(offset).min(now);
    points
        .iter()
        .copied()
        .filter(|&(at, _)| at >= start && at <= now)
        .min_by_key(|&(at, _)| at.abs_diff(sought))
}

unsafe extern "system" fn chart_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return 1;
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ChartState };
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    match msg {
        WM_CLOSE => {
            unsafe {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_NCDESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                (*ptr).hwnd = null_mut();
            }
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE {
                unsafe {
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let st = unsafe { &mut *ptr };
            if !st.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    TrackMouseEvent(&mut tme);
                }
                st.tracking_mouse = true;
            }
            let new_btn = if pt_in_rect(&st.rect_close, x, y) {
                ChartHover::Close
            } else if pt_in_rect(&st.rect_24h, x, y) {
                ChartHover::Range24h
            } else if pt_in_rect(&st.rect_7d, x, y) {
                ChartHover::Range7d
            } else {
                ChartHover::None
            };
            let new_hx = pt_in_rect(&st.rect_plot, x, y).then_some(x);
            let cursor = if new_btn != ChartHover::None {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            unsafe {
                SetCursor(LoadCursorW(null_mut(), cursor));
            }
            if new_btn != st.hover_btn || new_hx != st.hover_x {
                st.hover_btn = new_btn;
                st.hover_x = new_hx;
                unsafe {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            let st = unsafe { &mut *ptr };
            st.tracking_mouse = false;
            if st.hover_btn != ChartHover::None || st.hover_x.is_some() {
                st.hover_btn = ChartHover::None;
                st.hover_x = None;
                unsafe {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let st = unsafe { &*ptr };
            let on_btn = pt_in_rect(&st.rect_close, x, y)
                || pt_in_rect(&st.rect_24h, x, y)
                || pt_in_rect(&st.rect_7d, x, y);
            if y < st.header_h && !on_btn {
                unsafe {
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let st = unsafe { &mut *ptr };
            if pt_in_rect(&st.rect_close, x, y) {
                unsafe {
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            if pt_in_rect(&st.rect_24h, x, y) && st.show_week {
                st.show_week = false;
                st.hover_x = None;
                unsafe {
                    InvalidateRect(hwnd, null(), 0);
                }
            } else if pt_in_rect(&st.rect_7d, x, y) && !st.show_week {
                st.show_week = true;
                st.hover_x = None;
                unsafe {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { zeroed() };
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut rc: RECT = unsafe { zeroed() };
            unsafe {
                GetClientRect(hwnd, &mut rc);
            }
            let w = (rc.right - rc.left).max(1);
            let h = (rc.bottom - rc.top).max(1);
            let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
            let scale = dpi as f32 / 96.0;
            let s = |v: i32| ((v as f32) * scale).round() as i32;
            let st = unsafe { &mut *ptr };
            let theme = surface_theme(st.config.theme, st.config.accent);
            if let Some(mut surface) = PopupSurface::new(hdc, w, h) {
                let mut canvas = surface.canvas();
                let local_secs = current_local_secs_of_day();
                unsafe {
                    SetBkMode(canvas.hdc(), TRANSPARENT as i32);
                }
                paint_chart_window(&mut canvas, w, h, &s, &theme, st, local_secs);
                unsafe {
                    BitBlt(hdc, 0, 0, w, h, canvas.hdc(), 0, 0, SRCCOPY);
                }
            }
            unsafe {
                EndPaint(hwnd, &ps);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn paint_chart_window<S: Fn(i32) -> i32>(
    canvas: &mut crate::popup::canvas::PopupCanvas<'_>,
    w: i32,
    h: i32,
    s: &S,
    theme: &ThemeColors,
    state: &mut ChartState,
    local_secs_of_day: u32,
) {
    let s_tr = tr();
    let ui_font = state.config.ui_font.as_str();
    let bg_rc = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    canvas.fill_rect(&bg_rc, theme.bg);
    canvas.draw_round_box(
        &RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        },
        s(8) as f32,
        theme.bg,
        Some(theme.card_border),
    );

    let header_h = s(48);
    state.header_h = header_h;
    canvas.fill_rect(
        &RECT {
            left: 1,
            top: header_h - 1,
            right: w - 1,
            bottom: header_h,
        },
        theme.divider,
    );

    let font_title = create_ui_font(ui_font, s(15), FW_SEMIBOLD as i32);
    let font_sub = create_ui_font(ui_font, s(12), FW_NORMAL as i32);
    let font_small = create_ui_font(ui_font, s(11), FW_NORMAL as i32);
    let font_stat = create_ui_font(ui_font, s(13), FW_SEMIBOLD as i32);
    let old_font = unsafe { SelectObject(canvas.hdc(), font_title) };

    // Header buttons: [24h] [7d] [×]
    let close_sz = s(28);
    let close_rc = RECT {
        left: w - s(14) - close_sz,
        top: (header_h - close_sz) / 2,
        right: w - s(14),
        bottom: (header_h + close_sz) / 2,
    };
    let pill_h = s(24);
    let pill_w = s(42);
    let r7_rc = RECT {
        left: close_rc.left - s(10) - pill_w,
        top: (header_h - pill_h) / 2,
        right: close_rc.left - s(10),
        bottom: (header_h + pill_h) / 2,
    };
    let r24_rc = RECT {
        left: r7_rc.left - s(4) - pill_w,
        top: (header_h - pill_h) / 2,
        right: r7_rc.left - s(4),
        bottom: (header_h + pill_h) / 2,
    };
    state.rect_close = close_rc;
    state.rect_7d = r7_rc;
    state.rect_24h = r24_rc;

    if state.hover_btn == ChartHover::Close {
        canvas.fill_round_rect(&close_rc, s(6) as f32, theme.card_hover);
    }
    let close_col = if state.hover_btn == ChartHover::Close {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    draw_chrome_icon(
        canvas,
        (close_rc.left + close_rc.right) as f32 * 0.5,
        (close_rc.top + close_rc.bottom) as f32 * 0.5,
        s(100) as f32 / 100.0,
        ChromeIcon::Close,
        close_col,
    );

    unsafe {
        SelectObject(canvas.hdc(), font_small);
        draw_pill_btn(
            canvas,
            &r24_rc,
            "24h",
            !state.show_week,
            if state.hover_btn == ChartHover::Range24h {
                1.0
            } else {
                0.0
            },
            theme,
            s,
        );
        draw_pill_btn(
            canvas,
            &r7_rc,
            "7d",
            state.show_week,
            if state.hover_btn == ChartHover::Range7d {
                1.0
            } else {
                0.0
            },
            theme,
            s,
        );
    }

    let (line_color, title_text, meta_text) = match state.device.as_ref() {
        Some(dev) => {
            let pct_str = dev
                .percent
                .map(|p| {
                    if dev.is_charging() {
                        format!("{} +", format_percent(p))
                    } else {
                        format_percent(p)
                    }
                })
                .unwrap_or_else(|| "—".to_owned());
            let col = if dev.is_charging() {
                if theme.light {
                    rgb(2, 132, 199)
                } else {
                    rgb(56, 189, 248)
                }
            } else {
                theme.meter_color(
                    dev.percent,
                    dev.status,
                    state.config.color_red_pct,
                    state.config.color_yellow_pct,
                )
            };
            (
                col,
                dev.name.clone(),
                format!("{} · {}", connection_label(dev.connection), pct_str),
            )
        }
        None => (
            theme.accent,
            "BatTray".to_owned(),
            String::from(s_tr.chart_no_data),
        ),
    };

    unsafe {
        SelectObject(canvas.hdc(), font_title);
        let mut title_rc = RECT {
            left: s(18),
            top: s(4),
            right: r24_rc.left - s(10),
            bottom: s(26),
        };
        draw_text(
            canvas.hdc(),
            &title_text,
            &mut title_rc,
            theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        SelectObject(canvas.hdc(), font_small);
        let mut meta_rc = RECT {
            left: s(18),
            top: s(25),
            right: r24_rc.left - s(10),
            bottom: s(43),
        };
        draw_text(
            canvas.hdc(),
            &meta_text,
            &mut meta_rc,
            line_color,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    // Plot geometry
    let plot_rc = RECT {
        left: s(48),
        top: header_h + s(18),
        right: w - s(20),
        bottom: h - s(108),
    };
    state.rect_plot = plot_rc;
    let x0 = plot_rc.left as f32;
    let x1 = plot_rc.right as f32;
    let y0 = plot_rc.top as f32;
    let y1 = plot_rc.bottom as f32;
    let cw = (x1 - x0).max(10.0);
    let ch = (y1 - y0).max(10.0);

    // Horizontal Y-axis gridlines at 100%, 75%, 50%, 25%, 0%.
    unsafe {
        SelectObject(canvas.hdc(), font_small);
    }
    for pct in [100u8, 75, 50, 25, 0] {
        let gy = y1 - (f32::from(pct) / 100.0) * ch;
        canvas.draw_line(x0, gy, x1, gy, 1.0, theme.divider);
        let lbl = format_percent_for(crate::i18n::lang(), pct);
        let mut y_rc = RECT {
            left: s(4),
            top: (gy as i32) - s(8),
            right: plot_rc.left - s(8),
            bottom: (gy as i32) + s(8),
        };
        unsafe {
            draw_text(
                canvas.hdc(),
                &lbl,
                &mut y_rc,
                theme.text_muted,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }

    let now = state.stats.sampled_at_unix;
    let span = if state.show_week {
        SEVEN_DAYS_SECS
    } else {
        ONE_DAY_SECS
    };
    let start = now.saturating_sub(span);

    // Vertical charge-event markers inside active window.
    let charge_col = if theme.light {
        rgb(2, 132, 199)
    } else {
        rgb(56, 189, 248)
    };
    let marker_line = blend_color(theme.bg, charge_col, 0.35);
    if now > 0 {
        for &ev_ts in &state.stats.charge_events_7d {
            if ev_ts < start || ev_ts > now {
                continue;
            }
            let mx = x0 + ((ev_ts - start) as f64 / span.max(1) as f64 * f64::from(cw)) as f32;
            canvas.draw_line(mx, y0, mx, y1, 1.0, marker_line);
            canvas.fill_circle(mx, y0, (s(3) as f32).max(2.5), charge_col);
        }
    }

    let points: &[(u64, u8)] = if state.show_week {
        if !state.stats.samples_7d_detail.is_empty() {
            &state.stats.samples_7d_detail
        } else {
            &state.stats.samples_7d
        }
    } else if !state.stats.samples_24h_detail.is_empty() {
        &state.stats.samples_24h_detail
    } else {
        &state.stats.samples_24h
    };

    if points.len() < 2 {
        if let Some(&(at, val)) = points.first()
            && now > 0
        {
            let elapsed = at.saturating_sub(start).min(span);
            let px = x0 + (elapsed as f64 / span.max(1) as f64 * f64::from(cw)) as f32;
            let py = y1 - (f32::from(val.min(100)) / 100.0) * ch;
            canvas.fill_circle(px, py, (s(4) as f32).max(3.5), line_color);
        }
        unsafe {
            SelectObject(canvas.hdc(), font_sub);
            let mut empty_rc = plot_rc;
            draw_text(
                canvas.hdc(),
                s_tr.chart_no_data,
                &mut empty_rc,
                theme.text_muted,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
    } else {
        let coords: Vec<(f32, f32)> = points
            .iter()
            .map(|&(at, val)| {
                let elapsed = at.saturating_sub(start).min(span);
                let px = x0 + (elapsed as f64 / span.max(1) as f64 * f64::from(cw)) as f32;
                let py = y1 - (f32::from(val.min(100)) / 100.0) * ch;
                (px, py)
            })
            .collect();
        canvas.fill_area_under_polyline(&coords, y1, line_color, 0.14);
        canvas.draw_polyline(&coords, (s(2) as f32).max(2.0), line_color);

        if let Some(mx) = state.hover_x
            && now > 0
            && let Some((sample_ts, pct)) = nearest_sample(
                points,
                now,
                span,
                f64::from(mx - plot_rc.left) / f64::from(cw),
            )
        {
            let elapsed = sample_ts.saturating_sub(start).min(span);
            let px = x0 + (elapsed as f64 / span.max(1) as f64 * f64::from(cw)) as f32;
            let py = y1 - (f32::from(pct.min(100)) / 100.0) * ch;
            canvas.draw_line(px, y0, px, y1, 1.0, theme.text_muted);
            canvas.fill_circle(px, py, (s(4) as f32).max(3.5), line_color);

            let age_mins = (now.saturating_sub(sample_ts) / 60).min(u32::MAX as u64) as u32;
            let tip = format!(
                "{} · {} · {}",
                format_percent(pct),
                format_local_hhmm(sample_ts, now, local_secs_of_day),
                format_duration_short(age_mins)
            );
            let tip_w = s(156);
            let tip_h = s(24);
            let tip_left = ((px as i32) - tip_w / 2)
                .clamp(plot_rc.left, (plot_rc.right - tip_w).max(plot_rc.left));
            let tip_top = (plot_rc.top - s(14)).max(header_h + s(2));
            let tip_rc = RECT {
                left: tip_left,
                top: tip_top,
                right: tip_left + tip_w,
                bottom: tip_top + tip_h,
            };
            canvas.draw_round_box(
                &tip_rc,
                s(6) as f32,
                theme.card_hover,
                Some(theme.card_border),
            );
            unsafe {
                SelectObject(canvas.hdc(), font_small);
                let mut text_rc = tip_rc;
                draw_text(
                    canvas.hdc(),
                    &tip,
                    &mut text_rc,
                    theme.text_primary,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
        }
    }

    // X-axis tick labels.
    unsafe {
        SelectObject(canvas.hdc(), font_small);
    }
    let x_labels: &[(&str, f32)] = if state.show_week {
        &[
            ("-6d", 1.0 / 7.0),
            ("-5d", 2.0 / 7.0),
            ("-4d", 3.0 / 7.0),
            ("-3d", 4.0 / 7.0),
            ("-2d", 5.0 / 7.0),
            ("-1d", 6.0 / 7.0),
            (s_tr.chart_now, 1.0),
        ]
    } else {
        &[
            ("-24h", 0.0),
            ("-18h", 0.25),
            ("-12h", 0.5),
            ("-6h", 0.75),
            (s_tr.chart_now, 1.0),
        ]
    };
    for &(label, frac) in x_labels {
        let tx = (x0 + frac * cw) as i32;
        let tw = s(42);
        let left = if frac >= 0.99 {
            tx - tw
        } else if frac <= 0.01 {
            tx
        } else {
            tx - tw / 2
        };
        let flags = if frac >= 0.99 {
            DT_RIGHT
        } else if frac <= 0.01 {
            DT_LEFT
        } else {
            DT_CENTER
        };
        let mut lrc = RECT {
            left,
            top: plot_rc.bottom + s(5),
            right: left + tw,
            bottom: plot_rc.bottom + s(21),
        };
        unsafe {
            draw_text(
                canvas.hdc(),
                label,
                &mut lrc,
                theme.text_muted,
                flags | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }

    // Bottom 4-column telemetry summary strip.
    let strip_top = h - s(76);
    let strip_bottom = h - s(14);
    let pad = s(16);
    let gap = s(8);
    let col_w = ((w - 2 * pad - 3 * gap) / 4).max(60);

    let daily_val = match (state.stats.daily_drain_pct, state.stats.full_charge_hours) {
        (Some(d), Some(fh)) => format!(
            "~{:.0}%{} · ~{:.0}{}",
            d.min(999.0),
            s_tr.daily_avg_suffix,
            fh.round().clamp(1.0, 999.0),
            s_tr.full_charge_life_unit
        ),
        (Some(d), None) => format!("~{:.0}%{}", d.min(999.0), s_tr.daily_avg_suffix),
        _ => "—".to_owned(),
    };

    let (drain_val, drain_col) = if let Some((recent, _base)) = state.stats.abnormal_drain {
        let col = if theme.light {
            rgb(220, 38, 38)
        } else {
            rgb(239, 68, 68)
        };
        (format!("{recent:.1}{}", s_tr.rate_per_hour_suffix), col)
    } else if let (Some(init), Some(cur)) = (
        state.stats.initial_drain_pct_per_hour,
        state.stats.current_drain_pct_per_hour,
    ) {
        (
            format!("{init:.1}→{cur:.1}{}", s_tr.rate_per_hour_suffix),
            theme.text_primary,
        )
    } else if let Some(recent) = state.stats.recent_drain_pct_per_hour {
        (
            format!("{recent:.1}{}", s_tr.rate_per_hour_suffix),
            theme.text_primary,
        )
    } else {
        ("—".to_owned(), theme.text_primary)
    };

    let charges_val = if let Some(days) = state.stats.avg_charge_days {
        format!(
            "{} · {}{:.1}{}",
            state.stats.weekly_charges, s_tr.avg_charge_prefix, days, s_tr.avg_charge_suffix
        )
    } else {
        state.stats.weekly_charges.to_string()
    };

    let (health_val, health_col) = match state
        .stats
        .health_trend
        .unwrap_or(BatteryHealthTrend::Calibrating)
    {
        BatteryHealthTrend::Calibrating => (s_tr.health_calibrating.to_owned(), theme.text_muted),
        BatteryHealthTrend::Healthy(d) => {
            let col = if theme.light {
                rgb(22, 163, 74)
            } else {
                rgb(34, 197, 94)
            };
            let txt = if d > 0 {
                format!("{} (+{d}%)", s_tr.health_good)
            } else {
                s_tr.health_good.to_owned()
            };
            (txt, col)
        }
        BatteryHealthTrend::ModerateWear(d) => {
            let col = if theme.light {
                rgb(202, 138, 4)
            } else {
                rgb(234, 179, 8)
            };
            (format!("{} (+{d}%)", s_tr.health_moderate), col)
        }
        BatteryHealthTrend::HighWear(d) => {
            let col = if theme.light {
                rgb(220, 38, 38)
            } else {
                rgb(239, 68, 68)
            };
            (format!("{} (+{d}%)", s_tr.health_wear), col)
        }
    };

    let cards = [
        (s_tr.chart_daily_label, daily_val, theme.text_primary),
        (s_tr.chart_drain_rate_label, drain_val, drain_col),
        (s_tr.charges_7d_label, charges_val, theme.text_primary),
        (s_tr.health_label, health_val, health_col),
    ];
    for (i, (label, val, val_col)) in cards.iter().enumerate() {
        let left = pad + (i as i32) * (col_w + gap);
        let crc = RECT {
            left,
            top: strip_top,
            right: left + col_w,
            bottom: strip_bottom,
        };
        canvas.draw_round_box(&crc, s(6) as f32, theme.card_bg, Some(theme.card_border));
        unsafe {
            SelectObject(canvas.hdc(), font_small);
            let mut lrc = RECT {
                left: crc.left + s(10),
                top: crc.top + s(8),
                right: crc.right - s(10),
                bottom: crc.top + s(26),
            };
            draw_text(
                canvas.hdc(),
                label,
                &mut lrc,
                theme.text_muted,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(canvas.hdc(), font_stat);
            let mut vrc = RECT {
                left: crc.left + s(10),
                top: crc.top + s(28),
                right: crc.right - s(10),
                bottom: crc.bottom - s(8),
            };
            draw_text(
                canvas.hdc(),
                val,
                &mut vrc,
                *val_col,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
    }

    unsafe {
        SelectObject(canvas.hdc(), old_font);
        DeleteObject(font_title);
        DeleteObject(font_sub);
        DeleteObject(font_small);
        DeleteObject(font_stat);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChargeStatus, ConnectionType, DeviceKind};
    use std::time::Instant;
    use windows_sys::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC};

    #[test]
    fn local_hhmm_wraps_across_midnight_and_days() {
        let now = 1_000_000u64;
        // Local time is 00:30:00 (1800s); 1 hour earlier must wrap to 23:30.
        assert_eq!(format_local_hhmm(now - 3600, now, 1800), "23:30");
        // 25 hours earlier wraps to 23:30 previous day.
        assert_eq!(format_local_hhmm(now - 25 * 3600, now, 1800), "23:30");
        // Exact now renders 00:30.
        assert_eq!(format_local_hhmm(now, now, 1800), "00:30");
    }

    #[test]
    fn nearest_sample_picks_closest_timestamp_in_window() {
        let now = 10_000u64;
        let pts = [(2000, 90), (5000, 75), (8000, 50), (9500, 40)];
        assert_eq!(nearest_sample(&pts, now, 8000, 0.0), Some((2000, 90)));
        assert_eq!(nearest_sample(&pts, now, 8000, 0.4), Some((5000, 75)));
        assert_eq!(nearest_sample(&pts, now, 8000, 1.0), Some((9500, 40)));
        assert_eq!(nearest_sample(&[(100, 99)], now, 1000, 0.5), None);
    }

    #[test]
    fn headless_paint_renders_empty_and_dense_7d_24h_charts_without_panicking() {
        let now = 1_700_000_000u64;
        let dev = DeviceBattery {
            id: "razer:00c1".into(),
            name: "Viper V3 Pro".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: Some(64),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            history_points: vec![],
            battery_parts: None,
            last_seen: Instant::now(),
        };
        let theme = surface_theme(
            crate::config::ThemePref::Dark,
            crate::config::AccentPref::Cyan,
        );
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        assert!(!dc.is_null());
        let mut canvas = crate::popup::canvas::PopupCanvas::headless(dc);

        // Empty history.
        let mut st = ChartState {
            device: Some(dev.clone()),
            ..Default::default()
        };
        paint_chart_window(&mut canvas, 640, 380, &|n| n, &theme, &mut st, 43_200);

        // Dense 7d & 24h with charge markers, abnormal drain, and hover tooltip.
        st.stats = DeviceStats {
            sampled_at_unix: now,
            samples_7d_detail: (0..100)
                .map(|i| (now - (99 - i) * 3600, (100 - (i % 60)) as u8))
                .collect(),
            samples_24h_detail: (0..24)
                .map(|i| (now - (23 - i) * 3600, (90 - i * 2) as u8))
                .collect(),
            charge_events_7d: vec![now - 3 * 86_400, now - 86_400],
            weekly_charges: 2,
            avg_charge_days: Some(3.0),
            daily_drain_pct: Some(24.0),
            full_charge_hours: Some(100.0),
            health_trend: Some(BatteryHealthTrend::Healthy(4)),
            initial_drain_pct_per_hour: Some(1.2),
            current_drain_pct_per_hour: Some(1.3),
            recent_drain_pct_per_hour: Some(5.0),
            abnormal_drain: Some((5.0, 1.2)),
            ..Default::default()
        };
        st.hover_x = Some(300);
        st.show_week = true;
        paint_chart_window(&mut canvas, 640, 380, &|n| n, &theme, &mut st, 43_200);
        st.show_week = false;
        paint_chart_window(&mut canvas, 640, 380, &|n| n, &theme, &mut st, 43_200);

        unsafe {
            DeleteDC(dc);
        }
    }
}
