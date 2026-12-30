//! Windows snapped beside each other belong together: Alt+Tab shows them as one, and when one closes the others stay.

use std::ffi::c_void;
use aether_core::few::SortFew;
use aether_shell_rt::prelude::*;
use aether_shell_rt::window_identity::is_task_window;

// The prelude doesn't export Dwm.
use super::slots::{SnapSlot, all, forget, is_iconic, is_zoomed, monitor_and_frame, snap_prune};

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

/// Whether two fraction rects overlap (touching edges do not count).
pub fn fracs_overlap(a: &[f32; 4], b: &[f32; 4]) -> bool {
    a[0] < b[2] - 0.01 && b[0] < a[2] - 0.01 && a[1] < b[3] - 0.01 && b[1] < a[3] - 0.01
}

/// Pure snap grouping. `cands` is sorted by priority (newest first); each is (fraction, monitor).
/// Returns index groups of 2-4 non-overlapping candidates on the same monitor.
pub fn group_snap_indices(cands: &[([f32; 4], isize)]) -> Vec<Vec<usize>> {
    let mut used = vec![false; cands.len()];
    let mut out = Vec::new();
    for i in 0..cands.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut g = vec![i];
        for j in (i + 1)..cands.len() {
            if used[j] || cands[j].1 != cands[i].1 || g.len() >= 4 {
                continue;
            }
            if g.iter().all(|&k| !fracs_overlap(&cands[k].0, &cands[j].0)) {
                used[j] = true;
                g.push(j);
            }
        }
        if g.len() >= 2 {
            out.push(g);
        }
    }
    out
}

/// Snap groups (like Windows 11): windows snapped side by side on one screen that don't overlap, are still in place,
/// and aren't minimized. 2–4 windows per group, the latest first. Areas are parts of the screen's work area.
/// `zorder` = the windows of Alt+Tab, frontmost first. Besides windows snapped by AetherRS (Win+arrow, Win+Z),
/// windows whose place matches a standard layout count too, so that Windows' own snapping (Snap Assist, dragging to
/// an edge, the maximize button's menu) also makes groups.
pub fn snap_groups(zorder: &[HWND]) -> Vec<Vec<(HWND, [f32; 4])>> {
    snap_prune();
    // (hwnd, area, seq, monitor, place in the window order)
    let mut cands: Vec<(HWND, [f32; 4], u64, isize, usize)> = Vec::new();
    let slots: Vec<SnapSlot> = all();
    let mut hs: Vec<HWND> = zorder.to_vec();
    for sl in &slots {
        if sl.frac.is_some() && !hs.contains(&sl.hwnd) {
            hs.push(sl.hwnd);
        }
    }
    for (rank, &h) in hs.iter().enumerate() {
        if !unsafe { IsWindowVisible(h) }.as_bool() || is_iconic(h) || is_zoomed(h) {
            continue;
        }
        let Some((work, _wr, fr)) = monitor_and_frame(h) else { continue };
        let rec = slots.iter().find(|sl| sl.hwnd == h).and_then(|sl| sl.frac.map(|f| (f, sl.seq)));
        // Prefer AetherRS's own note when the place still matches; otherwise look for a standard layout.
        let (f, seq) = match rec {
            Some((f, seq)) if frac_matches(&work, &fr, &f) => (f, seq),
            _ => match SNAP_STD_FRACS.iter().find(|f| frac_matches(&work, &fr, f)) {
                Some(f) => (*f, 0),
                None => continue,
            },
        };
        let mon = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        cands.push((h, f, seq, mon, rank));
    }
    // Snapped by AetherRS first (latest first), then in window order (frontmost first).
    cands.sort_few_by(|a, b| b.2.cmp(&a.2).then(a.4.cmp(&b.4)));
    let keys: Vec<([f32; 4], isize)> = cands.iter().map(|c| (c.1, c.3)).collect();
    group_snap_indices(&keys)
        .into_iter()
        .map(|g| g.into_iter().map(|k| (cands[k].0, cands[k].1)).collect())
        .collect()
}

/// Restack all visible, non-iconic, non-overlapping snapped sibling windows on the same monitor
/// directly behind `w` in Z-order so unrelated full-screen/background windows are never sandwiched
/// between snapped siblings (prevents surviving snapped window from disappearing when a sibling closes!).
pub fn snap_restack_siblings(w: HWND) {
    if w.0.is_null() || !unsafe { IsWindow(Some(w)) }.as_bool() {
        return;
    }
    let Some((work, _, fr)) = monitor_and_frame(w) else { return };
    let mon = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) };
    let slots = all();
    let w_frac = slots
        .iter()
        .find(|sl| sl.hwnd == w)
        .and_then(|sl| sl.frac)
        .or_else(|| SNAP_STD_FRACS.iter().copied().find(|f| frac_matches(&work, &fr, f)));
    let Some(wf) = w_frac else { return };

    let overlap = |a: &[f32; 4], b: &[f32; 4]| {
        a[0] < b[2] - 0.01 && b[0] < a[2] - 0.01 && a[1] < b[3] - 0.01 && b[1] < a[3] - 0.01
    };

    let mut sibs: Vec<(HWND, [f32; 4])> = Vec::new();
    let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut guard = 0;
    while !h.0.is_null() && guard < 256 && sibs.len() < 3 {
        guard += 1;
        if h != w
            && unsafe { IsWindowVisible(h) }.as_bool()
            && !is_iconic(h)
            && !is_zoomed(h)
            && is_task_window(h)
            && unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) } == mon
        {
            if let Some((sw, _, sfr)) = monitor_and_frame(h) {
                let sf = slots
                    .iter()
                    .find(|sl| sl.hwnd == h)
                    .and_then(|sl| sl.frac)
                    .filter(|f| frac_matches(&sw, &sfr, f))
                    .or_else(|| SNAP_STD_FRACS.iter().copied().find(|f| frac_matches(&sw, &sfr, f)));
                if let Some(f) = sf {
                    if !overlap(&wf, &f) && sibs.iter().all(|(_, ef)| !overlap(ef, &f)) {
                        sibs.push((h, f));
                    }
                }
            }
        }
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
    }
    let mut after = w;
    for (sib, _) in sibs {
        unsafe {
            let _ = SetWindowPos(
                sib,
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
        after = sib;
    }
}

/// Called when a task window closes (`EVENT_OBJECT_DESTROY` or Alt+Tab close):
/// if `closed` belonged to a snap group, keep every surviving snapped sibling visible on top
/// (never letting an unrelated background window pop over the surviving snapped app!).
pub fn snap_on_window_closed(closed: HWND) {
    if closed.0.is_null() {
        return;
    }
    let closed_rec = forget(closed);
    let closed_frac = closed_rec.and_then(|sl| sl.frac);
    let closed_mon = closed_rec.map(|sl| sl.mon).unwrap_or(0);
    let slots = all();

    // Collect visible, non-iconic snapped windows that could be surviving snap siblings.
    let overlap = |a: &[f32; 4], b: &[f32; 4]| {
        a[0] < b[2] - 0.01 && b[0] < a[2] - 0.01 && a[1] < b[3] - 0.01 && b[1] < a[3] - 0.01
    };
    let mut survivors: Vec<HWND> = Vec::new();
    let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut guard = 0;
    while !h.0.is_null() && guard < 256 && survivors.len() < 3 {
        guard += 1;
        if h != closed
            && unsafe { IsWindow(Some(h)) }.as_bool()
            && unsafe { IsWindowVisible(h) }.as_bool()
            && !is_iconic(h)
            && !is_zoomed(h)
            && is_task_window(h)
        {
            if let Some((work, _, fr)) = monitor_and_frame(h) {
                let sf = slots
                    .iter()
                    .find(|sl| sl.hwnd == h)
                    .and_then(|sl| sl.frac)
                    .filter(|f| frac_matches(&work, &fr, f))
                    .or_else(|| SNAP_STD_FRACS.iter().copied().find(|f| frac_matches(&work, &fr, f)));
                if let Some(f) = sf {
                    // Group siblings must share the closed window's monitor; never steal focus on another monitor.
                    let is_pair = match closed_frac {
                        Some(cf) => {
                            !overlap(&cf, &f)
                                && unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize == closed_mon
                        }
                        None => slots.iter().any(|sl| sl.hwnd == h && sl.frac.is_some()),
                    };
                    if is_pair {
                        survivors.push(h);
                    }
                }
            }
        }
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
    }
    if survivors.is_empty() {
        return;
    }
    // Only rescue survivors if the closed window actually participated in snapping or had tracked siblings.
    if closed_frac.is_none() && !slots.iter().any(|sl| survivors.contains(&sl.hwnd) && sl.frac.is_some()) {
        return;
    }
    let primary = survivors[0];
    // Raise primary survivor and stack any other surviving snap siblings right behind it.
    unsafe {
        let _ = SetWindowPos(primary, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    let mut after = primary;
    for &sib in survivors.iter().skip(1) {
        unsafe {
            let _ = SetWindowPos(
                sib,
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
        after = sib;
    }
    crate::shell::other_windows::activate_window(primary);
    // Async safety net: Windows may finish cross-process focus transfer ~40ms after destroy; re-assert sibling Z-order once.
    let surv_raw: Vec<isize> = survivors.iter().map(|x| x.0 as isize).collect();
    aether_core::background::aside("snap-order", move || {
        std::thread::sleep(std::time::Duration::from_millis(55));
        let p = HWND(surv_raw[0] as *mut c_void);
        if !unsafe { IsWindow(Some(p)) }.as_bool() || is_iconic(p) {
            return;
        }
        unsafe {
            let _ = SetWindowPos(p, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        let mut after = p;
        for &raw in surv_raw.iter().skip(1) {
            let sh = HWND(raw as *mut c_void);
            if unsafe { IsWindow(Some(sh)) }.as_bool() && !is_iconic(sh) {
                unsafe {
                    let _ = SetWindowPos(
                        sh,
                        Some(after),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
                after = sh;
            }
        }
    });
}
