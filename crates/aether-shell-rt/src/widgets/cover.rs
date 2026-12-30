//! Which widgets nobody can see, because windows lie over them: on every screen, and also when several windows cover one
//! widget together. Such a widget isn't drawn, and what only it needs isn't read.
//!
//! Looked at when Windows tells of a window that came to the front, moved, was minimized or closed, and once a minute
//! with the clock. There is no timer for it.

use windows::Win32::UI::WindowsAndMessaging::{GetLayeredWindowAttributes, LAYERED_WINDOW_ATTRIBUTES_FLAGS};
use crate::bar::{MAXPILLS, PILLS, P_TOP, Pill};
use crate::prelude::*;
use crate::win::w12_invalidate;
use super::place::widgets_visibility;

/// More windows than this are not looked at: then a widget is drawn although nobody sees it, never the other way round.
const MOST: usize = 48;
/// A gap this small between two windows isn't a view of the widget below.
const GAP: i32 = 2;

pub(super) fn widget_covered(p: &Pill) -> bool {
    p.covered
}

/// Is all of `r` behind the windows `over`?
fn hidden(r: RECT, over: &[RECT]) -> bool {
    if r.right - r.left <= GAP || r.bottom - r.top <= GAP {
        return true;
    }
    for (i, w) in over.iter().enumerate() {
        let (l, t) = (r.left.max(w.left), r.top.max(w.top));
        let (rr, b) = (r.right.min(w.right), r.bottom.min(w.bottom));
        if l >= rr || t >= b {
            continue;
        }
        // What this window leaves free: above, below, left and right of it. The other windows have to cover that.
        let rest = [
            RECT { bottom: t, ..r },
            RECT { top: b, ..r },
            RECT { left: r.left, top: t, right: l, bottom: b },
            RECT { left: rr, top: t, right: r.right, bottom: b },
        ];
        return rest.into_iter().all(|p| hidden(p, &over[i + 1..]));
    }
    false
}

/// The windows above the widgets, from the front to the back.
struct Over {
    /// The windows of the widgets that are shown; empty places are null.
    own: [HWND; MAXPILLS as usize],
    at: [RECT; MOST],
    n: usize,
}

/// Can nothing be seen through this window?
fn solid(h: HWND) -> bool {
    // SAFETY: questions about a window; the results are locals.
    unsafe {
        if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 == 0 {
            return true;
        }
        let (mut alpha, mut how) = (0u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
        // Fails for windows that bring a picture with transparency.
        GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut how)).is_ok()
            && how.0 & LWA_COLORKEY.0 == 0
            && (how.0 & LWA_ALPHA.0 == 0 || alpha == 255)
    }
}

unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
    // SAFETY: `lp` is the `Over` of `widgets_cover`, which waits for this call.
    let o = &mut *(lp.0 as *mut Over);
    if o.n == MOST || o.own.contains(&h) {
        return BOOL(0); // everything after a widget lies below the widgets
    }
    if let Some(r) = aether_core::proc::cover_area(h).filter(|_| solid(h)) {
        o.at[o.n] = r;
        o.n += 1;
    }
    BOOL(1)
}

/// Looks again which widgets are covered. One that comes into view is drawn at once: it kept its old picture so far.
pub fn widgets_cover() {
    let none = HWND(std::ptr::null_mut());
    let own = std::array::from_fn(|i| PILLS.borrow().get(i).filter(|p| i >= P_TOP as usize && p.shown).map_or(none, |p| p.h));
    let mut o = Over { own, at: [RECT::default(); MOST], n: 0 };
    if o.own.iter().all(|h| h.0.is_null()) {
        return;
    }
    // Edit Desktop shows pictures of the widgets, so there they are always up to date.
    if !super::stage::stage_on() {
        // SAFETY: the callback runs only during this call. It "fails" when the callback ends it.
        let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut o) as isize)) };
    }
    let mut changed = false;
    for i in P_TOP as usize..MAXPILLS as usize {
        let Some(p) = PILLS.borrow().get(i).copied() else { break };
        if p.h.0.is_null() {
            continue;
        }
        let now = p.shown && hidden(RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht }, &o.at[..o.n]);
        if now != p.covered {
            PILLS.borrow_mut()[i].covered = now;
            changed = true;
            if !now {
                w12_invalidate(p.h, None, false);
            }
        }
    }
    if changed {
        widgets_visibility();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn a_widget_is_hidden_only_when_nothing_of_it_shows() {
        let w = r(100, 100, 400, 300);
        assert!(!hidden(w, &[]));
        assert!(hidden(w, &[r(0, 0, 1920, 1040)]));
        assert!(!hidden(w, &[r(0, 0, 399, 200)]));
        assert!(!hidden(w, &[r(500, 0, 900, 900)]), "a window beside it");
    }

    #[test]
    fn several_windows_can_cover_it_together() {
        let w = r(100, 100, 400, 300);
        assert!(hidden(w, &[r(0, 0, 250, 900), r(250, 0, 900, 900)]), "two halves");
        assert!(hidden(w, &[r(0, 0, 249, 900), r(251, 0, 900, 900)]), "with a thin gap");
        assert!(!hidden(w, &[r(0, 0, 240, 900), r(260, 0, 900, 900)]), "with a wide gap");
        assert!(hidden(w, &[r(150, 150, 350, 250), r(0, 0, 900, 150), r(0, 250, 900, 900), r(0, 0, 160, 900), r(340, 0, 900, 900)]));
        assert!(!hidden(w, &[r(150, 150, 350, 250), r(0, 0, 900, 150), r(0, 250, 900, 900), r(0, 0, 160, 900)]));
    }

    #[test]
    fn a_widget_on_the_second_screen_counts_there() {
        let w = r(-1800, 200, -1500, 400);
        assert!(!hidden(w, &[r(0, 0, 1920, 1200)]));
        assert!(hidden(w, &[r(0, 0, 1920, 1200), r(-1928, -8, 8, 1088)]));
    }
}
