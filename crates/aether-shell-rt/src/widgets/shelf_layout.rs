//! What is on the shelf and where: tools, kinds, cards.

use aether_schema::widget_catalog::{BUILTIN_WIDGETS, Cat};
use crate::drawing::{measure_text, rf};
use crate::prelude::*;
use crate::win::sf;
use super::bar::bar_here;
use super::bar_shelf::{SEC_BAR, bar_shelf_hit, bar_shelf_layout};
use super::designs::design_size;
use super::face_calendar::cal_rows;
use super::history::wg_kind;
use super::kit::{Al, SEMI, wf};
use super::nodes::in_rf;
use super::state::WG;
use super::studio_shots::widget_first_style;

pub(super) const SH_W: f32 = 1180.0;
pub(super) const SH_TOOLS: f32 = 52.0;
const SH_CHIPS: f32 = 38.0;
pub(super) const SH_ART: f32 = 104.0;
const SH_CARDS: f32 = 158.0;
pub(super) const SH_PAD: f32 = 18.0;
pub(super) const SH_GAP: f32 = 14.0;
const SH_SEARCH: f32 = 190.0;
/// How near a widget has to be before it lines up with another one.
pub(super) const PULL: f32 = 7.0;

pub(super) const GAL_SECTIONS: [(&str, u16, Option<Cat>); 9] = [
    ("All widgets", 0xF246, None),
    ("On your desktop", 0xE73E, None),
    ("Taskbar", 0xE7C4, None),
    ("Clocks", 0xE823, Some(Cat::Clock)),
    ("Calendar", 0xE787, Some(Cat::Calendar)),
    ("System", 0xE9D9, Some(Cat::System)),
    ("Work", 0xE73A, Some(Cat::Work)),
    ("Media & controls", 0xE8D6, Some(Cat::Media)),
    ("Weather & more", 0xE753, Some(Cat::World)),
];

/// Tools from left to right: glyph (0 = none) and text.
pub(super) const SH_TOOLSET: [(u16, &str); 6] = [(0xE7A7, "Undo"), (0xE7A6, "Redo"), (0xF0E2, "Layouts"), (0xE70D, "Fold"), (0, "Cancel"), (0xE73E, "Done")];
pub(super) const T_UNDO: i32 = 200;
pub(super) const T_REDO: i32 = 201;
pub(super) const T_LAYOUTS: i32 = 202;
pub(super) const T_FOLD: i32 = 203;
pub(super) const T_CANCEL: i32 = 204;
pub(super) const T_DONE: i32 = 205;
const H_SEARCH: i32 = 300;
/// What is edited: the two large buttons at the left.
pub(super) const T_WIDGETS: i32 = 190;
pub(super) const T_TASKBAR: i32 = 191;
pub(super) const SH_KINDS: [(u16, &str); 2] = [(0xF246, "Widgets"), (0xE7C4, "Taskbar")];

pub(super) struct GalCard {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) on: bool,
    /// Base size of the widget (px).
    pub(super) size: (f32, f32),
    pub(super) cat: Option<Cat>,
}

pub(super) fn gallery_cards() -> Vec<GalCard> {
    let board = WG.board.borrow();
    let mut out: Vec<GalCard> = BUILTIN_WIDGETS
        .iter()
        .map(|d| {
            let (w, h) = if let Some((w, h)) = design_size(d.id, widget_first_style(d.id).design) { (sf(w), sf(h)) } else if d.id == "calendar" { (sf(300.0), sf(78.0) + cal_rows() as f32 * sf(26.0)) } else {
                let (w, h) = d.size.base_dips();
                (sf(w as f32), sf(h as f32))
            };
            GalCard {
                id: d.id.into(),
                title: d.label.into(),
                on: board.get(d.id).map_or(d.default_enabled, |p| p.enabled) || board.items.iter().any(|p| p.enabled && wg_kind(&p.id) == d.id),
                size: (w, h),
                cat: Some(d.cat),
            }
        })
        .collect();
    for sp in WG.external.borrow().iter() {
        let (w, h) = sp.size.base_dips();
        out.push(GalCard {
            id: sp.id.clone(),
            title: sp.title.clone(),
            on: board.get(&sp.id).is_none_or(|p| p.enabled),
            size: (sf(w as f32), sf(h as f32)),
            cat: None,
        });
    }
    out
}

/// The widgets of a section that match the search.
pub(super) fn gallery_section(all: Vec<GalCard>, sec: usize, find: &str) -> Vec<GalCard> {
    let find = find.trim().to_lowercase();
    all.into_iter()
        .filter(|c| match sec {
            0 => true,
            1 => c.on,
            _ => c.cat == GAL_SECTIONS[sec].2,
        })
        .filter(|c| {
            // In the chosen language and in English.
            find.is_empty() || [c.title.to_lowercase(), crate::lang::tr(&c.title).to_lowercase()].iter().any(|t| t.contains(&find))
        })
        .collect()
}

/// Left edge and width of every card in one row, and the width of all of them. `sizes` are the widgets' own.
pub(super) fn shelf_row(sizes: &[(f32, f32)], art: f32, narrowest: f32, gap: f32) -> (Vec<(f32, f32)>, f32) {
    let mut x = 0.0;
    let mut out = Vec::with_capacity(sizes.len());
    for (w, h) in sizes {
        let cw = (w / h.max(1.0) * art).clamp(narrowest, art * 2.2);
        out.push((x, cw));
        x += cw + gap;
    }
    (out, (x - gap).max(0.0))
}

pub(super) fn shelf_open_height() -> f32 {
    sf(SH_TOOLS + SH_CHIPS + SH_CARDS)
}

/// The scrolling area.
pub(super) fn gallery_view(fw: f32) -> D2D_RECT_F {
    rf(sf(SH_PAD), sf(SH_TOOLS + SH_CHIPS), fw - sf(SH_PAD), sf(SH_TOOLS + SH_CHIPS + SH_CARDS))
}

pub(super) fn shelf_search_rect(fw: f32) -> D2D_RECT_F {
    rf(fw - sf(SH_PAD + SH_SEARCH), sf(SH_TOOLS + 2.0), fw - sf(SH_PAD), sf(SH_TOOLS + 32.0))
}

/// Text as it will be drawn, so a longer language gets a wider button.
fn shelf_text_w(s: &str, dip: f32, weight: i32) -> f32 {
    measure_text(s, wf(dip, weight, Al::L).as_ref())
}

/// Tools, right-aligned.
pub(super) fn shelf_tool_rects(fw: f32) -> [D2D_RECT_F; 6] {
    let mut out = [rf(0.0, 0.0, 0.0, 0.0); 6];
    let mut right = fw - sf(SH_PAD);
    for i in (0..6).rev() {
        // Undo, redo, and fold are clear from their picture.
        let bare = matches!(i, 0 | 1 | 3);
        let icon = if SH_TOOLSET[i].0 == 0 { 0.0 } else { sf(20.0) };
        let w = if bare { sf(36.0) } else { shelf_text_w(SH_TOOLSET[i].1, 12.5, SEMI) + icon + sf(28.0) };
        out[i] = rf(right - w, sf(10.0), right, sf(42.0));
        right -= w + sf(if i == 4 { 14.0 } else { 6.0 });
    }
    out
}

/// Widgets or taskbar, at the left of the tools.
pub(super) fn shelf_kind_rects() -> [D2D_RECT_F; 2] {
    let mut x = sf(SH_PAD);
    std::array::from_fn(|i| {
        let w = if i == 1 && !bar_here() { 0.0 } else { shelf_text_w(SH_KINDS[i].1, 13.0, SEMI) + sf(46.0) };
        let r = rf(x, sf(9.0), x + w, sf(43.0));
        x += w + sf(4.0);
        r
    })
}

/// Section buttons. Those that don't fit next to the search box are left out of the row, last ones first.
pub(super) fn shelf_chip_rects(fw: f32) -> Vec<D2D_RECT_F> {
    let end = shelf_search_rect(fw).left - sf(12.0);
    let mut x = sf(SH_PAD);
    let mut out = Vec::new();
    for (i, (name, ..)) in GAL_SECTIONS.into_iter().enumerate() {
        if i == SEC_BAR || WG.shelf.section.get() == SEC_BAR {
            out.push(rf(x, 0.0, x, 0.0)); // the taskbar has its own large button, and no sections
            continue;
        }
        let w = shelf_text_w(name, 12.0, SEMI) + sf(24.0);
        if x + w > end {
            break;
        }
        out.push(rf(x, sf(SH_TOOLS + 3.0), x + w, sf(SH_TOOLS + 31.0)));
        x += w + sf(6.0);
    }
    out
}

pub(super) fn gallery_layout(fw: f32) -> (Vec<GalCard>, Vec<D2D_RECT_F>, f32) {
    let cards = gallery_section(gallery_cards(), WG.shelf.section.get(), &WG.shelf.find.borrow());
    let v = gallery_view(fw);
    let sizes: Vec<(f32, f32)> = cards.iter().map(|c| c.size).collect();
    let (row, all) = shelf_row(&sizes, sf(SH_ART), sf(96.0), sf(SH_GAP));
    let top = v.top + sf(8.0);
    let x = v.left - WG.shelf.scroll.get().0;
    let rects = row.into_iter().map(|(l, w)| rf(x + l, top, x + l + w, top + sf(SH_ART))).collect();
    (cards, rects, (all - (v.right - v.left)).max(0.0))
}

/// How far the row can be scrolled.
pub(super) fn shelf_max(fw: f32) -> f32 {
    if WG.shelf.section.get() == SEC_BAR { bar_shelf_layout(fw).2 } else { gallery_layout(fw).2 }
}

pub(super) fn shelf_folded() -> bool {
    !WG.shelf.open.get()
}

pub(super) fn gallery_hit(h: HWND, x: i32, y: i32) -> i32 {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let fw = rc.right as f32;
    if let Some(i) = shelf_tool_rects(fw).iter().position(|r| in_rf(r, x, y)) {
        return 200 + i as i32;
    }
    if let Some(i) = shelf_kind_rects().iter().position(|r| in_rf(r, x, y)) {
        return T_WIDGETS + i as i32;
    }
    if shelf_folded() {
        return -1;
    }
    if in_rf(&shelf_search_rect(fw), x, y) {
        return H_SEARCH;
    }
    if let Some(i) = shelf_chip_rects(fw).iter().position(|r| in_rf(r, x, y)) {
        return 100 + i as i32;
    }
    if !in_rf(&gallery_view(fw), x, y) {
        return -1;
    }
    if WG.shelf.section.get() == SEC_BAR {
        return bar_shelf_hit(fw, x, y);
    }
    let below = sf(40.0); // the name belongs to the card
    gallery_layout(fw).1.iter().position(|r| in_rf(&rf(r.left, r.top, r.right, r.bottom + below), x, y)).map_or(-1, |i| i as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_on_the_shelf_never_overlap() {
        let sizes = [(150.0, 150.0), (316.0, 150.0), (300.0, 420.0), (900.0, 60.0), (150.0, 0.0)];
        let (row, all) = shelf_row(&sizes, 104.0, 96.0, 14.0);
        for w in row.windows(2) {
            assert!(w[0].0 + w[0].1 + 13.9 <= w[1].0, "{row:?}");
        }
        assert!(row.iter().all(|c| c.1 >= 96.0 && c.1 <= 229.0));
        assert!((row[4].0 + row[4].1 - all).abs() < 0.1);
        assert_eq!(shelf_row(&[], 104.0, 96.0, 14.0), (vec![], 0.0));
    }
}
