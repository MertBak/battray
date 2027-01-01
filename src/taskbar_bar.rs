mod anchor;
pub(crate) use anchor::invalidate_monitor_name_cache;
mod animation;
use animation::FillTransition;

use anchor::*;
pub use anchor::{is_fullscreen_game_active, taskbar_monitor_count};

mod follow;
use follow::{DockFollow, DockHook, FollowStep, TrayHook, follow_step};

mod floating;
mod render;
mod widgets_protocol;

use crate::popup::palette::TaskbarTheme;
pub(crate) use render::brand_color_rgb_for_device;
pub(crate) use render::brand_color_rgb_with_override;
#[cfg(test)]
use render::downsample_mask;
use render::{Canvas, measure_text_width, paint_layered_bar, render_text_mask};

use std::collections::{HashMap, HashSet};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_NCRENDERING_ENABLED, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, Arc, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, ClientToScreen, CreateCompatibleDC, CreateDIBSection, CreatePen,
    CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, Ellipse, EnumDisplayMonitors,
    FW_SEMIBOLD, GetDC, GetMonitorInfoW, GetStockObject, GetTextExtentPoint32W, GetWindowRgnBox,
    HDC, HMONITOR, HOLLOW_BRUSH, LineTo, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
    MonitorFromWindow, MoveToEx, PS_SOLID, ReleaseDC, RoundRect, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, FindWindowExW, GA_PARENT,
    GW_CHILD, GW_HWNDNEXT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GWLP_USERDATA, GetAncestor,
    GetClassNameW, GetClientRect, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOP,
    HWND_TOPMOST, IDC_HAND, IsWindow, IsWindowVisible, KillTimer, LoadCursorW, PostMessageW,
    RegisterClassW, SW_HIDE, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetCursor, SetParent, SetTimer, SetWindowLongPtrW, SetWindowLongW,
    SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WINDOWPOS, WM_CANCELMODE,
    WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP,
    WM_TIMER, WM_WINDOWPOSCHANGING, WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{
    AppConfig, TaskbarPosition, TaskbarScale, TaskbarSpacing, TaskbarStyle, TaskbarTone,
};
use crate::i18n::{format_charge_eta, format_duration_short, format_eta, format_percent, tr};
use crate::icon::battery_bar_rgb;
use crate::model::{ChargeStatus, DeviceBattery, DeviceKind};

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_HOVER_TIP: usize = 101;
const TIMER_FILL: usize = 102;
const TIMER_BREATHE: usize = 103;
const TIMER_DRAG: usize = 104;
const SW_SHOWNOACTIVATE: i32 = 4;

pub const WM_APP_BAR_LEFT_CLICK: u32 = 0x8000 + 30;
pub const WM_APP_BAR_RIGHT_CLICK: u32 = 0x8000 + 31;
pub const WM_APP_BAR_MIDDLE_CLICK: u32 = 0x8000 + 32;
pub const WM_APP_BAR_PROTOCOL: u32 = 0x8000 + 33;
pub const WM_APP_BAR_FOLLOW: u32 = 0x8000 + 34;
pub const WM_APP_BAR_DRAG: u32 = 0x8000 + 35;

/// Longer than a dock slide: islands enter and leave the screen at slightly different times.
const ISLAND_SWITCH_DELAY: Duration = Duration::from_millis(600);

const BAR_CLASS_NAME: &str = "BatTrayTaskbarWidgetClass";
const TIP_CLASS_NAME: &str = "BatTrayHoverTipClass";

use crate::to_wide;

#[derive(Clone, Copy, PartialEq, Eq)]
struct BarGeometry {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

#[derive(Clone, PartialEq, Eq)]
struct BarAppearance {
    light: bool,
    style: TaskbarStyle,
    scale: TaskbarScale,
    spacing: TaskbarSpacing,
    effective_scale_pct: i32,
    has_backdrop: bool,
    dock_edge: DockEdge,
    pill_bg: bool,
    glass_effect: bool,
    monochrome: bool,
    brand_colors: bool,
    thin_ring: bool,
    bar_opacity_pct: u8,
    color_red_pct: u8,
    color_yellow_pct: u8,
    low_thresh: u8,
    position: TaskbarPosition,
    offset_px: i32,
    monitor: u8,
    ui_font: String,
    dpi: u32,
}

impl BarAppearance {
    fn from_state(st: &BarState, dpi: u32) -> Self {
        Self {
            light: st.effective_light(),
            style: st.style,
            scale: st.bar_scale,
            spacing: st.spacing,
            effective_scale_pct: (st.effective_scale * 100.0).round() as i32,
            has_backdrop: st.has_backdrop,
            dock_edge: st.dock_edge,
            pill_bg: st.pill_bg,
            glass_effect: st.glass_effect,
            monochrome: st.monochrome,
            brand_colors: st.brand_colors,
            thin_ring: st.thin_ring,
            bar_opacity_pct: st.bar_opacity_pct,
            color_red_pct: st.color_red_pct,
            color_yellow_pct: st.color_yellow_pct,
            low_thresh: st.low_battery_threshold,
            position: st.position,
            offset_px: st.offset_px,
            monitor: st.monitor_idx,
            ui_font: st.ui_font.clone(),
            dpi,
        }
    }
}

struct BarState {
    owner_hwnd: HWND,
    docked_parent: HWND,
    floating: floating::FloatingState,
    devices: Vec<DeviceBattery>,
    device_captions: Vec<Option<String>>,
    layout_count: usize,
    enabled: bool,
    style: TaskbarStyle,
    monochrome: bool,
    brand_colors: bool,
    thin_ring: bool,
    bar_opacity_pct: u8,
    color_red_pct: u8,
    color_yellow_pct: u8,
    low_battery_threshold: u8,
    device_thresholds: HashMap<String, u8>,
    device_colors: HashMap<String, crate::config::DeviceBrandColor>,
    position: TaskbarPosition,
    offset_px: i32,
    monitor_idx: u8,
    bar_scale: TaskbarScale,
    spacing: TaskbarSpacing,
    match_primary_size: bool,
    taskbar_tone: TaskbarTone,
    ui_font: String,
    effective_scale: f32,
    has_backdrop: bool,
    dock_edge: DockEdge,
    pill_bg: bool,
    glass_effect: bool,
    pulse_phase: bool,
    animations: crate::config::AnimationPref,
    fill_transitions: HashMap<String, FillTransition>,
    charge_breath_epoch: Option<Instant>,
    visible: bool,
    hovered_chip: Option<usize>,
    tracking_mouse: bool,
    chip_rects: Vec<RECT>,
    last_geom: Option<BarGeometry>,
    follow: Option<DockFollow>,
    island_missing_since: Option<Instant>,
    last_appearance: Option<BarAppearance>,
    tip_hwnd: HWND,
    tip_visible: bool,
    addon_theme: Option<TaskbarTheme>,
    addon_generation: u64,
}

impl BarState {
    fn effective_light(&self) -> bool {
        self.addon_theme.map_or_else(
            || self.taskbar_tone.effective_light_taskbar(),
            |theme| theme.light,
        )
    }
}

pub struct TaskbarWidget {
    pub hwnd: HWND,
    state: *const std::cell::RefCell<BarState>,
    extra_bars: Vec<TaskbarWidget>,
    protocol: Option<Arc<widgets_protocol::WidgetsCoordinator>>,
    is_root: bool,
    dock_hook: Option<DockHook>,
    tray_hook: Option<TrayHook>,
}

impl TaskbarWidget {
    pub fn new(owner_hwnd: HWND, enabled: bool) -> Option<Self> {
        let protocol = widgets_protocol::WidgetsCoordinator::start(owner_hwnd);
        Self::new_for_monitor(owner_hwnd, enabled, 0, protocol, true)
    }

    pub fn shutdown_protocol(&mut self) {
        if self.is_root
            && let Some(ref protocol) = self.protocol
        {
            protocol.shutdown();
        }
    }

    fn new_for_monitor(
        owner_hwnd: HWND,
        enabled: bool,
        monitor_idx: u8,
        protocol: Option<Arc<widgets_protocol::WidgetsCoordinator>>,
        is_root: bool,
    ) -> Option<Self> {
        unsafe {
            let hinst = GetModuleHandleW(null());
            let class_w = to_wide(BAR_CLASS_NAME);
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(bar_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_HAND),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_w.as_ptr(),
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                class_w.as_ptr(),
                to_wide("BatTrayBar").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if hwnd.is_null() {
                return None;
            }

            // The first redraw selects a specific monitor before choosing the shell.
            let docked_parent = null_mut();

            let tip_class_w = to_wide(TIP_CLASS_NAME);
            let tip_wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(DefWindowProcW),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: tip_class_w.as_ptr(),
            };
            RegisterClassW(&tip_wc);
            let tip_hwnd = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_LAYERED,
                tip_class_w.as_ptr(),
                to_wide("BatTrayTip").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );

            let state = Box::into_raw(Box::new(std::cell::RefCell::new(BarState {
                owner_hwnd,
                docked_parent,
                floating: Default::default(),
                devices: Vec::new(),
                device_captions: Vec::new(),
                layout_count: 0,
                enabled,
                style: TaskbarStyle::Full,
                monochrome: false,
                brand_colors: false,
                low_battery_threshold: 20,
                device_thresholds: HashMap::new(),
                device_colors: HashMap::new(),
                position: TaskbarPosition::Right,
                offset_px: 0,
                monitor_idx,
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
                fill_transitions: HashMap::new(),
                charge_breath_epoch: None,
                visible: false,
                hovered_chip: None,
                tracking_mouse: false,
                chip_rects: Vec::new(),
                last_geom: None,
                follow: None,
                island_missing_since: None,
                last_appearance: None,
                tip_hwnd,
                tip_visible: false,
                addon_theme: None,
                addon_generation: 0,
            })));

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);

            Some(Self {
                hwnd,
                state,
                extra_bars: Vec::new(),
                protocol,
                is_root,
                dock_hook: None,
                tray_hook: None,
            })
        }
    }

    pub fn is_alive(&self) -> bool {
        !self.hwnd.is_null() && unsafe { IsWindow(self.hwnd) != 0 }
    }

    pub fn has_dead_extra_bars(&self) -> bool {
        self.extra_bars.iter().any(|b| !b.is_alive())
    }

    pub fn update(&mut self, config: &AppConfig, devices: &[DeviceBattery]) {
        if self.dragging() {
            return;
        }
        let snapshot = AnchorSnapshot::capture();
        let mut desired: HashMap<String, widgets_protocol::DesiredMonitor> = HashMap::new();
        if config.taskbar_floating.is_none()
            && config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL
        {
            self.update_single(config, devices, 0, &snapshot, false, &mut desired);
            let target_extra = snapshot.monitor_count().min(8).saturating_sub(1);
            self.extra_bars.retain(|b| b.is_alive());
            while self.extra_bars.len() > target_extra {
                self.extra_bars.pop();
            }
            while self.extra_bars.len() < target_extra {
                let mon_idx = (self.extra_bars.len() + 1) as u8;
                let owner_hwnd = unsafe { (*self.state).borrow().owner_hwnd };
                if let Some(bar) = Self::new_for_monitor(
                    owner_hwnd,
                    config.show_taskbar_bar,
                    mon_idx,
                    self.protocol.clone(),
                    false,
                ) {
                    self.extra_bars.push(bar);
                } else {
                    break;
                }
            }
            for (i, extra) in self.extra_bars.iter_mut().enumerate() {
                extra.update_single(
                    config,
                    devices,
                    (i + 1) as u8,
                    &snapshot,
                    true,
                    &mut desired,
                );
            }
        } else {
            self.extra_bars.clear();
            self.update_single(
                config,
                devices,
                if config.taskbar_floating.is_some() {
                    0
                } else {
                    config.taskbar_monitor
                },
                &snapshot,
                false,
                &mut desired,
            );
        }
        self.sync_dock_hook();
        if let Some(ref protocol) = self.protocol {
            if config.show_taskbar_bar {
                protocol.sync_monitors(desired);
            } else {
                protocol.sync_monitors(HashMap::new());
            }
        }
    }

    fn update_single(
        &mut self,
        config: &AppConfig,
        devices: &[DeviceBattery],
        monitor_idx: u8,
        snapshot: &AnchorSnapshot,
        exact_monitor: bool,
        desired: &mut HashMap<String, widgets_protocol::DesiredMonitor>,
    ) {
        let (addon_theme, addon_generation) = if crate::addon_look::follows_look() {
            let (look, generation) = crate::addon_look::current();
            (Some(TaskbarTheme::for_look(&look)), generation)
        } else {
            (None, 0)
        };
        let effective_font = crate::rustyfiles_sync::effective_ui_font(
            &config.ui_font,
            !addon_theme.map_or_else(
                || config.taskbar_tone.effective_light_taskbar(),
                |theme| theme.light,
            ),
        );
        {
            let mut st = unsafe { (*self.state).borrow_mut() };
            if st.addon_generation != addon_generation {
                st.addon_generation = addon_generation;
                st.last_appearance = None;
            }
            st.addon_theme = addon_theme;
            st.animations = config.animations;
            st.enabled = config.show_taskbar_bar;
            if !config.taskbar_draggable && st.floating.pressed() {
                floating::cancel(self.hwnd, &mut st);
            }
            st.floating.draggable = config.taskbar_draggable;
            st.floating.center = config.taskbar_floating;
            st.floating.show_over_fullscreen = config.taskbar_show_over_fullscreen;
            st.style = config.taskbar_style;
            st.bar_scale = config.taskbar_scale;
            st.spacing = config.taskbar_spacing;
            st.match_primary_size = config.match_primary_size
                && config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL
                && monitor_idx != 0;
            st.taskbar_tone = config.taskbar_tone;
            st.thin_ring = config.thin_ring_bar;
            st.bar_opacity_pct =
                crate::config::normalize_taskbar_opacity(config.taskbar_opacity_pct);
            let (cr, cy) = crate::config::normalize_color_thresholds(
                config.color_red_pct,
                config.color_yellow_pct,
            );
            st.color_red_pct = cr;
            st.color_yellow_pct = cy;
            st.ui_font = effective_font;
            st.pill_bg = config.taskbar_pill_bg;
            st.glass_effect = config.glass_effect;
            st.monochrome = config.monochrome_bar;
            st.brand_colors = config.brand_colors_bar;
            st.low_battery_threshold = config.low_battery_threshold;
            st.device_thresholds.clone_from(&config.device_thresholds);
            st.device_colors.clone_from(&config.device_colors);
            st.position = config.taskbar_position;
            st.offset_px = config.taskbar_offset_px.clamp(
                -crate::config::TASKBAR_OFFSET_MAX_PX,
                crate::config::TASKBAR_OFFSET_MAX_PX,
            );
            if st.monitor_idx != monitor_idx {
                st.follow = None;
            }
            st.monitor_idx = monitor_idx;
            update_fill_transitions(&mut st, devices);
            st.device_captions = device_captions(&devices[..devices.len().min(5)]);
            st.devices = devices.to_vec();
        }
        self.redraw_and_anchor(true, snapshot, exact_monitor, desired);
        let (start_fill, tip_idx, tip_hide) = {
            let st = unsafe { (*self.state).borrow() };
            let start_fill = st.visible && !st.fill_transitions.is_empty();
            let tip_idx = if st.tip_visible {
                st.hovered_chip.filter(|&idx| idx < st.devices.len())
            } else {
                None
            };
            let tip_hide = st.tip_visible && tip_idx.is_none();
            (start_fill, tip_idx, tip_hide)
        };
        if start_fill {
            if unsafe { SetTimer(self.hwnd, TIMER_FILL, 32, None) } == 0 {
                unsafe { (*self.state).borrow_mut() }
                    .fill_transitions
                    .clear();
                self.redraw_and_anchor(true, snapshot, exact_monitor, desired);
            }
        } else {
            unsafe {
                KillTimer(self.hwnd, TIMER_FILL);
            }
        }
        {
            let mut st = unsafe { (*self.state).borrow_mut() };
            sync_breathe_timer(self.hwnd, &mut st);
        }
        if let Some(idx) = tip_idx {
            let mut st = unsafe { (*self.state).borrow_mut() };
            show_hover_tooltip(self.hwnd, &mut st, idx);
        } else if tip_hide {
            let mut st = unsafe { (*self.state).borrow_mut() };
            hide_hover_tooltip(self.hwnd, &mut st);
        }
    }

    pub fn tick_anchor(&mut self) {
        if self.dragging() {
            return;
        }
        if !unsafe { (*self.state).borrow() }.enabled {
            self.dock_hook = None;
            if let Some(ref protocol) = self.protocol {
                protocol.sync_monitors(HashMap::new());
            }
            return;
        }
        let snapshot = AnchorSnapshot::capture();
        let mut desired: HashMap<String, widgets_protocol::DesiredMonitor> = HashMap::new();
        self.tick_anchor_with(&snapshot, false, &mut desired);
        for extra in &mut self.extra_bars {
            extra.tick_anchor_with(&snapshot, true, &mut desired);
        }
        self.sync_dock_hook();
        if let Some(ref protocol) = self.protocol {
            protocol.sync_monitors(desired);
        }
    }

    fn sync_dock_hook(&mut self) {
        let follow_of = |bar: &Self| unsafe { (*bar.state).borrow() }.follow.map(|f| f.hwnd);
        let target = follow_of(self).or_else(|| self.extra_bars.iter().find_map(follow_of));
        let owner = unsafe { (*self.state).borrow() }.owner_hwnd;
        DockHook::sync(&mut self.dock_hook, owner, target);
    }

    /// Move with the dock island that just moved, appeared or disappeared.
    pub fn follow_dock(&mut self, island: HWND) {
        if self.dragging() {
            return;
        }
        let mut reanchor = self.follow_dock_single(island);
        for extra in &mut self.extra_bars {
            reanchor |= extra.follow_dock_single(island);
        }
        if reanchor {
            self.tick_anchor();
        }
    }

    /// A sliding island is not recognized as a dock until it is almost at rest, and its
    /// neighbours arrive at other times. Returns whether our island is on screen while the
    /// anchor scan must not override it; gives up after `ISLAND_SWITCH_DELAY`.
    fn hold_for_island(&self, anchor: Option<HWND>) -> Option<bool> {
        let mut st = unsafe { (*self.state).borrow_mut() };
        let missing = st
            .follow
            .filter(|f| Some(f.hwnd) != anchor && unsafe { IsWindow(f.hwnd) != 0 })
            .map(|f| f.shown_glass().is_some())
            .filter(|&shown| shown || anchor.is_some());
        if missing.is_none() {
            st.island_missing_since = None;
            return None;
        }
        let since = *st.island_missing_since.get_or_insert_with(Instant::now);
        missing.filter(|_| since.elapsed() < ISLAND_SWITCH_DELAY)
    }

    fn follow_dock_single(&mut self, island: HWND) -> bool {
        let (follow, visible) = {
            let st = unsafe { (*self.state).borrow() };
            match st.follow {
                Some(follow) if st.enabled && follow.hwnd == island => (follow, st.visible),
                _ => return false,
            }
        };
        let glass = follow.shown_glass();
        match follow_step(follow.glass, glass, visible) {
            FollowStep::Stay => false,
            FollowStep::Reanchor => true,
            FollowStep::Hide => {
                self.hide_single();
                false
            }
            FollowStep::MoveBy(dx, dy) | FollowStep::ShowAt(dx, dy) => {
                if !visible {
                    let monitor = unsafe { MonitorFromWindow(island, MONITOR_DEFAULTTONEAREST) };
                    if fullscreen_on_monitor(monitor) {
                        return false;
                    }
                }
                let moved = {
                    let mut st = unsafe { (*self.state).borrow_mut() };
                    if st.tip_visible {
                        hide_hover_tooltip(self.hwnd, &mut st);
                    }
                    st.follow = glass.map(|glass| DockFollow { glass, ..follow });
                    st.last_geom.as_mut().map(|geom| {
                        geom.x += dx;
                        geom.y += dy;
                        *geom
                    })
                };
                let Some(geom) = moved else {
                    return true;
                };
                let mut flags = SWP_NOACTIVATE | SWP_NOSIZE;
                if visible {
                    flags |= SWP_NOZORDER;
                } else {
                    flags |= SWP_SHOWWINDOW;
                    let mut st = unsafe { (*self.state).borrow_mut() };
                    st.visible = true;
                    // Readings may have changed while hidden; the next anchor tick repaints.
                    st.last_appearance = None;
                }
                unsafe {
                    SetWindowPos(self.hwnd, HWND_TOPMOST, geom.x, geom.y, 0, 0, flags);
                }
                false
            }
        }
    }

    fn tick_anchor_with(
        &mut self,
        snapshot: &AnchorSnapshot,
        exact_monitor: bool,
        desired: &mut HashMap<String, widgets_protocol::DesiredMonitor>,
    ) {
        if !self.is_alive() {
            return;
        }
        let force_redraw = {
            let mut st = unsafe { (*self.state).borrow_mut() };
            if !st.enabled {
                return;
            }
            let light = st.effective_light();
            let theme_changed = st.last_appearance.as_ref().is_none_or(|a| a.light != light);
            let has_critical = st.devices.iter().take(st.layout_count).any(|d| {
                !d.is_charging() && !d.is_inactive() && matches!(d.percent, Some(p) if p <= 10)
            });
            let was_pulsing = st.pulse_phase;
            if has_critical && st.animations.enabled() {
                st.pulse_phase = !st.pulse_phase;
            } else {
                st.pulse_phase = false;
            }
            theme_changed || was_pulsing != st.pulse_phase
        };
        self.redraw_and_anchor(force_redraw, snapshot, exact_monitor, desired);
        let mut st = unsafe { (*self.state).borrow_mut() };
        sync_breathe_timer(self.hwnd, &mut st);
    }

    /// Ultra-fast Z-order guard triggered immediately by WinEvent hook.
    pub fn reassert_zorder(&mut self) {
        if self.dragging() || !self.is_alive() {
            return;
        }
        let center = unsafe { (*self.state).borrow() }.floating.center;
        if let Some((x, y)) = center {
            let mut st = unsafe { (*self.state).borrow_mut() };
            if st.enabled {
                let show_over_fullscreen = st.floating.show_over_fullscreen;
                if floating::place(self.hwnd, &mut st, POINT { x, y }, None, false).is_none() {
                    drop(st);
                    self.hide_single();
                } else if show_over_fullscreen {
                    drop(st);
                    unsafe {
                        SetWindowPos(
                            self.hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                        );
                    }
                }
            }
            return;
        }
        let need_snapshot = unsafe { (*self.state).borrow() }.docked_parent.is_null()
            || self
                .extra_bars
                .iter()
                .any(|b| unsafe { (*b.state).borrow() }.docked_parent.is_null());
        let snapshot = need_snapshot.then(AnchorSnapshot::capture);
        self.reassert_zorder_single(snapshot.as_ref(), false);
        for extra in &mut self.extra_bars {
            extra.reassert_zorder_single(snapshot.as_ref(), true);
        }
    }

    fn reassert_zorder_single(&mut self, snapshot: Option<&AnchorSnapshot>, exact_monitor: bool) {
        if !self.is_alive() {
            return;
        }
        let (enabled, docked_parent, monitor_idx, visible) = {
            let st = unsafe { (*self.state).borrow() };
            (st.enabled, st.docked_parent, st.monitor_idx, st.visible)
        };
        if !enabled {
            return;
        }
        if !docked_parent.is_null() {
            unsafe {
                if IsWindow(docked_parent) != 0 && GetWindow(docked_parent, GW_CHILD) != self.hwnd {
                    SetWindowPos(
                        self.hwnd,
                        HWND_TOP,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
            }
            return;
        }
        let anchor = snapshot.and_then(|s| s.for_monitor(monitor_idx, exact_monitor));
        if let Some(shown) = self.hold_for_island(anchor.map(|a| a.hwnd)) {
            if !shown {
                self.hide_single();
            }
            return;
        }
        let Some(anchor) = anchor else {
            self.hide_single();
            return;
        };
        if anchor.is_explorer {
            if is_fullscreen_active(anchor.hwnd, anchor.monitor)
                || is_taskbar_hidden(anchor.hwnd, &anchor.tb_rc)
            {
                self.hide_single();
                return;
            }
        } else if fullscreen_on_monitor(anchor.monitor) {
            self.hide_single();
            return;
        }
        if !visible {
            if let Some(snap) = snapshot {
                let mut ignored = HashMap::new();
                self.redraw_and_anchor(false, snap, exact_monitor, &mut ignored);
            }
            return;
        }
        if anchor.hwnd.is_null() || !is_window_above(self.hwnd, anchor.hwnd) {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
        }
    }

    fn hide_single(&self) {
        unsafe {
            KillTimer(self.hwnd, TIMER_FILL);
            KillTimer(self.hwnd, TIMER_BREATHE);
        }
        let was_visible = {
            let mut st = unsafe { (*self.state).borrow_mut() };
            st.fill_transitions.clear();
            st.charge_breath_epoch = None;
            st.hovered_chip = None;
            st.tracking_mouse = false;
            hide_hover_tooltip(self.hwnd, &mut st);
            let vis = st.visible;
            st.visible = false;
            vis
        };
        if was_visible && self.is_alive() {
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn hide(&mut self) {
        self.tray_hook = None;
        self.hide_single();
        for extra in &mut self.extra_bars {
            extra.tray_hook = None;
            extra.hide_single();
        }
        if self.is_root {
            self.dock_hook = None;
            if let Some(ref protocol) = self.protocol {
                protocol.sync_monitors(HashMap::new());
            }
        }
    }

    pub fn is_visible(&self) -> bool {
        (self.is_alive() && unsafe { IsWindowVisible(self.hwnd) != 0 })
            || self.extra_bars.iter().any(Self::is_visible)
    }

    fn redraw_and_anchor(
        &mut self,
        force_redraw: bool,
        snapshot: &AnchorSnapshot,
        exact_monitor: bool,
        desired: &mut HashMap<String, widgets_protocol::DesiredMonitor>,
    ) {
        if !self.is_alive() {
            self.hide_single();
            return;
        }
        let (enabled, monitor_idx, prev_docked_parent) = {
            let st = unsafe { (*self.state).borrow() };
            (st.enabled, st.monitor_idx, st.docked_parent)
        };
        if !enabled {
            self.tray_hook = None;
            self.hide_single();
            return;
        }

        let center = unsafe { (*self.state).borrow() }.floating.center;
        if let Some((x, y)) = center {
            self.tray_hook = None;
            let mut st = unsafe { (*self.state).borrow_mut() };
            if floating::place(self.hwnd, &mut st, POINT { x, y }, None, force_redraw).is_none() {
                drop(st);
                self.hide_single();
            }
            return;
        }

        let anchor = snapshot.for_monitor(monitor_idx, exact_monitor);
        let owner = unsafe { (*self.state).borrow() }.owner_hwnd;
        TrayHook::sync(&mut self.tray_hook, owner, anchor.as_ref());
        if let Some(shown) = self.hold_for_island(anchor.map(|a| a.hwnd)) {
            if !shown {
                self.hide_single();
            } else if force_redraw {
                unsafe { (*self.state).borrow_mut() }.last_appearance = None;
            }
            return;
        }
        let Some(anchor) = anchor else {
            self.hide_single();
            return;
        };
        let (tb_hwnd, tb_rc, tray_rc, left_rc, dpi) = (
            anchor.hwnd,
            anchor.tb_rc,
            anchor.tray_rc,
            anchor.left_rc,
            anchor.dpi,
        );

        let parent = if anchor.is_explorer {
            tb_hwnd
        } else {
            null_mut()
        };
        // Explorer can drop a child when it hides or rebuilds the taskbar.
        // Don't mistake the cached parent for a successful attachment.
        let reparented = prev_docked_parent != parent
            || (!parent.is_null() && unsafe { GetAncestor(self.hwnd, GA_PARENT) } != parent);
        let docked_parent = if reparented {
            if !prev_docked_parent.is_null() {
                undock_from_taskbar(self.hwnd);
            }
            let next_parent = if !parent.is_null() {
                try_dock_into_taskbar(self.hwnd, parent)
            } else {
                null_mut()
            };
            let mut st = unsafe { (*self.state).borrow_mut() };
            st.docked_parent = next_parent;
            st.last_geom = None;
            next_parent
        } else {
            prev_docked_parent
        };

        let is_docked = !docked_parent.is_null();

        // Never display a detached topmost overlay in place of a failed Explorer
        // attachment. The next anchor tick retries with the current taskbar.
        if anchor.is_explorer && !is_docked {
            self.hide_single();
            return;
        }

        // DWM handles fullscreen and auto-hide for native Explorer children.
        // Shell replacements and monitor fallback windows need an explicit guard.
        if !is_docked && fullscreen_on_monitor(anchor.monitor) {
            self.hide_single();
            return;
        }

        let scale = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
        let layout = {
            let mut st = unsafe { (*self.state).borrow_mut() };
            let sf = if st.match_primary_size {
                snapshot.match_primary_size(anchor, st.bar_scale.factor())
            } else {
                st.bar_scale.factor()
            };
            let metrics = BarMetrics::compute(
                is_docked,
                anchor.has_backdrop,
                st.pill_bg,
                st.style,
                st.spacing,
                &scale,
            );
            let count = st.devices.len().min(5);
            let style = st.style;
            let offset_scaled = scale(st.offset_px);
            let (start, end) = anchor.axis_span(st.monitor_idx, scale);

            let (bar_w, bar_h, screen_x, screen_y, effective_scale, layout_count) = if anchor
                .dock_edge
                .is_vertical()
            {
                let tb_w = (tb_rc.right - tb_rc.left).max(1);
                let dock_scale = (tb_w as f32 / scale(56).max(1) as f32).clamp(0.65, 1.30);
                let eff = sf * dock_scale;
                let bar_w = if !anchor.has_backdrop || anchor.has_island_band() {
                    (((tb_w as f32) * sf).round() as i32).clamp(scale(42), scale(88))
                } else {
                    ((((tb_w - scale(4)).max(scale(42)) as f32) * sf).round() as i32)
                        .clamp(scale(42), tb_w.max(scale(42)))
                }
                .min(tb_w);
                let (_, chip_h) = vertical_chip_metrics(style, &st.device_captions, scale, eff);
                let pad_y = metrics.pad_y;
                let chip_gap = metrics.v_gap;
                let (start, end) = if !anchor.is_explorer
                    && start > end
                    && left_rc.top == tray_rc.top
                    && left_rc.bottom == tray_rc.bottom
                {
                    single_island_span(
                        tb_rc.top + scale(8),
                        tb_rc.bottom - scale(8),
                        end,
                        start,
                        if count == 0 {
                            scale(20)
                        } else {
                            chip_h + 2 * pad_y
                        },
                        st.position,
                    )
                } else {
                    (start, end)
                };
                let (start, end) = span_around_islands(
                    start,
                    end,
                    anchor.interior_islands,
                    scale(8),
                    if count == 0 {
                        scale(20)
                    } else {
                        chip_h + 2 * pad_y
                    },
                    st.position,
                );
                let available = end - start;
                let (extent, shown) =
                    fit_chip_extent(available, pad_y, chip_gap, (0..count).map(|_| chip_h));
                let bar_h = if count == 0 {
                    scale(48).min(available)
                } else {
                    extent
                };
                let base = match st.position {
                    TaskbarPosition::Right => end - bar_h,
                    TaskbarPosition::Left => start,
                };
                let sy = apply_axis_offset(base, offset_scaled, start, end - bar_h);
                let sx = tb_rc.left + (tb_w - bar_w) / 2;
                (bar_w, bar_h, sx, sy, eff, shown)
            } else {
                let tb_h = (tb_rc.bottom - tb_rc.top).max(1);
                let dock_scale = if anchor.is_explorer {
                    1.0
                } else {
                    (tb_h as f32 / scale(48).max(1) as f32).clamp(0.62, 1.35)
                };
                let eff = sf * dock_scale;
                let bar_h = if anchor.is_explorer {
                    let ref_h = tb_h.min(scale(48));
                    let raw_bar_h = (((ref_h - scale(10)) as f32) * sf).round() as i32;
                    raw_bar_h.clamp(scale(24), (tb_h - 4).max(scale(24)))
                } else if !anchor.has_backdrop || anchor.has_island_band() {
                    (((tb_h as f32) * sf).round() as i32).clamp(scale(20), tb_h.max(scale(20)))
                } else {
                    ((((tb_h - scale(4)).max(scale(20)) as f32) * sf).round() as i32)
                        .clamp(scale(20), tb_h.max(scale(20)))
                }
                .min(tb_h);
                let chip_gap = metrics.h_gap;
                let pad_x = metrics.pad_x;
                let chip_widths: Vec<i32> = st
                    .devices
                    .iter()
                    .zip(&st.device_captions)
                    .map(|(device, caption)| {
                        chip_width_for(device, caption.is_some(), dpi, style, st.spacing, eff)
                    })
                    .collect();
                let first_chip = chip_widths
                    .first()
                    .copied()
                    .map_or(scale(20), |width| width + 2 * pad_x);
                let proto_mon = if anchor.is_explorer
                    && st.position == TaskbarPosition::Right
                    && st.offset_px == 0
                    && !tb_hwnd.is_null()
                {
                    snapshot.monitor_name(anchor.monitor)
                } else {
                    None
                };
                let live_tray = (tray_rc.right > tray_rc.left
                    && tray_rc.left > tb_rc.left + scale(60)
                    && tray_rc.left < tb_rc.right)
                    .then_some(tray_rc.left);
                let proto_placement = if let Some(mon_name) = proto_mon {
                    let empty_w = ((scale(74) as f32) * dock_scale).round() as i32;
                    let want_phys = if count == 0 {
                        empty_w
                    } else {
                        let gaps = chip_gap * (count as i32 - 1);
                        pad_x * 2 + gaps + chip_widths.iter().take(count).sum::<i32>()
                    };
                    let min_phys = if count == 0 { empty_w } else { first_chip };
                    let want_logical = widgets_protocol::layout::to_logical_ceil(want_phys, dpi);
                    let min_logical =
                        widgets_protocol::layout::to_logical_ceil(min_phys, dpi).min(want_logical);
                    desired.insert(
                        mon_name.to_owned(),
                        widgets_protocol::DesiredMonitor {
                            hwnd: tb_hwnd as isize,
                            tray_left: live_tray,
                            dpi,
                            want: want_logical,
                            min: min_logical,
                        },
                    );
                    self.protocol.as_ref().and_then(|p| p.placement(mon_name))
                } else {
                    None
                };
                let (start, end) = span_around_islands(
                    start,
                    end,
                    anchor.interior_islands,
                    scale(8),
                    first_chip,
                    st.position,
                );
                let (bar_w, sx, shown) = match proto_placement {
                    Some(widgets_protocol::MonitorPlacement {
                        place: widgets_protocol::layout::Place::Hidden,
                        ..
                    }) => (0, start, 0),
                    Some(widgets_protocol::MonitorPlacement {
                        place: widgets_protocol::layout::Place::At(slot),
                        tray_left,
                    }) => {
                        // Keep the assigned slot, but its cached origin can lag Explorer.
                        let tray_x = live_tray
                            .or(tray_left)
                            .unwrap_or_else(|| tb_rc.right - ((8 * dpi as i32 + 48) / 96));
                        let (slot_left, slot_right) =
                            widgets_protocol::layout::to_physical(tray_x, dpi, &slot);
                        let slot_w = (slot_right - slot_left).max(0);
                        let (extent, shown) =
                            fit_chip_extent(slot_w, pad_x, chip_gap, chip_widths.iter().copied());
                        let bar_w = if count == 0 {
                            (((scale(74) as f32) * dock_scale).round() as i32).min(slot_w)
                        } else {
                            extent
                        };
                        let sx = (slot_right - bar_w).max(slot_left);
                        (bar_w, sx, shown)
                    }
                    _ => {
                        let available = end - start;
                        let (extent, shown) = fit_chip_extent(
                            available,
                            pad_x,
                            chip_gap,
                            chip_widths.iter().copied(),
                        );
                        let bar_w = if count == 0 {
                            (((scale(74) as f32) * dock_scale).round() as i32).min(available)
                        } else {
                            extent
                        };
                        let base = match st.position {
                            TaskbarPosition::Right => end - bar_w,
                            TaskbarPosition::Left => start,
                        };
                        let sx = apply_axis_offset(base, offset_scaled, start, end - bar_w);
                        (bar_w, sx, shown)
                    }
                };
                let sy = tb_rc.top + (tb_h - bar_h) / 2;
                (bar_w, bar_h, sx, sy, eff, shown)
            };
            if bar_w < scale(20) || bar_h < scale(20) {
                st.layout_count = 0;
                None
            } else {
                let count_changed = st.layout_count != layout_count;
                st.layout_count = layout_count;
                if st.hovered_chip.is_some_and(|index| index >= layout_count) {
                    st.hovered_chip = None;
                    hide_hover_tooltip(self.hwnd, &mut st);
                }
                st.effective_scale = effective_scale;
                st.has_backdrop = anchor.has_backdrop;
                st.dock_edge = anchor.dock_edge;

                let (x, y) = if is_docked {
                    (screen_x - tb_rc.left, screen_y - tb_rc.top)
                } else {
                    (screen_x, screen_y)
                };
                let geom = BarGeometry {
                    x,
                    y,
                    w: bar_w,
                    h: bar_h,
                };
                let appearance = BarAppearance::from_state(&st, dpi);
                let geom_changed = reparented || st.last_geom != Some(geom);
                let appearance_changed = st.last_appearance.as_ref() != Some(&appearance);
                let prev_visible = st.visible;
                Some((
                    geom,
                    appearance,
                    count_changed,
                    geom_changed,
                    appearance_changed,
                    prev_visible,
                ))
            }
        };
        let Some((geom, appearance, count_changed, geom_changed, appearance_changed, prev_visible)) =
            layout
        else {
            self.hide_single();
            return;
        };

        let was_visible = prev_visible && unsafe { IsWindowVisible(self.hwnd) != 0 };
        unsafe {
            let need_show = !was_visible;
            let need_z = if is_docked {
                GetWindow(tb_hwnd, GW_CHILD) != self.hwnd
            } else {
                tb_hwnd.is_null() || !is_window_above(self.hwnd, tb_hwnd)
            };
            if need_show || geom_changed || need_z || reparented {
                let mut flags = SWP_NOACTIVATE;
                if need_show {
                    flags |= SWP_SHOWWINDOW;
                }
                if !geom_changed {
                    flags |= SWP_NOMOVE | SWP_NOSIZE;
                }
                if reparented {
                    flags |= windows_sys::Win32::UI::WindowsAndMessaging::SWP_FRAMECHANGED;
                }
                let insert_after = if is_docked { HWND_TOP } else { HWND_TOPMOST };
                SetWindowPos(
                    self.hwnd,
                    insert_after,
                    geom.x,
                    geom.y,
                    geom.w,
                    geom.h,
                    flags,
                );
            }
        }

        let need_paint =
            force_redraw || count_changed || geom_changed || !was_visible || appearance_changed;
        let mut st = unsafe { (*self.state).borrow_mut() };
        st.visible = true;
        st.follow = DockFollow::for_anchor(&anchor);
        if need_paint {
            let light = appearance.light;
            st.last_geom = Some(geom);
            st.last_appearance = Some(appearance);
            paint_layered_bar(
                self.hwnd, &mut st, geom.x, geom.y, geom.w, geom.h, dpi, light, is_docked,
            );
        }
    }
}

#[derive(Clone, Copy)]
struct BarMetrics {
    is_floating_island: bool,
    use_unified_capsule: bool,
    pad_x: i32,
    pad_y: i32,
    h_gap: i32,
    v_gap: i32,
}

impl BarMetrics {
    fn compute(
        is_docked: bool,
        has_backdrop: bool,
        pill_bg: bool,
        style: TaskbarStyle,
        spacing: TaskbarSpacing,
        scale: &impl Fn(i32) -> i32,
    ) -> Self {
        let is_floating_island = !is_docked && !has_backdrop;
        let use_unified_capsule = !is_docked && pill_bg;
        let pad_x = if use_unified_capsule {
            scale(11)
        } else if spacing == TaskbarSpacing::Tight {
            scale(1)
        } else {
            scale(2)
        };
        let pad_y = scale(if use_unified_capsule { 9 } else { 4 });
        let (h_gap, v_gap) = match spacing {
            TaskbarSpacing::Tight => (
                scale(if pill_bg {
                    if style == TaskbarStyle::Full { 2 } else { 1 }
                } else {
                    0
                }),
                scale(if pill_bg { 2 } else { 0 }),
            ),
            TaskbarSpacing::Normal => (
                scale(if style == TaskbarStyle::Full { 6 } else { 4 }),
                scale(4),
            ),
            TaskbarSpacing::Wide => (
                scale(if style == TaskbarStyle::Full { 12 } else { 10 }),
                scale(8),
            ),
        };
        Self {
            is_floating_island,
            use_unified_capsule,
            pad_x,
            pad_y,
            h_gap,
            v_gap,
        }
    }
}

fn repaint_cached(hwnd: HWND, state: &mut BarState) {
    if let Some(geom) = state.last_geom
        && geom.w > 0
        && geom.h > 0
    {
        let (dpi, light) = state.last_appearance.as_ref().map_or_else(
            || {
                (
                    unsafe { GetDpiForWindow(hwnd).max(96) },
                    state.effective_light(),
                )
            },
            |a| (a.dpi, a.light),
        );
        let is_docked = !state.docked_parent.is_null();
        paint_layered_bar(
            hwnd, state, geom.x, geom.y, geom.w, geom.h, dpi, light, is_docked,
        );
    }
}

fn has_charging_ring(state: &BarState) -> bool {
    state.visible
        && state.enabled
        && state.style == TaskbarStyle::Ring
        && state.animations.enabled()
        && state
            .devices
            .iter()
            .take(state.layout_count)
            .any(|d| d.status == ChargeStatus::Charging && d.percent.is_some())
}

fn sync_breathe_timer(hwnd: HWND, state: &mut BarState) {
    if has_charging_ring(state) {
        if state.charge_breath_epoch.is_none() {
            state.charge_breath_epoch = Some(Instant::now());
            unsafe {
                SetTimer(hwnd, TIMER_BREATHE, 80, None);
            }
        }
    } else if state.charge_breath_epoch.take().is_some() {
        unsafe {
            KillTimer(hwnd, TIMER_BREATHE);
        }
    }
}

fn update_fill_transitions(state: &mut BarState, devices: &[DeviceBattery]) {
    let previous = std::mem::take(&mut state.fill_transitions);
    if !state.visible
        || !state.enabled
        || !matches!(
            state.style,
            TaskbarStyle::Full | TaskbarStyle::Ring | TaskbarStyle::Bar
        )
        || !state.animations.enabled()
    {
        return;
    }
    let now = Instant::now();
    for device in devices.iter().take(5).filter(|d| !d.is_inactive()) {
        let Some(target) = device.percent else {
            continue;
        };
        let Some(old) = state
            .devices
            .iter()
            .find(|d| d.id == device.id && !d.is_inactive())
            .and_then(|d| d.percent)
        else {
            continue;
        };
        if let Some(transition) = previous
            .get(&device.id)
            .copied()
            .filter(|t| !t.finished(now))
        {
            if transition.to == target {
                state.fill_transitions.insert(device.id.clone(), transition);
            } else {
                state.fill_transitions.insert(
                    device.id.clone(),
                    FillTransition::new(transition.value(now), target, now),
                );
            }
        } else if old != target {
            state.fill_transitions.insert(
                device.id.clone(),
                FillTransition::new(f32::from(old), target, now),
            );
        }
    }
}

impl Drop for TaskbarWidget {
    fn drop(&mut self) {
        if self.is_root
            && let Some(ref protocol) = self.protocol
        {
            protocol.shutdown();
        }
        let (tip_hwnd, docked_parent) = {
            let st = unsafe { (*self.state).borrow() };
            (st.tip_hwnd, st.docked_parent)
        };
        if !tip_hwnd.is_null() && unsafe { IsWindow(tip_hwnd) != 0 } {
            unsafe {
                DestroyWindow(tip_hwnd);
            }
        }
        if self.is_alive() {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                if !docked_parent.is_null() {
                    SetParent(self.hwnd, null_mut());
                }
                DestroyWindow(self.hwnd);
            }
        }
        unsafe {
            drop(Box::from_raw(
                self.state as *mut std::cell::RefCell<BarState>,
            ));
        }
    }
}

/// Embed our layered widget directly as a `WS_CHILD` of `Shell_TrayWnd` (same proven technique
/// used by TrafficMonitor on Windows 11). Living inside `Shell_TrayWnd`'s own DWM Z-order band
/// ensures the widget never disappears when Volume, Network, Notifications, or Start Menu open.
fn try_dock_into_taskbar(hwnd: HWND, tb: HWND) -> HWND {
    unsafe {
        // WS_EX_TOPMOST is controlled by SetWindowPos, not SetWindowLongW.
        // Hide during the transition so WM_WINDOWPOSCHANGING won't pin the
        // floating popup back above Explorer while we demote it.
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0
            && SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_HIDEWINDOW,
            ) == 0
        {
            return null_mut();
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let child_style = (style & !WS_POPUP) | WS_CHILD | WS_CLIPSIBLINGS;
        SetWindowLongW(hwnd, GWL_STYLE, child_style as i32);

        SetParent(hwnd, tb);
        if GetAncestor(hwnd, GA_PARENT) != tb {
            SetWindowLongW(hwnd, GWL_STYLE, style as i32);
            return null_mut();
        }
        tb
    }
}

fn undock_from_taskbar(hwnd: HWND) {
    unsafe {
        SetParent(hwnd, null_mut());
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        SetWindowLongW(
            hwnd,
            GWL_STYLE,
            ((style & !(WS_CHILD | WS_CLIPSIBLINGS)) | WS_POPUP) as i32,
        );
    }
}

/// Returns true iff `upper` currently sits above `lower` in Windows Z-order.
fn is_window_above(upper: HWND, lower: HWND) -> bool {
    unsafe {
        let mut cur = GetWindow(upper, GW_HWNDNEXT);
        let mut steps = 0;
        while !cur.is_null() && steps < 64 {
            if cur == lower {
                return true;
            }
            cur = GetWindow(cur, GW_HWNDNEXT);
            steps += 1;
        }
        false
    }
}

fn device_captions(devices: &[DeviceBattery]) -> Vec<Option<String>> {
    let candidates: Vec<String> = devices
        .iter()
        .map(|device| {
            let words = device.name.split(|c: char| !c.is_alphanumeric());
            let short_word = words.clone().find(|word| {
                (2..=3).contains(&word.chars().count())
                    && word.chars().any(char::is_uppercase)
                    && !word.chars().any(char::is_lowercase)
            });
            short_word
                .or_else(|| {
                    words
                        .clone()
                        .find(|word| word.chars().any(char::is_alphabetic))
                })
                .unwrap_or_default()
                .chars()
                .flat_map(char::to_uppercase)
                .take(3)
                .collect()
        })
        .collect();

    devices
        .iter()
        .enumerate()
        .map(|(index, device)| {
            let mut peers = devices
                .iter()
                .enumerate()
                .filter(|(i, peer)| *i != index && peer.kind == device.kind)
                .peekable();
            peers.peek()?;
            let (mut collides, mut number) = (candidates[index].is_empty(), 1);
            for (peer_index, peer) in peers {
                collides |= candidates[peer_index] == candidates[index];
                number += usize::from(peer.id < device.id);
            }
            Some(if collides {
                number.to_string()
            } else {
                candidates[index].clone()
            })
        })
        .collect()
}

fn vertical_chip_metrics(
    style: TaskbarStyle,
    captions: &[Option<String>],
    scale: impl Fn(i32) -> i32,
    effective_scale: f32,
) -> (i32, i32) {
    let base = match style {
        TaskbarStyle::PercentOnly => 26,
        TaskbarStyle::Compact => 38,
        TaskbarStyle::Full => 44,
        TaskbarStyle::Ring => 38,
        TaskbarStyle::Stacked => 36,
        TaskbarStyle::Bar => 36,
    };
    let scaled = |v| ((scale(v) as f32) * effective_scale).round() as i32;
    let caption_h = if captions.iter().any(Option::is_some) {
        scaled(12).max(scale(9))
    } else {
        0
    };
    (caption_h, scaled(base) + caption_h)
}

fn chip_width_for(
    dev: &DeviceBattery,
    has_caption: bool,
    dpi: u32,
    style: TaskbarStyle,
    spacing: TaskbarSpacing,
    scale_factor: f32,
) -> i32 {
    let sf = scale_factor;
    let caption_space = if has_caption { 34 } else { 0 };
    if style == TaskbarStyle::Ring {
        let base = match spacing {
            TaskbarSpacing::Tight => 32,
            TaskbarSpacing::Normal => 36,
            TaskbarSpacing::Wide => 40,
        };
        return ((((base + caption_space) as f32) * sf) * (dpi as f32) / 96.0).round() as i32;
    }
    if style == TaskbarStyle::Stacked {
        let base = match spacing {
            TaskbarSpacing::Tight => 26,
            TaskbarSpacing::Normal => 30,
            TaskbarSpacing::Wide => 34,
        };
        return ((((base + caption_space) as f32) * sf) * (dpi as f32) / 96.0).round() as i32;
    }
    if style == TaskbarStyle::Bar {
        let base = match spacing {
            TaskbarSpacing::Tight => 32,
            TaskbarSpacing::Normal => 38,
            TaskbarSpacing::Wide => 42,
        };
        return ((((base + caption_space) as f32) * sf) * (dpi as f32) / 96.0).round() as i32;
    }
    let spacing_adj = match spacing {
        TaskbarSpacing::Tight => -4,
        TaskbarSpacing::Normal => 0,
        TaskbarSpacing::Wide => 4,
    };
    if style == TaskbarStyle::PercentOnly {
        let base = match dev.percent {
            Some(p) if p >= 100 => 48,
            Some(p) if p >= 10 => 42,
            Some(_) => 36,
            None => 32,
        };
        let extra = if dev.is_charging() { 14 } else { 0 };
        return ((((base + spacing_adj + extra + caption_space) as f32) * sf) * (dpi as f32) / 96.0)
            .round() as i32;
    }
    let base = match dev.percent {
        Some(p) if p >= 100 => 78,
        Some(p) if p >= 10 => 70,
        Some(_) => 62,
        None => 56,
    };
    let compact_adj = if style == TaskbarStyle::Compact {
        -8
    } else {
        0
    };
    let extra = if dev.is_charging() { 16 } else { 0 };
    ((((base + compact_adj + spacing_adj + extra + caption_space) as f32) * sf) * (dpi as f32)
        / 96.0)
        .round() as i32
}

pub(crate) fn animations_enabled() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled = 0i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        ) != 0
            && enabled != 0
    }
}

pub(crate) fn format_tooltip_lines(dev: &DeviceBattery) -> (String, String) {
    let s = tr();
    let pct_str = match dev.percent {
        Some(p) if dev.is_inactive() => format!("~{}", format_percent(p)),
        Some(p) => format_percent(p),
        None => "—".to_string(),
    };
    let mut sub = match dev.status {
        ChargeStatus::Charging => {
            if let Some(eta) = dev.eta_minutes {
                format!("⚡ {} · {}", pct_str, format_charge_eta(eta))
            } else {
                format!("⚡ {} · {}", pct_str, s.charging)
            }
        }
        ChargeStatus::Full => format!("✓ {} · {}", pct_str, s.full),
        ChargeStatus::Sleeping => format!("{} · {}", pct_str, s.sleeping),
        ChargeStatus::Discharging => {
            if let Some(eta) = dev.eta_minutes {
                format!("{} · {}", pct_str, format_eta(eta))
            } else {
                pct_str
            }
        }
        ChargeStatus::Paused => format!("{pct_str} · {}", s.polling_paused),
        ChargeStatus::Disconnected if dev.percent.is_some() => {
            format!("{pct_str} · {}", s.device_disconnected)
        }
        ChargeStatus::Disconnected => s.device_disconnected.to_owned(),
        ChargeStatus::Unknown => pct_str,
    };
    if !dev.is_charging()
        && let Some(mins) = dev.since_charge_mins
    {
        sub.push_str(&format!(
            " · {}: {}",
            s.since_charge_prefix,
            format_duration_short(mins)
        ));
    }
    (dev.name.clone(), sub)
}

fn compute_tooltip_pos(
    dock_edge: DockEdge,
    bar_rc: RECT,
    chip_rc: RECT,
    mon: RECT,
    w: i32,
    h: i32,
    gap: i32,
) -> (i32, i32) {
    let chip_cx = bar_rc.left + (chip_rc.left + chip_rc.right) / 2;
    let chip_cy = bar_rc.top + (chip_rc.top + chip_rc.bottom) / 2;
    let min_x = mon.left + gap;
    let max_x = (mon.right - w - gap).max(min_x);
    let min_y = mon.top + gap;
    let max_y = (mon.bottom - h - gap).max(min_y);
    match dock_edge {
        DockEdge::Bottom => {
            let x = (chip_cx - w / 2).clamp(min_x, max_x);
            let above_y = bar_rc.top - h - gap;
            let y = if above_y >= min_y {
                above_y
            } else {
                (bar_rc.bottom + gap).clamp(min_y, max_y)
            };
            (x, y)
        }
        DockEdge::Top => {
            let x = (chip_cx - w / 2).clamp(min_x, max_x);
            let below_y = bar_rc.bottom + gap;
            let y = if below_y + h <= mon.bottom - gap {
                below_y
            } else {
                (bar_rc.top - h - gap).clamp(min_y, max_y)
            };
            (x, y)
        }
        DockEdge::Right => {
            let y = (chip_cy - h / 2).clamp(min_y, max_y);
            let left_x = bar_rc.left - w - gap;
            let x = if left_x >= min_x {
                left_x
            } else {
                (bar_rc.right + gap).clamp(min_x, max_x)
            };
            (x, y)
        }
        DockEdge::Left => {
            let y = (chip_cy - h / 2).clamp(min_y, max_y);
            let right_x = bar_rc.right + gap;
            let x = if right_x + w <= mon.right - gap {
                right_x
            } else {
                (bar_rc.left - w - gap).clamp(min_x, max_x)
            };
            (x, y)
        }
    }
}

fn hide_hover_tooltip(bar_hwnd: HWND, state: &mut BarState) {
    unsafe {
        KillTimer(bar_hwnd, TIMER_HOVER_TIP);
    }
    if state.tip_visible && !state.tip_hwnd.is_null() {
        state.tip_visible = false;
        unsafe {
            ShowWindow(state.tip_hwnd, SW_HIDE);
        }
    }
}

fn show_hover_tooltip(bar_hwnd: HWND, state: &mut BarState, chip_idx: usize) {
    if state.tip_hwnd.is_null() {
        return;
    }
    let Some(dev) = state.devices.get(chip_idx) else {
        hide_hover_tooltip(bar_hwnd, state);
        return;
    };
    let Some(chip_rc) = state.chip_rects.get(chip_idx).copied() else {
        hide_hover_tooltip(bar_hwnd, state);
        return;
    };
    let dpi = unsafe { GetDpiForWindow(bar_hwnd).max(96) };
    let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
    let (line1, line2) = format_tooltip_lines(dev);
    let badge_w = if dev.percent.is_some() { s(44) } else { 0 };
    let title_need =
        measure_text_width(&line1, s(12), &state.ui_font) + s(15) + s(12) + badge_w + s(8);
    let sub_need = measure_text_width(&line2, s(11), &state.ui_font) + s(15) + s(10) + s(8);
    let w = title_need.max(sub_need).clamp(s(170), s(320));
    let h = s(60);

    let addon_theme = state.addon_theme;
    let light = addon_theme.map_or_else(
        || {
            state
                .last_appearance
                .as_ref()
                .map_or_else(|| state.taskbar_tone.effective_light_taskbar(), |a| a.light)
        },
        |theme| theme.light,
    );
    let Some(mut canvas) = Canvas::new(w, h) else {
        hide_hover_tooltip(bar_hwnd, state);
        return;
    };
    let radius = s(if addon_theme.is_some() { 8 } else { 4 }) as f32;
    let (bg_r, bg_g, bg_b, bg_a) = if let Some(theme) = addon_theme {
        theme.tooltip_bg
    } else if light {
        (244, 243, 239, 248)
    } else {
        (15, 15, 17, 248)
    };
    let (bd_r, bd_g, bd_b, bd_a) = if let Some(theme) = addon_theme {
        theme.tooltip_border
    } else if light {
        (199, 195, 183, 235)
    } else {
        (48, 48, 54, 235)
    };
    canvas.fill_rounded_rect(0.0, 0.0, w as f32, h as f32, radius, bg_r, bg_g, bg_b, bg_a);
    canvas.stroke_rounded_rect(0.0, 0.0, w as f32, h as f32, radius, bd_r, bd_g, bd_b, bd_a);

    let dev_low_thresh = state
        .device_thresholds
        .get(&dev.id)
        .copied()
        .unwrap_or(state.low_battery_threshold);
    let is_low = !dev.is_charging()
        && !dev.is_inactive()
        && matches!(dev.percent, Some(p) if p <= dev_low_thresh);
    let (ar, ag, ab) = if let Some(theme) = addon_theme {
        if is_low {
            theme.danger
        } else if dev.is_inactive() {
            theme.text_muted
        } else {
            theme.tooltip_meter_rgb(
                dev.percent,
                dev.status,
                state.color_red_pct,
                state.color_yellow_pct,
            )
        }
    } else {
        (state.brand_colors && !is_low && !dev.is_inactive())
            .then(|| {
                brand_color_rgb_with_override(
                    &dev.name,
                    &dev.id,
                    state.device_colors.get(&dev.id).copied(),
                    light,
                )
            })
            .flatten()
            .unwrap_or_else(|| battery_bar_rgb(dev.percent, dev.status))
    };
    canvas.fill_rounded_rect(
        s(6) as f32,
        s(8) as f32,
        s(8) as f32,
        (h - s(8)) as f32,
        0.5,
        ar,
        ag,
        ab,
        245,
    );

    let txt_x = s(15);
    let pct_badge_w = if dev.percent.is_some() { s(44) } else { 0 };
    let name_w = (w - txt_x - s(12) - pct_badge_w).max(s(60));
    let sub_w = (w - txt_x - s(10)).max(s(60));
    let m1 = render_text_mask(name_w, s(18), s(12), &line1, false, &state.ui_font, false);
    let m2 = render_text_mask(sub_w, s(16), s(11), &line2, false, &state.ui_font, false);
    let (t1r, t1g, t1b) = if let Some(theme) = addon_theme {
        theme.tooltip_text
    } else if light {
        (20, 20, 19)
    } else {
        (243, 242, 238)
    };
    let (t2r, t2g, t2b) = if let Some(theme) = addon_theme {
        theme.tooltip_secondary
    } else if light {
        (89, 87, 80)
    } else {
        (154, 152, 145)
    };
    canvas.blit_mask_rect(&m1, name_w, s(18), txt_x, s(7), t1r, t1g, t1b, 255);
    if let Some(pct) = dev.percent {
        let pct_txt = format_percent(pct);
        let pm = render_text_mask(
            pct_badge_w,
            s(18),
            s(12),
            &pct_txt,
            true,
            &state.ui_font,
            true,
        );
        canvas.blit_mask_rect(
            &pm,
            pct_badge_w,
            s(18),
            w - s(8) - pct_badge_w,
            s(7),
            ar,
            ag,
            ab,
            255,
        );
    }
    canvas.blit_mask_rect(&m2, sub_w, s(16), txt_x, s(25), t2r, t2g, t2b, 255);

    // 12-segment discrete hardware battery meter along bottom of hover preview
    let bar_x0 = txt_x as f32;
    let bar_x1 = (w - s(10)) as f32;
    let bar_y0 = s(46) as f32;
    let bar_y1 = s(51) as f32;
    const SEGMENTS: usize = 12;
    let gap = 1.5_f32;
    let total_w = (bar_x1 - bar_x0).max(SEGMENTS as f32);
    let seg_w = ((total_w - gap * (SEGMENTS - 1) as f32) / SEGMENTS as f32).max(1.0);
    let (tkr, tkg, tkb, tka) = if let Some(theme) = addon_theme {
        theme.track
    } else if light {
        (0, 0, 0, 34)
    } else {
        (255, 255, 255, 38)
    };
    let filled = if dev.is_inactive() {
        0
    } else {
        dev.percent.map_or(0, |p| {
            let count = ((p as f32 / 100.0) * SEGMENTS as f32).round() as usize;
            count.clamp(usize::from(p > 0), SEGMENTS)
        })
    };
    for i in 0..SEGMENTS {
        let sx0 = bar_x0 + i as f32 * (seg_w + gap);
        let sx1 = (sx0 + seg_w).min(bar_x1);
        let (r, g, b, a) = if i < filled {
            (ar, ag, ab, 245)
        } else {
            (tkr, tkg, tkb, tka)
        };
        canvas.fill_rounded_rect(sx0, bar_y0, sx1, bar_y1, 0.8, r, g, b, a);
    }

    unsafe {
        let mut bar_rc: RECT = zeroed();
        if GetWindowRect(bar_hwnd, &mut bar_rc) == 0 {
            return;
        }
        let hmon = MonitorFromWindow(bar_hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            hide_hover_tooltip(bar_hwnd, state);
            return;
        }
        let (x, y) =
            compute_tooltip_pos(state.dock_edge, bar_rc, chip_rc, mi.rcMonitor, w, h, s(6));

        if !canvas.present(state.tip_hwnd, x, y, false) {
            hide_hover_tooltip(bar_hwnd, state);
            return;
        }

        ShowWindow(state.tip_hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(
            state.tip_hwnd,
            HWND_TOPMOST,
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
        state.tip_visible = true;
    }
}

unsafe extern "system" fn bar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING && lparam != 0 {
        unsafe {
            let wp = &mut *(lparam as *mut WINDOWPOS);
            if wp.flags & (SWP_NOZORDER | SWP_HIDEWINDOW) == 0 && IsWindowVisible(hwnd) != 0 {
                wp.hwndInsertAfter = if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CHILD != 0 {
                    HWND_TOP
                } else {
                    HWND_TOPMOST
                };
            }
        }
        return 0;
    }
    if !matches!(
        msg,
        WM_MOUSEMOVE
            | WM_MOUSELEAVE
            | WM_TIMER
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_RBUTTONUP
            | WM_MBUTTONUP
            | WM_CANCELMODE
            | WM_CAPTURECHANGED
    ) {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let ptr =
        unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const std::cell::RefCell<BarState> };
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let cell = unsafe { &*ptr };
    let Ok(mut state_guard) = cell.try_borrow_mut() else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    let state = &mut *state_guard;

    match msg {
        WM_LBUTTONDOWN if state.floating.draggable => {
            floating::begin(hwnd, state, lparam);
            0
        }
        WM_CAPTURECHANGED if state.floating.pressed() => {
            // Start may reclaim capture as its transient taskbar closes.
            // The press timer still tracks the physical button and Escape.
            floating::track(hwnd, state, None);
            0
        }
        WM_CANCELMODE => {
            floating::cancel(hwnd, state);
            0
        }
        WM_MOUSEMOVE if state.floating.pressed() => {
            floating::track(hwnd, state, None);
            0
        }
        WM_TIMER if wparam == TIMER_DRAG => {
            floating::track(hwnd, state, None);
            0
        }
        WM_MOUSEMOVE => {
            if !state.tracking_mouse {
                state.tracking_mouse = true;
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
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let hit = state
                .chip_rects
                .iter()
                .position(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
            unsafe {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            }
            if hit != state.hovered_chip {
                state.hovered_chip = hit;
                if let Some(idx) = hit {
                    if state.tip_visible {
                        show_hover_tooltip(hwnd, state, idx);
                    } else {
                        unsafe {
                            SetTimer(hwnd, TIMER_HOVER_TIP, 220, None);
                        }
                    }
                } else {
                    hide_hover_tooltip(hwnd, state);
                }
                repaint_cached(hwnd, state);
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_HOVER_TIP {
                unsafe {
                    KillTimer(hwnd, TIMER_HOVER_TIP);
                }
                if let Some(idx) = state.hovered_chip {
                    show_hover_tooltip(hwnd, state, idx);
                }
            } else if wparam == TIMER_FILL {
                if !state.enabled || !state.visible || unsafe { IsWindowVisible(hwnd) } == 0 {
                    state.fill_transitions.clear();
                    unsafe {
                        KillTimer(hwnd, TIMER_FILL);
                    }
                    return 0;
                }
                let now = Instant::now();
                if state.animations.enabled() {
                    state
                        .fill_transitions
                        .retain(|_, transition| !transition.finished(now));
                } else {
                    state.fill_transitions.clear();
                }
                if state.fill_transitions.is_empty() {
                    unsafe {
                        KillTimer(hwnd, TIMER_FILL);
                    }
                }
                repaint_cached(hwnd, state);
            } else if wparam == TIMER_BREATHE {
                if !has_charging_ring(state) || unsafe { IsWindowVisible(hwnd) } == 0 {
                    state.charge_breath_epoch = None;
                    unsafe {
                        KillTimer(hwnd, TIMER_BREATHE);
                    }
                    if unsafe { IsWindowVisible(hwnd) } != 0 {
                        repaint_cached(hwnd, state);
                    }
                    return 0;
                }
                if state.fill_transitions.is_empty() {
                    repaint_cached(hwnd, state);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            hide_hover_tooltip(hwnd, state);
            if state.hovered_chip.is_some() {
                state.hovered_chip = None;
                repaint_cached(hwnd, state);
            }
            0
        }
        WM_LBUTTONUP if state.floating.pressed() => {
            floating::track(hwnd, state, Some(lparam));
            0
        }
        WM_LBUTTONUP => {
            hide_hover_tooltip(hwnd, state);
            unsafe {
                PostMessageW(state.owner_hwnd, WM_APP_BAR_LEFT_CLICK, 0, 0);
            }
            0
        }
        WM_RBUTTONUP => {
            hide_hover_tooltip(hwnd, state);
            unsafe {
                PostMessageW(state.owner_hwnd, WM_APP_BAR_RIGHT_CLICK, 0, 0);
            }
            0
        }
        WM_MBUTTONUP => {
            hide_hover_tooltip(hwnd, state);
            unsafe {
                PostMessageW(state.owner_hwnd, WM_APP_BAR_MIDDLE_CLICK, 0, 0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_anchor_rects_leave_space_across_desktop_origin() {
        for edge in [
            DockEdge::Top,
            DockEdge::Bottom,
            DockEdge::Left,
            DockEdge::Right,
        ] {
            let vertical = edge.is_vertical();
            let band = |lo, hi| {
                if vertical {
                    RECT {
                        left: -48,
                        top: lo,
                        right: 0,
                        bottom: hi,
                    }
                } else {
                    RECT {
                        left: lo,
                        top: -48,
                        right: hi,
                        bottom: 0,
                    }
                }
            };
            let mut anchor = TaskbarAnchor {
                hwnd: null_mut(),
                tray_hwnd: null_mut(),
                monitor: null_mut(),
                tb_rc: band(-960, 960),
                tray_rc: unsafe { zeroed() },
                left_rc: unsafe { zeroed() },
                interior_islands: None,
                dpi: 96,
                is_explorer: true,
                has_backdrop: true,
                dock_edge: edge,
            };
            let (start, end) = anchor.axis_span(1, |v| v);
            assert_eq!((start, end), (-952, 952));
            assert_eq!(fit_chip_extent(end - start, 2, 4, [60]), (64, 1));
            assert_eq!(
                anchor.axis_span(0, |v| v).1,
                if vertical { 952 } else { 780 }
            );
            anchor.is_explorer = false;
            anchor.dpi = 192;
            assert_eq!(anchor.axis_span(1, |v| v * 2), (-944, 944));
            // A real island ending or beginning at zero must still reserve space.
            anchor.left_rc = band(-960, 0);
            assert_eq!(anchor.axis_span(1, |v| v * 2), (16, 944));
            anchor.left_rc = unsafe { zeroed() };
            anchor.tray_rc = band(0, 960);
            assert_eq!(anchor.axis_span(1, |v| v * 2), (-944, -16));
        }
    }

    #[test]
    fn single_rustyfiles_island_keeps_vertical_placement_available() {
        assert_eq!(
            single_island_span(8, 592, 100, 360, 20, TaskbarPosition::Right),
            (8, 100)
        );
        assert_eq!(
            single_island_span(8, 592, 100, 360, 20, TaskbarPosition::Left),
            (360, 592)
        );
        assert_eq!(
            single_island_span(8, 592, 4, 596, 20, TaskbarPosition::Right),
            (8, 592)
        );
    }

    #[test]
    fn middle_island_leaves_two_separate_widget_slots() {
        assert_eq!(
            span_around_islands(128, 992, Some((480, 840)), 8, 105, TaskbarPosition::Right),
            (848, 992)
        );
        assert_eq!(
            span_around_islands(128, 992, Some((480, 840)), 8, 105, TaskbarPosition::Left),
            (128, 472)
        );
        assert_eq!(
            span_around_islands(128, 992, Some((480, 840)), 8, 210, TaskbarPosition::Right),
            (128, 472)
        );
        assert_eq!(
            span_around_islands(128, 992, Some((130, 990)), 8, 105, TaskbarPosition::Right),
            (128, 128)
        );
    }

    #[test]
    fn partial_bar_reserves_only_the_extent_it_renders() {
        assert_eq!(fit_chip_extent(350, 10, 4, [115; 5]), (254, 2));
        assert_eq!(fit_chip_extent(42, 4, 4, [44; 2]), (0, 0));
        assert_eq!(fit_chip_extent(104, 4, 4, [44; 2]), (100, 2));
    }

    use super::*;

    #[test]
    fn captions_distinguish_same_kind_devices_and_follow_aliases() {
        let mouse = |id: &str, name: &str| DeviceBattery {
            id: id.into(),
            name: name.into(),
            kind: DeviceKind::Mouse,
            connection: crate::model::ConnectionType::Wireless24G,
            percent: Some(50),
            status: crate::model::ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: std::time::Instant::now(),
        };
        let mut devices = [
            mouse("mx", "Logitech MX Master"),
            mouse("pro", "PRO"),
            DeviceBattery {
                kind: DeviceKind::Headset,
                ..mouse("headset", "PRO")
            },
        ];
        assert_eq!(
            device_captions(&devices),
            [Some("MX".into()), Some("PRO".into()), None],
        );

        devices[1].name = "MX".into();
        assert_eq!(
            device_captions(&devices),
            [Some("1".into()), Some("2".into()), None]
        );
        devices.swap(0, 1);
        assert_eq!(
            device_captions(&devices),
            [Some("2".into()), Some("1".into()), None]
        );
        assert_eq!(device_captions(&devices[..1]), [None]);

        for style in [
            TaskbarStyle::PercentOnly,
            TaskbarStyle::Compact,
            TaskbarStyle::Full,
            TaskbarStyle::Ring,
            TaskbarStyle::Stacked,
            TaskbarStyle::Bar,
        ] {
            let tight = chip_width_for(&devices[0], false, 144, style, TaskbarSpacing::Tight, 0.8);
            let bare = chip_width_for(&devices[0], false, 144, style, TaskbarSpacing::Normal, 0.8);
            let wide = chip_width_for(&devices[0], false, 144, style, TaskbarSpacing::Wide, 0.8);
            assert!(
                tight < bare && bare < wide,
                "{style:?}: {tight} < {bare} < {wide}"
            );
            assert!(
                chip_width_for(&devices[0], true, 144, style, TaskbarSpacing::Normal, 0.8) > bare
            );
            let m_tight =
                BarMetrics::compute(true, true, true, style, TaskbarSpacing::Tight, &|v| v);
            let m_normal =
                BarMetrics::compute(true, true, true, style, TaskbarSpacing::Normal, &|v| v);
            let m_wide = BarMetrics::compute(true, true, true, style, TaskbarSpacing::Wide, &|v| v);
            assert!(m_tight.h_gap < m_normal.h_gap && m_normal.h_gap < m_wide.h_gap);
            assert!(m_tight.v_gap < m_normal.v_gap && m_normal.v_gap < m_wide.v_gap);
            let (no_caption, base_height) = vertical_chip_metrics(style, &[None], |v| v * 2, 0.8);
            let (caption_height, labelled_height) =
                vertical_chip_metrics(style, &device_captions(&devices), |v| v * 2, 0.8);
            assert_eq!(no_caption, 0);
            assert!(caption_height > 0);
            assert_eq!(labelled_height, base_height + caption_height);
        }
    }

    use crate::model::{BatteryEta, ConnectionType};
    use std::time::Instant;

    #[test]
    fn formats_hover_tooltip_lines() {
        let disch = DeviceBattery {
            id: "razer:00c1".into(),
            name: "Razer Viper V3 Pro".into(),
            kind: DeviceKind::Mouse,
            connection: ConnectionType::Wireless24G,
            percent: Some(54),
            status: ChargeStatus::Discharging,
            container_id: None,
            eta_minutes: Some(BatteryEta::Measured(120)),
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        let (l1, l2) = format_tooltip_lines(&disch);
        assert_eq!(l1, "Razer Viper V3 Pro");
        assert!(l2.contains("54"));

        let chg = DeviceBattery {
            status: ChargeStatus::Charging,
            eta_minutes: Some(BatteryEta::Estimated(20)),
            ..disch.clone()
        };
        let (_, c2) = format_tooltip_lines(&chg);
        assert!(c2.starts_with('⚡'));

        let sleepy = DeviceBattery {
            status: ChargeStatus::Sleeping,
            eta_minutes: None,
            since_charge_mins: Some(150),
            ..disch
        };
        let disconnected = DeviceBattery {
            status: ChargeStatus::Disconnected,
            ..sleepy.clone()
        };
        let (_, offline) = format_tooltip_lines(&disconnected);
        assert!(offline.contains(&format!("~{}", format_percent(54))));
        assert!(offline.contains(tr().device_disconnected));

        let (_, s2) = format_tooltip_lines(&sleepy);
        assert!(s2.contains(&format!("~{}", format_percent(54))));
        assert!(s2.contains(&format_duration_short(150)));
    }

    #[test]
    fn recognizes_rustyfiles_as_shell_process() {
        assert!(is_shell_exe_name("rustyfiles.exe"));
        assert!(is_shell_exe_name("rustyfiles-shellguard.exe"));
        assert!(is_shell_exe_name("explorer.exe"));
        assert!(!is_shell_exe_name("game.exe"));
    }

    #[test]
    fn builds_rustyfiles_anchor_for_one_bar_and_three_island_dock() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let work_dock = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1000,
        };
        let left_glass = RECT {
            left: 12,
            top: 1028,
            right: 280,
            bottom: 1076,
        };
        let mid_glass = RECT {
            left: 720,
            top: 1004,
            right: 1200,
            bottom: 1076,
        };
        let right_glass = RECT {
            left: 1710,
            top: 1028,
            right: 1908,
            bottom: 1076,
        };
        let backdrop_glass = RECT {
            left: 0,
            top: 1000,
            right: 1920,
            bottom: 1080,
        };

        // 1. One Bar / MergeBar mode (backdrop + 3 islands)
        let one_bar = build_rustyfiles_anchor(
            mon,
            work_dock,
            96,
            &[
                RustyDockWin {
                    hwnd: 1 as HWND,
                    glass: backdrop_glass,
                    is_backdrop: true,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 2 as HWND,
                    glass: left_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 3 as HWND,
                    glass: mid_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 4 as HWND,
                    glass: right_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
            ],
        )
        .expect("one-bar anchor");
        assert!(!one_bar.is_explorer);
        assert!(one_bar.has_backdrop);
        assert_eq!(one_bar.tb_rc.top, 1028);
        assert_eq!(one_bar.tb_rc.bottom, 1076);
        assert_eq!(one_bar.tray_rc.left, 1710);
        assert_eq!(one_bar.left_rc.right, 280);
        assert_eq!(one_bar.interior_islands, Some((720, 1200)));
        assert_eq!(one_bar.hwnd, 4 as HWND);

        // 2. 3-Island floating dock mode (no backdrop, plus tiny 6x6 DockCorner that must be ignored)
        let corner_glass = RECT {
            left: 1914,
            top: 1074,
            right: 1920,
            bottom: 1080,
        };
        let three_island = build_rustyfiles_anchor(
            mon,
            work_dock,
            96,
            &[
                RustyDockWin {
                    hwnd: 2 as HWND,
                    glass: left_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 3 as HWND,
                    glass: mid_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 4 as HWND,
                    glass: right_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
                RustyDockWin {
                    hwnd: 5 as HWND,
                    glass: corner_glass,
                    is_backdrop: false,
                    edge: DockEdge::Bottom,
                },
            ],
        )
        .expect("3-island anchor");
        assert!(!three_island.has_backdrop);
        assert_eq!(three_island.tb_rc.top, 1028);
        assert_eq!(three_island.tb_rc.bottom, 1076);
        assert_eq!(three_island.tray_rc.left, 1710);
        assert_eq!(three_island.hwnd, 4 as HWND);

        // 3. Backdrop-only fallback
        let bd_only = build_rustyfiles_anchor(
            mon,
            work_dock,
            96,
            &[RustyDockWin {
                hwnd: 1 as HWND,
                glass: backdrop_glass,
                is_backdrop: true,
                edge: DockEdge::Bottom,
            }],
        )
        .expect("backdrop-only anchor");
        assert_eq!(bd_only.dock_edge, DockEdge::Bottom);
        assert_eq!(bd_only.tb_rc.top, 1000);
        assert_eq!(bd_only.tb_rc.bottom, 1080);
        assert_eq!(bd_only.hwnd, 1 as HWND);

        // 4. Right-edge vertical dock mode
        let v_top = RECT {
            left: 1860,
            top: 12,
            right: 1912,
            bottom: 240,
        };
        let v_bot = RECT {
            left: 1860,
            top: 860,
            right: 1912,
            bottom: 1068,
        };
        let vert = build_rustyfiles_anchor(
            mon,
            mon,
            96,
            &[
                RustyDockWin {
                    hwnd: 10 as HWND,
                    glass: v_top,
                    is_backdrop: false,
                    edge: DockEdge::Right,
                },
                RustyDockWin {
                    hwnd: 11 as HWND,
                    glass: v_bot,
                    is_backdrop: false,
                    edge: DockEdge::Right,
                },
            ],
        )
        .expect("vertical right-edge anchor");
        assert_eq!(vert.dock_edge, DockEdge::Right);
        assert_eq!(vert.tb_rc.left, 1860);
        assert_eq!(vert.tb_rc.right, 1912);
        assert_eq!(vert.tray_rc.top, 860);
        assert_eq!(vert.left_rc.bottom, 240);

        // 5. Left-edge vertical dock & Top-edge horizontal dock
        let left_v = build_rustyfiles_anchor(
            mon,
            mon,
            96,
            &[RustyDockWin {
                hwnd: 12 as HWND,
                glass: RECT {
                    left: 8,
                    top: 860,
                    right: 60,
                    bottom: 1068,
                },
                is_backdrop: false,
                edge: DockEdge::Left,
            }],
        )
        .expect("vertical left-edge anchor");
        assert_eq!(left_v.dock_edge, DockEdge::Left);
        assert_eq!(left_v.tb_rc.left, 8);
        assert_eq!(left_v.tb_rc.right, 60);

        let top_h = build_rustyfiles_anchor(
            mon,
            RECT {
                left: 0,
                top: 48,
                right: 1920,
                bottom: 1080,
            },
            96,
            &[RustyDockWin {
                hwnd: 13 as HWND,
                glass: RECT {
                    left: 1710,
                    top: 4,
                    right: 1908,
                    bottom: 48,
                },
                is_backdrop: false,
                edge: DockEdge::Top,
            }],
        )
        .expect("top-edge anchor");
        assert_eq!(top_h.dock_edge, DockEdge::Top);
        assert_eq!(top_h.tb_rc.top, 4);
        assert_eq!(top_h.tb_rc.bottom, 48);

        // 6. Tooltip placement across all 4 edges & axis offset clamping
        let chip = RECT {
            left: 0,
            top: 0,
            right: 60,
            bottom: 40,
        };
        let (_, ty_top) = compute_tooltip_pos(
            DockEdge::Top,
            RECT {
                left: 1500,
                top: 4,
                right: 1650,
                bottom: 48,
            },
            chip,
            mon,
            200,
            60,
            6,
        );
        assert_eq!(ty_top, 54);
        let (tx_left, _) = compute_tooltip_pos(
            DockEdge::Left,
            RECT {
                left: 8,
                top: 600,
                right: 60,
                bottom: 700,
            },
            chip,
            mon,
            200,
            60,
            6,
        );
        assert_eq!(tx_left, 66);

        assert_eq!(apply_axis_offset(500, -40, 100, 900), 460);
        assert_eq!(apply_axis_offset(110, -40, 100, 900), 100);
        assert_eq!(apply_axis_offset(890, 40, 100, 900), 900);
    }

    #[test]
    fn empty_or_short_masks_do_not_panic() {
        assert!(Canvas::new(0, 16).is_none());
        assert!(Canvas::new(-1, 16).is_none());
        assert!(Canvas::new(i32::MAX, 2).is_none());
        let mut canvas = Canvas::new(16, 16).unwrap();
        canvas.blit_mask_rect(&[], 8, 8, 0, 0, 255, 255, 255, 255);
        canvas.blit_mask_rect(&[0u8; 4], 8, 8, 0, 0, 255, 255, 255, 255);
        canvas.blit_mask_rect(&[], 0, 0, 0, 0, 255, 255, 255, 255);

        assert!(downsample_mask::<4>(&[], 8, 8).is_empty());
        assert!(downsample_mask::<4>(&[0u8; 16], 8, 8).is_empty());
        assert!(downsample_mask::<4>(&[0u8; 16], 1, 1).is_empty());
    }

    #[test]
    fn explorer_detects_all_dock_edges_on_offset_monitor() {
        let monitor = RECT {
            left: -1920,
            top: -100,
            right: 0,
            bottom: 980,
        };
        let cases = [
            (
                RECT {
                    bottom: -52,
                    ..monitor
                },
                DockEdge::Top,
            ),
            (
                RECT {
                    top: 932,
                    ..monitor
                },
                DockEdge::Bottom,
            ),
            (
                RECT {
                    right: -1872,
                    ..monitor
                },
                DockEdge::Left,
            ),
            (
                RECT {
                    left: -48,
                    ..monitor
                },
                DockEdge::Right,
            ),
        ];
        for (bar, expected) in cases {
            assert_eq!(dock_edge_for_rect(&monitor, &bar), expected);
        }
    }
    #[test]
    fn rustyfiles_dock_geometry_rejects_an_interior_flyout_and_accepts_offscreen_islands() {
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        let flyout = RECT {
            left: 640,
            top: 542,
            right: 950,
            bottom: 700,
        };
        assert_eq!(
            rustyfiles_dock_edge(&monitor, &monitor, &flyout, 96, false),
            None
        );

        let offscreen_islands = [
            (
                RECT {
                    left: 640,
                    top: 1440,
                    right: 950,
                    bottom: 1490,
                },
                DockEdge::Bottom,
            ),
            (
                RECT {
                    left: 640,
                    top: -50,
                    right: 950,
                    bottom: 0,
                },
                DockEdge::Top,
            ),
            (
                RECT {
                    left: -50,
                    top: 542,
                    right: 0,
                    bottom: 700,
                },
                DockEdge::Left,
            ),
            (
                RECT {
                    left: 2560,
                    top: 542,
                    right: 2610,
                    bottom: 700,
                },
                DockEdge::Right,
            ),
        ];
        for (geometry, edge) in offscreen_islands {
            assert_eq!(
                rustyfiles_dock_edge(&monitor, &monitor, &geometry, 96, true),
                Some(edge)
            );
        }
    }

    #[test]
    fn floating_window_above_dock_band_cannot_replace_right_island() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1000,
        };
        let geometries = [
            (
                1 as HWND,
                RECT {
                    left: 12,
                    top: 1028,
                    right: 280,
                    bottom: 1076,
                },
            ),
            (
                2 as HWND,
                RECT {
                    left: 720,
                    top: 1028,
                    right: 1200,
                    bottom: 1076,
                },
            ),
            (
                3 as HWND,
                RECT {
                    left: 1710,
                    top: 1028,
                    right: 1908,
                    bottom: 1076,
                },
            ),
            // This window passes the old 220 px edge-distance test and extends
            // farther right than the real island, but sits above the dock band.
            (
                4 as HWND,
                RECT {
                    left: 1860,
                    top: 950,
                    right: 1920,
                    bottom: 982,
                },
            ),
        ];
        let items = geometries
            .into_iter()
            .filter_map(|(hwnd, glass)| {
                rustyfiles_dock_edge(&mon, &work, &glass, 96, true).map(|edge| RustyDockWin {
                    hwnd,
                    glass,
                    is_backdrop: false,
                    edge,
                })
            })
            .collect::<Vec<_>>();

        let anchor = build_rustyfiles_anchor(mon, work, 96, &items).expect("dock anchor");
        assert_eq!(anchor.tray_rc.left, 1710);
        assert_eq!(anchor.hwnd, 3 as HWND);
    }

    #[test]
    fn dock_band_accepts_four_edges_and_offscreen_islands_at_high_dpi() {
        let monitor = RECT {
            left: -1920,
            top: -1080,
            right: 0,
            bottom: 0,
        };
        let work = RECT {
            left: -1848,
            top: -1008,
            right: -72,
            bottom: -72,
        };
        let windows = [
            (
                DockEdge::Bottom,
                RECT {
                    left: -700,
                    top: -72,
                    right: -300,
                    bottom: -4,
                },
                RECT {
                    left: -700,
                    top: -240,
                    right: -300,
                    bottom: -160,
                },
            ),
            (
                DockEdge::Top,
                RECT {
                    left: -700,
                    top: -1076,
                    right: -300,
                    bottom: -1008,
                },
                RECT {
                    left: -700,
                    top: -880,
                    right: -300,
                    bottom: -800,
                },
            ),
            (
                DockEdge::Right,
                RECT {
                    left: -72,
                    top: -700,
                    right: -4,
                    bottom: -300,
                },
                RECT {
                    left: -240,
                    top: -700,
                    right: -160,
                    bottom: -300,
                },
            ),
            (
                DockEdge::Left,
                RECT {
                    left: -1916,
                    top: -700,
                    right: -1848,
                    bottom: -300,
                },
                RECT {
                    left: -1760,
                    top: -700,
                    right: -1680,
                    bottom: -300,
                },
            ),
        ];
        for (edge, island, floating) in windows {
            assert_eq!(
                rustyfiles_dock_edge(&monitor, &work, &island, 144, true),
                Some(edge)
            );
            assert_eq!(
                rustyfiles_dock_edge(&monitor, &work, &floating, 144, true),
                None
            );
        }
        let hidden_bottom = RECT {
            left: -700,
            top: 4,
            right: -300,
            bottom: 72,
        };
        assert_eq!(
            rustyfiles_dock_edge(&monitor, &monitor, &hidden_bottom, 144, true),
            Some(DockEdge::Bottom)
        );
    }

    #[test]
    fn rustyfiles_glass_band_anchors_on_all_four_edges_at_high_dpi() {
        let mon = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let cases = [
            (RECT { bottom: 72, ..mon }, DockEdge::Top),
            (RECT { top: 1008, ..mon }, DockEdge::Bottom),
            (
                RECT {
                    right: -1836,
                    ..mon
                },
                DockEdge::Left,
            ),
            (RECT { left: -84, ..mon }, DockEdge::Right),
        ];
        for (glass, edge) in cases {
            let anchor = build_rustyfiles_anchor(
                mon,
                mon,
                144,
                &[RustyDockWin {
                    hwnd: null_mut(),
                    glass,
                    is_backdrop: true,
                    edge,
                }],
            )
            .expect("glass dock should produce an anchor");
            assert_eq!(anchor.dock_edge, edge);
            assert_eq!(anchor.dpi, 144);
            assert!(anchor.has_backdrop);
            assert!(!anchor.is_explorer);
            assert_eq!(
                (
                    anchor.tb_rc.left,
                    anchor.tb_rc.top,
                    anchor.tb_rc.right,
                    anchor.tb_rc.bottom
                ),
                (glass.left, glass.top, glass.right, glass.bottom)
            );
        }
    }

    #[test]
    fn taskbar_renders_battery_percent_with_all_font_presets() {
        for face in crate::font::PRESETS {
            let bitmap = render_text_mask(26, 22, 15, "100%", true, face, true);
            assert_eq!(bitmap.len(), 26 * 22 * 4);
            assert!(
                bitmap.as_chunks::<4>().0.iter().any(|pixel| pixel[1] > 0),
                "empty text mask for {face}"
            );
        }
    }
    #[test]
    fn audit_rustyfiles_flyout_near_taskbar_is_not_a_dock() {
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        // Same dimensions as the observed 310x158 flyout, now near the bottom edge.
        let flyout = RECT {
            left: 640,
            top: 1240,
            right: 950,
            bottom: 1398,
        };
        assert_eq!(
            rustyfiles_dock_edge(&monitor, &monitor, &flyout, 96, false),
            None
        );
    }

    #[test]
    fn audit_offscreen_dock_does_not_match_a_different_monitors_perpendicular_edge() {
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let offscreen = RECT {
            left: 2000,
            top: 1100,
            right: 2080,
            bottom: 1140,
        };
        assert_eq!(
            rustyfiles_dock_edge(&monitor, &monitor, &offscreen, 96, true),
            None
        );
    }

    #[test]
    fn rustyfiles_maximized_backdrop_keeps_rounded_pill_capsule() {
        let s = |v: i32| v;
        let style = TaskbarStyle::Full;
        let spacing = TaskbarSpacing::Normal;

        // RustyFiles with solid/blur maximized backdrop keeps unified rounded pill capsule.
        let rf_backdrop = BarMetrics::compute(false, true, true, style, spacing, &s);
        assert!(rf_backdrop.use_unified_capsule);
        assert!(!rf_backdrop.is_floating_island);
        assert_eq!(rf_backdrop.pad_x, 11);
        assert_eq!(rf_backdrop.pad_y, 9);
        assert_eq!(
            render::capsule_radius_for(rf_backdrop, 96, 44, false, &s),
            22.0
        );
        assert_eq!(
            render::capsule_radius_for(rf_backdrop, 48, 120, true, &s),
            22.0
        );

        // Borderless RustyFiles dock (pill_bg = false) stays flat with 4px chip hover radius.
        let rf_borderless = BarMetrics::compute(false, true, false, style, spacing, &s);
        assert!(!rf_borderless.use_unified_capsule);
        assert!(!rf_borderless.is_floating_island);
        assert_eq!(
            render::capsule_radius_for(rf_borderless, 96, 44, false, &s),
            4.0
        );

        // Explorer native docked taskbar behavior is unchanged.
        let explorer = BarMetrics::compute(true, true, true, style, spacing, &s);
        assert!(!explorer.use_unified_capsule);
        assert!(!explorer.is_floating_island);
        assert_eq!(explorer.pad_x, 2);
        assert_eq!(render::capsule_radius_for(explorer, 96, 44, false, &s), 4.0);

        // TaskbarAnchor::has_island_band distinguishes island docks from backdrop-only and Explorer.
        let island_rc = RECT {
            left: 1710,
            top: 1028,
            right: 1908,
            bottom: 1076,
        };
        let empty_rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let base_anchor = TaskbarAnchor {
            hwnd: null_mut(),
            tray_hwnd: null_mut(),
            monitor: null_mut(),
            tb_rc: RECT {
                left: 0,
                top: 1028,
                right: 1920,
                bottom: 1076,
            },
            tray_rc: island_rc,
            left_rc: empty_rc,
            interior_islands: None,
            dpi: 96,
            is_explorer: false,
            has_backdrop: true,
            dock_edge: DockEdge::Bottom,
        };
        assert!(base_anchor.has_island_band());

        let backdrop_only = TaskbarAnchor {
            tray_rc: empty_rc,
            ..base_anchor
        };
        assert!(!backdrop_only.has_island_band());

        let explorer_anchor = TaskbarAnchor {
            is_explorer: true,
            ..base_anchor
        };
        assert!(!explorer_anchor.has_island_band());
    }
}
