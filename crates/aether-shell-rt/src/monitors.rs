//! Real multi-monitor geometry via `EnumDisplayMonitors` + `MONITORINFO.rcWork`.
//!
//! Reads `[shell] monitor` from `settings.ini`:
//! - `0` (default): Primary monitor
//! - `-1`: Active cursor monitor (`MonitorFromPoint`)
//! - `1..N`: Specific 1-based monitor index from `EnumDisplayMonitors`
//! Always degrades cleanly to primary monitor bounds if a monitor disconnects.

use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, MONITORINFOF_PRIMARY, SM_CXSCREEN, SM_CYSCREEN,
};
use windows::core::BOOL;
use aether_core::few::SortFew;
use crate::prefs::ini_int;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorBox {
    pub monitor: RECT,
    pub work: RECT,
    pub primary: bool,
}

unsafe extern "system" fn enum_mon_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    // SAFETY: `lparam` is the Vec of the caller, alive for the whole enumeration.
    let list = unsafe { &mut *(lparam.0 as *mut Vec<MonitorBox>) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
        list.push(MonitorBox {
            monitor: mi.rcMonitor,
            work: mi.rcWork,
            primary: (mi.dwFlags & MONITORINFOF_PRIMARY) != 0,
        });
    }
    BOOL(1)
}

/// Enumerate all active physical/virtual monitors via `EnumDisplayMonitors`.
pub fn enumerate_monitors() -> Vec<MonitorBox> {
    let mut list: Vec<MonitorBox> = Vec::with_capacity(4);
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_mon_cb),
            LPARAM(&mut list as *mut Vec<MonitorBox> as isize),
        );
    }
    if list.is_empty() {
        let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(640);
        let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(480);
        let r = RECT { left: 0, top: 0, right: sw, bottom: sh };
        list.push(MonitorBox { monitor: r, work: r, primary: true });
    }
    // Sort deterministically: primary first, then left-to-right, top-to-bottom.
    list.sort_few_by(|a, b| {
        b.primary
            .cmp(&a.primary)
            .then_with(|| a.monitor.left.cmp(&b.monitor.left))
            .then_with(|| a.monitor.top.cmp(&b.monitor.top))
    });
    list
}

/// Pure selection helper (testable without display hardware): pick monitor from list by preference.
pub fn select_monitor(list: &[MonitorBox], pref: i32) -> MonitorBox {
    if list.is_empty() {
        let r = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        return MonitorBox { monitor: r, work: r, primary: true };
    }
    if pref >= 1 {
        let idx = (pref as usize).saturating_sub(1);
        if let Some(&m) = list.get(idx) {
            return m;
        }
    }
    list.iter().copied().find(|m| m.primary).unwrap_or(list[0])
}

/// (the window fills its screen, and that screen is the one with the taskbar). Only then the taskbar and the notch
/// make room: a film on the second screen leaves them alone.
pub fn full_screen(win: RECT, screen: RECT, bar: RECT) -> (bool, bool) {
    let fills = win.left <= screen.left && win.top <= screen.top && win.right >= screen.right && win.bottom >= screen.bottom;
    (fills, fills && screen == bar)
}

/// Union bounding box across all monitors (for cross-monitor widget clamping).
pub fn union_rects(list: &[MonitorBox]) -> RECT {
    let Some(first) = list.first() else {
        return RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
    };
    let mut u = first.monitor;
    for m in &list[1..] {
        u.left = u.left.min(m.monitor.left);
        u.top = u.top.min(m.monitor.top);
        u.right = u.right.max(m.monitor.right);
        u.bottom = u.bottom.max(m.monitor.bottom);
    }
    u
}

/// Active target monitor `(rcMonitor, rcWork)` honoring `[shell] monitor` (`0` primary, `-1` cursor, `1..N` index).
pub fn target_monitor() -> MonitorBox {
    let pref = ini_int("shell", "monitor", 0);
    if pref == -1 {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_ok() {
            let hm = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY) };
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
                return MonitorBox {
                    monitor: mi.rcMonitor,
                    work: mi.rcWork,
                    primary: (mi.dwFlags & MONITORINFOF_PRIMARY) != 0,
                };
            }
        }
    }
    let list = enumerate_monitors();
    select_monitor(&list, pref)
}

/// Virtual desktop union across all connected monitors.
pub fn virtual_desktop_rect() -> RECT {
    union_rects(&enumerate_monitors())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_screen_on_the_other_screen_leaves_the_taskbar_alone() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let (one, two) = (r(0, 0, 1920, 1200), r(1920, 0, 4480, 1440));
        assert_eq!(full_screen(one, one, one), (true, true));
        assert_eq!(full_screen(two, two, one), (true, false));
        assert_eq!(full_screen(r(1912, -8, 4488, 1448), two, one), (true, false));
        assert_eq!(full_screen(r(0, 0, 1920, 1140), one, one), (false, false), "maximized above the taskbar");
        assert_eq!(full_screen(two, two, two), (true, true), "taskbar moved to the second screen");
    }

    #[test]
    fn multi_monitor_selection_and_union_work() {
        let m1 = MonitorBox {
            monitor: RECT { left: 0, top: 0, right: 1920, bottom: 1200 },
            work: RECT { left: 0, top: 0, right: 1920, bottom: 1128 },
            primary: true,
        };
        let m2 = MonitorBox {
            monitor: RECT { left: 1920, top: 0, right: 4480, bottom: 1440 },
            work: RECT { left: 1920, top: 0, right: 4480, bottom: 1440 },
            primary: false,
        };
        let list = [m1, m2];
        assert_eq!(select_monitor(&list, 0).monitor.right, 1920);
        assert_eq!(select_monitor(&list, 2).monitor.right, 4480);
        assert_eq!(select_monitor(&list, 99).monitor.right, 1920);
        let u = union_rects(&list);
        assert_eq!((u.left, u.top, u.right, u.bottom), (0, 0, 4480, 1440));
    }
}
