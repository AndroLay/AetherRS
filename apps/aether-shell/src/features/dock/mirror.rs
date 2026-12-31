//! The taskbar on every screen (`[shell] allscreens=1`).
//!
//! The other screens show the picture of the real taskbar: when it is drawn, the same picture goes to one more window
//! per screen. Nothing is drawn or measured twice. Clicks there do the same as on the real one, and panels open on the
//! screen that was clicked. Moving icons around works on the real one only.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::BLENDFUNCTION;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};
use aether_shell_rt::bar::{NBOTTOM, PILLS};
use aether_shell_rt::drawing::MEMDC;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::QUITTING;
use aether_shell_rt::win::{HI, reg_class, w12_invalidate};

#[derive(Clone, Copy)]
struct Copy1 {
    h: HWND,
    /// The part of the taskbar it shows, and how far it is from there.
    pi: i32,
    dx: i32,
    dy: i32,
}

static ALL: SyncCell<RefCell<Vec<Copy1>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Added to the place where a panel opens, while a click on a copy is handled.
static OFFSET: SyncCell<Cell<(i32, i32)>> = SyncCell::new(Cell::new((0, 0)));

pub fn anchor_offset() -> (i32, i32) {
    OFFSET.get()
}

fn wanted() -> bool {
    aether_shell_rt::prefs::ALL_SCREENS.get()
}

/// The other screens may still have the space kept free from before: true until it was given back once.
static KEPT_FREE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));

/// Where a part of the taskbar goes on another screen: in the middle as on its own, and as far from the same edge.
/// `r` = the part, `from` = its screen, `to` = the other one (left, top, right, bottom).
pub fn place_on(r: [i32; 4], from: [i32; 4], to: [i32; 4]) -> (i32, i32) {
    let (w, fw, tw) = (r[2] - r[0], from[2] - from[0], to[2] - to[0]);
    let x = if w >= fw || r[0] - from[0] <= 0 {
        to[0] + (tw - w).max(0) / 2 // the whole width
    } else {
        // The same distance from the middle of the screen.
        let off = (r[0] + r[2]) / 2 - (from[0] + from[2]) / 2;
        let x = (to[0] + to[2]) / 2 + off - w / 2;
        x.clamp(to[0], (to[2] - w).max(to[0]))
    };
    let upper = r[1] - from[1] < from[3] - r[3];
    let y = if upper { to[1] + (r[1] - from[1]) } else { to[3] - (from[3] - r[1]) };
    (x, y)
}

unsafe extern "system" fn copy_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let me = ALL.borrow().iter().find(|c| c.h == h).copied();
    let Some(c) = me else { return DefWindowProcW(h, m, wp, lp) };
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP | WM_MBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = (lp.0 >> 16) as i16 as i32;
            let at = crate::features::bar_place::along(c.pi, x, y);
            let hit = super::clicks::hit_item(c.pi, at);
            if hit >= 0 && !crate::shell::widgets::wg_is_edit_mode() {
                OFFSET.set((c.dx, c.dy));
                super::clicks::activate_item(hit, m == WM_MBUTTONUP);
                OFFSET.set((0, 0));
            } else if hit < 0 && m == WM_LBUTTONUP {
                super::clicks::click_at_end(c.pi, at);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP | WM_MOUSEWHEEL => {
            // Menus open at the mouse, so the real one can do it.
            let real = PILLS.borrow().get(c.pi as usize).map(|p| p.h).unwrap_or_default();
            SendMessageW(real, m, Some(wp), Some(lp))
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// After the taskbar got its place: make, move, and remove the copies.
pub fn arrange() {
    if !wanted() && ALL.borrow().is_empty() {
        return; // off, as for most people: costs nothing
    }
    let mut old = std::mem::take(&mut *ALL.borrow_mut());
    let mut new = Vec::new();
    if wanted() && !QUITTING.get() {
        let main = crate::shell::monitors::target_monitor().monitor;
        let side = |r: &RECT| [r.left, r.top, r.right, r.bottom];
        for m in crate::shell::monitors::enumerate_monitors().iter().filter(|m| m.monitor != main) {
            for pi in 0..NBOTTOM {
                let p = PILLS.borrow()[pi as usize];
                if p.h.0.is_null() || !p.want || !p.shown {
                    continue;
                }
                let (x, y) = if crate::features::bar_place::side_of(pi) == 0 {
                    place_on([p.x, p.y, p.x + p.w, p.y + p.ht], side(&main), side(&m.monitor))
                } else {
                    // Standing: the same on a turned screen.
                    let turned = |r: &RECT| [r.top, r.left, r.bottom, r.right];
                    let (y, x) = place_on([p.y, p.x, p.y + p.ht, p.x + p.w], turned(&main), turned(&m.monitor));
                    (x, y)
                };
                let (dx, dy) = (x - p.x, y - p.y);
                // Take a window that is there already, best the one that was in this place.
                let at = old.iter().position(|c| c.pi == pi && c.dx == dx && c.dy == dy).or_else(|| old.iter().position(|c| c.pi == pi));
                let h = match at {
                    Some(i) => old.swap_remove(i).h,
                    None => {
                        reg_class(w!("AetherRSBarCopy"), Some(copy_proc), WNDCLASS_STYLES(0), true);
                        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
                        // SAFETY: plain window creation on the UI thread.
                        unsafe { CreateWindowExW(ex, w!("AetherRSBarCopy"), PCWSTR::null(), WS_POPUP, x, y, p.w, p.ht, None, None, Some(HI.get()), None) }.unwrap_or_default()
                    }
                };
                if h.0.is_null() {
                    continue;
                }
                // SAFETY: our own window.
                let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), x, y, p.w, p.ht, SWP_NOACTIVATE | SWP_SHOWWINDOW) };
                new.push(Copy1 { h, pi, dx, dy });
                w12_invalidate(p.h, None, false); // the picture comes with the next drawing
            }
        }
    }
    *ALL.borrow_mut() = new;
    for c in old {
        // SAFETY: our own window; nothing uses it any more.
        let _ = unsafe { DestroyWindow(c.h) };
    }
}

/// The real part `pi` has just been drawn into MEMDC and shown at `wr`.
pub fn show(pi: i32, wr: &RECT, alpha: u8) {
    if ALL.borrow().is_empty() {
        return;
    }
    let sz = SIZE { cx: wr.right - wr.left, cy: wr.bottom - wr.top };
    let zero = POINT::default();
    let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 1 };
    for c in ALL.borrow().iter().filter(|c| c.pi == pi) {
        let at = POINT { x: wr.left + c.dx, y: wr.top + c.dy };
        // SAFETY: MEMDC holds the picture that was just drawn; every pointer lives for the call.
        let _ = unsafe { UpdateLayeredWindow(c.h, None, Some(&at), Some(&sz), Some(MEMDC.get()), Some(&zero), COLORREF(0), Some(&bf), ULW_ALPHA) };
    }
}

pub fn work_areas_ex(reserve: bool, force: bool) {
    if !wanted() && !KEPT_FREE.get() {
        return;
    }
    KEPT_FREE.set(wanted());
    let main = crate::shell::monitors::target_monitor().monitor;
    let [bottom, top, left, right] = if reserve && wanted() { super::hide::space(crate::features::bar_place::all_reserved()) } else { [0; 4] };
    for m in crate::shell::monitors::enumerate_monitors().iter().filter(|m| m.monitor != main) {
        let mut r = m.monitor;
        r.top += top;
        r.bottom -= bottom;
        r.left += left;
        r.right -= right;
        if r != m.work {
            let snap = super::fit::snapshot_monitor_windows(m.monitor);
            // SAFETY: r lives for the call; Windows applies it to the screen it lies on.
            let ok = unsafe { SystemParametersInfoW(SPI_SETWORKAREA, 0, Some((&raw mut r).cast()), SPIF_SENDCHANGE) }.is_ok();
            if ok {
                super::fit::apply_monitor_windows(&snap, m.work, r, force || reserve);
            }
        } else if force && reserve && wanted() {
            let snap = super::fit::snapshot_monitor_windows(m.monitor);
            super::fit::apply_monitor_windows(&snap, m.work, r, true);
        }
    }
}
