//! Adding, removing, copying a widget, and the small buttons on it in edit mode.

use std::sync::atomic::Ordering;
use aether_schema::widget_catalog::{BUILTIN_IDS, BUILTIN_WIDGETS};
use aether_widget_sdk::{WidgetStyle};
use aether_widget_sdk::edit::free_id;
use crate::bar::{MAX_WIDGET_SLOTS, PILLS};
use crate::drawing::rf;
use crate::prefs::WIDGETS;
use crate::prelude::*;
use crate::settings::save_settings;
use crate::win::sf;
use super::board::widgets_save;
use super::feeds::{FEEDS, FEED_DUE};
use super::history::{wg_kind, wg_remember};
use super::menu::wg_menu;
use super::nodes::in_rf;
use super::place::{base_size_for_id, shown_scale, wg_pin, widgets_visibility};
use super::refresh::invalidate_widget_by_id;
use super::shelf::gallery_repaint;
use super::stage::stage_size;
use super::state::WG;
use super::studio_shots::widget_first_style;

/// Turn a widget on or off. Nothing else on the desktop moves; position and style are remembered.
/// Err = why it could not be added.
pub(super) fn wg_set_enabled(id: &str, on: bool) -> Result<(), &'static str> {
    if on {
        let used = WG.ids.borrow().iter().skip(2).filter(|s| s.is_some()).count();
        if id != "system" && id != "calendar" && used + 2 >= MAX_WIDGET_SLOTS {
            return Err("Your desktop is full. Remove a widget first.");
        }
    }
    if !on && wg_kind(id) != id {
        WG.board.borrow_mut().items.retain(|p| p.id != id); // a copy is gone for good, not switched off
    } else {
        WG.board.borrow_mut().ensure(id, on).enabled = on;
    }
    if on && !WIDGETS.get() {
        WIDGETS.set(true);
        save_settings();
    }
    widgets_save();
    crate::hooks::relayout();
    widgets_visibility();
    if on {
        if let Some(f) = FEEDS.into_iter().find(|f| f.widget() == wg_kind(id)) {
            FEED_DUE[f as usize].store(0, Ordering::Relaxed);
        }
        invalidate_widget_by_id(id);
    }
    Ok(())
}

/// Add one more widget of this kind. `at` = middle of the new widget; without it a free place is looked for.
/// Ok = its id.
pub(super) fn wg_add(kind: &str, at: Option<POINT>) -> Result<String, &'static str> {
    let builtin = BUILTIN_IDS.contains(&kind);
    let on = |id: &str| {
        let default = BUILTIN_WIDGETS.iter().find(|d| d.id == id).is_some_and(|d| d.default_enabled);
        WG.board.borrow().get(id).map_or(default, |p| p.enabled)
    };
    let id = if builtin { free_id(kind, on) } else { (!on(kind)).then(|| kind.to_string()) };
    let id = id.ok_or(if builtin { "There are nine of these already" } else { "This widget is on your desktop already" })?;
    {
        // It gets the look it has in the library, unless this one was here before and had another.
        let mut b = WG.board.borrow_mut();
        let p = b.ensure(&id, false);
        if p.style == WidgetStyle::default() {
            p.style = widget_first_style(&id);
        }
    }
    if let Some(c) = at {
        let (w, h) = base_size_for_id(&id);
        let mut b = WG.board.borrow_mut();
        let p = b.ensure(&id, true);
        let sc = shown_scale(p);
        p.scale = sc;
        p.stand(c.x - (w as f32 * sc) as i32 / 2, c.y - (h as f32 * sc) as i32 / 2);
    }
    wg_set_enabled(&id, true)?;
    if at.is_some() {
        wg_pin(&id);
        widgets_save();
    }
    Ok(id)
}

/// Take a widget off the desktop.
pub(super) fn wg_remove(id: &str) {
    wg_remember();
    let _ = wg_set_enabled(id, false);
    *WG.shelf.note.borrow_mut() = "Removed. Undo brings it back".into();
    gallery_repaint();
}

/// One more of the same, with the same size and look, next to it.
pub(super) fn wg_copy(id: &str) {
    wg_remember();
    let like = WG.board.borrow().get(id).cloned();
    let note = match wg_add(wg_kind(id), None) {
        Err(e) => e.to_string(),
        Ok(new) => {
            if let (Some(l), Some(p)) = (like, WG.board.borrow_mut().get_mut(&new)) {
                (p.scale, p.size, p.style) = (l.scale, l.size, l.style);
                p.unplace();
            }
            widgets_save();
            crate::hooks::relayout();
            "Copy added".into()
        }
    };
    *WG.shelf.note.borrow_mut() = note;
    gallery_repaint();
}

/// Buttons on a widget in edit mode, in window pixels: options, copy, remove.
pub fn wg_tool_rects(fw: f32) -> [D2D_RECT_F; 3] {
    // On the small picture of the desktop they still have to be large enough to hit.
    let b = sf(22.0) / stage_size().max(0.62);
    let (gap, edge) = (sf(4.0), sf(6.0));
    std::array::from_fn(|i| {
        let r = fw - edge - (2 - i) as f32 * (b + gap);
        rf(r - b, edge, r, edge + b)
    })
}

/// A click on a widget in edit mode. Only the buttons do something: arranging never starts an app.
pub(super) fn wg_edit_click(pi: i32, id: &str, x: i32, y: i32) -> bool {
    let Some(p) = PILLS.borrow().get(pi as usize).copied() else { return false };
    match wg_tool_rects(p.w as f32).iter().position(|r| in_rf(r, x, y)) {
        Some(0) => {
            let mut pt = POINT::default();
            let _ = unsafe { GetCursorPos(&mut pt) };
            wg_menu(p.h, pi, pt);
        }
        Some(1) => wg_copy(id),
        Some(_) => wg_remove(id),
        None => return false,
    }
    true
}
