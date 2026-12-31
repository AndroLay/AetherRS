//! Edit Desktop without a mouse: Tab chooses, the arrows move, Delete puts away. The keys do what the mouse does, by the
//! same functions, so that undo and saving are the same too.

use crate::bar::PILLS;
use crate::prelude::*;
use crate::win::s;
use super::bar_edit::{bar_remove, bar_setup};
use super::bar_shelf::SEC_BAR;
use super::board::wg_id_for_pill;
use super::history::wg_remember;
use super::moving::{wg_nudge, wg_nudged, wg_step};
use super::shelf::shelf_section;
use super::state::WG;
use super::studio_actions::{studio_click, studio_part_move};
use super::studio_layout::{StudioHit, studio_ensure_selected, studio_focus, studio_repaint};
use super::studio_props::Focus;

fn held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: a question about the keyboard.
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

/// The window number of the widget that is chosen.
fn chosen() -> Option<i32> {
    let id = studio_ensure_selected()?;
    let n = PILLS.borrow().len() as i32;
    (0..n).find(|&pi| wg_id_for_pill(pi).as_deref() == Some(id.as_str()))
}

/// The whole taskbar, then its parts in their order.
fn stops() -> Vec<Focus> {
    let b = bar_setup();
    let mut all = vec![Focus::Bar];
    for &p in b.order.iter().filter(|p| p.spacer() || b.on & p.bit() != 0) {
        if !all.contains(&Focus::Part(p)) {
            all.push(Focus::Part(p));
        }
    }
    all
}

/// A key that isn't part of typing. `again` = it is held down.
pub(super) fn studio_key(h: HWND, key: u16, again: bool) {
    let bar = WG.shelf.section.get() == SEC_BAR;
    let back = held(VK_SHIFT);
    let by = match VIRTUAL_KEY(key) {
        VK_TAB if held(VK_CONTROL) => {
            shelf_section(if bar { 0 } else { SEC_BAR });
            return studio_repaint();
        }
        VK_TAB if bar => {
            let all = stops();
            let now = WG.studio.borrow().focus;
            let at = all.iter().position(|f| *f == now).unwrap_or(0) as isize;
            let next = (at + if back { -1 } else { 1 }).rem_euclid(all.len() as isize) as usize;
            return studio_focus(all[next]);
        }
        VK_TAB => return studio_click(h, if back { StudioHit::SelPrev } else { StudioHit::SelNext }),
        VK_DELETE if bar => {
            let Focus::Part(p) = WG.studio.borrow().focus else { return };
            let at = bar_setup().order.iter().position(|o| *o == p);
            if let Some(at) = at {
                bar_remove(at);
                studio_repaint();
            }
            return;
        }
        VK_LEFT => (-1, 0),
        VK_RIGHT => (1, 0),
        VK_UP => (0, -1),
        VK_DOWN => (0, 1),
        _ => return,
    };
    if bar {
        let focus = WG.studio.borrow().focus;
        if let Focus::Part(p) = focus {
            studio_part_move(p, by.0 + by.1);
            studio_repaint();
        }
        return;
    }
    let Some(pi) = chosen() else { return };
    if held(VK_CONTROL) {
        if by.1 != 0 {
            wg_step(pi, -0.05 * by.1 as f32);
            studio_repaint();
        }
        return;
    }
    if !again {
        wg_remember(); // one step of undo for as long as the key is held
    }
    // Shift: exactly one pixel, for what the grid can't reach.
    let far = if back { 1 } else { s(8.0) };
    wg_nudge(pi, by.0 * far, by.1 * far);
}

/// The place is written once, when the key is let go.
pub(super) fn studio_key_up(key: u16) {
    if matches!(VIRTUAL_KEY(key), VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) && wg_nudged() {
        studio_repaint();
    }
}
