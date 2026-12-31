//! The picture of the shelf.

use aether_core::uia::{Item, Role};
use aether_widget_sdk::WidgetStyle;
use crate::bar::{PILLS, WG_PILL};
use crate::drawing::{BR, MEMDC, RT, TF_GLYPH_SM, ensure_mem, fill_rr, glyph, rf, rgba, set_color, text};
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE, Palette};
use crate::win::sf;
use super::backdrop::wg_rrect;
use super::bar_edit::bar_drag_note;
use super::bar_shelf::{BAR_ROWS, SEC_BAR, T_BAR_STEP, bar_help, bar_row_rect, bar_shelf_draw, bar_shelf_layout};
use super::board::{PREVIEW_SLOT, ensure_slot_vecs, wg_idx};
use super::draw::widget_draw_id;
use super::history::desk_now;
use super::kit::{Al, GREEN, REG, SEMI, col, disc, fade, wf};
use super::shelf_layout::{
    GAL_SECTIONS, GalCard, SH_KINDS, SH_PAD, SH_TOOLS, SH_TOOLSET, T_WIDGETS, gallery_layout, gallery_view,
    shelf_chip_rects, shelf_folded, shelf_kind_rects, shelf_max, shelf_search_rect, shelf_tool_rects,
};
use super::state::WG;

pub(super) fn gallery_draw(rt: &ID2D1DCRenderTarget, fw: f32, fh: f32) {
    let pal = *PALETTE.borrow();
    let light = LIGHT.get();
    let hov = WG.shelf.hover.get();
    let t = |s: &str, dip: f32, wt: i32, al: Al, r: D2D_RECT_F, c: D2D1_COLOR_F| {
        text(s, wf(dip, wt, al).as_ref(), r.left, r.top, r.right, r.bottom, c, 1.0);
    };
    let bg = if light { rgba(247, 248, 251, 1.0) } else { rgba(27, 28, 34, 1.0) };
    fill_rr(0.0, 0.0, fw, fh, 0.0, bg, 1.0);
    // A thin line in the accent color ties the shelf to the frames around the widgets.
    fill_rr(0.0, 0.0, fw, sf(2.0), 0.0, pal.accent, 0.9);

    // Tools
    let tools = shelf_tool_rects(fw);
    let (can_undo, can_redo) = {
        let h = WG.history.borrow();
        (h.can_undo(&desk_now()), h.can_redo())
    };
    let cy = sf(26.0);
    let kinds = shelf_kind_rects();
    fill_rr(kinds[0].left - sf(3.0), kinds[0].top - sf(3.0), kinds[1].right + sf(3.0), kinds[1].bottom + sf(3.0), sf(11.0), pal.chip, 1.0);
    for (i, r) in kinds.iter().enumerate().filter(|(_, r)| r.right > r.left) {
        let on = (i == 1) == (WG.shelf.section.get() == SEC_BAR);
        if on || hov == T_WIDGETS + i as i32 {
            fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), if on { pal.accent } else { pal.chip_hover }, 1.0);
        }
        let ink = if on { on_accent(pal.accent) } else { pal.text };
        glyph(SH_KINDS[i].0, TF_GLYPH_SM.borrow().as_ref(), r.left + sf(18.0), cy, sf(9.0), ink, 1.0);
        t(SH_KINDS[i].1, 13.0, SEMI, Al::L, rf(r.left + sf(32.0), r.top, r.right, r.bottom), ink);
    }
    let dragging = WG.shelf.drag.get() >= 0;
    let note = WG.shelf.note.borrow().clone();
    // Live Desktop Edit Mode Properties Inspector (`71-23` / `Desktop.md §11`):
    // shows exact coordinates and dimensions while positioning/resizing a widget.
    let prop_inspector: String = {
        let wp = WG_PILL.get();
        if wp >= 0 {
            let pills = PILLS.borrow();
            pills.get(wp as usize).map(|p| {
                let id = WG.ids
                    .borrow()
                    .get(wg_idx(wp).max(0) as usize)
                    .and_then(|s| s.clone())
                    .unwrap_or_else(|| "Widget".into());
                format!(
                    "{id}  \u{00B7}  Pos: {}, {}  \u{00B7}  Size: {}\u{00D7}{} px  \u{00B7}  Right-click for style",
                    p.x, p.y, p.w, p.ht
                )
            }).unwrap_or_default()
        } else {
            String::new()
        }
    };
    let msg = if let Some(m) = bar_drag_note() {
        m
    } else if !prop_inspector.is_empty() {
        &prop_inspector
    } else if dragging {
        "Drop it here to put it back"
    } else if !note.is_empty() {
        &note
    } else if WG.shelf.section.get() == SEC_BAR {
        bar_help(hov).unwrap_or("Drag things on the taskbar to move them, or off it to remove them. Then choose Done")
    } else {
        "Drag widgets onto your desktop"
    };
    let (l, r) = (kinds[1].right + sf(18.0), tools[0].left - sf(12.0));
    t(msg, 12.0, REG, Al::L, rf(l, sf(8.0), r, sf(44.0)), pal.sub);
    for (i, r) in tools.iter().enumerate() {
        let (g, name) = SH_TOOLSET[i];
        let g = if i == 3 && shelf_folded() { 0xE70E } else { g };
        let hot = hov == 200 + i as i32;
        let off = i == 0 && !can_undo || i == 1 && !can_redo;
        let main = i == 5;
        let fill = if main { pal.accent } else if hot && !off { pal.chip_hover } else { pal.chip };
        fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), fill, if main && hot { 0.86 } else if off { 0.5 } else { 1.0 });
        let ink = if main { on_accent(pal.accent) } else { fade(pal.text, if off { 0.35 } else { 1.0 }) };
        if matches!(i, 0 | 1 | 3) {
            glyph(g, TF_GLYPH_SM.borrow().as_ref(), (r.left + r.right) / 2.0, cy, sf(9.0), ink, 1.0);
            continue;
        }
        let mut x = r.left + sf(14.0);
        if g != 0 {
            glyph(g, TF_GLYPH_SM.borrow().as_ref(), x + sf(6.0), cy, sf(9.0), ink, 1.0);
            x += sf(20.0);
        }
        t(name, 12.5, SEMI, Al::L, rf(x, r.top, r.right, r.bottom), ink);
    }
    if shelf_folded() {
        return;
    }

    // Sections and search
    let sec = WG.shelf.section.get();
    if sec == SEC_BAR {
        t("Parts for the taskbar", 13.0, SEMI, Al::L, rf(sf(SH_PAD), sf(SH_TOOLS + 3.0), fw / 2.0, sf(SH_TOOLS + 31.0)), pal.text);
    }
    for (i, r) in shelf_chip_rects(fw).iter().enumerate().filter(|(_, r)| r.right > r.left) {
        let on = i == sec;
        if on || hov == 100 + i as i32 {
            fill_rr(r.left, r.top, r.right, r.bottom, sf(14.0), if on { pal.accent_soft } else { pal.chip_hover }, 1.0);
        }
        t(GAL_SECTIONS[i].0, 12.0, if on { SEMI } else { REG }, Al::C, *r, if on { pal.accent_ink } else { pal.text });
    }
    let s = shelf_search_rect(fw);
    let find = WG.shelf.find.borrow().clone();
    fill_rr(s.left, s.top, s.right, s.bottom, sf(8.0), pal.chip, 1.0);
    if !find.is_empty() {
        fill_rr(s.left + sf(8.0), s.bottom - sf(2.0), s.right - sf(8.0), s.bottom, sf(1.0), pal.accent, 1.0);
    }
    glyph(0xE721, TF_GLYPH_SM.borrow().as_ref(), s.left + sf(16.0), (s.top + s.bottom) / 2.0, sf(8.0), pal.sub, 1.0);
    let sr = rf(s.left + sf(32.0), s.top, s.right - sf(8.0), s.bottom);
    aether_core::ime::here(sr.left, sr.top, sr.bottom);
    if find.is_empty() {
        t("Type to search", 12.0, REG, Al::L, sr, pal.sub);
    } else {
        t(crate::lang::keep(&find), 12.0, REG, Al::L, sr, pal.text);
    }

    // Widgets, or the parts of the taskbar
    let bar = sec == SEC_BAR;
    let (cards, rects, _) = if bar { Default::default() } else { gallery_layout(fw) };
    let max = shelf_max(fw);
    let v = gallery_view(fw);
    unsafe { rt.PushAxisAlignedClip(&rf(v.left - sf(6.0), v.top, v.right + sf(6.0), v.bottom), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED) };
    if bar {
        bar_shelf_draw(rt, fw, hov, &pal);
    } else if cards.is_empty() {
        let none = if find.is_empty() { "No widgets on your desktop yet." } else { "No widget found" };
        t(none, 13.0, REG, Al::C, rf(v.left, v.top, v.right, v.bottom - sf(20.0)), pal.sub);
    }
    for (i, (c, r)) in cards.iter().zip(&rects).enumerate() {
        if r.right < v.left - sf(8.0) || r.left > v.right + sf(8.0) {
            continue;
        }
        gallery_preview(rt, c, r, hov == i as i32 && !dragging, &pal);
        t(&c.title, 11.5, SEMI, Al::C, rf(r.left - sf(6.0), r.bottom + sf(5.0), r.right + sf(6.0), r.bottom + sf(22.0)), pal.text);
    }
    unsafe { rt.PopAxisAlignedClip() };
    if max > 0.0 {
        let track = v.right - v.left;
        let len = (track * track / (track + max)).max(sf(40.0));
        let x = v.left + (track - len) * (WG.shelf.scroll.get().0 / max).clamp(0.0, 1.0);
        fill_rr(x, fh - sf(9.0), x + len, fh - sf(5.0), sf(2.0), fade(pal.text, 0.26), 1.0);
    }
}

/// Black or white, whichever reads better on the accent.
pub fn on_accent(a: D2D1_COLOR_F) -> D2D1_COLOR_F {
    if 0.299 * a.r + 0.587 * a.g + 0.114 * a.b > 0.62 { rgba(16, 18, 24, 1.0) } else { rgba(255, 255, 255, 1.0) }
}

/// One widget as it looks on the desktop, scaled to fit `area`, with its add or added badge.
fn gallery_preview(rt: &ID2D1DCRenderTarget, c: &GalCard, area: &D2D_RECT_F, hot: bool, pal: &Palette) {
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    let k = (aw / c.size.0).min(ah / c.size.1);
    let (w, h) = (c.size.0 * k, c.size.1 * k);
    let (x, y) = (area.left + (aw - w) / 2.0, area.top + (ah - h) / 2.0);
    let rad = sf(18.0) * k;
    let card = if LIGHT.get() { rgba(255, 255, 255, 1.0) } else { rgba(48, 50, 58, 1.0) };
    fill_rr(x, y, x + w, y + h, rad, card, 1.0);
    ensure_slot_vecs();
    let id = windows_numerics::Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
    unsafe { rt.SetTransform(&windows_numerics::Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y }) };
    widget_draw_id(&c.id, PREVIEW_SLOT, WidgetStyle::default(), c.size.0, c.size.1);
    unsafe { rt.SetTransform(&id) };
    if let Some(br) = BR.borrow().as_ref() {
        let (line, th) = if c.on { (pal.accent, sf(2.0)) } else { (if hot { pal.accent_line } else { pal.line }, 1.0) };
        set_color(line, 1.0);
        let q = th / 2.0;
        unsafe { rt.DrawRoundedRectangle(&wg_rrect(x + q, y + q, x + w - q, y + h - q, (rad - q).max(0.0)), br, th, None::<&ID2D1StrokeStyle>) };
    }
    if c.on || hot {
        let (bx, by) = (x + w - sf(4.0), y + sf(4.0));
        let (g, fill) = match (c.on, hot) {
            (true, false) => (0xE73Eu16, pal.accent),
            _ => (0xE710, col(GREEN)),
        };
        disc(bx, by, sf(12.0), if LIGHT.get() { rgba(246, 247, 250, 1.0) } else { rgba(28, 29, 34, 1.0) });
        disc(bx, by, sf(10.0), fill);
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), bx, by, sf(7.0), if c.on && !hot { on_accent(fill) } else { col(0xFFFFFF) }, 1.0);
    }
}

/// What can be used on the shelf. The numbers are those of `gallery_hit`.
fn gallery_places(fw: f32) -> Vec<Item> {
    let at = |r: &D2D_RECT_F| [r.left, r.top, r.right, r.bottom];
    let button = |id: i32, r: &D2D_RECT_F| Item::new(id + 1, Role::Button, at(r));
    let bar = WG.shelf.section.get() == SEC_BAR;
    let mut out: Vec<Item> = Vec::new();
    for (i, r) in shelf_tool_rects(fw).iter().enumerate() {
        out.push(button(200 + i as i32, r).called(SH_TOOLSET[i].1));
    }
    for (i, r) in shelf_kind_rects().iter().enumerate() {
        out.push(Item::new(T_WIDGETS + i as i32 + 1, Role::Tab(bar == (i == 1)), at(r)));
    }
    if shelf_folded() {
        return out;
    }
    for (i, r) in shelf_chip_rects(fw).iter().enumerate() {
        out.push(Item::new(100 + i as i32 + 1, Role::Tab(WG.shelf.section.get() == i), at(r)));
    }
    let view = gallery_view(fw);
    let cards = if bar { bar_shelf_layout(fw).1 } else { gallery_layout(fw).1 };
    for (i, r) in cards.iter().enumerate() {
        let r = rf(r.left.max(view.left), r.top, r.right.min(view.right), r.bottom + sf(40.0));
        out.push(button(i as i32, &r)); // the name below belongs to the card
    }
    if let Some(p) = if bar { bar_shelf_layout(fw).0 } else { None } {
        for i in 0..BAR_ROWS {
            for (k, r) in bar_row_rect(&p, i).1.iter().enumerate() {
                out.push(button(T_BAR_STEP + (i * 2 + k) as i32, r).called(if k == 0 { "Previous" } else { "Next" }));
            }
        }
    }
    out
}

pub(super) fn wg_gallery_paint(h: HWND) {
    use windows::Win32::Graphics::Gdi::{BeginPaint, BitBlt, EndPaint, PAINTSTRUCT};
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let (cw, ch) = (rc.right, rc.bottom);
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(h, &mut ps) };
    if cw > 0 && ch > 0 && !MEMDC.get().0.is_null() {
        ensure_mem(cw, ch);
        let rt = RT.borrow().clone();
        if let Some(rt) = rt {
            let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
            if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_ok() {
                unsafe { rt.BeginDraw() };
                gallery_draw(&rt, cw as f32, ch as f32);
                crate::drawing::offer(h, || gallery_places(cw as f32));
                unsafe {
                    let _ = rt.EndDraw(None, None);
                    let _ = BitBlt(hdc, 0, 0, cw, ch, Some(MEMDC.get()), 0, 0, SRCCOPY);
                }
            }
        }
    }
    let _ = unsafe { EndPaint(h, &ps) };
}
