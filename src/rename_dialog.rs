use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWMWCP_ROUNDSMALL, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FW_NORMAL,
    FW_SEMIBOLD, GetMonitorInfoW, HBRUSH, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, PAINTSTRUCT, SRCCOPY, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    ES_AUTOHSCROLL, GWLP_USERDATA, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, IDC_ARROW, IDC_HAND, LoadCursorW, PostQuitMessage,
    RegisterClassW, SPI_GETWORKAREA, SW_SHOW, SendMessageW, SetCursor, SetWindowLongPtrW,
    ShowWindow, SystemParametersInfoW, TranslateMessage, WM_CLOSE, WM_COMMAND, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETFONT, WNDCLASSW,
    WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};

use crate::config::{AccentPref, ThemePref, sanitize_alias};
use crate::popup::ThemeColors;
use crate::popup::canvas::PopupSurface;
use crate::popup::icons::{ChromeIcon, draw_chrome_icon};
use crate::to_wide;

const DIALOG_CLASS: &str = "BatTrayRenameDialogClass";
const ID_EDIT: i32 = 101;
const EM_SETSEL: u32 = 0x00B1;
const WM_CTLCOLOREDIT: u32 = 0x0133;
const WM_MOUSELEAVE: u32 = 0x02A3;
const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;
const EN_SETFOCUS: u32 = 0x0100;
const EN_KILLFOCUS: u32 = 0x0200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogHover {
    None,
    Close,
    Cancel,
    Ok,
}

struct DialogLayout {
    header_h: i32,
    close_rect: RECT,
    input_frame: RECT,
    cancel_rect: RECT,
    ok_rect: RECT,
    radius: f32,
    scale: f32,
}

impl DialogLayout {
    fn compute(dlg_w: i32, dlg_h: i32, dpi: u32, addon: bool) -> Self {
        let scale = dpi as f32 / 96.0;
        let s = |v: i32| ((v as f32) * scale).round() as i32;
        if addon {
            let close_rect = RECT {
                left: dlg_w - s(48),
                top: s(10),
                right: dlg_w - s(16),
                bottom: s(42),
            };
            let input_frame = RECT {
                left: s(16),
                top: s(52),
                right: dlg_w - s(16),
                bottom: s(86),
            };
            let btn_h = s(32);
            let btn_w = s(84);
            let btn_y = dlg_h - s(44);
            let ok_rect = RECT {
                left: dlg_w - s(16) - btn_w,
                top: btn_y,
                right: dlg_w - s(16),
                bottom: btn_y + btn_h,
            };
            let cancel_rect = RECT {
                left: ok_rect.left - s(8) - btn_w,
                top: btn_y,
                right: ok_rect.left - s(8),
                bottom: btn_y + btn_h,
            };
            return Self {
                header_h: s(46),
                close_rect,
                input_frame,
                cancel_rect,
                ok_rect,
                radius: (6.0 * scale).max(4.0),
                scale,
            };
        }
        let pad = s(16);
        let header_h = s(36);
        let close_sz = s(24);
        let close_rect = RECT {
            left: dlg_w - s(8) - close_sz,
            top: (header_h - close_sz) / 2,
            right: dlg_w - s(8),
            bottom: (header_h + close_sz) / 2,
        };
        let input_frame = RECT {
            left: pad,
            top: s(50),
            right: dlg_w - pad,
            bottom: s(82),
        };
        let btn_h = s(28);
        let btn_w = s(82);
        let btn_y = (dlg_h - s(14) - btn_h).max(input_frame.bottom + s(12));
        let ok_rect = RECT {
            left: dlg_w - pad - btn_w,
            top: btn_y,
            right: dlg_w - pad,
            bottom: btn_y + btn_h,
        };
        let cancel_rect = RECT {
            left: ok_rect.left - s(8) - btn_w,
            top: btn_y,
            right: ok_rect.left - s(8),
            bottom: btn_y + btn_h,
        };
        Self {
            header_h,
            close_rect,
            input_frame,
            cancel_rect,
            ok_rect,
            radius: (3.0 * scale).max(2.0),
            scale,
        }
    }
}

struct DialogState {
    edit_hwnd: HWND,
    edit_brush: HBRUSH,
    edit_bg: COLORREF,
    hfont_title: HFONT,
    hfont_ui: HFONT,
    colors: ThemeColors,
    title: String,
    ok_label: String,
    cancel_label: String,
    layout: DialogLayout,
    hover: DialogHover,
    tracking_mouse: bool,
    edit_focused: bool,
    done: bool,
    accepted: bool,
    result_text: String,
}

fn pt_in_rect(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn blend_color(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let t = t.clamp(0.0, 1.0);
    let mix = |c1: u32, c2: u32| -> u32 {
        (c1 as f32 + (c2 as f32 - c1 as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    let r = mix(a & 0xFF, b & 0xFF);
    let g = mix((a >> 8) & 0xFF, (b >> 8) & 0xFF);
    let bl = mix((a >> 16) & 0xFF, (b >> 16) & 0xFF);
    r | (g << 8) | (bl << 16)
}

unsafe fn draw_label(hdc: HDC, text: &str, r: &RECT, color: COLORREF, flags: u32) {
    let wide = to_wide(text);
    let len = (wide.len() - 1) as i32;
    let mut rc = *r;
    unsafe {
        SetTextColor(hdc, color);
        DrawTextW(hdc, wide.as_ptr(), len, &mut rc, flags | DT_NOPREFIX);
    }
}

unsafe fn paint_dialog(hwnd: HWND, state: &DialogState) {
    let mut ps: PAINTSTRUCT = unsafe { zeroed() };
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    if hdc.is_null() {
        return;
    }
    let mut client: RECT = unsafe { zeroed() };
    unsafe { GetClientRect(hwnd, &mut client) };
    let w = (client.right - client.left).max(1);
    let h = (client.bottom - client.top).max(1);

    if let Some(mut surface) = PopupSurface::new(hdc, w, h) {
        let mut canvas = surface.canvas();
        let c = state.colors;
        let l = &state.layout;

        canvas.fill_rect(&client, c.bg);

        if !c.addon {
            // Header divider (legacy full-bleed 1px hairline)
            let div = RECT {
                left: 0,
                top: l.header_h - 1,
                right: w,
                bottom: l.header_h,
            };
            canvas.fill_rect(&div, c.divider);
        }

        // Close button
        if state.hover == DialogHover::Close {
            canvas.draw_round_box(&l.close_rect, l.radius, c.btn_hover, None);
        }
        let close_fg = if state.hover == DialogHover::Close {
            c.text_primary
        } else {
            c.text_secondary
        };
        draw_chrome_icon(
            &mut canvas,
            (l.close_rect.left + l.close_rect.right) as f32 * 0.5,
            (l.close_rect.top + l.close_rect.bottom) as f32 * 0.5,
            l.scale,
            ChromeIcon::Close,
            close_fg,
        );

        // Input frame
        let input_border = if state.edit_focused {
            c.accent
        } else {
            c.card_border
        };
        let input_fill = if c.addon { c.pill_bg } else { c.card_bg };
        canvas.draw_round_box(&l.input_frame, l.radius, input_fill, Some(input_border));

        // Cancel button (neutral hairline keycap)
        let cancel_bg = if state.hover == DialogHover::Cancel {
            if c.addon { c.btn_hover } else { c.card_hover }
        } else if c.addon {
            c.pill_bg
        } else {
            c.card_bg
        };
        canvas.draw_round_box(&l.cancel_rect, l.radius, cancel_bg, Some(c.card_border));

        // OK button (primary action)
        let ok_bg = if state.hover == DialogHover::Ok {
            if c.addon {
                c.primary_hover()
            } else {
                blend_color(c.pill_active_bg, c.accent, 0.12)
            }
        } else if c.addon {
            c.accent
        } else {
            c.pill_active_bg
        };
        let ok_border = if c.addon { Some(c.accent) } else { None };
        canvas.draw_round_box(&l.ok_rect, l.radius, ok_bg, ok_border);
        let ok_fg = if c.addon {
            c.accent_text
        } else {
            c.pill_active_fg
        };

        let mdc = canvas.hdc();
        unsafe {
            SetBkMode(mdc, TRANSPARENT as i32);
            let pad_x = (16.0 * l.scale).round() as i32;
            let title_rc = if c.addon {
                RECT {
                    left: pad_x,
                    top: (10.0 * l.scale).round() as i32,
                    right: l.close_rect.left - (8.0 * l.scale).round() as i32,
                    bottom: (42.0 * l.scale).round() as i32,
                }
            } else {
                RECT {
                    left: pad_x,
                    top: 0,
                    right: l.close_rect.left - (6.0 * l.scale).round() as i32,
                    bottom: l.header_h - 1,
                }
            };
            let old_font = if !state.hfont_title.is_null() {
                SelectObject(mdc, state.hfont_title)
            } else {
                null_mut()
            };
            draw_label(
                mdc,
                &state.title,
                &title_rc,
                c.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            if !state.hfont_ui.is_null() {
                SelectObject(mdc, state.hfont_ui);
            }
            draw_label(
                mdc,
                &state.cancel_label,
                &l.cancel_rect,
                c.text_primary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_label(
                mdc,
                &state.ok_label,
                &l.ok_rect,
                ok_fg,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            if !old_font.is_null() {
                SelectObject(mdc, old_font);
            }
            BitBlt(hdc, 0, 0, w, h, mdc, 0, 0, SRCCOPY);
        }
    }
    unsafe { EndPaint(hwnd, &ps) };
}

unsafe fn read_edit_text(edit_hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(edit_hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(edit_hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

fn hit_hover(layout: &DialogLayout, x: i32, y: i32) -> DialogHover {
    if pt_in_rect(&layout.ok_rect, x, y) {
        DialogHover::Ok
    } else if pt_in_rect(&layout.cancel_rect, x, y) {
        DialogHover::Cancel
    } else if pt_in_rect(&layout.close_rect, x, y) {
        DialogHover::Close
    } else {
        DialogHover::None
    }
}

unsafe extern "system" fn dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState };
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let state = unsafe { &*ptr };
            unsafe { paint_dialog(hwnd, state) };
            0
        }
        WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            let (fg, bg, brush) = unsafe {
                let s = &*ptr;
                (s.colors.text_primary, s.edit_bg, s.edit_brush)
            };
            unsafe {
                SetTextColor(hdc, fg);
                SetBkColor(hdc, bg);
            }
            brush as LRESULT
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let (changed, next_hover, need_track) = unsafe {
                let s = &mut *ptr;
                let next = hit_hover(&s.layout, x, y);
                let changed = next != s.hover;
                s.hover = next;
                let need_track = !s.tracking_mouse;
                if need_track {
                    s.tracking_mouse = true;
                }
                (changed, next, need_track)
            };
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe { TrackMouseEvent(&mut tme) };
            }
            let cursor_id = if next_hover == DialogHover::None {
                IDC_ARROW
            } else {
                IDC_HAND
            };
            unsafe { SetCursor(LoadCursorW(null_mut(), cursor_id)) };
            if changed {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_MOUSELEAVE => {
            let changed = unsafe {
                let s = &mut *ptr;
                s.tracking_mouse = false;
                let changed = s.hover != DialogHover::None;
                s.hover = DialogHover::None;
                changed
            };
            if changed {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let hit = unsafe { hit_hover(&(*ptr).layout, x, y) };
            match hit {
                DialogHover::Ok => {
                    let edit_hwnd = unsafe { (*ptr).edit_hwnd };
                    let text = unsafe { read_edit_text(edit_hwnd) };
                    unsafe {
                        let s = &mut *ptr;
                        s.result_text = text;
                        s.accepted = true;
                        s.done = true;
                    }
                }
                DialogHover::Cancel | DialogHover::Close => unsafe {
                    let s = &mut *ptr;
                    s.accepted = false;
                    s.done = true;
                },
                DialogHover::None => {}
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if id == ID_EDIT && (code == EN_SETFOCUS || code == EN_KILLFOCUS) {
                let focused = code == EN_SETFOCUS;
                let changed = unsafe {
                    let s = &mut *ptr;
                    let c = s.edit_focused != focused;
                    s.edit_focused = focused;
                    c
                };
                if changed {
                    unsafe { InvalidateRect(hwnd, null(), 0) };
                }
                0
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_CLOSE => {
            unsafe {
                let s = &mut *ptr;
                s.accepted = false;
                s.done = true;
            }
            0
        }
        WM_DESTROY => {
            unsafe { (*ptr).done = true };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn compute_dialog_pos(wa: RECT, pt: POINT, dlg_w: i32, dlg_h: i32, margin: i32) -> (i32, i32) {
    let min_x = wa.left + margin;
    let max_x = (wa.right - dlg_w - margin).max(min_x);
    let min_y = wa.top + margin;
    let max_y = (wa.bottom - dlg_h - margin).max(min_y);
    let x = (pt.x - dlg_w / 2).clamp(min_x, max_x);
    let y = (pt.y - dlg_h / 2).clamp(min_y, max_y);
    (x, y)
}

#[allow(clippy::too_many_arguments)]
pub fn prompt_device_rename(
    owner: HWND,
    current_name: &str,
    font_face: &str,
    title: &str,
    ok_label: &str,
    cancel_label: &str,
    theme: ThemePref,
    accent: AccentPref,
) -> Option<String> {
    unsafe {
        let hinst = GetModuleHandleW(null());
        let class_w = to_wide(DIALOG_CLASS);
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(dialog_wnd_proc),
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

        let dpi = if !owner.is_null() {
            crate::addon_look::effective_dpi(GetDpiForWindow(owner).max(96))
        } else {
            96
        };
        let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;

        let colors = crate::popup::palette::for_surface(theme, accent);
        let dlg_w = s(if colors.addon { 372 } else { 344 });
        let dlg_h = s(142);

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let wa: RECT = if GetMonitorInfoW(hmon, &mut mi) != 0 {
            mi.rcWork
        } else {
            let mut work: RECT = zeroed();
            if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0) != 0 {
                work
            } else {
                RECT {
                    left: 0,
                    top: 0,
                    right: dlg_w + s(48),
                    bottom: dlg_h + s(48),
                }
            }
        };
        let (x, y) = compute_dialog_pos(wa, pt, dlg_w, dlg_h, s(12));

        let layout = DialogLayout::compute(dlg_w, dlg_h, dpi, colors.addon);

        let title_w = to_wide(title);
        let dlg_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_w.as_ptr(),
            title_w.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            dlg_w,
            dlg_h,
            owner,
            null_mut(),
            hinst,
            null_mut(),
        );
        if dlg_hwnd.is_null() {
            return None;
        }

        let dark_mode: i32 = i32::from(!colors.light);
        DwmSetWindowAttribute(
            dlg_hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark_mode as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        let corner = if colors.addon {
            DWMWCP_ROUND
        } else {
            DWMWCP_ROUNDSMALL
        };
        DwmSetWindowAttribute(
            dlg_hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        let border_color = colors.card_border;
        DwmSetWindowAttribute(
            dlg_hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&border_color as *const COLORREF).cast(),
            size_of::<COLORREF>() as u32,
        );

        let face = if colors.addon {
            crate::popup::ui_font_face(&colors, font_face)
        } else {
            font_face.to_owned()
        };
        let hfont_title: HFONT = crate::font::create(
            &face,
            s(if colors.addon { 16 } else { 13 }),
            FW_SEMIBOLD as i32,
            CLEARTYPE_QUALITY as u32,
        );
        let hfont_ui: HFONT = crate::font::create(
            &face,
            s(if colors.addon { 14 } else { 13 }),
            FW_NORMAL as i32,
            CLEARTYPE_QUALITY as u32,
        );
        let edit_bg = if colors.addon {
            colors.pill_bg
        } else {
            colors.card_bg
        };
        let edit_brush = CreateSolidBrush(edit_bg);

        let edit_cls = to_wide("EDIT");
        let cur_w = to_wide(current_name);
        let edit_pad_x = s(if colors.addon { 10 } else { 8 });
        let edit_h = s(18);
        let edit_y = (layout.input_frame.top + layout.input_frame.bottom - edit_h) / 2;
        let edit_hwnd = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            cur_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            layout.input_frame.left + edit_pad_x,
            edit_y,
            (layout.input_frame.right - layout.input_frame.left - edit_pad_x * 2).max(16),
            edit_h,
            dlg_hwnd,
            ID_EDIT as usize as *mut _,
            hinst,
            null_mut(),
        );

        if !hfont_ui.is_null() {
            SendMessageW(edit_hwnd, WM_SETFONT, hfont_ui as usize, 1);
        }

        let state_ptr = Box::into_raw(Box::new(DialogState {
            edit_hwnd,
            edit_brush,
            edit_bg,
            hfont_title,
            hfont_ui,
            colors,
            title: title.to_owned(),
            ok_label: ok_label.to_owned(),
            cancel_label: cancel_label.to_owned(),
            layout,
            hover: DialogHover::None,
            tracking_mouse: false,
            edit_focused: true,
            done: false,
            accepted: false,
            result_text: String::new(),
        }));
        SetWindowLongPtrW(dlg_hwnd, GWLP_USERDATA, state_ptr as isize);

        if colors.addon {
            crate::popup::glass::exclude_from_capture(dlg_hwnd as isize, true);
        }
        if !owner.is_null() {
            EnableWindow(owner, 0);
        }
        ShowWindow(dlg_hwnd, SW_SHOW);
        SetFocus(edit_hwnd);
        SendMessageW(edit_hwnd, EM_SETSEL, 0, isize::MAX);
        InvalidateRect(dlg_hwnd, null(), 0);

        let mut msg = zeroed();
        let mut quit_code: Option<i32> = None;
        loop {
            if (*state_ptr).done {
                break;
            }
            let gm = GetMessageW(&mut msg, null_mut(), 0, 0);
            if gm == 0 {
                quit_code = Some(msg.wParam as i32);
                break;
            }
            if gm < 0 {
                break;
            }
            if msg.message == WM_KEYDOWN {
                if msg.wParam == VK_RETURN {
                    let text = read_edit_text(edit_hwnd);
                    let s = &mut *state_ptr;
                    s.result_text = text;
                    s.accepted = true;
                    s.done = true;
                    break;
                }
                if msg.wParam == VK_ESCAPE {
                    let s = &mut *state_ptr;
                    s.accepted = false;
                    s.done = true;
                    break;
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !owner.is_null() {
            EnableWindow(owner, 1);
        }
        if colors.addon {
            crate::popup::glass::exclude_from_capture(dlg_hwnd as isize, false);
        }
        SetWindowLongPtrW(dlg_hwnd, GWLP_USERDATA, 0);
        DestroyWindow(dlg_hwnd);
        let state = Box::from_raw(state_ptr);
        if !state.edit_brush.is_null() {
            DeleteObject(state.edit_brush);
        }
        if !state.hfont_title.is_null() {
            DeleteObject(state.hfont_title);
        }
        if !state.hfont_ui.is_null() {
            DeleteObject(state.hfont_ui);
        }
        if let Some(code) = quit_code {
            PostQuitMessage(code);
        }

        if state.accepted {
            Some(sanitize_alias(&state.result_text))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_pos_clamps_safely_on_narrow_monitor() {
        let narrow = RECT {
            left: 0,
            top: 0,
            right: 300,
            bottom: 200,
        };
        let (x, y) = compute_dialog_pos(narrow, POINT { x: 150, y: 100 }, 344, 142, 12);
        assert_eq!(x, 12);
        assert_eq!(y, 29);
    }
}
