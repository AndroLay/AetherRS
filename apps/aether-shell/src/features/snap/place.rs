//! Putting windows in place: Win+arrow, the layouts of Win+Z, the next screen, all windows side by side. The rules for
//! states and rectangles are in tasks_logic.rs (w12_snap_next, w12_snap_rect).

use std::mem::size_of;
use aether_shell_rt::icons::tile_margin;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::s;
use aether_shell_rt::window_identity::is_task_window;
use crate::features::snap::places::{SNL_LEFT, SNL_MAX};
use crate::tasks_logic::{
    W12RectI, W12SK_DOWN, W12SK_LEFT, W12SK_RIGHT, W12SK_UP, W12SN_BL, W12SN_BR, W12SN_LEFT, W12SN_LEFT_THIRD,
    W12SN_MAX, W12SN_MIN, W12SN_RESTORED, W12SN_RIGHT, W12SN_RIGHT_THIRD, W12SN_TL, W12SN_TR, w12_snap_frac,
    w12_snap_next, w12_snap_rect, w12_snap_state_for_frac,
};

// The prelude doesn't export Dwm.
use super::slots::{in_area, is_iconic, is_zoomed, keep_free_rect, monitor_and_frame, snap_prune, snap_set, snap_with, takes_area};
use super::groups::{frac_matches, frac_to_rect, snap_restack_siblings};
use super::hover::snap_flyout_open;

/// LEFT/RIGHT: the work area of the window's screen, corrected for the invisible frame.
fn snap_place(w: HWND, state: i32) {
    let (work, wr, fr) = match monitor_and_frame(w) {
        Some(v) => v,
        None => return,
    };
    let wk = W12RectI {
        l: work.left,
        t: work.top,
        r: work.right,
        b: work.bottom,
    };
    let inset = W12RectI {
        l: fr.left - wr.left,
        t: fr.top - wr.top,
        r: wr.right - fr.right,
        b: wr.bottom - fr.bottom,
    };
    let rc = w12_snap_rect(wk, state, inset);
    aether_core::motion::glide_to(w, None, rc.l, rc.t, rc.r - rc.l, rc.b - rc.t, SWP_NOZORDER | SWP_NOACTIVATE);
}

/// A grid for `n` windows: columns = ceil(sqrt(n)), rows = ceil(n / columns). A last row with fewer windows is
/// divided evenly, so that there are no holes. Gives each window's part of the work area (left, top, right, bottom),
/// from the top left to the bottom right.
pub fn grid_fracs(n: usize) -> Vec<[f32; 4]> {
    if n == 0 {
        return Vec::new();
    }
    let cols = (n as f32).sqrt().ceil() as usize;
    let rows = n.div_ceil(cols);
    let mut out = Vec::with_capacity(n);
    for r in 0..rows {
        let in_row = if r + 1 == rows { n - cols * (rows - 1) } else { cols };
        let (t, b) = (r as f32 / rows as f32, (r + 1) as f32 / rows as f32);
        for c in 0..in_row {
            out.push([c as f32 / in_row as f32, t, (c + 1) as f32 / in_row as f32, b]);
        }
    }
    out
}

/// Arranges all windows (Win+Alt+T): the visible task windows on the front window's screen go side by side in a grid
/// (at most 16). The front window gets the top left cell. Cells are remembered as snap areas, so the windows count as
/// a snap group in Alt+Tab.
pub fn tile_all_windows() {
    let fg = unsafe { GetForegroundWindow() };
    let mon = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY) };
    // Window order, front to back.
    let mut wins: Vec<HWND> = Vec::new();
    let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !h.0.is_null() && wins.len() < 16 {
        let ok = unsafe { IsWindowVisible(h) }.as_bool()
            && !is_iconic(h)
            && is_task_window(h)
            // Dialogs and tools of a fixed size keep it.
            && unsafe { GetWindowLongW(h, GWL_STYLE) } as u32 & WS_THICKFRAME.0 != 0
            && unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) } == mon;
        if ok {
            wins.push(h);
        }
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
    }
    if wins.is_empty() {
        return;
    }
    let fracs = grid_fracs(wins.len());
    let gap = tile_margin().max(0) as f32;
    for (&w, f) in wins.iter().zip(fracs.iter()) {
        tile_into(w, *f, gap);
    }
    log(&format!("arrange windows: {} windows placed in a grid", wins.len()));
}

/// The work area of the screen a window is on.
pub fn work_of(w: HWND) -> Option<RECT> {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: `mi` has its size set.
    unsafe { GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool().then_some(mi.rcWork)
}

/// Puts a window into its part of the work area, with `gap` pixels around it.
pub fn tile_into(w: HWND, f: [f32; 4], gap: f32) {
    if is_zoomed(w) {
        unsafe {
            let _ = ShowWindow(w, SW_RESTORE);
        }
    }
    let Some((work, wr, fr)) = monitor_and_frame(w) else { return };
    let saved = snap_with(w, |sl| sl.state);
    keep_free_rect(w, false);
    let ww = (work.right - work.left) as f32;
    let hh = (work.bottom - work.top) as f32;
    // The visible frame we want: half a gap on inner sides, a full gap at the screen's edges.
    let half = gap / 2.0;
    let edge = |v: f32, lo: bool| if (lo && v <= 0.001) || (!lo && v >= 0.999) { gap } else { half };
    let l = work.left as f32 + ww * f[0] + edge(f[0], true);
    let t = work.top as f32 + hh * f[1] + edge(f[1], true);
    let r = work.left as f32 + ww * f[2] - edge(f[2], false);
    let b = work.top as f32 + hh * f[3] - edge(f[3], false);
    // Add the invisible frame, so that the visible one fits its cell.
    let (il, it) = (fr.left - wr.left, fr.top - wr.top);
    let (ir, ib) = (wr.right - fr.right, wr.bottom - fr.bottom);
    let x = l as i32 - il;
    let y = t as i32 - it;
    let cx = (r - l) as i32 + il + ir;
    let cy = (b - t) as i32 + it + ib;
    if (wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top) != (x, y, cx, cy) {
        aether_core::motion::glide_to(w, None, x, y, cx, cy, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    snap_set(w, saved, Some(f));
}

/// The screen next to this one (`dir < 0` = left, `dir > 0` = right), by the center of `rcWork`.
fn adjacent_monitor(cur: HMONITOR, dir: i32) -> Option<RECT> {
    struct Ctx {
        cur: HMONITOR,
        cur_rc: RECT,
        list: Vec<(HMONITOR, RECT)>,
    }
    unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut Ctx);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hm, &mut mi).as_bool() {
            if hm == ctx.cur {
                ctx.cur_rc = mi.rcWork;
            }
            ctx.list.push((hm, mi.rcWork));
        }
        BOOL(1)
    }
    let mut ctx = Ctx { cur, cur_rc: RECT::default(), list: Vec::new() };
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    if ctx.list.len() < 2 {
        return None;
    }
    let cur_cx = (ctx.cur_rc.left + ctx.cur_rc.right) / 2;
    let mut best: Option<(i32, RECT)> = None;
    for (hm, rc) in ctx.list {
        if hm == cur {
            continue;
        }
        let cx = (rc.left + rc.right) / 2;
        let dx = if dir < 0 { cur_cx - cx } else { cx - cur_cx };
        if dx > 0 && best.map_or(true, |(bd, _)| dx < bd) {
            best = Some((dx, rc));
        }
    }
    best.map(|(_, rc)| rc)
}

/// Puts the window into the same or another area of the screen beside its own. It goes there first and gets its size
/// afterwards, because its frame can be another one there (screens with different scaling).
fn to_screen(w: HWND, work: RECT, frac: [f32; 4]) {
    let before = snap_with(w, |sl| (sl.has_restore, sl.restore));
    // SAFETY: a window that is gone gives an error.
    unsafe {
        let _ = SetWindowPos(w, None, work.left, work.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    snap_to_frac(w, work, frac);
    if before.0 {
        snap_with(w, |sl| (sl.has_restore, sl.restore) = before);
    }
}

/// Win+Shift+Left / Win+Shift+Right: moves the active window to the next screen and keeps its relative size or
/// maximized state.
pub fn snap_move_monitor(dir: i32) {
    let w = unsafe { GetForegroundWindow() };
    if w.0.is_null() || !is_task_window(w) {
        return;
    }
    let hm = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) };
    let Some(dst) = adjacent_monitor(hm, dir) else { return };
    let was_max = is_zoomed(w);
    if let Some(f) = in_area(w) {
        to_screen(w, dst, f);
        return;
    }
    let Some((src, wr, _)) = monitor_and_frame(w) else { return };
    if was_max {
        unsafe {
            let _ = ShowWindow(w, SW_RESTORE);
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    let sw = (src.right - src.left).max(1) as f32;
    let sh = (src.bottom - src.top).max(1) as f32;
    let dw = (dst.right - dst.left).max(1) as f32;
    let dh = (dst.bottom - dst.top).max(1) as f32;
    let nx = dst.left + (((wr.left - src.left) as f32 / sw) * dw).round() as i32;
    let ny = dst.top + (((wr.top - src.top) as f32 / sh) * dh).round() as i32;
    let nw = ((wr.right - wr.left).min(dst.right - dst.left)).max(200);
    let nh = ((wr.bottom - wr.top).min(dst.bottom - dst.top)).max(150);
    unsafe {
        let _ = SetWindowPos(w, None, nx, ny, nw, nh, SWP_NOZORDER | SWP_NOACTIVATE);
        if was_max {
            let _ = ShowWindow(w, SW_MAXIMIZE);
        }
    }
}

/// Win+arrow (shell mode): ← → ↑ ↓ change the front window's state by the table `w12_snap_next`, and go on to the
/// next screen at the left/right edge.
pub fn snap_key(vk: i32) {
    let w = unsafe { GetForegroundWindow() };
    if w.0.is_null() || !is_task_window(w) {
        return;
    }
    let style = unsafe { GetWindowLongW(w, GWL_STYLE) as u32 };
    let resizable = (style & WS_THICKFRAME.0) != 0;
    let key = if vk == VK_LEFT.0 as i32 {
        W12SK_LEFT
    } else if vk == VK_RIGHT.0 as i32 {
        W12SK_RIGHT
    } else if vk == VK_UP.0 as i32 {
        W12SK_UP
    } else {
        W12SK_DOWN
    };
    if !resizable && matches!(key, W12SK_LEFT | W12SK_RIGHT) || !aether_core::proc::may_move(w) {
        return;
    }
    snap_prune();
    let (saved_state, saved_frac) = snap_with(w, |sl| (sl.state, sl.frac));
    // The real state counts first; also check that the window is still where it was snapped, so that a window moved
    // by hand isn't overwritten.
    let mut cur = saved_state;
    if is_iconic(w) {
        cur = W12SN_MIN;
    } else if is_zoomed(w) {
        cur = W12SN_MAX;
    } else if cur == W12SN_MAX || cur == W12SN_MIN {
        cur = W12SN_RESTORED;
    } else if let Some(f) = saved_frac {
        if let Some((work, _, fr)) = monitor_and_frame(w) {
            // A window that can't get as small as its area still stands in it: at its corner, only larger.
            let least = RECT { left: fr.left, top: fr.top, right: fr.right.min(work.left + ((work.right - work.left) as f32 * f[2]) as i32), bottom: fr.bottom.min(work.top + ((work.bottom - work.top) as f32 * f[3]) as i32) };
            if !frac_matches(&work, &least, &f) {
                cur = W12SN_RESTORED;
            }
        }
    }

    // Several screens: ← at the left side goes to the right side of the screen on the left (and the other way round).
    if matches!(cur, W12SN_LEFT | W12SN_LEFT_THIRD | W12SN_TL | W12SN_BL) && key == W12SK_LEFT {
        let hm = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) };
        if let Some(dst_work) = adjacent_monitor(hm, -1) {
            let next_m = match cur {
                W12SN_TL => W12SN_TR,
                W12SN_BL => W12SN_BR,
                _ => W12SN_RIGHT,
            };
            if let Some(f) = w12_snap_frac(next_m) {
                to_screen(w, dst_work, f);
            }
            return;
        }
    } else if matches!(cur, W12SN_RIGHT | W12SN_RIGHT_THIRD | W12SN_TR | W12SN_BR) && key == W12SK_RIGHT {
        let hm = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) };
        if let Some(dst_work) = adjacent_monitor(hm, 1) {
            let next_m = match cur {
                W12SN_TR => W12SN_TL,
                W12SN_BR => W12SN_BL,
                _ => W12SN_LEFT,
            };
            if let Some(f) = w12_snap_frac(next_m) {
                to_screen(w, dst_work, f);
            }
            return;
        }
    }

    // Keep the original restore rect while the window sits in a snap zone; capture it only from a free window.
    let zoned = in_area(w).is_some() && snap_with(w, |sl| sl.has_restore);
    // An area without a state of its own (two thirds, or after its edge was moved): Win+Down gives the old size back too.
    let next = if zoned && cur == W12SN_RESTORED && key == W12SK_DOWN { W12SN_RESTORED } else { w12_snap_next(cur, key) };
    if cur == W12SN_RESTORED && next != W12SN_RESTORED && !zoned {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetWindowRect(w, &mut rc);
        }
        snap_with(w, |sl| {
            sl.restore = rc;
            sl.has_restore = true;
        });
    }
    if next == W12SN_MAX {
        if (style & WS_MAXIMIZEBOX.0) != 0 {
            unsafe {
                let _ = ShowWindow(w, SW_MAXIMIZE);
            }
        }
    } else if next == W12SN_MIN {
        unsafe {
            let _ = ShowWindow(w, SW_MINIMIZE);
        }
    } else {
        if is_iconic(w) || is_zoomed(w) {
            unsafe {
                let _ = ShowWindow(w, SW_RESTORE);
            }
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        if next == W12SN_RESTORED {
            let (had_restore, r) = snap_with(w, |sl| (sl.has_restore, sl.restore));
            if had_restore && cur != W12SN_MIN {
                aether_core::motion::glide_to(w, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                snap_with(w, |sl| sl.has_restore = false);
            }
        } else {
            snap_place(w, next);
        }
    }
    snap_set(w, next, w12_snap_frac(next));
    if next != W12SN_RESTORED && next != W12SN_MAX && next != W12SN_MIN {
        snap_restack_siblings(w);
    }
}

/// Snap layouts: parts of the work area in sixths, in the order SNL_LEFT..SNL_R23.
pub fn snap_layout(w: HWND, layout: i32) {
    const K: [[i32; 4]; 13] = [
        [0, 0, 3, 6],
        [3, 0, 6, 6],
        [0, 0, 6, 3],
        [0, 3, 6, 6],
        [0, 0, 3, 3],
        [3, 0, 6, 3],
        [0, 3, 3, 6],
        [3, 3, 6, 6],
        [0, 0, 2, 6],
        [2, 0, 4, 6],
        [4, 0, 6, 6],
        [0, 0, 4, 6],
        [2, 0, 6, 6],
    ];
    if w.0.is_null() || !takes_area(w) || !(SNL_LEFT..=SNL_MAX).contains(&layout) {
        return;
    }
    snap_prune();
    if layout == SNL_MAX {
        unsafe {
            let _ = ShowWindow(w, SW_MAXIMIZE);
        }
        snap_set(w, W12SN_MAX, None);
        return;
    }
    let zoomed = is_zoomed(w);
    if is_iconic(w) || zoomed {
        unsafe {
            let _ = ShowWindow(w, SW_RESTORE);
        }
    }
    keep_free_rect(w, zoomed);
    let (work, wr, fr) = match monitor_and_frame(w) {
        Some(v) => v,
        None => return,
    };
    let f = K[(layout - SNL_LEFT) as usize];
    let ww = work.right - work.left;
    let hh = work.bottom - work.top;
    let mut rc = RECT {
        left: work.left + ww * f[0] / 6,
        top: work.top + hh * f[1] / 6,
        right: work.left + ww * f[2] / 6,
        bottom: work.top + hh * f[3] / 6,
    };
    rc.left -= fr.left - wr.left;
    rc.top -= fr.top - wr.top;
    rc.right += wr.right - fr.right;
    rc.bottom += wr.bottom - fr.bottom;
    aether_core::motion::glide_to(w, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
    // not RESTORED: Win+↓ gives the original rectangle back. Quarters use the quarter states (the next Win+arrow
    // moves between them); the others use left/right.
    let next = match layout - SNL_LEFT {
        4 => W12SN_TL,
        5 => W12SN_TR,
        6 => W12SN_BL,
        7 => W12SN_BR,
        _ if f[0] > 0 && f[2] == 6 => W12SN_RIGHT,
        _ => W12SN_LEFT,
    };
    let frac = [f[0] as f32 / 6.0, f[1] as f32 / 6.0, f[2] as f32 / 6.0, f[3] as f32 / 6.0];
    snap_set(w, next, Some(frac));
    snap_restack_siblings(w);
}

/// Win+Z: opens the Windows 11-style visual Snap Layouts grid flyout anchored near the active window's Maximize button.
pub fn snap_layout_menu() {
    let w = unsafe { GetForegroundWindow() };
    if w.0.is_null() || !takes_area(w) {
        return;
    }
    let mut r = RECT::default();
    if unsafe { GetWindowRect(w, &mut r) }.is_err() {
        return;
    }
    let anchor = POINT { x: (r.right - s(64.0)).max(r.left + s(40.0)), y: r.top + s(32.0) };
    snap_flyout_open(w, anchor, true);
}

/// Snap `w` to arbitrary fractional bounds `[l, t, r, b]` inside `work`, compensating for DWM invisible frame bounds.
pub fn snap_to_frac(w: HWND, work: RECT, frac: [f32; 4]) {
    if w.0.is_null() || !unsafe { IsWindow(Some(w)) }.as_bool() {
        return;
    }
    snap_prune();
    let zoomed = is_zoomed(w);
    if is_iconic(w) || zoomed {
        unsafe {
            let _ = ShowWindow(w, SW_RESTORE);
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    keep_free_rect(w, zoomed);
    put(w, work, frac, Some(HWND_TOP));
    let next = w12_snap_state_for_frac(frac);
    snap_set(w, next, Some(frac));
    snap_restack_siblings(w);
}

/// Moves the window into the area, without a note of it.
pub(super) fn put(w: HWND, work: RECT, frac: [f32; 4], after: Option<HWND>) {
    let Some((_, wr, fr)) = monitor_and_frame(w) else { return };
    let z = frac_to_rect([work.left, work.top, work.right, work.bottom], frac);
    let mut rc = RECT { left: z[0], top: z[1], right: z[2], bottom: z[3] };
    rc.left -= fr.left - wr.left;
    rc.top -= fr.top - wr.top;
    rc.right += wr.right - fr.right;
    rc.bottom += wr.bottom - fr.bottom;
    aether_core::motion::glide_to(w, after, rc.left, rc.top, (rc.right - rc.left).max(160), (rc.bottom - rc.top).max(120), if after.is_some() { SWP_NOACTIVATE } else { SWP_NOACTIVATE | SWP_NOZORDER });
}

/// Gives a window that was dragged out of its area the size it had before. `was` = its rectangle when the drag began.
pub(super) fn dragged_out(w: HWND, was: RECT) {
    let (mut now, mut pt) = (RECT::default(), POINT::default());
    let hm = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: the outputs are ours, `mi` has its size set.
    if unsafe { GetWindowRect(w, &mut now).is_err() || GetCursorPos(&mut pt).is_err() || !GetMonitorInfoW(hm, &mut mi).as_bool() } {
        return;
    }
    let size = |r: &RECT| (r.right - r.left, r.bottom - r.top);
    let far = (now.left - was.left).abs().max((now.top - was.top).abs()) >= s(8.0);
    // At an edge of the screen Windows puts it into an area itself.
    let m = mi.rcMonitor;
    let edge = pt.x <= m.left + 2 || pt.x >= m.right - 3 || pt.y <= m.top + 2;
    if !far || edge || size(&now) != size(&was) || is_zoomed(w) {
        return;
    }
    let (had, free) = snap_with(w, |sl| (std::mem::take(&mut sl.has_restore), sl.restore));
    snap_set(w, W12SN_RESTORED, None);
    if had {
        // The title bar stays under the mouse.
        let (cx, cy) = size(&free);
        let x = pt.x - ((pt.x - now.left) as f32 / (now.right - now.left).max(1) as f32 * cx as f32) as i32;
        aether_core::motion::glide_to(w, None, x, now.top, cx, cy, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}
