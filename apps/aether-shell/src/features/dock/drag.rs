//! Moving an icon to another place on the taskbar.

use aether_shell_rt::bar::{ITEMS, MAXAPPS};
use aether_shell_rt::programs::save_apps;
use crate::features::dock::state::{SETTLE_APP, SETTLE_K};

/// The widget being pressed or dragged; -1 = none.
use std::cell::Cell;
use crate::sync::SyncCell;
use aether_shell_rt::bar::{MAXITEMS, NITEMS};
use aether_shell_rt::programs::APPS;
use aether_shell_rt::bar::IT_APP;
use crate::features::dock::state::DRAG_ITEM;
/// Command line of process `pid` (re-exported from `aether_core::proc`).
pub use aether_core::proc::process_cmdline;

pub static DRAG_PILL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DRAG_FROM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DRAG_TO: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DRAG_DOWN_X: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static DRAG_X: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// The order of the app items that can be dragged.
pub static NSLOTS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static SLOTS: SyncCell<Cell<[i32; MAXITEMS as usize]>> = SyncCell::new(Cell::new([0; MAXITEMS as usize]));

/// where an item belongs while a program is dragged.
pub fn drag_target_x(i: i32) -> f32 {
    let items = ITEMS.borrow();
    let xi = |k: i32| items.get(k as usize).map_or(0.0, |it| it.x);
    let slots = SLOTS.get();
    let ns = NSLOTS.get();
    if i == DRAG_ITEM.get() {
        if ns <= 0 {
            return xi(i);
        }
        let lo = xi(slots[0]);
        let hi = xi(slots[(ns - 1) as usize]);
        let x = DRAG_X.get() as f32 - items.get(i as usize).map_or(0.0, |it| it.w) / 2.0;
        return if x < lo { lo } else if x > hi { hi } else { x };
    }
    let mut k = -1;
    for s in 0..ns {
        if slots[s as usize] == i {
            k = s;
        }
    }
    if k < 0 {
        return xi(i);
    }
    let mut e = k;
    let (from, to) = (DRAG_FROM.get(), DRAG_TO.get());
    if from < to && k > from && k <= to {
        e = k - 1;
    } else if from > to && k >= to && k < from {
        e = k + 1;
    }
    xi(slots[e as usize])
}

/// ends dragging a program's icon. When the order changed: move it in `APPS`, save, arrange again.
pub fn finish_drag() {
    let from = DRAG_FROM.get();
    let to = DRAG_TO.get();
    let nslots = NSLOTS.get();
    let slots = SLOTS.get();
    // The app in slot `s` (`SLOTS` -> `ITEMS`). -1 out of range.
    let slot_app = |s: i32| -> i32 {
        if s < 0 || s >= nslots {
            return -1;
        }
        ITEMS.borrow().get(slots[s as usize] as usize).map_or(-1, |it| it.app)
    };
    if from < 0 || to < 0 || from == to || from >= nslots || to >= nslots {
        // Back in its place: the icon's size still goes back smoothly.
        if from >= 0 && from < nslots {
            SETTLE_APP.set(slot_app(from));
            SETTLE_K.set(1.0);
        }
        super::anim::start_anim();
        return;
    }
    let a = slot_app(from);
    let b = slot_app(to);
    let napps_len = APPS.borrow().len() as i32;
    if a < 0 || b < 0 || a >= napps_len || b >= napps_len || a >= MAXAPPS || b >= MAXAPPS {
        // An invalid index: don't move anything.
        SETTLE_APP.set(a);
        SETTLE_K.set(1.0);
        super::anim::start_anim();
        return;
    }
    // Where the items are drawn before the order changes (the held icon is at the pointer).
    let mut drawn = vec![0.0f32; MAXAPPS as usize];
    let mut seen = vec![false; MAXAPPS as usize];
    {
        let items = ITEMS.borrow();
        let n = NITEMS.get().max(0) as usize;
        for it in items.iter().take(n) {
            if it.ty == IT_APP && it.app >= 0 && it.app < MAXAPPS {
                drawn[it.app as usize] = it.dx;
                seen[it.app as usize] = true;
            }
        }
    }
    // Take out element `a`, insert it at `b`.
    {
        let mut apps = APPS.borrow_mut();
        let tmp = apps.remove(a as usize);
        apps.insert(b as usize, tmp);
    }
    save_apps();
    super::place::relayout(); // every item is in its new slot at once; the drawn positions are put back below, so that they glide
    {
        let mut items = ITEMS.borrow_mut();
        let n = NITEMS.get().max(0) as usize;
        for it in items.iter_mut().take(n) {
            if it.ty != IT_APP {
                continue;
            }
            let nn = it.app; // this program's new index
            let mut o = nn; // its old index (the reverse of the move above)
            if nn == b {
                o = a;
            } else if a < b && nn >= a && nn < b {
                o = nn + 1;
            } else if a > b && nn > b && nn <= a {
                o = nn - 1;
            }
            if o >= 0 && o < MAXAPPS && seen[o as usize] {
                it.dx = drawn[o as usize];
            }
        }
    }
    SETTLE_APP.set(b); // the dropped icon starts at the size it was dragged with
    SETTLE_K.set(1.0);
    super::anim::start_anim();
}
