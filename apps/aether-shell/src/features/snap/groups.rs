//! Windows snapped beside each other belong together: Alt+Tab shows them as one, and when one closes the others stay.

use std::ffi::c_void;
use aether_shell_rt::prelude::*;

// The prelude doesn't export Dwm.
use super::slots::{SnapSlot, all, forget, is_iconic, is_zoomed, monitor_and_frame, snap_prune, snap_with, takes_area};
use aether_schema::snap_sets::{Snapped, regroup};

/// The standard snap layouts (parts of the work area: left, top, right, bottom): halves, quarters, thirds, and two
/// thirds left/right. The same as in Windows 11 and the Win+Z menu.
pub const SNAP_STD_FRACS: [[f32; 4]; 17] = [
    [0.0, 0.0, 0.5, 1.0],
    [0.5, 0.0, 1.0, 1.0],
    [0.0, 0.0, 1.0, 0.5],
    [0.0, 0.5, 1.0, 1.0],
    [0.0, 0.0, 0.5, 0.5],
    [0.5, 0.0, 1.0, 0.5],
    [0.0, 0.5, 0.5, 1.0],
    [0.5, 0.5, 1.0, 1.0],
    [0.0, 0.0, 1.0 / 3.0, 1.0],
    [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0],
    [2.0 / 3.0, 0.0, 1.0, 1.0],
    [0.0, 0.0, 2.0 / 3.0, 1.0],
    [1.0 / 3.0, 0.0, 1.0, 1.0],
    [0.0, 0.0, 0.25, 1.0],
    [0.25, 0.0, 0.75, 1.0],
    [0.75, 0.0, 1.0, 1.0],
    [0.0, 0.0, 1.0, 1.0],
];

/// How far (physical px) a real frame may be from the expected snap area.
const SNAP_MATCH_TOL: f32 = 16.0;

/// Does the visible frame `fr` match the part `f` of the work area `work`?
pub(super) fn frac_matches(work: &RECT, fr: &RECT, f: &[f32; 4]) -> bool {
    frac_matches_px([work.left, work.top, work.right, work.bottom], [fr.left, fr.top, fr.right, fr.bottom], f)
}

/// Pure core of `frac_matches` on plain (l, t, r, b) arrays, so it can be unit-tested.
pub fn frac_matches_px(work: [i32; 4], fr: [i32; 4], f: &[f32; 4]) -> bool {
    let ww = (work[2] - work[0]) as f32;
    let hh = (work[3] - work[1]) as f32;
    let exp = [
        work[0] as f32 + ww * f[0],
        work[1] as f32 + hh * f[1],
        work[0] as f32 + ww * f[2],
        work[1] as f32 + hh * f[3],
    ];
    let got = [fr[0] as f32, fr[1] as f32, fr[2] as f32, fr[3] as f32];
    exp.iter().zip(got.iter()).all(|(a, b)| (a - b).abs() <= SNAP_MATCH_TOL)
}

/// Fraction rect -> pixel rect (l, t, r, b) inside the work area. Shared edges use the same rounding,
/// so adjacent zones leave no 1 px gap and never overlap.
pub fn frac_to_rect(work: [i32; 4], f: [f32; 4]) -> [i32; 4] {
    let ww = (work[2] - work[0]) as f32;
    let hh = (work[3] - work[1]) as f32;
    [
        work[0] + (ww * f[0]).round() as i32,
        work[1] + (hh * f[1]).round() as i32,
        work[0] + (ww * f[2]).round() as i32,
        work[1] + (hh * f[3]).round() as i32,
    ]
}

const T_REFIT: usize = 0x5903;

thread_local! {
    /// The number the newest group got.
    static LAST: Cell<u32> = const { Cell::new(0) };
}

/// The snapped windows, front to back, each with its group. A window that was moved by hand has left its area and its
/// group. Windows that lie in a standard area without a note of ours count too, so that Windows' own snapping (dragging
/// to an edge) makes groups as well. `just` = a window on its way to its area: it isn't asked where it is.
pub(super) fn snapped(just: Option<HWND>) -> Vec<Snapped> {
    snap_prune();
    let slots = all();
    let mut out: Vec<Snapped> = Vec::new();
    // SAFETY: walks the windows; one that goes away meanwhile ends the walk.
    let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
    for _ in 0..2000 {
        if h.0.is_null() {
            break;
        }
        out.extend(snapped_one(h, slots.iter().find(|sl| sl.hwnd == h), just == Some(h)));
        // SAFETY: as above.
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
    }
    let mut last = LAST.get();
    regroup(&mut out, &mut last);
    LAST.set(last);
    for w in &out {
        let old = slots.iter().find(|sl| sl.hwnd.0 as isize == w.id);
        if old.map_or(0, |sl| sl.group) != w.group {
            let h = HWND(w.id as *mut c_void);
            let work = super::place::work_of(h).unwrap_or_default();
            snap_with(h, |sl| {
                (sl.group, sl.mon) = (w.group, w.screen);
                if sl.frac.is_none() {
                    sl.work = work;
                }
                sl.frac.get_or_insert(w.area);
            });
        }
    }
    out
}

fn snapped_one(h: HWND, note: Option<&SnapSlot>, just: bool) -> Option<Snapped> {
    let id = h.0 as isize;
    let noted = note.and_then(|sl| sl.frac.map(|f| (f, sl)));
    if let (true, Some((area, sl))) = (just, noted) {
        return Some(Snapped { id, area, screen: sl.mon, group: 0, away: false });
    }
    // SAFETY: plain questions; a window that is gone gives 0.
    if !unsafe { IsWindowVisible(h) }.as_bool() || unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0 {
        return None;
    }
    if is_iconic(h) || is_zoomed(h) {
        let (area, sl) = noted.filter(|n| n.1.group != 0)?;
        return Some(Snapped { id, area, screen: sl.mon, group: sl.group, away: true });
    }
    let (work, _, fr) = monitor_and_frame(h)?;
    // SAFETY: a plain question.
    let screen = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize;
    if let Some((area, sl)) = noted {
        // After a change of the work area it is on its way (`refit`).
        if screen == sl.mon && (frac_matches(&work, &fr, &area) || work != sl.work) {
            return Some(Snapped { id, area, screen, group: sl.group, away: false });
        }
        // It was moved: what it had before counts no more.
        snap_with(h, |sl| (sl.frac, sl.group) = (None, 0));
    }
    let area = SNAP_STD_FRACS.iter().find(|f| frac_matches(&work, &fr, f))?;
    takes_area(h).then_some(Snapped { id, area: *area, screen, group: 0, away: false })
}

/// The windows in view that are in one group with `h`, front to back, and `h` itself.
pub(super) fn partners(h: HWND, just: bool) -> Vec<(HWND, [f32; 4])> {
    let all = snapped(just.then_some(h));
    let group = all.iter().find(|w| w.id == h.0 as isize).map_or(0, |w| w.group);
    all.iter().filter(|w| group != 0 && w.group == group && !w.away).map(|w| (HWND(w.id as *mut c_void), w.area)).collect()
}

/// Makes these windows one group, whatever they belonged to before.
pub(super) fn together(wins: &[HWND]) {
    LAST.set(LAST.get() + 1);
    for w in wins {
        snap_with(*w, |sl| sl.group = LAST.get());
    }
}

/// The groups that have two windows or more in view, the frontmost group first, each front to back.
pub fn snap_groups() -> Vec<Vec<(HWND, [f32; 4])>> {
    let all = snapped(None);
    let mut out: Vec<(u32, Vec<(HWND, [f32; 4])>)> = Vec::new();
    for w in all.iter().filter(|w| w.group != 0 && !w.away) {
        let one = (HWND(w.id as *mut c_void), w.area);
        match out.iter_mut().find(|g| g.0 == w.group) {
            Some(g) => g.1.push(one),
            None => out.push((w.group, vec![one])),
        }
    }
    out.into_iter().map(|g| g.1).filter(|g| g.len() > 1).collect()
}

/// Puts windows right behind `first`, in this order.
pub(super) fn stack_behind(first: HWND, rest: impl Iterator<Item = HWND>) {
    let mut after = first;
    for w in rest {
        // SAFETY: a window that is gone gives an error. Async: a frozen window must not freeze the shell.
        unsafe {
            let _ = SetWindowPos(w, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
        }
        after = w;
    }
}

/// Brings windows to the front without the focus, the first in front.
pub fn lift(wins: &[HWND]) {
    for w in wins.iter().rev() {
        // SAFETY: a window that is gone gives an error. Async: a frozen window must not freeze the shell.
        unsafe {
            let _ = SetWindowPos(*w, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    }
}

/// `target` was just made active: the others of its group stay right behind it. Activating a window of another program
/// is asynchronous and can undo that order, so it is put right again until the activation is done.
pub fn keep_behind(target: HWND, rest: Vec<HWND>) {
    let (t, ids) = (target.0 as isize, rest.iter().map(|w| w.0 as isize).collect::<Vec<_>>());
    let again = move || {
        let w = |id: isize| HWND(id as *mut c_void);
        // SAFETY: a plain question.
        let there = |h: &HWND| unsafe { IsWindow(Some(*h)) }.as_bool() && !is_iconic(*h);
        stack_behind(w(t), ids.iter().map(|id| w(*id)).filter(there));
    };
    again();
    aether_core::background::aside("switch-order", move || {
        for ms in [60u64, 180, 400] {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            // Stop when the user has gone to another window.
            // SAFETY: a plain question.
            if unsafe { GetForegroundWindow() }.0 as isize != t {
                break;
            }
            again();
        }
    });
}

/// Brings a whole group to the front; the first window becomes active. Other groups stay as they are.
pub fn raise(group: &[HWND]) {
    let Some((first, rest)) = group.split_first() else { return };
    lift(rest);
    crate::shell::other_windows::activate_window(*first);
    keep_behind(*first, rest.to_vec());
}

/// The work area of a screen changed (a bar came, went, or moved): the snapped windows fill their areas again, a moment
/// later, when the bars are done.
pub fn refit_soon() {
    if all().iter().any(|sl| sl.frac.is_some()) {
        // SAFETY: a timer on our own message window; a second change within that time starts it again.
        unsafe { SetTimer(Some(aether_shell_rt::win::MSG.get()), T_REFIT, 350, Some(refit)) };
    }
}

unsafe extern "system" fn refit(_h: HWND, _m: u32, _id: usize, _t: u32) {
    let _ = KillTimer(Some(aether_shell_rt::win::MSG.get()), T_REFIT);
    if super::tiling::tiling_on() {
        return; // it arranges its windows itself
    }
    for sl in all() {
        let (Some(area), Some(work)) = (sl.frac, super::place::work_of(sl.hwnd)) else { continue };
        let screen = MonitorFromWindow(sl.hwnd, MONITOR_DEFAULTTONEAREST).0 as isize;
        if work == sl.work || screen != sl.mon {
            continue;
        }
        snap_with(sl.hwnd, |sl| sl.work = work);
        if !is_iconic(sl.hwnd) && !is_zoomed(sl.hwnd) {
            super::place::put(sl.hwnd, work, area, None);
        }
    }
}

/// `w` was just snapped: the others of its group come right behind it, so that no other window lies between them.
pub fn snap_restack_siblings(w: HWND) {
    let rest = partners(w, true);
    stack_behind(w, rest.into_iter().map(|p| p.0).filter(|p| *p != w));
}

/// A window closed: the others of its group stay in view, and no window from behind comes over them.
pub fn snap_on_window_closed(closed: HWND) {
    let Some(group) = forget(closed).map(|sl| sl.group).filter(|g| *g != 0) else { return };
    let rest: Vec<isize> = snapped_ids(group);
    let Some(&first) = rest.first() else { return };
    let raise = move || {
        let w = |id: isize| HWND(id as *mut c_void);
        // SAFETY: a window that is gone gives an error.
        unsafe {
            let _ = SetWindowPos(w(first), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        stack_behind(w(first), rest[1..].iter().map(|id| w(*id)));
    };
    raise();
    crate::shell::other_windows::activate_window(HWND(first as *mut c_void));
    // Windows may pass the focus on a moment after the window is gone; then once more.
    aether_core::background::aside("snap-order", move || {
        std::thread::sleep(std::time::Duration::from_millis(55));
        let p = HWND(first as *mut c_void);
        // SAFETY: a plain question.
        if unsafe { IsWindow(Some(p)) }.as_bool() && !is_iconic(p) {
            raise();
        }
    });
}

/// The windows of this group that are in view, front to back. Asked before the groups are made again, because a group
/// with one window left is none.
fn snapped_ids(group: u32) -> Vec<isize> {
    let mine: Vec<isize> = all().iter().filter(|sl| sl.group == group).map(|sl| sl.hwnd.0 as isize).collect();
    snapped(None).iter().filter(|w| mine.contains(&w.id) && !w.away).map(|w| w.id).collect()
}

/// Notes which windows belong together now, before one of them is closed or moved.
pub fn look() {
    let _ = snapped(None);
}
