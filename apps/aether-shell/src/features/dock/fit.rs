//! Fitting the windows of other programs to the room beside the taskbar when that room changes.

use aether_shell_rt::prelude::*;
use aether_shell_rt::window_identity::is_our_window;

/// Returns `true` when `frame` covers (virtually) the entire `mon`.
pub fn is_fullscreen_rect(frame: RECT, mon: RECT) -> bool {
    mon.right > mon.left
        && mon.bottom > mon.top
        && frame.left <= mon.left + 2
        && frame.top <= mon.top + 2
        && frame.right >= mon.right - 2
        && frame.bottom >= mon.bottom - 2
}

/// Returns `true` when a window covering `mon` is a genuine fullscreen app (game, F11 browser,
/// borderless video) rather than a normal framed maximized window (`WS_CAPTION | WS_THICKFRAME`)
/// that expanded to the full monitor while the taskbar was set to auto-hide.
pub fn is_fullscreen_window(style: u32, zoomed: bool, frame: RECT, mon: RECT) -> bool {
    if !is_fullscreen_rect(frame, mon) {
        return false;
    }
    let framed = (style & WS_CAPTION.0) == WS_CAPTION.0 && (style & WS_THICKFRAME.0) != 0;
    !(zoomed && framed)
}

/// Compute the target window rect for a maximized window on `mon` when its work area changes to `new`.
/// Uses the window's actual invisible DWM resize borders so even windows previously maximized under
/// auto-hide (`frame == mon` or `mon - 2px`) or stuck from an earlier layout refit pixel-accurately
/// to `new`. Returns `None` if `fullscreen` is true or the window already fits `new`.
pub fn refit_maximized_rect(rc: RECT, frame: RECT, old: RECT, new: RECT, mon: RECT, fullscreen: bool) -> Option<RECT> {
    if fullscreen || new.right <= new.left || new.bottom <= new.top {
        return None;
    }
    const TOL: i32 = 2;
    let misaligned = old != new
        || (frame.left - new.left).abs() > TOL
        || (frame.top - new.top).abs() > TOL
        || (frame.right - new.right).abs() > TOL
        || (frame.bottom - new.bottom).abs() > TOL
        || (new.bottom < mon.bottom && frame.bottom > new.bottom + TOL)
        || (new.top > mon.top && frame.top < new.top - TOL)
        || (new.left > mon.left && frame.left < new.left - TOL)
        || (new.right < mon.right && frame.right > new.right + TOL);
    if !misaligned {
        return None;
    }
    // Derive invisible resize borders from DWM visible frame (fallback to `old - rc` when DWM unavailable).
    let (bl, bt, br, bb) = if frame != rc {
        (
            (frame.left - rc.left).clamp(0, 16),
            (frame.top - rc.top).clamp(0, 16),
            (rc.right - frame.right).clamp(0, 16),
            (rc.bottom - frame.bottom).clamp(0, 16),
        )
    } else if old.right > old.left && old.bottom > old.top {
        (
            (old.left - rc.left).clamp(0, 16),
            (old.top - rc.top).clamp(0, 16),
            (rc.right - old.right).clamp(0, 16),
            (rc.bottom - old.bottom).clamp(0, 16),
        )
    } else {
        (0, 0, 0, 0)
    };
    let out = RECT {
        left: new.left - bl,
        top: new.top - bt,
        right: new.right + br,
        bottom: new.bottom + bb,
    };
    (out != rc).then_some(out)
}

/// Compute the target visible frame for a restored window on `mon` after work area changes from `old` to `new`.
/// - Fullscreen windows are never touched.
/// - Windows inside `old` keep snapped edges/midlines flush with `new` and stay inside `new`.
/// - When `force_clamp` is true (or `old != new`), non-fullscreen windows whose center is on `mon` and whose
///   frame overlaps the newly reserved bar strip (`mon` minus `new`) are cleanly nudged off the bar without
///   disturbing edges that have no bar.
pub fn refit_restored_frame(f: RECT, old: RECT, new: RECT, mon: RECT, force_clamp: bool) -> Option<RECT> {
    const TOL: i32 = 4;
    if new.right <= new.left || new.bottom <= new.top || is_fullscreen_rect(f, mon) {
        return None;
    }
    let old_ok = old.right > old.left && old.bottom > old.top;
    let inside_old = old_ok
        && f.left >= old.left - TOL
        && f.top >= old.top - TOL
        && f.right <= old.right + TOL
        && f.bottom <= old.bottom + TOL;
    if inside_old && old != new {
        let near = |a: i32, b: i32| (a - b).abs() <= TOL;
        let map = |v: i32, o0: i32, o1: i32, n0: i32, n1: i32| -> i32 {
            if near(v, o0) {
                n0
            } else if near(v, o1) {
                n1
            } else if near(v, (o0 + o1) / 2) {
                (n0 + n1) / 2
            } else {
                v
            }
        };
        let mut nf = RECT {
            left: map(f.left, old.left, old.right, new.left, new.right),
            top: map(f.top, old.top, old.bottom, new.top, new.bottom),
            right: map(f.right, old.left, old.right, new.left, new.right),
            bottom: map(f.bottom, old.top, old.bottom, new.top, new.bottom),
        };
        if nf.right - nf.left < 80 || nf.bottom - nf.top < 60 {
            return None;
        }
        let w = (nf.right - nf.left).min(new.right - new.left);
        let h = (nf.bottom - nf.top).min(new.bottom - new.top);
        let left = nf.left.clamp(new.left, (new.right - w).max(new.left));
        let top = nf.top.clamp(new.top, (new.bottom - h).max(new.top));
        nf = RECT { left, top, right: left + w, bottom: top + h };
        return (nf != f).then_some(nf);
    }
    if !force_clamp && old == new {
        return None;
    }
    // Check whether this window actually overlaps any edge where `new` reserves space for a taskbar/dock.
    let cx = (f.left + f.right) / 2;
    let cy = (f.top + f.bottom) / 2;
    if cx < mon.left || cx > mon.right || cy < mon.top || cy > mon.bottom {
        return None;
    }
    let mut w = f.right - f.left;
    let mut h = f.bottom - f.top;
    if w < 80 || h < 60 {
        return None;
    }
    let mut left = f.left;
    let mut top = f.top;
    let max_w = new.right - new.left;
    let max_h = new.bottom - new.top;
    let mut touched = false;
    if new.bottom < mon.bottom && f.bottom > new.bottom {
        if h > max_h {
            h = max_h;
        }
        top = (new.bottom - h).max(new.top);
        touched = true;
    }
    if new.top > mon.top && top < new.top {
        if h > max_h {
            h = max_h;
        }
        top = new.top;
        touched = true;
    }
    if new.right < mon.right && left + w > new.right {
        if w > max_w {
            w = max_w;
        }
        left = (new.right - w).max(new.left);
        touched = true;
    }
    if new.left > mon.left && left < new.left {
        if w > max_w {
            w = max_w;
        }
        left = new.left;
        touched = true;
    }
    if !touched {
        return None;
    }
    let nf = RECT { left, top, right: left + w, bottom: top + h };
    (nf != f).then_some(nf)
}

/// Snapshot of maximized and restored app windows on one specific monitor before a work-area update.
pub(crate) struct MonitorWindows {
    pub(crate) mon: RECT,
    pub(crate) zoomed: Vec<ZoomRefit>,
    pub(crate) flow: Vec<FlowFit>,
}

/// A maximized window on a monitor with its rectangle, visible frame, and Win32 style from before the work area changed.
pub(crate) struct ZoomRefit {
    pub(crate) h: HWND,
    pub(crate) rc: RECT,
    pub(crate) frame: RECT,
    pub(crate) style: u32,
}

/// Context passed to `EnumWindows` when snapshotting a specific monitor.
struct MonEnumCtx {
    hmon: HMONITOR,
    zoomed: Vec<ZoomRefit>,
    flow: Vec<FlowFit>,
}

/// Returns `true` when `h` is visible, uncloaked, not minimized, not ours, and lives on `hmon`.
unsafe fn window_on_monitor(h: HWND, hmon: HMONITOR) -> bool {
    if h.0.is_null() || is_our_window(h) || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
        return false;
    }
    let mut cloaked: u32 = 0;
    let cl = windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
        h,
        windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    );
    if cl.is_ok() && cloaked != 0 {
        return false;
    }
    MonitorFromWindow(h, MONITOR_DEFAULTTONULL) == hmon
}

/// Collects both maximized and restored app windows on a single monitor (`MonEnumCtx`).
unsafe extern "system" fn mon_windows_enum(h: HWND, lp: LPARAM) -> BOOL {
    let ctx = &mut *(lp.0 as *mut MonEnumCtx);
    if !window_on_monitor(h, ctx.hmon) {
        return BOOL(1);
    }
    let mut rc = RECT::default();
    if GetWindowRect(h, &mut rc).is_err() {
        return BOOL(1);
    }
    let frame = visible_frame(h, rc);
    let style = GetWindowLongW(h, GWL_STYLE) as u32;
    if IsZoomed(h).as_bool() {
        ctx.zoomed.push(ZoomRefit { h, rc, frame, style });
        return BOOL(1);
    }
    let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    // Include standard framed windows AND modern custom-titlebar apps (WS_THICKFRAME / WS_MINIMIZEBOX / WS_MAXIMIZEBOX).
    let app_like = style & WS_CAPTION.0 == WS_CAPTION.0
        || style & WS_THICKFRAME.0 != 0
        || (style & (WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) != 0);
    if style & WS_CHILD.0 != 0 || ex & WS_EX_TOOLWINDOW.0 != 0 || !app_like {
        return BOOL(1);
    }
    ctx.flow.push(FlowFit { h, rc, frame });
    BOOL(1)
}

/// Snapshot all visible maximized and restored app windows on monitor `mon`.
pub(crate) fn snapshot_monitor_windows(mon: RECT) -> MonitorWindows {
    let center = POINT { x: (mon.left + mon.right) / 2, y: (mon.top + mon.bottom) / 2 };
    let hmon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut ctx = MonEnumCtx { hmon, zoomed: Vec::new(), flow: Vec::new() };
    let _ = unsafe { EnumWindows(Some(mon_windows_enum), LPARAM(&mut ctx as *mut MonEnumCtx as isize)) };
    MonitorWindows { mon, zoomed: ctx.zoomed, flow: ctx.flow }
}

/// Apply work-area refit for both maximized and restored windows on `snap.mon` after the work area moved
/// from `old` to `new`. Fullscreen windows are left untouched.
pub(crate) fn apply_monitor_windows(snap: &MonitorWindows, old: RECT, new: RECT, force_clamp: bool) {
    let center = POINT { x: (snap.mon.left + snap.mon.right) / 2, y: (snap.mon.top + snap.mon.bottom) / 2 };
    let hmon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    for z in &snap.zoomed {
        if !unsafe { window_on_monitor(z.h, hmon) && IsZoomed(z.h).as_bool() } {
            continue;
        }
        let fs = is_fullscreen_window(z.style, true, z.frame, snap.mon);
        if let Some(out) = refit_maximized_rect(z.rc, z.frame, old, new, snap.mon, fs) {
            let hung = unsafe { windows::Win32::UI::WindowsAndMessaging::IsHungAppWindow(z.h) }.as_bool();
            let flags = if hung {
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS
            } else {
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED
            };
            let _ = unsafe {
                SetWindowPos(
                    z.h,
                    None,
                    out.left,
                    out.top,
                    out.right - out.left,
                    out.bottom - out.top,
                    flags,
                )
            };
            // WinUI 3 / UWP apps (e.g. Windows 11 Notepad) can reject SetWindowPos while maximized
            // and keep covering the reserved top/bottom bar until re-maximized against the new work area.
            if !hung {
                let mut after = RECT::default();
                if unsafe { GetWindowRect(z.h, &mut after) }.is_ok() {
                    let af = visible_frame(z.h, after);
                    let still_covers_bar = (new.top > snap.mon.top && af.top < new.top - 4)
                        || (new.bottom < snap.mon.bottom && af.bottom > new.bottom + 4)
                        || (new.left > snap.mon.left && af.left < new.left - 4)
                        || (new.right < snap.mon.right && af.right > new.right + 4);
                    if still_covers_bar {
                        let prev_fg = unsafe { GetForegroundWindow() };
                        let _ = unsafe { ShowWindow(z.h, SW_SHOWNOACTIVATE) };
                        let _ = unsafe { ShowWindow(z.h, SW_SHOWMAXIMIZED) };
                        if !prev_fg.0.is_null() && prev_fg != z.h && unsafe { IsWindow(Some(prev_fg)) }.as_bool() {
                            let _ = unsafe { SetForegroundWindow(prev_fg) };
                        }
                    }
                }
            }
        }
    }
    for z in &snap.flow {
        let mut cur = RECT::default();
        // Moved or resized since it was recorded: the user's placement wins.
        if unsafe { GetWindowRect(z.h, &mut cur) }.is_err() || cur != z.rc || unsafe { IsZoomed(z.h) }.as_bool() {
            continue;
        }
        let Some(nf) = refit_restored_frame(z.frame, old, new, snap.mon, force_clamp) else {
            continue;
        };
        // Window rect = new visible frame plus the same invisible borders.
        let l = nf.left - (z.frame.left - z.rc.left);
        let t = nf.top - (z.frame.top - z.rc.top);
        let r = nf.right + (z.rc.right - z.frame.right);
        let b = nf.bottom + (z.rc.bottom - z.frame.bottom);
        let _ = unsafe {
            SetWindowPos(
                z.h,
                None,
                l,
                t,
                r - l,
                b - t,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
            )
        };
    }
}

/// A restored (not maximized) app window on a monitor, recorded before the work area changes:
/// window rect and visible frame (the window rect also holds the invisible resize borders).
pub(crate) struct FlowFit {
    pub(crate) h: HWND,
    pub(crate) rc: RECT,
    pub(crate) frame: RECT,
}

/// Visible frame of `h` (DWM extended frame bounds), or `rc` when DWM cannot tell.
fn visible_frame(h: HWND, rc: RECT) -> RECT {
    let mut f = RECT::default();
    // SAFETY: f lives for the call and the size matches.
    let ok = unsafe {
        windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
            h,
            windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut f as *mut RECT as *mut std::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if ok && f.right > f.left && f.bottom > f.top {
        f
    } else {
        rc
    }
}

#[cfg(test)]
mod theme_switch_refit_tests {
    use super::{refit_maximized_rect, refit_restored_frame};
    use windows::Win32::Foundation::RECT;

    #[test]
    fn repeated_theme_switches_preserve_restored_window_position() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let dock_work = RECT { left: 0, top: 0, right: 1920, bottom: 1004 };
        let split_work = RECT { left: 0, top: 48, right: 1920, bottom: 1004 };
        let classic_work = RECT { left: 0, top: 0, right: 1920, bottom: 1024 };
        // Centered restored window whose top/bottom do NOT touch any bar edge (and near monitor midline).
        let win = RECT { left: 460, top: 180, right: 1460, bottom: 860 };

        // Color-only theme switch (same work area) must never move the window.
        assert_eq!(refit_restored_frame(win, dock_work, dock_work, mon, true), None);
        // Repeated switches Dock -> Split -> Classic -> Dock must never move a non-overlapping window.
        assert_eq!(refit_restored_frame(win, dock_work, split_work, mon, true), None);
        assert_eq!(refit_restored_frame(win, split_work, classic_work, mon, true), None);
        assert_eq!(refit_restored_frame(win, classic_work, dock_work, mon, true), None);
    }

    #[test]
    fn repeated_theme_switches_refit_maximized_window_cleanly() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let dock_work = RECT { left: 0, top: 0, right: 1920, bottom: 1004 };
        let split_work = RECT { left: 0, top: 48, right: 1920, bottom: 1004 };
        let rc = RECT { left: -8, top: -8, right: 1928, bottom: 1012 };
        let frame = dock_work;

        let to_split = refit_maximized_rect(rc, frame, dock_work, split_work, mon, false).unwrap();
        assert_eq!(to_split, RECT { left: -8, top: 40, right: 1928, bottom: 1012 });
        let back_dock = refit_maximized_rect(to_split, split_work, split_work, dock_work, mon, false).unwrap();
        assert_eq!(back_dock, rc);
    }
}
