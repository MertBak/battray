use super::*;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForMonitor, MDT_EFFECTIVE_DPI, MDT_RAW_DPI, MONITOR_DPI_TYPE,
};

pub(super) fn monitor_dpi(monitor: HMONITOR, kind: MONITOR_DPI_TYPE) -> Option<(u32, u32)> {
    let (mut x, mut y) = (0, 0);
    if monitor.is_null()
        || unsafe { GetDpiForMonitor(monitor, kind, &mut x, &mut y) } != 0
        || x == 0
        || y == 0
    {
        return None;
    }
    Some((x, y))
}

// Windows DPI controls layout pixels. Raw DPI converts those pixels to a
// physical length. Only adjust the widget scale, leaving shell coordinates,
// taskbar offsets and the shared widget protocol in the monitor's own DPI.
fn physical_scale(scale: f32, primary_dpi: u32, primary_ppi: f32, dpi: u32, ppi: f32) -> f32 {
    let factor = (primary_dpi as f32 * ppi) / (dpi as f32 * primary_ppi);
    (scale * factor).clamp(TaskbarScale::Small.factor(), TaskbarScale::Large.factor())
}

#[test]
fn physical_scale_matches_display_density_within_the_widget_size_limits() {
    let matched = physical_scale(1.0, 120, 109.5, 96, 81.0);
    assert!((matched - 0.925).abs() < 0.001);
    assert_eq!((70.0 * matched).round(), 65.0);
    assert_eq!(physical_scale(1.0, 120, 125.0, 96, 100.0), 1.0);
    assert_eq!(
        physical_scale(1.0, 96, 100.0, 96, 50.0),
        TaskbarScale::Small.factor()
    );
    assert_eq!(
        physical_scale(1.0, 96, 100.0, 96, 200.0),
        TaskbarScale::Large.factor()
    );
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum DockEdge {
    Bottom,
    Top,
    Right,
    Left,
}

impl DockEdge {
    pub(super) fn is_vertical(self) -> bool {
        matches!(self, DockEdge::Left | DockEdge::Right)
    }
}

#[derive(Clone, Copy)]
pub(super) struct TaskbarAnchor {
    pub(super) hwnd: HWND,
    pub(super) tray_hwnd: HWND,
    pub(super) monitor: HMONITOR,
    pub(super) tb_rc: RECT,
    pub(super) tray_rc: RECT,
    pub(super) left_rc: RECT,
    pub(super) interior_islands: Option<(i32, i32)>,
    pub(super) dpi: u32,
    pub(super) is_explorer: bool,
    pub(super) has_backdrop: bool,
    pub(super) dock_edge: DockEdge,
}

impl TaskbarAnchor {
    pub(super) fn has_island_band(&self) -> bool {
        !self.is_explorer
            && ((self.tray_rc.right > self.tray_rc.left && self.tray_rc.bottom > self.tray_rc.top)
                || (self.left_rc.right > self.left_rc.left
                    && self.left_rc.bottom > self.left_rc.top))
    }
}

static MONITOR_NAME_CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<isize, String>>> =
    std::sync::OnceLock::new();

pub(crate) fn invalidate_monitor_name_cache() {
    if let Some(lock) = MONITOR_NAME_CACHE.get()
        && let Ok(mut map) = lock.lock()
    {
        map.clear();
    }
}

fn cached_monitor_name(monitor: HMONITOR) -> String {
    let key = monitor as isize;
    let lock = MONITOR_NAME_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if let Ok(map) = lock.lock()
        && let Some(name) = map.get(&key)
    {
        return name.clone();
    }
    let name = super::widgets_protocol::monitor_name(monitor);
    if !name.is_empty()
        && let Ok(mut map) = lock.lock()
    {
        map.insert(key, name.clone());
    }
    name
}

pub(super) struct AnchorSnapshot {
    monitors: Vec<TaskbarAnchor>,
    rustyfiles: Vec<TaskbarAnchor>,
    hidden_monitors: HashSet<isize>,
    explorer: Vec<TaskbarAnchor>,
    monitor_names: HashMap<isize, String>,
}

impl AnchorSnapshot {
    pub(super) fn capture() -> Self {
        let monitors = enumerate_monitor_fallback_anchors();
        let (rustyfiles, hidden_monitors) = enumerate_rustyfiles_taskbars();
        let explorer = enumerate_taskbars();
        let mut monitor_names = HashMap::new();
        for anchor in &explorer {
            if !anchor.monitor.is_null() {
                monitor_names
                    .entry(anchor.monitor as isize)
                    .or_insert_with(|| cached_monitor_name(anchor.monitor));
            }
        }
        Self {
            monitors,
            rustyfiles,
            hidden_monitors,
            explorer,
            monitor_names,
        }
    }

    pub(super) fn monitor_name(&self, monitor: HMONITOR) -> Option<&str> {
        self.monitor_names
            .get(&(monitor as isize))
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    pub(super) fn for_monitor(&self, monitor_idx: u8, exact: bool) -> Option<TaskbarAnchor> {
        let fallback = *self
            .monitors
            .get(monitor_idx as usize)
            .or_else(|| if exact { None } else { self.monitors.first() })?;
        let monitor = fallback.monitor;
        let on_monitor = |anchor: &TaskbarAnchor| unsafe {
            MonitorFromWindow(anchor.hwnd, MONITOR_DEFAULTTONEAREST) == monitor
        };
        if let Some(anchor) = self.rustyfiles.iter().copied().find(on_monitor) {
            return Some(anchor);
        }
        if self.hidden_monitors.contains(&(monitor as isize)) {
            return None;
        }
        self.explorer
            .iter()
            .copied()
            .find(on_monitor)
            .or(Some(fallback))
    }

    pub(super) fn monitor_count(&self) -> usize {
        self.monitors.len().max(1)
    }

    pub(super) fn monitor_index(&self, monitor: HMONITOR) -> Option<u8> {
        self.monitors
            .iter()
            .position(|m| m.monitor == monitor)
            .map(|i| i as u8)
    }

    pub(super) fn match_primary_size(&self, target: TaskbarAnchor, scale: f32) -> f32 {
        let Some(primary) = self.for_monitor(0, true) else {
            return scale;
        };
        if primary.monitor == target.monitor {
            return scale;
        }
        // Average the two axes to reduce rounding error in the reported density.
        let density =
            |monitor| monitor_dpi(monitor, MDT_RAW_DPI).map(|(x, y)| (x as f32 + y as f32) / 2.0);
        match (density(primary.monitor), density(target.monitor)) {
            (Some(reference), Some(current)) => {
                physical_scale(scale, primary.dpi, reference, target.dpi, current)
            }
            _ => scale,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct RustyDockWin {
    pub(super) hwnd: HWND,
    pub(super) glass: RECT,
    pub(super) is_backdrop: bool,
    pub(super) edge: DockEdge,
}

impl TaskbarAnchor {
    pub(super) fn axis_span(&self, monitor_idx: u8, scale: impl Fn(i32) -> i32) -> (i32, i32) {
        let vertical = self.dock_edge.is_vertical();
        let axis = |r: RECT| {
            if vertical {
                (r.top, r.bottom)
            } else {
                (r.left, r.right)
            }
        };
        // Missing islands use an empty RECT. Zero itself is a valid desktop coordinate.
        let present = |r: RECT| r.right > r.left && r.bottom > r.top;
        let (lo, hi) = axis(self.tb_rc);
        let leading = axis(self.left_rc).1;
        let trailing = axis(self.tray_rc).0;
        let start = if present(self.left_rc) && leading > lo && leading < hi - scale(60) {
            leading
        } else {
            lo
        };
        let end = if present(self.tray_rc) && trailing > lo + scale(60) && trailing < hi {
            trailing - scale(8)
        } else if !vertical && self.is_explorer && monitor_idx == 0 {
            hi - scale(180)
        } else {
            hi - scale(8)
        };
        (start + scale(8), end)
    }
}

pub(super) fn single_island_span(
    band_start: i32,
    band_end: i32,
    before_end: i32,
    after_start: i32,
    min_extent: i32,
    position: TaskbarPosition,
) -> (i32, i32) {
    let before_fits = before_end - band_start >= min_extent;
    let after_fits = band_end - after_start >= min_extent;
    match (before_fits, after_fits, position) {
        (true, false, _) | (true, true, TaskbarPosition::Right) => (band_start, before_end),
        (false, true, _) | (true, true, TaskbarPosition::Left) => (after_start, band_end),
        (false, false, _) if before_end <= band_start && after_start >= band_end => {
            (band_start, band_end)
        }
        (false, false, _) => (band_start, before_end),
    }
}

pub(super) fn span_around_islands(
    start: i32,
    end: i32,
    islands: Option<(i32, i32)>,
    padding: i32,
    first_chip: i32,
    position: TaskbarPosition,
) -> (i32, i32) {
    let Some((leading, trailing)) = islands else {
        return (start, end);
    };
    let before = (start, end.min(leading - padding));
    let after = (start.max(trailing + padding), end);
    let (preferred, fallback) = if position == TaskbarPosition::Right {
        (after, before)
    } else {
        (before, after)
    };
    if preferred.1 - preferred.0 >= first_chip {
        preferred
    } else if fallback.1 - fallback.0 >= first_chip {
        fallback
    } else {
        (start, start)
    }
}

fn interior_island_range(
    items: &[RustyDockWin],
    leading: Option<RustyDockWin>,
    trailing: Option<RustyDockWin>,
    min_width: i32,
    min_height: i32,
    vertical: bool,
) -> Option<(i32, i32)> {
    items
        .iter()
        .filter(|item| {
            !item.is_backdrop
                && leading.is_none_or(|outer| outer.hwnd != item.hwnd)
                && trailing.is_none_or(|outer| outer.hwnd != item.hwnd)
                && item.glass.right - item.glass.left >= min_width
                && item.glass.bottom - item.glass.top >= min_height
        })
        .map(|item| {
            if vertical {
                (item.glass.top, item.glass.bottom)
            } else {
                (item.glass.left, item.glass.right)
            }
        })
        .reduce(|(low, high), (start, end)| (low.min(start), high.max(end)))
}

pub(super) fn fit_chip_extent(
    available: i32,
    padding: i32,
    gap: i32,
    sizes: impl IntoIterator<Item = i32>,
) -> (i32, usize) {
    let mut extent = padding * 2;
    let mut count = 0;
    for size in sizes {
        let next = extent + size + if count == 0 { 0 } else { gap };
        if next > available {
            break;
        }
        extent = next;
        count += 1;
    }
    (if count == 0 { 0 } else { extent }, count)
}

pub(super) fn apply_axis_offset(base: i32, offset_scaled: i32, min_pos: i32, max_pos: i32) -> i32 {
    if max_pos <= min_pos {
        return min_pos;
    }
    base.saturating_add(offset_scaled).clamp(min_pos, max_pos)
}

pub(super) fn build_rustyfiles_anchor(
    mon: RECT,
    work: RECT,
    dpi: u32,
    items: &[RustyDockWin],
) -> Option<TaskbarAnchor> {
    if items.is_empty() {
        return None;
    }
    let scale = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
    let mon_w = (mon.right - mon.left).max(1);

    let dominant_edge = if let Some(bd) = items.iter().find(|w| w.is_backdrop) {
        bd.edge
    } else if let Some(wide) = items
        .iter()
        .find(|w| !w.edge.is_vertical() && (w.glass.right - w.glass.left) >= (mon_w * 40) / 100)
    {
        wide.edge
    } else {
        [
            DockEdge::Bottom,
            DockEdge::Top,
            DockEdge::Right,
            DockEdge::Left,
        ]
        .into_iter()
        .max_by_key(|&e| {
            let cnt = items
                .iter()
                .filter(|w| !w.is_backdrop && w.edge == e)
                .count();
            let prio = match e {
                DockEdge::Bottom => 3,
                DockEdge::Top => 2,
                DockEdge::Right => 1,
                DockEdge::Left => 0,
            };
            (cnt, prio)
        })
        .unwrap_or(DockEdge::Bottom)
    };

    let edge_items: Vec<RustyDockWin> = items
        .iter()
        .copied()
        .filter(|w| w.edge == dominant_edge)
        .collect();
    if edge_items.is_empty() {
        return None;
    }
    let backdrop = edge_items.iter().copied().find(|w| w.is_backdrop);

    if dominant_edge.is_vertical() {
        let bottom_island = edge_items
            .iter()
            .copied()
            .filter(|w| !w.is_backdrop && w.glass.bottom >= mon.top + scale(100))
            .max_by_key(|w| w.glass.bottom);
        let top_island = edge_items
            .iter()
            .copied()
            .filter(|w| !w.is_backdrop && w.glass.top <= mon.bottom - scale(100))
            .min_by_key(|w| w.glass.top);
        let any_island = edge_items.iter().copied().find(|w| !w.is_backdrop);

        let col_rect = any_island.or(backdrop).map(|w| w.glass)?;
        let tb_rc = RECT {
            left: col_rect.left,
            top: mon.top,
            right: col_rect.right,
            bottom: mon.bottom,
        };
        let ref_hwnd = bottom_island
            .or(top_island)
            .or(any_island)
            .or(backdrop)
            .map(|w| w.hwnd)
            .unwrap_or(null_mut());
        let monitor = unsafe { MonitorFromRect(&tb_rc, MONITOR_DEFAULTTONEAREST) };
        return Some(TaskbarAnchor {
            hwnd: ref_hwnd,
            tray_hwnd: null_mut(),
            monitor,
            tb_rc,
            tray_rc: bottom_island
                .map(|w| w.glass)
                .unwrap_or(unsafe { zeroed() }),
            left_rc: top_island.map(|w| w.glass).unwrap_or(unsafe { zeroed() }),
            interior_islands: interior_island_range(
                &edge_items,
                top_island,
                bottom_island,
                scale(18),
                scale(24),
                true,
            ),
            dpi,
            is_explorer: false,
            has_backdrop: backdrop.is_some(),
            dock_edge: dominant_edge,
        });
    }

    let right_island = edge_items
        .iter()
        .copied()
        .filter(|w| {
            let gw = w.glass.right - w.glass.left;
            let gh = w.glass.bottom - w.glass.top;
            !w.is_backdrop
                && gw >= scale(24)
                && gh >= scale(18)
                && w.glass.right >= mon.right - scale(80)
                && gw < (mon_w * 60) / 100
        })
        .max_by_key(|w| w.glass.right);
    let left_island = edge_items
        .iter()
        .copied()
        .filter(|w| {
            let gw = w.glass.right - w.glass.left;
            let gh = w.glass.bottom - w.glass.top;
            !w.is_backdrop
                && gw >= scale(24)
                && gh >= scale(18)
                && w.glass.left <= mon.left + scale(80)
                && gw < (mon_w * 60) / 100
        })
        .min_by_key(|w| w.glass.left);
    let any_island = edge_items
        .iter()
        .copied()
        .find(|w| !w.is_backdrop && (w.glass.right - w.glass.left) >= scale(24));

    let side_band = right_island.or(left_island).map(|w| w.glass);
    let tb_rc = if let Some(sr) = side_band {
        RECT {
            left: mon.left,
            top: sr.top,
            right: mon.right,
            bottom: sr.bottom,
        }
    } else if let Some(bd) = backdrop {
        bd.glass
    } else if dominant_edge == DockEdge::Top && work.top > mon.top && work.top < mon.bottom {
        RECT {
            left: mon.left,
            top: mon.top,
            right: mon.right,
            bottom: work.top,
        }
    } else if work.bottom < mon.bottom && work.bottom > mon.top {
        RECT {
            left: mon.left,
            top: work.bottom,
            right: mon.right,
            bottom: mon.bottom,
        }
    } else {
        let isl = any_island?;
        RECT {
            left: mon.left,
            top: isl.glass.top,
            right: mon.right,
            bottom: isl.glass.bottom,
        }
    };

    let ref_hwnd = right_island
        .or(left_island)
        .or(any_island)
        .or(backdrop)
        .map(|w| w.hwnd)
        .unwrap_or(null_mut());

    let monitor = unsafe { MonitorFromRect(&tb_rc, MONITOR_DEFAULTTONEAREST) };
    Some(TaskbarAnchor {
        hwnd: ref_hwnd,
        tray_hwnd: null_mut(),
        monitor,
        tb_rc,
        tray_rc: right_island.map(|w| w.glass).unwrap_or(unsafe { zeroed() }),
        left_rc: left_island.map(|w| w.glass).unwrap_or(unsafe { zeroed() }),
        interior_islands: interior_island_range(
            &edge_items,
            left_island,
            right_island,
            scale(24),
            scale(18),
            false,
        ),
        dpi,
        is_explorer: false,
        has_backdrop: backdrop.is_some(),
        dock_edge: dominant_edge,
    })
}

pub(super) fn is_off_monitor(glass: &RECT, monitor: &RECT) -> bool {
    glass.top >= monitor.bottom - 4
        || glass.bottom <= monitor.top + 4
        || glass.left >= monitor.right - 4
        || glass.right <= monitor.left + 4
}

pub(super) fn visible_window_rect(hwnd: HWND, win_rc: &RECT) -> RECT {
    let mut rgn_rc: RECT = unsafe { zeroed() };
    let rgn_kind = unsafe { GetWindowRgnBox(hwnd, &mut rgn_rc) };
    if rgn_kind >= 2 && (rgn_rc.right - rgn_rc.left) > 4 && (rgn_rc.bottom - rgn_rc.top) > 4 {
        RECT {
            left: win_rc.left + rgn_rc.left,
            top: win_rc.top + rgn_rc.top,
            right: win_rc.left + rgn_rc.right,
            bottom: win_rc.top + rgn_rc.bottom,
        }
    } else {
        *win_rc
    }
}

fn dock_window_lies_in_band(
    edge: DockEdge,
    glass: &RECT,
    monitor: &RECT,
    work: &RECT,
    dpi: u32,
) -> bool {
    let scale = |value: i32| ((value as f32) * (dpi as f32) / 96.0).round() as i32;
    let tolerance = scale(12);
    let fallback = scale(80);

    // The caller bounds the outer edge and checks overlap along the monitor.
    // With no reserved work area, the dock can still be visible or auto-hidden.
    match edge {
        DockEdge::Bottom => {
            let inner = if work.bottom < monitor.bottom {
                work.bottom
            } else {
                monitor.bottom - fallback
            };
            glass.bottom > inner - tolerance
        }
        DockEdge::Top => {
            let inner = if work.top > monitor.top {
                work.top
            } else {
                monitor.top + fallback
            };
            glass.top < inner + tolerance
        }
        DockEdge::Right => {
            let inner = if work.right < monitor.right {
                work.right
            } else {
                monitor.right - fallback
            };
            glass.right > inner - tolerance
        }
        DockEdge::Left => {
            let inner = if work.left > monitor.left {
                work.left
            } else {
                monitor.left + fallback
            };
            glass.left < inner + tolerance
        }
    }
}

pub(super) fn rustyfiles_dock_edge(
    monitor: &RECT,
    work: &RECT,
    glass: &RECT,
    dpi: u32,
    dock_frame: bool,
) -> Option<DockEdge> {
    if !dock_frame {
        return None;
    }
    let scale = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;
    let glass_h = glass.bottom - glass.top;
    let glass_w = glass.right - glass.left;
    let overlaps_x = glass.left.max(monitor.left) < glass.right.min(monitor.right);
    let overlaps_y = glass.top.max(monitor.top) < glass.bottom.min(monitor.bottom);
    let overshoot = scale(180);
    let is_bottom = overlaps_x
        && dock_window_lies_in_band(DockEdge::Bottom, glass, monitor, work, dpi)
        && glass_w >= scale(24)
        && glass_h >= scale(18)
        && glass_h <= scale(180)
        && (glass.bottom <= monitor.bottom + scale(12) || glass.top >= monitor.bottom - 4)
        && (monitor.bottom - scale(220)..=monitor.bottom + overshoot).contains(&glass.top);
    let is_top = overlaps_x
        && dock_window_lies_in_band(DockEdge::Top, glass, monitor, work, dpi)
        && glass_w >= scale(24)
        && glass_h >= scale(18)
        && glass_h <= scale(180)
        && (glass.top >= monitor.top - scale(12) || glass.bottom <= monitor.top + 4)
        && (monitor.top - overshoot..=monitor.top + scale(220)).contains(&glass.bottom);
    let is_right = overlaps_y
        && dock_window_lies_in_band(DockEdge::Right, glass, monitor, work, dpi)
        && glass_w >= scale(24)
        && glass_w <= scale(180)
        && glass_h >= scale(24)
        && (glass.right <= monitor.right + scale(12) || glass.left >= monitor.right - 4)
        && (monitor.right - scale(220)..=monitor.right + overshoot).contains(&glass.left)
        && (glass_h > glass_w
            || (glass.bottom < monitor.bottom - scale(180)
                && glass.top > monitor.top + scale(180)));
    let is_left = overlaps_y
        && dock_window_lies_in_band(DockEdge::Left, glass, monitor, work, dpi)
        && glass_w >= scale(24)
        && glass_w <= scale(180)
        && glass_h >= scale(24)
        && (glass.left >= monitor.left - scale(12) || glass.right <= monitor.left + 4)
        && (monitor.left - overshoot..=monitor.left + scale(220)).contains(&glass.right)
        && (glass_h > glass_w
            || (glass.bottom < monitor.bottom - scale(180)
                && glass.top > monitor.top + scale(180)));

    if is_bottom && !is_right && !is_left {
        Some(DockEdge::Bottom)
    } else if is_top && !is_right && !is_left {
        Some(DockEdge::Top)
    } else if is_right && (glass_h >= glass_w || (!is_bottom && !is_top)) {
        Some(DockEdge::Right)
    } else if is_left && (glass_h >= glass_w || (!is_bottom && !is_top)) {
        Some(DockEdge::Left)
    } else if is_bottom {
        Some(DockEdge::Bottom)
    } else if is_top {
        Some(DockEdge::Top)
    } else {
        None
    }
}

fn enumerate_rustyfiles_taskbars() -> (Vec<TaskbarAnchor>, HashSet<isize>) {
    struct MonBucket {
        is_primary: bool,
        mon: RECT,
        work: RECT,
        dpi: u32,
        items: Vec<RustyDockWin>,
    }
    struct Collect {
        buckets: HashMap<isize, MonBucket>,
        pid_cache: HashMap<u32, bool>,
        hidden_monitors: HashSet<isize>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
        let state = unsafe { &mut *(lparam as *mut Collect) };
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if (ex & (WS_EX_TOPMOST | WS_EX_TOOLWINDOW)) != (WS_EX_TOPMOST | WS_EX_TOOLWINDOW) {
            return 1;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == 0 {
            return 1;
        }
        let is_rf = *state
            .pid_cache
            .entry(pid)
            .or_insert_with(|| window_exe_name(hwnd).as_deref() == Some("rustyfiles.exe"));
        if !is_rf {
            return 1;
        }
        let mut cloaked = 0u32;
        if unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32) as *mut _,
                size_of::<u32>() as u32,
            )
        } == 0
            && cloaked != 0
        {
            return 1;
        }
        let mut cls_buf = [0u16; 64];
        let clen = unsafe { GetClassNameW(hwnd, cls_buf.as_mut_ptr(), cls_buf.len() as i32) };
        let cls = if clen > 0 {
            String::from_utf16_lossy(&cls_buf[..clen as usize])
        } else {
            String::new()
        };
        let is_backdrop = matches!(
            cls.as_str(),
            "rustyfiles.DockBackdropGlass" | "rustyfiles.DockBackdropLayered"
        );
        // The host gives every island a custom hit region and turns off DWM's
        // non-client rendering. Ordinary GPUI windows share its window class.
        if !is_backdrop {
            let mut region: RECT = unsafe { zeroed() };
            let mut nc_enabled = 1u32;
            let has_island_frame = (ex & WS_EX_NOACTIVATE) != 0
                && unsafe { GetWindow(hwnd, GW_OWNER) }.is_null()
                && unsafe { GetWindowRgnBox(hwnd, &mut region) } > 1
                && unsafe {
                    DwmGetWindowAttribute(
                        hwnd,
                        DWMWA_NCRENDERING_ENABLED as u32,
                        (&mut nc_enabled as *mut u32).cast(),
                        size_of::<u32>() as u32,
                    )
                } == 0
                && nc_enabled == 0;
            if !has_island_frame
                || matches!(
                    cls.as_str(),
                    "rustyfiles.DockGap"
                        | "rustyfiles.DockCorner"
                        | "Shell_TrayWnd"
                        | "Shell_SecondaryTrayWnd"
                )
            {
                return 1;
            }
        }
        let mut win_rc: RECT = unsafe { zeroed() };
        if unsafe { GetWindowRect(hwnd, &mut win_rc) } == 0 {
            return 1;
        }
        let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut mi: MONITORINFO = unsafe { zeroed() };
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut mi) } == 0 {
            return 1;
        }
        let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
        let glass = visible_window_rect(hwnd, &win_rc);
        let glass_h = glass.bottom - glass.top;
        let glass_w = glass.right - glass.left;
        // rustyfiles' island retains the invisible resize frame. Its flyouts
        // explicitly remove that frame, despite sharing the same window styles.
        let mut client: RECT = unsafe { zeroed() };
        let mut origin: POINT = unsafe { zeroed() };
        let dock_frame = is_backdrop
            || (unsafe {
                GetClientRect(hwnd, &mut client) != 0 && ClientToScreen(hwnd, &mut origin) != 0
            } && (origin.x != win_rc.left
                || origin.y != win_rc.top
                || origin.x + client.right != win_rc.right
                || origin.y + client.bottom != win_rc.bottom));
        let edge = rustyfiles_dock_edge(&mi.rcMonitor, &mi.rcWork, &glass, dpi, dock_frame);
        let hidden = unsafe { IsWindowVisible(hwnd) } == 0 || is_off_monitor(&glass, &mi.rcMonitor);
        if hidden {
            // Hidden rustyfiles flyouts can share the dock islands' Win32 styles.
            // A hidden backdrop alone should not suppress Explorer fallback.
            if !is_backdrop && edge.is_some() {
                state.hidden_monitors.insert(hmon as isize);
            }
            return 1;
        }
        let Some(edge) = edge else {
            return 1;
        };
        let mon_w = (mi.rcMonitor.right - mi.rcMonitor.left).max(1);
        let mon_h = (mi.rcMonitor.bottom - mi.rcMonitor.top).max(1);
        let is_backdrop = is_backdrop
            || (!edge.is_vertical() && glass_w >= (mon_w * 85) / 100)
            || (edge.is_vertical() && glass_h >= (mon_h * 75) / 100);

        let entry = state.buckets.entry(hmon as isize).or_insert(MonBucket {
            is_primary: (mi.dwFlags & 1) != 0,
            mon: mi.rcMonitor,
            work: mi.rcWork,
            dpi,
            items: Vec::new(),
        });
        entry.items.push(RustyDockWin {
            hwnd,
            glass,
            is_backdrop,
            edge,
        });
        1
    }

    let mut collect = Collect {
        buckets: HashMap::new(),
        pid_cache: HashMap::new(),
        hidden_monitors: HashSet::new(),
    };
    unsafe {
        EnumWindows(Some(enum_cb), &mut collect as *mut _ as LPARAM);
    }

    let mut buckets: Vec<MonBucket> = collect.buckets.into_values().collect();
    buckets.sort_by_key(|b| (!b.is_primary, b.mon.left, b.mon.top));
    let anchors = buckets
        .into_iter()
        .filter_map(|b| build_rustyfiles_anchor(b.mon, b.work, b.dpi, &b.items))
        .collect();
    (anchors, collect.hidden_monitors)
}

fn find_taskbar_anchor() -> Option<(HWND, HWND, RECT, RECT, u32)> {
    unsafe {
        let cls = to_wide("Shell_TrayWnd");
        let mut prev: HWND = null_mut();
        loop {
            let tb = FindWindowExW(null_mut(), prev, cls.as_ptr(), null());
            if tb.is_null() {
                return None;
            }
            prev = tb;
            if !is_explorer_window(tb) || IsWindowVisible(tb) == 0 {
                continue;
            }
            let mut tb_rc: RECT = zeroed();
            if GetWindowRect(tb, &mut tb_rc) == 0 {
                continue;
            }
            if (tb_rc.right - tb_rc.left) <= 0 || (tb_rc.bottom - tb_rc.top) <= 0 {
                continue;
            }
            let tray = FindWindowExW(tb, null_mut(), to_wide("TrayNotifyWnd").as_ptr(), null());
            let mut tray_rc: RECT = zeroed();
            if !tray.is_null() {
                GetWindowRect(tray, &mut tray_rc);
            }
            let dpi = GetDpiForWindow(tb).max(96);
            return Some((tb, tray, tb_rc, tray_rc, dpi));
        }
    }
}

fn enumerate_taskbars() -> Vec<TaskbarAnchor> {
    let mut out = Vec::new();
    if let Some((hwnd, tray_hwnd, tb_rc, tray_rc, dpi)) = find_taskbar_anchor() {
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        out.push(TaskbarAnchor {
            hwnd,
            tray_hwnd,
            monitor,
            tb_rc,
            tray_rc,
            left_rc: unsafe { zeroed() },
            interior_islands: None,
            dpi,
            is_explorer: true,
            has_backdrop: true,
            dock_edge: explorer_edge(hwnd, &tb_rc),
        });
    }
    unsafe {
        let sec_cls = to_wide("Shell_SecondaryTrayWnd");
        let mut prev: HWND = null_mut();
        let mut secondaries = Vec::new();
        loop {
            let h = FindWindowExW(null_mut(), prev, sec_cls.as_ptr(), null());
            if h.is_null() {
                break;
            }
            prev = h;
            if !is_explorer_window(h) || IsWindowVisible(h) == 0 {
                continue;
            }
            let mut rc: RECT = zeroed();
            if GetWindowRect(h, &mut rc) != 0
                && (rc.right - rc.left) > 0
                && (rc.bottom - rc.top) > 0
            {
                let dpi = GetDpiForWindow(h).max(96);
                let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
                secondaries.push(TaskbarAnchor {
                    hwnd: h,
                    tray_hwnd: null_mut(),
                    monitor,
                    tb_rc: rc,
                    tray_rc: zeroed::<RECT>(),
                    left_rc: zeroed::<RECT>(),
                    interior_islands: None,
                    dpi,
                    is_explorer: true,
                    has_backdrop: true,
                    dock_edge: explorer_edge(h, &rc),
                });
            }
        }
        secondaries.sort_by_key(|a| a.tb_rc.left);
        out.extend(secondaries);
    }
    out
}

fn enumerate_monitor_fallback_anchors() -> Vec<TaskbarAnchor> {
    unsafe extern "system" fn mon_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> i32 {
        let out = unsafe { &mut *(lparam as *mut Vec<(bool, HMONITOR, RECT, RECT)>) };
        let mut mi: MONITORINFO = unsafe { zeroed() };
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
            let is_primary = (mi.dwFlags & 1) != 0;
            out.push((is_primary, hmon, mi.rcMonitor, mi.rcWork));
        }
        1
    }

    let mut raw: Vec<(bool, HMONITOR, RECT, RECT)> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(mon_cb),
            &mut raw as *mut _ as LPARAM,
        );
    }
    raw.sort_by_key(|(is_primary, _, mon, _)| (!*is_primary, mon.left, mon.top));

    raw.into_iter()
        .map(|(_, monitor, mon, wa)| {
            let dpi = monitor_dpi(monitor, MDT_EFFECTIVE_DPI)
                .map(|(x, _)| x)
                .unwrap_or_else(|| unsafe { GetDpiForSystem() })
                .max(96);
            let band_h = ((48.0 * dpi as f32) / 96.0).round() as i32;
            let tb_rc = if wa.bottom < mon.bottom && wa.bottom > mon.top {
                RECT {
                    left: mon.left,
                    top: wa.bottom,
                    right: mon.right,
                    bottom: mon.bottom,
                }
            } else {
                RECT {
                    left: wa.left,
                    top: (wa.bottom - band_h).max(wa.top),
                    right: wa.right,
                    bottom: wa.bottom,
                }
            };
            TaskbarAnchor {
                hwnd: null_mut(),
                tray_hwnd: null_mut(),
                monitor,
                tb_rc,
                tray_rc: unsafe { zeroed() },
                left_rc: unsafe { zeroed() },
                interior_islands: None,
                dpi,
                is_explorer: false,
                has_backdrop: true,
                dock_edge: DockEdge::Bottom,
            }
        })
        .collect()
}

fn explorer_edge(hwnd: HWND, taskbar: &RECT) -> DockEdge {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info: MONITORINFO = unsafe { zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return DockEdge::Bottom;
    }
    dock_edge_for_rect(&info.rcMonitor, taskbar)
}

pub(super) fn dock_edge_for_rect(monitor: &RECT, taskbar: &RECT) -> DockEdge {
    if taskbar.right - taskbar.left < taskbar.bottom - taskbar.top {
        if (taskbar.left - monitor.left).abs() <= (monitor.right - taskbar.right).abs() {
            DockEdge::Left
        } else {
            DockEdge::Right
        }
    } else if (taskbar.top - monitor.top).abs() < (monitor.bottom - taskbar.bottom).abs() {
        DockEdge::Top
    } else {
        DockEdge::Bottom
    }
}

pub fn taskbar_monitor_count() -> usize {
    enumerate_monitor_fallback_anchors().len().max(1)
}

pub fn is_fullscreen_game_active() -> bool {
    is_fullscreen_active(null_mut(), null_mut())
}

pub(super) fn is_taskbar_hidden(tb_hwnd: HWND, tb_rc: &RECT) -> bool {
    unsafe {
        let hmon = MonitorFromWindow(tb_hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return false;
        }
        // Bottom auto-hidden taskbar slides almost completely below monitor bottom
        tb_rc.top >= mi.rcMonitor.bottom - 4
            || tb_rc.bottom <= mi.rcMonitor.top + 4
            || tb_rc.left >= mi.rcMonitor.right - 4
            || tb_rc.right <= mi.rcMonitor.left + 4
    }
}

fn window_exe_name(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if hproc.is_null() {
            return None;
        }
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(hproc);
        if !ok || len == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/'])
            .next()
            .map(|s| s.to_ascii_lowercase())
    }
}

pub(crate) fn is_shell_exe_name(exe: &str) -> bool {
    matches!(
        exe,
        "explorer.exe"
            | "shellhost.exe"
            | "shellexperiencehost.exe"
            | "startmenuexperiencehost.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "widgets.exe"
            | "textinputhost.exe"
            | "lockapp.exe"
            | "battray.exe"
            | "rustyfiles.exe"
            | "rustyfiles-shellguard.exe"
    )
}

fn is_explorer_window(hwnd: HWND) -> bool {
    window_exe_name(hwnd).as_deref() == Some("explorer.exe")
}

fn is_windows_shell_process(hwnd: HWND) -> bool {
    window_exe_name(hwnd).is_some_and(|exe| is_shell_exe_name(&exe))
}

pub(super) fn is_fullscreen_active(tb_hwnd: HWND, tb_mon: HMONITOR) -> bool {
    unsafe {
        // Only honor true exclusive D3D fullscreen / presentation mode — intentionally ignore
        // QUNS_BUSY, which Windows 11 triggers falsely when Quick Settings (Volume/Network)
        // or Notification Center shell flyouts are open.
        let mut state = 0i32;
        if SHQueryUserNotificationState(&mut state) == 0
            && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
        {
            return true;
        }

        let fg = GetForegroundWindow();
        if fg.is_null() || fg == tb_hwnd {
            return false;
        }
        let monitor = if tb_mon.is_null() && !tb_hwnd.is_null() {
            MonitorFromWindow(tb_hwnd, MONITOR_DEFAULTTONEAREST)
        } else {
            tb_mon
        };
        fullscreen_window(fg, monitor).unwrap_or(false)
    }
}

/// A game can still cover one display while another display has focus.
/// Check the frontmost app on this monitor, ignoring shell and tool windows.
/// A normal app in front of the game should bring the widget back.
pub(super) fn fullscreen_on_monitor(monitor: HMONITOR) -> bool {
    struct Search {
        monitor: HMONITOR,
        fullscreen: bool,
    }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        let search = unsafe { &mut *(data as *mut Search) };
        if let Some(fullscreen) = fullscreen_window(hwnd, search.monitor) {
            search.fullscreen = fullscreen;
            return 0;
        }
        1
    }
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.is_null() && MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) == monitor {
            // Start and other shell surfaces can temporarily reveal the taskbar for docking.
            return fullscreen_window(fg, monitor).unwrap_or(false);
        }
        let mut search = Search {
            monitor,
            fullscreen: false,
        };
        EnumWindows(Some(visit), (&mut search as *mut Search) as LPARAM);
        search.fullscreen
    }
}

// None means the window should not obscure the app below it in a fullscreen check.
fn fullscreen_window(fg: HWND, target: HMONITOR) -> Option<bool> {
    unsafe {
        if IsWindowVisible(fg) == 0
            || windows_sys::Win32::UI::WindowsAndMessaging::IsIconic(fg) != 0
        {
            return None;
        }
        let ex_style = GetWindowLongW(fg, GWL_EXSTYLE) as u32;
        if (ex_style & (WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)) != 0 {
            return None;
        }
        let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if !target.is_null() && fg_mon != target {
            return None;
        }

        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            fg,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32) as *mut _,
            size_of::<u32>() as u32,
        ) == 0
            && cloaked != 0
        {
            return None;
        }

        if is_windows_shell_process(fg) {
            return None;
        }

        let mut cls_buf = [0u16; 64];
        let clen = GetClassNameW(fg, cls_buf.as_mut_ptr(), cls_buf.len() as i32);
        if clen > 0 {
            let cls = String::from_utf16_lossy(&cls_buf[..clen as usize]);
            if matches!(
                cls.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
                    | "TopLevelWindowForOverflowXamlIsland"
                    | "Windows.UI.Core.CoreWindow"
                    | "Xaml_WindowedPopupClass"
                    | "ControlCenterWindow"
                    | "BatTrayPopupWndClass"
                    | "BatTrayTaskbarWidgetClass"
            ) {
                return None;
            }
        }

        // Normal maximized desktop windows with a caption bar are not fullscreen games/videos
        // even when the taskbar is auto-hidden or a floating dock leaves work area unreserved.
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        if windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed(fg) != 0
            && (style & windows_sys::Win32::UI::WindowsAndMessaging::WS_CAPTION)
                == windows_sys::Win32::UI::WindowsAndMessaging::WS_CAPTION
        {
            return Some(false);
        }

        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(fg_mon, &mut mi) == 0 {
            return None;
        }
        let mut fg_rc: RECT = zeroed();
        let got_bounds = DwmGetWindowAttribute(
            fg,
            windows_sys::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut fg_rc as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        ) == 0
            || GetWindowRect(fg, &mut fg_rc) != 0;
        if !got_bounds || fg_rc.right <= fg_rc.left || fg_rc.bottom <= fg_rc.top {
            return None;
        }
        Some(covers_monitor(fg_rc, mi.rcMonitor))
    }
}

fn covers_monitor(window: RECT, monitor: RECT) -> bool {
    window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_requires_coverage_of_the_whole_target_display() {
        let display = RECT {
            left: -1920,
            top: -120,
            right: 0,
            bottom: 960,
        };
        let maximized = RECT {
            bottom: 912,
            ..display
        };
        let other_display = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        assert!(covers_monitor(display, display));
        assert!(!covers_monitor(maximized, display));
        assert!(!covers_monitor(display, other_display));
    }
}
