use super::*;
use windows_sys::Win32::Graphics::Gdi::MonitorFromPoint;
use windows_sys::Win32::UI::HiDpi::{GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXDRAG, SM_CYDRAG, SM_SWAPBUTTON,
};

#[derive(Default)]
pub(super) struct FloatingState {
    pub draggable: bool,
    pub center: Option<(i32, i32)>,
    pub show_over_fullscreen: bool,
    drop_bands: Vec<(HMONITOR, RECT)>,
    drag: Option<Drag>,
    pending: Option<DropTarget>,
}

impl FloatingState {
    pub fn pressed(&self) -> bool {
        self.drag.is_some()
    }
}

#[derive(Clone, Copy)]
struct Drag {
    start: POINT,
    threshold: (i32, i32),
    grab: (f32, f32),
    dock: Option<RECT>,
    moving: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DropTarget {
    Desktop((i32, i32)),
    Taskbar(u8),
    Cancel,
}

impl DropTarget {
    pub fn apply(self, config: &mut AppConfig) -> bool {
        match self {
            Self::Desktop(center) => config.taskbar_floating = Some(center),
            Self::Taskbar(monitor) => {
                config.taskbar_floating = None;
                if config.taskbar_monitor != crate::config::TASKBAR_MONITOR_ALL {
                    config.taskbar_monitor = monitor;
                }
            }
            Self::Cancel => return false,
        }
        true
    }
}

impl TaskbarWidget {
    fn bars(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(&self.extra_bars)
    }

    pub(super) fn dragging(&self) -> bool {
        self.bars().any(|bar| {
            let st = unsafe { (*bar.state).borrow() };
            st.floating.drag.is_some_and(|d| d.moving) || st.floating.pending.is_some()
        })
    }

    // Only the host may change the set of bars. The dragged window can itself
    // be a secondary bar that will be destroyed when the drop is committed.
    pub fn handle_drag(&mut self) -> Option<DropTarget> {
        for bar in self.bars() {
            if let Some(target) = unsafe { (*bar.state).borrow_mut() }.floating.pending.take() {
                return Some(target);
            }
        }
        if self.dragging() {
            for bar in self.bars() {
                if !unsafe { (*bar.state).borrow() }.floating.pressed() {
                    bar.hide_single();
                }
            }
            self.dock_hook = None;
            if let Some(protocol) = &self.protocol {
                protocol.sync_monitors(HashMap::new());
            }
        }
        None
    }

    pub fn floating_rect(&self) -> Option<RECT> {
        let st = unsafe { (*self.state).borrow() };
        st.floating.center?;
        let mut rc = unsafe { zeroed() };
        (st.visible && unsafe { GetWindowRect(self.hwnd, &mut rc) } != 0).then_some(rc)
    }
}

fn contains(rc: RECT, pt: POINT) -> bool {
    (rc.left..rc.right).contains(&pt.x) && (rc.top..rc.bottom).contains(&pt.y)
}

fn taskbar_at(pt: POINT, initial: &[(HMONITOR, RECT)]) -> Option<u8> {
    let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let snapshot = AnchorSnapshot::capture();
    let live = (0..snapshot.monitor_count().min(8) as u8).find(|&idx| {
        snapshot
            .for_monitor(idx, true)
            .is_some_and(|a| a.monitor == monitor && !a.hwnd.is_null() && contains(a.tb_rc, pt))
    });
    if live.is_some() {
        return live;
    }
    in_initial_band(initial, monitor, pt)
        .then(|| snapshot.monitor_index(monitor).filter(|&idx| idx < 8))
        .flatten()
}

fn in_initial_band(initial: &[(HMONITOR, RECT)], monitor: HMONITOR, pt: POINT) -> bool {
    initial
        .iter()
        .any(|&(m, rc)| m == monitor && contains(rc, pt))
}

impl Drag {
    fn crossed_threshold(&self, pt: POINT) -> bool {
        pt.x.abs_diff(self.start.x) >= self.threshold.0 as u32
            || pt.y.abs_diff(self.start.y) >= self.threshold.1 as u32
    }
}

fn mouse_point(hwnd: HWND, lp: LPARAM) -> Option<POINT> {
    let mut pt = POINT {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    };
    (unsafe { ClientToScreen(hwnd, &mut pt) } != 0).then_some(pt)
}

pub(super) fn begin(hwnd: HWND, st: &mut BarState, lp: LPARAM) {
    if st.floating.pressed() || st.floating.pending.is_some() {
        return;
    }
    let Some(start) = mouse_point(hwnd, lp) else {
        return;
    };
    let mut rc: RECT = unsafe { zeroed() };
    if unsafe { GetWindowRect(hwnd, &mut rc) == 0 } {
        return;
    }
    // The Windows key can reveal the taskbar only until Start loses focus.
    // Remember real taskbar bounds, never the synthetic monitor fallback.
    let snapshot = AnchorSnapshot::capture();
    st.floating.drop_bands.clear();
    for idx in 0..snapshot.monitor_count().min(8) as u8 {
        if let Some(a) = snapshot.for_monitor(idx, true)
            && !a.hwnd.is_null()
        {
            st.floating.drop_bands.push((a.monitor, a.tb_rc));
        }
    }
    let dock = if st.floating.center.is_none() {
        snapshot.for_monitor(st.monitor_idx, false).map(|a| a.tb_rc)
    } else {
        None
    };
    let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
    st.floating.drag = Some(Drag {
        start,
        threshold: unsafe {
            (
                GetSystemMetricsForDpi(SM_CXDRAG, dpi).max(3),
                GetSystemMetricsForDpi(SM_CYDRAG, dpi).max(3),
            )
        },
        grab: (
            (start.x - rc.left) as f32 / (rc.right - rc.left).max(1) as f32,
            (start.y - rc.top) as f32 / (rc.bottom - rc.top).max(1) as f32,
        ),
        dock,
        moving: false,
    });
    hide_hover_tooltip(hwnd, st);
    if st.hovered_chip.take().is_some() {
        repaint_cached(hwnd, st);
    }
    unsafe {
        SetCapture(hwnd);
        // A non-activating window may stop receiving mouse messages outside
        // its client area. Poll only until this press ends.
        SetTimer(hwnd, TIMER_DRAG, 16, None);
    }
}

fn release(hwnd: HWND, st: &mut BarState) {
    st.floating.drag = None;
    unsafe {
        KillTimer(hwnd, TIMER_DRAG);
        if GetCapture() == hwnd {
            ReleaseCapture();
        }
    }
}

fn notify(st: &BarState) {
    unsafe {
        PostMessageW(st.owner_hwnd, WM_APP_BAR_DRAG, 0, 0);
    }
}

pub(super) fn cancel(hwnd: HWND, st: &mut BarState) {
    if let Some(drag) = st.floating.drag {
        release(hwnd, st);
        if drag.moving {
            st.floating.pending = Some(DropTarget::Cancel);
            notify(st);
        }
    }
}

pub(super) fn track(hwnd: HWND, st: &mut BarState, button_up: Option<LPARAM>) {
    let Some(mut drag) = st.floating.drag else {
        return;
    };
    // The window can move between a queued button-up and its dispatch.
    let pt = button_up
        .filter(|_| !drag.moving)
        .and_then(|lp| mouse_point(hwnd, lp))
        .or_else(|| {
            let mut cursor = POINT { x: 0, y: 0 };
            (unsafe { GetCursorPos(&mut cursor) } != 0).then_some(cursor)
        });
    let Some(pt) = pt.filter(|_| unsafe { GetAsyncKeyState(VK_ESCAPE.into()) >= 0 }) else {
        cancel(hwnd, st);
        return;
    };
    let primary_vk = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        VK_RBUTTON
    } else {
        VK_LBUTTON
    };
    let released = button_up.is_some() || unsafe { GetAsyncKeyState(primary_vk.into()) >= 0 };
    if !drag.moving {
        let click = !drag.crossed_threshold(pt);
        if click || drag.dock.is_some_and(|rc| contains(rc, pt)) {
            if released {
                release(hwnd, st);
                if click {
                    unsafe {
                        PostMessageW(st.owner_hwnd, WM_APP_BAR_LEFT_CLICK, 0, 0);
                    }
                }
            }
            return;
        }
        drag.moving = true;
        st.floating.drag = Some(drag);
        notify(st);
    }
    if released && let Some(monitor) = taskbar_at(pt, &st.floating.drop_bands) {
        release(hwnd, st);
        st.floating.pending = Some(DropTarget::Taskbar(monitor));
        notify(st);
        return;
    }
    let Some(geom) = place(hwnd, st, pt, Some(drag.grab), false) else {
        cancel(hwnd, st);
        return;
    };
    if released {
        release(hwnd, st);
        st.floating.pending = Some(DropTarget::Desktop(geom.center()));
        notify(st);
    }
}

impl BarGeometry {
    fn center(self) -> (i32, i32) {
        (self.x + (self.w + 1) / 2, self.y + (self.h + 1) / 2)
    }

    fn in_work_area(self, area: RECT) -> Self {
        Self {
            x: self
                .x
                .clamp(area.left, (area.right - self.w).max(area.left)),
            y: self.y.clamp(area.top, (area.bottom - self.h).max(area.top)),
            ..self
        }
    }

    fn at(point: POINT, grab: (f32, f32), w: i32, h: i32) -> Self {
        Self {
            x: point.x.saturating_sub((grab.0 * w as f32).round() as i32),
            y: point.y.saturating_sub((grab.1 * h as f32).round() as i32),
            w,
            h,
        }
    }
}

// Follow the grabbed part of the widget across DPI changes. While dragging,
// allow the cursor to reach the taskbar. Only save a fully visible position.
pub(super) fn place(
    hwnd: HWND,
    st: &mut BarState,
    point: POINT,
    grab: Option<(f32, f32)>,
    force: bool,
) -> Option<BarGeometry> {
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let mut info: MONITORINFO = unsafe { zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0
        || (grab.is_none() && !st.floating.show_over_fullscreen && fullscreen_on_monitor(monitor))
    {
        return None;
    }
    let work = info.rcWork;
    let dpi = monitor_dpi(monitor, MDT_EFFECTIVE_DPI).map_or(96, |d| d.0.max(96));
    let scale = |v: i32| (v as f32 * dpi as f32 / 96.0).round() as i32;
    let sf = st.bar_scale.factor();
    let metrics = BarMetrics::compute(
        false,
        false,
        st.pill_bg,
        st.glass_effect,
        st.style,
        st.spacing,
        &scale,
    );
    let available = work.right - work.left;
    let widths = st
        .devices
        .iter()
        .zip(&st.device_captions)
        .map(|(d, c)| chip_width_for(d, c.is_some(), dpi, st.style, st.spacing, sf));
    let (width, shown) = fit_chip_extent(available, metrics.pad_x, metrics.h_gap, widths);
    let w = if st.devices.is_empty() {
        scale(74).min(available)
    } else {
        width
    };
    let h = ((scale(44) as f32 * sf).round() as i32).min(work.bottom - work.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    let raw = BarGeometry::at(point, grab.unwrap_or((0.5, 0.5)), w, h);
    let fitted = raw.in_work_area(work);
    let geom = if grab.is_some() { raw } else { fitted };

    if !st.docked_parent.is_null() {
        undock_from_taskbar(hwnd);
        st.docked_parent = null_mut();
        st.last_geom = None;
    }
    st.follow = None;
    st.island_missing_since = None;
    st.effective_scale = sf;
    st.dock_edge = DockEdge::Bottom;
    st.has_backdrop = false;
    let appearance = BarAppearance::from_state(st, dpi);
    let visible = st.visible && unsafe { IsWindowVisible(hwnd) != 0 };
    let repaint = force
        || !visible
        || st.layout_count != shown
        || st.last_appearance.as_ref() != Some(&appearance)
        || st.last_geom.is_none_or(|g| (g.w, g.h) != (w, h));
    let was_top = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 };
    if !visible || !was_top || st.last_geom != Some(geom) {
        let mut flags = SWP_NOACTIVATE;
        if !visible {
            flags |= SWP_SHOWWINDOW;
        }
        if was_top && st.last_geom.is_some() {
            flags |= SWP_NOZORDER;
        }
        if unsafe { SetWindowPos(hwnd, HWND_TOPMOST, geom.x, geom.y, w, h, flags) } == 0 {
            return None;
        }
    }
    st.visible = true;
    st.last_geom = Some(geom);
    if repaint {
        st.layout_count = shown;
        if st.hovered_chip.is_some_and(|idx| idx >= shown) {
            st.hovered_chip = None;
            hide_hover_tooltip(hwnd, st);
        }
        let light = appearance.light;
        st.last_appearance = Some(appearance);
        paint_layered_bar(hwnd, st, geom.x, geom.y, w, h, dpi, light, false);
    }
    Some(fitted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::TASKBAR_MONITOR_ALL;

    #[test]
    fn redocking_clears_topmost_even_after_repeated_moves() {
        // Hidden test windows exercise the native transition without attaching to Explorer.
        let parent = TaskbarWidget::new_for_monitor(null_mut(), false, 0, None, false).unwrap();
        let bar = TaskbarWidget::new_for_monitor(parent.hwnd, false, 0, None, false).unwrap();
        for _ in 0..3 {
            unsafe {
                assert_ne!(
                    SetWindowPos(
                        bar.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE
                    ),
                    0
                );
                assert_ne!(
                    GetWindowLongW(bar.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST,
                    0
                );
                assert_eq!(try_dock_into_taskbar(bar.hwnd, parent.hwnd), parent.hwnd);
                assert_eq!(GetAncestor(bar.hwnd, GA_PARENT), parent.hwnd);
                assert_ne!(GetWindowLongW(bar.hwnd, GWL_STYLE) as u32 & WS_CHILD, 0);
                assert_eq!(
                    GetWindowLongW(bar.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST,
                    0
                );
            }
            undock_from_taskbar(bar.hwnd);
        }
    }

    #[test]
    fn a_temporary_taskbar_is_a_drop_target_only_on_its_own_monitor() {
        let monitor = std::ptr::dangling_mut();
        let rc = RECT {
            left: -1920,
            top: 1032,
            right: 0,
            bottom: 1080,
        };
        let start = [(monitor, rc)];
        let pt = POINT { x: -500, y: 1040 };
        assert!(in_initial_band(&start, monitor, pt));
        assert!(!in_initial_band(&start, null_mut(), pt));
        assert!(!in_initial_band(
            &start,
            monitor,
            POINT { x: -500, y: 1031 }
        ));
        assert!(!in_initial_band(&[], monitor, pt));
    }

    #[test]
    fn click_wobble_stays_below_the_drag_threshold() {
        let drag = Drag {
            start: POINT { x: -300, y: 80 },
            threshold: (5, 4),
            grab: (0.5, 0.5),
            dock: None,
            moving: false,
        };
        assert!(!drag.crossed_threshold(POINT { x: -304, y: 83 }));
        assert!(drag.crossed_threshold(POINT { x: -305, y: 80 }));
        assert!(drag.crossed_threshold(POINT { x: -300, y: 76 }));
    }

    #[test]
    fn taskbar_hit_testing_respects_monitor_boundaries_and_vertical_docks() {
        let bottom = RECT {
            left: -1920,
            right: 0,
            top: 1032,
            bottom: 1080,
        };
        let left = RECT {
            left: 0,
            right: 60,
            top: -80,
            bottom: 1360,
        };
        let seam = POINT { x: 0, y: 1079 };
        assert!(!contains(bottom, seam));
        assert!(contains(left, seam));
        assert!(contains(bottom, POINT { x: -1, y: 1032 }));
        assert!(!contains(bottom, POINT { x: -1, y: 1031 }));
        assert!(!contains(left, POINT { x: 60, y: 0 }));
    }

    #[test]
    fn cross_dpi_moves_keep_the_grab_point_and_odd_sizes_do_not_drift() {
        let pt = POINT { x: -120, y: 155 };
        let small = BarGeometry::at(pt, (0.75, 0.25), 160, 44);
        let large = BarGeometry::at(pt, (0.75, 0.25), 201, 55);
        assert_eq!((small.x, small.y), (-240, 144));
        assert_eq!((large.x, large.y), (-271, 141));
        let (x, y) = large.center();
        assert!(BarGeometry::at(POINT { x, y }, (0.5, 0.5), 201, 55) == large);
    }

    #[test]
    fn disconnected_display_and_extreme_coordinates_stay_reachable() {
        let primary = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let saved = POINT {
            x: i32::MIN,
            y: i32::MAX,
        };
        let fitted = BarGeometry::at(saved, (0.5, 0.5), 200, 44).in_work_area(primary);
        assert_eq!(fitted.center(), (100, 1010));
    }

    #[test]
    fn cancel_preserves_position_and_redocking_restores_monitor_choice() {
        let mut cfg = AppConfig {
            taskbar_monitor: TASKBAR_MONITOR_ALL,
            taskbar_position: TaskbarPosition::Left,
            taskbar_draggable: true,
            ..AppConfig::default()
        };
        assert!(DropTarget::Desktop((-800, 250)).apply(&mut cfg));
        assert!(!DropTarget::Cancel.apply(&mut cfg));
        assert_eq!(cfg.taskbar_floating, Some((-800, 250)));
        assert!(DropTarget::Taskbar(1).apply(&mut cfg));
        assert_eq!(cfg.taskbar_floating, None);
        assert_eq!(cfg.taskbar_monitor, TASKBAR_MONITOR_ALL);
        assert_eq!(cfg.taskbar_position, TaskbarPosition::Left);
        assert!(cfg.taskbar_draggable);
        cfg.taskbar_monitor = 0;
        assert!(DropTarget::Taskbar(1).apply(&mut cfg));
        assert_eq!(cfg.taskbar_monitor, 1);
    }

    #[test]
    fn reassert_zorder_does_not_panic_while_floating() {
        let mut bar = TaskbarWidget::new_for_monitor(null_mut(), false, 0, None, false).unwrap();
        {
            let mut st = unsafe { (*bar.state).borrow_mut() };
            st.floating.center = Some((100, 100));
            st.floating.show_over_fullscreen = true;
        }
        // Previously panicked with RefCell BorrowMutError because `if let` kept the
        // temporary `Ref<BarState>` alive across the inner `borrow_mut()`.
        bar.reassert_zorder();
    }
}
