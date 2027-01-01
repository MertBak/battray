use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWMWCP_ROUNDSMALL, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteObject,
    EndPaint, FW_NORMAL, FW_SEMIBOLD, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GWLP_USERDATA, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW, IDC_ARROW,
    IDC_HAND, LoadCursorW, MSG, PostQuitMessage, RegisterClassW, SW_SHOW, SetCursor,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage, WA_INACTIVE, WM_ACTIVATE,
    WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const WM_MOUSELEAVE: u32 = 0x02A3;

use super::canvas::{PopupCanvas, PopupSurface};
use super::icons::{ChromeIcon, draw_chrome_icon};
use super::{ThemeColors, blend_color, create_ui_font, draw_text, pt_in_rect, rgb, to_wide};
use crate::config::AppConfig;
use crate::i18n::tr;
use crate::model::DeviceBattery;
use crate::tray::{
    CMD_CHECK_UPDATES, CMD_EXIT, CMD_OPEN_SETTINGS, CMD_OPEN_UPDATE, CMD_REFRESH,
    CMD_TOGGLE_DEVICE_BASE, CMD_UNPIN,
};
use crate::updater::UpdateInfo;

const MENU_CLASS_NAME: &str = "BatTrayContextMenuClass";
const VK_ESCAPE: usize = 0x1B;
const VK_RETURN: usize = 0x0D;
const VK_UP: usize = 0x26;
const VK_DOWN: usize = 0x28;

#[derive(Clone)]
enum MenuRow {
    Action {
        cmd: u32,
        label: String,
        icon: Option<ChromeIcon>,
        enabled: bool,
        accent_dot: bool,
        danger: bool,
    },
    Device {
        cmd: u32,
        label: String,
        visible: bool,
        enabled: bool,
    },
    Header(String),
    Separator,
}

impl MenuRow {
    fn is_selectable(&self) -> bool {
        matches!(
            self,
            MenuRow::Action { enabled: true, .. } | MenuRow::Device { enabled: true, .. }
        )
    }

    fn cmd_id(&self) -> u32 {
        match *self {
            MenuRow::Action {
                cmd, enabled: true, ..
            }
            | MenuRow::Device {
                cmd, enabled: true, ..
            } => cmd,
            _ => 0,
        }
    }
}

fn build_rows(
    cfg: &AppConfig,
    all_devices: &[DeviceBattery],
    available_update: Option<&UpdateInfo>,
    checking_updates: bool,
    installing_update: bool,
    addon: bool,
) -> Vec<MenuRow> {
    let s = tr();
    let mut rows = Vec::new();

    if !addon && installing_update {
        rows.push(MenuRow::Action {
            cmd: 0,
            label: s.menu_installing_update.to_owned(),
            icon: None,
            enabled: false,
            accent_dot: true,
            danger: false,
        });
        rows.push(MenuRow::Separator);
    } else if !addon && let Some(info) = available_update.filter(|_| !checking_updates) {
        rows.push(MenuRow::Action {
            cmd: CMD_OPEN_UPDATE,
            label: format!("{} ({})", s.menu_update_available, info.tag),
            icon: None,
            enabled: true,
            accent_dot: true,
            danger: false,
        });
        rows.push(MenuRow::Separator);
    }

    rows.push(MenuRow::Action {
        cmd: CMD_REFRESH,
        label: s.menu_refresh.to_owned(),
        icon: Some(ChromeIcon::Refresh),
        enabled: true,
        accent_dot: false,
        danger: false,
    });
    if cfg.pinned_device_id.is_some() {
        rows.push(MenuRow::Action {
            cmd: CMD_UNPIN,
            label: s.menu_unpin.to_owned(),
            icon: None,
            enabled: true,
            accent_dot: false,
            danger: false,
        });
    }
    rows.push(MenuRow::Action {
        cmd: CMD_OPEN_SETTINGS,
        label: s.menu_settings.to_owned(),
        icon: Some(ChromeIcon::Settings),
        enabled: true,
        accent_dot: false,
        danger: false,
    });

    rows.push(MenuRow::Separator);
    rows.push(MenuRow::Header(s.menu_devices.to_owned()));
    if all_devices.is_empty() {
        rows.push(MenuRow::Action {
            cmd: 0,
            label: s.menu_no_devices_item.to_owned(),
            icon: None,
            enabled: false,
            accent_dot: false,
            danger: false,
        });
    } else {
        for (idx, d) in all_devices.iter().take(16).enumerate() {
            let stable = d.has_stable_identity();
            rows.push(MenuRow::Device {
                cmd: CMD_TOGGLE_DEVICE_BASE + idx as u32,
                label: d.name.clone(),
                visible: !cfg.hidden_devices.contains(&d.id),
                enabled: stable,
            });
        }
    }

    if !addon {
        rows.push(MenuRow::Separator);
        if installing_update {
            // Already shown at top.
        } else if checking_updates {
            rows.push(MenuRow::Action {
                cmd: 0,
                label: s.menu_checking_updates.to_owned(),
                icon: None,
                enabled: false,
                accent_dot: false,
                danger: false,
            });
        } else {
            rows.push(MenuRow::Action {
                cmd: CMD_CHECK_UPDATES,
                label: s.menu_check_updates.to_owned(),
                icon: None,
                enabled: true,
                accent_dot: false,
                danger: false,
            });
        }
    }

    rows.push(MenuRow::Separator);
    rows.push(MenuRow::Action {
        cmd: CMD_EXIT,
        label: s.menu_exit.to_owned(),
        icon: None,
        enabled: true,
        accent_dot: false,
        danger: true,
    });

    rows
}

fn row_height(row: &MenuRow, s: &impl Fn(i32) -> i32, addon: bool) -> i32 {
    if addon {
        return match row {
            MenuRow::Separator => s(11),
            MenuRow::Header(_) => s(24),
            MenuRow::Device { .. } => s(32),
            MenuRow::Action { .. } => s(34),
        };
    }
    match row {
        MenuRow::Separator => s(9),
        MenuRow::Header(_) => s(22),
        MenuRow::Device { .. } => s(26),
        MenuRow::Action { .. } => s(28),
    }
}

fn compute_menu_pos(wa: RECT, pt: POINT, w: i32, h: i32, margin: i32) -> (i32, i32) {
    let min_x = wa.left + margin;
    let max_x = (wa.right - w - margin).max(min_x);
    let min_y = wa.top + margin;
    let max_y = (wa.bottom - h - margin).max(min_y);
    let x = if pt.x + w + margin <= wa.right {
        pt.x
    } else {
        pt.x - w
    }
    .clamp(min_x, max_x);
    let y = if pt.y - h - margin >= wa.top {
        pt.y - h
    } else {
        pt.y
    }
    .clamp(min_y, max_y);
    (x, y)
}

struct MenuState {
    rows: Vec<MenuRow>,
    row_rects: Vec<RECT>,
    selected: Option<usize>,
    result_cmd: u32,
    closed: bool,
    tracking_mouse: bool,
    theme: ThemeColors,
    ui_font: String,
    /// Effective DPI (including `text_percent`) used to build `row_rects`;
    /// WM_PAINT reuses it so geometry and painting cannot drift apart.
    dpi: u32,
}

/// Custom Swiss / Hardware Instrument modal right-click menu.
pub fn show_context_menu(
    owner_hwnd: HWND,
    cfg: &AppConfig,
    all_devices: &[DeviceBattery],
    available_update: Option<&UpdateInfo>,
    checking_updates: bool,
    installing_update: bool,
) -> u32 {
    let theme = super::palette::for_surface(cfg.theme, cfg.accent);
    let ui_font = crate::rustyfiles_sync::effective_ui_font(&cfg.ui_font, !theme.light);
    let rows = build_rows(
        cfg,
        all_devices,
        available_update,
        checking_updates,
        installing_update,
        crate::addon_look::is_addon(),
    );

    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return 0;
        }

        let hinst = GetModuleHandleW(null());
        let class_w = to_wide(MENU_CLASS_NAME);
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(menu_wnd_proc),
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

        let win_width = if theme.addon { 256 } else { 232 };
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_w.as_ptr(),
            to_wide(tr().context_menu_title).as_ptr(),
            WS_POPUP,
            0,
            0,
            win_width,
            100,
            owner_hwnd,
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            return 0;
        }

        let dpi = crate::addon_look::effective_dpi(GetDpiForWindow(hwnd).max(96));
        let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
        let w = s(win_width);
        let pad_v = s(if theme.addon { 6 } else { 5 });
        let mut cur_y = pad_v;
        let mut row_rects = Vec::with_capacity(rows.len());
        for row in &rows {
            let rh = row_height(row, &s, theme.addon);
            row_rects.push(RECT {
                left: 0,
                top: cur_y,
                right: w,
                bottom: cur_y + rh,
            });
            cur_y += rh;
        }
        let h = cur_y + pad_v;
        let (x, y) = compute_menu_pos(mi.rcWork, pt, w, h, s(6));

        let state_ptr = Box::into_raw(Box::new(MenuState {
            rows,
            row_rects,
            selected: None,
            result_cmd: 0,
            closed: false,
            tracking_mouse: false,
            theme,
            ui_font,
            dpi,
        }));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

        let corner: i32 = if theme.addon {
            DWMWCP_ROUND
        } else {
            DWMWCP_ROUNDSMALL
        };
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        if theme.addon {
            crate::popup::glass::exclude_from_capture(hwnd as isize, true);
        }
        let dark_val: i32 = if theme.light { 0 } else { 1 };
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark_val as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        let border_col: u32 = theme.card_border;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&border_col as *const u32).cast(),
            size_of::<u32>() as u32,
        );

        windows_sys::Win32::UI::WindowsAndMessaging::MoveWindow(hwnd, x, y, w, h, 0);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        InvalidateRect(hwnd, null(), 0);

        let mut msg: MSG = zeroed();
        let mut quit_wparam: Option<WPARAM> = None;
        loop {
            if (*state_ptr).closed {
                break;
            }
            let ret = GetMessageW(&mut msg, null_mut(), 0, 0);
            if ret == 0 {
                quit_wparam = Some(msg.wParam);
                break;
            }
            if ret < 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if theme.addon {
            crate::popup::glass::exclude_from_capture(hwnd as isize, false);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
        let result_cmd = Box::from_raw(state_ptr).result_cmd;
        if let Some(wparam) = quit_wparam {
            PostQuitMessage(wparam as i32);
        }
        result_cmd
    }
}

unsafe fn paint_menu(
    canvas: &mut PopupCanvas<'_>,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
    state: &MenuState,
) {
    let theme = &state.theme;
    let icon_scale = if theme.addon {
        s(135) as f32 / 100.0
    } else {
        s(86) as f32 / 100.0
    };
    canvas.fill_rect(
        &RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        },
        theme.bg,
    );
    unsafe {
        let row_px = if theme.addon { 14 } else { 12 };
        let font_row = create_ui_font(&state.ui_font, s(row_px), FW_NORMAL as i32);
        let font_hdr = create_ui_font(
            &state.ui_font,
            s(if theme.addon { 12 } else { 10 }),
            FW_SEMIBOLD as i32,
        );
        let old_font = SelectObject(canvas.hdc(), font_row);
        let pad_x = if theme.addon { s(16) } else { s(12) };
        let icon_cx = if theme.addon {
            s(24) as f32
        } else {
            (pad_x + s(6)) as f32
        };
        let label_left = if theme.addon { s(40) } else { pad_x + s(20) };

        for (i, (row, rc)) in state.rows.iter().zip(&state.row_rects).enumerate() {
            let is_sel = state.selected == Some(i) && row.is_selectable();
            match row {
                MenuRow::Separator => {
                    let ly = (rc.top + rc.bottom) / 2;
                    canvas.fill_rect(
                        &RECT {
                            left: pad_x,
                            top: ly,
                            right: w - pad_x,
                            bottom: ly + 1,
                        },
                        theme.divider,
                    );
                }
                MenuRow::Header(text) => {
                    SelectObject(canvas.hdc(), font_hdr);
                    let mut trc = RECT {
                        left: pad_x,
                        top: rc.top + s(2),
                        right: w - pad_x,
                        bottom: rc.bottom,
                    };
                    draw_text(
                        canvas.hdc(),
                        text,
                        &mut trc,
                        theme.text_muted,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    SelectObject(canvas.hdc(), font_row);
                }
                MenuRow::Action {
                    label,
                    icon,
                    enabled,
                    accent_dot,
                    danger,
                    ..
                } => {
                    if is_sel {
                        if theme.addon {
                            canvas.draw_round_box(
                                &RECT {
                                    left: s(4),
                                    top: rc.top + s(2),
                                    right: w - s(4),
                                    bottom: rc.bottom - s(2),
                                },
                                s(6) as f32,
                                theme.card_hover,
                                None,
                            );
                        } else {
                            canvas.fill_rect(
                                &RECT {
                                    left: s(4),
                                    top: rc.top,
                                    right: w - s(4),
                                    bottom: rc.bottom,
                                },
                                theme.card_hover,
                            );
                        }
                    }
                    let fg = if !enabled {
                        theme.text_muted
                    } else if *danger && is_sel {
                        if theme.addon {
                            theme.danger
                        } else {
                            rgb(239, 68, 68)
                        }
                    } else if *danger && theme.addon {
                        theme.danger
                    } else {
                        theme.text_primary
                    };
                    let cy = (rc.top + rc.bottom) as f32 * 0.5;
                    if *accent_dot {
                        canvas.fill_circle(
                            icon_cx,
                            cy,
                            if theme.addon {
                                s(3) as f32
                            } else {
                                (s(3) as f32).max(2.4)
                            },
                            theme.accent,
                        );
                    } else if let Some(ic) = icon {
                        draw_chrome_icon(
                            canvas,
                            icon_cx,
                            cy,
                            icon_scale,
                            *ic,
                            blend_color(theme.text_secondary, fg, if is_sel { 1.0 } else { 0.0 }),
                        );
                    }
                    let mut trc = RECT {
                        left: label_left,
                        top: rc.top,
                        right: w - pad_x,
                        bottom: rc.bottom,
                    };
                    draw_text(
                        canvas.hdc(),
                        label,
                        &mut trc,
                        fg,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                }
                MenuRow::Device {
                    label,
                    visible,
                    enabled,
                    ..
                } => {
                    if is_sel {
                        if theme.addon {
                            canvas.draw_round_box(
                                &RECT {
                                    left: s(4),
                                    top: rc.top + s(2),
                                    right: w - s(4),
                                    bottom: rc.bottom - s(2),
                                },
                                s(6) as f32,
                                theme.card_hover,
                                None,
                            );
                        } else {
                            canvas.fill_rect(
                                &RECT {
                                    left: s(4),
                                    top: rc.top,
                                    right: w - s(4),
                                    bottom: rc.bottom,
                                },
                                theme.card_hover,
                            );
                        }
                    }
                    if theme.addon {
                        let cy = (rc.top + rc.bottom) / 2;
                        let box_rc = RECT {
                            left: s(18),
                            top: cy - s(6),
                            right: s(30),
                            bottom: cy + s(6),
                        };
                        if *visible && *enabled {
                            canvas.draw_round_box(
                                &box_rc,
                                s(4) as f32,
                                theme.accent,
                                Some(theme.accent),
                            );
                            draw_chrome_icon(
                                canvas,
                                (box_rc.left + box_rc.right) as f32 * 0.5,
                                (box_rc.top + box_rc.bottom) as f32 * 0.5,
                                s(80) as f32 / 100.0,
                                ChromeIcon::Check,
                                theme.accent_text,
                            );
                        } else if *enabled {
                            canvas.draw_round_box(
                                &box_rc,
                                s(4) as f32,
                                theme.card_bg,
                                Some(theme.text_muted),
                            );
                        } else {
                            canvas.draw_round_box(
                                &box_rc,
                                s(4) as f32,
                                theme.card_bg,
                                Some(theme.divider),
                            );
                        }
                    } else {
                        let bx = pad_x + s(1);
                        let by = (rc.top + rc.bottom - s(10)) / 2;
                        let box_rc = RECT {
                            left: bx,
                            top: by,
                            right: bx + s(10),
                            bottom: by + s(10),
                        };
                        if *visible && *enabled {
                            canvas.draw_round_box(&box_rc, s(2) as f32, theme.pill_active_bg, None);
                        } else {
                            canvas.draw_round_box(
                                &box_rc,
                                s(2) as f32,
                                theme.bg,
                                Some(if *enabled {
                                    theme.text_muted
                                } else {
                                    theme.divider
                                }),
                            );
                        }
                    }
                    let mut trc = RECT {
                        left: label_left,
                        top: rc.top,
                        right: w - pad_x,
                        bottom: rc.bottom,
                    };
                    draw_text(
                        canvas.hdc(),
                        label,
                        &mut trc,
                        if *enabled {
                            theme.text_primary
                        } else {
                            theme.text_muted
                        },
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                }
            }
        }

        SelectObject(canvas.hdc(), old_font);
        DeleteObject(font_row);
        DeleteObject(font_hdr);
    }
}

fn move_selection(state: &mut MenuState, dir: i32) {
    let n = state.rows.len();
    if n == 0 {
        return;
    }
    let start = match state.selected {
        Some(i) => i as i32,
        None => {
            if dir > 0 {
                -1
            } else {
                n as i32
            }
        }
    };
    for step in 1..=n {
        let idx = (start + dir * step as i32).rem_euclid(n as i32) as usize;
        if state.rows[idx].is_selectable() {
            state.selected = Some(idx);
            return;
        }
    }
}

unsafe extern "system" fn menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return 1;
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut MenuState };
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    match msg {
        WM_CLOSE | WM_DESTROY => {
            unsafe {
                (*ptr).closed = true;
            }
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) == WA_INACTIVE as usize {
                unsafe {
                    (*ptr).closed = true;
                }
            }
            0
        }
        WM_KEYDOWN => {
            let need_redraw = {
                let state = unsafe { &mut *ptr };
                let mut redraw = false;
                match wparam {
                    VK_ESCAPE => state.closed = true,
                    VK_DOWN => {
                        move_selection(state, 1);
                        redraw = true;
                    }
                    VK_UP => {
                        move_selection(state, -1);
                        redraw = true;
                    }
                    VK_RETURN => {
                        if let Some(idx) = state.selected {
                            let cmd = state.rows[idx].cmd_id();
                            if cmd != 0 {
                                state.result_cmd = cmd;
                                state.closed = true;
                            }
                        }
                    }
                    _ => {}
                }
                redraw
            };
            if need_redraw {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let (need_track, next, changed) = {
                let state = unsafe { &mut *ptr };
                let need_track = !state.tracking_mouse;
                if need_track {
                    state.tracking_mouse = true;
                }
                let next = state
                    .row_rects
                    .iter()
                    .enumerate()
                    .find(|(i, rc)| pt_in_rect(rc, x, y) && state.rows[*i].is_selectable())
                    .map(|(i, _)| i);
                let changed = next != state.selected;
                if changed {
                    state.selected = next;
                }
                (need_track, next, changed)
            };
            if need_track {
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
            unsafe {
                SetCursor(LoadCursorW(
                    null_mut(),
                    if next.is_some() { IDC_HAND } else { IDC_ARROW },
                ));
            }
            if changed {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_MOUSELEAVE => {
            let changed = {
                let state = unsafe { &mut *ptr };
                state.tracking_mouse = false;
                let had = state.selected.is_some();
                state.selected = None;
                had
            };
            if changed {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let state = unsafe { &mut *ptr };
            if let Some((i, _)) = state
                .row_rects
                .iter()
                .enumerate()
                .find(|(i, rc)| pt_in_rect(rc, x, y) && state.rows[*i].is_selectable())
            {
                state.result_cmd = state.rows[i].cmd_id();
                state.closed = true;
            }
            0
        }
        WM_PAINT => {
            unsafe {
                let mut ps: PAINTSTRUCT = zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                if !hdc.is_null() {
                    let mut rc: RECT = zeroed();
                    GetClientRect(hwnd, &mut rc);
                    let w = rc.right - rc.left;
                    let h = rc.bottom - rc.top;
                    if let Some(mut surface) = PopupSurface::new(hdc, w, h) {
                        let mut canvas = surface.canvas();
                        SetBkMode(canvas.hdc(), TRANSPARENT as i32);
                        let state = &*ptr;
                        let dpi = state.dpi;
                        let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
                        paint_menu(&mut canvas, w, h, &s, state);
                        BitBlt(hdc, 0, 0, w, h, canvas.hdc(), 0, 0, SRCCOPY);
                    }
                }
                EndPaint(hwnd, &ps);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChargeStatus, ConnectionType, DeviceKind};
    use std::time::Instant;

    #[test]
    fn menu_rows_inline_devices_and_clamp_to_work_area() {
        let mut cfg = AppConfig::default();
        cfg.hidden_devices.insert("dev:hidden".into());
        let devices = vec![
            DeviceBattery {
                id: "dev:vis".into(),
                name: "Mouse".into(),
                kind: DeviceKind::Mouse,
                connection: ConnectionType::Wireless24G,
                percent: Some(80),
                status: ChargeStatus::Discharging,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            },
            DeviceBattery {
                id: "dev:hidden".into(),
                name: "Headset".into(),
                kind: DeviceKind::Headset,
                connection: ConnectionType::Bluetooth,
                percent: Some(50),
                status: ChargeStatus::Discharging,
                container_id: None,
                eta_minutes: None,
                since_charge_mins: None,
                battery_parts: None,
                history_points: Vec::new(),
                last_seen: Instant::now(),
            },
        ];
        let rows = build_rows(&cfg, &devices, None, false, false, false);
        assert!(rows.iter().any(|r| matches!(r, MenuRow::Device { cmd, visible: true, .. } if *cmd == CMD_TOGGLE_DEVICE_BASE)));
        assert!(rows.iter().any(|r| matches!(r, MenuRow::Device { cmd, visible: false, .. } if *cmd == CMD_TOGGLE_DEVICE_BASE + 1)));
        assert!(
            rows.iter()
                .any(|r| matches!(r, MenuRow::Action { cmd, .. } if *cmd == CMD_EXIT))
        );

        let wa = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let (x, y) = compute_menu_pos(wa, POINT { x: 1900, y: 1020 }, 232, 260, 6);
        assert_eq!(x, 1900 - 232);
        assert_eq!(y, 1020 - 260);
    }
}

#[cfg(test)]
mod addon_menu_tests {
    use super::*;

    #[test]
    fn addon_menu_uses_larger_rows_and_omits_update_actions() {
        fn row(row: MenuRow, addon: bool) -> i32 {
            row_height(&row, &|v| v, addon)
        }
        assert_eq!(row(MenuRow::Separator, false), 9);
        assert_eq!(row(MenuRow::Header(String::new()), false), 22);
        assert_eq!(
            row(
                MenuRow::Device {
                    cmd: 1,
                    label: String::new(),
                    visible: true,
                    enabled: true
                },
                false
            ),
            26
        );
        assert_eq!(
            row(
                MenuRow::Action {
                    cmd: 1,
                    label: String::new(),
                    icon: None,
                    enabled: true,
                    accent_dot: false,
                    danger: false
                },
                false
            ),
            28
        );
        assert_eq!(row(MenuRow::Separator, true), 11);
        assert_eq!(row(MenuRow::Header(String::new()), true), 24);
        assert_eq!(
            row(
                MenuRow::Device {
                    cmd: 1,
                    label: String::new(),
                    visible: true,
                    enabled: true
                },
                true
            ),
            32
        );
        assert_eq!(
            row(
                MenuRow::Action {
                    cmd: 1,
                    label: String::new(),
                    icon: None,
                    enabled: true,
                    accent_dot: false,
                    danger: false
                },
                true
            ),
            34
        );

        let cfg = AppConfig::default();
        let addon = build_rows(&cfg, &[], None, true, false, true);
        let legacy = build_rows(&cfg, &[], None, true, false, false);
        assert!(!addon.iter().any(|r| matches!(
            r,
            MenuRow::Action { cmd, .. }
                if *cmd == crate::tray::CMD_CHECK_UPDATES || *cmd == crate::tray::CMD_OPEN_UPDATE
        )));
        assert!(legacy.len() > addon.len());
        assert!(legacy.iter().any(|r| matches!(r, MenuRow::Action { label, enabled: false, .. } if *label == tr().menu_checking_updates)));
    }
}
