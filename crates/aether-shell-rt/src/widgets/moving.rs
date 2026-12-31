//! Edit mode: moving and resizing with the mouse, and with the keys.

use aether_widget_sdk::WidgetBoard;
use crate::bar::{PILLS, WG_MODE, WG_PILL, WG_SCALE};
use crate::prefs::WIDGETS;
use crate::prelude::*;
use crate::settings::save_settings;
use crate::win::{s, sf};
use super::bar::bar_here;
use super::bar_shelf::bar_room;
use super::board::{wg_id_for_pill, wg_scale, wg_slot_idx, widgets_save};
use super::guides::{wg_drop_point, wg_guides};
use super::history::wg_remember;
use super::place::{shown_scale, wg_base, wg_clamp, wg_pin};
use super::shelf::{gallery_repaint, wg_shelf_show};
use super::stage::{edit_capture, edit_cursor, stage_size};
use super::state::WG;
use super::studio_layout::studio_repaint;

/// A widget that is moved or resized.
pub(super) struct MovingState {
    /// ---- Drag / resize state ----
    pub(super) down: Cell<POINT>,
    pub(super) rect: Cell<RECT>,
    pub(super) scale: Cell<f32>,
    /// Active desktop widget edit-mode session (always starts `false` so widgets are locked against accidental drag/resize).
    pub(super) edit: Cell<bool>,
    /// The widget the arrow keys are moving, -1 for none.
    pub(super) nudged: Cell<i32>,
}

impl MovingState {
    pub(super) const fn new() -> Self {
        Self {
            down: Cell::new(POINT { x: 0, y: 0 }),
            rect: Cell::new(RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        }),
            scale: Cell::new(1.0),
            edit: Cell::new(false),
            nudged: Cell::new(-1),
        }
    }
}

/// True while the user explicitly entered Desktop Widget Edit Mode.
pub fn wg_is_edit_mode() -> bool {
    WG.moving.edit.get()
}

/// True whenever desktop widgets are locked against accidental drag/resize (default outside Edit Mode).
pub(super) fn wg_is_locked() -> bool {
    !WG.moving.edit.get()
}

/// Enter or exit Desktop Widget Edit Mode. Exiting saves positions and locks all widgets against drag/resize.
pub(super) fn wg_set_edit_mode(on: bool) {
    if on {
        if !WIDGETS.get() {
            WIDGETS.set(true);
            save_settings();
            crate::hooks::relayout();
        }
        WG.moving.edit.set(true);
        bar_room();
        wg_shelf_show(true);
    } else {
        wg_nudged();
        WG.moving.edit.set(false);
        wg_shelf_show(false);
        widgets_save();
    }
    // Also at the end: an empty second taskbar takes its room only while arranging.
    if bar_here() || !on {
        bar_room();
        crate::hooks::relayout(); // parts with nothing to show are only there while arranging
    }
    crate::hooks::invalidate_pills(true, true);
}

/// Toggle Desktop Widget Edit Mode on/off.
pub fn wg_toggle_edit_mode() {
    wg_set_edit_mode(!wg_is_edit_mode());
}

pub fn wg_in_grip(h: HWND, x: i32, y: i32) -> bool {
    if wg_is_locked() {
        return false;
    }
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let g = (sf(22.0) / stage_size()).round() as i32;
    x >= rc.right - g && y >= rc.bottom - g
}

fn wg_apply(pi: i32, x: i32, y: i32, sc: f32, resize: bool) {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let ku = k as usize;
    let Some(id) = wg_id_for_pill(pi) else { return };
    let mut p = match PILLS.borrow().get(pi as usize) {
        Some(p) => *p,
        None => return,
    };
    if p.h.0.is_null() {
        return;
    }
    if resize {
        let clamped = WidgetBoard::clamp_scale(sc);
        let mut scales = WG_SCALE.get();
        scales[ku] = clamped;
        WG_SCALE.set(scales);
        if let Some(pl) = WG.board.borrow_mut().get_mut(&id) {
            super::place::set_shown_scale(pl, clamped);
        }
        let (bw, bh) = wg_base(pi);
        p.w = (bw as f32 * clamped).round() as i32;
        p.ht = (bh as f32 * clamped).round() as i32;
    }
    let (sx, sy) = if resize { (x, y) } else { wg_drop_point(pi, x, y, p.w, p.ht) };
    p.x = sx;
    p.y = sy;
    wg_clamp(&mut p);
    if let Some(pl) = WG.board.borrow_mut().get_mut(&id) {
        // From here on it is no longer part of a ready-made layout, but it stays as large as it is.
        pl.scale = shown_scale(pl);
        pl.stand(p.x, p.y);
    }
    if let Some(slot) = PILLS.borrow_mut().get_mut(pi as usize) {
        *slot = p;
    }
    let flags = if resize { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOSIZE };
    // Use SWP_NOREDRAW + synchronous render_pill so layered Mica glass moves & resizes
    // atomically in a single UpdateLayeredWindow commit without black shuttering frames.
    let _ = unsafe {
        SetWindowPos(p.h, None, p.x, p.y, p.w, p.ht, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | flags)
    };
    if let Some(slot) = PILLS.borrow_mut().get_mut(pi as usize) {
        slot.applied = RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht };
    }
    crate::hooks::render_pill(p.h, pi);
}

pub fn wg_down(h: HWND, pi: i32, x: i32, y: i32) {
    WG_PILL.set(pi);
    if wg_is_locked() {
        // Locked mode: allow clicks on release, block drag/resize.
        WG_MODE.set(1);
        WG.moving.down.set(edit_cursor());
        edit_capture(h);
        return;
    }
    wg_remember();
    WG_MODE.set(if wg_in_grip(h, x, y) { 3 } else { 1 });
    WG.moving.down.set(edit_cursor());
    let mut rc = WG.moving.rect.get();
    let _ = unsafe { GetWindowRect(h, &mut rc) };
    WG.moving.rect.set(rc);
    WG.moving.scale.set(wg_scale(pi));
    edit_capture(h);
}

pub fn wg_drag(pi: i32) {
    if wg_is_locked() || WG_PILL.get() != pi || WG_MODE.get() == 0 {
        return;
    }
    let c = edit_cursor();
    let down = WG.moving.down.get();
    let dx = c.x - down.x;
    let dy = c.y - down.y;
    let mut mode = WG_MODE.get();
    if mode == 1 || mode == 3 {
        if dx.abs() <= s(4.0) && dy.abs() <= s(4.0) {
            return;
        }
        mode += 1;
        WG_MODE.set(mode);
    }
    let start = WG.moving.rect.get();
    if mode == 2 {
        wg_apply(pi, start.left + dx, start.top + dy, 0.0, false);
        return;
    }
    let w0 = (start.right - start.left).max(1) as f32;
    let h0 = (start.bottom - start.top).max(1) as f32;
    let fx = (w0 + dx as f32) / w0;
    let fy = (h0 + dy as f32) / h0;
    let grow = fx.max(fy);
    wg_apply(pi, start.left, start.top, WG.moving.scale.get() * grow, true);
}

pub fn wg_up() -> bool {
    let mode = WG_MODE.get();
    let moved = mode == 2 || mode == 4;
    let id = wg_id_for_pill(WG_PILL.get());
    WG_MODE.set(0);
    WG_PILL.set(-1);
    wg_guides(&[]);
    let cap = unsafe { GetCapture() };
    if !cap.0.is_null() {
        let _ = unsafe { ReleaseCapture() };
    }
    if moved {
        if let Some(id) = id {
            wg_pin(&id);
        }
        widgets_save();
        gallery_repaint(); // Undo has something to do now
        studio_repaint();
    }
    moved
}

/// Moves a widget by so many pixels, without the grid. `wg_nudged` keeps the place.
pub(super) fn wg_nudge(pi: i32, dx: i32, dy: i32) {
    let k = wg_slot_idx(pi);
    if wg_is_locked() || k < 0 {
        return;
    }
    let Some((x, y)) = PILLS.borrow().get(pi as usize).map(|p| (p.x, p.y)) else { return };
    WG.moving.nudged.set(pi);
    wg_apply(pi, x + dx, y + dy, WG_SCALE.get()[k as usize], true);
}

/// Writes down where `wg_nudge` left it. False: nothing was moved.
pub(super) fn wg_nudged() -> bool {
    let pi = WG.moving.nudged.replace(-1);
    let Some(id) = wg_id_for_pill(pi) else { return false };
    wg_pin(&id);
    widgets_save();
    gallery_repaint();
    true
}

pub fn wg_step(pi: i32, d: f32) {
    if wg_is_locked() {
        return;
    }
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let (x, y) = match PILLS.borrow().get(pi as usize) {
        Some(p) => (p.x, p.y),
        None => return,
    };
    wg_remember();
    let sc = WG_SCALE.get()[k as usize] + d;
    wg_apply(pi, x, y, sc, true);
    if let Some(id) = wg_id_for_pill(pi) {
        wg_pin(&id);
    }
    widgets_save();
}
