//! Undo while widgets are arranged.

use aether_schema::widget_catalog::BUILTIN_IDS;
use aether_widget_sdk::WidgetBoard;
use aether_widget_sdk::edit::{Step, kind_of};
use crate::bar_plan::Setup;
use super::bar::bar_here;
use super::bar_edit::{bar_setup, bar_use};
use super::board::widgets_save;
use super::moving::wg_is_edit_mode;
use super::place::widgets_visibility;
use super::shelf::gallery_repaint;
use super::state::WG;

/// Everything edit mode can change: the widgets and the taskbar.
#[derive(Clone)]
pub(super) struct Desk {
    pub(super) board: WidgetBoard,
    pub(super) bar: Setup,
}

impl Step for Desk {
    fn same(&self, o: &Self) -> bool {
        self.board.same(&o.board) && self.bar == o.bar
    }
}

pub(super) fn desk_now() -> Desk {
    Desk { board: WG.board.borrow().clone(), bar: bar_setup() }
}

/// `clock-2` is one more clock.
pub(super) fn wg_kind(id: &str) -> &str {
    kind_of(id, |s| BUILTIN_IDS.contains(&s))
}

/// Keep the board as it is now for Undo. Call it before every change; outside edit mode it does nothing.
/// Caller must NOT hold a borrow on `WG.board`.
pub(super) fn wg_remember() {
    if wg_is_edit_mode() {
        WG.history.borrow_mut().remember(&desk_now());
    }
}

/// Put another arrangement on the desktop and the taskbar (undo, redo, cancel).
pub(super) fn wg_use_board(b: Desk) {
    if bar_here() {
        bar_use(&b.bar);
    }
    if b.board.same(&WG.board.borrow()) {
        return gallery_repaint(); // only the taskbar was different
    }
    *WG.board.borrow_mut() = b.board;
    widgets_save();
    crate::hooks::relayout();
    widgets_visibility();
    crate::hooks::invalidate_pills(false, true);
    gallery_repaint();
}

pub(super) fn wg_undo(redo: bool) {
    let b = {
        let now = desk_now();
        let mut h = WG.history.borrow_mut();
        if redo { h.redo(&now) } else { h.undo(&now) }
    };
    if let Some(b) = b {
        *WG.shelf.note.borrow_mut() = if redo { "Done again" } else { "Undone" }.into();
        wg_use_board(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_the_same_kind_of_widget() {
        assert_eq!(wg_kind("clock-2"), "clock");
        assert_eq!(wg_kind("calendar"), "calendar");
        assert_eq!(wg_kind("somebody-elses-2"), "somebody-elses-2");
    }
}
