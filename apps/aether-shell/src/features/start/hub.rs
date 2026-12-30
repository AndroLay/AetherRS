//! The right column: phone, notes or files.

use aether_shell_rt::drawing::{TF_B, TF_GLYPH, TF_GLYPH_SM, TF_XSC, fill_rr, glyph, stroke_rr, text};
use aether_shell_rt::icons::draw_icon_at;
use aether_shell_rt::prefs::ini_string;
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::pan_hover;
use crate::features::panel_area::ids::{PAN_ID_START_SIDE_COLLAPSE, PAN_ID_START_SIDE_TAB};
use super::notes::start_hub_notes_body;
use super::phone::start_hub_phone_body;
use super::quick_links::start_hub_files_body;
use super::state::START;

/// The right column.
pub(super) struct HubState {
    /// Right Hub active tab: 0 = Phone (NectarLink), 1 = Notes, 2 = Files (Quick Access).
    pub(super) tab: Cell<i32>,
    /// Whether the right Hub is collapsed to give full width to the left column.
    pub(super) collapsed: Cell<bool>,
}

impl HubState {
    pub(super) const fn new() -> Self {
        Self {
            tab: Cell::new(-1),
            collapsed: Cell::new(false),
        }
    }
}

pub(super) fn side_hub_hidden_by_ini() -> bool {
    let raw = ini_string("start", "side_card", "shortcuts", 32);
    matches!(raw.trim().to_ascii_lowercase().as_str(), "none" | "off" | "hidden")
}

fn active_side_tab() -> i32 {
    let cur = START.hub.tab.get();
    if (0..=2).contains(&cur) {
        return cur;
    }
    let raw = ini_string("start", "side_card", "shortcuts", 32);
    let def = if raw.trim().eq_ignore_ascii_case("nectarlink")
        || raw.trim().eq_ignore_ascii_case("phone")
        || crate::nl_json::is_installed()
    {
        0
    } else {
        2
    };
    START.hub.tab.set(def);
    def
}

pub(super) fn start_right_hub(l: f32, t: f32, r: f32, b: f32) {
    let p = PALETTE.borrow();
    let inn = sf(14.0);
    let tab = active_side_tab();

    // Outer frosted hub surface with subtle border
    fill_rr(l, t, r, b, sf(16.0), p.chip, 1.0);
    stroke_rr(l, t, r, b, sf(16.0), p.sep, 1.0, sf(1.0));

    // Top Header: Icon + Title + Collapse button
    let hdr_y = t + sf(12.0);
    let (hdr_glyph, hdr_title) = match tab {
        0 => (0xE8EAu16, "NectarLink Hub"),
        1 => (0xE70Bu16, "Quick Notes"),
        _ => (0xE734u16, "Quick Access"),
    };
    if tab == 0 {
        let mut ic = START.phone.icon.borrow_mut();
        if ic.src.is_some() {
            draw_icon_at(&mut ic, l + inn, hdr_y + sf(2.0), sf(18.0), 1.0);
        } else {
            glyph(hdr_glyph, TF_GLYPH.borrow().as_ref(), l + inn + sf(9.0), hdr_y + sf(11.0), sf(9.0), p.accent, 1.0);
        }
    } else {
        glyph(hdr_glyph, TF_GLYPH.borrow().as_ref(), l + inn + sf(9.0), hdr_y + sf(11.0), sf(9.0), p.accent, 1.0);
    }
    text(hdr_title, TF_B.borrow().as_ref(), l + inn + sf(24.0), hdr_y, r - inn - sf(28.0), hdr_y + sf(22.0), p.text, 1.0);

    // Collapse button top-right
    let col_x0 = r - inn - sf(24.0);
    let col_y0 = hdr_y - sf(1.0);
    pan_hover(col_x0, col_y0, r - inn, col_y0 + sf(24.0), sf(7.0), PAN_ID_START_SIDE_COLLAPSE);
    glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), col_x0 + sf(12.0), col_y0 + sf(12.0), sf(7.0), p.sub, 1.0);

    // 3 Segmented Pill Tabs: Phone | Notes | Files
    let tabs_y0 = hdr_y + sf(30.0);
    let tabs_h = sf(30.0);
    let tabs_x0 = l + inn;
    let tabs_x1 = r - inn;
    fill_rr(tabs_x0, tabs_y0, tabs_x1, tabs_y0 + tabs_h, sf(10.0), p.panel, 0.55);
    stroke_rr(tabs_x0, tabs_y0, tabs_x1, tabs_y0 + tabs_h, sf(10.0), p.sep, 0.8, sf(1.0));
    let tab_w = (tabs_x1 - tabs_x0 - sf(6.0)) / 3.0;
    for (ti, lbl) in ["Phone", "Notes", "Files"].iter().enumerate() {
        let tx0 = tabs_x0 + sf(3.0) + ti as f32 * tab_w;
        let tx1 = tx0 + tab_w;
        let ty0 = tabs_y0 + sf(3.0);
        let ty1 = tabs_y0 + tabs_h - sf(3.0);
        let active = tab == ti as i32;
        if active {
            fill_rr(tx0, ty0, tx1, ty1, sf(8.0), p.chip_hover, 1.0);
            stroke_rr(tx0, ty0, tx1, ty1, sf(8.0), p.accent, 0.55, sf(1.0));
        }
        pan_hover(tx0, ty0, tx1, ty1, sf(8.0), PAN_ID_START_SIDE_TAB + ti as i32);
        text(lbl, TF_XSC.borrow().as_ref(), tx0, ty0, tx1, ty1, if active { p.text } else { p.sub }, 1.0);
    }

    let body_t = tabs_y0 + tabs_h + sf(12.0);
    match tab {
        0 => start_hub_phone_body(l, body_t, r, b, inn),
        1 => start_hub_notes_body(l, body_t, r, b, inn),
        _ => start_hub_files_body(l, body_t, r, b, inn),
    }
}
