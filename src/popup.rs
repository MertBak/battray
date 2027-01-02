pub(crate) mod canvas;
mod context_menu;
mod device_view;
pub(crate) mod glass;
pub(crate) mod icons;
mod motion;
pub(crate) mod palette;
#[cfg(feature = "rustyfiles-glass")]
mod presenter;
#[cfg(not(feature = "rustyfiles-glass"))]
#[path = "popup/presenter_stub.rs"]
mod presenter;
mod settings_view;

use canvas::{PopupCanvas, PopupSurface};
pub use context_menu::show_context_menu;
use device_view::paint_devices_view;
use icons::{ChromeIcon, draw_chrome_icon, draw_device_icon};
use motion::{CardTransition, HoverBlend, HoverTransition, Slide, ThemeTransition};
use settings_view::paint_settings_view;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::VecDeque;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmFlush, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, DT_CENTER, DT_EDITCONTROL, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_TOP, DT_VCENTER, DT_WORDBREAK, DeleteObject,
    DrawTextW, EndPaint, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, GetMonitorInfoW, GetTextExtentPoint32W,
    HDC, IntersectClipRect, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromRect, MonitorFromWindow, PAINTSTRUCT, RestoreDC, SRCCOPY, SaveDC,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow,
    GWL_EXSTYLE, GWLP_USERDATA, GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowLongW,
    IDC_ARROW, IDC_HAND, IsWindow, KillTimer, LWA_ALPHA, LoadCursorW, MoveWindow, PostMessageW,
    RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetCursor,
    SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowLongW,
    SetWindowPos, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE,
    WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_LAYERED,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_WINDOWEDGE, WS_POPUP,
};

use crate::addon_look::{self, GlassLook, Look, Material};
use crate::config::{
    AccentPref, AnimationPref, AppConfig, TaskbarPosition, TaskbarScale, TaskbarSpacing,
    TaskbarStyle, TaskbarTone, ThemePref, is_apps_light_theme, windows_accent_rgb,
};
use crate::history::{BatteryHealthTrend, DeviceStats, ONE_DAY_SECS, SEVEN_DAYS_SECS};
use crate::i18n::{
    LangPref, connection_label, device_kind_label, format_charge_eta, format_duration_short,
    format_eta, format_percent, tr,
};
use crate::icon::battery_bar_rgb;
use crate::model::{BatteryEta, ChargeStatus, DeviceBattery, DeviceKind};
use crate::tray::{
    CMD_ACCENT_AUTO, CMD_ACCENT_CYAN, CMD_ACCENT_GREEN, CMD_ACCENT_ORANGE, CMD_ACCENT_PURPLE,
    CMD_ACCENT_ROSE, CMD_BT_IDLE_0, CMD_BT_IDLE_15, CMD_BT_IDLE_30, CMD_BT_IDLE_60,
    CMD_CHECK_UPDATES, CMD_CLEAR_LOW_CMD, CMD_CLEAR_SOUND, CMD_DEV_COLOR_BASE,
    CMD_DEV_COLOR_PICK_BASE, CMD_DEV_DOWN_BASE, CMD_DEV_HIDE_BASE, CMD_DEV_ICON_BASE,
    CMD_DEV_RENAME_BASE, CMD_DEV_THRESH_BASE, CMD_DEV_UP_BASE, CMD_EXPORT_CONFIG, CMD_FONT_CHOOSE,
    CMD_FONT_PRESET_BASE, CMD_FULL_TARGET_80, CMD_FULL_TARGET_90, CMD_FULL_TARGET_100,
    CMD_IMPORT_CONFIG, CMD_INTERVAL_30, CMD_INTERVAL_60, CMD_INTERVAL_180, CMD_INTERVAL_300,
    CMD_LANG_AUTO, CMD_LANG_DE, CMD_LANG_EN, CMD_LANG_ES, CMD_LANG_FR, CMD_LANG_JA, CMD_LANG_KO,
    CMD_LANG_PL, CMD_LANG_PT, CMD_LANG_RU, CMD_LANG_TR, CMD_LANG_ZH, CMD_LOW_THRESH_10,
    CMD_LOW_THRESH_15, CMD_LOW_THRESH_20, CMD_LOW_THRESH_30, CMD_MONITOR_ALL, CMD_MONITOR_BASE,
    CMD_MONITOR_MAX, CMD_OFFSET_0, CMD_OFFSET_M10, CMD_OFFSET_M50, CMD_OFFSET_P10, CMD_OFFSET_P50,
    CMD_OPEN_UPDATE, CMD_PAUSE_DEVICE_POLL, CMD_PICK_LOW_CMD, CMD_PICK_SOUND, CMD_POS_LEFT,
    CMD_POS_RIGHT, CMD_REPORT_DEVICE, CMD_REPORT_SELECTED_DEVICE, CMD_SCALE_LARGE,
    CMD_SCALE_NORMAL, CMD_SCALE_SMALL, CMD_SPACING_NORMAL, CMD_SPACING_TIGHT, CMD_SPACING_WIDE,
    CMD_STYLE_BAR, CMD_STYLE_COMPACT, CMD_STYLE_FULL, CMD_STYLE_PERCENT, CMD_STYLE_RING,
    CMD_STYLE_STACKED, CMD_TEST_NOTIFY, CMD_THEME_AUTO, CMD_THEME_DARK, CMD_THEME_LIGHT,
    CMD_THEME_OLED, CMD_TOGGLE_AUTO_INSTALL, CMD_TOGGLE_AUTO_UPDATE, CMD_TOGGLE_AUTOSTART,
    CMD_TOGGLE_BAR, CMD_TOGGLE_BAR_PILL, CMD_TOGGLE_BRAND_COLORS, CMD_TOGGLE_CONNECT_NOTIFY,
    CMD_TOGGLE_EXPORT_JSON, CMD_TOGGLE_FULL_NOTIFY, CMD_TOGGLE_GLASS, CMD_TOGGLE_HIDE_DISCONNECTED,
    CMD_TOGGLE_HIDE_SLEEPING, CMD_TOGGLE_HIDE_TRAY, CMD_TOGGLE_HOTKEY, CMD_TOGGLE_MONOCHROME,
    CMD_TOGGLE_MULTI, CMD_TOGGLE_NOTIFY, CMD_TOGGLE_ONLY_LOW_CHARGING_BAR,
    CMD_TOGGLE_PROBE_UNKNOWN, CMD_TOGGLE_PROVIDER_BASE, CMD_TOGGLE_QUIET_GAMES,
    CMD_TOGGLE_REPEAT_CRITICAL, CMD_TOGGLE_SOUND, CMD_TOGGLE_SYS_BATTERY, CMD_TOGGLE_THIN_RING,
    CMD_TONE_AUTO, CMD_TONE_BLACK, CMD_TONE_WHITE, CMD_UNHIDE_ALL_DEVICES,
};
use crate::updater::UpdateInfo;

const VK_ESCAPE: usize = 0x1B;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_TIMER: u32 = 0x0113;
const POPUP_MOTION_TIMER: usize = 103;
const POPUP_PIN_TIMER: usize = 104;
const POPUP_GLASS_TIMER: usize = 105;
const POPUP_PRESENTER_TIMER: usize = 106;

thread_local! {
    /// Frozen clock for the two compositing paint passes of one frame, so both
    /// passes see identical animation phases.
    static PAINT_CLOCK: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub(crate) fn paint_now() -> Instant {
    PAINT_CLOCK
        .with(|clock| clock.get())
        .unwrap_or_else(Instant::now)
}

fn freeze_paint_clock(now: Instant) -> Option<Instant> {
    PAINT_CLOCK.with(|clock| clock.replace(Some(now)))
}

fn restore_paint_clock(previous: Option<Instant>) {
    PAINT_CLOCK.with(|clock| clock.set(previous));
}

pub const WM_APP_POPUP_REFRESH: u32 = 0x8000 + 20;
pub const WM_APP_POPUP_TOGGLE_BAR: u32 = 0x8000 + 21;
pub const WM_APP_POPUP_PIN_DEVICE: u32 = 0x8000 + 22;
pub const WM_APP_POPUP_COMMAND: u32 = 0x8000 + 23;
pub const WM_APP_POPUP_DEVICE_ACTION: u32 = 0x8000 + 24;
const WM_APP_POPUP_LAYOUT: u32 = 0x8000 + 25;
const WM_APP_POPUP_MOTION: u32 = 0x8000 + 26;
const CMD_LOCAL_TOGGLE_APPEARANCE_ADV: u32 = 0xFFFF_0001;
const CMD_LOCAL_TOGGLE_SYSTEM_ADV: u32 = 0xFFFF_0002;

struct PacerState {
    active: bool,
    stop: bool,
}

/// DWM VSync-paced frame scheduler for transient popup animations.
/// Parks idle on a `Condvar` when no transition is running and falls back to
/// ~120 Hz sleep if `DwmFlush` is unavailable or returns immediately.
struct FramePacer {
    shared: Arc<(Mutex<PacerState>, Condvar)>,
    pending: Arc<AtomicBool>,
}

impl FramePacer {
    fn new(hwnd: HWND) -> Option<Self> {
        let shared = Arc::new((
            Mutex::new(PacerState {
                active: false,
                stop: false,
            }),
            Condvar::new(),
        ));
        let pending = Arc::new(AtomicBool::new(false));
        let shared_bg = Arc::clone(&shared);
        let pending_bg = Arc::clone(&pending);
        let hwnd_raw = hwnd as usize;
        std::thread::Builder::new()
            .name("battray-popup-pacer".to_owned())
            .spawn(move || {
                let (lock, cv) = &*shared_bg;
                loop {
                    {
                        let mut guard = match lock.lock() {
                            Ok(g) => g,
                            Err(e) => e.into_inner(),
                        };
                        while !guard.active && !guard.stop {
                            guard = match cv.wait(guard) {
                                Ok(g) => g,
                                Err(e) => e.into_inner(),
                            };
                        }
                        if guard.stop {
                            break;
                        }
                    }
                    let t0 = Instant::now();
                    let hr = unsafe { DwmFlush() };
                    if hr != 0 || t0.elapsed() < Duration::from_millis(2) {
                        std::thread::sleep(Duration::from_millis(8));
                    }
                    let still_active = {
                        let guard = match lock.lock() {
                            Ok(g) => g,
                            Err(e) => e.into_inner(),
                        };
                        if guard.stop {
                            break;
                        }
                        guard.active
                    };
                    let target = hwnd_raw as HWND;
                    if still_active
                        && unsafe { IsWindow(target) != 0 }
                        && !pending_bg.swap(true, Ordering::AcqRel)
                    {
                        let posted = unsafe { PostMessageW(target, WM_APP_POPUP_MOTION, 0, 0) };
                        if posted == 0 {
                            pending_bg.store(false, Ordering::Release);
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { shared, pending })
    }

    fn set_active(&self, active: bool) {
        let (lock, cv) = &*self.shared;
        let mut guard = match lock.lock() {
            Ok(g) => g,
            Err(e) => e.into_inner(),
        };
        if guard.active != active {
            guard.active = active;
            if active {
                cv.notify_all();
            }
        }
    }

    fn stop(&self) {
        let (lock, cv) = &*self.shared;
        let mut guard = match lock.lock() {
            Ok(g) => g,
            Err(e) => e.into_inner(),
        };
        guard.stop = true;
        guard.active = false;
        cv.notify_all();
    }
}

impl Drop for FramePacer {
    fn drop(&mut self) {
        self.stop();
    }
}

const POPUP_CLASS_NAME: &str = "BatTrayPopupWndClass";

/// Logical widths (before DPI scaling) shared by painting and the layout tests,
/// so localized labels cannot silently regress into an ellipsis.
const INTERVAL_PILL_W: i32 = 44;
const CHART_RANGE_PILL_W: i32 = 96;
/// Smallest font size the card meta row may shrink to before giving up.
const META_SHRINK_FLOOR_PX: i32 = 8;

pub(crate) fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

use crate::to_wide;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThemeColors {
    pub(crate) light: bool,
    pub(crate) bg: COLORREF,
    pub(crate) card_bg: COLORREF,
    pub(crate) card_hover: COLORREF,
    card_pinned_border: COLORREF,
    pub(crate) card_border: COLORREF,
    pub(crate) text_primary: COLORREF,
    pub(crate) text_secondary: COLORREF,
    pub(crate) text_muted: COLORREF,
    track_bg: COLORREF,
    pub(crate) divider: COLORREF,
    pub(crate) btn_hover: COLORREF,
    pub(crate) pill_bg: COLORREF,
    pub(crate) pill_active_bg: COLORREF,
    pub(crate) pill_active_fg: COLORREF,
    pub(crate) accent: COLORREF,
    pub(crate) accent_text: COLORREF,
    pub(crate) eta_fg: COLORREF,
    pub(crate) selection: COLORREF,
    pub(crate) pressed: COLORREF,
    pub(crate) danger: COLORREF,
    /// True in RustyFiles add-on mode; views use it to pick RustyFiles radii,
    /// fills and control shapes while legacy mode stays pixel-compatible.
    pub(crate) addon: bool,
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
                (212, 64, 14) // International Signal Orange (light)
            } else {
                (232, 80, 26) // International Signal Orange (dark)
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
                (212, 64, 14)
            } else {
                (232, 80, 26)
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
    pub(crate) fn for_pref(pref: ThemePref, accent_pref: AccentPref) -> Self {
        let is_light = match pref {
            ThemePref::Auto => is_apps_light_theme(),
            ThemePref::Light => true,
            ThemePref::Dark | ThemePref::Oled => false,
        };
        let rf = (pref != ThemePref::Oled)
            .then(|| crate::rustyfiles_sync::load_rustyfiles_theme(!is_light))
            .flatten()
            .filter(|t| (!t.dark) == is_light);
        let (ar, ag, ab) = if accent_pref == AccentPref::Auto
            && let Some(c) = rf.as_ref().and_then(|t| t.accent)
        {
            c
        } else {
            resolve_accent_rgb(accent_pref, is_light)
        };
        let accent = rgb(ar, ag, ab);
        let mut colors = if is_light {
            // Warm Alabaster Paper (Swiss / Braun light)
            Self {
                light: true,
                bg: rgb(244, 243, 239),
                card_bg: rgb(236, 234, 227),
                card_hover: rgb(229, 227, 219),
                card_pinned_border: accent,
                card_border: rgb(199, 195, 183),
                text_primary: rgb(20, 20, 19),
                text_secondary: rgb(89, 87, 80),
                text_muted: rgb(133, 130, 120),
                track_bg: rgb(221, 218, 208),
                divider: rgb(214, 211, 201),
                btn_hover: rgb(226, 223, 214),
                pill_bg: rgb(236, 234, 227),
                pill_active_bg: rgb(20, 20, 19),
                pill_active_fg: rgb(244, 243, 239),
                accent,
                accent_text: rgb(244, 243, 239),
                eta_fg: rgb(22, 163, 74),
                selection: rgb(229, 227, 219),
                pressed: rgb(226, 223, 214),
                danger: rgb(220, 38, 38),
                addon: false,
            }
        } else if pref == ThemePref::Oled {
            // True Obsidian Hardware Instrument
            Self {
                light: false,
                bg: rgb(5, 5, 6),
                card_bg: rgb(13, 13, 16),
                card_hover: rgb(22, 22, 26),
                card_pinned_border: accent,
                card_border: rgb(40, 40, 48),
                text_primary: rgb(243, 242, 238),
                text_secondary: rgb(154, 152, 145),
                text_muted: rgb(99, 98, 93),
                track_bg: rgb(30, 30, 36),
                divider: rgb(30, 30, 36),
                btn_hover: rgb(28, 28, 34),
                pill_bg: rgb(17, 17, 20),
                pill_active_bg: rgb(243, 242, 238),
                pill_active_fg: rgb(5, 5, 6),
                accent,
                accent_text: rgb(5, 5, 6),
                eta_fg: rgb(34, 197, 94),
                selection: rgb(22, 22, 26),
                pressed: rgb(28, 28, 34),
                danger: rgb(239, 68, 68),
                addon: false,
            }
        } else {
            // Matte Carbon (Swiss / Teenage Engineering dark)
            Self {
                light: false,
                bg: rgb(15, 15, 17),
                card_bg: rgb(21, 21, 24),
                card_hover: rgb(29, 29, 33),
                card_pinned_border: accent,
                card_border: rgb(50, 50, 56),
                text_primary: rgb(243, 242, 238),
                text_secondary: rgb(154, 152, 145),
                text_muted: rgb(99, 98, 93),
                track_bg: rgb(36, 36, 41),
                divider: rgb(38, 38, 43),
                btn_hover: rgb(34, 34, 39),
                pill_bg: rgb(24, 24, 28),
                pill_active_bg: rgb(243, 242, 238),
                pill_active_fg: rgb(15, 15, 17),
                accent,
                accent_text: rgb(15, 15, 17),
                eta_fg: rgb(34, 197, 94),
                selection: rgb(29, 29, 33),
                pressed: rgb(34, 34, 39),
                danger: rgb(239, 68, 68),
                addon: false,
            }
        };
        if let Some(rf) = rf {
            if let Some((r, g, b)) = rf.window_bg {
                colors.bg = rgb(r, g, b);
            }
            if let Some((r, g, b)) = rf.surface_bg {
                colors.card_bg = rgb(r, g, b);
            }
            if let Some((r, g, b)) = rf.hover_bg {
                colors.card_hover = rgb(r, g, b);
                colors.btn_hover = rgb(r, g, b);
            }
            if let Some((r, g, b)) = rf.border {
                colors.card_border = rgb(r, g, b);
                colors.divider = rgb(r, g, b);
            }
            if let Some((r, g, b)) = rf.text_primary {
                colors.text_primary = rgb(r, g, b);
            }
            if let Some((r, g, b)) = rf.text_secondary {
                colors.text_secondary = rgb(r, g, b);
            }
            if let Some((r, g, b)) = rf.text_muted {
                colors.text_muted = rgb(r, g, b);
            }
        }
        colors
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PopupView {
    Devices,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    CardColor(usize),
    CardThresh(usize),
    CardExpand(usize),
    ChartRange,
    ChartSample(i32),
    CardDetail(usize, u32),
    CardHide(usize),
    SettingItem(usize),
}

struct HitBox {
    rect: RECT,
    cmd_id: u32,
    hides_popup: bool,
}

#[derive(Clone)]
struct CardHitRects {
    device_id: String,
    pin: RECT,
    icon: Option<RECT>,
    up: Option<RECT>,
    down: Option<RECT>,
    rename: Option<RECT>,
    color: Option<RECT>,
    thresh: Option<RECT>,
    expand: Option<RECT>,
    hide: Option<RECT>,
}

impl Default for CardHitRects {
    fn default() -> Self {
        Self {
            device_id: String::new(),
            pin: unsafe { zeroed() },
            icon: None,
            up: None,
            down: None,
            rename: None,
            color: None,
            thresh: None,
            expand: None,
            hide: None,
        }
    }
}

/// State of the RustyFiles add-on look on the flyout (materials, HyperGlass).
struct AddonState {
    look_generation: u64,
    requested: Material,
    effective: Material,
    dark: bool,
    glass_attached: bool,
    glass_shown: bool,
    glass_failed: bool,
    glass_timer_ms: u32,
    glass_look: Option<GlassLook>,
    /// The popup window was created as a DirectComposition window. Once true
    /// it stays true even while a lost presenter is being rebuilt, so the
    /// paint path never mistakes device loss for the layered-window fallback.
    dcomp_mode: bool,
    presenter_retry_at: Option<Instant>,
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
    refresh_started: Option<Instant>,
    settings_rect: RECT,
    back_rect: RECT,
    bar_toggle_rect: RECT,
    tab_rects: [RECT; 3],
    card_hits: Vec<CardHitRects>,
    chart_range_rect: Option<RECT>,
    chart_rect: Option<RECT>,
    tracking_mouse: bool,
    motion_started: Option<Instant>,
    slide: Option<Slide>,
    card_transition: Option<CardTransition>,
    hover_transition: Option<HoverTransition>,
    theme_transition: Option<ThemeTransition>,
    displayed_theme: Option<ThemeColors>,
    last_dwm_style: Option<(bool, bool)>,
    motion_timer_interval: u32,
    pacer: Option<FramePacer>,
    detail_hits: Vec<(RECT, usize, u32)>,
    show_week: bool,
    anchor_top: Option<bool>,
    bar_anchor: Option<RECT>,
    setting_hits: Vec<HitBox>,
    clicked_pin_ids: VecDeque<String>,
    pending_pin_id: Option<String>,
    device_actions: VecDeque<(u32, String)>,
    scroll_y: i32,
    max_scroll_y: i32,
    cards_clip_top: i32,
    cards_clip_bottom: i32,
    appearance_advanced: bool,
    system_advanced: bool,
    addon: Option<AddonState>,
    presenter: Option<presenter::DcompPresenter>,
    paint_buf: Vec<u8>,
}

struct PopupInner {
    state: RefCell<PopupState>,
    pacer_pending: Arc<AtomicBool>,
    addon_mode: bool,
}

pub struct PopupWindow {
    pub hwnd: HWND,
    inner: Rc<PopupInner>,
}

impl PopupState {
    fn card_level(&self, id: &str, now: Instant) -> f32 {
        let expanded = self.expanded_device_id.as_deref() == Some(id);
        self.card_transition
            .as_ref()
            .map_or(if expanded { 1.0 } else { 0.0 }, |transition| {
                transition.level(id, expanded, now)
            })
    }

    fn set_expanded(&mut self, id: &str) {
        let now = Instant::now();
        let from = self
            .devices
            .iter()
            .map(|device| (device.id.clone(), self.card_level(&device.id, now)))
            .collect();
        self.expanded_device_id = if self.expanded_device_id.as_deref() == Some(id) {
            None
        } else {
            Some(id.to_owned())
        };
        self.card_transition = self
            .config
            .animations
            .enabled()
            .then_some(CardTransition { from, start: now });
    }

    fn hover_blend(&self) -> HoverBlend {
        self.hover_transition.as_ref().map_or_else(
            || HoverBlend::immediate(self.hover),
            |transition| transition.blend(self.hover, paint_now()),
        )
    }

    fn set_hover(&mut self, target: HoverTarget) {
        if motion::visual_hover(target) != motion::visual_hover(self.hover) {
            self.hover_transition = self
                .config
                .animations
                .enabled()
                .then(|| self.hover_blend().retarget(Instant::now()));
        }
        self.hover = target;
    }

    fn update_charge_motion(&mut self) {
        if self.visible
            && self.view == PopupView::Devices
            && self.config.animations.enabled()
            && self.devices.iter().any(DeviceBattery::is_charging)
        {
            if self.motion_started.is_none() {
                self.motion_started = Some(Instant::now());
            }
        } else {
            self.motion_started = None;
        }
    }

    fn animated_theme(&mut self) -> ThemeColors {
        let (pref, accent) = preview_preferences(self);
        let target = ThemeColors::for_pref(pref, accent);
        let now = paint_now();
        if !self.config.animations.enabled() {
            self.theme_transition = None;
        } else if self
            .theme_transition
            .as_ref()
            .map_or(self.displayed_theme, |t| Some(t.to))
            .is_some_and(|previous| previous != target)
        {
            self.theme_transition = self.displayed_theme.map(|from| ThemeTransition {
                from,
                to: target,
                start: now,
            });
        }
        let colors = self
            .theme_transition
            .as_ref()
            .map_or(target, |t| t.colors(now));
        self.displayed_theme = Some(colors);
        colors
    }

    fn refresh_animating(&self) -> bool {
        self.refresh_started.is_some()
            && self.visible
            && self.view == PopupView::Devices
            && self.config.animations.enabled()
    }

    fn dark_for_style(&self) -> bool {
        self.addon
            .as_ref()
            .map_or(!is_apps_light_theme(), |addon| addon.dark)
    }

    fn has_motion(&self) -> bool {
        self.slide.is_some()
            || self.refresh_animating()
            || (self.visible
                && (self.card_transition.is_some()
                    || self.hover_transition.is_some()
                    || self.theme_transition.is_some()
                    || self.motion_started.is_some()))
    }
}

fn apply_popup_opacity(hwnd: HWND, state: &PopupState, now: Instant) {
    if state.addon.is_some() && state.presenter.is_some() {
        // DirectComposition mode folds the slide opacity into the presented pixels.
        return;
    }
    let target = if state.addon.is_some() || !state.config.glass_effect {
        255.0f32
    } else {
        232.0f32
    };
    let alpha = state
        .slide
        .map_or(target, |slide| target * slide.opacity(now))
        .round()
        .clamp(0.0, 255.0) as u8;
    unsafe {
        SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
    }
}

fn update_motion_timer(hwnd: HWND, state: &mut PopupState) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
    let transient = state.slide.is_some()
        || (state.visible
            && (state.card_transition.is_some()
                || state.hover_transition.is_some()
                || state.theme_transition.is_some()));
    let interval = if transient {
        if let Some(ref pacer) = state.pacer {
            pacer.set_active(true);
            0
        } else {
            16
        }
    } else {
        if let Some(ref pacer) = state.pacer {
            pacer.set_active(false);
        }
        if state.has_motion() { 33 } else { 0 }
    };
    if interval != 0 && interval != state.motion_timer_interval {
        state.motion_timer_interval =
            if unsafe { SetTimer(hwnd, POPUP_MOTION_TIMER, interval, None) } != 0 {
                interval
            } else {
                0
            };
        if state.motion_timer_interval == 0 {
            state.slide = None;
            state.card_transition = None;
            state.hover_transition = None;
            state.theme_transition = None;
            state.motion_started = None;
        }
    } else if interval == 0 && state.motion_timer_interval != 0 {
        unsafe {
            KillTimer(hwnd, POPUP_MOTION_TIMER);
        }
        state.motion_timer_interval = 0;
    }
}

fn start_popup_motion(hwnd: HWND, state: &RefCell<PopupState>) {
    update_motion_timer(hwnd, &mut state.borrow_mut());
}

fn charge_progress(start: Option<Instant>) -> Option<f32> {
    start.map(|start| (paint_now().saturating_duration_since(start).as_secs_f32() / 1.25).fract())
}

fn cancel_pending_pin(hwnd: HWND, state: &mut PopupState) {
    if state.pending_pin_id.take().is_some() {
        unsafe {
            KillTimer(hwnd, POPUP_PIN_TIMER);
        }
    }
}

fn begin_close(hwnd: HWND, state: &mut PopupState) {
    if !state.visible {
        return;
    }
    cancel_pending_pin(hwnd, state);
    state.visible = false;
    state.last_hidden_at = Instant::now();
    if let Some(addon) = state.addon.as_mut() {
        set_glass_timer(hwnd, addon, 0);
    }
    state.motion_started = None;
    state.card_transition = None;
    state.hover_transition = None;
    state.theme_transition = None;
    let now = Instant::now();
    state.slide = state.config.animations.enabled().then(|| Slide {
        from: state.slide.map_or(0.0, |s| s.offset(now)),
        to: motion::SLIDE_DISTANCE,
        start: now,
        closing: true,
    });
    update_motion_timer(hwnd, state);
    if state.slide.is_none() {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

fn tick_popup_motion(hwnd: HWND, cell: &RefCell<PopupState>) {
    let (geometry, needs_repaint, close) = {
        let Ok(mut state) = cell.try_borrow_mut() else {
            return;
        };
        let now = Instant::now();
        let enabled = state.config.animations.enabled();
        let had_slide = state.slide.is_some();
        let geometry = had_slide || state.card_transition.is_some();
        let needs_repaint = had_slide
            || state.card_transition.is_some()
            || state.hover_transition.is_some()
            || state.theme_transition.is_some()
            || state.refresh_animating()
            || state.motion_started.is_some();
        let mut close = false;
        if let Some(slide) = state.slide
            && (!enabled || now.saturating_duration_since(slide.start) >= slide.duration())
        {
            close = slide.closing;
            state.slide = None;
        }
        if !enabled
            || !state.visible
            || state
                .card_transition
                .as_ref()
                .is_some_and(|t| now.duration_since(t.start) >= motion::CARD_DURATION)
        {
            state.card_transition = None;
        }
        if !enabled
            || !state.visible
            || state.hover_transition.as_ref().is_some_and(|transition| {
                now.saturating_duration_since(transition.start) >= motion::HOVER_DURATION
            })
        {
            state.hover_transition = None;
        }
        if (!enabled
            || !state.visible
            || state
                .theme_transition
                .as_ref()
                .is_some_and(|t| now.duration_since(t.start) >= motion::THEME_DURATION))
            && let Some(transition) = state.theme_transition.take()
        {
            state.displayed_theme = Some(transition.to);
        }
        if !enabled
            || !state.visible
            || state.view != PopupView::Devices
            || !state.devices.iter().any(DeviceBattery::is_charging)
        {
            state.motion_started = None;
        }
        update_motion_timer(hwnd, &mut state);
        (geometry, needs_repaint, close)
    };
    if close {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    } else if geometry {
        reposition_popup_hwnd_ex(hwnd, cell, false, needs_repaint);
    } else {
        unsafe {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

fn charging_started(previous: &[DeviceBattery], current: &[DeviceBattery]) -> bool {
    current.iter().any(|device| {
        device.is_charging()
            && previous
                .iter()
                .find(|old| old.id == device.id)
                .is_none_or(|old| !old.is_charging())
    })
}

pub(crate) fn surface_theme(pref: ThemePref, accent: AccentPref) -> ThemeColors {
    palette::for_surface(pref, accent)
}

pub(crate) fn blend_color(from: COLORREF, to: COLORREF, amount: f32) -> COLORREF {
    let channel = |shift: u32| {
        let a = ((from >> shift) & 255) as f32;
        let b = ((to >> shift) & 255) as f32;
        (a + (b - a) * amount.clamp(0.0, 1.0)).round() as u8
    };
    rgb(channel(0), channel(8), channel(16))
}

fn preview_preferences(state: &PopupState) -> (ThemePref, AccentPref) {
    let saved = (state.config.theme, state.config.accent);
    if state.view != PopupView::Settings || state.settings_tab != SettingsTab::Appearance {
        return saved;
    }
    let HoverTarget::SettingItem(index) = state.hover else {
        return saved;
    };
    let Some(hit) = state.setting_hits.get(index) else {
        return saved;
    };
    match hit.cmd_id {
        CMD_THEME_AUTO => (ThemePref::Auto, saved.1),
        CMD_THEME_DARK => (ThemePref::Dark, saved.1),
        CMD_THEME_LIGHT => (ThemePref::Light, saved.1),
        CMD_THEME_OLED => (ThemePref::Oled, saved.1),
        CMD_ACCENT_AUTO => (saved.0, AccentPref::Auto),
        CMD_ACCENT_CYAN => (saved.0, AccentPref::Cyan),
        CMD_ACCENT_PURPLE => (saved.0, AccentPref::Purple),
        CMD_ACCENT_GREEN => (saved.0, AccentPref::Green),
        CMD_ACCENT_ORANGE => (saved.0, AccentPref::Orange),
        CMD_ACCENT_ROSE => (saved.0, AccentPref::Rose),
        _ => saved,
    }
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
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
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

            let addon_mode = addon_look::follows_look();
            // RustyFiles/GPUI popup recipe: WS_CAPTION keeps DWM willing to
            // draw Mica/Acrylic backdrops; WM_NCCALCSIZE collapses the caption
            // so the window stays borderless.
            let style = if addon_mode {
                WS_CAPTION | WS_CLIPSIBLINGS | WS_CLIPCHILDREN
            } else {
                WS_POPUP | WS_CLIPCHILDREN
            };
            let dcomp_ex =
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_WINDOWEDGE;
            let layered_ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
            let mut hwnd = CreateWindowExW(
                if addon_mode { dcomp_ex } else { layered_ex },
                class_w.as_ptr(),
                to_wide("BatTray").as_ptr(),
                style,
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
            let mut dcomp = if addon_mode {
                presenter::DcompPresenter::new(hwnd)
            } else {
                None
            };
            if addon_mode && dcomp.is_none() {
                // DirectComposition is unavailable (for example an old or
                // headless session): keep the RustyFiles look with the legacy
                // layered window and an opaque Solid palette.
                DestroyWindow(hwnd);
                hwnd = CreateWindowExW(
                    layered_ex,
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
                dcomp = None;
            }

            let pacer = FramePacer::new(hwnd);
            let pacer_pending = pacer
                .as_ref()
                .map(|p| Arc::clone(&p.pending))
                .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
            let dcomp_mode = dcomp.is_some();
            let addon_state = addon_mode.then(|| {
                let (look, generation) = addon_look::current();
                AddonState {
                    look_generation: generation,
                    requested: look.material,
                    effective: Material::Solid,
                    dark: look.dark(),
                    glass_attached: false,
                    glass_shown: false,
                    glass_failed: false,
                    glass_timer_ms: 0,
                    glass_look: None,
                    dcomp_mode,
                    presenter_retry_at: None,
                }
            });
            let popup_state = PopupState {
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
                refresh_started: None,
                settings_rect: zeroed(),
                back_rect: zeroed(),
                bar_toggle_rect: zeroed(),
                tab_rects: [zeroed(); 3],
                card_hits: Vec::new(),
                chart_range_rect: None,
                chart_rect: None,
                tracking_mouse: false,
                motion_started: None,
                slide: None,
                card_transition: None,
                hover_transition: None,
                theme_transition: None,
                displayed_theme: None,
                last_dwm_style: Some((!is_apps_light_theme(), false)),
                motion_timer_interval: 0,
                pacer,
                detail_hits: Vec::new(),
                show_week: false,
                anchor_top: None,
                bar_anchor: None,
                setting_hits: Vec::new(),
                clicked_pin_ids: VecDeque::new(),
                pending_pin_id: None,
                device_actions: VecDeque::new(),
                scroll_y: 0,
                max_scroll_y: 0,
                cards_clip_top: 0,
                cards_clip_bottom: 0,
                appearance_advanced: false,
                system_advanced: false,
                addon: addon_state,
                presenter: dcomp,
                paint_buf: Vec::new(),
            };
            let inner = Rc::new(PopupInner {
                state: RefCell::new(popup_state),
                pacer_pending,
                addon_mode,
            });
            let ptr = Rc::as_ptr(&inner) as isize;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr);
            if addon_mode {
                sync_addon_material(hwnd, &mut inner.state.borrow_mut(), false);
            } else {
                apply_dwm_style(hwnd, !is_apps_light_theme(), false);
            }

            Some(Self { hwnd, inner })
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
            let mut state = self.inner.state.borrow_mut();
            let animate_charge = state.visible
                && state.view == PopupView::Devices
                && devices.iter().any(DeviceBattery::is_charging)
                && cfg.animations.enabled();
            if animate_charge
                && (state.motion_started.is_none() || charging_started(&state.devices, devices))
            {
                state.motion_started = Some(Instant::now());
            } else if !animate_charge {
                state.motion_started = None;
            }
            state.devices = devices.to_vec();
            state.device_stats = device_stats.clone();
            state.config = cfg.clone();
            if cfg.taskbar_floating.is_none() || !cfg.show_taskbar_bar {
                state.bar_anchor = None;
            }
            state.last_updated = last_updated.to_string();
            state.autostart_on = autostart_on;
            state.hotkey_active = hotkey_active;
            state.available_update = available_update.cloned();
            state.checking_updates = checking_updates;
            state.installing_update = installing_update;
            state.monitor_count = monitor_count.max(1);
            if state.visible && state.addon.is_none() {
                let next_style = (
                    !ThemeColors::for_pref(cfg.theme, cfg.accent).light,
                    cfg.glass_effect,
                );
                let style_changed = state.last_dwm_style != Some(next_style);
                if style_changed {
                    state.last_dwm_style = Some(next_style);
                }
                Some((next_style.0, next_style.1, style_changed))
            } else {
                None
            }
        };
        if let Some((dark, glass, style_changed)) = style {
            if style_changed {
                apply_dwm_style(self.hwnd, dark, glass);
                apply_popup_opacity(self.hwnd, &self.inner.state.borrow(), Instant::now());
            }
            reposition_popup_hwnd(self.hwnd, &self.inner.state, false);
        } else if self.inner.state.borrow().addon.is_some() {
            sync_addon_material(self.hwnd, &mut self.inner.state.borrow_mut(), false);
            if self.inner.state.borrow().visible {
                reposition_popup_hwnd(self.hwnd, &self.inner.state, false);
            }
        }
        start_popup_motion(self.hwnd, &self.inner.state);
    }

    /// Returns false for repeat clicks while the same device poll is pending.
    pub fn set_refreshing(&mut self, refreshing: bool) -> bool {
        let mut state = self.inner.state.borrow_mut();
        if state.refresh_started.is_some() == refreshing {
            return false;
        }
        state.refresh_started = refreshing.then(Instant::now);
        update_motion_timer(self.hwnd, &mut state);
        if state.visible && state.view == PopupView::Devices {
            unsafe { InvalidateRect(self.hwnd, &state.refresh_rect, 0) };
        }
        true
    }

    pub fn take_clicked_pin_device_id(&mut self) -> Option<String> {
        self.inner.state.borrow_mut().clicked_pin_ids.pop_front()
    }

    pub fn take_device_action(&mut self) -> Option<(u32, String)> {
        self.inner.state.borrow_mut().device_actions.pop_front()
    }

    pub fn toggle(&mut self) {
        self.toggle_at_bar(None);
    }

    pub fn toggle_at_bar(&mut self, bar: Option<RECT>) {
        let (visible, recently_hidden) = {
            let state = self.inner.state.borrow();
            (
                state.visible,
                state.last_hidden_at.elapsed() < Duration::from_millis(240),
            )
        };
        if visible {
            self.hide();
        } else if !recently_hidden {
            self.inner.state.borrow_mut().view = PopupView::Devices;
            self.inner.state.borrow_mut().bar_anchor = bar;
            self.show();
        }
    }

    pub fn show_settings(&mut self) {
        self.inner.state.borrow_mut().view = PopupView::Settings;
        self.inner.state.borrow_mut().bar_anchor = None;
        self.show();
    }

    pub fn is_open_or_animating(&self) -> bool {
        let st = self.inner.state.borrow();
        st.visible || st.slide.is_some()
    }

    fn show(&mut self) {
        let (dark, glass, style_changed) = {
            let mut state = self.inner.state.borrow_mut();
            let was_visible = state.visible;
            state.hover = HoverTarget::None;
            state.hover_transition = None;
            state.theme_transition = None;
            state.displayed_theme = None;
            state.card_transition = None;
            state.scroll_y = 0;
            state.visible = true;
            let animations = state.config.animations.enabled();
            state.slide = (!was_visible && animations).then(|| Slide {
                from: motion::SLIDE_DISTANCE,
                to: 0.0,
                start: Instant::now(),
                closing: false,
            });
            state.motion_started = (state.view == PopupView::Devices
                && state.devices.iter().any(DeviceBattery::is_charging)
                && animations)
                .then(Instant::now);
            let addon = state.addon.is_some();
            let next_style = if addon {
                (state.dark_for_style(), state.config.glass_effect)
            } else {
                (
                    !ThemeColors::for_pref(state.config.theme, state.config.accent).light,
                    state.config.glass_effect,
                )
            };
            let changed = !addon && state.last_dwm_style != Some(next_style);
            if !addon {
                state.last_dwm_style = Some(next_style);
            }
            (next_style.0, next_style.1, changed)
        };
        if style_changed {
            apply_dwm_style(self.hwnd, dark, glass);
        }
        if self.inner.state.borrow().addon.is_some() {
            sync_addon_material(self.hwnd, &mut self.inner.state.borrow_mut(), true);
            apply_popup_opacity(self.hwnd, &self.inner.state.borrow(), Instant::now());
            reposition_popup_hwnd(self.hwnd, &self.inner.state, true);
            unsafe {
                ShowWindow(self.hwnd, SW_SHOW);
                SetForegroundWindow(self.hwnd);
                InvalidateRect(self.hwnd, null(), 0);
            }
            let mut state = self.inner.state.borrow_mut();
            if let Some(addon) = state.addon.as_mut()
                && addon.glass_attached
            {
                glass::shown(self.hwnd as isize);
                set_glass_timer(self.hwnd, addon, 50);
            }
        } else {
            apply_popup_opacity(self.hwnd, &self.inner.state.borrow(), Instant::now());
            reposition_popup_hwnd(self.hwnd, &self.inner.state, true);
            unsafe {
                ShowWindow(self.hwnd, SW_SHOW);
                SetForegroundWindow(self.hwnd);
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
        start_popup_motion(self.hwnd, &self.inner.state);
    }

    pub fn hide(&mut self) {
        begin_close(self.hwnd, &mut self.inner.state.borrow_mut());
    }
}

impl Drop for PopupWindow {
    fn drop(&mut self) {
        let mut state = self.inner.state.borrow_mut();
        if let Some(addon) = state.addon.as_mut() {
            if addon.glass_attached {
                glass::detach(self.hwnd as isize);
                addon.glass_attached = false;
            }
            set_glass_timer(self.hwnd, addon, 0);
        }
        if !self.hwnd.is_null() {
            unsafe {
                KillTimer(self.hwnd, POPUP_PRESENTER_TIMER);
            }
        }
        state.presenter = None;
        if let Some(pacer) = state.pacer.as_ref() {
            pacer.stop();
        }
        drop(state);
        if !self.hwnd.is_null() && unsafe { IsWindow(self.hwnd) != 0 } {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
        }
    }
}

pub(super) fn can_disconnect_bt(device: &DeviceBattery) -> bool {
    device.connection == crate::model::ConnectionType::Bluetooth && !device.is_inactive()
}

pub(super) fn can_reset_history(device: &DeviceBattery) -> bool {
    device.has_stable_identity()
}

pub(super) fn collapsed_card_height(device: &DeviceBattery, s: &impl Fn(i32) -> i32) -> i32 {
    if device.is_inactive() { s(56) } else { s(92) }
}

fn expanded_extra(device: &DeviceBattery, addon: bool) -> i32 {
    let parts = if device.battery_parts.is_some() {
        20
    } else {
        0
    };
    let row2 = if can_reset_history(device) {
        if addon { 32 } else { 26 }
    } else {
        0
    };
    let row3 = if can_disconnect_bt(device) {
        if addon { 32 } else { 26 }
    } else {
        0
    };
    (if addon { 174 } else { 156 }) + parts + row2 + row3
}

fn compute_popup_size(state: &PopupState, dpi: u32, max_h_limit: i32) -> (i32, i32) {
    let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
    let width = s(368);
    match state.view {
        PopupView::Devices => {
            let header_h = s(46);
            let footer_h = s(42);
            let count = state.devices.len();
            let now = Instant::now();
            let body_h = if count == 0 {
                s(84)
            } else {
                state
                    .devices
                    .iter()
                    .map(|d| {
                        collapsed_card_height(d, &s)
                            + (s(expanded_extra(d, state.addon.is_some())) as f32
                                * state.card_level(&d.id, now))
                            .round() as i32
                    })
                    .sum()
            };
            let cap = s(740).min(max_h_limit.max(1));
            let total_h = (header_h + body_h + footer_h).min(cap);
            (width, total_h)
        }
        PopupView::Settings => (
            width,
            settings_content_height(state, &s).min(max_h_limit.max(1)),
        ),
    }
}

fn settings_content_height(state: &PopupState, s: &impl Fn(i32) -> i32) -> i32 {
    let chrome = s(46) + s(32) + s(44);
    let floating = state.config.taskbar_floating.is_some();
    let addon = state.addon.is_some();
    let body = match state.settings_tab {
        SettingsTab::Appearance => {
            let mut h = s(30) // taskbar bar toggle
                + s(60) // style 2x3 grid
                + s(30) // scale
                + s(30) // spacing
                + s(32) // position
                + s(30) // allow dragging
                + s(30) // show floating over fullscreen
                + s(34); // advanced toggle
            if !addon {
                h += s(32) + s(32); // theme, accent
            }
            if crate::addon_look::is_addon() {
                h += s(30); // follow RustyFiles look opt-out switch
            }
            if addon {
                h += s(46) + s(30); // info body + material row
            }
            if state.config.taskbar_style == TaskbarStyle::Ring {
                h += s(30);
            }
            if !floating && state.monitor_count > 1 {
                let mcount = state
                    .monitor_count
                    .min((CMD_MONITOR_MAX - CMD_MONITOR_BASE + 1) as usize);
                let total_pills = mcount + 1;
                let mon_row_h = if total_pills > 8 {
                    88
                } else if total_pills > 4 {
                    60
                } else {
                    32
                };
                h += s(mon_row_h);
                if state.config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL {
                    h += s(30);
                }
            }
            if state.appearance_advanced {
                let font_rows = (crate::font::PRESETS.len() as i32 + 2) / 3;
                if !addon {
                    h += s(34 + font_rows * 29 + 8); // font panel
                }
                h += s(30) // taskbar tone
                    + s(32) // animations
                    + s(30) // bar pill
                    + s(30); // bar opacity
                if !addon {
                    h += s(30); // glass effect
                }
                h += s(30) // monochrome
                    + s(30) // brand colors
                    + s(30) // color levels
                    + s(30) // multi tray icons
                    + s(30) // hide tray icons
                    + s(30) // hide sleeping
                    + s(30) // hide disconnected
                    + s(30); // only low or charging
                if !floating {
                    h += s(32); // offset
                }
            }
            h
        }
        SettingsTab::Notifications => {
            s(34) // low notify
                + s(34) // full notify
                + s(30) // quiet games
                + s(30) // low sound
                + s(30) // repeat critical
                + s(30) // connect notify
                + s(30) // abnormal drain notify
                + s(14) // divider gap
                + s(32) // custom sound
                + s(32) // low action
        }
        SettingsTab::System => {
            let mut h = s(32) // interval
                + s(58) // language 2x6 grid
                + s(30) // hotkey
                + s(30) // autostart
                + s(30) // auto update
                + s(34); // advanced toggle
            if !addon_look::is_addon() && state.config.auto_check_updates {
                h += s(30);
            }
            if !state.config.hidden_devices.is_empty() {
                h += s(2) + s(32);
            }
            if state.system_advanced {
                h += s(30) // sys battery
                    + s(30) // export json
                    + s(30) // rtss osd
                    + s(30) // hwinfo / aida64 sensors
                    + s(32) // backup
                    + s(32) // history export
                    + s(32) // custom devices
                    + s(30) // probe unknown
                    + s(32) // bt idle
                    + s(20) // providers header
                    + s(60); // providers 2x4 grid
            }
            h
        }
    };
    chrome + body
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

fn floating_popup_pos(wa: RECT, bar: RECT, w: i32, h: i32, margin: i32) -> (i32, i32, bool) {
    let min_x = wa.left + margin;
    let min_y = wa.top + margin;
    let below = wa.bottom - bar.bottom >= bar.top - wa.top;
    let x = bar.left + (bar.right - bar.left - w) / 2;
    let y = if below {
        bar.bottom + margin
    } else {
        bar.top - h - margin
    };
    (
        x.clamp(min_x, (wa.right - w - margin).max(min_x)),
        y.clamp(min_y, (wa.bottom - h - margin).max(min_y)),
        below,
    )
}

fn reposition_popup_hwnd(hwnd: HWND, state: &RefCell<PopupState>, use_cursor: bool) {
    reposition_popup_hwnd_ex(hwnd, state, use_cursor, true);
}

fn reposition_popup_hwnd_ex(
    hwnd: HWND,
    state: &RefCell<PopupState>,
    use_cursor: bool,
    mut force_repaint: bool,
) {
    unsafe {
        let dpi = addon_look::effective_dpi(GetDpiForWindow(hwnd).max(96));
        let margin = ((12.0 * dpi as f32) / 96.0).round() as i32;

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);

        let Ok(mut state_ref) = state.try_borrow_mut() else {
            return;
        };
        let bar_anchor = state_ref.bar_anchor;
        let hmon = if let Some(bar) = bar_anchor {
            MonitorFromRect(&bar, MONITOR_DEFAULTTONEAREST)
        } else if use_cursor {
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
        let now = Instant::now();
        let (w, h) = compute_popup_size(&state_ref, dpi, max_h_limit);
        if use_cursor {
            state_ref.anchor_top = Some(pt.y < wa.top + (wa.bottom - wa.top) / 2);
        }
        let preferred_edge = state_ref.anchor_top;
        let slide_offset = state_ref.slide.map_or(0, |slide| {
            (slide.offset(now) * dpi as f32 / 96.0).round() as i32
        });
        if state_ref.slide.is_some() && state_ref.addon.is_some() && state_ref.presenter.is_some() {
            // In DirectComposition mode the slide opacity lives in the painted
            // pixels, so every animation tick needs a fresh present.
            force_repaint = true;
        }
        apply_popup_opacity(hwnd, &state_ref, now);
        drop(state_ref);
        let w = w.min((wa.right - wa.left - margin * 2).max(1));

        let mut cur_rc: RECT = zeroed();
        let cur_opt =
            (windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut cur_rc) != 0)
                .then_some(cur_rc);
        let (x, y, below) = if let Some(bar) = bar_anchor {
            floating_popup_pos(wa, bar, w, h, margin)
        } else {
            let (x, inferred_y) = compute_popup_rect_pos(wa, pt, cur_opt, w, h, margin, use_cursor);
            let y = match preferred_edge {
                Some(true) => wa.top + margin,
                Some(false) => (wa.bottom - h - margin).max(wa.top + margin),
                None => inferred_y,
            };
            (x, y, preferred_edge == Some(true))
        };
        let y = y + if below { -slide_offset } else { slide_offset };

        let size_changed = cur_opt.is_none_or(|r| r.right - r.left != w || r.bottom - r.top != h);
        let pos_changed = cur_opt.is_none_or(|r| r.left != x || r.top != y);
        if size_changed {
            MoveWindow(hwnd, x, y, w, h, 0);
        } else if pos_changed {
            SetWindowPos(
                hwnd,
                null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        if force_repaint || size_changed {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut AccentPolicy,
    cb_data: usize,
}

/// Windows 10 fallback for acrylic backdrop when DWMWA_SYSTEMBACKDROP_TYPE (38)
/// is unsupported. Uses GetModuleHandleW on already-loaded user32.dll to avoid
/// leaking a LoadLibraryW refcount.
unsafe fn apply_win10_acrylic(hwnd: HWND, dark: bool, glass: bool) {
    const WCA_ACCENT_POLICY: u32 = 19;
    const ACCENT_DISABLED: u32 = 0;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

    let user32_name = to_wide("user32.dll");
    let hmod = unsafe { GetModuleHandleW(user32_name.as_ptr()) };
    if hmod.is_null() {
        return;
    }
    let proc = unsafe { GetProcAddress(hmod, c"SetWindowCompositionAttribute".as_ptr().cast()) };
    let Some(proc_fn) = proc else {
        return;
    };
    type SetWcaFn = unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> i32;
    let set_wca: SetWcaFn = unsafe { std::mem::transmute(proc_fn) };

    let (r, g, b) = crate::rustyfiles_sync::load_rustyfiles_theme(dark)
        .filter(|rf| rf.dark == dark)
        .and_then(|rf| rf.window_bg)
        .unwrap_or(if dark { (20, 22, 28) } else { (246, 247, 250) });
    let alpha: u32 = if dark { 0xCC } else { 0xD8 };
    let gradient_color = (alpha << 24) | ((b as u32) << 16) | ((g as u32) << 8) | (r as u32);

    let mut policy = AccentPolicy {
        accent_state: if glass {
            ACCENT_ENABLE_ACRYLICBLURBEHIND
        } else {
            ACCENT_DISABLED
        },
        accent_flags: if glass { 2 } else { 0 },
        gradient_color: if glass { gradient_color } else { 0 },
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: WCA_ACCENT_POLICY,
        pv_data: &mut policy,
        cb_data: size_of::<AccentPolicy>(),
    };
    unsafe {
        set_wca(hwnd, &mut data);
    }
}

fn apply_dwm_style(hwnd: HWND, dark: bool, glass: bool) {
    unsafe {
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if ex_style & (WS_EX_LAYERED as i32) == 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_LAYERED as i32);
        }
        SetLayeredWindowAttributes(hwnd, 0, if glass { 232 } else { 255 }, LWA_ALPHA);
        let backdrop: i32 = if glass { 3 } else { 1 };
        let backdrop_hr = DwmSetWindowAttribute(
            hwnd,
            38u32, // DWMWA_SYSTEMBACKDROP_TYPE (3 = Acrylic, 1 = None)
            (&backdrop as *const i32) as *const _,
            size_of::<i32>() as u32,
        );
        if backdrop_hr != 0 {
            apply_win10_acrylic(hwnd, dark, glass);
        }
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

unsafe fn set_accent_policy(hwnd: HWND, state: u32, flags: u32, gradient_color: u32) -> bool {
    let user32_name = to_wide("user32.dll");
    let hmod = unsafe { GetModuleHandleW(user32_name.as_ptr()) };
    if hmod.is_null() {
        return false;
    }
    let Some(proc) =
        (unsafe { GetProcAddress(hmod, c"SetWindowCompositionAttribute".as_ptr().cast()) })
    else {
        return false;
    };
    type SetWcaFn = unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> i32;
    let set_wca: SetWcaFn = unsafe { std::mem::transmute(proc) };
    let mut policy = AccentPolicy {
        accent_state: state,
        accent_flags: flags,
        gradient_color,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: 19,
        pv_data: &mut policy,
        cb_data: size_of::<AccentPolicy>(),
    };
    unsafe { set_wca(hwnd, &mut data) != 0 }
}

fn set_glass_timer(hwnd: HWND, addon: &mut AddonState, ms: u32) {
    if addon.glass_timer_ms == ms {
        return;
    }
    if ms == 0 {
        if addon.glass_timer_ms != 0 {
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::KillTimer(hwnd, POPUP_GLASS_TIMER);
            }
        }
        addon.glass_timer_ms = 0;
    } else {
        let set = unsafe { SetTimer(hwnd, POPUP_GLASS_TIMER, ms, None) };
        addon.glass_timer_ms = if set != 0 { ms } else { 0 };
    }
}

fn apply_addon_window_attrs(hwnd: HWND, look: &Look, dcomp: bool) {
    unsafe {
        let dark_val: i32 = i32::from(look.dark());
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark_val as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        let corner: i32 = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        let border_col: u32 = if dcomp {
            // DWMWA_COLOR_NONE: the painted surface carries the window edge.
            0xFFFF_FFFE
        } else {
            ThemeColors::for_addon_look(look, palette::PaletteBase::Solid, false).card_border
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&border_col as *const u32).cast(),
            size_of::<u32>() as u32,
        );
    }
}

/// Applies a base material (DWM backdrop) for add-on mode. Returns what was
/// actually applied after version/API fallbacks. `Material::Glass` maps to
/// Mica (or Solid) while HyperGlass is starting.
fn apply_addon_base(hwnd: HWND, material: Material, _addon: &mut AddonState) -> Material {
    let build = addon_look::windows_build();
    let supported = addon_look::materials_supported(build);
    // DWM Mica/Acrylic calls do not clear a legacy accent policy themselves.
    let _ = unsafe { set_accent_policy(hwnd, 0, 2, 0) };
    let applied = match material {
        Material::Solid => Material::Solid,
        Material::Mica if supported => Material::Mica,
        Material::MicaAlt if supported => Material::MicaAlt,
        Material::Acrylic if supported => Material::Acrylic,
        Material::Mica | Material::MicaAlt | Material::Acrylic => Material::Solid,
        Material::Glass => {
            if supported {
                Material::Mica
            } else {
                Material::Solid
            }
        }
    };
    let kind = match applied {
        Material::Mica => presenter::BACKDROP_MICA,
        Material::MicaAlt => presenter::BACKDROP_MICA_ALT,
        Material::Acrylic => presenter::BACKDROP_ACRYLIC,
        Material::Solid | Material::Glass => presenter::BACKDROP_NONE,
    };
    let ok = presenter::set_dwm_backdrop(hwnd, kind);
    if !ok && applied != Material::Solid {
        let _ = presenter::set_dwm_backdrop(hwnd, presenter::BACKDROP_NONE);
        return Material::Solid;
    }
    applied
}

fn sync_addon_material(hwnd: HWND, state: &mut PopupState, force_repaint: bool) {
    let (look, generation) = addon_look::current();
    let Some(addon) = state.addon.as_mut() else {
        return;
    };
    let generation_changed = addon.look_generation != generation;
    if generation_changed {
        if addon.requested != look.material {
            // Choosing another material allows a fresh HyperGlass attempt.
            addon.glass_failed = false;
        }
        addon.look_generation = generation;
    }
    let force_repaint = force_repaint || generation_changed;
    addon.requested = look.material;
    let build = addon_look::windows_build();
    let effective =
        addon_look::effective_material(look.material, look.is_black(), build, addon.glass_failed);
    if !addon.dcomp_mode {
        // Layered fallback: no DWM backdrop or HyperGlass can show through.
        if addon.glass_attached {
            glass::detach(hwnd as isize);
            addon.glass_attached = false;
            addon.glass_shown = false;
            addon.glass_look = None;
        }
        set_glass_timer(hwnd, addon, 0);
        addon.effective = Material::Solid;
        addon.dark = look.dark();
        apply_addon_window_attrs(hwnd, &look, false);
        unsafe {
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
        if force_repaint {
            unsafe {
                InvalidateRect(hwnd, null(), 0);
            }
        }
        return;
    }
    apply_addon_window_attrs(hwnd, &look, true);
    let dark = look.dark();
    let mut repaint = force_repaint;
    match effective {
        Material::Glass => {
            let look_changed = addon.glass_look != Some(look.glass);
            if look_changed {
                addon.glass_look = Some(look.glass);
                glass::set_look(look.glass);
                glass::set_flat_maximized(true);
                glass::set_freeze_when_behind(false);
                if addon.glass_shown {
                    repaint = true;
                }
            }
            if !addon.glass_attached {
                let _ = apply_addon_base(hwnd, Material::Glass, addon);
                if glass::attach(hwnd as isize, dark) {
                    glass::set_freezable(hwnd as isize, true);
                    addon.glass_attached = true;
                    addon.glass_shown = false;
                    addon.glass_timer_ms = 0;
                    set_glass_timer(hwnd, addon, 50);
                    repaint = true;
                } else {
                    addon.glass_failed = true;
                    let fallback = addon_look::glass_fallback(build);
                    addon.effective = apply_addon_base(hwnd, fallback, addon);
                    set_glass_timer(hwnd, addon, 0);
                    repaint = true;
                }
            } else {
                if addon.dark != dark {
                    glass::set_dark(hwnd as isize, dark);
                }
                if addon.glass_timer_ms == 0 {
                    set_glass_timer(hwnd, addon, 50);
                }
            }
            if addon.glass_attached {
                addon.effective = Material::Glass;
            }
        }
        other => {
            if addon.glass_attached {
                glass::detach(hwnd as isize);
                addon.glass_attached = false;
                addon.glass_shown = false;
                addon.glass_look = None;
                set_glass_timer(hwnd, addon, 0);
                repaint = true;
            }
            let applied = apply_addon_base(hwnd, other, addon);
            if addon.effective != applied {
                repaint = true;
            }
            addon.effective = applied;
        }
    }
    if addon.dark != dark {
        addon.dark = dark;
        repaint = true;
    }
    if repaint {
        unsafe {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

fn poll_glass_state(hwnd: HWND, state: &mut PopupState) {
    let visible = state.visible;
    let Some(addon) = state.addon.as_mut() else {
        return;
    };
    if !addon.glass_attached || !addon.dcomp_mode || !visible {
        set_glass_timer(hwnd, addon, 0);
        return;
    }
    let mut repaint = false;
    let mut next_ms = 500u32;
    match glass::state(hwnd as isize) {
        glass::GlassState::Starting => {
            next_ms = if visible { 50 } else { 500 };
        }
        glass::GlassState::Running => {
            if !addon.glass_shown {
                addon.glass_shown = true;
                let _ = presenter::set_dwm_backdrop(hwnd, presenter::BACKDROP_NONE);
                let _ = unsafe { set_accent_policy(hwnd, 2, 2, 0) };
                glass::shown(hwnd as isize);
                repaint = true;
            }
            next_ms = 500;
        }
        glass::GlassState::Failed(_) => {
            glass::detach(hwnd as isize);
            addon.glass_attached = false;
            addon.glass_shown = false;
            addon.glass_look = None;
            addon.glass_failed = true;
            let build = addon_look::windows_build();
            let fallback = addon_look::glass_fallback(build);
            addon.effective = apply_addon_base(hwnd, fallback, addon);
            set_glass_timer(hwnd, addon, 0);
            repaint = true;
        }
        glass::GlassState::Off => {
            addon.glass_attached = false;
            addon.glass_shown = false;
            addon.glass_look = None;
            addon.effective = apply_addon_base(hwnd, Material::Solid, addon);
            set_glass_timer(hwnd, addon, 0);
            repaint = true;
        }
    }
    if addon.glass_attached {
        set_glass_timer(hwnd, addon, next_ms);
    }
    if repaint {
        unsafe {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

pub(crate) fn pt_in_rect(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let inner_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const PopupInner };
    if inner_ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let inner = unsafe { &*inner_ptr };
    let state_cell = &inner.state;
    if msg == WM_APP_POPUP_LAYOUT {
        reposition_popup_hwnd(hwnd, state_cell, false);
        return 0;
    }
    if msg == WM_NCCALCSIZE && wparam != 0 && inner.addon_mode {
        // Collapse the WS_CAPTION non-client area: client == window rect.
        // The RECT form (wParam == FALSE, e.g. move-only SetWindowPos) goes
        // through DefWindowProc like a normal framed window.
        return 0;
    }
    if msg == WM_NCACTIVATE && (wparam & 0xFFFF) == 0 && inner.addon_mode {
        // Keep the active Mica/Acrylic look even when another window takes focus.
        return unsafe { DefWindowProcW(hwnd, msg, 1, lparam) };
    }
    if msg == WM_DPICHANGED {
        unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
        return 0;
    }
    if msg == WM_TIMER && wparam == POPUP_MOTION_TIMER {
        tick_popup_motion(hwnd, state_cell);
        return 0;
    }
    if msg == WM_TIMER && wparam == POPUP_GLASS_TIMER {
        if let Ok(mut state) = state_cell.try_borrow_mut() {
            poll_glass_state(hwnd, &mut state);
        }
        return 0;
    }
    if msg == WM_TIMER && wparam == POPUP_PRESENTER_TIMER {
        if let Ok(state) = state_cell.try_borrow() {
            if state.presenter.is_some() {
                unsafe {
                    KillTimer(hwnd, POPUP_PRESENTER_TIMER);
                }
            } else {
                drop(state);
                unsafe {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
        }
        return 0;
    }
    if msg == WM_TIMER && wparam == POPUP_PIN_TIMER {
        if let Ok(mut state) = state_cell.try_borrow_mut() {
            unsafe {
                KillTimer(hwnd, POPUP_PIN_TIMER);
            }
            if let Some(id) = state.pending_pin_id.take()
                && unsafe { PostMessageW(state.owner_hwnd, WM_APP_POPUP_PIN_DEVICE, 0, 0) } != 0
            {
                state.clicked_pin_ids.push_back(id);
            }
        }
        return 0;
    }
    if msg == WM_APP_POPUP_MOTION {
        // Always clear pending even if state is temporarily borrowed so animations never wedge.
        inner.pacer_pending.store(false, Ordering::Release);
        tick_popup_motion(hwnd, state_cell);
        return 0;
    }
    let Ok(mut state) = state_cell.try_borrow_mut() else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    let state = &mut *state;
    if !state.visible
        && matches!(
            msg,
            WM_MOUSEMOVE
                | WM_LBUTTONUP
                | WM_RBUTTONUP
                | WM_LBUTTONDBLCLK
                | WM_MOUSEWHEEL
                | WM_KEYDOWN
        )
    {
        return 0;
    }

    match msg {
        WM_ERASEBKGND => 1,
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) == WA_INACTIVE as usize {
                begin_close(hwnd, state);
            }
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE {
                if state.view == PopupView::Settings {
                    switch_view(hwnd, state, PopupView::Devices);
                } else {
                    begin_close(hwnd, state);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if state.addon.as_ref().is_some_and(|a| a.glass_attached) {
                glass::pointer_over(hwnd as isize);
            }
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let new_hover = hit_test(state, x, y);
            if !state.tracking_mouse {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
                };
                let mut event = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                state.tracking_mouse = unsafe { TrackMouseEvent(&mut event) != 0 };
            }
            unsafe {
                let cursor = if matches!(new_hover, HoverTarget::None | HoverTarget::ChartSample(_))
                {
                    IDC_ARROW
                } else {
                    IDC_HAND
                };
                SetCursor(LoadCursorW(null_mut(), cursor));
            }
            if new_hover != state.hover {
                state.set_hover(new_hover);
                update_motion_timer(hwnd, state);
                unsafe {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            state.set_hover(HoverTarget::None);
            update_motion_timer(hwnd, state);
            unsafe {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            if let HoverTarget::Card(idx) = hit_test(state, x, y) {
                cancel_pending_pin(hwnd, state);
                post_device_action(state, idx, CMD_DEV_RENAME_BASE);
                hide_immediately(hwnd, state);
            }
            0
        }
        WM_RBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            if let HoverTarget::CardColor(idx) = hit_test(state, x, y) {
                post_device_action(state, idx, CMD_DEV_COLOR_PICK_BASE);
                hide_immediately(hwnd, state);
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
                HoverTarget::SettingsBtn => switch_view(hwnd, state, PopupView::Settings),
                HoverTarget::BackBtn => switch_view(hwnd, state, PopupView::Devices),
                HoverTarget::MultiToggle => unsafe {
                    PostMessageW(state.owner_hwnd, WM_APP_POPUP_TOGGLE_BAR, 0, 0);
                },
                HoverTarget::CardUp(idx) => post_device_action(state, idx, CMD_DEV_UP_BASE),
                HoverTarget::CardDown(idx) => post_device_action(state, idx, CMD_DEV_DOWN_BASE),
                HoverTarget::CardRename(idx) => {
                    post_device_action(state, idx, CMD_DEV_RENAME_BASE);
                    hide_immediately(hwnd, state);
                }
                HoverTarget::CardColor(idx) => post_device_action(state, idx, CMD_DEV_COLOR_BASE),
                HoverTarget::CardIcon(idx) => post_device_action(state, idx, CMD_DEV_ICON_BASE),
                HoverTarget::CardHide(idx) => post_device_action(state, idx, CMD_DEV_HIDE_BASE),
                HoverTarget::CardThresh(idx) => post_device_action(state, idx, CMD_DEV_THRESH_BASE),
                HoverTarget::CardExpand(idx) => {
                    if let Some(device_id) = state.card_hits.get(idx).map(|c| c.device_id.clone()) {
                        state.set_expanded(&device_id);
                        state.hover = HoverTarget::None;
                        state.hover_transition = None;
                        update_motion_timer(hwnd, state);
                        unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
                    }
                }
                HoverTarget::CardDetail(idx, cmd) => post_device_action(state, idx, cmd),
                HoverTarget::ChartRange => {
                    state.show_week = !state.show_week;
                    unsafe { InvalidateRect(hwnd, null(), 0) };
                }
                HoverTarget::ChartSample(_) => {
                    if let Some(exp_id) = state.expanded_device_id.as_deref()
                        && let Some(idx) = state.devices.iter().position(|d| d.id == exp_id)
                    {
                        post_device_action(state, idx, crate::tray::CMD_OPEN_DEVICE_CHART);
                    }
                }
                HoverTarget::SettingsTab(tab) => {
                    if state.settings_tab != tab {
                        state.settings_tab = tab;
                        state.setting_hits.clear();
                        state.scroll_y = 0;
                        state.hover = HoverTarget::None;
                        state.hover_transition = None;
                        update_motion_timer(hwnd, state);
                        unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
                    }
                }
                HoverTarget::Card(idx) => {
                    if let Some(id) = state.card_hits.get(idx).map(|c| c.device_id.clone()) {
                        cancel_pending_pin(hwnd, state);
                        let delay_ms = unsafe { GetDoubleClickTime() }.clamp(150, 500);
                        if unsafe { SetTimer(hwnd, POPUP_PIN_TIMER, delay_ms, None) } != 0 {
                            state.pending_pin_id = Some(id);
                        } else if unsafe {
                            PostMessageW(state.owner_hwnd, WM_APP_POPUP_PIN_DEVICE, 0, 0)
                        } != 0
                        {
                            state.clicked_pin_ids.push_back(id);
                        }
                    }
                }
                HoverTarget::SettingItem(idx) => {
                    if let Some(hit) = state.setting_hits.get(idx) {
                        let cmd = hit.cmd_id;
                        if cmd == CMD_LOCAL_TOGGLE_APPEARANCE_ADV {
                            state.appearance_advanced = !state.appearance_advanced;
                            state.setting_hits.clear();
                            state.scroll_y = 0;
                            state.hover = HoverTarget::None;
                            state.hover_transition = None;
                            update_motion_timer(hwnd, state);
                            unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
                        } else if cmd == CMD_LOCAL_TOGGLE_SYSTEM_ADV {
                            state.system_advanced = !state.system_advanced;
                            state.setting_hits.clear();
                            state.scroll_y = 0;
                            state.hover = HoverTarget::None;
                            state.hover_transition = None;
                            update_motion_timer(hwnd, state);
                            unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
                        } else {
                            if hit.hides_popup {
                                hide_immediately(hwnd, state);
                            }
                            unsafe {
                                PostMessageW(
                                    state.owner_hwnd,
                                    WM_APP_POPUP_COMMAND,
                                    cmd as usize,
                                    0,
                                );
                            }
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
                let dpi = addon_look::effective_dpi(unsafe { GetDpiForWindow(hwnd).max(96) });
                let step = ((36.0 * dpi as f32) / 96.0).round() as i32;
                let next = (state.scroll_y - (delta * step) / 120).clamp(0, state.max_scroll_y);
                if next != state.scroll_y {
                    state.scroll_y = next;
                    state.hover = HoverTarget::None;
                    state.hover_transition = None;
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

fn switch_view(hwnd: HWND, state: &mut PopupState, view: PopupView) {
    state.view = view;
    state.setting_hits.clear();
    state.card_hits.clear();
    state.detail_hits.clear();
    state.scroll_y = 0;
    state.hover = HoverTarget::None;
    state.hover_transition = None;
    state.update_charge_motion();
    update_motion_timer(hwnd, state);
    unsafe { PostMessageW(hwnd, WM_APP_POPUP_LAYOUT, 0, 0) };
}

fn hide_immediately(hwnd: HWND, state: &mut PopupState) {
    cancel_pending_pin(hwnd, state);
    state.visible = false;
    state.appearance_advanced = false;
    state.system_advanced = false;
    state.last_hidden_at = Instant::now();
    state.slide = None;
    state.card_transition = None;
    state.hover_transition = None;
    state.theme_transition = None;
    state.motion_started = None;
    update_motion_timer(hwnd, state);
    if let Some(addon) = state.addon.as_mut() {
        set_glass_timer(hwnd, addon, 0);
    }
    unsafe {
        ShowWindow(hwnd, SW_HIDE);
    }
}

fn post_device_action(state: &mut PopupState, index: usize, command: u32) {
    if let Some(card) = state.card_hits.get(index)
        && unsafe { PostMessageW(state.owner_hwnd, WM_APP_POPUP_DEVICE_ACTION, 0, 0) } != 0
    {
        state
            .device_actions
            .push_back((command, card.device_id.clone()));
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
            if state.chart_rect.is_some_and(|r| pt_in_rect(&r, x, y)) {
                return HoverTarget::ChartSample(x);
            }
            for (i, card) in state.card_hits.iter().enumerate() {
                if let Some(r) = card.up
                    && pt_in_rect(&r, x, y)
                {
                    return HoverTarget::CardUp(i);
                }
                if let Some(r) = card.down
                    && pt_in_rect(&r, x, y)
                {
                    return HoverTarget::CardDown(i);
                }
                if let Some(r) = card.rename
                    && pt_in_rect(&r, x, y)
                {
                    return HoverTarget::CardRename(i);
                }
                if let Some(r) = card.color
                    && pt_in_rect(&r, x, y)
                {
                    return HoverTarget::CardColor(i);
                }
                if let Some(r) = card.thresh
                    && pt_in_rect(&r, x, y)
                {
                    return HoverTarget::CardThresh(i);
                }
                if let Some(r) = card.expand
                    && pt_in_rect(&r, x, y)
                {
                    return HoverTarget::CardExpand(i);
                }
                if let Some(r) = card.hide
                    && pt_in_rect(&r, x, y)
                {
                    return HoverTarget::CardHide(i);
                }
                if let Some(r) = card.icon
                    && pt_in_rect(&r, x, y)
                {
                    return HoverTarget::CardIcon(i);
                }
                if pt_in_rect(&card.pin, x, y) {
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

/// Interface font face for a view: the look's font in add-on mode, the
/// configured / legacy-synced face otherwise.
pub(crate) fn ui_font_face(theme: &ThemeColors, configured: &str) -> String {
    if theme.addon {
        let (look, _) = addon_look::current();
        look.font
            .map(|face| crate::font::resolve_available(&face))
            .unwrap_or_else(|| crate::font::DEFAULT_FACE.to_owned())
    } else {
        crate::rustyfiles_sync::effective_ui_font(configured, !theme.light)
    }
}

pub(crate) fn create_ui_font(
    face: &str,
    height_px: i32,
    weight: i32,
) -> windows_sys::Win32::Graphics::Gdi::HFONT {
    crate::font::create(face, height_px, weight, CLEARTYPE_QUALITY as u32)
}

pub(crate) unsafe fn draw_text(hdc: HDC, text: &str, rect: &mut RECT, color: COLORREF, flags: u32) {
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
    floor_px: i32,
) -> i32 {
    let wide = to_wide(text);
    let len = (wide.len() - 1) as i32;
    let min_px = floor_px.clamp(1, size_px.max(1));
    let available = available_px.max(1);
    if len <= 0 || size_px <= min_px {
        return size_px;
    }
    unsafe {
        let mut px = size_px;
        while px > min_px {
            let font = create_ui_font(face, px, weight);
            let old = SelectObject(hdc, font);
            let mut measured: SIZE = zeroed();
            let ok = GetTextExtentPoint32W(hdc, wide.as_ptr(), len, &mut measured) != 0;
            SelectObject(hdc, old);
            DeleteObject(font);
            if !ok || measured.cx <= available {
                break;
            }
            let scaled =
                (i64::from(px) * i64::from(available) / i64::from(measured.cx.max(1))) as i32;
            px = scaled.clamp(min_px, px - 1);
        }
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
    floor_px: i32,
    text: &str,
    rect: &mut RECT,
    color: COLORREF,
    flags: u32,
) {
    let available = rect.right - rect.left;
    let px = fit_text_size(hdc, face, size_px, weight, text, available, floor_px);
    unsafe {
        let font = create_ui_font(face, px, weight);
        let old = SelectObject(hdc, font);
        draw_text(hdc, text, rect, color, flags & !DT_END_ELLIPSIS);
        SelectObject(hdc, old);
        DeleteObject(font);
    }
}

fn draw_round_box(
    canvas: &mut PopupCanvas<'_>,
    r: &RECT,
    radius: f32,
    fill: COLORREF,
    border: Option<COLORREF>,
) {
    canvas.draw_round_box(r, radius, fill, border);
}

fn draw_hover_box(
    canvas: &mut PopupCanvas<'_>,
    rect: &RECT,
    radius: f32,
    base: COLORREF,
    hovered: COLORREF,
    amount: f32,
) {
    if amount > 0.004 {
        canvas.fill_round_rect(rect, radius, blend_color(base, hovered, amount));
    }
}

fn draw_fluent_toggle(
    canvas: &mut PopupCanvas<'_>,
    r: &RECT,
    is_on: bool,
    hovered: f32,
    theme: &ThemeColors,
    s: &impl Fn(i32) -> i32,
) {
    if theme.addon {
        // RustyFiles / Fluent capsule switch: 40x20 track, 12 px knob.
        let cy = (r.top + r.bottom) as f32 * 0.5;
        let rad = ((r.bottom - r.top) as f32 * 0.5).max(1.0);
        let knob = s(6) as f32;
        if is_on {
            canvas.draw_round_box(r, rad, theme.accent, Some(theme.accent));
            canvas.fill_circle((r.right - s(4)) as f32 - knob, cy, knob, theme.accent_text);
        } else {
            let track = blend_color(theme.track_bg, theme.text_muted, hovered * 0.30);
            canvas.draw_round_box(r, rad, track, None);
            let knob_color = blend_color(theme.text_secondary, theme.text_primary, hovered);
            canvas.fill_circle((r.left + s(4)) as f32 + knob, cy, knob, knob_color);
        }
        return;
    }
    // Tactile Swiss hardware slide switch: crisp 3px rounded track + inner thumb.
    let rad = s(3) as f32;
    let fill = if is_on {
        theme.accent
    } else {
        blend_color(theme.track_bg, theme.btn_hover, hovered)
    };
    let border = if is_on {
        Some(blend_color(theme.accent, theme.text_primary, 0.22))
    } else {
        Some(theme.card_border)
    };
    canvas.draw_round_box(r, rad, fill, border);
    let pad = s(3);
    let thumb_h = (r.bottom - r.top - pad * 2).max(s(8));
    let thumb_w = (thumb_h + s(1)).min((r.right - r.left) / 2);
    let tx = if is_on {
        r.right - pad - thumb_w
    } else {
        r.left + pad
    };
    let thumb_rc = RECT {
        left: tx,
        top: r.top + pad,
        right: tx + thumb_w,
        bottom: r.top + pad + thumb_h,
    };
    let thumb_col = if is_on {
        rgb(248, 247, 244)
    } else if theme.light {
        rgb(96, 94, 86)
    } else {
        rgb(212, 210, 202)
    };
    canvas.fill_round_rect(&thumb_rc, s(2) as f32, thumb_col);
}

pub(crate) unsafe fn draw_pill_btn(
    canvas: &mut PopupCanvas<'_>,
    r: &RECT,
    label: &str,
    active: bool,
    hovered: f32,
    theme: &ThemeColors,
    s: &impl Fn(i32) -> i32,
) {
    if theme.addon {
        // RustyFiles chip: selected = accent 14 % tint + accent border + accent
        // text; idle = outlined hover fill; 6 px corners.
        let bg = if active {
            theme.pill_active_bg
        } else {
            blend_color(theme.pill_bg, theme.btn_hover, hovered)
        };
        let fg = if active {
            theme.pill_active_fg
        } else {
            theme.text_primary
        };
        let border = if active {
            Some(theme.accent)
        } else {
            Some(theme.card_border)
        };
        canvas.draw_round_box(r, s(6) as f32, bg, border);
        let mut txt_rc = *r;
        unsafe {
            draw_text(
                canvas.hdc(),
                label,
                &mut txt_rc,
                fg,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        return;
    }
    // Crisp 3px monochrome hardware keycap: active inverts ink, inactive uses hairline.
    let bg = if active {
        theme.pill_active_bg
    } else {
        blend_color(theme.pill_bg, theme.card_hover, hovered)
    };
    let fg = if active {
        theme.pill_active_fg
    } else {
        theme.text_primary
    };
    let border = if active {
        None
    } else {
        Some(blend_color(theme.divider, theme.card_border, 0.7))
    };
    canvas.draw_round_box(r, s(3) as f32, bg, border);
    let mut txt_rc = *r;
    unsafe {
        draw_text(
            canvas.hdc(),
            label,
            &mut txt_rc,
            fg,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

fn draw_sparkline(
    canvas: &mut PopupCanvas<'_>,
    r: &RECT,
    points: &[u8],
    color: COLORREF,
    theme: &ThemeColors,
    s: &impl Fn(i32) -> i32,
) {
    // Borderless inline telemetry trace directly on canvas.
    if points.len() < 2 {
        return;
    }
    let pad_x = s(2) as f32;
    let pad_y = s(2) as f32;
    let w = ((r.right - r.left) as f32 - pad_x * 2.0).max(4.0);
    let h = ((r.bottom - r.top) as f32 - pad_y * 2.0).max(4.0);
    let min_p = points.iter().copied().min().unwrap_or(0).saturating_sub(5);
    let max_p = (points.iter().copied().max().unwrap_or(100) + 5).min(100);
    let span = (max_p.saturating_sub(min_p)).max(10) as f32;

    let n = points.len();
    let coords: Vec<(f32, f32)> = points
        .iter()
        .enumerate()
        .map(|(i, &val)| {
            let px = r.left as f32 + pad_x + (i as f32 / (n - 1) as f32) * w;
            let norm = ((val.saturating_sub(min_p)) as f32 / span).clamp(0.0, 1.0);
            let py = r.bottom as f32 - pad_y - norm * h;
            (px, py)
        })
        .collect();
    let thickness = if theme.addon {
        (s(1) as f32).max(1.5)
    } else {
        (s(1) as f32).max(1.25)
    };
    canvas.draw_polyline(&coords, thickness, color);
}

fn nearest_chart_sample(
    points: &[(u64, u8)],
    now: u64,
    span: u64,
    fraction: f64,
) -> Option<(u64, u8)> {
    let start = now.saturating_sub(span);
    let offset = (span as f64 * fraction.clamp(0.0, 1.0)).round() as u64;
    let sought = start.saturating_add(offset).min(now);
    points
        .iter()
        .copied()
        .filter(|&(at, _)| at >= start && at <= now)
        .min_by_key(|&(at, _)| at.abs_diff(sought))
}

fn chart_sample_label(at: u64, percent: u8, now: u64) -> String {
    let hours = (at / 3600) % 24;
    let minutes = (at / 60) % 60;
    let age = (now.saturating_sub(at) / 60).min(u32::MAX as u64) as u32;
    format!(
        "{} · {:02}:{:02} UTC · {}",
        format_percent(percent),
        hours,
        minutes,
        format_duration_short(age)
    )
}

fn draw_detail_chart(
    canvas: &mut PopupCanvas<'_>,
    r: &RECT,
    points: &[(u64, u8)],
    time_window: (u64, u64),
    appearance: (COLORREF, Option<i32>),
    theme: &ThemeColors,
    s: &impl Fn(i32) -> i32,
) -> Option<(u64, u8)> {
    // Borderless architectural chart with 100% / 50% / 0% horizontal hairlines.
    let (color, hover_x) = appearance;
    let pad_x = s(2) as f32;
    let pad_y = s(4) as f32;
    let cw = ((r.right - r.left) as f32 - pad_x * 2.0).max(10.0);
    let (plot_top, bottom_y) = if theme.addon {
        ((r.top + s(2)) as f32, r.bottom as f32 - s(2) as f32)
    } else {
        ((r.top + s(24)) as f32, r.bottom as f32 - pad_y)
    };
    let ch = (bottom_y - plot_top).max(10.0);
    let x0 = r.left as f32 + pad_x;
    let x1 = r.right as f32 - pad_x;

    for gy in [plot_top, plot_top + ch * 0.5, bottom_y] {
        canvas.draw_line(x0, gy, x1, gy, 1.0, theme.divider);
    }

    let (now, span) = time_window;
    let selected = hover_x.and_then(|x| {
        nearest_chart_sample(
            points,
            now,
            span,
            f64::from(x - r.left - s(2)) / f64::from(cw),
        )
    });
    if !points.is_empty() {
        let start = now.saturating_sub(span);
        let coords: Vec<(f32, f32)> = points
            .iter()
            .map(|&(at, val)| {
                let elapsed = at.saturating_sub(start).min(span);
                let px = x0 + (elapsed as f64 / span.max(1) as f64 * f64::from(cw)) as f32;
                let norm = (val.min(100) as f32 / 100.0).clamp(0.0, 1.0);
                let py = bottom_y - norm * ch;
                (px, py)
            })
            .collect();
        canvas.fill_area_under_polyline(&coords, bottom_y, color, 0.10);
        canvas.draw_polyline(&coords, (s(2) as f32).max(1.75), color);

        let (mut last_px, mut last_py) = *coords.last().unwrap();
        if let Some((at, val)) = selected {
            last_px = x0
                + (at.saturating_sub(start).min(span) as f64 / span.max(1) as f64 * f64::from(cw))
                    as f32;
            last_py = bottom_y - (f32::from(val.min(100)) / 100.0) * ch;
            canvas.draw_line(last_px, plot_top, last_px, bottom_y, 1.0, theme.text_muted);
        }
        canvas.fill_circle(last_px, last_py, (s(3) as f32).max(2.5), color);
    }
    selected
}

fn combine_ground_passes(over_black: &[u8], over_white: &[u8], out: &mut [u8]) {
    let len = over_black.len().min(over_white.len()).min(out.len()) & !3;
    for i in (0..len).step_by(4) {
        let b0 = over_black[i];
        let g0 = over_black[i + 1];
        let r0 = over_black[i + 2];
        let tb = over_white[i].saturating_sub(b0);
        let tg = over_white[i + 1].saturating_sub(g0);
        let tr = over_white[i + 2].saturating_sub(r0);
        let transparency = tb.min(tg).min(tr);
        out[i] = b0;
        out[i + 1] = g0;
        out[i + 2] = r0;
        out[i + 3] = 255 - transparency;
    }
}

fn paint_popup_into(
    surface: &mut PopupSurface,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) {
    let mut canvas = surface.canvas();
    unsafe {
        SetBkMode(canvas.hdc(), TRANSPARENT as i32);
    }
    let rc = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    canvas.fill_rect(&rc, theme.bg);
    unsafe {
        match state.view {
            PopupView::Devices => paint_devices_view(&mut canvas, w, h, s, theme, state),
            PopupView::Settings => {
                let _ = paint_settings_view(&mut canvas, w, h, s, theme, state);
            }
        }
    }
}

fn present_addon_buffer(hwnd: HWND, state: &mut PopupState, w: i32, h: i32, opacity: f32) {
    if let Some(presenter) = state.presenter.as_mut() {
        if presenter.present(&state.paint_buf, w as u32, h as u32, opacity) {
            return;
        }
        if presenter.is_alive() {
            return;
        }
    }
    // Device lost (or no presenter yet, e.g. a retry after a failed rebuild):
    // rate-limit retries and release the old composition target before a new
    // presenter can bind the same HWND.
    if let Some(addon) = state.addon.as_ref()
        && addon
            .presenter_retry_at
            .is_some_and(|at| Instant::now() < at)
    {
        return;
    }
    // The old presenter's Drop clears its composition root before this call.
    state.presenter = None;
    let now = Instant::now();
    match presenter::DcompPresenter::new(hwnd) {
        Some(mut new_presenter) => {
            let _ = new_presenter.present(&state.paint_buf, w as u32, h as u32, opacity);
            state.presenter = Some(new_presenter);
            if let Some(addon) = state.addon.as_mut() {
                addon.presenter_retry_at = None;
            }
            unsafe {
                KillTimer(hwnd, POPUP_PRESENTER_TIMER);
            }
        }
        None => {
            if let Some(addon) = state.addon.as_mut() {
                addon.presenter_retry_at = Some(now + Duration::from_millis(500));
            }
            unsafe {
                SetTimer(hwnd, POPUP_PRESENTER_TIMER, 500, None);
            }
        }
    }
}

fn paint_addon_popup(
    hwnd: HWND,
    hdc: HDC,
    state: &mut PopupState,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
) {
    let (look, _) = addon_look::current();
    let now = Instant::now();
    let opacity = state.slide.map_or(1.0, |slide| slide.opacity(now));
    let Some(addon) = state.addon.as_ref() else {
        return;
    };
    let effective = addon.effective;
    let dcomp_mode = addon.dcomp_mode;
    let glass_shown = addon.glass_shown && effective == Material::Glass;
    let translucent = dcomp_mode
        && matches!(
            effective,
            Material::Mica | Material::MicaAlt | Material::Acrylic | Material::Glass
        );
    let frozen = freeze_paint_clock(now);
    let len = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if state.paint_buf.len() != len {
        state.paint_buf.resize(len, 0);
    }
    if translucent {
        let black =
            ThemeColors::for_addon_look(&look, palette::PaletteBase::Over(0, 0, 0), glass_shown);
        let white = ThemeColors::for_addon_look(
            &look,
            palette::PaletteBase::Over(255, 255, 255),
            glass_shown,
        );
        let (Some(mut surface_a), Some(mut surface_b)) = (
            PopupSurface::new_screen(w, h),
            PopupSurface::new_screen(w, h),
        ) else {
            restore_paint_clock(frozen);
            return;
        };
        paint_popup_into(&mut surface_a, w, h, s, &black, state);
        paint_popup_into(&mut surface_b, w, h, s, &white, state);
        restore_paint_clock(frozen);
        combine_ground_passes(surface_a.pixels(), surface_b.pixels(), &mut state.paint_buf);
        present_addon_buffer(hwnd, state, w, h, opacity);
    } else {
        let solid = ThemeColors::for_addon_look(&look, palette::PaletteBase::Solid, glass_shown);
        let Some(mut surface) = PopupSurface::new_screen(w, h) else {
            restore_paint_clock(frozen);
            return;
        };
        paint_popup_into(&mut surface, w, h, s, &solid, state);
        restore_paint_clock(frozen);
        if dcomp_mode {
            let pixels = surface.pixels();
            let copy = pixels.len().min(state.paint_buf.len());
            state.paint_buf[..copy].copy_from_slice(&pixels[..copy]);
            for alpha in state.paint_buf[..copy].iter_mut().skip(3).step_by(4) {
                *alpha = 255;
            }
            present_addon_buffer(hwnd, state, w, h, opacity);
        } else {
            // Layered fallback when DirectComposition is unavailable: paint
            // into this window's own BeginPaint DC.
            let canvas = surface.canvas();
            unsafe {
                if !hdc.is_null() {
                    BitBlt(hdc, 0, 0, w, h, canvas.hdc(), 0, 0, SRCCOPY);
                }
            }
        }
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
        let dpi = addon_look::effective_dpi(GetDpiForWindow(hwnd).max(96));
        let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
        if state.addon.is_some() {
            paint_addon_popup(hwnd, hdc, state, w, h, &s);
            EndPaint(hwnd, &ps);
            update_motion_timer(hwnd, state);
            return;
        }
        if hdc.is_null() {
            EndPaint(hwnd, &ps);
            return;
        }

        let Some(mut surface) = PopupSurface::new(hdc, w, h) else {
            EndPaint(hwnd, &ps);
            return;
        };
        let mut canvas = surface.canvas();
        SetBkMode(canvas.hdc(), TRANSPARENT as i32);

        let theme = state.animated_theme();

        canvas.fill_rect(&rc, theme.bg);

        match state.view {
            PopupView::Devices => paint_devices_view(&mut canvas, w, h, &s, &theme, state),
            PopupView::Settings => {
                paint_settings_view(&mut canvas, w, h, &s, &theme, state);
            }
        }

        BitBlt(hdc, 0, 0, w, h, canvas.hdc(), 0, 0, SRCCOPY);
        EndPaint(hwnd, &ps);
        update_motion_timer(hwnd, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC};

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

    #[test]
    fn floating_popup_follows_the_widget_and_fits_the_work_area() {
        let work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1032,
        };
        let top = RECT {
            left: -1910,
            top: 125,
            right: -1700,
            bottom: 169,
        };
        let bottom = RECT {
            left: -1100,
            top: 810,
            right: -900,
            bottom: 854,
        };
        assert_eq!(
            floating_popup_pos(work, top, 400, 420, 12),
            (-1908, 181, true)
        );
        assert_eq!(
            floating_popup_pos(work, bottom, 400, 420, 12),
            (-1200, 378, false)
        );
    }

    pub(super) fn state_fixture() -> PopupState {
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
            refresh_started: None,
            settings_rect: unsafe { zeroed() },
            back_rect: unsafe { zeroed() },
            bar_toggle_rect: unsafe { zeroed() },
            tab_rects: [unsafe { zeroed() }; 3],
            card_hits: Vec::new(),
            chart_range_rect: None,
            chart_rect: None,
            tracking_mouse: false,
            motion_started: None,
            slide: None,
            card_transition: None,
            hover_transition: None,
            theme_transition: None,
            displayed_theme: None,
            last_dwm_style: None,
            motion_timer_interval: 0,
            pacer: None,
            detail_hits: Vec::new(),
            show_week: false,
            anchor_top: None,
            bar_anchor: None,
            setting_hits: Vec::new(),
            clicked_pin_ids: VecDeque::new(),
            pending_pin_id: None,
            device_actions: VecDeque::new(),
            scroll_y: 0,
            max_scroll_y: 0,
            cards_clip_top: 0,
            cards_clip_bottom: 0,
            appearance_advanced: false,
            system_advanced: false,
            addon: None,
            presenter: None,
            paint_buf: Vec::new(),
        }
    }

    #[test]
    fn refresh_ignores_repeated_clicks_until_completion() {
        let mut popup = PopupWindow::new(null_mut(), &AppConfig::default(), false, false, 1)
            .expect("create hidden popup");
        assert!(popup.set_refreshing(true));
        let start = popup.inner.state.borrow().refresh_started;
        assert!(!popup.set_refreshing(true));
        assert_eq!(popup.inner.state.borrow().refresh_started, start);
        assert!(popup.set_refreshing(false));
        assert!(popup.inner.state.borrow().refresh_started.is_none());
        assert!(popup.set_refreshing(true));
    }

    #[test]
    fn refresh_motion_only_runs_on_the_visible_devices_view_with_animations() {
        let mut state = state_fixture();
        state.config.animations = AnimationPref::On;
        state.refresh_started = Some(Instant::now());
        assert!(!state.has_motion());
        state.visible = true;
        assert!(state.has_motion());
        state.view = PopupView::Settings;
        assert!(!state.has_motion());
        state.view = PopupView::Devices;
        state.config.animations = AnimationPref::Off;
        assert!(!state.has_motion());
        assert!(state.refresh_started.is_some());
        state.config.animations = AnimationPref::On;
        state.refresh_started = None;
        assert!(!state.has_motion());
    }

    #[test]
    fn rapid_hover_exit_and_chart_motion_preserve_fading_background() {
        let mut state = state_fixture();
        state.config.animations = AnimationPref::On;
        state.set_hover(HoverTarget::SettingsBtn);
        state.hover_transition.as_mut().unwrap().start = Instant::now() + Duration::from_secs(1);
        let before = state.hover_blend().amount(HoverTarget::SettingsBtn);
        state.set_hover(HoverTarget::ChartSample(100));
        let after = state.hover_blend().amount(HoverTarget::SettingsBtn);
        assert!((before - after).abs() < 0.1);
        let start = state.hover_transition.as_ref().unwrap().start;
        state.set_hover(HoverTarget::ChartSample(120));
        assert_eq!(state.hover_transition.as_ref().unwrap().start, start);
        state.set_hover(HoverTarget::None);
        assert_eq!(state.hover_transition.as_ref().unwrap().start, start);
    }

    #[test]
    fn partially_expanded_details_never_pin_the_device() {
        let mut state = state_fixture();
        state.config.animations = AnimationPref::On;
        let id = "hid:mouse".to_owned();
        state.devices.push(DeviceBattery {
            id: id.clone(),
            name: "Mouse".into(),
            kind: DeviceKind::Mouse,
            connection: crate::model::ConnectionType::Wireless24G,
            percent: Some(72),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: vec![72, 71],
            last_seen: Instant::now(),
        });
        state.expanded_device_id = Some(id.clone());
        state.card_transition = Some(CardTransition {
            from: [(id, 0.75)].into(),
            start: Instant::now() + Duration::from_secs(2),
        });
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let theme = ThemeColors::for_pref(ThemePref::Dark, AccentPref::Cyan);
            let mut canvas = PopupCanvas::headless(dc);
            paint_devices_view(&mut canvas, 368, 420, &|v| v, &theme, &mut state);
            let header = state.card_hits[0].pin;
            let x = (header.left + header.right) / 2;
            assert!(hit_test(&state, x, header.top + 20) == HoverTarget::Card(0));
            assert!(hit_test(&state, x, header.top + 120) == HoverTarget::None);
            state.card_transition = None;
            paint_devices_view(&mut canvas, 368, 420, &|v| v, &theme, &mut state);
            assert!(matches!(
                hit_test(&state, x, header.top + 120),
                HoverTarget::ChartSample(_)
            ));
            DeleteDC(dc);
        }
    }

    #[test]
    fn popup_animation_moves_a_real_window_and_keeps_bottom_anchor() {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
        let mut state = state_fixture();
        state.config.animations = AnimationPref::On;
        state.anchor_top = Some(false);
        state.visible = true;
        let cell = RefCell::new(state);
        unsafe {
            let class = to_wide("STATIC");
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                WS_POPUP,
                100,
                100,
                368,
                200,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null_mut(),
            );
            assert!(!hwnd.is_null());
            let read_rect = || {
                let mut rect = zeroed();
                assert_ne!(GetWindowRect(hwnd, &mut rect), 0);
                rect
            };
            reposition_popup_hwnd(hwnd, &cell, false);
            let settled: RECT = read_rect();
            cell.borrow_mut().slide = Some(Slide {
                from: motion::SLIDE_DISTANCE,
                to: 0.0,
                start: Instant::now() + Duration::from_millis(100),
                closing: false,
            });
            reposition_popup_hwnd(hwnd, &cell, false);
            let opening: RECT = read_rect();
            assert!(opening.top > settled.top);
            assert_eq!(opening.bottom - opening.top, settled.bottom - settled.top);
            cell.borrow_mut().slide = None;
            reposition_popup_hwnd(hwnd, &cell, false);
            let final_rect: RECT = read_rect();
            assert_eq!(final_rect.top, settled.top);
            assert_eq!(final_rect.bottom, settled.bottom);
            DestroyWindow(hwnd);
        }
    }

    #[test]
    fn chart_hover_selects_actual_sample_and_does_not_pin_card() {
        let points = [(100, 80), (150, 70), (200, 60), (250, 50)];
        assert_eq!(
            nearest_chart_sample(&points, 200, 100, 0.6),
            Some((150, 70))
        );
        assert_eq!(
            nearest_chart_sample(&points, 200, 100, 1.0),
            Some((200, 60))
        );
        assert_eq!(nearest_chart_sample(&[], 200, 100, 0.5), None);
        let mut state = state_fixture();
        state.cards_clip_top = 48;
        state.cards_clip_bottom = 200;
        state.chart_rect = Some(RECT {
            left: 10,
            top: 80,
            right: 300,
            bottom: 160,
        });
        state.chart_range_rect = Some(RECT {
            left: 14,
            top: 84,
            right: 108,
            bottom: 104,
        });
        state.card_hits.push(CardHitRects {
            pin: RECT {
                left: 0,
                top: 48,
                right: 310,
                bottom: 180,
            },
            ..Default::default()
        });
        assert!(hit_test(&state, 120, 120) == HoverTarget::ChartSample(120));
        assert!(hit_test(&state, 20, 90) == HoverTarget::ChartRange);
        state.cards_clip_bottom = 100;
        assert!(hit_test(&state, 120, 120) == HoverTarget::None);
    }

    #[test]
    fn charging_motion_only_restarts_on_new_charging_state() {
        let mut device = DeviceBattery {
            id: "hid:test".into(),
            name: "Mouse".into(),
            kind: DeviceKind::Mouse,
            connection: crate::model::ConnectionType::Wireless24G,
            percent: Some(30),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        let previous = [device.clone()];
        device.status = ChargeStatus::Charging;
        assert!(charging_started(&previous, std::slice::from_ref(&device)));
        assert!(!charging_started(
            std::slice::from_ref(&device),
            std::slice::from_ref(&device)
        ));
        assert_eq!(
            blend_color(rgb(0, 0, 0), rgb(100, 200, 240), 0.5),
            rgb(50, 100, 120)
        );
    }

    #[test]
    fn theme_and_accent_hover_preview_preserves_saved_preferences() {
        let mut state = state_fixture();
        state.view = PopupView::Settings;
        state.config.theme = ThemePref::Dark;
        state.config.accent = AccentPref::Cyan;
        for cmd_id in [CMD_THEME_LIGHT, CMD_ACCENT_ROSE] {
            state.setting_hits.push(HitBox {
                rect: unsafe { zeroed() },
                cmd_id,
                hides_popup: false,
            });
        }
        state.hover = HoverTarget::SettingItem(0);
        assert!(preview_preferences(&state) == (ThemePref::Light, AccentPref::Cyan));
        state.hover = HoverTarget::SettingItem(1);
        assert!(preview_preferences(&state) == (ThemePref::Dark, AccentPref::Rose));
        state.hover = HoverTarget::None;
        assert!(preview_preferences(&state) == (ThemePref::Dark, AccentPref::Cyan));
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
        st.appearance_advanced = true;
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
            let mut canvas = PopupCanvas::headless(dc);
            paint_settings_view(&mut canvas, dims.0, dims.1, &|n| n, &theme, &mut st);
            DeleteDC(dc);
        }
        assert!(
            st.setting_hits
                .iter()
                .any(|hit| hit.cmd_id == CMD_MONITOR_BASE + 7)
        );
    }

    #[test]
    fn physical_size_toggle_only_appears_for_all_monitors() {
        let mut st = state_fixture();
        st.view = PopupView::Settings;
        st.settings_tab = SettingsTab::Appearance;
        let theme = ThemeColors::for_pref(st.config.theme, st.config.accent);
        let all = crate::config::TASKBAR_MONITOR_ALL;
        for (count, selection, expected) in [(1, all, false), (2, 0, false), (2, all, true)] {
            st.monitor_count = count;
            st.config.taskbar_monitor = selection;
            let (w, h) = compute_popup_size(&st, 96, 1200);
            unsafe {
                let dc = CreateCompatibleDC(null_mut());
                assert!(!dc.is_null());
                let mut canvas = PopupCanvas::headless(dc);
                let bottom = paint_settings_view(&mut canvas, w, h, &|n| n, &theme, &mut st);
                DeleteDC(dc);
                assert!(bottom <= h - 44);
            }
            assert_eq!(
                st.setting_hits
                    .iter()
                    .any(|hit| hit.cmd_id == crate::tray::CMD_TOGGLE_MATCH_PRIMARY_SIZE),
                expected
            );
            let row = |id| {
                st.setting_hits
                    .iter()
                    .find(|hit| hit.cmd_id == id)
                    .unwrap()
                    .rect
            };
            let drag = row(crate::tray::CMD_TOGGLE_TASKBAR_DRAGGABLE);
            let fullscreen = row(crate::tray::CMD_TOGGLE_TASKBAR_SHOW_OVER_FULLSCREEN);
            assert_eq!(fullscreen.top, drag.bottom);
            // The Advanced row reserves its first pixel for the divider.
            assert_eq!(
                row(CMD_LOCAL_TOGGLE_APPEARANCE_ADV).top,
                fullscreen.bottom + 1
            );
            if expected {
                assert_eq!(
                    row(crate::tray::CMD_TOGGLE_MATCH_PRIMARY_SIZE).bottom,
                    drag.top
                );
            }
        }
    }

    #[test]
    fn floating_appearance_hides_dock_controls_and_keeps_redock_options() {
        let mut st = state_fixture();
        st.view = PopupView::Settings;
        st.settings_tab = SettingsTab::Appearance;
        st.appearance_advanced = true;
        st.monitor_count = 8;
        st.config.taskbar_monitor = crate::config::TASKBAR_MONITOR_ALL;
        st.config.taskbar_floating = Some((-1920, 1080));
        let (w, h) = compute_popup_size(&st, 96, 1400);
        let theme = ThemeColors::for_pref(st.config.theme, st.config.accent);
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let mut canvas = PopupCanvas::headless(dc);
            let bottom = paint_settings_view(&mut canvas, w, h, &|n| n, &theme, &mut st);
            DeleteDC(dc);
            assert!(bottom <= h - 44);
        }
        let has_command = |command| st.setting_hits.iter().any(|hit| hit.cmd_id == command);
        assert!(has_command(CMD_POS_LEFT));
        assert!(has_command(CMD_POS_RIGHT));
        assert!(has_command(crate::tray::CMD_TOGGLE_TASKBAR_DRAGGABLE));
        assert!(has_command(
            crate::tray::CMD_TOGGLE_TASKBAR_SHOW_OVER_FULLSCREEN
        ));
        assert!(!has_command(crate::tray::CMD_TOGGLE_MATCH_PRIMARY_SIZE));
        assert!(!st.setting_hits.iter().any(|hit| {
            (crate::tray::CMD_MONITOR_BASE..=crate::tray::CMD_MONITOR_MAX).contains(&hit.cmd_id)
        }));
        assert!(
            ![
                crate::tray::CMD_OFFSET_M50,
                crate::tray::CMD_OFFSET_M10,
                crate::tray::CMD_OFFSET_0,
                crate::tray::CMD_OFFSET_P10,
                crate::tray::CMD_OFFSET_P50,
            ]
            .into_iter()
            .any(has_command)
        );
    }

    #[test]
    fn settings_tabs_fit_within_content_height() {
        let mut st = state_fixture();
        st.view = PopupView::Settings;
        let theme = ThemeColors::for_pref(st.config.theme, st.config.accent);

        for dpi in [96u32, 120, 144] {
            let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
            for floating in [false, true] {
                for adv in [false, true] {
                    for style in [
                        TaskbarStyle::Full,
                        TaskbarStyle::Ring,
                        TaskbarStyle::Stacked,
                        TaskbarStyle::Bar,
                    ] {
                        for mon in [1usize, 2, 4, 8] {
                            st.settings_tab = SettingsTab::Appearance;
                            st.appearance_advanced = adv;
                            st.config.taskbar_style = style;
                            st.config.taskbar_floating = floating.then_some((-1920, 1080));
                            st.monitor_count = mon;
                            let dims = compute_popup_size(&st, dpi, 2000);
                            let bottom = unsafe {
                                let dc = CreateCompatibleDC(null_mut());
                                assert!(!dc.is_null());
                                let mut canvas = PopupCanvas::headless(dc);
                                let b = paint_settings_view(
                                    &mut canvas,
                                    dims.0,
                                    dims.1,
                                    &s,
                                    &theme,
                                    &mut st,
                                );
                                DeleteDC(dc);
                                b
                            };
                            let expected_h = settings_content_height(&st, &s);
                            assert_eq!(
                                bottom,
                                expected_h - s(44),
                                "Appearance (dpi={dpi}, floating={floating}, adv={adv}, style={style:?}, monitors={mon}) bottom={bottom} != body_bottom ({})",
                                expected_h - s(44)
                            );
                            if dpi == 96 {
                                assert!(
                                    st.setting_hits
                                        .iter()
                                        .any(|hit| hit.cmd_id == CMD_LOCAL_TOGGLE_APPEARANCE_ADV),
                                    "Appearance missing Advanced toggle"
                                );
                                if adv {
                                    assert!(
                                        st.setting_hits
                                            .iter()
                                            .any(|hit| hit.cmd_id == CMD_TOGGLE_MULTI),
                                        "Appearance missing Separate Tray Icon per Device toggle"
                                    );
                                }
                                assert_eq!(
                                    st.setting_hits
                                        .iter()
                                        .any(|hit| hit.cmd_id == CMD_TOGGLE_THIN_RING),
                                    style == TaskbarStyle::Ring,
                                    "Thin Ring toggle should only show for Ring style"
                                );
                                if !adv && mon == 1 && style == TaskbarStyle::Full {
                                    assert!(
                                        expected_h <= 480,
                                        "Collapsed Appearance should be compact (got {expected_h})"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        st.settings_tab = SettingsTab::Notifications;
        let dims = compute_popup_size(&st, 96, 1400);
        let notif_bottom = unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let mut canvas = PopupCanvas::headless(dc);
            let b = paint_settings_view(&mut canvas, dims.0, dims.1, &|n| n, &theme, &mut st);
            DeleteDC(dc);
            b
        };
        let notif_h = settings_content_height(&st, &|n| n);
        assert!(
            notif_bottom <= notif_h - 44,
            "Notifications bottom={notif_bottom} exceeds body_bottom ({notif_h} - 44)"
        );

        for adv in [false, true] {
            for auto_chk in [false, true] {
                for hidden in [false, true] {
                    st.settings_tab = SettingsTab::System;
                    st.system_advanced = adv;
                    st.config.auto_check_updates = auto_chk;
                    st.config.hidden_devices.clear();
                    if hidden {
                        st.config.hidden_devices.insert("dev:hidden".to_owned());
                    }
                    let dims = compute_popup_size(&st, 96, 1400);
                    let sys_bottom = unsafe {
                        let dc = CreateCompatibleDC(null_mut());
                        assert!(!dc.is_null());
                        let mut canvas = PopupCanvas::headless(dc);
                        let b = paint_settings_view(
                            &mut canvas,
                            dims.0,
                            dims.1,
                            &|n| n,
                            &theme,
                            &mut st,
                        );
                        DeleteDC(dc);
                        b
                    };
                    let sys_h = settings_content_height(&st, &|n| n);
                    assert!(
                        sys_bottom <= sys_h - 44,
                        "System (adv={adv}, auto={auto_chk}, hidden={hidden}) bottom={sys_bottom} exceeds body_bottom ({sys_h} - 44)"
                    );
                    assert!(
                        st.setting_hits
                            .iter()
                            .any(|hit| hit.cmd_id == CMD_LOCAL_TOGGLE_SYSTEM_ADV),
                        "System missing Advanced toggle"
                    );
                    assert!(
                        st.setting_hits.iter().any(|hit| hit.cmd_id == CMD_LANG_FR),
                        "System tab missing FR language button"
                    );
                    assert!(
                        st.setting_hits.iter().any(|hit| hit.cmd_id == CMD_LANG_KO),
                        "System tab missing KO language button"
                    );
                    assert!(
                        st.setting_hits.iter().any(|hit| hit.cmd_id == CMD_LANG_PT),
                        "System tab missing PT language button"
                    );
                    assert!(
                        st.setting_hits.iter().any(|hit| hit.cmd_id == CMD_LANG_PL),
                        "System tab missing PL language button"
                    );
                    assert_eq!(
                        st.setting_hits
                            .iter()
                            .any(|hit| hit.cmd_id == CMD_TOGGLE_PROVIDER_BASE),
                        adv,
                        "Provider toggle should appear iff System Advanced is expanded"
                    );
                }
            }
        }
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
            let mut canvas = PopupCanvas::headless(dc);
            paint_devices_view(&mut canvas, 368, 270, &|n| n, &theme, &mut st);
            DeleteDC(dc);
            let r = st.card_hits[0].rename.unwrap();
            let cr = st.card_hits[0].color.unwrap();
            // A new poll updates model state before Windows processes the queued repaint.
            st.devices[0] = make("new unpainted device");
            assert!(hit_test(&st, r.left + 1, r.top + 1) == HoverTarget::CardRename(0));
            assert!(hit_test(&st, cr.left + 1, cr.top + 1) == HoverTarget::CardColor(0));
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
        state.card_hits.push(CardHitRects {
            device_id: "hid:fixture".into(),
            ..Default::default()
        });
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
    fn floating_fullscreen_toggle_labels_fit_the_appearance_row() {
        let max_w = 368 - 2 * 16 - 48;
        for lang in [
            crate::i18n::Lang::Tr,
            crate::i18n::Lang::En,
            crate::i18n::Lang::De,
            crate::i18n::Lang::Es,
            crate::i18n::Lang::Ru,
            crate::i18n::Lang::Ja,
            crate::i18n::Lang::Zh,
            crate::i18n::Lang::Fr,
            crate::i18n::Lang::Ko,
            crate::i18n::Lang::Pt,
            crate::i18n::Lang::Pl,
        ] {
            let label = crate::i18n::strings_for(lang).show_floating_over_fullscreen_label;
            for face in crate::font::PRESETS {
                let width = gdi_text_width(face, 13, FW_NORMAL as i32, label);
                assert!(
                    width <= max_w,
                    "fullscreen label {label:?} needs {width}px (> {max_w}px) with {face}"
                );
            }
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
    fn french_and_korean_labels_fit_their_control_widths_in_every_preset() {
        let interval_w = INTERVAL_PILL_W;
        let chart_w = CHART_RANGE_PILL_W;
        for lang in [crate::i18n::Lang::Fr, crate::i18n::Lang::Ko] {
            let s = crate::i18n::strings_for(lang);
            for face in crate::font::PRESETS {
                for label in [
                    s.interval_short_30,
                    s.interval_short_60,
                    s.interval_short_180,
                    s.interval_short_300,
                ] {
                    let width = gdi_text_width(face, 11, FW_SEMIBOLD as i32, label);
                    assert!(
                        width <= interval_w,
                        "{label:?} needs {width}px but the {interval_w}px interval pill using {face} cannot fit it"
                    );
                }
                for label in [s.chart_range_7d_24h, s.chart_range_24h_7d] {
                    let width = gdi_text_width(face, 11, FW_NORMAL as i32, label);
                    assert!(
                        width <= chart_w,
                        "{label:?} needs {width}px but the {chart_w}px chart pill using {face} cannot fit it"
                    );
                }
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
                    let px = fit_text_size(
                        dc,
                        face,
                        11,
                        FW_NORMAL as i32,
                        &meta,
                        slot_w,
                        META_SHRINK_FLOOR_PX,
                    );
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

    #[test]
    fn taskbar_tone_labels_fit_their_pills_in_every_language() {
        for lang in [
            crate::i18n::Lang::Tr,
            crate::i18n::Lang::En,
            crate::i18n::Lang::De,
            crate::i18n::Lang::Es,
            crate::i18n::Lang::Ru,
            crate::i18n::Lang::Ja,
            crate::i18n::Lang::Zh,
            crate::i18n::Lang::Fr,
            crate::i18n::Lang::Ko,
            crate::i18n::Lang::Pt,
            crate::i18n::Lang::Pl,
        ] {
            let s = crate::i18n::strings_for(lang);
            for label in [s.theme_auto, s.tone_white, s.tone_black] {
                let width =
                    gdi_text_width(crate::font::DEFAULT_FACE, 11, FW_SEMIBOLD as i32, label);
                assert!(
                    width <= 56,
                    "tone label {label:?} needs {width}px (> 56px inside 64px pill)"
                );
            }
            for (kind, label, max_w) in [
                ("btn_browse", s.btn_browse, 56),
                ("monitor_primary", s.monitor_primary, 48),
                ("monitor_all", s.monitor_all, 48),
                ("lang_auto_short", s.lang_auto_short, 48),
                ("style_full", s.style_full, 68),
                ("style_compact", s.style_compact, 68),
                ("style_percent", s.style_percent, 68),
                ("style_ring", s.style_ring, 68),
                ("style_stacked", s.style_stacked, 68),
                ("style_bar", s.style_bar, 68),
                ("spacing_tight", s.spacing_tight, 52),
                ("spacing_normal", s.spacing_normal, 52),
                ("spacing_wide", s.spacing_wide, 52),
                ("pos_left", s.pos_left, 62),
                ("pos_right", s.pos_right, 62),
                ("btn_disconnect", s.btn_disconnect, 120),
                ("btn_reset_history", s.btn_reset_history, 148),
            ] {
                let width =
                    gdi_text_width(crate::font::DEFAULT_FACE, 11, FW_SEMIBOLD as i32, label);
                assert!(
                    width <= max_w,
                    "{kind} label {label:?} needs {width}px (> {max_w}px)"
                );
            }
        }
    }

    #[test]
    fn settings_tabs_fit_within_computed_content_height() {
        let cases = [
            (SettingsTab::Appearance, 1usize, false),
            (SettingsTab::Appearance, 3, false),
            (SettingsTab::Appearance, 8, false),
            (SettingsTab::Notifications, 1, false),
            (SettingsTab::System, 1, false),
            (SettingsTab::System, 1, true),
        ];
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            for (tab, monitors, has_hidden) in cases {
                let mut st = state_fixture();
                st.view = PopupView::Settings;
                st.settings_tab = tab;
                st.monitor_count = monitors;
                if has_hidden {
                    st.config.hidden_devices.insert("hid:test".into());
                }
                let (w, h) = compute_popup_size(&st, 96, 1200);
                let theme = ThemeColors::for_pref(st.config.theme, st.config.accent);
                let mut canvas = PopupCanvas::headless(dc);
                let bottom = paint_settings_view(&mut canvas, w, h, &|n| n, &theme, &mut st);
                let body_bottom = h - 44;
                assert!(
                    bottom <= body_bottom,
                    "{tab:?} (monitors={monitors}, hidden={has_hidden}) content bottom {bottom} overflows body_bottom {body_bottom}"
                );
            }
            DeleteDC(dc);
        }
    }

    #[test]
    fn inactive_devices_use_compact_card_height_and_expand_cleanly() {
        use crate::model::{ChargeStatus, ConnectionType};
        let make = |id: &str, status: ChargeStatus| DeviceBattery {
            id: id.into(),
            name: id.into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: None,
            status,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: vec![50, 48],
            last_seen: Instant::now(),
        };
        let active = make("active", ChargeStatus::Discharging);
        let sleeping = make("sleeping", ChargeStatus::Sleeping);
        let disconnected = make("disconnected", ChargeStatus::Disconnected);
        assert_eq!(collapsed_card_height(&active, &|v| v), 92);
        assert_eq!(collapsed_card_height(&sleeping, &|v| v), 56);
        assert_eq!(collapsed_card_height(&disconnected, &|v| v), 56);

        let mut st_active = state_fixture();
        st_active.devices.push(active);
        let (_, h_active) = compute_popup_size(&st_active, 96, 1000);

        let mut st_sleep = state_fixture();
        st_sleep.devices.push(sleeping.clone());
        let (_, h_sleep) = compute_popup_size(&st_sleep, 96, 1000);
        assert_eq!(h_active - h_sleep, 36);

        // Expanding an inactive device places the chart directly under the 56px header.
        st_sleep.expanded_device_id = Some(sleeping.id.clone());
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let theme = ThemeColors::for_pref(ThemePref::Dark, AccentPref::Cyan);
            let mut canvas = PopupCanvas::headless(dc);
            paint_devices_view(&mut canvas, 368, 420, &|v| v, &theme, &mut st_sleep);
            let header = st_sleep.card_hits[0].pin;
            assert_eq!(header.bottom - header.top, 56);
            let x = (header.left + header.right) / 2;
            assert!(hit_test(&st_sleep, x, header.top + 20) == HoverTarget::Card(0));
            assert!(matches!(
                hit_test(&st_sleep, x, header.top + 80),
                HoverTarget::ChartSample(_)
            ));
            DeleteDC(dc);
        }
    }

    #[test]
    fn fit_text_size_stops_at_intermediate_size() {
        let text = "Battery 88% - 2h 15m left";
        let full_w = gdi_text_width(crate::font::DEFAULT_FACE, 22, FW_NORMAL as i32, text);
        // Slightly narrower than 22px should shrink only a few px, never crushing to floor 8px.
        let slot_w = (full_w - 18).max(1);
        let fitted = unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let px = fit_text_size(
                dc,
                crate::font::DEFAULT_FACE,
                22,
                FW_NORMAL as i32,
                text,
                slot_w,
                8,
            );
            DeleteDC(dc);
            px
        };
        assert!(
            fitted < 22 && fitted > 12,
            "expected intermediate size, got {fitted}"
        );
    }
}

#[cfg(test)]
mod addon_popup_tests {
    use super::*;
    use crate::model::{ConnectionType, DeviceKind};

    fn device(id: &str, connection: ConnectionType, parts: bool) -> DeviceBattery {
        DeviceBattery {
            id: id.to_owned(),
            name: "Device".into(),
            kind: DeviceKind::Mouse,
            connection,
            percent: Some(80),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: parts.then_some(crate::model::BatteryParts::default()),
            history_points: vec![80],
            last_seen: Instant::now(),
        }
    }

    #[test]
    fn expanded_extra_addon_matches_design_and_legacy_stays() {
        let wireless = device("hid:1", ConnectionType::Wireless24G, false);
        let wireless_parts = device("hid:2", ConnectionType::Wireless24G, true);
        let bt = device("hid:3", ConnectionType::Bluetooth, false);
        let bt_parts = device("hid:4", ConnectionType::Bluetooth, true);
        let unstable = device("xinput:0", ConnectionType::Wireless24G, false);

        assert_eq!(expanded_extra(&unstable, true), 174);
        assert_eq!(expanded_extra(&unstable, false), 156);
        assert_eq!(expanded_extra(&wireless, true), 206);
        assert_eq!(expanded_extra(&wireless, false), 182);
        assert_eq!(expanded_extra(&wireless_parts, true), 226);
        assert_eq!(expanded_extra(&wireless_parts, false), 202);
        assert_eq!(expanded_extra(&bt, true), 238);
        assert_eq!(expanded_extra(&bt_parts, true), 258);
    }

    #[test]
    fn combine_ground_passes_recovers_alpha_and_premultiplied_colour() {
        let over_black = [10u8, 20, 30, 255, 13, 13, 13, 255, 0, 0, 0, 255];
        let over_white = [10u8, 20, 30, 255, 166, 166, 166, 255, 255, 255, 255, 255];
        let mut out = [0u8; 16];
        combine_ground_passes(&over_black, &over_white, &mut out);
        // Opaque pixel stays opaque with its colour.
        assert_eq!(out[0..4], [10, 20, 30, 255]);
        // 40 % dark wash: over black 13, over white 166 -> alpha 102.
        assert_eq!(out[4..7], [13, 13, 13]);
        assert_eq!(out[7], 102);
        // Clear pixel.
        assert_eq!(out[8..12], [0, 0, 0, 0]);
    }

    #[test]
    fn addon_devices_use_addon_expanded_height_and_fit_the_cap() {
        let mut state = super::tests::state_fixture();
        state
            .devices
            .push(device("hid:1", ConnectionType::Wireless24G, false));
        let (w, h) = compute_popup_size(&state, 96, 2000);
        assert_eq!(w, 368);
        assert_eq!(h, 46 + 92 + 42);
        state.expanded_device_id = Some("hid:1".into());
        state.addon = Some(AddonState {
            look_generation: 1,
            requested: Material::Solid,
            effective: Material::Solid,
            dark: true,
            glass_attached: false,
            glass_shown: false,
            glass_failed: false,
            glass_timer_ms: 0,
            glass_look: None,
            dcomp_mode: false,
            presenter_retry_at: None,
        });
        let (_, h_addon) = compute_popup_size(&state, 96, 2000);
        assert_eq!(h_addon, 46 + 92 + 206 + 42);
        // Legacy keeps its own expanded height (156 + 26 for the row-2 button).
        state.addon = None;
        let (_, h_legacy) = compute_popup_size(&state, 96, 2000);
        assert_eq!(h_legacy, 46 + 92 + 182 + 42);
        let (_, h_capped) = compute_popup_size(&state, 96, 300);
        assert_eq!(h_capped, 300);
    }
}
