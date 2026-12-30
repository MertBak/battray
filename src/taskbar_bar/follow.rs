//! Follow Explorer's notification area and sliding RustyFiles islands between anchor ticks.

use super::*;

use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, OBJID_WINDOW,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

/// The dock island the widget was last placed against, and where that island was.
#[derive(Clone, Copy)]
pub(super) struct DockFollow {
    pub(super) hwnd: HWND,
    pub(super) monitor: HMONITOR,
    pub(super) glass: RECT,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FollowStep {
    Stay,
    MoveBy(i32, i32),
    ShowAt(i32, i32),
    Hide,
    Reanchor,
}

impl DockFollow {
    /// `build_rustyfiles_anchor` picks `hwnd` from the trailing island first, then the leading one.
    pub(super) fn for_anchor(anchor: &TaskbarAnchor) -> Option<Self> {
        if anchor.is_explorer || anchor.hwnd.is_null() {
            return None;
        }
        [anchor.tray_rc, anchor.left_rc]
            .into_iter()
            .find(|rc| rc.right > rc.left && rc.bottom > rc.top)
            .map(|glass| Self {
                hwnd: anchor.hwnd,
                monitor: anchor.monitor,
                glass,
            })
    }

    /// Current island rectangle, or `None` while the island is hidden or slid off its monitor.
    pub(super) fn shown_glass(&self) -> Option<RECT> {
        unsafe {
            if IsWindowVisible(self.hwnd) == 0 {
                return None;
            }
            let mut win_rc: RECT = zeroed();
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            let monitor = if self.monitor.is_null() {
                MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST)
            } else {
                self.monitor
            };
            if GetWindowRect(self.hwnd, &mut win_rc) == 0 || GetMonitorInfoW(monitor, &mut mi) == 0
            {
                return None;
            }
            let glass = visible_window_rect(self.hwnd, &win_rc);
            (!is_off_monitor(&glass, &mi.rcMonitor)).then_some(glass)
        }
    }
}

pub(super) fn follow_step(prev: RECT, now: Option<RECT>, bar_visible: bool) -> FollowStep {
    match (now, bar_visible) {
        (None, false) => FollowStep::Stay,
        (None, true) => FollowStep::Hide,
        (Some(now), bar_visible) => {
            let size = |r: RECT| (r.right - r.left, r.bottom - r.top);
            let delta = (now.left - prev.left, now.top - prev.top);
            if size(now) != size(prev) {
                FollowStep::Reanchor
            } else if !bar_visible {
                FollowStep::ShowAt(delta.0, delta.1)
            } else if delta == (0, 0) {
                FollowStep::Stay
            } else {
                FollowStep::MoveBy(delta.0, delta.1)
            }
        }
    }
}

// Explorer has one TrayNotifyWnd. Out-of-context events run on the installing
// UI thread. Keep the callback independent of the host's mutable app state.
#[derive(Clone, Copy)]
struct TrayWatch {
    hook: HWINEVENTHOOK,
    owner: HWND,
    tray: HWND,
    origin: (i32, i32),
}

thread_local! {
    static TRAY_WATCH: std::cell::Cell<Option<TrayWatch>> = const { std::cell::Cell::new(None) };
}

pub(super) struct TrayHook {
    hook: HWINEVENTHOOK,
    tray: HWND,
}

impl TrayHook {
    pub(super) fn sync(slot: &mut Option<Self>, owner: HWND, anchor: Option<&TaskbarAnchor>) {
        let Some(anchor) = anchor.filter(|a| !a.tray_hwnd.is_null()) else {
            *slot = None;
            return;
        };
        let tray = anchor.tray_hwnd;
        if slot.as_ref().is_none_or(|h| h.tray != tray) {
            *slot = None;
            let thread = unsafe { GetWindowThreadProcessId(tray, null_mut()) };
            if thread == 0 {
                return;
            }
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    null_mut(),
                    Some(tray_event_proc),
                    0,
                    thread,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if hook.is_null() {
                return;
            }
            *slot = Some(Self { hook, tray });
        }
        TRAY_WATCH.set(Some(TrayWatch {
            hook: slot.as_ref().unwrap().hook,
            owner,
            tray,
            origin: (anchor.tray_rc.left, anchor.tray_rc.top),
        }));
    }
}

impl Drop for TrayHook {
    fn drop(&mut self) {
        if TRAY_WATCH
            .get()
            .is_some_and(|watch| watch.hook == self.hook)
        {
            TRAY_WATCH.set(None);
        }
        unsafe { UnhookWinEvent(self.hook) };
    }
}

unsafe extern "system" fn tray_event_proc(
    hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    let Some(watch) = TRAY_WATCH.get() else {
        return;
    };
    if watch.hook != hook || watch.tray != hwnd || object != OBJID_WINDOW || child != 0 {
        return;
    }
    let mut rect: RECT = unsafe { zeroed() };
    if unsafe { GetWindowRect(hwnd, &mut rect) } != 0
        && watch.origin != (rect.left, rect.top)
        && unsafe { PostMessageW(watch.owner, WM_APP_BAR_PROTOCOL, 0, 0) } != 0
    {
        // The pending layout reads the latest position and rearms the watch.
        TRAY_WATCH.set(None);
    }
}

static FOLLOW_OWNER: AtomicUsize = AtomicUsize::new(0);

/// WinEvent hook limited to the dock's process, so unrelated window moves cost nothing.
pub(super) struct DockHook {
    hook: HWINEVENTHOOK,
    pid: u32,
}

impl DockHook {
    pub(super) fn sync(slot: &mut Option<Self>, owner: HWND, target: Option<HWND>) {
        let mut pid = 0u32;
        if let Some(hwnd) = target {
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
            }
        }
        if slot.as_ref().map_or(0, |h| h.pid) == pid {
            return;
        }
        *slot = None;
        if pid == 0 {
            return;
        }
        FOLLOW_OWNER.store(owner as usize, Ordering::Relaxed);
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_LOCATIONCHANGE,
                null_mut(),
                Some(dock_event_proc),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if !hook.is_null() {
            *slot = Some(Self { hook, pid });
        }
    }
}

impl Drop for DockHook {
    fn drop(&mut self) {
        unsafe {
            UnhookWinEvent(self.hook);
        }
    }
}

unsafe extern "system" fn dock_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    let owner = FOLLOW_OWNER.load(Ordering::Relaxed);
    if owner != 0
        && id_object == OBJID_WINDOW
        && matches!(
            event,
            EVENT_OBJECT_SHOW | EVENT_OBJECT_HIDE | EVENT_OBJECT_LOCATIONCHANGE
        )
    {
        unsafe {
            PostMessageW(owner as HWND, WM_APP_BAR_FOLLOW, hwnd as WPARAM, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_moved_tray_queues_one_reflow_until_rearmed() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetDesktopWindow, MSG, PM_REMOVE, PeekMessageW,
        };

        // Use a stable HWND for GetWindowRect and post only to this test thread.
        let tray = unsafe { GetDesktopWindow() };
        let mut rc: RECT = unsafe { zeroed() };
        assert_ne!(unsafe { GetWindowRect(tray, &mut rc) }, 0);
        let hook = 1usize as HWINEVENTHOOK;
        let dispatch = |hwnd, child| unsafe {
            tray_event_proc(
                hook,
                EVENT_OBJECT_LOCATIONCHANGE,
                hwnd,
                OBJID_WINDOW,
                child,
                0,
                0,
            );
        };
        let queued = || unsafe {
            let mut msg: MSG = zeroed();
            PeekMessageW(
                &mut msg,
                null_mut(),
                WM_APP_BAR_PROTOCOL,
                WM_APP_BAR_PROTOCOL,
                PM_REMOVE,
            ) != 0
        };
        let watch = TrayWatch {
            hook,
            tray,
            owner: null_mut(),
            origin: (rc.left, rc.top),
        };
        TRAY_WATCH.set(Some(watch));
        dispatch(tray, 0);
        assert!(!queued());
        for shift in [-40, 40] {
            TRAY_WATCH.set(Some(TrayWatch {
                origin: (rc.left + shift, rc.top),
                ..watch
            }));
            dispatch(null_mut(), 0);
            dispatch(tray, 1);
            assert!(!queued());
            dispatch(tray, 0);
            dispatch(tray, 0);
            assert!(queued());
            assert!(!queued());
        }
    }

    fn island(top: i32) -> RECT {
        RECT {
            left: 1592,
            top,
            right: 1912,
            bottom: top + 52,
        }
    }

    #[test]
    fn visible_widget_moves_with_every_slide_frame() {
        assert_eq!(
            follow_step(island(1024), Some(island(1035)), true),
            FollowStep::MoveBy(0, 11)
        );
        assert_eq!(
            follow_step(island(1024), Some(island(1024)), true),
            FollowStep::Stay
        );
    }

    #[test]
    fn widget_appears_and_disappears_with_its_island() {
        assert_eq!(
            follow_step(island(1024), Some(island(1070)), false),
            FollowStep::ShowAt(0, 46)
        );
        assert_eq!(follow_step(island(1024), None, true), FollowStep::Hide);
        assert_eq!(follow_step(island(1024), None, false), FollowStep::Stay);
    }

    #[test]
    fn resized_island_needs_a_full_layout() {
        let mut wider = island(1024);
        wider.left -= 40;
        assert_eq!(
            follow_step(island(1024), Some(wider), true),
            FollowStep::Reanchor
        );
    }

    #[test]
    fn follows_the_island_the_anchor_was_built_from() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let win = |id: usize, left, right| RustyDockWin {
            hwnd: id as HWND,
            glass: RECT {
                left,
                top: 1024,
                right,
                bottom: 1076,
            },
            is_backdrop: false,
            edge: DockEdge::Bottom,
        };
        let (left, middle, right) = (win(1, 8, 69), win(2, 491, 1429), win(3, 1592, 1912));
        let follow = |items: &[RustyDockWin]| {
            build_rustyfiles_anchor(mon, mon, 96, items)
                .and_then(|a| DockFollow::for_anchor(&a))
                .map(|f| (f.hwnd as usize, f.glass.left))
        };
        assert_eq!(follow(&[left, middle, right]), Some((3, 1592)));
        assert_eq!(follow(&[left, middle]), Some((1, 8)));
        assert_eq!(follow(&[middle]), None);
    }
}
