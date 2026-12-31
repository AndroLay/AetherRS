//! Edit Desktop: the list of widgets on the left.

use aether_core::canvas::Rect as CR;
use crate::win::sf;
use super::bar_edit::bar_setup;
use super::bar_shelf::{SEC_BAR, bar_cards};
use super::history::wg_kind;
use super::shelf_layout::{gallery_cards, gallery_section};
use super::state::WG;
use super::studio_layout::{STUDIO_CATS, StudioHit, studio_offset_rect};
use super::studio_paint::{Pen, studio_box};
use super::studio_props::Focus;
use super::studio_shots::{PART_HIGH, PICTURE_AGE, part_picture, part_wide, widget_picture};

const TILE_LABEL: f32 = 26.0;
const TILE_GAP: f32 = 8.0;
const TILE_PAD: f32 = 8.0;
const TILE_TALLEST: f32 = 190.0;

/// Tiles for things of these sizes (DIP) in a list `wide` across: the tile, and the picture in it. Two small ones
/// share a row; when a wide one comes between them it waits, so no hole is left.
fn studio_tiles(sizes: &[(f32, f32)], wide: f32) -> (Vec<(CR, CR)>, f32) {
    let half = (wide - TILE_GAP) / 2.0;
    let none = CR { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 };
    let mut out = vec![(none, none); sizes.len()];
    // Size of the picture when the tile is `w` across.
    let fit = |s: (f32, f32), w: f32| {
        let k = ((w - 2.0 * TILE_PAD) / s.0.max(1.0)).min(TILE_TALLEST / s.1.max(1.0)).min(1.0);
        (s.0 * k, s.1 * k)
    };
    let mut y = 0.0f32;
    let mut place = |out: &mut Vec<(CR, CR)>, row: &[usize], w: f32| {
        let high = row.iter().map(|i| fit(sizes[*i], w).1).fold(24.0, f32::max);
        for (n, i) in row.iter().enumerate() {
            let tile = studio_box(n as f32 * (w + TILE_GAP), y, w, high + 2.0 * TILE_PAD + TILE_LABEL - 4.0);
            let (pw, ph) = fit(sizes[*i], w);
            out[*i] = (tile, studio_box(tile.left + (w - pw) / 2.0, y + TILE_PAD + (high - ph) / 2.0, pw, ph));
        }
        y += high + 2.0 * TILE_PAD + TILE_LABEL - 4.0 + TILE_GAP;
    };
    let mut lone: Option<usize> = None;
    let mut waiting: Vec<usize> = Vec::new();
    for (i, s) in sizes.iter().enumerate() {
        if s.0 > half * 1.3 {
            if lone.is_some() {
                waiting.push(i);
            } else {
                place(&mut out, &[i], wide);
            }
            continue;
        }
        match lone.take() {
            None => lone = Some(i),
            Some(a) => {
                place(&mut out, &[a, i], half);
                for w in waiting.drain(..) {
                    place(&mut out, &[w], wide);
                }
            }
        }
    }
    if let Some(a) = lone {
        place(&mut out, &[a], half);
    }
    for w in waiting {
        place(&mut out, &[w], wide);
    }
    (out, (y - TILE_GAP).max(0.0))
}

/// Begins a list that scrolls: returns how far it is scrolled.
pub(super) fn studio_list(pen: &Pen, r: CR, high: f32, left: bool) -> f32 {
    let most = (high - (r.bottom - r.top)).max(0.0);
    let mut st = WG.studio.borrow_mut();
    let (at, max) = {
        let st = &mut *st;
        if left { (&mut st.left_scroll, &mut st.left_max) } else { (&mut st.right_scroll, &mut st.right_max) }
    };
    *max = most;
    *at = aether_core::clamp_f32_safe(*at, 0.0, most);
    let at = *at;
    drop(st);
    pen.c.set_clip(Some(CR { left: r.left - 6.0, right: r.right + 10.0, ..r }));
    pen.view.set((r.top, r.bottom));
    pen.scroll_mark(r.right + 9.0, r.top, r.bottom, at, most);
    at
}

pub(super) fn studio_list_end(pen: &Pen) {
    pen.c.set_clip(None);
    pen.view.set((0.0, f32::MAX));
}

pub(super) fn studio_library(pen: &Pen, r: CR) {
    let bar = WG.shelf.section.get() == SEC_BAR;
    let (x0, x1) = (r.left + 12.0, r.right - 12.0);
    let mut y = r.top + 12.0;
    pen.words(if bar { "Parts of the taskbar" } else { "Widgets" }, &pen.title, CR { left: x0, top: y, right: x1 - 28.0, bottom: y + 24.0 }, pen.ink(0.96));
    let shut = studio_box(x1 - 24.0, y, 24.0, 24.0);
    if pen.hot(&StudioHit::ToggleLeftDrawer) {
        pen.c.fill(shut, 7.0, pen.chip_hot);
    }
    pen.mid("\u{E711}", &pen.glyph, shut, pen.ink(0.7));
    pen.hit(shut, StudioHit::ToggleLeftDrawer);
    y += 32.0;

    let find = WG.shelf.find.borrow().clone();
    let q = studio_box(x0, y, x1 - x0, 32.0);
    pen.c.fill(q, 9.0, pen.chip);
    if !find.is_empty() {
        pen.c.stroke(q, 9.0, pen.acc(0.9), 1.2);
    }
    pen.mid("\u{E721}", &pen.glyph, studio_box(q.left + 6.0, q.top, 22.0, 32.0), pen.ink(0.6));
    let (t, ink) = if find.is_empty() { (crate::lang::tr("Type to search").into_owned(), pen.ink(0.5)) } else { (crate::lang::keep(&find).to_string(), pen.ink(0.96)) };
    pen.words(&t, &pen.text, CR { left: q.left + 32.0, right: q.right - 8.0, ..q }, ink);
    let end = if find.is_empty() { 0.0 } else { pen.c.text_w(&find, &pen.text) };
    pen.c.text_cursor((q.left + 32.0 + end).min(q.right - 8.0), q.top + 6.0, q.bottom - 6.0);
    pen.hit(q, StudioHit::Search);
    y += 40.0;

    if bar {
        return studio_parts(pen, CR { left: x0, top: y, right: x1, bottom: r.bottom - 10.0 });
    }
    // The groups, as many in a row as have room.
    let mut x = x0;
    for (name, sec) in STUDIO_CATS {
        let w = pen.c.text_w(name, &pen.m_small) + 20.0;
        if x + w > x1 && x > x0 {
            x = x0;
            y += 30.0;
        }
        pen.button(studio_box(x, y, w, 26.0), name, WG.shelf.section.get() == sec, StudioHit::Cat(sec));
        x += w + 5.0;
    }
    y += 36.0;

    let foot = r.bottom - 42.0;
    let list = CR { left: x0, top: y, right: x1, bottom: foot - 8.0 };
    let cards = gallery_section(gallery_cards(), WG.shelf.section.get(), &find);
    if cards.is_empty() {
        pen.note(if find.is_empty() { "No widgets in this group" } else { "No widget found" }, x0, x1, y + 6.0, pen.ink(0.6));
    }
    let dip = sf(1.0).max(0.1);
    let sizes: Vec<(f32, f32)> = cards.iter().map(|c| (c.size.0 / dip, c.size.1 / dip)).collect();
    let (tiles, high) = studio_tiles(&sizes, x1 - x0);
    let at = studio_list(pen, list, high, true);
    let chosen = WG.studio.borrow().selected.clone();
    for (i, (card, (tile, pic))) in cards.iter().zip(&tiles).enumerate() {
        let tile = studio_offset_rect(*tile, x0, y - at);
        if !pen.seen(tile.top, tile.bottom) {
            continue;
        }
        let hit = StudioHit::LeftCard(i);
        let mine = chosen.as_deref().is_some_and(|s| wg_kind(s) == card.id);
        studio_tile(pen, tile, &card.title, mine, pen.hot(&hit), if card.on { "\u{E73E}" } else { "\u{E710}" }, card.on);
        widget_picture(pen, card, studio_offset_rect(*pic, x0, y - at));
        pen.hit(tile, hit);
    }
    studio_list_end(pen);
    pen.button(studio_box(x0, foot, x1 - x0, 30.0), "Get more in the Store", false, StudioHit::OpenStore);
}

/// The ground of a tile, its name, and a small sign at the right.
fn studio_tile(pen: &Pen, r: CR, name: &str, chosen: bool, hot: bool, sign: &str, lit: bool) {
    pen.c.fill(r, 12.0, if hot { pen.chip_hot } else { pen.card });
    pen.c.stroke(r, 12.0, if chosen { pen.acc(1.0) } else { pen.line }, if chosen { 1.8 } else { 1.0 });
    let label = CR { left: r.left + 10.0, top: r.bottom - TILE_LABEL, right: r.right - 28.0, bottom: r.bottom - 3.0 };
    pen.words(name, &pen.small, label, pen.ink(0.92));
    pen.mid(sign, &pen.glyph, CR { left: r.right - 28.0, right: r.right - 6.0, ..label }, if lit { pen.acc(1.0) } else { pen.ink(if hot { 0.9 } else { 0.45 }) });
}

/// The parts of the taskbar, each on a piece of it.
fn studio_parts(pen: &Pen, list: CR) {
    let parts = bar_cards();
    let on = bar_setup().on;
    let sizes: Vec<(f32, f32)> = parts.iter().map(|p| (part_wide(*p).unwrap_or(40.0).max(56.0), PART_HIGH)).collect();
    let (tiles, high) = studio_tiles(&sizes, list.right - list.left);
    let at = studio_list(pen, list, high, true);
    let focus = WG.studio.borrow().focus;
    for (i, (part, (tile, pic))) in parts.iter().zip(&tiles).enumerate() {
        let (tile, pic) = (studio_offset_rect(*tile, list.left, list.top - at), studio_offset_rect(*pic, list.left, list.top - at));
        if !pen.seen(tile.top, tile.bottom) {
            continue;
        }
        let there = !part.spacer() && on & part.bit() != 0;
        let hit = StudioHit::BarPart(i);
        let hot = pen.hot(&hit) || pen.hot(&StudioHit::PartToggle(*part));
        studio_tile(pen, tile, part.info().title, focus == Focus::Part(*part), hot, if there { "\u{E73E}" } else { "\u{E710}" }, there);
        part_picture(pen, *part, pic, PICTURE_AGE);
        pen.hit(tile, hit);
        if !part.stays() {
            pen.hit(CR { left: tile.right - 30.0, top: tile.bottom - TILE_LABEL, ..tile }, StudioHit::PartToggle(*part));
        }
    }
    studio_list_end(pen);
}
