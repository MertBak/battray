mod anchor;
mod animation;
use animation::FillTransition;

use anchor::*;
pub use anchor::{is_fullscreen_game_active, taskbar_monitor_count};

mod render;

pub(crate) use render::brand_color_rgb_for_device;
#[cfg(test)]
use render::downsample_2x;
use render::{Canvas, measure_text_width, paint_layered_bar, render_text_mask};

use std::collections::{HashMap, HashSet};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::Instant;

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
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, HWND_TOP, HWND_TOPMOST, IDC_HAND,
    IsWindow, IsWindowVisible, KillTimer, LoadCursorW, PostMessageW, RegisterClassW, SW_HIDE,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetCursor, SetParent, SetTimer, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, ShowWindow,
    ULW_ALPHA, UpdateLayeredWindow, WINDOWPOS, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONUP, WM_TIMER, WM_WINDOWPOSCHANGING, WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{
    AppConfig, TaskbarPosition, TaskbarScale, TaskbarStyle, is_system_light_theme,
};
use crate::i18n::{format_charge_eta, format_duration_short, format_eta, format_percent, tr};
use crate::icon::battery_bar_rgb;
use crate::model::{ChargeStatus, DeviceBattery, DeviceKind};

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_HOVER_TIP: usize = 101;
const TIMER_FILL: usize = 102;
const SW_SHOWNOACTIVATE: i32 = 4;

pub const WM_APP_BAR_LEFT_CLICK: u32 = 0x8000 + 30;
pub const WM_APP_BAR_RIGHT_CLICK: u32 = 0x8000 + 31;
pub const WM_APP_BAR_MIDDLE_CLICK: u32 = 0x8000 + 32;

const BAR_CLASS_NAME: &str = "BatTrayTaskbarWidgetClass";
const TIP_CLASS_NAME: &str = "BatTrayHoverTipClass";

use crate::to_wide;

struct BarState {
    owner_hwnd: HWND,
    docked_parent: HWND,
    devices: Vec<DeviceBattery>,
    device_captions: Vec<Option<String>>,
    layout_count: usize,
    enabled: bool,
    style: TaskbarStyle,
    monochrome: bool,
    brand_colors: bool,
    low_battery_threshold: u8,
    device_thresholds: HashMap<String, u8>,
    position: TaskbarPosition,
    offset_px: i32,
    monitor_idx: u8,
    bar_scale: TaskbarScale,
    ui_font: String,
    effective_scale: f32,
    has_backdrop: bool,
    dock_edge: DockEdge,
    pill_bg: bool,
    glass_effect: bool,
    pulse_phase: bool,
    animations: crate::config::AnimationPref,
    fill_transitions: HashMap<String, FillTransition>,
    visible: bool,
    hovered_chip: Option<usize>,
    tracking_mouse: bool,
    chip_rects: Vec<RECT>,
    last_w: i32,
    last_h: i32,
    last_x: i32,
    last_y: i32,
    last_light: bool,
    last_style: TaskbarStyle,
    last_monochrome: bool,
    last_brand_colors: bool,
    last_low_thresh: u8,
    last_position: TaskbarPosition,
    last_offset_px: i32,
    last_monitor: u8,
    last_scale: TaskbarScale,
    last_effective_scale_pct: i32,
    last_has_backdrop: bool,
    last_dock_edge: DockEdge,
    last_pill_bg: bool,
    last_glass_effect: bool,
    tip_hwnd: HWND,
    tip_visible: bool,
}

pub struct TaskbarWidget {
    pub hwnd: HWND,
    state: Box<BarState>,
    extra_bars: Vec<TaskbarWidget>,
}

impl TaskbarWidget {
    pub fn new(owner_hwnd: HWND, enabled: bool) -> Option<Self> {
        Self::new_for_monitor(owner_hwnd, enabled, 0)
    }

    fn new_for_monitor(owner_hwnd: HWND, enabled: bool, monitor_idx: u8) -> Option<Self> {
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

            let mut state = Box::new(BarState {
                owner_hwnd,
                docked_parent,
                devices: Vec::new(),
                device_captions: Vec::new(),
                layout_count: 0,
                enabled,
                style: TaskbarStyle::Full,
                monochrome: false,
                brand_colors: false,
                low_battery_threshold: 20,
                device_thresholds: HashMap::new(),
                position: TaskbarPosition::Right,
                offset_px: 0,
                monitor_idx,
                bar_scale: TaskbarScale::Normal,
                ui_font: crate::font::DEFAULT_FACE.to_owned(),
                effective_scale: 1.0,
                has_backdrop: true,
                dock_edge: DockEdge::Bottom,
                pill_bg: true,
                glass_effect: false,
                pulse_phase: false,
                animations: crate::config::AnimationPref::System,
                fill_transitions: HashMap::new(),
                visible: false,
                hovered_chip: None,
                tracking_mouse: false,
                chip_rects: Vec::new(),
                last_w: 0,
                last_h: 0,
                last_x: i32::MIN,
                last_y: i32::MIN,
                last_light: is_system_light_theme(),
                last_style: TaskbarStyle::Full,
                last_monochrome: false,
                last_brand_colors: false,
                last_low_thresh: 20,
                last_position: TaskbarPosition::Right,
                last_offset_px: 0,
                last_monitor: monitor_idx,
                last_scale: TaskbarScale::Normal,
                last_effective_scale_pct: 100,
                last_has_backdrop: true,
                last_dock_edge: DockEdge::Bottom,
                last_pill_bg: true,
                last_glass_effect: false,
                tip_hwnd,
                tip_visible: false,
            });

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut BarState) as isize);

            Some(Self {
                hwnd,
                state,
                extra_bars: Vec::new(),
            })
        }
    }

    pub fn is_alive(&self) -> bool {
        !self.hwnd.is_null() && unsafe { IsWindow(self.hwnd) != 0 }
    }

    pub fn update(&mut self, config: &AppConfig, devices: &[DeviceBattery]) {
        if config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL {
            self.update_single(config, devices, 0);
            let target_extra = taskbar_monitor_count().min(8).saturating_sub(1);
            self.extra_bars.retain(|b| b.is_alive());
            while self.extra_bars.len() > target_extra {
                self.extra_bars.pop();
            }
            while self.extra_bars.len() < target_extra {
                let mon_idx = (self.extra_bars.len() + 1) as u8;
                if let Some(bar) =
                    Self::new_for_monitor(self.state.owner_hwnd, config.show_taskbar_bar, mon_idx)
                {
                    self.extra_bars.push(bar);
                } else {
                    break;
                }
            }
            for (i, extra) in self.extra_bars.iter_mut().enumerate() {
                extra.update_single(config, devices, (i + 1) as u8);
            }
        } else {
            self.extra_bars.clear();
            self.update_single(config, devices, config.taskbar_monitor);
        }
    }

    fn update_single(&mut self, config: &AppConfig, devices: &[DeviceBattery], monitor_idx: u8) {
        self.state.animations = config.animations;
        self.state.enabled = config.show_taskbar_bar;
        self.state.style = config.taskbar_style;
        self.state.bar_scale = config.taskbar_scale;
        self.state.ui_font.clone_from(&config.ui_font);
        self.state.pill_bg = config.taskbar_pill_bg;
        self.state.glass_effect = config.glass_effect;
        self.state.monochrome = config.monochrome_bar;
        self.state.brand_colors = config.brand_colors_bar;
        self.state.low_battery_threshold = config.low_battery_threshold;
        self.state
            .device_thresholds
            .clone_from(&config.device_thresholds);
        self.state.position = config.taskbar_position;
        self.state.offset_px = config.taskbar_offset_px.clamp(
            -crate::config::TASKBAR_OFFSET_MAX_PX,
            crate::config::TASKBAR_OFFSET_MAX_PX,
        );
        self.state.monitor_idx = monitor_idx;

        self.update_fill_transitions(devices);
        self.state.device_captions = device_captions(&devices[..devices.len().min(5)]);
        self.state.devices = devices.to_vec();
        self.redraw_and_anchor(true);
        if self.state.visible && !self.state.fill_transitions.is_empty() {
            if unsafe { SetTimer(self.hwnd, TIMER_FILL, 32, None) } == 0 {
                self.state.fill_transitions.clear();
                self.redraw_and_anchor(true);
            }
        } else {
            unsafe {
                KillTimer(self.hwnd, TIMER_FILL);
            }
        }
        if self.state.tip_visible {
            if let Some(idx) = self.state.hovered_chip
                && idx < self.state.devices.len()
            {
                show_hover_tooltip(self.hwnd, &mut self.state, idx);
            } else {
                hide_hover_tooltip(self.hwnd, &mut self.state);
            }
        }
    }

    fn update_fill_transitions(&mut self, devices: &[DeviceBattery]) {
        let previous = std::mem::take(&mut self.state.fill_transitions);
        if !self.state.visible
            || !self.state.enabled
            || !matches!(self.state.style, TaskbarStyle::Full | TaskbarStyle::Ring)
            || !self.state.animations.enabled()
        {
            return;
        }
        let now = Instant::now();
        for device in devices.iter().take(5).filter(|d| !d.is_inactive()) {
            let Some(target) = device.percent else {
                continue;
            };
            let Some(old) = self
                .state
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
                    self.state
                        .fill_transitions
                        .insert(device.id.clone(), transition);
                } else {
                    self.state.fill_transitions.insert(
                        device.id.clone(),
                        FillTransition::new(transition.value(now), target, now),
                    );
                }
            } else if old != target {
                self.state.fill_transitions.insert(
                    device.id.clone(),
                    FillTransition::new(f32::from(old), target, now),
                );
            }
        }
    }

    pub fn tick_anchor(&mut self) {
        if !self.state.enabled {
            return;
        }
        if self.is_alive() {
            let light = is_system_light_theme();
            let theme_changed = light != self.state.last_light;
            let has_critical = self
                .state
                .devices
                .iter()
                .take(self.state.layout_count)
                .any(|d| {
                    !d.is_charging() && !d.is_inactive() && matches!(d.percent, Some(p) if p <= 10)
                });
            let was_pulsing = self.state.pulse_phase;
            if has_critical && self.state.animations.enabled() {
                self.state.pulse_phase = !self.state.pulse_phase;
            } else {
                self.state.pulse_phase = false;
            }
            self.redraw_and_anchor(theme_changed || was_pulsing != self.state.pulse_phase);
        }
        for extra in &mut self.extra_bars {
            extra.tick_anchor();
        }
    }

    /// Ultra-fast Z-order guard triggered immediately by WinEvent hook.
    pub fn reassert_zorder(&mut self) {
        self.reassert_zorder_single();
        for extra in &mut self.extra_bars {
            extra.reassert_zorder_single();
        }
    }

    fn reassert_zorder_single(&mut self) {
        if !self.state.enabled || !self.is_alive() {
            return;
        }
        if !self.state.docked_parent.is_null() {
            unsafe {
                if IsWindow(self.state.docked_parent) != 0
                    && GetWindow(self.state.docked_parent, GW_CHILD) != self.hwnd
                {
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
        let Some(anchor) = find_taskbar_for_monitor(self.state.monitor_idx) else {
            self.hide_single();
            return;
        };
        if anchor.is_explorer {
            if is_fullscreen_active(anchor.hwnd) || is_taskbar_hidden(anchor.hwnd, &anchor.tb_rc) {
                self.hide_single();
                return;
            }
        } else if is_fullscreen_active(anchor.hwnd) {
            self.hide_single();
            return;
        }
        if !self.state.visible {
            self.redraw_and_anchor(false);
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

    fn hide_single(&mut self) {
        self.state.fill_transitions.clear();
        unsafe {
            KillTimer(self.hwnd, TIMER_FILL);
        }
        hide_hover_tooltip(self.hwnd, &mut self.state);
        if self.state.visible && self.is_alive() {
            self.state.visible = false;
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn hide(&mut self) {
        self.hide_single();
        for extra in &mut self.extra_bars {
            extra.hide_single();
        }
    }

    pub fn is_visible(&self) -> bool {
        (self.is_alive() && unsafe { IsWindowVisible(self.hwnd) != 0 })
            || self.extra_bars.iter().any(Self::is_visible)
    }

    fn redraw_and_anchor(&mut self, force_redraw: bool) {
        if !self.state.enabled || !self.is_alive() {
            self.hide_single();
            return;
        }

        let Some(anchor) = find_taskbar_for_monitor(self.state.monitor_idx) else {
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
        if self.state.docked_parent != parent {
            if !self.state.docked_parent.is_null() {
                undock_from_taskbar(self.hwnd);
                self.state.docked_parent = null_mut();
            }
            if !parent.is_null() {
                self.state.docked_parent = try_dock_into_taskbar(self.hwnd, parent);
            }
        }

        let is_docked = !self.state.docked_parent.is_null();

        // When natively docked inside Explorer's Shell_TrayWnd, DWM automatically handles fullscreen & auto-hide.
        // In floating mode (e.g. rustyfiles dock / shell replacement), guard fullscreen ourselves.
        if !is_docked
            && (is_fullscreen_active(tb_hwnd)
                || (anchor.is_explorer && is_taskbar_hidden(tb_hwnd, &tb_rc)))
        {
            self.hide_single();
            return;
        }

        let scale = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
        let sf = self.state.bar_scale.factor();
        let use_unified_capsule =
            !is_docked && self.state.pill_bg && (!anchor.has_backdrop || self.state.glass_effect);
        let count = self.state.devices.len().min(5);
        let style = self.state.style;
        let offset_scaled = scale(self.state.offset_px);
        let (start, end) = anchor.axis_span(self.state.monitor_idx, scale);

        let (bar_w, bar_h, screen_x, screen_y, effective_scale, layout_count) =
            if anchor.dock_edge.is_vertical() {
                let tb_w = (tb_rc.right - tb_rc.left).max(1);
                let dock_scale = (tb_w as f32 / scale(56).max(1) as f32).clamp(0.65, 1.30);
                let eff = sf * dock_scale;
                let bar_w = if !anchor.has_backdrop {
                    (((tb_w as f32) * sf).round() as i32).clamp(scale(42), scale(88))
                } else {
                    ((((tb_w - scale(4)).max(scale(42)) as f32) * sf).round() as i32)
                        .clamp(scale(42), tb_w.max(scale(42)))
                }
                .min(tb_w);
                let (_, chip_h) =
                    vertical_chip_metrics(style, &self.state.device_captions, scale, eff);
                let pad_y = scale(if use_unified_capsule { 9 } else { 4 });
                let chip_gap = scale(4);
                let (start, end) = if !anchor.is_explorer
                    && start > end
                    && left_rc.top == tray_rc.top
                    && left_rc.bottom == tray_rc.bottom
                {
                    // A single rustyfiles island can be both the top and bottom anchor.
                    // On a full-height dock it acts as the alignment band.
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
                        self.state.position,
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
                    self.state.position,
                );
                let available = end - start;
                let (extent, shown) =
                    fit_chip_extent(available, pad_y, chip_gap, (0..count).map(|_| chip_h));
                let bar_h = if count == 0 {
                    scale(48).min(available)
                } else {
                    extent
                };
                let base = match self.state.position {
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
                } else if !anchor.has_backdrop {
                    (((tb_h as f32) * sf).round() as i32).clamp(scale(20), tb_h.max(scale(20)))
                } else {
                    ((((tb_h - scale(4)).max(scale(20)) as f32) * sf).round() as i32)
                        .clamp(scale(20), tb_h.max(scale(20)))
                }
                .min(tb_h);
                let chip_gap = scale(if style == TaskbarStyle::Full { 6 } else { 4 });
                let pad_x = if use_unified_capsule && !anchor.has_backdrop {
                    scale(11)
                } else if use_unified_capsule {
                    scale(6)
                } else {
                    scale(2)
                };
                let chip_widths = self
                    .state
                    .devices
                    .iter()
                    .zip(&self.state.device_captions)
                    .map(|(device, caption)| {
                        chip_width_for(device, caption.is_some(), dpi, style, eff)
                    });
                let first_chip = chip_widths
                    .clone()
                    .next()
                    .map_or(scale(20), |width| width + 2 * pad_x);
                let (start, end) = span_around_islands(
                    start,
                    end,
                    anchor.interior_islands,
                    scale(8),
                    first_chip,
                    self.state.position,
                );
                let available = end - start;
                let (extent, shown) = fit_chip_extent(available, pad_x, chip_gap, chip_widths);
                let bar_w = if count == 0 {
                    (((scale(74) as f32) * dock_scale).round() as i32).min(available)
                } else {
                    extent
                };
                let base = match self.state.position {
                    TaskbarPosition::Right => end - bar_w,
                    TaskbarPosition::Left => start,
                };
                let sx = apply_axis_offset(base, offset_scaled, start, end - bar_w);
                let sy = tb_rc.top + (tb_h - bar_h) / 2;
                (bar_w, bar_h, sx, sy, eff, shown)
            };
        if bar_w < scale(20) || bar_h < scale(20) {
            self.state.layout_count = 0;
            self.hide_single();
            return;
        }
        let count_changed = self.state.layout_count != layout_count;
        self.state.layout_count = layout_count;
        if self
            .state
            .hovered_chip
            .is_some_and(|index| index >= layout_count)
        {
            self.state.hovered_chip = None;
            hide_hover_tooltip(self.hwnd, &mut self.state);
        }
        self.state.effective_scale = effective_scale;
        self.state.has_backdrop = anchor.has_backdrop;
        self.state.dock_edge = anchor.dock_edge;

        let (x, y) = if is_docked {
            (screen_x - tb_rc.left, screen_y - tb_rc.top)
        } else {
            (screen_x, screen_y)
        };

        let light = is_system_light_theme();
        let geom_changed = x != self.state.last_x
            || y != self.state.last_y
            || bar_w != self.state.last_w
            || bar_h != self.state.last_h;
        let was_visible = self.state.visible && unsafe { IsWindowVisible(self.hwnd) != 0 };

        unsafe {
            let need_show = !was_visible;
            let need_z = if is_docked {
                GetWindow(tb_hwnd, GW_CHILD) != self.hwnd
            } else {
                tb_hwnd.is_null() || !is_window_above(self.hwnd, tb_hwnd)
            };
            if need_show || geom_changed || need_z {
                let mut flags = SWP_NOACTIVATE;
                if need_show {
                    flags |= SWP_SHOWWINDOW;
                }
                if !geom_changed {
                    flags |= SWP_NOMOVE | SWP_NOSIZE;
                }
                let insert_after = if is_docked { HWND_TOP } else { HWND_TOPMOST };
                SetWindowPos(self.hwnd, insert_after, x, y, bar_w, bar_h, flags);
            }
            self.state.visible = true;
        }

        let eff_pct = (effective_scale * 100.0).round() as i32;
        let appearance_changed = self.state.style != self.state.last_style
            || self.state.bar_scale != self.state.last_scale
            || eff_pct != self.state.last_effective_scale_pct
            || anchor.has_backdrop != self.state.last_has_backdrop
            || anchor.dock_edge != self.state.last_dock_edge
            || self.state.pill_bg != self.state.last_pill_bg
            || self.state.glass_effect != self.state.last_glass_effect
            || self.state.monochrome != self.state.last_monochrome
            || self.state.brand_colors != self.state.last_brand_colors
            || self.state.low_battery_threshold != self.state.last_low_thresh
            || self.state.position != self.state.last_position
            || self.state.offset_px != self.state.last_offset_px
            || self.state.monitor_idx != self.state.last_monitor;
        if force_redraw
            || count_changed
            || geom_changed
            || !was_visible
            || light != self.state.last_light
            || appearance_changed
        {
            self.state.last_x = x;
            self.state.last_y = y;
            self.state.last_w = bar_w;
            self.state.last_h = bar_h;
            self.state.last_light = light;
            self.state.last_style = self.state.style;
            self.state.last_scale = self.state.bar_scale;
            self.state.last_effective_scale_pct = eff_pct;
            self.state.last_has_backdrop = anchor.has_backdrop;
            self.state.last_dock_edge = anchor.dock_edge;
            self.state.last_pill_bg = self.state.pill_bg;
            self.state.last_glass_effect = self.state.glass_effect;
            self.state.last_monochrome = self.state.monochrome;
            self.state.last_brand_colors = self.state.brand_colors;
            self.state.last_low_thresh = self.state.low_battery_threshold;
            self.state.last_position = self.state.position;
            self.state.last_offset_px = self.state.offset_px;
            self.state.last_monitor = self.state.monitor_idx;
            paint_layered_bar(
                self.hwnd,
                &mut self.state,
                x,
                y,
                bar_w,
                bar_h,
                dpi,
                light,
                is_docked,
            );
        }
    }
}

impl Drop for TaskbarWidget {
    fn drop(&mut self) {
        if !self.state.tip_hwnd.is_null() && unsafe { IsWindow(self.state.tip_hwnd) != 0 } {
            unsafe {
                DestroyWindow(self.state.tip_hwnd);
            }
        }
        if self.is_alive() {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                if !self.state.docked_parent.is_null() {
                    SetParent(self.hwnd, null_mut());
                }
                DestroyWindow(self.hwnd);
            }
        }
    }
}

/// Embed our layered widget directly as a `WS_CHILD` of `Shell_TrayWnd` (same proven technique
/// used by TrafficMonitor on Windows 11). Living inside `Shell_TrayWnd`'s own DWM Z-order band
/// ensures the widget never disappears when Volume, Network, Notifications, or Start Menu open.
fn try_dock_into_taskbar(hwnd: HWND, tb: HWND) -> HWND {
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let child_style = (style & !WS_POPUP) | WS_CHILD | WS_CLIPSIBLINGS;
        SetWindowLongW(hwnd, GWL_STYLE, child_style as i32);

        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongW(hwnd, GWL_EXSTYLE, (ex & !WS_EX_TOPMOST) as i32);
        SetParent(hwnd, tb);
        if GetAncestor(hwnd, GA_PARENT) != tb {
            SetWindowLongW(hwnd, GWL_STYLE, style as i32);
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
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
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongW(hwnd, GWL_EXSTYLE, (ex | WS_EX_TOPMOST) as i32);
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
    scale_factor: f32,
) -> i32 {
    let sf = scale_factor;
    let caption_space = if has_caption { 34 } else { 0 };
    if style == TaskbarStyle::Ring {
        let base = 36;
        return ((((base + caption_space) as f32) * sf) * (dpi as f32) / 96.0).round() as i32;
    }
    if style == TaskbarStyle::PercentOnly {
        let base = match dev.percent {
            Some(p) if p >= 100 => 48,
            Some(p) if p >= 10 => 42,
            Some(_) => 36,
            None => 32,
        };
        let extra = if dev.is_charging() { 14 } else { 0 };
        return ((((base + extra + caption_space) as f32) * sf) * (dpi as f32) / 96.0).round()
            as i32;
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
    ((((base + compact_adj + extra + caption_space) as f32) * sf) * (dpi as f32) / 96.0).round()
        as i32
}

#[allow(clippy::too_many_arguments)]
fn draw_chip_bg(
    canvas: &mut Canvas,
    r: &RECT,
    radius: f32,
    light: bool,
    hovered: bool,
    is_low: bool,
    is_critical_pulse: bool,
    show_pill_bg: bool,
    is_floating_island: bool,
    glass_style: bool,
) {
    if !show_pill_bg && !hovered && !is_low {
        return;
    }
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
            (false, false) => (26, 28, 36, 210),
            (false, true) => (38, 42, 54, 228),
            (true, false) => (246, 248, 252, 220),
            (true, true) => (234, 238, 246, 236),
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
    canvas.fill_rounded_rect(
        r.left as f32,
        r.top as f32,
        r.right as f32,
        r.bottom as f32,
        radius,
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
        radius,
        br,
        bg,
        bb,
        ba,
    );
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

    let light = state.last_light;
    let Some(mut canvas) = Canvas::new(w, h) else {
        hide_hover_tooltip(bar_hwnd, state);
        return;
    };
    let (bg_r, bg_g, bg_b, bg_a) = if light {
        (248, 249, 252, 246)
    } else {
        (26, 28, 35, 246)
    };
    let (bd_r, bd_g, bd_b, bd_a) = if light {
        (190, 195, 208, 220)
    } else {
        (72, 76, 92, 220)
    };
    canvas.fill_rounded_rect(
        0.0,
        0.0,
        w as f32,
        h as f32,
        s(8) as f32,
        bg_r,
        bg_g,
        bg_b,
        bg_a,
    );
    canvas.stroke_rounded_rect(
        0.0,
        0.0,
        w as f32,
        h as f32,
        s(8) as f32,
        bd_r,
        bd_g,
        bd_b,
        bd_a,
    );

    let dev_low_thresh = state
        .device_thresholds
        .get(&dev.id)
        .copied()
        .unwrap_or(state.low_battery_threshold);
    let is_low = !dev.is_charging()
        && !dev.is_inactive()
        && matches!(dev.percent, Some(p) if p <= dev_low_thresh);
    let (ar, ag, ab) = (state.brand_colors && !is_low && !dev.is_inactive())
        .then(|| brand_color_rgb_for_device(&dev.name, &dev.id, light))
        .flatten()
        .unwrap_or_else(|| battery_bar_rgb(dev.percent, dev.status));
    canvas.fill_rounded_rect(
        s(6) as f32,
        s(8) as f32,
        s(9) as f32,
        (h - s(8)) as f32,
        1.5,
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
    let (t1r, t1g, t1b) = if light { (24, 24, 28) } else { (244, 245, 248) };
    let (t2r, t2g, t2b) = if light { (82, 86, 96) } else { (172, 176, 190) };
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

    // Mini battery progress bar along bottom of hover preview
    let bar_x0 = txt_x as f32;
    let bar_x1 = (w - s(10)) as f32;
    let bar_y0 = s(46) as f32;
    let bar_y1 = s(51) as f32;
    let (tkr, tkg, tkb, tka) = if light {
        (0, 0, 0, 34)
    } else {
        (255, 255, 255, 38)
    };
    canvas.fill_rounded_rect(bar_x0, bar_y0, bar_x1, bar_y1, 2.5, tkr, tkg, tkb, tka);
    if let Some(p) = dev.percent {
        let full_w = bar_x1 - bar_x0;
        let fill_w = (full_w * (p as f32 / 100.0)).max(4.0).min(full_w);
        canvas.fill_rounded_rect(
            bar_x0,
            bar_y0,
            bar_x0 + fill_w,
            bar_y1,
            2.5,
            ar,
            ag,
            ab,
            245,
        );
    }

    unsafe {
        let mut bar_rc: RECT = zeroed();
        if GetWindowRect(bar_hwnd, &mut bar_rc) == 0 {
            return;
        }
        let hmon = MonitorFromWindow(bar_hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(hmon, &mut mi);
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
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_TIMER | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP
    ) {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BarState };
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };

    match msg {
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
                let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
                let x0 = state.last_x;
                let y0 = state.last_y;
                let w = state.last_w;
                let h = state.last_h;
                let light = state.last_light;
                if w > 0 && h > 0 {
                    let is_docked = !state.docked_parent.is_null();
                    paint_layered_bar(hwnd, state, x0, y0, w, h, dpi, light, is_docked);
                }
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
                let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
                let (x, y, w, h, light, docked) = (
                    state.last_x,
                    state.last_y,
                    state.last_w,
                    state.last_h,
                    state.last_light,
                    !state.docked_parent.is_null(),
                );
                if w > 0 && h > 0 {
                    paint_layered_bar(hwnd, state, x, y, w, h, dpi, light, docked);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            hide_hover_tooltip(hwnd, state);
            if state.hovered_chip.is_some() {
                state.hovered_chip = None;
                let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
                let x0 = state.last_x;
                let y0 = state.last_y;
                let w = state.last_w;
                let h = state.last_h;
                let light = state.last_light;
                if w > 0 && h > 0 {
                    let is_docked = !state.docked_parent.is_null();
                    paint_layered_bar(hwnd, state, x0, y0, w, h, dpi, light, is_docked);
                }
            }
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
        ] {
            let bare = chip_width_for(&devices[0], false, 144, style, 0.8);
            assert!(chip_width_for(&devices[0], true, 144, style, 0.8) > bare);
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

        assert!(downsample_2x(&[], 8, 8).is_empty());
        assert!(downsample_2x(&[0u8; 16], 8, 8).is_empty());
        assert!(downsample_2x(&[0u8; 16], 1, 1).is_empty());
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
                bitmap.iter().any(|&channel| channel > 0),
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
}
