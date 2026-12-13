use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    Arc, BeginPaint, BitBlt, CLEARTYPE_QUALITY, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateFontW, CreatePen, CreateSolidBrush, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FW_BOLD,
    FW_NORMAL, FW_SEMIBOLD, FillRect, GetMonitorInfoW, HDC, InvalidateRect, LineTo,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MoveToEx, PAINTSTRUCT, PS_SOLID,
    RoundRect, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, GWLP_USERDATA, GetCursorPos,
    GetWindowLongPtrW, IDC_ARROW, IDC_HAND, LoadCursorW, MoveWindow, PostMessageW, RegisterClassW,
    SW_HIDE, SW_SHOW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, WA_INACTIVE,
    WM_ACTIVATE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WNDCLASSW,
    WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const VK_ESCAPE: usize = 0x1B;

use crate::config::is_apps_light_theme;
use crate::i18n::{device_kind_label, format_eta, format_percent, tr};
use crate::icon::{battery_bar_rgb, kind_accent_rgb};
use crate::model::{ChargeStatus, DeviceBattery, DeviceKind};

pub const WM_APP_POPUP_REFRESH: u32 = 0x8000 + 20;
pub const WM_APP_POPUP_TOGGLE_BAR: u32 = 0x8000 + 21;
pub const WM_APP_POPUP_PIN_DEVICE: u32 = 0x8000 + 22;

const POPUP_CLASS_NAME: &str = "BatTrayPopupWndClass";

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct ThemeColors {
    light: bool,
    bg: COLORREF,
    card_bg: COLORREF,
    card_hover: COLORREF,
    card_pinned_border: COLORREF,
    card_border: COLORREF,
    text_primary: COLORREF,
    text_secondary: COLORREF,
    text_muted: COLORREF,
    track_bg: COLORREF,
    divider: COLORREF,
    btn_hover: COLORREF,
    accent: COLORREF,
}

impl ThemeColors {
    fn current() -> Self {
        if is_apps_light_theme() {
            Self {
                light: true,
                bg: rgb(247, 247, 250),
                card_bg: rgb(255, 255, 255),
                card_hover: rgb(240, 243, 249),
                card_pinned_border: rgb(59, 130, 246),
                card_border: rgb(228, 228, 234),
                text_primary: rgb(24, 24, 27),
                text_secondary: rgb(82, 82, 91),
                text_muted: rgb(113, 113, 122),
                track_bg: rgb(228, 228, 234),
                divider: rgb(228, 228, 234),
                btn_hover: rgb(232, 235, 242),
                accent: rgb(37, 99, 235),
            }
        } else {
            Self {
                light: false,
                bg: rgb(28, 28, 33),
                card_bg: rgb(38, 38, 45),
                card_hover: rgb(47, 47, 56),
                card_pinned_border: rgb(56, 189, 248),
                card_border: rgb(56, 56, 66),
                text_primary: rgb(244, 244, 247),
                text_secondary: rgb(161, 161, 175),
                text_muted: rgb(120, 120, 134),
                track_bg: rgb(62, 62, 74),
                divider: rgb(50, 50, 60),
                btn_hover: rgb(58, 58, 70),
                accent: rgb(56, 189, 248),
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    None,
    RefreshBtn,
    MultiToggle,
    Card(usize),
}

struct PopupState {
    owner_hwnd: HWND,
    devices: Vec<DeviceBattery>,
    pinned_id: Option<String>,
    show_taskbar_bar: bool,
    last_updated: String,
    visible: bool,
    last_hidden_at: Instant,
    hover: HoverTarget,
    refresh_rect: RECT,
    bar_toggle_rect: RECT,
    card_rects: Vec<RECT>,
    clicked_pin_index: Option<usize>,
}

pub struct PopupWindow {
    pub hwnd: HWND,
    state: Box<PopupState>,
}

impl PopupWindow {
    pub fn new(owner_hwnd: HWND) -> Option<Self> {
        unsafe {
            let hinst = GetModuleHandleW(null());
            let class_w = to_wide(POPUP_CLASS_NAME);
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(popup_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_w.as_ptr(),
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_w.as_ptr(),
                to_wide("BatTray").as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                320,
                220,
                owner_hwnd,
                null_mut(),
                hinst,
                null_mut(),
            );
            if hwnd.is_null() {
                return None;
            }

            let mut state = Box::new(PopupState {
                owner_hwnd,
                devices: Vec::new(),
                pinned_id: None,
                show_taskbar_bar: true,
                last_updated: String::from("--:--:--"),
                visible: false,
                last_hidden_at: Instant::now() - Duration::from_secs(10),
                hover: HoverTarget::None,
                refresh_rect: zeroed(),
                bar_toggle_rect: zeroed(),
                card_rects: Vec::new(),
                clicked_pin_index: None,
            });

            let ptr = &mut *state as *mut PopupState as isize;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr);
            apply_dwm_style(hwnd, !is_apps_light_theme());

            Some(Self { hwnd, state })
        }
    }

    pub fn update_data(
        &mut self,
        devices: &[DeviceBattery],
        pinned_id: Option<&str>,
        show_taskbar_bar: bool,
        last_updated: &str,
    ) {
        self.state.devices = devices.to_vec();
        self.state.pinned_id = pinned_id.map(|s| s.to_string());
        self.state.show_taskbar_bar = show_taskbar_bar;
        self.state.last_updated = last_updated.to_string();

        if self.state.visible {
            self.reposition_near_tray(false);
            unsafe {
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }

    pub fn take_clicked_pin_device_id(&mut self) -> Option<String> {
        let idx = self.state.clicked_pin_index.take()?;
        self.state.devices.get(idx).map(|d| d.id.clone())
    }

    pub fn toggle(&mut self) {
        if self.state.visible {
            self.hide();
            return;
        }
        // Prevent reopen bounce when user clicks tray icon while popup was just deactivated
        if self.state.last_hidden_at.elapsed() < Duration::from_millis(240) {
            return;
        }
        self.show();
    }

    pub fn show(&mut self) {
        self.state.hover = HoverTarget::None;
        apply_dwm_style(self.hwnd, !is_apps_light_theme());
        self.reposition_near_tray(true);
        self.state.visible = true;
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    pub fn hide(&mut self) {
        self.state.visible = false;
        self.state.last_hidden_at = Instant::now();
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn compute_size(&self, dpi: u32) -> (i32, i32) {
        let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
        let width = s(332);
        let header_h = s(48);
        let footer_h = s(42);
        let pad_v = s(12);
        let card_h = s(74);
        let gap = s(8);
        let count = self.state.devices.len();
        let body_h = if count == 0 {
            s(84)
        } else {
            (count as i32) * card_h + ((count as i32 - 1).max(0)) * gap
        };
        let total_h = (header_h + pad_v + body_h + pad_v + footer_h).min(s(720));
        (width, total_h)
    }

    fn reposition_near_tray(&self, use_cursor: bool) {
        unsafe {
            let dpi = GetDpiForWindow(self.hwnd).max(96);
            let (w, h) = self.compute_size(dpi);
            let margin = ((12.0 * dpi as f32) / 96.0).round() as i32;

            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);

            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(hmon, &mut mi);
            let wa = mi.rcWork;

            let x = if use_cursor {
                (pt.x - w / 2).clamp(wa.left + margin, wa.right - w - margin)
            } else {
                wa.right - w - margin
            };
            let y = (wa.bottom - h - margin).max(wa.top + margin);

            MoveWindow(self.hwnd, x, y, w, h, 1);
        }
    }
}

fn apply_dwm_style(hwnd: HWND, dark: bool) {
    unsafe {
        let corner: i32 = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32) as *const _,
            size_of::<i32>() as u32,
        );
        let dark_val: i32 = if dark { 1 } else { 0 };
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark_val as *const i32) as *const _,
            size_of::<i32>() as u32,
        );
        let border_col: u32 = if dark {
            rgb(62, 62, 74)
        } else {
            rgb(212, 212, 220)
        };
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&border_col as *const u32) as *const _,
            size_of::<u32>() as u32,
        );
    }
}

fn pt_in_rect(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PopupState };
    if state_ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *state_ptr };

    match msg {
        WM_ERASEBKGND => 1,
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) == WA_INACTIVE as usize {
                state.visible = false;
                state.last_hidden_at = Instant::now();
                unsafe {
                    ShowWindow(hwnd, SW_HIDE);
                }
            }
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE {
                state.visible = false;
                state.last_hidden_at = Instant::now();
                unsafe {
                    ShowWindow(hwnd, SW_HIDE);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let new_hover = hit_test(state, x, y);
            unsafe {
                let cursor = if new_hover != HoverTarget::None {
                    IDC_HAND
                } else {
                    IDC_ARROW
                };
                SetCursor(LoadCursorW(null_mut(), cursor));
            }
            if new_hover != state.hover {
                state.hover = new_hover;
                unsafe {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            match hit_test(state, x, y) {
                HoverTarget::RefreshBtn => unsafe {
                    PostMessageW(state.owner_hwnd, WM_APP_POPUP_REFRESH, 0, 0);
                },
                HoverTarget::MultiToggle => unsafe {
                    PostMessageW(state.owner_hwnd, WM_APP_POPUP_TOGGLE_BAR, 0, 0);
                },
                HoverTarget::Card(idx) => {
                    state.clicked_pin_index = Some(idx);
                    unsafe {
                        PostMessageW(state.owner_hwnd, WM_APP_POPUP_PIN_DEVICE, idx, 0);
                    }
                }
                HoverTarget::None => {}
            }
            0
        }
        WM_PAINT => {
            unsafe {
                paint_popup(hwnd, state);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn hit_test(state: &PopupState, x: i32, y: i32) -> HoverTarget {
    if pt_in_rect(&state.refresh_rect, x, y) {
        return HoverTarget::RefreshBtn;
    }
    if pt_in_rect(&state.bar_toggle_rect, x, y) {
        return HoverTarget::MultiToggle;
    }
    for (i, r) in state.card_rects.iter().enumerate() {
        if pt_in_rect(r, x, y) {
            return HoverTarget::Card(i);
        }
    }
    HoverTarget::None
}

unsafe fn create_ui_font(height_px: i32, weight: i32) -> *mut std::ffi::c_void {
    let face = to_wide("Segoe UI");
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
            1, // DEFAULT_CHARSET
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            face.as_ptr(),
        )
    }
}

unsafe fn draw_text(hdc: HDC, text: &str, rect: &mut RECT, color: COLORREF, flags: u32) {
    let w = to_wide(text);
    unsafe {
        SetTextColor(hdc, color);
        DrawTextW(
            hdc,
            w.as_ptr(),
            (w.len() - 1) as i32,
            rect,
            flags | DT_NOPREFIX,
        );
    }
}

unsafe fn draw_round_box(
    hdc: HDC,
    r: &RECT,
    radius: i32,
    fill: COLORREF,
    border: Option<COLORREF>,
) {
    unsafe {
        let brush = CreateSolidBrush(fill);
        let pen = match border {
            Some(bc) => CreatePen(PS_SOLID, 1, bc),
            None => CreatePen(PS_SOLID, 1, fill),
        };
        let old_b = SelectObject(hdc, brush);
        let old_p = SelectObject(hdc, pen);
        RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        DeleteObject(brush);
        DeleteObject(pen);
    }
}

unsafe fn draw_device_glyph(
    hdc: HDC,
    cx: i32,
    cy: i32,
    s: impl Fn(i32) -> i32,
    kind: DeviceKind,
    color: COLORREF,
) {
    unsafe {
        let pen = CreatePen(PS_SOLID, s(2).max(1), color);
        let null_brush = windows_sys::Win32::Graphics::Gdi::GetStockObject(
            windows_sys::Win32::Graphics::Gdi::HOLLOW_BRUSH,
        );
        let old_p = SelectObject(hdc, pen);
        let old_b = SelectObject(hdc, null_brush);

        match kind {
            DeviceKind::Mouse => {
                // Sleek rounded mouse body + scroll wheel
                RoundRect(
                    hdc,
                    cx - s(6),
                    cy - s(9),
                    cx + s(6),
                    cy + s(9),
                    s(10),
                    s(10),
                );
                MoveToEx(hdc, cx, cy - s(6), null_mut());
                LineTo(hdc, cx, cy - s(2));
            }
            DeviceKind::Headset => {
                // Headband arc + left/right earcups
                Arc(
                    hdc,
                    cx - s(8),
                    cy - s(8),
                    cx + s(8),
                    cy + s(6),
                    cx + s(8),
                    cy - s(1),
                    cx - s(8),
                    cy - s(1),
                );
                let fill = CreateSolidBrush(color);
                SelectObject(hdc, fill);
                RoundRect(hdc, cx - s(9), cy - s(1), cx - s(5), cy + s(7), s(3), s(3));
                RoundRect(hdc, cx + s(5), cy - s(1), cx + s(9), cy + s(7), s(3), s(3));
                SelectObject(hdc, null_brush);
                DeleteObject(fill);
            }
            DeviceKind::Gamepad => {
                // Gamepad body + D-pad & action dots
                RoundRect(hdc, cx - s(9), cy - s(5), cx + s(9), cy + s(6), s(8), s(8));
                MoveToEx(hdc, cx - s(6), cy, null_mut());
                LineTo(hdc, cx - s(2), cy);
                MoveToEx(hdc, cx - s(4), cy - s(2), null_mut());
                LineTo(hdc, cx - s(4), cy + s(2));
                let fill = CreateSolidBrush(color);
                SelectObject(hdc, fill);
                Ellipse(hdc, cx + s(2), cy - s(2), cx + s(5), cy + s(1));
                Ellipse(hdc, cx + s(4), cy + s(1), cx + s(7), cy + s(4));
                SelectObject(hdc, null_brush);
                DeleteObject(fill);
            }
            DeviceKind::Keyboard => {
                RoundRect(hdc, cx - s(9), cy - s(5), cx + s(9), cy + s(5), s(3), s(3));
                MoveToEx(hdc, cx - s(6), cy - s(1), null_mut());
                LineTo(hdc, cx + s(6), cy - s(1));
                MoveToEx(hdc, cx - s(4), cy + s(2), null_mut());
                LineTo(hdc, cx + s(4), cy + s(2));
            }
            DeviceKind::Speaker => {
                RoundRect(hdc, cx - s(6), cy - s(8), cx + s(6), cy + s(8), s(3), s(3));
                Ellipse(hdc, cx - s(3), cy, cx + s(3), cy + s(6));
                Ellipse(hdc, cx - s(1), cy - s(5), cx + s(2), cy - s(2));
            }
            DeviceKind::Phone => {
                RoundRect(hdc, cx - s(5), cy - s(9), cx + s(5), cy + s(9), s(3), s(3));
                MoveToEx(hdc, cx - s(2), cy + s(6), null_mut());
                LineTo(hdc, cx + s(2), cy + s(6));
            }
            DeviceKind::Bluetooth => {
                // Crisp Bluetooth rune
                MoveToEx(hdc, cx - s(4), cy - s(4), null_mut());
                LineTo(hdc, cx + s(4), cy + s(4));
                LineTo(hdc, cx, cy + s(8));
                LineTo(hdc, cx, cy - s(8));
                LineTo(hdc, cx + s(4), cy - s(4));
                LineTo(hdc, cx - s(4), cy + s(4));
            }
        }

        SelectObject(hdc, old_p);
        SelectObject(hdc, old_b);
        DeleteObject(pen);
    }
}

unsafe fn paint_popup(hwnd: HWND, state: &mut PopupState) {
    unsafe {
        let mut ps: PAINTSTRUCT = zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);

        let mut rc: RECT = zeroed();
        windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w <= 0 || h <= 0 {
            EndPaint(hwnd, &ps);
            return;
        }

        let mem_dc = CreateCompatibleDC(hdc);
        let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, mem_bmp);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        let dpi = GetDpiForWindow(hwnd).max(96);
        let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;

        let theme = ThemeColors::current();

        // Fill window background
        let bg_brush = CreateSolidBrush(theme.bg);
        FillRect(mem_dc, &rc, bg_brush);
        DeleteObject(bg_brush);

        let font_title = create_ui_font(s(15), FW_SEMIBOLD as i32);
        let font_name = create_ui_font(s(14), FW_SEMIBOLD as i32);
        let font_pct = create_ui_font(s(18), FW_BOLD as i32);
        let font_sub = create_ui_font(s(12), FW_NORMAL as i32);
        let font_small = create_ui_font(s(11), FW_NORMAL as i32);
        let font_sym = create_ui_font(s(15), FW_SEMIBOLD as i32);

        // === HEADER ===
        let pad_x = s(14);
        let header_h = s(48);

        let old_font = SelectObject(mem_dc, font_title);
        let mut title_rc = RECT {
            left: pad_x,
            top: s(10),
            right: w - s(52),
            bottom: s(38),
        };
        let s_tr = tr();
        let header_title = if state.devices.is_empty() {
            s_tr.title.to_string()
        } else {
            let unit = if state.devices.len() == 1 {
                s_tr.device_singular
            } else {
                s_tr.device_plural
            };
            format!("{}  ·  {} {}", s_tr.title, state.devices.len(), unit)
        };
        draw_text(
            mem_dc,
            &header_title,
            &mut title_rc,
            theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        // Refresh button (top-right)
        let rbtn = RECT {
            left: w - pad_x - s(28),
            top: s(10),
            right: w - pad_x,
            bottom: s(38),
        };
        state.refresh_rect = rbtn;
        if state.hover == HoverTarget::RefreshBtn {
            draw_round_box(mem_dc, &rbtn, s(8), theme.btn_hover, None);
        }
        SelectObject(mem_dc, font_sym);
        let mut rbtn_txt = rbtn;
        draw_text(
            mem_dc,
            "↻",
            &mut rbtn_txt,
            theme.text_primary,
            windows_sys::Win32::Graphics::Gdi::DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Header divider
        let div_brush = CreateSolidBrush(theme.divider);
        let div_rc = RECT {
            left: pad_x,
            top: header_h - 1,
            right: w - pad_x,
            bottom: header_h,
        };
        FillRect(mem_dc, &div_rc, div_brush);

        // === DEVICE CARDS ===
        state.card_rects.clear();
        let mut y = header_h + s(12);
        let card_h = s(74);
        let gap = s(8);

        if state.devices.is_empty() {
            let empty_rc = RECT {
                left: pad_x,
                top: y,
                right: w - pad_x,
                bottom: y + s(78),
            };
            draw_round_box(
                mem_dc,
                &empty_rc,
                s(10),
                theme.card_bg,
                Some(theme.card_border),
            );
            SelectObject(mem_dc, font_sub);
            let mut msg_rc = empty_rc;
            draw_text(
                mem_dc,
                s_tr.no_devices,
                &mut msg_rc,
                theme.text_secondary,
                windows_sys::Win32::Graphics::Gdi::DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        } else {
            for (idx, dev) in state.devices.iter().enumerate() {
                let card_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + card_h,
                };
                state.card_rects.push(card_rc);

                let is_pinned = state.pinned_id.as_deref() == Some(dev.id.as_str());
                let is_hovered = state.hover == HoverTarget::Card(idx);
                let fill = if is_hovered {
                    theme.card_hover
                } else {
                    theme.card_bg
                };
                let border = if is_pinned {
                    theme.card_pinned_border
                } else {
                    theme.card_border
                };
                draw_round_box(mem_dc, &card_rc, s(10), fill, Some(border));

                // Left icon badge
                let icon_box = RECT {
                    left: card_rc.left + s(10),
                    top: card_rc.top + s(13),
                    right: card_rc.left + s(46),
                    bottom: card_rc.top + s(49),
                };
                let (kr, kg, kb) = kind_accent_rgb(dev.kind);
                let badge_bg = if theme.light {
                    rgb(
                        ((kr as u16 + 255 * 4) / 5) as u8,
                        ((kg as u16 + 255 * 4) / 5) as u8,
                        ((kb as u16 + 255 * 4) / 5) as u8,
                    )
                } else {
                    rgb(
                        ((kr as u16 + 38 * 4) / 5) as u8,
                        ((kg as u16 + 38 * 4) / 5) as u8,
                        ((kb as u16 + 38 * 4) / 5) as u8,
                    )
                };
                draw_round_box(mem_dc, &icon_box, s(8), badge_bg, None);
                draw_device_glyph(
                    mem_dc,
                    (icon_box.left + icon_box.right) / 2,
                    (icon_box.top + icon_box.bottom) / 2,
                    s,
                    dev.kind,
                    rgb(kr, kg, kb),
                );

                let (br, bg_c, bb) = battery_bar_rgb(dev.percent, dev.status);
                let bar_color = rgb(br, bg_c, bb);

                // Device name
                SelectObject(mem_dc, font_name);
                let mut name_rc = RECT {
                    left: icon_box.right + s(10),
                    top: card_rc.top + s(10),
                    right: card_rc.right - s(66),
                    bottom: card_rc.top + s(30),
                };
                draw_text(
                    mem_dc,
                    &dev.name,
                    &mut name_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Subtitle (connection + kind + charging/sleep/pinned status)
                let mut sub = format!(
                    "{} · {}",
                    dev.connection.label(),
                    device_kind_label(dev.kind)
                );
                match dev.status {
                    ChargeStatus::Charging => {
                        sub.push_str(" · ⚡ ");
                        sub.push_str(s_tr.charging);
                    }
                    ChargeStatus::Full => {
                        sub.push_str(" · ");
                        sub.push_str(s_tr.full);
                    }
                    ChargeStatus::Sleeping => {
                        sub.push_str(" · ");
                        sub.push_str(s_tr.sleeping);
                    }
                    ChargeStatus::Discharging => {
                        if let Some(mins) = dev.eta_minutes {
                            sub.push_str(" · ");
                            sub.push_str(&format_eta(mins));
                        }
                    }
                    _ => {}
                }
                if is_pinned {
                    sub.push_str(" · ★");
                }
                SelectObject(mem_dc, font_sub);
                let mut sub_rc = RECT {
                    left: icon_box.right + s(10),
                    top: card_rc.top + s(30),
                    right: card_rc.right - s(66),
                    bottom: card_rc.top + s(48),
                };
                draw_text(
                    mem_dc,
                    &sub,
                    &mut sub_rc,
                    theme.text_secondary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Right percentage text
                SelectObject(mem_dc, font_pct);
                let pct_str = match dev.percent {
                    Some(p) => format_percent(p),
                    None => "—".to_string(),
                };
                let mut pct_rc = RECT {
                    left: card_rc.right - s(66),
                    top: card_rc.top + s(12),
                    right: card_rc.right - s(12),
                    bottom: card_rc.top + s(42),
                };
                draw_text(
                    mem_dc,
                    &pct_str,
                    &mut pct_rc,
                    bar_color,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                );

                // Sleek horizontal battery progress bar
                let bar_rc = RECT {
                    left: card_rc.left + s(12),
                    top: card_rc.bottom - s(14),
                    right: card_rc.right - s(12),
                    bottom: card_rc.bottom - s(8),
                };
                draw_round_box(mem_dc, &bar_rc, s(6), theme.track_bg, None);
                if let Some(p) = dev.percent {
                    let full_w = bar_rc.right - bar_rc.left;
                    let fill_w = (((p as f32) / 100.0) * (full_w as f32)).round() as i32;
                    let fill_w = fill_w.clamp(s(6), full_w);
                    let fill_rc = RECT {
                        left: bar_rc.left,
                        top: bar_rc.top,
                        right: bar_rc.left + fill_w,
                        bottom: bar_rc.bottom,
                    };
                    draw_round_box(mem_dc, &fill_rc, s(6), bar_color, None);
                }

                y += card_h + gap;
            }
        }

        // === FOOTER ===
        let footer_top = h - s(42);
        let fdiv = RECT {
            left: pad_x,
            top: footer_top,
            right: w - pad_x,
            bottom: footer_top + 1,
        };
        FillRect(mem_dc, &fdiv, div_brush);
        DeleteObject(div_brush);

        SelectObject(mem_dc, font_small);
        let mut upd_rc = RECT {
            left: pad_x,
            top: footer_top + s(8),
            right: w / 2 + s(10),
            bottom: h - s(8),
        };
        let upd_txt = format!("{}: {}", s_tr.updated, state.last_updated);
        draw_text(
            mem_dc,
            &upd_txt,
            &mut upd_rc,
            theme.text_muted,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        // Quick toggle button for Expanded Taskbar Bar
        let mbtn = RECT {
            left: w - pad_x - s(136),
            top: footer_top + s(7),
            right: w - pad_x,
            bottom: h - s(7),
        };
        state.bar_toggle_rect = mbtn;
        if state.hover == HoverTarget::MultiToggle {
            draw_round_box(mem_dc, &mbtn, s(6), theme.btn_hover, None);
        }
        let toggle_txt = if state.show_taskbar_bar {
            s_tr.taskbar_bar_on
        } else {
            s_tr.taskbar_bar_off
        };
        let mut mtxt_rc = mbtn;
        draw_text(
            mem_dc,
            toggle_txt,
            &mut mtxt_rc,
            if state.show_taskbar_bar {
                theme.accent
            } else {
                theme.text_secondary
            },
            windows_sys::Win32::Graphics::Gdi::DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);

        SelectObject(mem_dc, old_font);
        DeleteObject(font_title);
        DeleteObject(font_name);
        DeleteObject(font_pct);
        DeleteObject(font_sub);
        DeleteObject(font_small);
        DeleteObject(font_sym);

        SelectObject(mem_dc, old_bmp);
        DeleteObject(mem_bmp);
        DeleteDC(mem_dc);

        EndPaint(hwnd, &ps);
    }
}
