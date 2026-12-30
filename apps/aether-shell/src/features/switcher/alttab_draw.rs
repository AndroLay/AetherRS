//! How the Alt+Tab panel looks: its size, the five styles, and drawing it.

use aether_shell_rt::bar::layer_present;
use aether_shell_rt::drawing::{
    MEMDC, RT, TF_GLYPH_SM, TF_S, TF_SSC, TF_XS, ensure_mem, fill_rr, glyph, rgba, set_color, text,
};
use aether_shell_rt::prefs::{ALT_ANIM, ALT_STYLE};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::theme::{LIGHT, PALETTE, Palette};
use aether_shell_rt::win::{s, sf};
use crate::switcher_logic as alt;
use super::alttab::SW_GLIDE_MS;
use super::cards::{OvItem, sw_label, sw_member, sw_name};
use super::draw::{ov_layout, ov_offset, ov_outline, ov_rc, ov_rc_off, ov_rr};
use super::icons_blur::{sw_blur_draw, sw_draw_item_icon};
use super::input::sw_x_rects;
use super::state::{lists, ov};
use super::thumbs::tv_xform_rect;

/// A group as a small picture of its layout: one tile per window where it stands, with its icon.
fn sw_draw_layout(it: &OvItem, x: f32, y: f32, w: f32, h: f32, light: bool) {
    let tile = if light { rgba(0, 0, 0, 0.12) } else { rgba(255, 255, 255, 0.17) };
    let gap = (w * 0.02).max(1.0);
    for k in 0..it.gn as usize {
        let f = it.gf[k];
        let (l, t, r, b) = (x + w * f[0] + gap, y + h * f[1] + gap, x + w * f[2] - gap, y + h * f[3] - gap);
        fill_rr(l, t, r, b, (w * 0.07).min(sf(7.0)), tile, 1.0);
        let sz = ((r - l).min(b - t) * 0.74).min(sf(36.0));
        sw_draw_item_icon(&sw_member(it, k), (l + r - sz) / 2.0, (t + b - sz) / 2.0, sz);
    }
}

/// The rectangle of member `k` in the card's thumbnail area (with a small gap, like Windows).
pub(super) fn sw_member_rect(it: &OvItem, k: usize) -> RECT {
    let t = it.thumb;
    let (w, h) = ((t.right - t.left) as f32, (t.bottom - t.top) as f32);
    let f = it.gf[k];
    let gap = s(2.0);
    RECT {
        left: t.left + (w * f[0]) as i32 + if f[0] > 0.0 { gap } else { 0 },
        top: t.top + (h * f[1]) as i32 + if f[1] > 0.0 { gap } else { 0 },
        right: t.left + (w * f[2]) as i32 - if f[2] < 1.0 { gap } else { 0 },
        bottom: t.top + (h * f[3]) as i32 - if f[3] < 1.0 { gap } else { 0 },
    }
}

// Alt+Tab like in Windows (`ov_render_switch`): one card per program (title + icon above, DWM thumbnail below) in
// rows in the middle of the screen, arranged like Task View (`ov_layout`). Tab / right arrow go forward, Shift+Tab /
// left arrow back (±1); up/down go to the row above or below (`sw_vstep`). The highlight glides (`Overlay::glide`) and the
// background is blurred (`SW_BLUR`). Basic values in DIP (times `sf`).
/// The thumbnail height to start with at 100% scale; `w12_flow_layout` makes it smaller when the cards don't fit.
const SW_THUMB_H0: f32 = 180.0;
/// Largest panel (part of the screen's width and height).
const SW_MAX_W_FRAC: f32 = 0.92;
const SW_MAX_H_FRAC: f32 = 0.70;
/// The panel's padding at 100% scale.
const SW_PAD0: f32 = 12.0;
/// Space between icon and title, and between the card's edge and its content.
const SW_TEXT_GAP0: f32 = 8.0;
/// The small icon in the card's title.
const SW_HEAD_ICON0: f32 = 20.0;
/// The large icon: in the middle of windows without a thumbnail (e.g. minimized); also the size kept in the icon
/// cache.
pub(super) const SW_BIG_ICON0: f32 = 64.0;
/// Corner radius of the panel.
const SW_PANEL_RAD0: f32 = 8.0;
/// Corner radius of cards and highlight.
const SW_ROW_RAD0: f32 = 8.0;

/// The size `(bw, bh)` of the Alt+Tab panel on a screen of `mw` x `mh`. The cards are arranged like in Task View
/// (`ov_layout`) within a part of the screen; `ov_offset` moves cards and thumbnails inside the padding.
fn sw_layout(mw: f32, mh: f32) -> (f32, f32) {
    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        let n = lists().items.borrow().len();
        let (w, h) = alt::panel(ALT_STYLE.get(), n, mw, mh, sf(1.0));
        SW_DIMS.set((mw, w.round(), h.round()));
        sw_place();
        return (w, h);
    }
    let pad = sf(SW_PAD0);
    let (gw, gh) = ov_layout(mw * SW_MAX_W_FRAC - 2.0 * pad, mh * SW_MAX_H_FRAC - 2.0 * pad, sf(SW_THUMB_H0));
    ov_offset(pad.round() as i32, pad.round() as i32);
    (gw + 2.0 * pad, gh + 2.0 * pad)
}

/// Monitor width and panel size of the current layout (px).
static SW_DIMS: SyncCell<Cell<(f32, f32, f32)>> = SyncCell::new(Cell::new((0.0, 0.0, 0.0)));
/// Length of a slide, zoom or roll.
pub(super) const SW_MOVE_MS: u32 = 190;

fn sw_panel_rad() -> f32 {
    sf(match ALT_STYLE.get() {
        alt::STYLE_PREVIEWS => SW_PANEL_RAD0,
        alt::STYLE_LIST => 16.0,
        _ => 26.0,
    })
}

/// Where the panel goes on monitor `m`: a reel sits at its edge, everything else in the middle.
pub(super) fn sw_panel_rect(m: RECT) -> RECT {
    let (mw, mh) = ((m.right - m.left) as f32, (m.bottom - m.top) as f32);
    let (bw, bh) = sw_layout(mw, mh);
    let left = match ALT_STYLE.get() {
        alt::STYLE_SIDE => m.left + s(16.0),
        alt::STYLE_SIDE_RIGHT => m.right - s(16.0) - bw.round() as i32,
        _ => m.left + ((mw - bw) / 2.0) as i32,
    };
    let top = m.top + ((mh - bh) / 2.0) as i32;
    ov_rc(left, top, left + bw.round() as i32, top + bh.round() as i32)
}

/// Put every card where the current position says it goes.
pub(super) fn sw_place() {
    let style = ALT_STYLE.get();
    let (mw, w, h) = SW_DIMS.get();
    let mut items = lists().items.borrow_mut();
    let slots = alt::place(style, items.len(), ov().pos.get(), mw, w, h, sf(1.0));
    let px = |r: [f32; 4]| ov_rc(r[0].round() as i32, r[1].round() as i32, r[2].round() as i32, r[3].round() as i32);
    for (it, sl) in items.iter_mut().zip(slots) {
        it.card = px(sl.card);
        it.thumb = px(sl.thumb);
        it.dim = sl.alpha;
    }
}

/// Panel position while it slides in.
pub(super) fn sw_present_rc() -> RECT {
    let mut rc = ov().rc.get();
    if alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get()) == alt::ANIM_SLIDE {
        let left = 1.0 - ov().enter.get();
        match ALT_STYLE.get() {
            alt::STYLE_SIDE => ov_rc_off(&mut rc, -(left * sf(140.0)) as i32, 0),
            alt::STYLE_SIDE_RIGHT => ov_rc_off(&mut rc, (left * sf(140.0)) as i32, 0),
            _ => ov_rc_off(&mut rc, 0, (left * sf(56.0)) as i32),
        }
    }
    rc
}

fn sw_zoom() -> f32 {
    if alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get()) == alt::ANIM_ZOOM { 0.90 + 0.10 * ov().enter.get() } else { 1.0 }
}

/// A preview rectangle as shown while the panel zooms in.
pub(super) fn sw_view_rect(r: RECT) -> RECT {
    let z = sw_zoom();
    if z >= 0.999 {
        return r;
    }
    let rc = ov().rc.get();
    tv_xform_rect(r, (rc.right - rc.left) as f32 / 2.0, (rc.bottom - rc.top) as f32 / 2.0, z, 0.0, 0.0)
}

/// Cards of the icon, reel, carousel and list styles (the panel behind them is already drawn).
fn sw_draw_styled(wf: f32, hf: f32, light: bool, c: &Palette) {
    let style = ALT_STYLE.get();
    let (sel, hot) = (ov().sel.get(), ov().hot.get());
    let n = lists().items.borrow().len();
    let sel_fill = if light { rgba(0, 0, 0, 0.09) } else { rgba(255, 255, 255, 0.15) };
    let hot_fill = if light { rgba(0, 0, 0, 0.045) } else { rgba(255, 255, 255, 0.07) };
    let crad = sf(if style == alt::STYLE_LIST { 10.0 } else { 18.0 });
    // The highlight: slides over the icons, follows the list, and stays put while a reel rolls under it.
    let hl: Option<[f32; 4]> = if style == alt::STYLE_ICONS {
        let of = |r: RECT| [r.left as f32, r.top as f32, r.right as f32, r.bottom as f32];
        ov().glide
            .get()
            .map(|g| {
                let ms = aether_core::anim::scale_ms(SW_GLIDE_MS as f32).max(1.0);
                let t = g.t0.elapsed().as_secs_f32() * 1000.0 / ms;
                let (a, b) = (of(g.from), of(g.to));
                std::array::from_fn(|i| alt::roll(a[i], b[i], t))
            })
            .or_else(|| lists().items.borrow().get(sel.max(0) as usize).map(|it| of(it.card)))
    } else {
        Some(alt::highlight(style, n, ov().pos.get(), wf, hf, sf(1.0)))
    };
    if let Some(r) = hl {
        fill_rr(r[0], r[1], r[2], r[3], crad, sel_fill, 1.0);
        if style != alt::STYLE_LIST {
            set_color(if light { rgba(0, 0, 0, 0.10) } else { rgba(255, 255, 255, 0.16) }, 1.0);
            ov_outline(&ov_rr(r[0] + 0.5, r[1] + 0.5, r[2] - 0.5, r[3] - 0.5, crad - 0.5), 1.0);
        }
    }
    let thumb_bg = if light { rgba(0, 0, 0, 0.07) } else { rgba(0, 0, 0, 0.30) };
    for i in 0..n {
        let it = lists().items.borrow()[i];
        let (l, t, r, b) = (it.card.left as f32, it.card.top as f32, it.card.right as f32, it.card.bottom as f32);
        if b <= 0.0 || t >= hf || r <= 0.0 || l >= wf {
            continue;
        }
        let is_sel = i as i32 == sel;
        let is_hot = i as i32 == hot;
        if is_hot && !is_sel {
            fill_rr(l, t, r, b, crad, hot_fill, 1.0);
        }
        match style {
            alt::STYLE_ICONS if it.gn > 0 => {
                let (gw, gh) = (sf(84.0), sf(62.0));
                sw_draw_layout(&it, (l + r - gw) / 2.0, (t + b - gh) / 2.0, gw, gh, light);
            }
            alt::STYLE_ICONS => {
                let sz = sf(76.0);
                sw_draw_item_icon(&it, (l + r - sz) / 2.0, (t + b - sz) / 2.0, sz);
            }
            alt::STYLE_LIST if it.gn > 0 => {
                let (gw, gh) = (sf(38.0), sf(28.0));
                sw_draw_layout(&it, l + sf(7.0), (t + b - gh) / 2.0, gw, gh, light);
                let (x_right, kind_w) = (r - sf(14.0), sf(130.0));
                text(crate::lang::keep(&sw_label(&it)), TF_S.borrow().as_ref(), l + sf(52.0), t, x_right - kind_w - sf(8.0), b, c.text, 1.0);
                text("Side by side", TF_XS.borrow().as_ref(), x_right - kind_w, t, x_right, b, c.sub, 1.0);
            }
            alt::STYLE_LIST => {
                let sz = sf(28.0);
                sw_draw_item_icon(&it, l + sf(12.0), (t + b - sz) / 2.0, sz);
                let app = APPS.borrow().get(it.app.max(0) as usize).filter(|_| it.app >= 0).map(|a| a.name.clone()).unwrap_or_default();
                let title = sw_name(&it);
                let x_right = if is_sel || is_hot { r - sf(40.0) } else { r - sf(14.0) };
                let app_w = if app.is_empty() || app == title { 0.0 } else { sf(130.0) };
                text(crate::lang::keep(&title), TF_S.borrow().as_ref(), l + sf(52.0), t, x_right - app_w - sf(8.0), b, c.text, 1.0);
                if app_w > 0.0 {
                    text(&app, TF_XS.borrow().as_ref(), x_right - app_w, t, x_right, b, c.sub, 1.0);
                }
            }
            _ => {
                let (tl, tt, tx, tb) = (it.thumb.left as f32, it.thumb.top as f32, it.thumb.right as f32, it.thumb.bottom as f32);
                let isz = sf(20.0) * (0.75 + 0.25 * it.dim);
                // A group shows the icons of all its windows.
                let icons = (it.gn as usize).max(1);
                for k in 0..icons {
                    sw_draw_item_icon(&if it.gn > 0 { sw_member(&it, k) } else { it }, tl + sf(2.0) + k as f32 * (isz + sf(3.0)), (t + tt - isz) / 2.0, isz);
                }
                let right = if it.gn == 0 && (is_sel || is_hot) { r - sf(36.0) } else { tx };
                let from = tl + icons as f32 * (isz + sf(3.0)) + sf(7.0);
                text(crate::lang::keep(&sw_label(&it)), TF_S.borrow().as_ref(), from, t, right, tt, c.text, it.dim);
                if it.gn > 0 {
                    for k in 0..it.gn as usize {
                        let m = sw_member_rect(&it, k);
                        let (ml, mt, mr, mb) = (m.left as f32, m.top as f32, m.right as f32, m.bottom as f32);
                        fill_rr(ml, mt, mr, mb, sf(6.0), thumb_bg, it.dim);
                        if (if k == 0 { it.th } else { it.gth[k] }) == 0 {
                            let big = sf(40.0) * it.dim;
                            sw_draw_item_icon(&sw_member(&it, k), (ml + mr - big) / 2.0, (mt + mb - big) / 2.0, big);
                        }
                    }
                    continue;
                }
                fill_rr(tl, tt, tx, tb, sf(10.0), thumb_bg, it.dim);
                // Minimized windows often have an empty preview: show the icon there too.
                if it.th == 0 || unsafe { IsIconic(it.h) }.as_bool() {
                    let big = sf(56.0) * it.dim;
                    sw_draw_item_icon(&it, (tl + tx - big) / 2.0, (tt + tb - big) / 2.0, big);
                }
            }
        }
        if is_sel || is_hot {
            for (_, xr) in sw_x_rects(&it) {
                let hx = is_hot && ov().hot_x.get();
                let (xl, xt, xx, xb) = (xr.left as f32, xr.top as f32, xr.right as f32, xr.bottom as f32);
                if hx {
                    fill_rr(xl, xt, xx, xb, (xx - xl) / 2.0, rgba(196, 43, 28, 1.0), 1.0);
                }
                let gc = if hx { rgba(255, 255, 255, 1.0) } else { c.text };
                glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), (xl + xx) / 2.0, (xt + xb) / 2.0, sf(9.0), gc, 1.0);
            }
        }
    }
    if style == alt::STYLE_ICONS {
        let shown = if hot >= 0 { hot } else { sel };
        let name = lists().items.borrow().get(shown.max(0) as usize).copied().map(|it| {
            if it.gn > 0 {
                return sw_label(&it);
            }
            APPS.borrow().get(it.app.max(0) as usize).filter(|_| it.app >= 0).map(|a| a.name.clone()).unwrap_or_else(|| sw_name(&it))
        });
        if let Some(name) = name {
            let (t, b) = alt::icon_name_band(hf, sf(1.0));
            text(crate::lang::keep(&name), TF_SSC.borrow().as_ref(), sf(16.0), t, wf - sf(16.0), b, c.text, 1.0);
        }
    }
}

/// Draws Alt+Tab like Windows does: a translucent rounded panel, one card per program (title above, DWM thumbnail
/// below), and the highlight. Called from `ov_render` in SWITCH mode.
pub(super) fn ov_render_switch() {
    let ui = ov().ui.get();
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if ui.0.is_null() {
        return;
    }
    let rc = ov().rc.get();
    let wi = rc.right - rc.left;
    let hi = rc.bottom - rc.top;
    let (wf, hf) = (wi as f32, hi as f32);
    ensure_mem(wi, hi);
    let brc = RECT { left: 0, top: 0, right: wi, bottom: hi };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    // SAFETY: rt is a valid Direct2D target; BindDC succeeded above.
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        let z = sw_zoom();
        rt.SetTransform(&windows_numerics::Matrix3x2 {
            M11: z,
            M12: 0.0,
            M21: 0.0,
            M22: z,
            M31: wf * (1.0 - z) / 2.0,
            M32: hf * (1.0 - z) / 2.0,
        });
    }
    let light = LIGHT.get();
    let c = *PALETTE.borrow();
    let sel = ov().sel.get();
    let hot_i = ov().hot.get();
    let rad = sw_panel_rad();
    let trad = sf(SW_ROW_RAD0);
    // The blurred background (`sw_blur_capture`) is drawn first; the panel's tint is then more transparent, so that
    // the blur can be seen.
    let blur_ok = sw_blur_draw(&rt, wf, hf, rad);
    let (pa_d, pa_l): (f32, f32) = if blur_ok { (0.55, 0.60) } else { (0.82, 0.88) };
    let panel = if light { rgba(245, 245, 245, pa_l) } else { rgba(30, 30, 30, pa_d) };
    let edge = if light { rgba(0, 0, 0, 0.12) } else { rgba(255, 255, 255, 0.10) };
    let sel_fill = if light { rgba(0, 0, 0, 0.06) } else { rgba(255, 255, 255, 0.10) };
    let hot_fill = if light { rgba(0, 0, 0, 0.03) } else { rgba(255, 255, 255, 0.06) };
    fill_rr(0.0, 0.0, wf, hf, rad, panel, 1.0);
    let rr = ov_rr(0.5, 0.5, wf - 0.5, hf - 0.5, rad);
    set_color(edge, 1.0);
    ov_outline(&rr, 1.0);

    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        sw_draw_styled(wf, hf, light, &c);
        sw_end_draw(&rt, ui);
        return;
    }

    // One card per program: the title (small icon + name) at the top, then the thumbnail area. `ov_thumbs` draws the
    // DWM thumbnails above the panel; here only the highlight, the placeholder and the large icon of windows without
    // a thumbnail (minimized).
    let items_n = lists().items.borrow().len();
    let thumb_bg = if light { rgba(0, 0, 0, 0.06) } else { rgba(0, 0, 0, 0.25) };
    let head_isz = sf(SW_HEAD_ICON0);
    let big_isz = sf(SW_BIG_ICON0);
    // The highlight in motion (`sw_select`): glides from the old card to the new one with a cubic ease-out. Meanwhile
    // the selected card has no highlight of its own.
    let glide_rc: Option<RECT> = ov().glide.get().map(|g| {
        let el = g.t0.elapsed().as_millis();
        let t = (el as f32 / SW_GLIDE_MS as f32).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - t).powi(3);
        let mix = |a: i32, b: i32| (a as f32 + (b - a) as f32 * e).round() as i32;
        RECT {
            left: mix(g.from.left, g.to.left),
            top: mix(g.from.top, g.to.top),
            right: mix(g.from.right, g.to.right),
            bottom: mix(g.from.bottom, g.to.bottom),
        }
    });
    if let Some(g) = glide_rc {
        fill_rr(g.left as f32, g.top as f32, g.right as f32, g.bottom as f32, trad, sel_fill, 1.0);
    }
    for i in 0..items_n {
        let it = lists().items.borrow()[i];
        let cr = it.card;
        let (l, t) = (cr.left as f32, cr.top as f32);
        let (r, b) = (cr.right as f32, cr.bottom as f32);
        if b <= 0.0 || t >= hf {
            continue; // cards outside the panel
        }
        if i as i32 == sel {
            if glide_rc.is_none() {
                fill_rr(l, t, r, b, trad, sel_fill, 1.0);
            }
        } else if i as i32 == hot_i {
            fill_rr(l, t, r, b, trad, hot_fill, 1.0);
        }
        let tr = it.thumb;
        let (tl, tt) = (tr.left as f32, tr.top as f32);
        let (tx, tb) = (tr.right as f32, tr.bottom as f32);
        // The title: small icon on the left, title beside it (vertically centered, see `text`), the X button at the
        // right when the card is hovered or selected. A snap group's card divides the title among its members (each
        // with icon, name and X).
        let iy = t + (tt - t - head_isz) / 2.0;
        let show_x = i as i32 == sel || i as i32 == hot_i;
        let xs = sw_x_rects(&it);
        let n_seg = (it.gn as usize).max(1);
        let seg_w = (r - l) / n_seg as f32;
        for k in 0..n_seg {
            let m = if it.gn > 0 { sw_member(&it, k) } else { it };
            let sx = if it.gn > 0 { l + seg_w * k as f32 + sf(6.0) } else { tl };
            let xr = xs[k.min(xs.len() - 1)].1;
            let right = if show_x { xr.left as f32 - sf(4.0) } else if it.gn > 0 { l + seg_w * (k + 1) as f32 - sf(4.0) } else { tx };
            sw_draw_item_icon(&m, sx, iy, head_isz);
            let name = sw_name(&m);
            text(crate::lang::keep(&name), TF_S.borrow().as_ref(), sx + head_isz + sf(SW_TEXT_GAP0), t, right, tt, c.text, 1.0);
            if show_x {
                let hx = i as i32 == hot_i && ov().hot_x.get() && ov().hot_member.get() == k as i32;
                if hx {
                    fill_rr(xr.left as f32, xr.top as f32, xr.right as f32, xr.bottom as f32, sf(5.0), rgba(196, 43, 28, 1.0), 1.0);
                }
                let gc = if hx { rgba(255, 255, 255, 1.0) } else { c.text };
                glyph(
                    0xE711,
                    TF_GLYPH_SM.borrow().as_ref(),
                    (xr.left + xr.right) as f32 / 2.0,
                    (xr.top + xr.bottom) as f32 / 2.0,
                    sf(10.0),
                    gc,
                    1.0,
                );
            }
        }
        // Thumbnail area: a placeholder, covered by the DWM thumbnail when there is one.
        fill_rr(tl, tt, tx, tb, trad, thumb_bg, 1.0);
        if it.gn > 0 {
            // Group card: one placeholder per member (each member's DWM thumbnail is drawn above it).
            for k in 0..it.gn as usize {
                let mr = sw_member_rect(&it, k);
                fill_rr(mr.left as f32, mr.top as f32, mr.right as f32, mr.bottom as f32, sf(4.0), thumb_bg, 1.0);
            }
        } else if it.th == 0 {
            // Without a thumbnail (minimized): a large icon in the middle.
            let cx = (tl + tx) / 2.0 - big_isz / 2.0;
            let cy = (tt + tb) / 2.0 - big_isz / 2.0;
            sw_draw_item_icon(&it, cx, cy, big_isz);
        }
    }
    sw_end_draw(&rt, ui);
}

fn sw_end_draw(rt: &ID2D1DCRenderTarget, ui: HWND) {
    // The target is shared with the rest of the shell: leave no scale behind.
    unsafe {
        rt.SetTransform(&windows_numerics::Matrix3x2::identity());
        let _ = rt.EndDraw(None, None);
    }
    layer_present(ui, &sw_present_rc(), ov().alpha.get());
}
