//! What is remembered of each snapped window: its state, the rectangle before, and where it was put.

use std::ffi::c_void;
use std::mem::size_of;
use aether_shell_rt::prelude::*;
use aether_shell_rt::window_identity::is_task_window;
use crate::tasks_logic::{W12SN_MAX, W12SN_RESTORED, w12_snap_state_for_frac};

// The prelude doesn't export Dwm.
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};

/// Most windows remembered.
const SNAP_MAX_SLOTS: usize = 32;

/// What is known of a window: the last state it was given, and the rectangle it had before.
#[derive(Clone, Copy)]
pub(super) struct SnapSlot {
    pub(super) hwnd: HWND,
    pub(super) state: i32,
    pub(super) has_restore: bool,
    pub(super) restore: RECT,
    /// Its last snap area (part of the work area: left, top, right, bottom); None = not snapped. For snap groups.
    pub(super) frac: Option<[f32; 4]>,
    /// The windows snapped beside it have the same number; 0 = none.
    pub(super) group: u32,
    /// The work area the window was put into.
    pub(super) work: RECT,
    /// Monitor handle at the last snap; still usable after the window is destroyed.
    pub(super) mon: isize,
}

static SNAP_SLOTS: SyncCell<RefCell<Vec<SnapSlot>>> = SyncCell::new(RefCell::new(Vec::new()));


/// Remembers the state and snap area of `h`. It leaves its group; `groups` finds it one that suits the new area.
pub(super) fn snap_set(h: HWND, state: i32, frac: Option<[f32; 4]>) {
    let mon = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize;
    let work = super::place::work_of(h).unwrap_or_default();
    snap_with(h, |sl| {
        sl.state = state;
        sl.frac = frac;
        sl.group = 0;
        sl.mon = mon;
        sl.work = work;
    });
}

/// The edges of a snapped window were moved: it has another area now and stays in its group. `None` = it left both.
pub(super) fn set_area(h: HWND, area: Option<[f32; 4]>) {
    snap_with(h, |sl| {
        sl.frac = area;
        sl.state = area.map_or(W12SN_RESTORED, w12_snap_state_for_frac);
        if area.is_none() {
            sl.group = 0;
        }
    });
}

/// Reads or changes the note about `h`. Only borrowed inside this function, never across Win32 calls.
pub(super) fn snap_with<R>(h: HWND, f: impl FnOnce(&mut SnapSlot) -> R) -> R {
    let mut slots = SNAP_SLOTS.borrow_mut();
    let i = slot_index(&mut slots, h);
    f(&mut slots[i])
}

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
        group: 0,
        mon: 0,
        work: RECT::default(),
    });
    slots.len() - 1
}

/// Drops the notes of windows that are gone, so that a new window with the same HWND doesn't get them.
pub(super) fn snap_prune() {
    SNAP_SLOTS
        .borrow_mut()
        .retain(|sl| unsafe { IsWindow(Some(sl.hwnd)) }.as_bool());
}

/// Can the window be put into an area? Dialogs of a fixed size can't, and a program that runs as administrator doesn't
/// let the desktop move it.
pub(super) fn takes_area(w: HWND) -> bool {
    // SAFETY: a plain question; a window that is gone gives 0.
    let style = unsafe { GetWindowLongW(w, GWL_STYLE) } as u32;
    style & WS_THICKFRAME.0 != 0 && is_task_window(w) && aether_core::proc::may_move(w)
}

/// What the window has at this point of the screen (`HTCAPTION`, `HTMAXBUTTON`, …). `None` = it didn't answer in time.
pub(super) fn hit_test(w: HWND, pt: POINT) -> Option<u32> {
    let at = LPARAM((((pt.y as u16 as u32) << 16) | (pt.x as u16 as u32)) as isize);
    let mut answer = 0usize;
    // SAFETY: the output is ours; a hung window is given up after 60 ms.
    let ok = unsafe { SendMessageTimeoutW(w, WM_NCHITTEST, WPARAM(0), at, SMTO_ABORTIFHUNG | SMTO_BLOCK, 60, Some(&mut answer)) };
    (ok.0 != 0).then_some(answer as u32)
}

/// Is the window in the area it was snapped into?
pub(super) fn in_area(w: HWND) -> Option<[f32; 4]> {
    let f = SNAP_SLOTS.borrow().iter().find(|sl| sl.hwnd == w)?.frac?;
    let (work, _, fr) = monitor_and_frame(w)?;
    (!is_iconic(w) && !is_zoomed(w) && super::groups::frac_matches(&work, &fr, &f)).then_some(f)
}

/// Notes where the window was before it is snapped: Win+Down and dragging it out give that back. A window that is in
/// an area already keeps the note it has, also when it was maximized from there (`zoomed`).
pub(super) fn keep_free_rect(w: HWND, zoomed: bool) {
    let placed = in_area(w).is_some();
    let mut rc = RECT::default();
    // SAFETY: the output is ours.
    let known = unsafe { GetWindowRect(w, &mut rc) }.is_ok();
    snap_with(w, |sl| {
        if known && !(sl.has_restore && (placed || zoomed && sl.state == W12SN_MAX)) {
            sl.restore = rc;
            sl.has_restore = true;
        }
    });
}

pub(super) fn is_iconic(w: HWND) -> bool {
    unsafe { IsIconic(w) }.as_bool()
}

pub(super) fn is_zoomed(w: HWND) -> bool {
    unsafe { IsZoomed(w) }.as_bool()
}

/// The work area of the screen of `w`, its `GetWindowRect`, and its invisible frame (`DWMWA_EXTENDED_FRAME_BOUNDS`).
/// `None` when the screen can't be read. When DWM fails, the frame = `GetWindowRect`.
pub(super) fn monitor_and_frame(w: HWND) -> Option<(RECT, RECT, RECT)> {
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

/// A copy, so that windows can be asked and moved with it.
pub(super) fn all() -> Vec<SnapSlot> {
    SNAP_SLOTS.borrow().clone()
}

/// Takes the window out and gives what was known of it.
pub(super) fn forget(h: HWND) -> Option<SnapSlot> {
    let mut slots = SNAP_SLOTS.borrow_mut();
    let i = slots.iter().position(|sl| sl.hwnd == h);
    i.map(|i| slots.remove(i))
}
