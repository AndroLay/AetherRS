//! What the library of Edit Desktop shows and what it carries; the beginning and the end of editing.

use aether_widget_sdk::edit::History;
use crate::prelude::*;
use super::bar_edit::bar_edit_up;
use super::board::wg_id_for_pill;
use super::guides::wg_guides_free;
use super::history::{desk_now, wg_use_board};
use super::moving::{wg_is_edit_mode, wg_set_edit_mode, wg_up};
use super::refresh::invalidate_widget_by_id;
use super::stage::{stage_on, stage_retitle, stage_show, stage_wnd};
use super::state::WG;
use super::studio_actions::studio_point_in_panels;
use super::studio_layout::studio_repaint;
use super::studio_shots::studio_pictures_free;

/// The library of Edit Desktop.
pub(super) struct ShelfState {
    /// Section shown: 0 = everything, 1 = on the desktop, then one per category.
    pub(super) section: Cell<usize>,
    /// What the last step did, shown next to the tools.
    pub(super) note: RefCell<String>,
    /// Typed in the search box.
    pub(super) find: RefCell<String>,
    pub(super) drag: Cell<i32>,
}

impl ShelfState {
    pub(super) const fn new() -> Self {
        Self {
            section: Cell::new(0),
            note: RefCell::new(String::new()),
            find: RefCell::new(String::new()),
            drag: Cell::new(-1),
        }
    }
}

pub(super) fn gallery_repaint() {
    if !wg_is_edit_mode() {
        return;
    }
    studio_repaint();
}

/// Is the mouse over the shelf?
pub(super) fn over_shelf() -> bool {
    if stage_on() {
        let mut c = POINT::default();
        let h = stage_wnd();
        if !h.0.is_null() && unsafe { GetCursorPos(&mut c).is_ok() && ScreenToClient(h, &mut c).as_bool() } {
            return studio_point_in_panels(c.x, c.y);
        }
    }
    false
}

/// The mouse was released, or taken away (`dropped` = false).
pub(super) fn shelf_drag_end(dropped: bool) {
    let pi = WG.shelf.drag.replace(-1);
    if pi < 0 {
        return;
    }
    let back = !dropped || over_shelf();
    let id = wg_id_for_pill(pi);
    wg_up();
    if back {
        let b = WG.history.borrow_mut().undo(&desk_now());
        if let Some(b) = b {
            wg_use_board(b);
        }
        WG.shelf.note.borrow_mut().clear();
    } else {
        *WG.shelf.note.borrow_mut() = "Added. Drag its corner to change the size".into();
        if let Some(id) = id {
            invalidate_widget_by_id(&id);
        }
    }
    gallery_repaint();
}

/// Another section, with what it changes about the picture above.
pub(super) fn shelf_section(sec: usize) {
    WG.shelf.section.set(sec);
    WG.shelf.note.borrow_mut().clear();
    gallery_repaint();
    stage_retitle();
}

pub(super) fn shelf_find(f: impl FnOnce(&mut String)) {
    f(&mut WG.shelf.find.borrow_mut());
    gallery_repaint();
}

/// Edit mode begins or ends.
pub(super) fn wg_shelf_show(show: bool) {
    if show {
        *WG.history.borrow_mut() = History::begin(&desk_now());
        WG.shelf.section.set(0);
        WG.shelf.note.borrow_mut().clear();
        WG.shelf.find.borrow_mut().clear();
        stage_show(true);
        // Without its window there is nothing to edit with.
        if !stage_on() {
            wg_set_edit_mode(false);
        }
        return;
    }
    stage_show(false);
    studio_pictures_free();
    WG.shelf.drag.set(-1);
    bar_edit_up(false);
    wg_guides_free();
    *WG.history.borrow_mut() = History::new();
}
