use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    Arc, BeginPaint, BitBlt, CLEARTYPE_QUALITY, CreateCompatibleBitmap, CreateCompatibleDC,
    CreatePen, CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FW_BOLD,
    FW_NORMAL, FW_SEMIBOLD, FillRect, GetMonitorInfoW, GetStockObject, GetTextExtentPoint32W, HDC,
    HOLLOW_BRUSH, IntersectClipRect, InvalidateRect, LineTo, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow, MoveToEx, PAINTSTRUCT, PS_SOLID, RestoreDC, RoundRect,
    SRCCOPY, SaveDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE,
    GWLP_USERDATA, GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowLongW, IDC_ARROW,
    IDC_HAND, IsWindow, LWA_ALPHA, LoadCursorW, MoveWindow, PostMessageW, RegisterClassW, SW_HIDE,
    SW_SHOW, SetCursor, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SetWindowLongW, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WNDCLASSW, WS_CLIPCHILDREN, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{
    AccentPref, AppConfig, TaskbarPosition, TaskbarScale, TaskbarStyle, ThemePref,
    is_apps_light_theme, windows_accent_rgb,
};
use crate::history::{BatteryHealthTrend, DeviceStats, ONE_DAY_SECS, SEVEN_DAYS_SECS};
use crate::i18n::{
    LangPref, connection_label, device_kind_label, format_charge_eta, format_duration_short,
    format_eta, format_percent, tr,
};
use crate::icon::{battery_bar_rgb, kind_accent_rgb};
use crate::model::{BatteryEta, ChargeStatus, DeviceBattery, DeviceKind};
use crate::tray::{
    CMD_ACCENT_AUTO, CMD_ACCENT_CYAN, CMD_ACCENT_GREEN, CMD_ACCENT_ORANGE, CMD_ACCENT_PURPLE,
    CMD_ACCENT_ROSE, CMD_CHECK_UPDATES, CMD_CLEAR_SOUND, CMD_DEV_DOWN_BASE, CMD_DEV_HIDE_BASE,
    CMD_DEV_ICON_BASE, CMD_DEV_RENAME_BASE, CMD_DEV_THRESH_BASE, CMD_DEV_UP_BASE,
    CMD_EXPORT_CONFIG, CMD_FONT_CHOOSE, CMD_FONT_PRESET_BASE, CMD_IMPORT_CONFIG, CMD_INTERVAL_30,
    CMD_INTERVAL_60, CMD_INTERVAL_180, CMD_INTERVAL_300, CMD_LANG_AUTO, CMD_LANG_DE, CMD_LANG_EN,
    CMD_LANG_ES, CMD_LANG_JA, CMD_LANG_RU, CMD_LANG_TR, CMD_LANG_ZH, CMD_LOW_THRESH_10,
    CMD_LOW_THRESH_15, CMD_LOW_THRESH_20, CMD_LOW_THRESH_30, CMD_MONITOR_BASE, CMD_MONITOR_MAX,
    CMD_OFFSET_0, CMD_OFFSET_M20, CMD_OFFSET_M40, CMD_OFFSET_P20, CMD_OFFSET_P40, CMD_OPEN_UPDATE,
    CMD_PAUSE_DEVICE_POLL, CMD_PICK_SOUND, CMD_POS_LEFT, CMD_POS_RIGHT, CMD_REPORT_DEVICE,
    CMD_REPORT_SELECTED_DEVICE, CMD_SCALE_LARGE, CMD_SCALE_NORMAL, CMD_SCALE_SMALL,
    CMD_STYLE_COMPACT, CMD_STYLE_FULL, CMD_STYLE_PERCENT, CMD_TEST_NOTIFY, CMD_THEME_AUTO,
    CMD_THEME_DARK, CMD_THEME_LIGHT, CMD_THEME_OLED, CMD_TOGGLE_AUTO_UPDATE, CMD_TOGGLE_AUTOSTART,
    CMD_TOGGLE_BAR, CMD_TOGGLE_BAR_PILL, CMD_TOGGLE_CONNECT_NOTIFY, CMD_TOGGLE_EXPORT_JSON,
    CMD_TOGGLE_FULL_NOTIFY, CMD_TOGGLE_GLASS, CMD_TOGGLE_HIDE_DISCONNECTED,
    CMD_TOGGLE_HIDE_SLEEPING, CMD_TOGGLE_HIDE_TRAY, CMD_TOGGLE_HOTKEY, CMD_TOGGLE_MONOCHROME,
    CMD_TOGGLE_NOTIFY, CMD_TOGGLE_QUIET_GAMES, CMD_TOGGLE_REPEAT_CRITICAL, CMD_TOGGLE_SOUND,
    CMD_TOGGLE_SYS_BATTERY, CMD_UNHIDE_ALL_DEVICES,
};
use crate::updater::UpdateInfo;

const VK_ESCAPE: usize = 0x1B;

pub const WM_APP_POPUP_REFRESH: u32 = 0x8000 + 20;
pub const WM_APP_POPUP_TOGGLE_BAR: u32 = 0x8000 + 21;
pub const WM_APP_POPUP_PIN_DEVICE: u32 = 0x8000 + 22;
pub const WM_APP_POPUP_COMMAND: u32 = 0x8000 + 23;
pub const WM_APP_POPUP_DEVICE_ACTION: u32 = 0x8000 + 24;
const WM_APP_POPUP_LAYOUT: u32 = 0x8000 + 25;

const POPUP_CLASS_NAME: &str = "BatTrayPopupWndClass";

/// Logical widths (before DPI scaling) shared by painting and the layout tests,
/// so localized labels cannot silently regress into an ellipsis.
const INTERVAL_PILL_W: i32 = 44;
const CHART_RANGE_PILL_W: i32 = 96;
/// Smallest font size the card meta row may shrink to before giving up.
const META_SHRINK_FLOOR_PX: i32 = 8;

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
    pill_bg: COLORREF,
    pill_active_bg: COLORREF,
    pill_active_fg: COLORREF,
    accent: COLORREF,
    eta_fg: COLORREF,
}

fn resolve_accent_rgb(pref: AccentPref, is_light: bool) -> (u8, u8, u8) {
    match pref {
        AccentPref::Auto => {
            if let Some(rgb24) = windows_accent_rgb() {
                (
                    ((rgb24 >> 16) & 0xFF) as u8,
                    ((rgb24 >> 8) & 0xFF) as u8,
                    (rgb24 & 0xFF) as u8,
                )
            } else if is_light {
                (37, 99, 235)
            } else {
                (56, 189, 248)
            }
        }
        AccentPref::Cyan => {
            if is_light {
                (14, 116, 144)
            } else {
                (56, 189, 248)
            }
        }
        AccentPref::Purple => {
            if is_light {
                (124, 58, 237)
            } else {
                (167, 139, 250)
            }
        }
        AccentPref::Green => {
            if is_light {
                (22, 163, 74)
            } else {
                (74, 222, 128)
            }
        }
        AccentPref::Orange => {
            if is_light {
                (217, 119, 6)
            } else {
                (251, 146, 60)
            }
        }
        AccentPref::Rose => {
            if is_light {
                (225, 29, 72)
            } else {
                (251, 113, 133)
            }
        }
    }
}

impl ThemeColors {
    fn for_pref(pref: ThemePref, accent_pref: AccentPref) -> Self {
        let is_light = match pref {
            ThemePref::Auto => is_apps_light_theme(),
            ThemePref::Light => true,
            ThemePref::Dark | ThemePref::Oled => false,
        };
        let (ar, ag, ab) = resolve_accent_rgb(accent_pref, is_light);
        let accent = rgb(ar, ag, ab);
        let luma = (ar as u32 * 299 + ag as u32 * 587 + ab as u32 * 114) / 1000;
        let pill_active_fg = if luma >= 150 {
            rgb(15, 23, 42)
        } else {
            rgb(255, 255, 255)
        };
        if is_light {
            Self {
                light: true,
                bg: rgb(246, 247, 250),
                card_bg: rgb(255, 255, 255),
                card_hover: rgb(239, 243, 250),
                card_pinned_border: accent,
                card_border: rgb(226, 228, 235),
                text_primary: rgb(24, 24, 27),
                text_secondary: rgb(82, 82, 91),
                text_muted: rgb(113, 113, 122),
                track_bg: rgb(226, 228, 235),
                divider: rgb(228, 230, 236),
                btn_hover: rgb(229, 233, 242),
                pill_bg: rgb(236, 238, 244),
                pill_active_bg: accent,
                pill_active_fg,
                accent,
                eta_fg: rgb(22, 163, 74),
            }
        } else if pref == ThemePref::Oled {
            Self {
                light: false,
                bg: rgb(9, 10, 14),
                card_bg: rgb(20, 22, 29),
                card_hover: rgb(29, 32, 42),
                card_pinned_border: accent,
                card_border: rgb(42, 46, 58),
                text_primary: rgb(244, 244, 247),
                text_secondary: rgb(166, 168, 182),
                text_muted: rgb(124, 126, 140),
                track_bg: rgb(38, 42, 54),
                divider: rgb(32, 35, 46),
                btn_hover: rgb(44, 48, 62),
                pill_bg: rgb(30, 33, 44),
                pill_active_bg: accent,
                pill_active_fg,
                accent,
                eta_fg: rgb(74, 222, 128),
            }
        } else {
            Self {
                light: false,
                bg: rgb(26, 27, 32),
                card_bg: rgb(36, 38, 45),
                card_hover: rgb(45, 47, 56),
                card_pinned_border: accent,
                card_border: rgb(54, 56, 66),
                text_primary: rgb(244, 244, 247),
                text_secondary: rgb(166, 168, 182),
                text_muted: rgb(124, 126, 140),
                track_bg: rgb(58, 60, 72),
                divider: rgb(48, 50, 60),
                btn_hover: rgb(56, 58, 70),
                pill_bg: rgb(48, 50, 60),
                pill_active_bg: accent,
                pill_active_fg,
                accent,
                eta_fg: rgb(74, 222, 128),
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PopupView {
    Devices,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Appearance,
    Notifications,
    System,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    None,
    RefreshBtn,
    SettingsBtn,
    BackBtn,
    MultiToggle,
    SettingsTab(SettingsTab),
    Card(usize),
    CardIcon(usize),
    CardUp(usize),
    CardDown(usize),
    CardRename(usize),
    CardThresh(usize),
    CardExpand(usize),
    ChartRange,
    CardDetail(usize, u32),
    CardHide(usize),
    SettingItem(usize),
}

struct HitBox {
    rect: RECT,
    cmd_id: u32,
    hides_popup: bool,
}

struct PopupState {
    owner_hwnd: HWND,
    view: PopupView,
    settings_tab: SettingsTab,
    devices: Vec<DeviceBattery>,
    device_stats: HashMap<String, DeviceStats>,
    expanded_device_id: Option<String>,
    config: AppConfig,
    autostart_on: bool,
    hotkey_active: bool,
    available_update: Option<UpdateInfo>,
    checking_updates: bool,
    installing_update: bool,
    monitor_count: usize,
    last_updated: String,
    visible: bool,
    last_hidden_at: Instant,
    hover: HoverTarget,
    refresh_rect: RECT,
    settings_rect: RECT,
    back_rect: RECT,
    bar_toggle_rect: RECT,
    tab_rects: [RECT; 3],
    card_rects: Vec<RECT>,
    painted_device_ids: Vec<String>,
    chart_range_rect: Option<RECT>,
    detail_hits: Vec<(RECT, usize, u32)>,
    show_week: bool,
    anchor_top: Option<bool>,
    card_icon_rects: Vec<Option<RECT>>,
    card_up_rects: Vec<Option<RECT>>,
    card_down_rects: Vec<Option<RECT>>,
    card_rename_rects: Vec<Option<RECT>>,
    card_thresh_rects: Vec<Option<RECT>>,
    card_expand_rects: Vec<Option<RECT>>,
    card_hide_rects: Vec<Option<RECT>>,
    setting_hits: Vec<HitBox>,
    clicked_pin_id: Option<String>,
    device_actions: VecDeque<(u32, String)>,
    scroll_y: i32,
    max_scroll_y: i32,
    cards_clip_top: i32,
    cards_clip_bottom: i32,
}

pub struct PopupWindow {
    pub hwnd: HWND,
    state: Rc<RefCell<PopupState>>,
}

impl PopupWindow {
    pub fn new(
        owner_hwnd: HWND,
        config: &AppConfig,
        autostart_on: bool,
        hotkey_active: bool,
        monitor_count: usize,
    ) -> Option<Self> {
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
                368,
                260,
                owner_hwnd,
                null_mut(),
                hinst,
                null_mut(),
            );
            if hwnd.is_null() {
                return None;
            }

            let state = Rc::new(RefCell::new(PopupState {
                owner_hwnd,
                view: PopupView::Devices,
                settings_tab: SettingsTab::Appearance,
                devices: Vec::new(),
                device_stats: HashMap::new(),
                expanded_device_id: None,
                config: config.clone(),
                autostart_on,
                hotkey_active,
                available_update: None,
                checking_updates: false,
                installing_update: false,
                monitor_count: monitor_count.max(1),
                last_updated: String::from("--:--:--"),
                visible: false,
                last_hidden_at: Instant::now() - Duration::from_secs(10),
                hover: HoverTarget::None,
                refresh_rect: zeroed(),
                settings_rect: zeroed(),
                back_rect: zeroed(),
                bar_toggle_rect: zeroed(),
                tab_rects: [zeroed(); 3],
                card_rects: Vec::new(),
                painted_device_ids: Vec::new(),
                chart_range_rect: None,
                detail_hits: Vec::new(),
                show_week: false,
                anchor_top: None,
                card_icon_rects: Vec::new(),
                card_up_rects: Vec::new(),
                card_down_rects: Vec::new(),
                card_rename_rects: Vec::new(),
                card_thresh_rects: Vec::new(),
                card_expand_rects: Vec::new(),
                card_hide_rects: Vec::new(),
                setting_hits: Vec::new(),
                clicked_pin_id: None,
                device_actions: VecDeque::new(),
                scroll_y: 0,
                max_scroll_y: 0,
                cards_clip_top: 0,
                cards_clip_bottom: 0,
            }));

            let ptr = Rc::as_ptr(&state) as isize;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr);
            apply_dwm_style(hwnd, !is_apps_light_theme(), false);

            Some(Self { hwnd, state })
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_data(
        &mut self,
        devices: &[DeviceBattery],
        device_stats: &HashMap<String, DeviceStats>,
        cfg: &AppConfig,
        last_updated: &str,
        autostart_on: bool,
        hotkey_active: bool,
        available_update: Option<&UpdateInfo>,
        checking_updates: bool,
        installing_update: bool,
        monitor_count: usize,
    ) {
        let style = {
            let mut state = self.state.borrow_mut();
            state.devices = devices.to_vec();
            state.device_stats = device_stats.clone();
            state.config = cfg.clone();
            state.last_updated = last_updated.to_string();
            state.autostart_on = autostart_on;
            state.hotkey_active = hotkey_active;
            state.available_update = available_update.cloned();
            state.checking_updates = checking_updates;
            state.installing_update = installing_update;
            state.monitor_count = monitor_count.max(1);
            state.visible.then(|| {
                (
                    !ThemeColors::for_pref(cfg.theme, cfg.accent).light,
                    cfg.glass_effect,
                )
            })
        };
        if let Some((dark, glass)) = style {
            apply_dwm_style(self.hwnd, dark, glass);
            reposition_popup_hwnd(self.hwnd, &self.state, false);
        }
    }

    pub fn take_clicked_pin_device_id(&mut self) -> Option<String> {
        self.state.borrow_mut().clicked_pin_id.take()
    }

    pub fn take_device_action(&mut self) -> Option<(u32, String)> {
        self.state.borrow_mut().device_actions.pop_front()
    }

    pub fn toggle(&mut self) {
        let (visible, recently_hidden) = {
            let state = self.state.borrow();
            (
                state.visible,
                state.last_hidden_at.elapsed() < Duration::from_millis(240),
            )
        };
        if visible {
            self.hide();
        } else if !recently_hidden {
            self.state.borrow_mut().view = PopupView::Devices;
            self.show();
        }
    }

    pub fn show_settings(&mut self) {
        self.state.borrow_mut().view = PopupView::Settings;
        self.show();
    }

    fn show(&mut self) {
        let (dark, glass) = {
            let mut state = self.state.borrow_mut();
            state.hover = HoverTarget::None;
            state.scroll_y = 0;
            state.visible = true;
            (
                !ThemeColors::for_pref(state.config.theme, state.config.accent).light,
                state.config.glass_effect,
            )
        };
        apply_dwm_style(self.hwnd, dark, glass);
        reposition_popup_hwnd(self.hwnd, &self.state, true);
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    pub fn hide(&mut self) {
        {
            let mut state = self.state.borrow_mut();
            state.visible = false;
            state.last_hidden_at = Instant::now();
        }
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Drop for PopupWindow {
    fn drop(&mut self) {
        if !self.hwnd.is_null() && unsafe { IsWindow(self.hwnd) != 0 } {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
        }
    }
}

fn expanded_extra(device: &DeviceBattery) -> i32 {
    156 + if device.battery_parts.is_some() {
        20
    } else {
        0
    }
}

fn compute_popup_size(state: &PopupState, dpi: u32, max_h_limit: i32) -> (i32, i32) {
    let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
    let width = s(368);
    match state.view {
        PopupView::Devices => {
            let header_h = s(48);
            let footer_h = s(42);
            let pad_v = s(12);
            let card_h = s(92);
            let gap = s(8);
            let count = state.devices.len();
            let body_h = if count == 0 {
                s(84)
            } else {
                let sum_cards: i32 = state
                    .devices
                    .iter()
                    .map(|d| {
                        if state.expanded_device_id.as_deref() == Some(d.id.as_str()) {
                            card_h + s(expanded_extra(d))
                        } else {
                            card_h
                        }
                    })
                    .sum();
                sum_cards + ((count as i32 - 1).max(0)) * gap
            };
            let cap = s(740).min(max_h_limit.max(1));
            let total_h = (header_h + pad_v + body_h + pad_v + footer_h).min(cap);
            (width, total_h)
        }
        PopupView::Settings => (
            width,
            settings_content_height(state, &s).min(max_h_limit.max(1)),
        ),
    }
}

fn settings_content_height(state: &PopupState, s: &impl Fn(i32) -> i32) -> i32 {
    let extra_mon = match state.monitor_count {
        0 | 1 => 0,
        2..=4 => s(34),
        _ => s(64),
    };
    let extra_hidden = if state.config.hidden_devices.is_empty() {
        0
    } else {
        s(34)
    };
    match state.settings_tab {
        SettingsTab::Appearance => s(718) + extra_mon,
        SettingsTab::Notifications => s(382),
        SettingsTab::System => s(412) + extra_hidden,
    }
}

fn compute_popup_rect_pos(
    wa: RECT,
    pt: POINT,
    cur_rect: Option<RECT>,
    w: i32,
    h: i32,
    margin: i32,
    use_cursor: bool,
) -> (i32, i32) {
    let min_x = wa.left + margin;
    let max_x = (wa.right - w - margin).max(min_x);
    let min_y = wa.top + margin;
    let max_y = (wa.bottom - h - margin).max(min_y);

    let x = if use_cursor {
        (pt.x - w / 2).clamp(min_x, max_x)
    } else {
        cur_rect
            .map(|r| r.left)
            .unwrap_or(max_x)
            .clamp(min_x, max_x)
    };
    let anchor_top = if use_cursor {
        pt.y < (wa.top + wa.bottom) / 2
    } else {
        cur_rect.is_some_and(|r| r.top - wa.top < wa.bottom - r.bottom)
    };
    let y = if anchor_top { min_y } else { max_y };
    (x, y)
}

fn reposition_popup_hwnd(hwnd: HWND, state: &RefCell<PopupState>, use_cursor: bool) {
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        let margin = ((12.0 * dpi as f32) / 96.0).round() as i32;

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);

        let hmon = if use_cursor {
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
        };
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return;
        }
        let wa = mi.rcWork;
        let max_h_limit = wa.bottom - wa.top - margin * 2;
        let Ok(mut state_ref) = state.try_borrow_mut() else {
            return;
        };
        let (w, h) = compute_popup_size(&state_ref, dpi, max_h_limit);
        if use_cursor {
            state_ref.anchor_top = Some(pt.y < wa.top + (wa.bottom - wa.top) / 2);
        }
        let preferred_edge = state_ref.anchor_top;
        drop(state_ref);
        let w = w.min((wa.right - wa.left - margin * 2).max(1));

        let mut cur_rc: RECT = zeroed();
        let cur_opt =
            (windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut cur_rc) != 0)
                .then_some(cur_rc);
        let (x, inferred_y) = compute_popup_rect_pos(wa, pt, cur_opt, w, h, margin, use_cursor);
        let y = match preferred_edge {
            Some(true) => wa.top + margin,
            Some(false) => (wa.bottom - h - margin).max(wa.top + margin),
            None => inferred_y,
        };

        if cur_opt.is_none_or(|r| {
            r.left != x || r.top != y || r.right - r.left != w || r.bottom - r.top != h
        }) {
            MoveWindow(hwnd, x, y, w, h, 0);
        }
        InvalidateRect(hwnd, null(), 0);
    }
}

fn apply_dwm_style(hwnd: HWND, dark: bool, glass: bool) {
    unsafe {
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if glass {
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_LAYERED as i32);
            SetLayeredWindowAttributes(hwnd, 0, 232, LWA_ALPHA);
        } else {
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style & !(WS_EX_LAYERED as i32));
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
        let backdrop: i32 = if glass { 3 } else { 1 };
        DwmSetWindowAttribute(
            hwnd,
            38u32, // DWMWA_SYSTEMBACKDROP_TYPE (3 = Acrylic, 1 = None)
            (&backdrop as *const i32) as *const _,
            size_of::<i32>() as u32,
        );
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
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<PopupState> };
    if state_ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state_cell = unsafe { &*state_ptr };
    if msg == WM_APP_POPUP_LAYOUT {
        reposition_popup_hwnd(hwnd, state_cell, false);
        return 0;
    }
    if msg == WM_DPICHANGED {
        unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
        return 0;
    }
    let Ok(mut state) = state_cell.try_borrow_mut() else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    let state = &mut *state;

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
                if state.view == PopupView::Settings {
                    state.view = PopupView::Devices;
                    state.scroll_y = 0;
                    state.hover = HoverTarget::None;
                    unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
                } else {
                    state.visible = false;
                    state.last_hidden_at = Instant::now();
                    unsafe {
                        ShowWindow(hwnd, SW_HIDE);
                    }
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
                HoverTarget::SettingsBtn => {
                    state.view = PopupView::Settings;
                    state.scroll_y = 0;
                    state.hover = HoverTarget::None;
                    unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
                }
                HoverTarget::BackBtn => {
                    state.view = PopupView::Devices;
                    state.scroll_y = 0;
                    state.hover = HoverTarget::None;
                    unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
                }
                HoverTarget::MultiToggle => unsafe {
                    PostMessageW(state.owner_hwnd, WM_APP_POPUP_TOGGLE_BAR, 0, 0);
                },
                HoverTarget::CardUp(idx) => post_device_action(state, idx, CMD_DEV_UP_BASE),
                HoverTarget::CardDown(idx) => post_device_action(state, idx, CMD_DEV_DOWN_BASE),
                HoverTarget::CardRename(idx) => {
                    post_device_action(state, idx, CMD_DEV_RENAME_BASE);
                    state.visible = false;
                    state.last_hidden_at = Instant::now();
                    unsafe {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                }
                HoverTarget::CardIcon(idx) => post_device_action(state, idx, CMD_DEV_ICON_BASE),
                HoverTarget::CardHide(idx) => post_device_action(state, idx, CMD_DEV_HIDE_BASE),
                HoverTarget::CardThresh(idx) => post_device_action(state, idx, CMD_DEV_THRESH_BASE),
                HoverTarget::CardExpand(idx) => {
                    if let Some(device_id) = state.painted_device_ids.get(idx) {
                        if state.expanded_device_id.as_deref() == Some(device_id.as_str()) {
                            state.expanded_device_id = None;
                        } else {
                            state.expanded_device_id = Some(device_id.clone());
                        }
                        state.hover = HoverTarget::None;
                        unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
                    }
                }
                HoverTarget::CardDetail(idx, cmd) => post_device_action(state, idx, cmd),
                HoverTarget::ChartRange => {
                    state.show_week = !state.show_week;
                    unsafe { InvalidateRect(hwnd, null(), 0) };
                }
                HoverTarget::SettingsTab(tab) => {
                    if state.settings_tab != tab {
                        state.settings_tab = tab;
                        state.scroll_y = 0;
                        state.hover = HoverTarget::None;
                        unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
                    }
                }
                HoverTarget::Card(idx) => {
                    state.clicked_pin_id = state.painted_device_ids.get(idx).cloned();
                    unsafe {
                        PostMessageW(state.owner_hwnd, WM_APP_POPUP_PIN_DEVICE, idx, 0);
                    }
                }
                HoverTarget::SettingItem(idx) => {
                    if let Some(hit) = state.setting_hits.get(idx) {
                        let cmd = hit.cmd_id;
                        if hit.hides_popup {
                            state.visible = false;
                            state.last_hidden_at = Instant::now();
                            unsafe {
                                ShowWindow(hwnd, SW_HIDE);
                            }
                        }
                        unsafe {
                            PostMessageW(state.owner_hwnd, WM_APP_POPUP_COMMAND, cmd as usize, 0);
                        }
                    }
                }
                HoverTarget::None => {}
            }
            0
        }
        WM_MOUSEWHEEL => {
            if state.max_scroll_y > 0 {
                let delta = ((wparam >> 16) as u16 as i16) as i32;
                let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
                let step = ((36.0 * dpi as f32) / 96.0).round() as i32;
                let next = (state.scroll_y - (delta * step) / 120).clamp(0, state.max_scroll_y);
                if next != state.scroll_y {
                    state.scroll_y = next;
                    state.hover = HoverTarget::None;
                    unsafe {
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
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

fn post_device_action(state: &mut PopupState, index: usize, command: u32) {
    if let Some(device_id) = state.painted_device_ids.get(index)
        && unsafe { PostMessageW(state.owner_hwnd, WM_APP_POPUP_DEVICE_ACTION, 0, 0) } != 0
    {
        state.device_actions.push_back((command, device_id.clone()));
    }
}

fn hit_test(state: &PopupState, x: i32, y: i32) -> HoverTarget {
    match state.view {
        PopupView::Devices => {
            if pt_in_rect(&state.refresh_rect, x, y) {
                return HoverTarget::RefreshBtn;
            }
            if pt_in_rect(&state.settings_rect, x, y) {
                return HoverTarget::SettingsBtn;
            }
            if !state.config.hide_tray_icons && pt_in_rect(&state.bar_toggle_rect, x, y) {
                return HoverTarget::MultiToggle;
            }
            if y < state.cards_clip_top || y >= state.cards_clip_bottom {
                return HoverTarget::None;
            }
            for (rect, index, command) in &state.detail_hits {
                if pt_in_rect(rect, x, y) {
                    return HoverTarget::CardDetail(*index, *command);
                }
            }
            if state.chart_range_rect.is_some_and(|r| pt_in_rect(&r, x, y)) {
                return HoverTarget::ChartRange;
            }
            for i in 0..state.card_rects.len() {
                if let Some(Some(r)) = state.card_up_rects.get(i)
                    && pt_in_rect(r, x, y)
                {
                    return HoverTarget::CardUp(i);
                }
                if let Some(Some(r)) = state.card_down_rects.get(i)
                    && pt_in_rect(r, x, y)
                {
                    return HoverTarget::CardDown(i);
                }
                if let Some(Some(r)) = state.card_rename_rects.get(i)
                    && pt_in_rect(r, x, y)
                {
                    return HoverTarget::CardRename(i);
                }
                if let Some(Some(r)) = state.card_thresh_rects.get(i)
                    && pt_in_rect(r, x, y)
                {
                    return HoverTarget::CardThresh(i);
                }
                if let Some(Some(r)) = state.card_expand_rects.get(i)
                    && pt_in_rect(r, x, y)
                {
                    return HoverTarget::CardExpand(i);
                }
                if let Some(Some(r)) = state.card_hide_rects.get(i)
                    && pt_in_rect(r, x, y)
                {
                    return HoverTarget::CardHide(i);
                }
                if let Some(Some(r)) = state.card_icon_rects.get(i)
                    && pt_in_rect(r, x, y)
                {
                    return HoverTarget::CardIcon(i);
                }
                if pt_in_rect(&state.card_rects[i], x, y) {
                    return HoverTarget::Card(i);
                }
            }
            HoverTarget::None
        }
        PopupView::Settings => {
            if pt_in_rect(&state.back_rect, x, y) {
                return HoverTarget::BackBtn;
            }
            for (i, tab) in [
                SettingsTab::Appearance,
                SettingsTab::Notifications,
                SettingsTab::System,
            ]
            .into_iter()
            .enumerate()
            {
                if pt_in_rect(&state.tab_rects[i], x, y) {
                    return HoverTarget::SettingsTab(tab);
                }
            }
            for (i, hit) in state.setting_hits.iter().enumerate() {
                if pt_in_rect(&hit.rect, x, y) {
                    return HoverTarget::SettingItem(i);
                }
            }
            HoverTarget::None
        }
    }
}

fn create_ui_font(
    face: &str,
    height_px: i32,
    weight: i32,
) -> windows_sys::Win32::Graphics::Gdi::HFONT {
    crate::font::create(face, height_px, weight, CLEARTYPE_QUALITY as u32)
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

/// Pick the largest font size at or below `size_px` whose width for `text` fits
/// `available_px`, shrinking no further than `min_px`. Returns `size_px` when the
/// metrics cannot be read, so a measurement failure never changes the layout.
fn fit_text_size(
    hdc: HDC,
    face: &str,
    size_px: i32,
    weight: i32,
    text: &str,
    available_px: i32,
) -> i32 {
    let wide = to_wide(text);
    let len = (wide.len() - 1) as i32;
    let min_px = META_SHRINK_FLOOR_PX.min(size_px).max(1);
    let available = available_px.max(1);
    if len <= 0 || size_px <= min_px {
        return size_px;
    }
    unsafe {
        let mut px = size_px;
        let font = create_ui_font(face, px, weight);
        let old = SelectObject(hdc, font);
        while px > min_px {
            let mut measured: SIZE = zeroed();
            if GetTextExtentPoint32W(hdc, wide.as_ptr(), len, &mut measured) == 0
                || measured.cx <= available
            {
                break;
            }
            let scaled =
                (i64::from(px) * i64::from(available) / i64::from(measured.cx.max(1))) as i32;
            px = scaled.clamp(min_px, px - 1);
        }
        SelectObject(hdc, old);
        DeleteObject(font);
        px
    }
}

/// Draw a single line, shrinking the font when the text is wider than the slot,
/// so localized strings stay fully readable instead of ending in an ellipsis.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_text_fitted(
    hdc: HDC,
    face: &str,
    size_px: i32,
    weight: i32,
    text: &str,
    rect: &mut RECT,
    color: COLORREF,
    flags: u32,
) {
    let available = rect.right - rect.left;
    let px = fit_text_size(hdc, face, size_px, weight, text, available);
    unsafe {
        let font = create_ui_font(face, px, weight);
        let old = SelectObject(hdc, font);
        draw_text(hdc, text, rect, color, flags & !DT_END_ELLIPSIS);
        SelectObject(hdc, old);
        DeleteObject(font);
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

unsafe fn draw_fluent_toggle(
    hdc: HDC,
    r: &RECT,
    is_on: bool,
    hovered: bool,
    theme: &ThemeColors,
    s: &impl Fn(i32) -> i32,
) {
    let h = r.bottom - r.top;
    let fill = if is_on {
        theme.accent
    } else if hovered {
        theme.btn_hover
    } else {
        theme.track_bg
    };
    let border = if is_on { None } else { Some(theme.text_muted) };
    unsafe {
        draw_round_box(hdc, r, h, fill, border);
        let pad = s(3);
        let knob_d = (h - pad * 2).max(s(8));
        let knob_x = if is_on {
            r.right - pad - knob_d
        } else {
            r.left + pad
        };
        let knob_col = if is_on {
            rgb(255, 255, 255)
        } else if theme.light {
            rgb(90, 90, 100)
        } else {
            rgb(210, 212, 222)
        };
        let brush = CreateSolidBrush(knob_col);
        let pen = CreatePen(PS_SOLID, 1, knob_col);
        let old_b = SelectObject(hdc, brush);
        let old_p = SelectObject(hdc, pen);
        Ellipse(
            hdc,
            knob_x,
            r.top + pad,
            knob_x + knob_d,
            r.top + pad + knob_d,
        );
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        DeleteObject(brush);
        DeleteObject(pen);
    }
}

unsafe fn draw_pill_btn(
    hdc: HDC,
    r: &RECT,
    label: &str,
    active: bool,
    hovered: bool,
    theme: &ThemeColors,
    s: &impl Fn(i32) -> i32,
) {
    let bg = if active {
        theme.pill_active_bg
    } else if hovered {
        theme.btn_hover
    } else {
        theme.pill_bg
    };
    let fg = if active {
        theme.pill_active_fg
    } else {
        theme.text_primary
    };
    unsafe {
        draw_round_box(hdc, r, s(7), bg, None);
        let mut txt_rc = *r;
        draw_text(
            hdc,
            label,
            &mut txt_rc,
            fg,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

unsafe fn draw_sparkline(
    hdc: HDC,
    r: &RECT,
    points: &[u8],
    color: COLORREF,
    theme: &ThemeColors,
    s: &impl Fn(i32) -> i32,
) {
    if points.len() < 2 {
        return;
    }
    unsafe {
        draw_round_box(hdc, r, s(4), theme.track_bg, None);
        let pad_x = s(4);
        let pad_y = s(3);
        let w = (r.right - r.left - pad_x * 2).max(4);
        let h = (r.bottom - r.top - pad_y * 2).max(4);
        let min_p = points.iter().copied().min().unwrap_or(0).saturating_sub(5);
        let max_p = (points.iter().copied().max().unwrap_or(100) + 5).min(100);
        let span = (max_p.saturating_sub(min_p)).max(10) as f32;

        let pen = CreatePen(PS_SOLID, s(2).max(1), color);
        let old_p = SelectObject(hdc, pen);
        let n = points.len();
        for (i, &val) in points.iter().enumerate() {
            let px = r.left + pad_x + ((i as f32 / (n - 1) as f32) * w as f32).round() as i32;
            let norm = ((val.saturating_sub(min_p)) as f32 / span).clamp(0.0, 1.0);
            let py = r.bottom - pad_y - (norm * h as f32).round() as i32;
            if i == 0 {
                MoveToEx(hdc, px, py, null_mut());
            } else {
                LineTo(hdc, px, py);
            }
        }
        SelectObject(hdc, old_p);
        DeleteObject(pen);
    }
}

unsafe fn draw_detail_chart(
    hdc: HDC,
    r: &RECT,
    points: &[(u64, u8)],
    time_window: (u64, u64),
    color: COLORREF,
    theme: &ThemeColors,
    s: &impl Fn(i32) -> i32,
) {
    unsafe {
        draw_round_box(hdc, r, s(6), theme.track_bg, Some(theme.card_border));
        let pad_x = s(8);
        let pad_y = s(8);
        let cw = (r.right - r.left - pad_x * 2).max(10);
        let ch = (r.bottom - r.top - pad_y * 2).max(10);

        // Faint 50% guide line
        let guide_pen = CreatePen(PS_SOLID, 1, theme.divider);
        let old_p = SelectObject(hdc, guide_pen);
        let mid_y = r.top + pad_y + ch / 2;
        MoveToEx(hdc, r.left + pad_x, mid_y, null_mut());
        LineTo(hdc, r.right - pad_x, mid_y);
        SelectObject(hdc, old_p);
        DeleteObject(guide_pen);

        if !points.is_empty() {
            let pen = CreatePen(PS_SOLID, s(2).max(2), color);
            let old_p = SelectObject(hdc, pen);
            let (now, span) = time_window;
            let start = now.saturating_sub(span);
            let mut last_px = r.left + pad_x;
            let mut last_py = r.bottom - pad_y;
            for (i, &(at, val)) in points.iter().enumerate() {
                let elapsed = at.saturating_sub(start).min(span);
                let px = r.left
                    + pad_x
                    + ((elapsed as f64 / span as f64) * f64::from(cw)).round() as i32;
                let norm = (val.min(100) as f32 / 100.0).clamp(0.0, 1.0);
                let py = r.bottom - pad_y - (norm * ch as f32).round() as i32;
                if i == 0 {
                    MoveToEx(hdc, px, py, null_mut());
                } else {
                    LineTo(hdc, px, py);
                }
                last_px = px;
                last_py = py;
            }
            SelectObject(hdc, old_p);
            DeleteObject(pen);

            let dot_r = s(3).max(2);
            let brush = CreateSolidBrush(color);
            let dpen = CreatePen(PS_SOLID, 1, color);
            let ob = SelectObject(hdc, brush);
            let op = SelectObject(hdc, dpen);
            Ellipse(
                hdc,
                last_px - dot_r,
                last_py - dot_r,
                last_px + dot_r,
                last_py + dot_r,
            );
            SelectObject(hdc, ob);
            SelectObject(hdc, op);
            DeleteObject(brush);
            DeleteObject(dpen);
        }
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
        let null_brush = GetStockObject(HOLLOW_BRUSH);
        let old_p = SelectObject(hdc, pen);
        let old_b = SelectObject(hdc, null_brush);

        match kind {
            DeviceKind::Mouse => {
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
                MoveToEx(hdc, cx - s(4), cy - s(4), null_mut());
                LineTo(hdc, cx + s(4), cy + s(4));
                LineTo(hdc, cx, cy + s(8));
                LineTo(hdc, cx, cy - s(8));
                LineTo(hdc, cx + s(4), cy - s(4));
                LineTo(hdc, cx - s(4), cy + s(4));
            }
            DeviceKind::Laptop => {
                RoundRect(hdc, cx - s(7), cy - s(6), cx + s(7), cy + s(3), s(2), s(2));
                MoveToEx(hdc, cx - s(9), cy + s(5), null_mut());
                LineTo(hdc, cx + s(9), cy + s(5));
            }
            DeviceKind::Ups => {
                RoundRect(hdc, cx - s(6), cy - s(8), cx + s(6), cy + s(8), s(3), s(3));
                MoveToEx(hdc, cx + s(1), cy - s(4), null_mut());
                LineTo(hdc, cx - s(2), cy);
                LineTo(hdc, cx + s(2), cy);
                LineTo(hdc, cx - s(1), cy + s(4));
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
        GetClientRect(hwnd, &mut rc);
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
        let theme = ThemeColors::for_pref(state.config.theme, state.config.accent);

        let bg_brush = CreateSolidBrush(theme.bg);
        FillRect(mem_dc, &rc, bg_brush);
        DeleteObject(bg_brush);

        match state.view {
            PopupView::Devices => paint_devices_view(mem_dc, w, h, &s, &theme, state),
            PopupView::Settings => paint_settings_view(mem_dc, w, h, &s, &theme, state),
        }

        BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(mem_bmp);
        DeleteDC(mem_dc);
        EndPaint(hwnd, &ps);
    }
}

unsafe fn paint_devices_view(
    mem_dc: HDC,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) {
    unsafe {
        let font_title = create_ui_font(&state.config.ui_font, s(15), FW_SEMIBOLD as i32);
        let font_name = create_ui_font(&state.config.ui_font, s(14), FW_SEMIBOLD as i32);
        let font_pct = create_ui_font(&state.config.ui_font, s(18), FW_BOLD as i32);
        let font_sub = create_ui_font(&state.config.ui_font, s(12), FW_NORMAL as i32);
        let font_small = create_ui_font(&state.config.ui_font, s(11), FW_NORMAL as i32);
        let font_sym = create_ui_font(crate::font::DEFAULT_FACE, s(15), FW_SEMIBOLD as i32);

        let pad_x = s(14);
        let header_h = s(48);

        let old_font = SelectObject(mem_dc, font_title);
        let mut title_rc = RECT {
            left: pad_x,
            top: s(10),
            right: w - s(84),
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

        // Settings gear button
        let sbtn = RECT {
            left: w - pad_x - s(28),
            top: s(10),
            right: w - pad_x,
            bottom: s(38),
        };
        state.settings_rect = sbtn;
        if state.hover == HoverTarget::SettingsBtn {
            draw_round_box(mem_dc, &sbtn, s(8), theme.btn_hover, None);
        }
        SelectObject(mem_dc, font_sym);
        let mut sbtn_txt = sbtn;
        draw_text(
            mem_dc,
            "⚙",
            &mut sbtn_txt,
            theme.text_primary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Refresh button
        let rbtn = RECT {
            left: sbtn.left - s(32),
            top: s(10),
            right: sbtn.left - s(4),
            bottom: s(38),
        };
        state.refresh_rect = rbtn;
        if state.hover == HoverTarget::RefreshBtn {
            draw_round_box(mem_dc, &rbtn, s(8), theme.btn_hover, None);
        }
        let mut rbtn_txt = rbtn;
        draw_text(
            mem_dc,
            "↻",
            &mut rbtn_txt,
            theme.text_primary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Divider
        let div_brush = CreateSolidBrush(theme.divider);
        let div_rc = RECT {
            left: pad_x,
            top: header_h - 1,
            right: w - pad_x,
            bottom: header_h,
        };
        FillRect(mem_dc, &div_rc, div_brush);

        // Device cards (clipped & scrollable between header and footer)
        let footer_top = h - s(42);
        state.cards_clip_top = header_h;
        state.cards_clip_bottom = footer_top;
        state.card_rects.clear();
        state.painted_device_ids.clear();
        state.detail_hits.clear();
        state.chart_range_rect = None;
        state.card_icon_rects.clear();
        state.card_up_rects.clear();
        state.card_down_rects.clear();
        state.card_rename_rects.clear();
        state.card_thresh_rects.clear();
        state.card_expand_rects.clear();
        state.card_hide_rects.clear();
        let card_h = s(92);
        let gap = s(8);
        let dev_count = state.devices.len();
        let total_cards_h = if dev_count == 0 {
            s(78)
        } else {
            let sum_h: i32 = state
                .devices
                .iter()
                .map(|d| {
                    if state.expanded_device_id.as_deref() == Some(d.id.as_str()) {
                        card_h + s(expanded_extra(d))
                    } else {
                        card_h
                    }
                })
                .sum();
            sum_h + ((dev_count as i32 - 1).max(0)) * gap
        };
        let viewport_h = (footer_top - header_h - s(24)).max(s(40));
        state.max_scroll_y = (total_cards_h - viewport_h).max(0);
        state.scroll_y = state.scroll_y.clamp(0, state.max_scroll_y);

        let saved_dc = SaveDC(mem_dc);
        IntersectClipRect(mem_dc, 0, header_h, w, footer_top);
        let mut y = header_h + s(12) - state.scroll_y;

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
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        } else {
            let pinned_id = state.config.pinned_device_id.as_deref();
            for (idx, dev) in state.devices.iter().enumerate() {
                let is_expanded = state.expanded_device_id.as_deref() == Some(dev.id.as_str());
                let this_card_h = if is_expanded {
                    card_h + s(expanded_extra(dev))
                } else {
                    card_h
                };
                let card_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + this_card_h,
                };
                state.card_rects.push(card_rc);
                state.painted_device_ids.push(dev.id.clone());

                let is_pinned = pinned_id == Some(dev.id.as_str());
                let is_hovered = matches!(
                    state.hover,
                    HoverTarget::Card(i)
                        | HoverTarget::CardIcon(i)
                        | HoverTarget::CardUp(i)
                        | HoverTarget::CardDown(i)
                        | HoverTarget::CardRename(i)
                        | HoverTarget::CardThresh(i)
                        | HoverTarget::CardExpand(i)
                        | HoverTarget::CardHide(i) if i == idx
                );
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

                let icon_box = RECT {
                    left: card_rc.left + s(10),
                    top: card_rc.top + s(11),
                    right: card_rc.left + s(46),
                    bottom: card_rc.top + s(47),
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
                let icon_border = if state.hover == HoverTarget::CardIcon(idx) {
                    Some(rgb(kr, kg, kb))
                } else {
                    None
                };
                draw_round_box(mem_dc, &icon_box, s(8), badge_bg, icon_border);
                state
                    .card_icon_rects
                    .push(dev.has_stable_identity().then_some(icon_box));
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
                    top: card_rc.top + s(8),
                    right: card_rc.right - s(66),
                    bottom: card_rc.top + s(28),
                };
                draw_text(
                    mem_dc,
                    &dev.name,
                    &mut name_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Subtitle with prominent ETA / status
                let mut sub = format!(
                    "{} · {}",
                    connection_label(dev.connection),
                    device_kind_label(dev.kind)
                );
                let sub_col = match dev.status {
                    ChargeStatus::Charging => {
                        sub.push_str(" · ⚡ ");
                        if let Some(eta) = dev.eta_minutes {
                            sub.push_str(&format_charge_eta(eta));
                        } else {
                            sub.push_str(s_tr.charging);
                        }
                        theme.accent
                    }
                    ChargeStatus::Full => {
                        sub.push_str(" · ✓ ");
                        sub.push_str(s_tr.full);
                        theme.eta_fg
                    }
                    ChargeStatus::Sleeping => {
                        sub.push_str(" · ");
                        sub.push_str(s_tr.sleeping);
                        theme.text_secondary
                    }
                    ChargeStatus::Discharging => {
                        if let Some(eta) = dev.eta_minutes {
                            sub.push_str(" · ");
                            sub.push_str(&format_eta(eta));
                            match eta {
                                BatteryEta::Measured(_) => theme.eta_fg,
                                BatteryEta::Estimated(_) => theme.text_secondary,
                            }
                        } else {
                            sub.push_str(" · ");
                            sub.push_str(s_tr.eta_measuring);
                            theme.text_secondary
                        }
                    }
                    ChargeStatus::Disconnected | ChargeStatus::Paused => {
                        sub.push_str(" · ");
                        sub.push_str(if dev.status == ChargeStatus::Paused {
                            s_tr.polling_paused
                        } else {
                            s_tr.device_disconnected
                        });
                        theme.text_secondary
                    }
                    ChargeStatus::Unknown => theme.text_secondary,
                };
                if is_pinned {
                    sub.push_str(" · ★");
                }
                SelectObject(mem_dc, font_sub);
                let mut sub_rc = RECT {
                    left: icon_box.right + s(10),
                    top: card_rc.top + s(28),
                    right: card_rc.right - s(66),
                    bottom: card_rc.top + s(46),
                };
                draw_text(
                    mem_dc,
                    &sub,
                    &mut sub_rc,
                    sub_col,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Percentage
                SelectObject(mem_dc, font_pct);
                let pct_str = match dev.percent {
                    Some(p) => format_percent(p),
                    None => "—".to_string(),
                };
                let mut pct_rc = RECT {
                    left: card_rc.right - s(66),
                    top: card_rc.top + s(10),
                    right: card_rc.right - s(12),
                    bottom: card_rc.top + s(40),
                };
                draw_text(
                    mem_dc,
                    &pct_str,
                    &mut pct_rc,
                    bar_color,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                );

                // Progress bar + optional mini sparkline
                let has_spark = dev.history_points.len() >= 2;
                let spark_w = if has_spark { s(72) } else { 0 };
                let bar_right = if has_spark {
                    card_rc.right - s(12) - spark_w - s(8)
                } else {
                    card_rc.right - s(12)
                };
                let bar_rc = RECT {
                    left: card_rc.left + s(12),
                    top: card_rc.top + s(55),
                    right: bar_right,
                    bottom: card_rc.top + s(61),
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

                if has_spark {
                    let spark_rc = RECT {
                        left: card_rc.right - s(12) - spark_w,
                        top: card_rc.top + s(50),
                        right: card_rc.right - s(12),
                        bottom: card_rc.top + s(66),
                    };
                    draw_sparkline(mem_dc, &spark_rc, &dev.history_points, bar_color, theme, s);
                }

                // Bottom micro-meta row: "Since charge: X · ~1.3%/h" + quick actions (thresh, ↑, ↓, ✎)
                SelectObject(mem_dc, font_small);
                let rate_stats = if dev.status == ChargeStatus::Discharging
                    && let Some(pct) = dev.percent
                    && let Some(eta) = dev.eta_minutes
                    && pct > 0
                {
                    let eta_mins = match eta {
                        BatteryEta::Measured(m) | BatteryEta::Estimated(m) => m,
                    };
                    if eta_mins > 0 {
                        let drain_hr = (pct as f64) / (eta_mins as f64 / 60.0);
                        let full_hrs = (100.0 / drain_hr).round() as u32;
                        Some((drain_hr, full_hrs))
                    } else {
                        None
                    }
                } else {
                    None
                };
                let meta_text = match (dev.since_charge_mins, rate_stats) {
                    (Some(since_m), Some((drain_hr, _))) => Some(format!(
                        "{}: {} · ~{:.1}{}",
                        s_tr.since_charge_prefix,
                        format_duration_short(since_m),
                        drain_hr,
                        s_tr.rate_per_hour_suffix
                    )),
                    (Some(since_m), None) => Some(format!(
                        "{}: {}",
                        s_tr.since_charge_prefix,
                        format_duration_short(since_m)
                    )),
                    (None, Some((drain_hr, full_hrs))) => Some(format!(
                        "~{:.1}{} · ~{} {}",
                        drain_hr, s_tr.rate_per_hour_suffix, full_hrs, s_tr.life_suffix
                    )),
                    (None, None) => None,
                };
                // Quick actions (Rename, Down, Up)
                let btn_sz = s(20);
                let ren_rc = RECT {
                    left: card_rc.right - s(12) - btn_sz,
                    top: card_rc.top + s(68),
                    right: card_rc.right - s(12),
                    bottom: card_rc.top + s(68) + btn_sz,
                };
                if state.hover == HoverTarget::CardRename(idx) {
                    draw_round_box(mem_dc, &ren_rc, s(4), theme.btn_hover, None);
                }
                let mut r_txt = ren_rc;
                draw_text(
                    mem_dc,
                    "✎",
                    &mut r_txt,
                    theme.text_muted,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                state
                    .card_rename_rects
                    .push(dev.has_stable_identity().then_some(ren_rc));

                if dev.has_stable_identity() && idx + 1 < dev_count {
                    let dn_rc = RECT {
                        left: ren_rc.left - s(2) - btn_sz,
                        top: ren_rc.top,
                        right: ren_rc.left - s(2),
                        bottom: ren_rc.bottom,
                    };
                    if state.hover == HoverTarget::CardDown(idx) {
                        draw_round_box(mem_dc, &dn_rc, s(4), theme.btn_hover, None);
                    }
                    let mut d_txt = dn_rc;
                    draw_text(
                        mem_dc,
                        "↓",
                        &mut d_txt,
                        theme.text_muted,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    state.card_down_rects.push(Some(dn_rc));
                } else {
                    state.card_down_rects.push(None);
                }

                if idx > 0 {
                    let prev_left = state
                        .card_down_rects
                        .last()
                        .and_then(|o| o.map(|r| r.left))
                        .unwrap_or(ren_rc.left);
                    let up_rc = RECT {
                        left: prev_left - s(2) - btn_sz,
                        top: ren_rc.top,
                        right: prev_left - s(2),
                        bottom: ren_rc.bottom,
                    };
                    if state.hover == HoverTarget::CardUp(idx) {
                        draw_round_box(mem_dc, &up_rc, s(4), theme.btn_hover, None);
                    }
                    let mut u_txt = up_rc;
                    draw_text(
                        mem_dc,
                        "↑",
                        &mut u_txt,
                        theme.text_muted,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    state.card_up_rects.push(Some(up_rc));
                } else {
                    state.card_up_rects.push(None);
                }

                // Per-device alert threshold pill (left of Up/Down/Rename)
                let leftmost = state
                    .card_up_rects
                    .last()
                    .and_then(|o| o.map(|r| r.left))
                    .or_else(|| state.card_down_rects.last().and_then(|o| o.map(|r| r.left)))
                    .unwrap_or(ren_rc.left);
                let th_w = s(32);
                let th_rc = RECT {
                    left: leftmost - s(4) - th_w,
                    top: ren_rc.top + s(1),
                    right: leftmost - s(4),
                    bottom: ren_rc.bottom - s(1),
                };
                let is_custom_th = state.config.device_thresholds.contains_key(&dev.id);
                let th_val = state.config.low_threshold_for(&dev.id);
                let th_bg = if is_custom_th {
                    theme.pill_active_bg
                } else if state.hover == HoverTarget::CardThresh(idx) {
                    theme.btn_hover
                } else {
                    theme.pill_bg
                };
                let th_fg = if is_custom_th {
                    theme.pill_active_fg
                } else {
                    theme.text_muted
                };
                draw_round_box(mem_dc, &th_rc, s(5), th_bg, None);
                let mut th_txt = th_rc;
                draw_text(
                    mem_dc,
                    &format_percent(th_val),
                    &mut th_txt,
                    th_fg,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                state
                    .card_thresh_rects
                    .push(dev.has_stable_identity().then_some(th_rc));

                let exp_rc = RECT {
                    left: th_rc.left - s(4) - btn_sz,
                    top: ren_rc.top,
                    right: th_rc.left - s(4),
                    bottom: ren_rc.bottom,
                };
                if state.hover == HoverTarget::CardExpand(idx) {
                    draw_round_box(mem_dc, &exp_rc, s(4), theme.btn_hover, None);
                }
                let mut e_txt = exp_rc;
                draw_text(
                    mem_dc,
                    if is_expanded { "▴" } else { "▾" },
                    &mut e_txt,
                    if is_expanded {
                        theme.accent
                    } else {
                        theme.text_muted
                    },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                state.card_expand_rects.push(Some(exp_rc));

                let hide_rc = RECT {
                    left: exp_rc.left - s(2) - btn_sz,
                    top: ren_rc.top,
                    right: exp_rc.left - s(2),
                    bottom: ren_rc.bottom,
                };
                if state.hover == HoverTarget::CardHide(idx) {
                    draw_round_box(mem_dc, &hide_rc, s(4), theme.btn_hover, None);
                }
                let mut h_txt = hide_rc;
                draw_text(
                    mem_dc,
                    "✕",
                    &mut h_txt,
                    if state.hover == HoverTarget::CardHide(idx) {
                        rgb(248, 113, 113)
                    } else {
                        theme.text_muted
                    },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                state
                    .card_hide_rects
                    .push(dev.has_stable_identity().then_some(hide_rc));

                // Meta row spans up to the leftmost quick action so long localized
                // strings get the whole remaining width instead of a fixed guess.
                if let Some(meta) = meta_text {
                    let mut meta_rc = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(68),
                        right: hide_rc.left - s(6),
                        bottom: card_rc.top + s(88),
                    };
                    draw_text_fitted(
                        mem_dc,
                        &state.config.ui_font,
                        s(11),
                        FW_NORMAL as i32,
                        &meta,
                        &mut meta_rc,
                        theme.text_muted,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                }

                if is_expanded {
                    let sep_rc = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(94),
                        right: card_rc.right - s(12),
                        bottom: card_rc.top + s(95),
                    };
                    FillRect(mem_dc, &sep_rc, div_brush);

                    let stats = state.device_stats.get(&dev.id);
                    let span = if state.show_week {
                        SEVEN_DAYS_SECS
                    } else {
                        ONE_DAY_SECS
                    };
                    let (pts, now) = stats.map_or((&[][..], 0), |st| {
                        let points = if state.show_week {
                            &st.samples_7d
                        } else {
                            &st.samples_24h
                        };
                        (points.as_slice(), st.sampled_at_unix)
                    });
                    let chart_rc = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(100),
                        right: card_rc.right - s(12),
                        bottom: card_rc.top + s(166),
                    };
                    draw_detail_chart(mem_dc, &chart_rc, pts, (now, span), bar_color, theme, s);
                    let range_rc = RECT {
                        left: chart_rc.left + s(4),
                        top: chart_rc.top + s(3),
                        right: chart_rc.left + s(CHART_RANGE_PILL_W + 4),
                        bottom: chart_rc.top + s(23),
                    };
                    state.chart_range_rect = Some(range_rc);
                    let period = if state.show_week {
                        s_tr.chart_range_7d_24h
                    } else {
                        s_tr.chart_range_24h_7d
                    };
                    draw_pill_btn(
                        mem_dc,
                        &range_rc,
                        period,
                        false,
                        state.hover == HoverTarget::ChartRange,
                        theme,
                        s,
                    );

                    let daily_str = match stats.and_then(|st| st.daily_drain_pct) {
                        Some(d) => format!("~{:.0}%{}", d.min(999.0), s_tr.daily_avg_suffix),
                        None => "—".to_string(),
                    };
                    let mut left_stat = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(170),
                        right: card_rc.left + s(124),
                        bottom: card_rc.top + s(188),
                    };
                    draw_text(
                        mem_dc,
                        &daily_str,
                        &mut left_stat,
                        theme.text_secondary,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );

                    let chg_count = stats.map(|st| st.weekly_charges).unwrap_or(0);
                    let chg_str = if let Some(days) = stats.and_then(|st| st.avg_charge_days) {
                        format!(
                            "{}: {} · {}{:.1}{}",
                            s_tr.charges_7d_label,
                            chg_count,
                            s_tr.avg_charge_prefix,
                            days,
                            s_tr.avg_charge_suffix
                        )
                    } else {
                        format!("{}: {}", s_tr.charges_7d_label, chg_count)
                    };
                    let mut right_stat = RECT {
                        left: card_rc.left + s(126),
                        top: card_rc.top + s(170),
                        right: card_rc.right - s(12),
                        bottom: card_rc.top + s(188),
                    };
                    draw_text(
                        mem_dc,
                        &chg_str,
                        &mut right_stat,
                        theme.text_secondary,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                    );

                    let trend = stats
                        .and_then(|st| st.health_trend)
                        .unwrap_or(BatteryHealthTrend::Calibrating);
                    let (trend_txt, trend_col) = match trend {
                        BatteryHealthTrend::Calibrating => (
                            format!("○ {}: {}", s_tr.health_label, s_tr.health_calibrating),
                            theme.text_muted,
                        ),
                        BatteryHealthTrend::Healthy(d) => (
                            if d > 0 {
                                format!("● {}: {} (+{}%)", s_tr.health_label, s_tr.health_good, d)
                            } else {
                                format!("● {}: {}", s_tr.health_label, s_tr.health_good)
                            },
                            if theme.light {
                                rgb(22, 163, 74)
                            } else {
                                rgb(74, 222, 128)
                            },
                        ),
                        BatteryHealthTrend::ModerateWear(d) => (
                            format!(
                                "▲ {}: {} (+{}%)",
                                s_tr.health_label, s_tr.health_moderate, d
                            ),
                            if theme.light {
                                rgb(180, 120, 4)
                            } else {
                                rgb(250, 204, 21)
                            },
                        ),
                        BatteryHealthTrend::HighWear(d) => (
                            format!("▲ {}: {} (+{}%)", s_tr.health_label, s_tr.health_wear, d),
                            if theme.light {
                                rgb(220, 38, 38)
                            } else {
                                rgb(248, 113, 113)
                            },
                        ),
                    };
                    let mut trend_rc = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(190),
                        right: card_rc.right - s(112),
                        bottom: card_rc.top + s(210),
                    };
                    draw_text(
                        mem_dc,
                        &trend_txt,
                        &mut trend_rc,
                        trend_col,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    if trend != BatteryHealthTrend::Calibrating
                        && let Some(init_r) = stats.and_then(|st| st.initial_drain_pct_per_hour)
                        && let Some(cur_r) = stats.and_then(|st| st.current_drain_pct_per_hour)
                    {
                        let mut rate_cmp_rc = RECT {
                            left: card_rc.right - s(110),
                            top: card_rc.top + s(190),
                            right: card_rc.right - s(12),
                            bottom: card_rc.top + s(210),
                        };
                        let cmp_str =
                            format!("{:.1}→{:.1}{}", init_r, cur_r, s_tr.rate_per_hour_suffix);
                        draw_text(
                            mem_dc,
                            &cmp_str,
                            &mut rate_cmp_rc,
                            theme.text_muted,
                            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                    if let Some(parts) = dev.battery_parts {
                        let values: Vec<_> = [
                            (s_tr.left_earbud, parts.left),
                            (s_tr.right_earbud, parts.right),
                            (s_tr.earbud_case, parts.case),
                        ]
                        .into_iter()
                        .map(|(label, reading)| {
                            let value = reading.map_or_else(
                                || "—".into(),
                                |(percent, charging)| {
                                    format!(
                                        "{}{}",
                                        if charging { "⚡ " } else { "" },
                                        format_percent(percent)
                                    )
                                },
                            );
                            format!("{label} {value}")
                        })
                        .collect();
                        let mut rect = RECT {
                            left: card_rc.left + s(12),
                            top: card_rc.top + s(212),
                            right: card_rc.right - s(12),
                            bottom: card_rc.top + s(232),
                        };
                        draw_text(
                            mem_dc,
                            &values.join("   ·   "),
                            &mut rect,
                            theme.text_primary,
                            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                        );
                    }
                    let button_top = card_rc.top
                        + s(if dev.battery_parts.is_some() {
                            236
                        } else {
                            216
                        });
                    let middle = (card_rc.left + card_rc.right) / 2;
                    let pause_label = if dev.status == ChargeStatus::Paused {
                        s_tr.resume_polling
                    } else {
                        s_tr.pause_polling
                    };
                    for (left, right, text, command) in [
                        (
                            card_rc.left + s(12),
                            middle - s(4),
                            pause_label,
                            CMD_PAUSE_DEVICE_POLL,
                        ),
                        (
                            middle + s(4),
                            card_rc.right - s(12),
                            s_tr.device_report,
                            CMD_REPORT_SELECTED_DEVICE,
                        ),
                    ] {
                        let rect = RECT {
                            left,
                            right,
                            top: button_top,
                            bottom: button_top + s(22),
                        };
                        if command == CMD_PAUSE_DEVICE_POLL && !dev.has_stable_identity() {
                            continue;
                        }
                        state.detail_hits.push((rect, idx, command));
                        draw_pill_btn(
                            mem_dc,
                            &rect,
                            text,
                            false,
                            state.hover == HoverTarget::CardDetail(idx, command),
                            theme,
                            s,
                        );
                    }
                }

                y += this_card_h + gap;
            }
        }

        if state.max_scroll_y > 0 {
            let track_top = header_h + s(6);
            let track_bot = footer_top - s(6);
            let track_h = (track_bot - track_top).max(s(24));
            let thumb_h = ((viewport_h as f32 / (total_cards_h.max(1) as f32)) * track_h as f32)
                .round()
                .clamp(s(20) as f32, track_h as f32) as i32;
            let travel = (track_h - thumb_h).max(1);
            let thumb_y = track_top
                + ((state.scroll_y as f32 / state.max_scroll_y as f32) * travel as f32).round()
                    as i32;
            let sb_rc = RECT {
                left: w - s(6),
                top: thumb_y,
                right: w - s(3),
                bottom: thumb_y + thumb_h,
            };
            draw_round_box(mem_dc, &sb_rc, s(3), theme.text_muted, None);
        }
        RestoreDC(mem_dc, saved_dc);

        // Footer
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
            right: w / 2 + s(16),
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

        let mbtn = RECT {
            left: w - pad_x - s(142),
            top: footer_top + s(7),
            right: w - pad_x,
            bottom: h - s(7),
        };
        state.bar_toggle_rect = mbtn;
        if !state.config.hide_tray_icons && state.hover == HoverTarget::MultiToggle {
            draw_round_box(mem_dc, &mbtn, s(6), theme.btn_hover, None);
        }
        let toggle_txt = if state.config.show_taskbar_bar {
            s_tr.taskbar_bar_on
        } else {
            s_tr.taskbar_bar_off
        };
        let mut mtxt_rc = mbtn;
        draw_text(
            mem_dc,
            toggle_txt,
            &mut mtxt_rc,
            if state.config.hide_tray_icons {
                theme.text_muted
            } else if state.config.show_taskbar_bar {
                theme.accent
            } else {
                theme.text_secondary
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        SelectObject(mem_dc, old_font);
        DeleteObject(font_title);
        DeleteObject(font_name);
        DeleteObject(font_pct);
        DeleteObject(font_sub);
        DeleteObject(font_small);
        DeleteObject(font_sym);
    }
}

unsafe fn paint_settings_view(
    mem_dc: HDC,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) {
    unsafe {
        let font_title = create_ui_font(&state.config.ui_font, s(15), FW_SEMIBOLD as i32);
        let font_row = create_ui_font(&state.config.ui_font, s(13), FW_NORMAL as i32);
        let font_pill = create_ui_font(&state.config.ui_font, s(11), FW_SEMIBOLD as i32);
        let font_sym = create_ui_font(crate::font::DEFAULT_FACE, s(15), FW_SEMIBOLD as i32);

        let s_tr = tr();
        let pad_x = s(14);
        let header_h = s(48);

        // Header: Back arrow + "Settings" + version tag
        let bbtn = RECT {
            left: pad_x,
            top: s(10),
            right: pad_x + s(28),
            bottom: s(38),
        };
        state.back_rect = bbtn;
        if state.hover == HoverTarget::BackBtn {
            draw_round_box(mem_dc, &bbtn, s(8), theme.btn_hover, None);
        }
        let old_font = SelectObject(mem_dc, font_sym);
        let mut b_txt = bbtn;
        draw_text(
            mem_dc,
            "←",
            &mut b_txt,
            theme.text_primary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        SelectObject(mem_dc, font_title);
        let mut t_rc = RECT {
            left: bbtn.right + s(8),
            top: s(10),
            right: w - s(70),
            bottom: s(38),
        };
        draw_text(
            mem_dc,
            s_tr.settings_title,
            &mut t_rc,
            theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        SelectObject(mem_dc, font_pill);
        let mut v_rc = RECT {
            left: w - s(84),
            top: s(10),
            right: w - pad_x - s(2),
            bottom: s(38),
        };
        draw_text(
            mem_dc,
            concat!("v", env!("CARGO_PKG_VERSION")),
            &mut v_rc,
            theme.text_muted,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        let div_brush = CreateSolidBrush(theme.divider);
        let div_rc = RECT {
            left: pad_x,
            top: header_h - 1,
            right: w - pad_x,
            bottom: header_h,
        };
        FillRect(mem_dc, &div_rc, div_brush);
        DeleteObject(div_brush);

        state.setting_hits.clear();
        let mut y = header_h + s(8);

        // 3-tab segmented strip (Appearance / Notifications / System)
        {
            let tab_gap = s(6);
            let inner_w = w - pad_x * 2;
            let tab_w = (inner_w - tab_gap * 2) / 3;
            let tab_h = s(26);
            SelectObject(mem_dc, font_pill);
            for (i, (tab, lbl)) in [
                (SettingsTab::Appearance, s_tr.tab_appearance),
                (SettingsTab::Notifications, s_tr.tab_notifications),
                (SettingsTab::System, s_tr.tab_system),
            ]
            .into_iter()
            .enumerate()
            {
                let left = pad_x + (i as i32) * (tab_w + tab_gap);
                let tr = RECT {
                    left,
                    top: y,
                    right: if i == 2 { w - pad_x } else { left + tab_w },
                    bottom: y + tab_h,
                };
                state.tab_rects[i] = tr;
                draw_pill_btn(
                    mem_dc,
                    &tr,
                    lbl,
                    state.settings_tab == tab,
                    state.hover == HoverTarget::SettingsTab(tab),
                    theme,
                    s,
                );
            }
            y += s(34);
        }

        let body_top = y;
        let body_bottom = (h - s(44)).max(body_top);
        state.max_scroll_y = (settings_content_height(state, s) - h).max(0);
        state.scroll_y = state.scroll_y.clamp(0, state.max_scroll_y);
        y -= state.scroll_y;
        let saved_dc = SaveDC(mem_dc);
        IntersectClipRect(mem_dc, 0, body_top, w, body_bottom);

        fn push_hit(hits: &mut Vec<HitBox>, rect: RECT, cmd_id: u32, hides_popup: bool) -> usize {
            let idx = hits.len();
            hits.push(HitBox {
                rect,
                cmd_id,
                hides_popup,
            });
            idx
        }

        let draw_toggle_row = |hdc: HDC,
                               y_pos: i32,
                               label: &str,
                               is_on: bool,
                               cmd_id: u32,
                               hover: HoverTarget,
                               hits: &mut Vec<HitBox>| {
            let row_rc = RECT {
                left: pad_x,
                top: y_pos,
                right: w - pad_x,
                bottom: y_pos + s(28),
            };
            draw_round_box(hdc, &row_rc, s(8), theme.card_bg, Some(theme.card_border));
            SelectObject(hdc, font_row);
            let mut l_rc = RECT {
                left: row_rc.left + s(10),
                top: row_rc.top,
                right: row_rc.right - s(56),
                bottom: row_rc.bottom,
            };
            draw_text(
                hdc,
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let sw_rc = RECT {
                left: row_rc.right - s(48),
                top: row_rc.top + s(4),
                right: row_rc.right - s(8),
                bottom: row_rc.bottom - s(4),
            };
            let hov = cmd_id != 0
                && hover == HoverTarget::SettingItem(push_hit(hits, row_rc, cmd_id, false));
            draw_fluent_toggle(hdc, &sw_rc, is_on, hov, theme, s);
        };

        if state.settings_tab == SettingsTab::Appearance {
            // Keep the family names readable even if the selected font is decorative.
            let preview_font = create_ui_font(crate::font::DEFAULT_FACE, s(12), FW_NORMAL as i32);
            SelectObject(mem_dc, preview_font);
            let mut label = RECT {
                left: pad_x,
                top: y,
                right: w - pad_x - s(66),
                bottom: y + s(26),
            };
            let choice = format!("{} · {}", s_tr.font_label, state.config.ui_font);
            draw_text(
                mem_dc,
                &choice,
                &mut label,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let more = RECT {
                left: label.right + s(4),
                right: w - pad_x,
                ..label
            };
            let more_idx = push_hit(&mut state.setting_hits, more, CMD_FONT_CHOOSE, true);
            draw_pill_btn(
                mem_dc,
                &more,
                s_tr.font_choose,
                false,
                state.hover == HoverTarget::SettingItem(more_idx),
                theme,
                s,
            );
            y += s(30);
            for (index, face) in crate::font::PRESETS.iter().enumerate() {
                let gap = s(5);
                let col = (index % 3) as i32;
                let available = w - 2 * pad_x - 2 * gap;
                let left = pad_x + col * (available / 3 + gap);
                let top = y + (index / 3) as i32 * s(30);
                let rect = RECT {
                    left,
                    right: left + available / 3,
                    top,
                    bottom: top + s(26),
                };
                let cmd = CMD_FONT_PRESET_BASE + index as u32;
                let idx = push_hit(&mut state.setting_hits, rect, cmd, false);
                draw_pill_btn(
                    mem_dc,
                    &rect,
                    face,
                    state.config.ui_font.eq_ignore_ascii_case(face),
                    state.hover == HoverTarget::SettingItem(idx),
                    theme,
                    s,
                );
            }
            y += s(100);
            SelectObject(mem_dc, font_row);
            DeleteObject(preview_font);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.menu_taskbar_bar,
                state.config.show_taskbar_bar,
                if state.config.hide_tray_icons {
                    0
                } else {
                    CMD_TOGGLE_BAR
                },
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.menu_hide_tray_icons,
                state.config.hide_tray_icons,
                CMD_TOGGLE_HIDE_TRAY,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);
            // Taskbar Style row (Full / Compact / PercentOnly)
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(30),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.left + s(112),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    s_tr.style_label,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                SelectObject(mem_dc, font_pill);
                let pw = s(64);
                let mut rx = row_rc.right - s(8);
                for (cmd, st, lbl) in [
                    (
                        CMD_STYLE_PERCENT,
                        TaskbarStyle::PercentOnly,
                        s_tr.style_percent,
                    ),
                    (CMD_STYLE_COMPACT, TaskbarStyle::Compact, s_tr.style_compact),
                    (CMD_STYLE_FULL, TaskbarStyle::Full, s_tr.style_full),
                ] {
                    let pr = RECT {
                        left: rx - pw,
                        top: row_rc.top + s(4),
                        right: rx,
                        bottom: row_rc.bottom - s(4),
                    };
                    let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                    draw_pill_btn(
                        mem_dc,
                        &pr,
                        lbl,
                        state.config.taskbar_style == st,
                        state.hover == HoverTarget::SettingItem(idx),
                        theme,
                        s,
                    );
                    rx = pr.left - s(4);
                }
                y += s(34);
            }
            // Bar Scale row (Small / Normal / Large)
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(28),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.left + s(112),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    s_tr.scale_label,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                SelectObject(mem_dc, font_pill);
                let pw = s(56);
                let mut rx = row_rc.right - s(8);
                for (cmd, sc, lbl) in [
                    (CMD_SCALE_LARGE, TaskbarScale::Large, s_tr.scale_large),
                    (CMD_SCALE_NORMAL, TaskbarScale::Normal, s_tr.scale_normal),
                    (CMD_SCALE_SMALL, TaskbarScale::Small, s_tr.scale_small),
                ] {
                    let pr = RECT {
                        left: rx - pw,
                        top: row_rc.top + s(4),
                        right: rx,
                        bottom: row_rc.bottom - s(4),
                    };
                    let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                    draw_pill_btn(
                        mem_dc,
                        &pr,
                        lbl,
                        state.config.taskbar_scale == sc,
                        state.hover == HoverTarget::SettingItem(idx),
                        theme,
                        s,
                    );
                    rx = pr.left - s(4);
                }
                y += s(32);
            }
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.bar_pill_label,
                state.config.taskbar_pill_bg,
                CMD_TOGGLE_BAR_PILL,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(32);
            // Theme row (Auto / Dark / Light / OLED)
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(30),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.left + s(100),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    s_tr.theme_label,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                SelectObject(mem_dc, font_pill);
                let pw = s(50);
                let mut rx = row_rc.right - s(8);
                for (cmd, pref, lbl) in [
                    (CMD_THEME_OLED, ThemePref::Oled, s_tr.theme_oled),
                    (CMD_THEME_LIGHT, ThemePref::Light, s_tr.theme_light),
                    (CMD_THEME_DARK, ThemePref::Dark, s_tr.theme_dark),
                    (CMD_THEME_AUTO, ThemePref::Auto, s_tr.theme_auto),
                ] {
                    let pr = RECT {
                        left: rx - pw,
                        top: row_rc.top + s(4),
                        right: rx,
                        bottom: row_rc.bottom - s(4),
                    };
                    let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                    draw_pill_btn(
                        mem_dc,
                        &pr,
                        lbl,
                        state.config.theme == pref,
                        state.hover == HoverTarget::SettingItem(idx),
                        theme,
                        s,
                    );
                    rx = pr.left - s(4);
                }
                y += s(34);
            }
            // Accent row (Auto / Cyan / Purple / Green / Orange / Rose)
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(30),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.left + s(112),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    s_tr.accent_label,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                let d = s(18);
                let mut rx = row_rc.right - s(8);
                let auto_rgb = resolve_accent_rgb(AccentPref::Auto, theme.light);
                for (cmd, apref, (sr, sg, sb)) in [
                    (CMD_ACCENT_ROSE, AccentPref::Rose, (251u8, 113u8, 133u8)),
                    (CMD_ACCENT_ORANGE, AccentPref::Orange, (251, 146, 60)),
                    (CMD_ACCENT_GREEN, AccentPref::Green, (74, 222, 128)),
                    (CMD_ACCENT_PURPLE, AccentPref::Purple, (167, 139, 250)),
                    (CMD_ACCENT_CYAN, AccentPref::Cyan, (56, 189, 248)),
                    (CMD_ACCENT_AUTO, AccentPref::Auto, auto_rgb),
                ] {
                    let pr = RECT {
                        left: rx - d,
                        top: row_rc.top + (row_rc.bottom - row_rc.top - d) / 2,
                        right: rx,
                        bottom: row_rc.top + (row_rc.bottom - row_rc.top - d) / 2 + d,
                    };
                    let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                    let active = state.config.accent == apref;
                    let hovered = state.hover == HoverTarget::SettingItem(idx);
                    let border_col = if active {
                        theme.text_primary
                    } else if hovered {
                        theme.text_secondary
                    } else {
                        theme.card_border
                    };
                    let pen = CreatePen(
                        PS_SOLID,
                        if active || hovered { s(2).max(2) } else { 1 },
                        border_col,
                    );
                    let brush = CreateSolidBrush(rgb(sr, sg, sb));
                    let old_pen = SelectObject(mem_dc, pen);
                    let old_brush = SelectObject(mem_dc, brush);
                    Ellipse(mem_dc, pr.left, pr.top, pr.right, pr.bottom);
                    SelectObject(mem_dc, old_brush);
                    SelectObject(mem_dc, old_pen);
                    DeleteObject(brush);
                    DeleteObject(pen);
                    rx = pr.left - s(6);
                }
                y += s(34);
            }
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.glass_effect_label,
                state.config.glass_effect,
                CMD_TOGGLE_GLASS,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.hide_sleeping_label,
                state.config.hide_sleeping_bar,
                CMD_TOGGLE_HIDE_SLEEPING,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.hide_disconnected_label,
                state.config.hide_disconnected_bar,
                CMD_TOGGLE_HIDE_DISCONNECTED,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.monochrome_bar_label,
                state.config.monochrome_bar,
                CMD_TOGGLE_MONOCHROME,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);

            // Position row (Right / Left)
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(30),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.right - s(130),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    s_tr.pos_label,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
                SelectObject(mem_dc, font_pill);
                let pw = s(54);
                let r_pill = RECT {
                    left: row_rc.right - s(8) - pw,
                    top: row_rc.top + s(4),
                    right: row_rc.right - s(8),
                    bottom: row_rc.bottom - s(4),
                };
                let l_pill = RECT {
                    left: r_pill.left - s(4) - pw,
                    top: r_pill.top,
                    right: r_pill.left - s(4),
                    bottom: r_pill.bottom,
                };
                let li = push_hit(&mut state.setting_hits, l_pill, CMD_POS_LEFT, false);
                draw_pill_btn(
                    mem_dc,
                    &l_pill,
                    s_tr.pos_left,
                    state.config.taskbar_position == TaskbarPosition::Left,
                    state.hover == HoverTarget::SettingItem(li),
                    theme,
                    s,
                );
                let ri = push_hit(&mut state.setting_hits, r_pill, CMD_POS_RIGHT, false);
                draw_pill_btn(
                    mem_dc,
                    &r_pill,
                    s_tr.pos_right,
                    state.config.taskbar_position == TaskbarPosition::Right,
                    state.hover == HoverTarget::SettingItem(ri),
                    theme,
                    s,
                );
                y += s(34);
            }

            // Position Offset row (-40 / -20 / 0 / +20 / +40)
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(30),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.left + s(128),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    s_tr.offset_label,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                SelectObject(mem_dc, font_pill);
                let pw = s(36);
                let mut rx = row_rc.right - s(8);
                for (cmd, val, lbl) in [
                    (CMD_OFFSET_P40, 40i32, "+40"),
                    (CMD_OFFSET_P20, 20, "+20"),
                    (CMD_OFFSET_0, 0, "0"),
                    (CMD_OFFSET_M20, -20, "-20"),
                    (CMD_OFFSET_M40, -40, "-40"),
                ] {
                    let pr = RECT {
                        left: rx - pw,
                        top: row_rc.top + s(4),
                        right: rx,
                        bottom: row_rc.bottom - s(4),
                    };
                    let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                    draw_pill_btn(
                        mem_dc,
                        &pr,
                        lbl,
                        state.config.taskbar_offset_px == val,
                        state.hover == HoverTarget::SettingItem(idx),
                        theme,
                        s,
                    );
                    rx = pr.left - s(4);
                }
                y += s(34);
            }

            // Monitor row (only when multi-monitor)
            if state.monitor_count > 1 {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(if state.monitor_count > 4 { 58 } else { 30 }),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.right - s(160),
                    bottom: row_rc.top + s(30),
                };
                draw_text(
                    mem_dc,
                    s_tr.monitor_label,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
                SelectObject(mem_dc, font_pill);
                let mcount = state
                    .monitor_count
                    .min((CMD_MONITOR_MAX - CMD_MONITOR_BASE + 1) as usize);
                let gap = s(4);
                let right = row_rc.right - s(8);
                let left = (row_rc.left + s(110)).min(right - s(96));
                let bw = (right - left - 3 * gap) / 4;
                for m in 0..mcount {
                    let bx = left + (m % 4) as i32 * (bw + gap);
                    let by = row_rc.top + s(4) + (m / 4) as i32 * s(28);
                    let pr = RECT {
                        left: bx,
                        right: bx + bw,
                        top: by,
                        bottom: by + s(22),
                    };
                    let lbl = if m == 0 && bw >= s(52) {
                        s_tr.monitor_primary.to_owned()
                    } else {
                        (m + 1).to_string()
                    };
                    let idx = push_hit(
                        &mut state.setting_hits,
                        pr,
                        CMD_MONITOR_BASE + m as u32,
                        false,
                    );
                    draw_pill_btn(
                        mem_dc,
                        &pr,
                        &lbl,
                        state.config.taskbar_monitor as usize == m,
                        state.hover == HoverTarget::SettingItem(idx),
                        theme,
                        s,
                    );
                }
            }
        } else if state.settings_tab == SettingsTab::Notifications {
            // Low battery toggle + threshold pills
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(32),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.left + s(136),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    s_tr.menu_low_notify_root,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                let sw_rc = RECT {
                    left: row_rc.right - s(46),
                    top: row_rc.top + s(6),
                    right: row_rc.right - s(8),
                    bottom: row_rc.bottom - s(6),
                };
                let sw_idx = push_hit(&mut state.setting_hits, sw_rc, CMD_TOGGLE_NOTIFY, false);
                draw_fluent_toggle(
                    mem_dc,
                    &sw_rc,
                    state.config.low_battery_notify,
                    state.hover == HoverTarget::SettingItem(sw_idx),
                    theme,
                    s,
                );

                SelectObject(mem_dc, font_pill);
                let mut rx = sw_rc.left - s(8);
                for (cmd, val) in [
                    (CMD_LOW_THRESH_30, 30u8),
                    (CMD_LOW_THRESH_20, 20u8),
                    (CMD_LOW_THRESH_15, 15u8),
                    (CMD_LOW_THRESH_10, 10u8),
                ] {
                    let pr = RECT {
                        left: rx - s(32),
                        top: row_rc.top + s(5),
                        right: rx,
                        bottom: row_rc.bottom - s(5),
                    };
                    let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                    draw_pill_btn(
                        mem_dc,
                        &pr,
                        &format_percent(val),
                        state.config.low_battery_threshold == val,
                        state.hover == HoverTarget::SettingItem(idx),
                        theme,
                        s,
                    );
                    rx = pr.left - s(3);
                }
                y += s(36);
            }

            draw_toggle_row(
                mem_dc,
                y,
                s_tr.full_notify_label,
                state.config.full_battery_notify,
                CMD_TOGGLE_FULL_NOTIFY,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.quiet_games_label,
                state.config.quiet_in_games,
                CMD_TOGGLE_QUIET_GAMES,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.low_sound_label,
                state.config.low_battery_sound,
                CMD_TOGGLE_SOUND,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(32);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.repeat_critical_label,
                state.config.repeat_critical_notify,
                CMD_TOGGLE_REPEAT_CRITICAL,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(32);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.connect_notify_label,
                state.config.connect_notify,
                CMD_TOGGLE_CONNECT_NOTIFY,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(32);
            // Custom Sound row (.wav picker + reset)
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(28),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                let has_custom = !state.config.custom_sound_path.trim().is_empty();
                let sound_lbl = if has_custom {
                    let fname = Path::new(state.config.custom_sound_path.trim())
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("custom.wav");
                    format!("{}: {}", s_tr.custom_sound_label, fname)
                } else {
                    format!("{}: {}", s_tr.custom_sound_label, s_tr.sound_default)
                };
                SelectObject(mem_dc, font_pill);
                let mut rx = row_rc.right - s(8);
                if has_custom {
                    let clr_rc = RECT {
                        left: rx - s(52),
                        top: row_rc.top + s(4),
                        right: rx,
                        bottom: row_rc.bottom - s(4),
                    };
                    let idx = push_hit(&mut state.setting_hits, clr_rc, CMD_CLEAR_SOUND, false);
                    draw_pill_btn(
                        mem_dc,
                        &clr_rc,
                        s_tr.btn_reset,
                        false,
                        state.hover == HoverTarget::SettingItem(idx),
                        theme,
                        s,
                    );
                    rx = clr_rc.left - s(4);
                }
                let brw_rc = RECT {
                    left: rx - s(58),
                    top: row_rc.top + s(4),
                    right: rx,
                    bottom: row_rc.bottom - s(4),
                };
                let idx = push_hit(&mut state.setting_hits, brw_rc, CMD_PICK_SOUND, true);
                draw_pill_btn(
                    mem_dc,
                    &brw_rc,
                    s_tr.btn_browse,
                    false,
                    state.hover == HoverTarget::SettingItem(idx),
                    theme,
                    s,
                );
                rx = brw_rc.left - s(4);
                let tst_rc = RECT {
                    left: rx - s(56),
                    top: row_rc.top + s(4),
                    right: rx,
                    bottom: row_rc.bottom - s(4),
                };
                let tidx = push_hit(&mut state.setting_hits, tst_rc, CMD_TEST_NOTIFY, false);
                draw_pill_btn(
                    mem_dc,
                    &tst_rc,
                    s_tr.btn_test,
                    false,
                    state.hover == HoverTarget::SettingItem(tidx),
                    theme,
                    s,
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: tst_rc.left - s(6),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    &sound_lbl,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
        } else {
            // Refresh interval pills
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(30),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.left + s(138),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    s_tr.menu_interval,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                SelectObject(mem_dc, font_pill);
                let mut rx = row_rc.right - s(8);
                for (cmd, secs, lbl) in [
                    (CMD_INTERVAL_300, 300u64, s_tr.interval_short_300),
                    (CMD_INTERVAL_180, 180u64, s_tr.interval_short_180),
                    (CMD_INTERVAL_60, 60u64, s_tr.interval_short_60),
                    (CMD_INTERVAL_30, 30u64, s_tr.interval_short_30),
                ] {
                    let pr = RECT {
                        // Wide enough for "300秒" in every built-in font at 96 DPI.
                        left: rx - s(INTERVAL_PILL_W),
                        top: row_rc.top + s(4),
                        right: rx,
                        bottom: row_rc.bottom - s(4),
                    };
                    let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                    draw_pill_btn(
                        mem_dc,
                        &pr,
                        lbl,
                        state.config.poll_interval_secs == secs,
                        state.hover == HoverTarget::SettingItem(idx),
                        theme,
                        s,
                    );
                    rx = pr.left - s(4);
                }
                y += s(34);
            }

            // Language pills (Auto + 7 languages)
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(30),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_pill);
                let langs = [
                    (CMD_LANG_AUTO, LangPref::Auto, s_tr.lang_auto_short),
                    (CMD_LANG_TR, LangPref::Tr, "TR"),
                    (CMD_LANG_EN, LangPref::En, "EN"),
                    (CMD_LANG_DE, LangPref::De, "DE"),
                    (CMD_LANG_ES, LangPref::Es, "ES"),
                    (CMD_LANG_RU, LangPref::Ru, "RU"),
                    (CMD_LANG_JA, LangPref::Ja, "JA"),
                    (CMD_LANG_ZH, LangPref::Zh, "ZH"),
                ];
                let inner_w = (row_rc.right - row_rc.left - s(12)).max(100);
                let gap = s(3);
                let pill_w = (inner_w - gap * (langs.len() as i32 - 1)) / langs.len() as i32;
                let mut lx = row_rc.left + s(6);
                for (cmd, pref, lbl) in langs {
                    let pr = RECT {
                        left: lx,
                        top: row_rc.top + s(4),
                        right: lx + pill_w,
                        bottom: row_rc.bottom - s(4),
                    };
                    let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                    draw_pill_btn(
                        mem_dc,
                        &pr,
                        lbl,
                        state.config.language == pref,
                        state.hover == HoverTarget::SettingItem(idx),
                        theme,
                        s,
                    );
                    lx += pill_w + gap;
                }
                y += s(34);
            }

            draw_toggle_row(
                mem_dc,
                y,
                s_tr.hotkey_label,
                state.hotkey_active,
                CMD_TOGGLE_HOTKEY,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.export_json_label,
                state.config.export_status_json,
                CMD_TOGGLE_EXPORT_JSON,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(34);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.menu_autostart,
                state.autostart_on,
                CMD_TOGGLE_AUTOSTART,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(32);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.sys_battery_label,
                state.config.show_system_battery,
                CMD_TOGGLE_SYS_BATTERY,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(32);
            draw_toggle_row(
                mem_dc,
                y,
                s_tr.auto_update_label,
                state.config.auto_check_updates,
                CMD_TOGGLE_AUTO_UPDATE,
                state.hover,
                &mut state.setting_hits,
            );
            y += s(32);
            // Config Backup row (Export / Import)
            {
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(28),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: row_rc.right - s(156),
                    bottom: row_rc.bottom,
                };
                draw_text(
                    mem_dc,
                    s_tr.backup_label,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                SelectObject(mem_dc, font_pill);
                let pw = s(68);
                let imp_rc = RECT {
                    left: row_rc.right - s(8) - pw,
                    top: row_rc.top + s(4),
                    right: row_rc.right - s(8),
                    bottom: row_rc.bottom - s(4),
                };
                let exp_rc = RECT {
                    left: imp_rc.left - s(4) - pw,
                    top: imp_rc.top,
                    right: imp_rc.left - s(4),
                    bottom: imp_rc.bottom,
                };
                let ei = push_hit(&mut state.setting_hits, exp_rc, CMD_EXPORT_CONFIG, true);
                draw_pill_btn(
                    mem_dc,
                    &exp_rc,
                    s_tr.btn_export,
                    false,
                    state.hover == HoverTarget::SettingItem(ei),
                    theme,
                    s,
                );
                let ii = push_hit(&mut state.setting_hits, imp_rc, CMD_IMPORT_CONFIG, true);
                draw_pill_btn(
                    mem_dc,
                    &imp_rc,
                    s_tr.btn_import,
                    false,
                    state.hover == HoverTarget::SettingItem(ii),
                    theme,
                    s,
                );
            }
            if !state.config.hidden_devices.is_empty() {
                y += s(32);
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + s(28),
                };
                draw_round_box(
                    mem_dc,
                    &row_rc,
                    s(8),
                    theme.card_bg,
                    Some(theme.card_border),
                );
                SelectObject(mem_dc, font_pill);
                let btn_w = s(106);
                let show_rc = RECT {
                    left: row_rc.right - s(8) - btn_w,
                    top: row_rc.top + s(4),
                    right: row_rc.right - s(8),
                    bottom: row_rc.bottom - s(4),
                };
                let si = push_hit(
                    &mut state.setting_hits,
                    show_rc,
                    CMD_UNHIDE_ALL_DEVICES,
                    false,
                );
                draw_pill_btn(
                    mem_dc,
                    &show_rc,
                    s_tr.btn_show_all,
                    false,
                    state.hover == HoverTarget::SettingItem(si),
                    theme,
                    s,
                );
                SelectObject(mem_dc, font_row);
                let mut l_rc = RECT {
                    left: row_rc.left + s(10),
                    top: row_rc.top,
                    right: show_rc.left - s(6),
                    bottom: row_rc.bottom,
                };
                let hid_lbl = format!(
                    "{}: {}",
                    s_tr.hidden_devices_label,
                    state.config.hidden_devices.len()
                );
                draw_text(
                    mem_dc,
                    &hid_lbl,
                    &mut l_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
        }

        RestoreDC(mem_dc, saved_dc);
        // Keep hit boxes in the visible portion of the scrollable settings.
        for hit in &mut state.setting_hits {
            hit.rect.top = hit.rect.top.max(body_top);
            hit.rect.bottom = hit.rect.bottom.min(body_bottom);
        }

        // Footer: Left = Report Device, Right = Update / Check for Updates
        let footer_gap = s(8);
        let rep_w = s(112);
        let rep_btn = RECT {
            left: pad_x,
            top: h - s(40),
            right: pad_x + rep_w,
            bottom: h - s(10),
        };
        let upd_btn = RECT {
            left: rep_btn.right + footer_gap,
            top: h - s(40),
            right: w - pad_x,
            bottom: h - s(10),
        };
        SelectObject(mem_dc, font_pill);
        let rep_idx = push_hit(&mut state.setting_hits, rep_btn, CMD_REPORT_DEVICE, true);
        draw_pill_btn(
            mem_dc,
            &rep_btn,
            s_tr.btn_report_device,
            false,
            state.hover == HoverTarget::SettingItem(rep_idx),
            theme,
            s,
        );
        if state.installing_update || state.checking_updates {
            let label = if state.installing_update {
                s_tr.menu_installing_update
            } else {
                s_tr.menu_checking_updates
            };
            draw_pill_btn(mem_dc, &upd_btn, label, false, false, theme, s);
        } else if let Some(ref info) = state.available_update {
            let lbl = format!("{} ({})", s_tr.menu_update_available, info.tag);
            let idx = push_hit(&mut state.setting_hits, upd_btn, CMD_OPEN_UPDATE, false);
            draw_pill_btn(
                mem_dc,
                &upd_btn,
                &lbl,
                true,
                state.hover == HoverTarget::SettingItem(idx),
                theme,
                s,
            );
        } else {
            let lbl = s_tr.menu_check_updates;
            let idx = push_hit(&mut state.setting_hits, upd_btn, CMD_CHECK_UPDATES, false);
            draw_pill_btn(
                mem_dc,
                &upd_btn,
                lbl,
                false,
                state.hover == HoverTarget::SettingItem(idx),
                theme,
                s,
            );
        }

        SelectObject(mem_dc, old_font);
        DeleteObject(font_title);
        DeleteObject(font_row);
        DeleteObject(font_pill);
        DeleteObject(font_sym);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_rect_pos_handles_top_dock_bottom_dock_and_narrow_monitors() {
        let wa = RECT {
            left: 0,
            top: 48,
            right: 1920,
            bottom: 1032,
        };
        let (_, y_bot) =
            compute_popup_rect_pos(wa, POINT { x: 1700, y: 1020 }, None, 376, 400, 12, true);
        assert_eq!(y_bot, 1032 - 400 - 12);

        let (_, y_top) =
            compute_popup_rect_pos(wa, POINT { x: 1700, y: 20 }, None, 376, 400, 12, true);
        assert_eq!(y_top, 48 + 12);

        // Narrow monitor must not panic when w > wa width
        let narrow = RECT {
            left: 0,
            top: 0,
            right: 300,
            bottom: 600,
        };
        let (nx, ny) =
            compute_popup_rect_pos(narrow, POINT { x: 150, y: 580 }, None, 376, 400, 12, true);
        assert_eq!(nx, 12);
        assert_eq!(ny, 600 - 400 - 12);
    }

    fn state_fixture() -> PopupState {
        PopupState {
            owner_hwnd: null_mut(),
            view: PopupView::Devices,
            settings_tab: SettingsTab::Appearance,
            devices: Vec::new(),
            device_stats: HashMap::new(),
            expanded_device_id: None,
            config: AppConfig::default(),
            autostart_on: false,
            hotkey_active: false,
            available_update: None,
            checking_updates: false,
            installing_update: false,
            monitor_count: 1,
            last_updated: String::new(),
            visible: false,
            last_hidden_at: Instant::now(),
            hover: HoverTarget::None,
            refresh_rect: unsafe { zeroed() },
            settings_rect: unsafe { zeroed() },
            back_rect: unsafe { zeroed() },
            bar_toggle_rect: unsafe { zeroed() },
            tab_rects: [unsafe { zeroed() }; 3],
            card_rects: Vec::new(),
            painted_device_ids: Vec::new(),
            chart_range_rect: None,
            detail_hits: Vec::new(),
            show_week: false,
            anchor_top: None,
            card_icon_rects: Vec::new(),
            card_up_rects: Vec::new(),
            card_down_rects: Vec::new(),
            card_rename_rects: Vec::new(),
            card_thresh_rects: Vec::new(),
            card_expand_rects: Vec::new(),
            card_hide_rects: Vec::new(),
            setting_hits: Vec::new(),
            clicked_pin_id: None,
            device_actions: VecDeque::new(),
            scroll_y: 0,
            max_scroll_y: 0,
            cards_clip_top: 0,
            cards_clip_bottom: 0,
        }
    }

    #[test]
    fn compute_popup_size_caps_to_work_area_height() {
        use crate::model::{ChargeStatus, ConnectionType};
        let mut st = state_fixture();
        for i in 0..8 {
            st.devices.push(DeviceBattery {
                id: format!("dev:{i}"),
                name: format!("Device {i}"),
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
            });
        }
        let (_, h_large) = compute_popup_size(&st, 96, 1000);
        assert_eq!(h_large, 740);
        let (_, h_short) = compute_popup_size(&st, 96, 540);
        assert_eq!(h_short, 540);
        st.view = PopupView::Settings;
        let (_, settings_height) = compute_popup_size(&st, 144, 650);
        assert_eq!(settings_height, 650);
    }

    #[test]
    fn tall_panel_stays_at_bottom_after_refresh() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let point = POINT { x: 1550, y: 1070 };
        let (w, h) = (368, 740);
        let (x, y) = compute_popup_rect_pos(work, point, None, w, h, 12, true);
        let rect = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let (_, after) = compute_popup_rect_pos(work, point, Some(rect), w, h, 12, false);
        assert_eq!(after, y);
    }

    #[test]
    fn appearance_offers_eighth_monitor() {
        let mut st = state_fixture();
        st.view = PopupView::Settings;
        st.settings_tab = SettingsTab::Appearance;
        st.monitor_count = 8;
        let dims = compute_popup_size(&st, 96, 1200);
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let theme = ThemeColors::for_pref(st.config.theme, st.config.accent);
            paint_settings_view(dc, dims.0, dims.1, &|n| n, &theme, &mut st);
            DeleteDC(dc);
        }
        assert!(
            st.setting_hits
                .iter()
                .any(|hit| hit.cmd_id == CMD_MONITOR_BASE + 7)
        );
    }

    #[test]
    fn card_actions_target_last_painted_device() {
        use crate::model::{ChargeStatus, ConnectionType};
        let mut st = state_fixture();
        st.view = PopupView::Devices;
        let make = |id: &str| DeviceBattery {
            id: id.into(),
            name: id.into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: Some(60),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        st.devices.push(make("old painted device"));
        unsafe {
            let class = to_wide("STATIC");
            st.owner_hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!st.owner_hwnd.is_null(), "fixture window");
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let theme = ThemeColors::for_pref(st.config.theme, st.config.accent);
            paint_devices_view(dc, 368, 270, &|n| n, &theme, &mut st);
            DeleteDC(dc);
            let r = st.card_rename_rects[0].unwrap();
            // A new poll updates model state before Windows processes the queued repaint.
            st.devices[0] = make("new unpainted device");
            assert!(hit_test(&st, r.left + 1, r.top + 1) == HoverTarget::CardRename(0));
            post_device_action(&mut st, 0, CMD_DEV_RENAME_BASE);
            DestroyWindow(st.owner_hwnd);
        }
        assert_eq!(
            st.device_actions.pop_front().unwrap().1,
            "old painted device"
        );
    }

    #[test]
    fn expanded_card_actions_use_the_painted_device_id() {
        let mut state = state_fixture();
        state.painted_device_ids.push("hid:fixture".into());
        state.cards_clip_top = 70;
        state.cards_clip_bottom = 300;
        state.detail_hits.push((
            RECT {
                left: 10,
                top: 200,
                right: 100,
                bottom: 220,
            },
            0,
            CMD_REPORT_SELECTED_DEVICE,
        ));
        assert!(matches!(
            hit_test(&state, 20, 205),
            HoverTarget::CardDetail(0, CMD_REPORT_SELECTED_DEVICE)
        ));
        state.cards_clip_bottom = 200;
        assert!(matches!(hit_test(&state, 20, 205), HoverTarget::None));
    }

    /// Real GDI width of `text` for the given face/size/weight.
    fn gdi_text_width(face: &str, size_px: i32, weight: i32, text: &str) -> i32 {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null(), "no device context");
            let font = create_ui_font(face, size_px, weight);
            let old = SelectObject(dc, font);
            let wide = to_wide(text);
            let mut size: SIZE = zeroed();
            let ok = GetTextExtentPoint32W(dc, wide.as_ptr(), (wide.len() - 1) as i32, &mut size);
            SelectObject(dc, old);
            DeleteObject(font);
            DeleteDC(dc);
            assert!(ok != 0, "GDI text measurement failed");
            size.cx
        }
    }

    #[test]
    fn chinese_labels_fit_their_control_widths_in_every_preset() {
        // Uses the same constants the painter uses, so shrinking a control fails this test.
        let interval_w = INTERVAL_PILL_W;
        let chart_w = CHART_RANGE_PILL_W;
        let zh = crate::i18n::strings_for(crate::i18n::Lang::Zh);
        for face in crate::font::PRESETS {
            for label in [
                zh.interval_short_30,
                zh.interval_short_60,
                zh.interval_short_180,
                zh.interval_short_300,
            ] {
                let width = gdi_text_width(face, 11, FW_SEMIBOLD as i32, label);
                assert!(
                    width <= interval_w,
                    "{label:?} needs {width}px but the {interval_w}px interval pill using {face} cannot fit it"
                );
            }
            for label in [zh.chart_range_7d_24h, zh.chart_range_24h_7d] {
                let width = gdi_text_width(face, 11, FW_NORMAL as i32, label);
                assert!(
                    width <= chart_w,
                    "{label:?} needs {width}px but the {chart_w}px chart pill using {face} cannot fit it"
                );
            }
        }
    }

    #[test]
    fn long_chinese_charge_meta_shrinks_instead_of_truncating() {
        // 162px is the meta slot of a card that shows every quick action.
        let slot_w = 162;
        let zh = crate::i18n::strings_for(crate::i18n::Lang::Zh);
        for (since_m, expected) in [
            (60u32, "1小时"),
            (1440, "1天0小时"),
            (2 * 1440 + 300, "2天5小时"),
            (365 * 1440 + 1380, "365天23小时"),
        ] {
            let text = crate::i18n::format_duration_short_for(crate::i18n::Lang::Zh, since_m);
            assert_eq!(text, expected);
            let meta = format!(
                "{}: {} · ~12.3{}",
                zh.since_charge_prefix, text, zh.rate_per_hour_suffix
            );
            for face in crate::font::PRESETS {
                // Use the painter's own fitting routine so the test cannot drift from it.
                let fitted = unsafe {
                    let dc = CreateCompatibleDC(null_mut());
                    assert!(!dc.is_null(), "no device context");
                    let px = fit_text_size(dc, face, 11, FW_NORMAL as i32, &meta, slot_w);
                    DeleteDC(dc);
                    px
                };
                let width = gdi_text_width(face, fitted, FW_NORMAL as i32, &meta);
                assert!(
                    width <= slot_w,
                    "{meta:?} still needs {width}px at the {fitted}px size that fit_text_size chose for {face}"
                );
            }
        }
    }
}
