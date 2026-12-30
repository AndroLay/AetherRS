//! Snapping with Win+arrow and the layout menu Win+Z (shell mode only). The rules for states and rectangles are in
//! tasks_logic.rs (w12_snap_next, w12_snap_rect).

use aether_core::few::SortFew;
use super::prelude::*;
use std::ffi::c_void;
use std::mem::size_of;

// The prelude doesn't export Dwm.
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};

/// Most windows remembered.
const SNAP_MAX_SLOTS: usize = 32;

/// What is known of a window: the last state it was given, and the rectangle it had before.
#[derive(Clone, Copy)]
struct SnapSlot {
    hwnd: HWND,
    state: i32,
    has_restore: bool,
    restore: RECT,
    /// Its last snap area (part of the work area: left, top, right, bottom); None = not snapped. For snap groups.
    frac: Option<[f32; 4]>,
    /// Order of snapping (larger = later).
    seq: u64,
    /// Monitor handle at the last snap; still usable after the window is destroyed.
    mon: isize,
}

static SNAP_SLOTS: SyncCell<RefCell<Vec<SnapSlot>>> = SyncCell::new(RefCell::new(Vec::new()));
static SNAP_SEQ: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));

/// Remembers the state and snap area of `h` (used by Alt+Tab's snap groups).
fn snap_set(h: HWND, state: i32, frac: Option<[f32; 4]>) {
    let seq = SNAP_SEQ.get() + 1;
    SNAP_SEQ.set(seq);
    let mon = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize;
    snap_with(h, |sl| {
        sl.state = state;
        sl.frac = frac;
        sl.seq = seq;
        sl.mon = mon;
    });
}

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
fn frac_matches(work: &RECT, fr: &RECT, f: &[f32; 4]) -> bool {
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
    let slots: Vec<SnapSlot> = SNAP_SLOTS.borrow().clone();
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

/// One item of the layout menu. Id 0 is a separator.
const SNAP_MENU: &[(i32, &str)] = &[
    (SNL_LEFT, "&1  Left half"),
    (SNL_RIGHT, "&2  Right half"),
    (SNL_TOP, "&3  Top half"),
    (SNL_BOTTOM, "&4  Bottom half"),
    (0, ""),
    (SNL_TL, "&5  Top left"),
    (SNL_TR, "&6  Top right"),
    (SNL_BL, "&7  Bottom left"),
    (SNL_BR, "&8  Bottom right"),
    (0, ""),
    (SNL_L3, "&Q  Left third"),
    (SNL_C3, "&W  Center third"),
    (SNL_R3, "&E  Right third"),
    (SNL_L23, "&A  Left two-thirds"),
    (SNL_R23, "&S  Right two-thirds"),
    (0, ""),
    (SNL_MAX, "&M  Maximize"),
];

/// The note about `h`. Makes a new one (RESTORED) when there is none, and drops the oldest when full.
fn slot_index(slots: &mut Vec<SnapSlot>, h: HWND) -> usize {
    if let Some(i) = slots.iter().position(|sl| sl.hwnd == h) {
        return i;
    }
    if slots.len() == SNAP_MAX_SLOTS {
        slots.remove(0);
    }
    slots.push(SnapSlot {
        hwnd: h,
        state: W12SN_RESTORED,
        has_restore: false,
        restore: RECT::default(),
        frac: None,
        seq: 0,
        mon: 0,
    });
    slots.len() - 1
}

/// Reads or changes the note about `h`. Only borrowed inside this function, never across Win32 calls.
fn snap_with<R>(h: HWND, f: impl FnOnce(&mut SnapSlot) -> R) -> R {
    let mut slots = SNAP_SLOTS.borrow_mut();
    let i = slot_index(&mut slots, h);
    f(&mut slots[i])
}

/// Drops the notes of windows that are gone, so that a new window with the same HWND doesn't get them.
fn snap_prune() {
    SNAP_SLOTS
        .borrow_mut()
        .retain(|sl| unsafe { IsWindow(Some(sl.hwnd)) }.as_bool());
}

fn is_iconic(w: HWND) -> bool {
    unsafe { IsIconic(w) }.as_bool()
}

fn is_zoomed(w: HWND) -> bool {
    unsafe { IsZoomed(w) }.as_bool()
}

/// The work area of the screen of `w`, its `GetWindowRect`, and its invisible frame (`DWMWA_EXTENDED_FRAME_BOUNDS`).
/// `None` when the screen can't be read. When DWM fails, the frame = `GetWindowRect`.
fn monitor_and_frame(w: HWND) -> Option<(RECT, RECT, RECT)> {
    aether_core::motion::finish_glide(w);
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let hm = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return None;
    }
    let mut wr = RECT::default();
    let mut fr = RECT::default();
    unsafe {
        let _ = GetWindowRect(w, &mut wr);
        if DwmGetWindowAttribute(
            w,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut fr as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            fr = wr;
        }
    }
    Some((mi.rcWork, wr, fr))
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
    let slots = SNAP_SLOTS.borrow().clone();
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
    let closed_rec = {
        let mut slots = SNAP_SLOTS.borrow_mut();
        let pos = slots.iter().position(|sl| sl.hwnd == closed);
        pos.map(|i| slots.remove(i))
    };
    let closed_frac = closed_rec.and_then(|sl| sl.frac);
    let closed_mon = closed_rec.map(|sl| sl.mon).unwrap_or(0);
    let slots = SNAP_SLOTS.borrow().clone();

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
    activate_window(primary);
    // Async safety net: Windows may finish cross-process focus transfer ~40ms after destroy; re-assert sibling Z-order once.
    let surv_raw: Vec<isize> = survivors.iter().map(|x| x.0 as isize).collect();
    std::thread::spawn(move || {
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
    if saved == W12SN_RESTORED {
        snap_with(w, |sl| {
            sl.restore = wr;
            sl.has_restore = true;
        });
    }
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

fn snap_place_on_work(w: HWND, state: i32, work: RECT) {
    let (_, wr, fr) = match monitor_and_frame(w) {
        Some(v) => v,
        None => return,
    };
    let wk = W12RectI { l: work.left, t: work.top, r: work.right, b: work.bottom };
    let inset = W12RectI {
        l: fr.left - wr.left,
        t: fr.top - wr.top,
        r: wr.right - fr.right,
        b: wr.bottom - fr.bottom,
    };
    let rc = w12_snap_rect(wk, state, inset);
    unsafe {
        let _ = SetWindowPos(w, None, rc.l, rc.t, rc.r - rc.l, rc.b - rc.t, SWP_NOZORDER | SWP_NOACTIVATE);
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
    if !resizable && matches!(key, W12SK_LEFT | W12SK_RIGHT) {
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
            if !frac_matches(&work, &fr, &f) {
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
            snap_place_on_work(w, next_m, dst_work);
            snap_set(w, next_m, w12_snap_frac(next_m));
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
            snap_place_on_work(w, next_m, dst_work);
            snap_set(w, next_m, w12_snap_frac(next_m));
            return;
        }
    }

    let next = w12_snap_next(cur, key);
    // Keep the original restore rect while the window sits in a snap zone; capture it only from a free window.
    let zoned = saved_frac.is_some() && snap_with(w, |sl| sl.has_restore);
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
    if w.0.is_null() || !is_task_window(w) || !(SNL_LEFT..=SNL_MAX).contains(&layout) {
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
    if is_iconic(w) || is_zoomed(w) {
        unsafe {
            let _ = ShowWindow(w, SW_RESTORE);
        }
    }
    let (state, has_restore) = snap_with(w, |sl| (sl.state, sl.has_restore));
    if state == W12SN_RESTORED || !has_restore {
        // the rectangle Win+↓ goes back to
        let mut rc = RECT::default();
        unsafe {
            let _ = GetWindowRect(w, &mut rc);
        }
        snap_with(w, |sl| {
            sl.restore = rc;
            sl.has_restore = true;
        });
    }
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
    crate::features::desktop::menu::desk_menu_close();
    let w = unsafe { GetForegroundWindow() };
    if w.0.is_null() || !is_task_window(w) {
        return;
    }
    let mut r = RECT::default();
    if unsafe { GetWindowRect(w, &mut r) }.is_err() {
        return;
    }
    let anchor = POINT { x: (r.right - s(64.0)).max(r.left + s(40.0)), y: r.top + s(32.0) };
    snap_flyout_open(w, anchor, true);
}

// ============================================================================
// Windows 11 Drag-to-Top Snap Layouts Bar & Translucent Zone Preview Overlay
// ============================================================================

const SNAP_BAR_CLS: PCWSTR = w!("AetherRSSnapBar");
const SNAP_PREV_CLS: PCWSTR = w!("AetherRSSnapPreview");
const T_SNAP_DRAG: usize = 0x5A01;

struct SnapLayoutDef {
    name: &'static str,
    zones: &'static [(&'static str, [f32; 4])],
}

const DRAG_LAYOUTS: &[SnapLayoutDef] = &[
    SnapLayoutDef {
        name: "Split 50 / 50",
        zones: &[
            ("Left half", [0.0, 0.0, 0.5, 1.0]),
            ("Right half", [0.5, 0.0, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Split 66 / 33",
        zones: &[
            ("Left two-thirds", [0.0, 0.0, 2.0 / 3.0, 1.0]),
            ("Right third", [2.0 / 3.0, 0.0, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Three Columns",
        zones: &[
            ("Left third", [0.0, 0.0, 1.0 / 3.0, 1.0]),
            ("Center third", [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0]),
            ("Right third", [2.0 / 3.0, 0.0, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Left + Right Split",
        zones: &[
            ("Left half", [0.0, 0.0, 0.5, 1.0]),
            ("Top right", [0.5, 0.0, 1.0, 0.5]),
            ("Bottom right", [0.5, 0.5, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Four Quadrants",
        zones: &[
            ("Top left", [0.0, 0.0, 0.5, 0.5]),
            ("Top right", [0.5, 0.0, 1.0, 0.5]),
            ("Bottom left", [0.0, 0.5, 0.5, 1.0]),
            ("Bottom right", [0.5, 0.5, 1.0, 1.0]),
        ],
    },
    SnapLayoutDef {
        name: "Focus Center",
        zones: &[
            ("Left quarter", [0.0, 0.0, 0.25, 1.0]),
            ("Center half", [0.25, 0.0, 0.75, 1.0]),
            ("Right quarter", [0.75, 0.0, 1.0, 1.0]),
        ],
    },
];

struct DragSnapState {
    reg: bool,
    active: bool,
    hwnd: HWND,
    bar: HWND,
    prev: HWND,
    bar_visible: bool,
    bar_rc: RECT,
    work_rc: RECT,
    mon_rc: RECT,
    hover: Option<(usize, usize)>, // (layout_idx, zone_idx)
    anim_t: f32,
}

static DRAG_SNAP: SyncCell<RefCell<DragSnapState>> = SyncCell::new(RefCell::new(DragSnapState {
    reg: false,
    active: false,
    hwnd: HWND(std::ptr::null_mut()),
    bar: HWND(std::ptr::null_mut()),
    prev: HWND(std::ptr::null_mut()),
    bar_visible: false,
    bar_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    work_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    mon_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    hover: None,
    anim_t: 0.0,
}));

fn snap_ensure_classes() {
    let mut st = DRAG_SNAP.borrow_mut();
    if st.reg {
        return;
    }
    let hi = HI.get();
    for cls in [SNAP_BAR_CLS, SNAP_PREV_CLS] {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(snap_overlay_proc);
        wc.hInstance = hi;
        wc.lpszClassName = cls;
        unsafe { RegisterClassExW(&wc) };
    }
    st.reg = true;
}

unsafe extern "system" fn snap_overlay_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_TIMER && wp.0 == T_SNAP_DRAG {
        snap_drag_tick();
        return LRESULT(0);
    }
    DefWindowProcW(h, msg, wp, lp)
}

fn snap_bar_dims() -> (i32, i32) {
    // 6 crisp layout cards (88x52 each) + gaps + padding + caption row
    (s(612.0), s(96.0))
}

/// Compute screen-relative card rect for layout `li` and zone rect `(li, zi)` inside the Snap Bar.
fn snap_zone_local_rect(li: usize, zi: usize) -> D2D_RECT_F {
    let pad_x = sf(14.0);
    let top_y = sf(12.0);
    let card_w = sf(88.0);
    let card_h = sf(52.0);
    let gap = sf(11.0);
    let cl = pad_x + li as f32 * (card_w + gap);
    let ct = top_y;
    let pad_in = sf(4.0);
    let inner_w = card_w - pad_in * 2.0;
    let inner_h = card_h - pad_in * 2.0;
    let zgap = sf(2.5);
    let f = DRAG_LAYOUTS[li].zones[zi].1;
    let l = cl + pad_in + inner_w * f[0] + if f[0] > 0.01 { zgap * 0.5 } else { 0.0 };
    let t = ct + pad_in + inner_h * f[1] + if f[1] > 0.01 { zgap * 0.5 } else { 0.0 };
    let r = cl + pad_in + inner_w * f[2] - if f[2] < 0.99 { zgap * 0.5 } else { 0.0 };
    let b = ct + pad_in + inner_h * f[3] - if f[3] < 0.99 { zgap * 0.5 } else { 0.0 };
    rf(l, t, r, b)
}

fn snap_hit_bar(bar_rc: RECT, pt: POINT) -> Option<(usize, usize)> {
    let lx = (pt.x - bar_rc.left) as f32;
    let ly = (pt.y - bar_rc.top) as f32;
    for (li, def) in DRAG_LAYOUTS.iter().enumerate() {
        for zi in 0..def.zones.len() {
            let r = snap_zone_local_rect(li, zi);
            if lx >= r.left - sf(2.0) && lx <= r.right + sf(2.0) && ly >= r.top - sf(2.0) && ly <= r.bottom + sf(2.0) {
                return Some((li, zi));
            }
        }
    }
    None
}

fn snap_paint_bar(bar: HWND, wr: RECT, hover: Option<(usize, usize)>, alpha: u8) {
    let cw = (wr.right - wr.left).max(1);
    let ch = (wr.bottom - wr.top).max(1);
    if MEMDC.get().0.is_null() {
        return;
    }
    ensure_mem(cw, ch);
    let Some(rt) = RT.borrow().clone() else { return };
    let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
    if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
        return;
    }
    let pal = *PALETTE.borrow();
    let light = LIGHT.get();
    let (fw, fh) = (cw as f32, ch as f32);

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }

    // Frosted Fluent glass pill container
    let bg = if light { rgba(248, 250, 253, 0.93) } else { rgba(28, 30, 38, 0.92) };
    let rim = if light { rgba(15, 23, 42, 0.14) } else { rgba(255, 255, 255, 0.14) };
    let card_bg = if light { rgba(15, 23, 42, 0.045) } else { rgba(255, 255, 255, 0.055) };
    let zone_idle = if light { rgba(15, 23, 42, 0.12) } else { rgba(255, 255, 255, 0.16) };
    let zone_edge = if light { rgba(15, 23, 42, 0.22) } else { rgba(255, 255, 255, 0.24) };

    fill_rr(0.0, 0.0, fw, fh, sf(14.0), bg, 1.0);
    if let Some(br_s) = BR.borrow().as_ref() {
        set_color(rim, 1.0);
        let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT {
            rect: rf(0.5, 0.5, fw - 0.5, fh - 0.5),
            radiusX: sf(14.0),
            radiusY: sf(14.0),
        });
        unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
    }

    let pad_x = sf(14.0);
    let top_y = sf(12.0);
    let card_w = sf(88.0);
    let card_h = sf(52.0);
    let gap = sf(11.0);
    for (li, def) in DRAG_LAYOUTS.iter().enumerate() {
        let cl = pad_x + li as f32 * (card_w + gap);
        let card_hot = hover.is_some_and(|(hli, _)| hli == li);
        fill_rr(cl, top_y, cl + card_w, top_y + card_h, sf(8.0), if card_hot { pal.hover } else { card_bg }, 1.0);
        if card_hot {
            if let Some(br_s) = BR.borrow().as_ref() {
                set_color(pal.accent, 0.45);
                let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(cl + 0.5, top_y + 0.5, cl + card_w - 0.5, top_y + card_h - 0.5),
                    radiusX: sf(8.0),
                    radiusY: sf(8.0),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
            }
        }
        for zi in 0..def.zones.len() {
            let zr = snap_zone_local_rect(li, zi);
            let is_hot = hover == Some((li, zi));
            let fill = if is_hot { pal.accent } else { zone_idle };
            fill_rr(zr.left, zr.top, zr.right, zr.bottom, sf(4.5), fill, if is_hot { 0.94 } else { 1.0 });
            if let Some(br_s) = BR.borrow().as_ref() {
                set_color(if is_hot { rgba(255, 255, 255, 0.55) } else { zone_edge }, 1.0);
                let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(zr.left + 0.5, zr.top + 0.5, zr.right - 0.5, zr.bottom - 0.5),
                    radiusX: sf(4.5),
                    radiusY: sf(4.5),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
            }
        }
    }

    let caption = match hover {
        Some((li, zi)) => format!("{}  \u{00B7}  {}", DRAG_LAYOUTS[li].name, DRAG_LAYOUTS[li].zones[zi].0),
        None => "Drag onto a layout zone to snap window".to_string(),
    };
    text(
        &caption,
        TF_XSC.borrow().as_ref(),
        sf(12.0),
        top_y + card_h + sf(4.0),
        fw - sf(12.0),
        fh - sf(4.0),
        if hover.is_some() { pal.text } else { pal.sub },
        1.0,
    );

    let _ = unsafe { rt.EndDraw(None, None) };
    layer_present(bar, &wr, alpha);
}

fn snap_paint_preview(prev: HWND, wr: RECT) {
    let cw = (wr.right - wr.left).max(1);
    let ch = (wr.bottom - wr.top).max(1);
    if MEMDC.get().0.is_null() {
        return;
    }
    ensure_mem(cw, ch);
    let Some(rt) = RT.borrow().clone() else { return };
    let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
    if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
        return;
    }
    let pal = *PALETTE.borrow();
    let (fw, fh) = (cw as f32, ch as f32);
    let inset = sf(6.0);

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    fill_rr(
        inset,
        inset,
        fw - inset,
        fh - inset,
        sf(12.0),
        D2D1_COLOR_F { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: 0.22 },
        1.0,
    );
    if let Some(br_s) = BR.borrow().as_ref() {
        set_color(pal.accent, 0.85);
        let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT {
            rect: rf(inset + 1.0, inset + 1.0, fw - inset - 1.0, fh - inset - 1.0),
            radiusX: sf(12.0),
            radiusY: sf(12.0),
        });
        unsafe { rt.DrawRoundedRectangle(&rr, br_s, sf(2.0), None) };
    }
    let _ = unsafe { rt.EndDraw(None, None) };
    layer_present(prev, &wr, 235);
}

/// Reset the overlay flags and return the handles to hide. Callers pass them to
/// `snap_hide_windows` after dropping the `DRAG_SNAP` borrow, since ShowWindow sends messages.
fn snap_reset_overlays(st: &mut DragSnapState) -> (HWND, HWND) {
    st.bar_visible = false;
    st.hover = None;
    st.anim_t = 0.0;
    (st.bar, st.prev)
}

fn snap_hide_windows(bar: HWND, prev: HWND) {
    if !bar.0.is_null() {
        unsafe {
            let _ = ShowWindow(bar, SW_HIDE);
        }
    }
    if !prev.0.is_null() {
        unsafe {
            let _ = ShowWindow(prev, SW_HIDE);
        }
    }
}

/// Snap `w` to arbitrary fractional bounds `[l, t, r, b]` inside `work`, compensating for DWM invisible frame bounds.
pub fn snap_to_frac(w: HWND, work: RECT, frac: [f32; 4]) {
    if w.0.is_null() || !unsafe { IsWindow(Some(w)) }.as_bool() {
        return;
    }
    snap_prune();
    if is_iconic(w) || is_zoomed(w) {
        unsafe {
            let _ = ShowWindow(w, SW_RESTORE);
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    let (state, has_restore) = snap_with(w, |sl| (sl.state, sl.has_restore));
    if state == W12SN_RESTORED || !has_restore {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetWindowRect(w, &mut rc);
        }
        snap_with(w, |sl| {
            sl.restore = rc;
            sl.has_restore = true;
        });
    }
    let (_, wr, fr) = match monitor_and_frame(w) {
        Some(v) => v,
        None => return,
    };
    let z = frac_to_rect([work.left, work.top, work.right, work.bottom], frac);
    let mut rc = RECT { left: z[0], top: z[1], right: z[2], bottom: z[3] };
    rc.left -= fr.left - wr.left;
    rc.top -= fr.top - wr.top;
    rc.right += wr.right - fr.right;
    rc.bottom += wr.bottom - fr.bottom;
    aether_core::motion::glide_to(w, Some(HWND_TOP), rc.left, rc.top, (rc.right - rc.left).max(160), (rc.bottom - rc.top).max(120), SWP_NOACTIVATE);
    let next = w12_snap_state_for_frac(frac);
    snap_set(w, next, Some(frac));
    snap_restack_siblings(w);
}

/// Create the overlay windows that do not exist yet and return `(bar, prev)`.
/// No `DRAG_SNAP` borrow may be held here: CreateWindowExW sends messages synchronously.
fn snap_ensure_windows() -> (HWND, HWND) {
    let hi = HI.get();
    let (mut bar, mut prev) = {
        let st = DRAG_SNAP.borrow();
        (st.bar, st.prev)
    };
    if prev.0.is_null() {
        prev = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                SNAP_PREV_CLS,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hi),
                None,
            )
            .unwrap_or_default()
        };
    }
    if bar.0.is_null() {
        bar = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                SNAP_BAR_CLS,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hi),
                None,
            )
            .unwrap_or_default()
        };
    }
    {
        let mut st = DRAG_SNAP.borrow_mut();
        st.bar = bar;
        st.prev = prev;
    }
    (bar, prev)
}

fn snap_drag_tick() {
    let (active, drag_h, bar_h) = {
        let st = DRAG_SNAP.borrow();
        (st.active, st.hwnd, st.bar)
    };
    if !active || drag_h.0.is_null() {
        return;
    }
    // Check if mouse button was released (fallback in case MOVESIZEEND arrived late or dropped).
    let lbtn_down = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x01) } < 0;
    if !lbtn_down {
        snap_drag_end(drag_h);
        return;
    }

    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let hm = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return;
    }
    let mon = mi.rcMonitor;
    let work = mi.rcWork;
    let (bw, bh) = snap_bar_dims();
    let bx = mon.left + ((mon.right - mon.left) - bw) / 2;
    let target_by = mon.top + s(8.0);

    let mut st = DRAG_SNAP.borrow_mut();
    st.mon_rc = mon;
    st.work_rc = work;
    let near_top = pt.y <= mon.top + s(20.0) && pt.x >= mon.left + s(60.0) && pt.x <= mon.right - s(60.0);
    let keep_open = st.bar_visible
        && pt.y <= target_by + bh + s(40.0)
        && pt.x >= bx - s(60.0)
        && pt.x <= bx + bw + s(60.0);

    if near_top || keep_open {
        let was_vis = st.bar_visible;
        st.bar_visible = true;
        st.anim_t = (st.anim_t + 0.18).min(1.0);
        let ease = 1.0 - (1.0 - st.anim_t).powi(3);
        let cur_y = target_by - ((1.0 - ease) * sf(18.0)).round() as i32;
        let bar_rc = RECT { left: bx, top: cur_y, right: bx + bw, bottom: cur_y + bh };
        st.bar_rc = bar_rc;

        let new_hover = snap_hit_bar(RECT { left: bx, top: target_by, right: bx + bw, bottom: target_by + bh }, pt);
        let hov_changed = new_hover != st.hover;
        st.hover = new_hover;
        let alpha = (ease * 255.0).round().clamp(40.0, 255.0) as u8;
        let prev_h = st.prev;
        drop(st);

        if !was_vis {
            unsafe {
                let _ = ShowWindow(bar_h, SW_SHOWNOACTIVATE);
            }
        }
        snap_paint_bar(bar_h, bar_rc, new_hover, alpha);
        unsafe {
            let _ = SetWindowPos(bar_h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }

        if hov_changed || !was_vis {
            if let Some((li, zi)) = new_hover {
                let f = DRAG_LAYOUTS[li].zones[zi].1;
                let ww = (work.right - work.left) as f32;
                let hh = (work.bottom - work.top) as f32;
                let prc = RECT {
                    left: work.left + (ww * f[0]).round() as i32,
                    top: work.top + (hh * f[1]).round() as i32,
                    right: work.left + (ww * f[2]).round() as i32,
                    bottom: work.top + (hh * f[3]).round() as i32,
                };
                unsafe {
                    let _ = ShowWindow(prev_h, SW_SHOWNOACTIVATE);
                }
                snap_paint_preview(prev_h, prc);
                unsafe {
                    // Place preview directly behind the dragged window so user sees both dragged app and target zone.
                    let _ = SetWindowPos(prev_h, Some(drag_h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            } else if !prev_h.0.is_null() {
                unsafe {
                    let _ = ShowWindow(prev_h, SW_HIDE);
                }
            }
        }
    } else if st.bar_visible {
        let (bar, prev) = snap_reset_overlays(&mut st);
        drop(st);
        snap_hide_windows(bar, prev);
    }
}

/// Start monitoring window drag (`EVENT_SYSTEM_MOVESIZESTART`) to show the top Snap Layouts Bar.
pub fn snap_drag_start(w: HWND) {
    aether_core::motion::cancel_glide(w);
    if !SHELL_MODE.get() || w.0.is_null() || !is_task_window(w) {
        return;
    }
    let style = unsafe { GetWindowLongW(w, GWL_STYLE) as u32 };
    if (style & WS_THICKFRAME.0) == 0 {
        return;
    }
    snap_ensure_classes();
    let (bar_h, _) = snap_ensure_windows();
    let (old_bar, old_prev) = {
        let mut st = DRAG_SNAP.borrow_mut();
        st.active = true;
        st.hwnd = w;
        snap_reset_overlays(&mut st)
    };
    snap_hide_windows(old_bar, old_prev);
    if !bar_h.0.is_null() {
        aether_core::anim::beat(bar_h, T_SNAP_DRAG);
    }
}

/// Finish window drag (`EVENT_SYSTEM_MOVESIZEEND` or mouse release): if dropped over a Snap Layouts zone,
/// snap the window precisely into that zone and restack its snap siblings!
pub fn snap_drag_end(w: HWND) {
    let (was_active, drag_h, bar_h, drop_target, hide_bar, hide_prev) = {
        let mut st = DRAG_SNAP.borrow_mut();
        if !st.active {
            return;
        }
        let target = if st.bar_visible {
            st.hover.map(|(li, zi)| (DRAG_LAYOUTS[li].zones[zi].1, st.work_rc))
        } else {
            None
        };
        let dh = if !w.0.is_null() && w == st.hwnd { w } else { st.hwnd };
        st.active = false;
        st.hwnd = HWND(std::ptr::null_mut());
        let (hb, hp) = snap_reset_overlays(&mut st);
        (true, dh, hb, target, hb, hp)
    };
    if !was_active {
        return;
    }
    snap_hide_windows(hide_bar, hide_prev);
    if !bar_h.0.is_null() {
        aether_core::anim::beat_end(bar_h, T_SNAP_DRAG);
    }
    if let Some((frac, work)) = drop_target {
        if !drag_h.0.is_null() && unsafe { IsWindow(Some(drag_h)) }.as_bool() {
            // The frame inset is read here, not in the thread below (the glide state is per thread), and before
            // the snap (reading it finishes a running glide, which would skip the animation).
            let inset = monitor_and_frame(drag_h)
                .map(|(_, wr, fr)| [fr.left - wr.left, fr.top - wr.top, wr.right - fr.right, wr.bottom - fr.bottom])
                .unwrap_or([0; 4]);
            snap_to_frac(drag_h, work, frac);
            // Guard against Windows's own top-edge drag-maximize firing immediately after MOVESIZEEND.
            let raw = drag_h.0 as isize;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(40));
                let hw = HWND(raw as *mut c_void);
                if unsafe { IsWindow(Some(hw)) }.as_bool() && is_zoomed(hw) {
                    unsafe {
                        let _ = ShowWindow(hw, SW_RESTORE);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(16));
                    let z = frac_to_rect([work.left, work.top, work.right, work.bottom], frac);
                    let mut rc = RECT { left: z[0], top: z[1], right: z[2], bottom: z[3] };
                    rc.left -= inset[0];
                    rc.top -= inset[1];
                    rc.right += inset[2];
                    rc.bottom += inset[3];
                    unsafe {
                        let _ = SetWindowPos(
                            hw,
                            Some(HWND_TOP),
                            rc.left,
                            rc.top,
                            (rc.right - rc.left).max(160),
                            (rc.bottom - rc.top).max(120),
                            SWP_NOACTIVATE,
                        );
                    }
                }
            });
        }
    }
}

// ============================================================================
// Windows 11-Style Maximize-Button Hover Snap Layouts Flyout (2x3 Grid)
// ============================================================================

const SNAP_FLY_CLS: PCWSTR = w!("AetherRSSnapFlyout");
const SNAP_FLY_DWELL_MS: u128 = 350;

struct SnapFlyoutState {
    reg: bool,
    hwnd: HWND,
    visible: bool,
    target: HWND,
    work_rc: RECT,
    fly_rc: RECT,
    anchor_pt: POINT,
    pinned_by_key: bool,
    hover: Option<(usize, usize)>,
    // Maximize button hover dwell tracker (0% CPU outside top-right 160x56 px corner).
    dwell_hwnd: HWND,
    dwell_since: Option<std::time::Instant>,
    last_cursor: POINT,
    /// Checks in a row that found the pointer at the same place.
    still: u32,
    /// The checks have stopped until the mouse moves.
    asleep: bool,
    cooldown_until: Option<std::time::Instant>,
}

static SNAP_FLY: SyncCell<RefCell<SnapFlyoutState>> = SyncCell::new(RefCell::new(SnapFlyoutState {
    reg: false,
    hwnd: HWND(std::ptr::null_mut()),
    visible: false,
    target: HWND(std::ptr::null_mut()),
    work_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    fly_rc: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    anchor_pt: POINT { x: 0, y: 0 },
    pinned_by_key: false,
    hover: None,
    dwell_hwnd: HWND(std::ptr::null_mut()),
    dwell_since: None,
    last_cursor: POINT { x: i32::MIN, y: i32::MIN },
    still: 0,
    asleep: false,
    cooldown_until: None,
}));

fn snap_fly_dims() -> (i32, i32) {
    // 2 rows x 3 columns of layout cards + caption bar at bottom.
    let w = s(14.0 * 2.0 + 3.0 * 90.0 + 2.0 * 10.0);
    let h = s(12.0 + 2.0 * 54.0 + 10.0 + 26.0);
    (w, h)
}

fn snap_fly_card_rect(li: usize) -> D2D_RECT_F {
    let col = (li % 3) as f32;
    let row = (li / 3) as f32;
    let pad_x = sf(14.0);
    let pad_y = sf(12.0);
    let cw = sf(90.0);
    let ch = sf(54.0);
    let gap = sf(10.0);
    let l = pad_x + col * (cw + gap);
    let t = pad_y + row * (ch + gap);
    rf(l, t, l + cw, t + ch)
}

fn snap_fly_zone_rect(li: usize, zi: usize) -> D2D_RECT_F {
    let card = snap_fly_card_rect(li);
    let pad = sf(4.5);
    let gap = sf(3.0);
    let iw = (card.right - card.left) - pad * 2.0;
    let ih = (card.bottom - card.top) - pad * 2.0;
    let f = DRAG_LAYOUTS[li].zones[zi].1;
    let mut l = card.left + pad + iw * f[0];
    let mut t = card.top + pad + ih * f[1];
    let mut r = card.left + pad + iw * f[2];
    let mut b = card.top + pad + ih * f[3];
    if f[0] > 0.01 { l += gap * 0.5; }
    if f[2] < 0.99 { r -= gap * 0.5; }
    if f[1] > 0.01 { t += gap * 0.5; }
    if f[3] < 0.99 { b -= gap * 0.5; }
    rf(l, t, r, b)
}

fn snap_fly_hit_local(lx: f32, ly: f32) -> Option<(usize, usize)> {
    for (li, def) in DRAG_LAYOUTS.iter().enumerate() {
        for zi in 0..def.zones.len() {
            let zr = snap_fly_zone_rect(li, zi);
            if lx >= zr.left - sf(2.0) && lx <= zr.right + sf(2.0)
                && ly >= zr.top - sf(2.0) && ly <= zr.bottom + sf(2.0)
            {
                return Some((li, zi));
            }
        }
    }
    None
}

fn snap_fly_paint(h: HWND, wr: RECT, hover: Option<(usize, usize)>) {
    let cw = (wr.right - wr.left).max(1);
    let ch = (wr.bottom - wr.top).max(1);
    if MEMDC.get().0.is_null() {
        return;
    }
    ensure_mem(cw, ch);
    let Some(rt) = RT.borrow().clone() else { return };
    let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
    if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
        return;
    }
    let pal = *PALETTE.borrow();
    let light = LIGHT.get();
    let (fw, fh) = (cw as f32, ch as f32);

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }

    let bg = if light { rgba(248, 250, 253, 0.96) } else { rgba(28, 30, 38, 0.96) };
    let rim = if light { rgba(15, 23, 42, 0.16) } else { rgba(255, 255, 255, 0.16) };
    let card_bg = if light { rgba(15, 23, 42, 0.045) } else { rgba(255, 255, 255, 0.055) };
    let zone_idle = if light { rgba(15, 23, 42, 0.13) } else { rgba(255, 255, 255, 0.16) };
    let zone_edge = if light { rgba(15, 23, 42, 0.24) } else { rgba(255, 255, 255, 0.26) };

    fill_rr(0.0, 0.0, fw, fh, sf(12.0), bg, 1.0);
    if let Some(br_s) = BR.borrow().as_ref() {
        set_color(rim, 1.0);
        let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT {
            rect: rf(0.5, 0.5, fw - 0.5, fh - 0.5),
            radiusX: sf(12.0),
            radiusY: sf(12.0),
        });
        unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
    }

    for (li, def) in DRAG_LAYOUTS.iter().enumerate() {
        let cr = snap_fly_card_rect(li);
        let card_hot = hover.is_some_and(|(hli, _)| hli == li);
        fill_rr(cr.left, cr.top, cr.right, cr.bottom, sf(7.0), if card_hot { pal.hover } else { card_bg }, 1.0);
        if card_hot {
            if let Some(br_s) = BR.borrow().as_ref() {
                set_color(pal.accent, 0.5);
                let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(cr.left + 0.5, cr.top + 0.5, cr.right - 0.5, cr.bottom - 0.5),
                    radiusX: sf(7.0),
                    radiusY: sf(7.0),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
            }
        }
        for zi in 0..def.zones.len() {
            let zr = snap_fly_zone_rect(li, zi);
            let is_hot = hover == Some((li, zi));
            let fill = if is_hot { pal.accent } else { zone_idle };
            fill_rr(zr.left, zr.top, zr.right, zr.bottom, sf(4.0), fill, if is_hot { 0.95 } else { 1.0 });
            if let Some(br_s) = BR.borrow().as_ref() {
                set_color(if is_hot { rgba(255, 255, 255, 0.65) } else { zone_edge }, 1.0);
                let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(zr.left + 0.5, zr.top + 0.5, zr.right - 0.5, zr.bottom - 0.5),
                    radiusX: sf(4.0),
                    radiusY: sf(4.0),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br_s, 1.0, None) };
            }
        }
    }

    let caption = match hover {
        Some((li, zi)) => format!("{}  \u{00B7}  {}", DRAG_LAYOUTS[li].name, DRAG_LAYOUTS[li].zones[zi].0),
        None => "Click a zone to snap window".to_string(),
    };
    text(
        &caption,
        TF_XSC.borrow().as_ref(),
        sf(12.0),
        fh - sf(24.0),
        fw - sf(12.0),
        fh - sf(4.0),
        if hover.is_some() { pal.text } else { pal.sub },
        1.0,
    );

    let _ = unsafe { rt.EndDraw(None, None) };
    layer_present(h, &wr, 255);
}

fn snap_fly_ensure_window() -> HWND {
    let existing = SNAP_FLY.borrow().hwnd;
    if !existing.0.is_null() {
        return existing;
    }
    let hi = HI.get();
    if !SNAP_FLY.borrow().reg {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(snap_fly_proc),
            hInstance: hi,
            lpszClassName: SNAP_FLY_CLS,
            hCursor: unsafe { LoadCursorW(None, IDC_HAND).unwrap_or_default() },
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }
        SNAP_FLY.borrow_mut().reg = true;
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            SNAP_FLY_CLS,
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hi),
            None,
        )
        .unwrap_or_default()
    };
    SNAP_FLY.borrow_mut().hwnd = hwnd;
    hwnd
}

pub fn snap_flyout_hide() {
    let (h, prev) = {
        let mut st = SNAP_FLY.borrow_mut();
        st.visible = false;
        st.hover = None;
        st.pinned_by_key = false;
        st.dwell_since = None;
        st.dwell_hwnd = HWND(std::ptr::null_mut());
        (st.hwnd, DRAG_SNAP.borrow().prev)
    };
    if !h.0.is_null() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
    if !prev.0.is_null() && !DRAG_SNAP.borrow().active {
        unsafe {
            let _ = ShowWindow(prev, SW_HIDE);
        }
    }
}

pub fn snap_flyout_open(target: HWND, anchor: POINT, by_key: bool) {
    if target.0.is_null() || !unsafe { IsWindow(Some(target)) }.as_bool() {
        return;
    }
    snap_ensure_classes();
    let (_, prev) = snap_ensure_windows();
    let h = snap_fly_ensure_window();
    if h.0.is_null() {
        return;
    }
    let hm = unsafe { MonitorFromWindow(target, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return;
    }
    let work = mi.rcWork;
    let (fw, fh) = snap_fly_dims();
    let mut x = anchor.x - fw + s(48.0);
    let mut y = anchor.y + s(8.0);
    x = x.clamp(work.left + s(8.0), (work.right - fw - s(8.0)).max(work.left));
    y = y.clamp(work.top + s(8.0), (work.bottom - fh - s(8.0)).max(work.top));
    let fly_rc = RECT { left: x, top: y, right: x + fw, bottom: y + fh };
    snap_hover_wake(); // the same check closes the flyout
    {
        let mut st = SNAP_FLY.borrow_mut();
        st.visible = true;
        st.target = target;
        st.work_rc = work;
        st.fly_rc = fly_rc;
        st.anchor_pt = anchor;
        st.pinned_by_key = by_key;
        st.hover = None;
    }
    if !prev.0.is_null() {
        unsafe {
            let _ = ShowWindow(prev, SW_HIDE);
        }
    }
    snap_fly_paint(h, fly_rc, None);
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

unsafe extern "system" fn snap_fly_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let lx = (lp.0 & 0xFFFF) as u16 as i16 as f32;
            let ly = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
            let new_hov = snap_fly_hit_local(lx, ly);
            let (changed, fly_rc, work, target) = {
                let mut st = SNAP_FLY.borrow_mut();
                let ch = st.hover != new_hov;
                st.hover = new_hov;
                (ch, st.fly_rc, st.work_rc, st.target)
            };
            if changed {
                snap_fly_paint(h, fly_rc, new_hov);
                let prev = DRAG_SNAP.borrow().prev;
                if !prev.0.is_null() {
                    if let Some((li, zi)) = new_hov {
                        let f = DRAG_LAYOUTS[li].zones[zi].1;
                        let ww = (work.right - work.left) as f32;
                        let hh = (work.bottom - work.top) as f32;
                        let prc = RECT {
                            left: work.left + (ww * f[0]).round() as i32,
                            top: work.top + (hh * f[1]).round() as i32,
                            right: work.left + (ww * f[2]).round() as i32,
                            bottom: work.top + (hh * f[3]).round() as i32,
                        };
                        snap_paint_preview(prev, prc);
                        let _ = ShowWindow(prev, SW_SHOWNOACTIVATE);
                        let _ = SetWindowPos(prev, Some(target), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    } else {
                        let _ = ShowWindow(prev, SW_HIDE);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let lx = (lp.0 & 0xFFFF) as u16 as i16 as f32;
            let ly = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
            if msg == WM_LBUTTONUP {
                let picked = snap_fly_hit_local(lx, ly);
                let (target, work) = {
                    let mut st = SNAP_FLY.borrow_mut();
                    st.cooldown_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(700));
                    (st.target, st.work_rc)
                };
                snap_flyout_hide();
                if let Some((li, zi)) = picked {
                    let frac = DRAG_LAYOUTS[li].zones[zi].1;
                    snap_to_frac(target, work, frac);
                    activate_window(target);
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Checks without movement until they stop: about two seconds, longer than the flyout needs to open.
const SNAP_HOVER_REST: u32 = 14;

/// While the pointer rests there is nothing to find, and seven checks a second would keep the processor from sleeping.
/// So they stop, and Windows says when the mouse moves again. True when they stopped.
fn snap_hover_rest(pt: Option<POINT>) -> bool {
    let rests = {
        let mut st = SNAP_FLY.borrow_mut();
        // No pointer (lock screen) counts as one that doesn't move.
        if st.visible || pt.is_some_and(|p| p != st.last_cursor) {
            st.last_cursor = pt.unwrap_or(st.last_cursor);
            st.still = 0;
        } else {
            st.still += 1;
        }
        st.still >= SNAP_HOVER_REST
    };
    if !rests || !snap_tell_mouse_moves(true) {
        return false;
    }
    SNAP_FLY.borrow_mut().asleep = true;
    kill_timer(super::state::T_SNAP_HOVER);
    true
}

/// The mouse moved, or the flyout opened: check again.
pub fn snap_hover_wake() {
    let slept = {
        let mut st = SNAP_FLY.borrow_mut();
        st.still = 0;
        std::mem::take(&mut st.asleep)
    };
    if slept {
        snap_tell_mouse_moves(false);
        super::core_c1::set_timer_loose(super::state::T_SNAP_HOVER, 140, 40);
    }
}

/// For pointers that move without a mouse message (a pen, or a program with more rights in front).
pub fn snap_hover_recheck() {
    if !SNAP_FLY.borrow().asleep {
        return;
    }
    let mut pt = POINT::default();
    // SAFETY: pt is an output parameter.
    if unsafe { GetCursorPos(&mut pt) }.is_ok() && pt != SNAP_FLY.borrow().last_cursor {
        snap_hover_wake();
    }
}

/// Ask for WM_INPUT at the shell's message window with the next mouse movement, or stop that. It is only on while the
/// pointer rests, so movements cost nothing.
fn snap_tell_mouse_moves(on: bool) -> bool {
    use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE};
    let mouse = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { MSG.get() } else { HWND::default() },
    };
    // SAFETY: one complete structure; the window is ours.
    unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

/// Lightweight timer callback (`T_SNAP_HOVER`): detects when the cursor dwells over any foreground
/// window's Maximize button (`HTMAXBUTTON`) for ~350 ms and shows the Windows 11-style Snap Layouts flyout.
/// Zero `SendMessageTimeoutW` overhead whenever the cursor is outside the top-right 160x56 px caption corner.
pub fn snap_hover_tick() {
    if !SHELL_MODE.get() || DRAG_SNAP.borrow().active || PANEL_OPEN.get() >= 0 {
        if SNAP_FLY.borrow().visible {
            snap_flyout_hide();
        }
        return;
    }
    let mut pt = POINT::default();
    let known = unsafe { GetCursorPos(&mut pt) }.is_ok();
    if snap_hover_rest(known.then_some(pt)) || !known {
        return;
    }
    let lbtn = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x01) } < 0;
    let esc = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x1B) } < 0;

    // 1. If flyout is already visible, dismiss cleanly when Esc pressed, foreground changed, or cursor leaves bridge+flyout.
    if SNAP_FLY.borrow().visible {
        let (target, fly_rc, anchor, by_key) = {
            let st = SNAP_FLY.borrow();
            (st.target, st.fly_rc, st.anchor_pt, st.pinned_by_key)
        };
        if esc || target.0.is_null() || !unsafe { IsWindow(Some(target)) }.as_bool() {
            snap_flyout_hide();
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        if !fg.0.is_null() && fg != target && fg != SNAP_FLY.borrow().hwnd {
            snap_flyout_hide();
            return;
        }
        let pad = s(22.0);
        let in_fly = pt.x >= fly_rc.left - pad
            && pt.x <= fly_rc.right + pad
            && pt.y >= fly_rc.top - pad
            && pt.y <= fly_rc.bottom + pad;
        let in_anchor = pt.x >= anchor.x - s(48.0)
            && pt.x <= anchor.x + s(48.0)
            && pt.y >= anchor.y - s(36.0)
            && pt.y <= fly_rc.top + s(8.0);
        if !by_key && !in_fly && !in_anchor {
            snap_flyout_hide();
        } else if by_key && lbtn && !in_fly {
            snap_flyout_hide();
        }
        return;
    }

    if lbtn {
        let mut st = SNAP_FLY.borrow_mut();
        st.dwell_since = None;
        return;
    }
    if SNAP_FLY.borrow().cooldown_until.is_some_and(|t| std::time::Instant::now() < t) {
        return;
    }

    // Fast reject: only probe HTMAXBUTTON when cursor sits inside the foreground window's top-right
    // caption band (uses DWM extended frame bounds & per-window DPI so maximized / high-DPI windows
    // never lose their top border to invisible shadow frames).
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() || !is_task_window(fg) || is_iconic(fg) {
        SNAP_FLY.borrow_mut().dwell_since = None;
        return;
    }
    let mut wr = RECT::default();
    let dwm_ok = unsafe {
        windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
            fg,
            windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut wr as *mut RECT as *mut std::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !dwm_ok && unsafe { GetWindowRect(fg, &mut wr) }.is_err() {
        return;
    }
    let win_dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(fg) };
    let ws = if win_dpi >= 96 { win_dpi as f32 / 96.0 } else { (s(96.0) as f32) / 96.0 };
    let near_caption_right = pt.x >= wr.right - (220.0 * ws).round() as i32
        && pt.x <= wr.right + (8.0 * ws).round() as i32
        && pt.y >= wr.top - (8.0 * ws).round() as i32
        && pt.y <= wr.top + (72.0 * ws).round() as i32;
    if !near_caption_right {
        SNAP_FLY.borrow_mut().dwell_since = None;
        return;
    }

    // Query WM_NCHITTEST safely with 60ms abort-if-hung timeout so busy browsers/apps don't drop probes.
    let lp = LPARAM((((pt.y as u16 as u32) << 16) | (pt.x as u16 as u32)) as isize);
    let mut ht = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            fg,
            WM_NCHITTEST,
            WPARAM(0),
            lp,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            60,
            Some(&mut ht),
        )
    };
    if ok.0 == 0 {
        // Transient timeout while the app is busy: keep existing dwell timer rather than resetting it.
        return;
    }
    if ht != HTMAXBUTTON as usize {
        SNAP_FLY.borrow_mut().dwell_since = None;
        return;
    }

    let now = std::time::Instant::now();
    let should_open = {
        let mut st = SNAP_FLY.borrow_mut();
        if st.dwell_hwnd != fg || st.dwell_since.is_none() {
            st.dwell_hwnd = fg;
            st.dwell_since = Some(now);
            false
        } else {
            st.dwell_since.is_some_and(|t| now.duration_since(t).as_millis() >= SNAP_FLY_DWELL_MS)
        }
    };
    if should_open {
        snap_flyout_open(fg, POINT { x: pt.x, y: wr.top + (34.0 * ws).round() as i32 }, false);
    }
}
