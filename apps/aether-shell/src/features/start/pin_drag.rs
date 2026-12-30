//! Moving a pinned program with the mouse.

use aether_shell_rt::bar::MAXAPPS;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::{APPS, save_apps};
use aether_shell_rt::win::s;
use crate::features::panel_area::ids::PAN_ID_START_PIN;
use super::state::START;

/// A pinned program that is moved.
pub(super) struct PinDragState {
    /// Pinned app drag-and-drop reorder state (`0.8.0`).
    pub(super) app: Cell<i32>,
    pub(super) on: Cell<bool>,
    pub(super) at: Cell<POINT>,
    pub(super) over: Cell<i32>,
}

impl PinDragState {
    pub(super) const fn new() -> Self {
        Self {
            app: Cell::new(-1),
            on: Cell::new(false),
            at: Cell::new(POINT { x: 0, y: 0 }),
            over: Cell::new(-1),
        }
    }
}

static ST_PIN_DRAG_PT0: SyncCell<Cell<POINT>> = SyncCell::new(Cell::new(POINT { x: 0, y: 0 }));

pub fn start_pin_drag_active() -> bool {
    START.drag.app.get() >= 0
}

pub fn start_pin_drag_down(ai: i32, x: i32, y: i32) {
    START.drag.app.set(ai);
    START.drag.on.set(false);
    ST_PIN_DRAG_PT0.set(POINT { x, y });
    START.drag.at.set(POINT { x, y });
    START.drag.over.set(-1);
}

pub fn start_pin_drag_move(x: i32, y: i32, hit_id: i32) -> bool {
    let ai = START.drag.app.get();
    if ai < 0 {
        return false;
    }
    let p0 = ST_PIN_DRAG_PT0.get();
    START.drag.at.set(POINT { x, y });
    if !START.drag.on.get() {
        let thresh = s(6.0).max(5);
        if (x - p0.x).abs() >= thresh || (y - p0.y).abs() >= thresh {
            START.drag.on.set(true);
        }
    }
    if START.drag.on.get() {
        let over = if hit_id >= PAN_ID_START_PIN && hit_id < PAN_ID_START_PIN + MAXAPPS {
            let candidate = hit_id - PAN_ID_START_PIN;
            if candidate != ai { candidate } else { -1 }
        } else {
            -1
        };
        START.drag.over.set(over);
        return true;
    }
    false
}

/// The mouse was taken away in the middle of it: nothing is moved. `true` = there was a drag to end.
pub fn start_pin_drag_cancel() -> bool {
    START.drag.on.set(false);
    START.drag.over.set(-1);
    START.drag.app.replace(-1) >= 0
}

/// Finish a Pinned drag; returns `true` when an actual drag happened (caller should NOT launch the app).
pub fn start_pin_drag_up(hit_id: i32) -> bool {
    let src_ai = START.drag.app.replace(-1);
    let was_drag = START.drag.on.replace(false);
    let last_over = START.drag.over.replace(-1);
    if !was_drag || src_ai < 0 {
        return false;
    }
    let dst_ai = if hit_id >= PAN_ID_START_PIN && hit_id < PAN_ID_START_PIN + MAXAPPS {
        hit_id - PAN_ID_START_PIN
    } else {
        last_over
    };
    if dst_ai >= 0 && dst_ai != src_ai {
        let mut order: Vec<i32> = START.lists.pinned.borrow().clone();
        if let (Some(from_i), Some(to_i)) = (
            order.iter().position(|&x| x == src_ai),
            order.iter().position(|&x| x == dst_ai),
        ) {
            let moved = order.remove(from_i);
            order.insert(to_i, moved);
            {
                let mut apps = APPS.borrow_mut();
                for (slot, &ai) in order.iter().enumerate() {
                    if let Some(a) = apps.get_mut(ai as usize) {
                        a.spin = (slot + 1) as i32;
                    }
                }
            }
            *START.lists.pinned.borrow_mut() = order;
            save_apps();
        }
    }
    true
}
