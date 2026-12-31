//! Drawing Task View, and the layout and small helpers that Alt+Tab uses too.

use aether_shell_rt::bar::layer_present;
use aether_shell_rt::drawing::{
    BR, MEMDC, RT, TF_GLYPH, TF_GLYPH_SM, TF_S, TF_SC, TF_SS, d2d_bitmap_bgra, ensure_mem, fill_rr, glyph, rf, rgba, set_color, text,
};
use aether_shell_rt::icons::draw_icon_at;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::win::{s, sf};
use crate::features::task_requests::VD_MAX;
use crate::features::wallpaper::desk_picture;
use crate::tasks_logic::{W12FlowParams, W12RectF, w12_flow_layout};
use super::alttab_draw::ov_render_switch;
use super::cards::{OV_ITEM_MAX, ov_app_of};
use super::state::{OV_SWITCH, OV_TV, lists, ov};
use super::taskview::tv_anim_params;
use super::thumbs::{tv_drag_rects, tv_xform_rect};

pub(super) fn ov_rc(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

/// `OffsetRect`.
pub(super) fn ov_rc_off(rc: &mut RECT, dx: i32, dy: i32) {
    rc.left += dx;
    rc.right += dx;
    rc.top += dy;
    rc.bottom += dy;
}

/// `IsRectEmpty`.
pub(super) fn ov_rc_empty(rc: &RECT) -> bool {
    rc.right <= rc.left || rc.bottom <= rc.top
}

/// left/top inclusive, right/bottom exclusive.
pub(super) fn ov_pt_in(rc: &RECT, x: i32, y: i32) -> bool {
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

/// the X button's area (the card's top right corner).
pub(super) fn ov_close_rect(card: &RECT) -> RECT {
    ov_rc(card.right - s(32.0), card.top + s(5.0), card.right - s(6.0), card.top + s(29.0))
}

/// A card's title (u16 with NUL) as a String.
pub(super) fn ov_title(t: &[u16; 128]) -> String {
    let end = t.iter().position(|&c| c == 0).unwrap_or(t.len());
    String::from_utf16_lossy(&t[..end])
}

/// A rounded box with one radius.
pub(super) fn ov_rr(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
    aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad })
}

/// `DrawRoundedRectangle` with the brush `BR` (its color was set with `set_color`).
pub(super) fn ov_outline(rr: &D2D1_ROUNDED_RECT, width: f32) {
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawRoundedRectangle(rr, brush, width, None::<&ID2D1StrokeStyle>) };
    }
}

/// An empty HWND.
pub(super) fn ov_null() -> HWND {
    HWND(std::ptr::null_mut())
}

/// draws the overlay into a DIB and shows it with `layer_present`.
pub(super) fn ov_render() {
    if ov().mode.get() == OV_SWITCH {
        ov_render_switch();
        return;
    }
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
    }
    let light = LIGHT.get();
    let c = *PALETTE.borrow();
    let panel = if light { rgba(243, 243, 243, 0.97) } else { rgba(32, 32, 32, 0.95) };
    let hot = if light { rgba(0, 0, 0, 0.06) } else { rgba(255, 255, 255, 0.08) };
    let mode = ov().mode.get();
    let sel = ov().sel.get();
    let hot_i = ov().hot.get();
    let (cx, cy) = (wf * 0.5, hf * 0.5);
    let (tv_bg_p, tv_strip_dy, _, _, _, _) = if mode == OV_TV {
        tv_anim_params(0)
    } else {
        (1.0, 0.0, 1.0, 0.0, 0.0, 1.0)
    };
    if mode == OV_TV {
        let bg_fill = if ov().bg_thumb.get() != 0 {
            if light { rgba(235, 238, 246, 0.50) } else { rgba(8, 10, 16, 0.54) }
        } else {
            panel
        };
        fill_rr(0.0, 0.0, wf, hf, 0.0, bg_fill, 1.0);
        let cnt = super::desktops::vd_count();
        let nd = if cnt < VD_MAX { cnt + 1 } else { cnt };
        let dk_hot = ov().desk_hot.get();
        let dk_hot_x = ov().desk_hot_x.get();
        let cur = super::desktops::vd_current();
        let strip_sc = 0.96 + 0.04 * tv_bg_p;

        // Snapshot all virtual desktop windows once so each desktop preview card displays
        // real proportional mini-window silhouettes + app icons over its live wallpaper!
        let vd_snap = super::desktops::vd_snapshot(ov_app_of);

        for k in 0..nd.max(0) as usize {
            let raw_r = ov().desks.borrow()[k];
            let r = tv_xform_rect(raw_r, cx, raw_r.top as f32, strip_sc, 0.0, tv_strip_dy);
            let is_new = k as i32 == cnt;
            let is_cur = !is_new && k as i32 == cur;
            let is_hot = k as i32 == dk_hot;
            let fill = if is_hot {
                if light { rgba(255, 255, 255, 0.96) } else { rgba(52, 56, 68, 0.95) }
            } else if is_cur {
                if light { rgba(250, 252, 255, 0.96) } else { rgba(38, 42, 54, 0.96) }
            } else {
                if light { rgba(242, 244, 248, 0.88) } else { rgba(28, 30, 38, 0.90) }
            };
            fill_rr(
                r.left as f32,
                r.top as f32,
                r.right as f32,
                r.bottom as f32,
                sf(11.0),
                fill,
                if is_new { 0.82 } else { 1.0 },
            );

            if !is_new {
                // Live desktop wallpaper portal: clear Overlay::ui alpha inside preview rect so Overlay::bg's
                // live desktop/Wallpaper Engine thumbnail shines crisply at full brightness!
                let pv_l = r.left as f32 + sf(6.0);
                let pv_t = r.top as f32 + sf(6.0);
                let pv_r = r.right as f32 - sf(6.0);
                let pv_b = r.bottom as f32 - sf(30.0);
                let pv_w = (pv_r - pv_l).max(1.0);
                let pv_h = (pv_b - pv_t).max(1.0);
                // The portal shows the desktop on the screen; another one may have a picture of its own.
                let own = !is_cur
                    && desk_picture::card(k, |(w, h, px)| {
                        if let Some(b) = d2d_bitmap_bgra(&rt, *w, *h, px, w * 4) {
                            // SAFETY: a bitmap of this render target, between BeginDraw and EndDraw.
                            unsafe { rt.DrawBitmap(&b, Some(&rf(pv_l, pv_t, pv_r, pv_b)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) };
                        }
                    });
                if own {
                } else if ov().desk_thumbs.borrow()[k] != 0 {
                    unsafe {
                        rt.PushAxisAlignedClip(
                            &rf(pv_l, pv_t, pv_r, pv_b),
                            windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED,
                        );
                        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                        rt.PopAxisAlignedClip();
                    }
                } else {
                    let fallback_bg = if light { rgba(215, 224, 240, 0.92) } else { rgba(20, 24, 34, 0.92) };
                    fill_rr(pv_l, pv_t, pv_r, pv_b, sf(6.0), fallback_bg, 1.0);
                }

                // Draw scaled proportional mini-window previews + real app icons for desktop `k`!
                let mut desk_win_cnt = 0usize;
                let mon_w = (rc.right - rc.left).max(1) as f32;
                let mon_h = (rc.bottom - rc.top).max(1) as f32;
                unsafe {
                    rt.PushAxisAlignedClip(
                        &rf(pv_l, pv_t, pv_r, pv_b),
                        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                }
                for &(wd, _wh, wr, app_i) in vd_snap.iter().rev() {
                    if wd != k as i32 {
                        continue;
                    }
                    desk_win_cnt += 1;
                    if desk_win_cnt > 8 {
                        continue;
                    }
                    let fx0 = ((wr.left - rc.left) as f32 / mon_w).clamp(0.0, 0.92);
                    let fy0 = ((wr.top - rc.top) as f32 / mon_h).clamp(0.0, 0.88);
                    // Not clamp(): it panics when the minimum is above the maximum, which happens for windows at
                    // the right or bottom edge and on a monitor further right or down.
                    let fx1 = ((wr.right - rc.left) as f32 / mon_w).max(fx0 + 0.14).min(1.0);
                    let fy1 = ((wr.bottom - rc.top) as f32 / mon_h).max(fy0 + 0.16).min(1.0);
                    let ml = pv_l + fx0 * pv_w;
                    let mt = pv_t + fy0 * pv_h;
                    let mr = pv_l + fx1 * pv_w;
                    let mb = pv_t + fy1 * pv_h;
                    let win_bg = if light { rgba(248, 250, 255, 0.90) } else { rgba(30, 34, 46, 0.88) };
                    let bar_bg = if light { rgba(226, 232, 244, 0.95) } else { rgba(48, 54, 72, 0.94) };
                    let rim = if light { rgba(0, 0, 0, 0.18) } else { rgba(255, 255, 255, 0.24) };
                    fill_rr(ml, mt, mr, mb, sf(3.0), win_bg, 1.0);
                    fill_rr(ml, mt, mr, (mt + sf(4.5)).min(mb), sf(2.0), bar_bg, 1.0);
                    set_color(rim, 1.0);
                    ov_outline(&ov_rr(ml + 0.5, mt + 0.5, mr - 0.5, mb - 0.5, sf(3.0)), 1.0);
                    if app_i >= 0 {
                        let isz = ((mr - ml).min(mb - mt) * 0.44).clamp(sf(10.0), sf(18.0));
                        if let Some(app) = APPS.borrow_mut().get_mut(app_i as usize) {
                            draw_icon_at(
                                &mut app.icon,
                                (ml + mr - isz) * 0.5,
                                (mt + sf(3.5) + mb - isz) * 0.5,
                                isz,
                                0.96,
                            );
                        }
                    }
                }
                // Mini taskbar hint strip at bottom of desktop preview
                fill_rr(
                    pv_l + pv_w * 0.24,
                    pv_b - sf(4.5),
                    pv_r - pv_w * 0.24,
                    pv_b - sf(1.5),
                    sf(1.5),
                    if light { rgba(255, 255, 255, 0.72) } else { rgba(255, 255, 255, 0.32) },
                    1.0,
                );
                unsafe { rt.PopAxisAlignedClip() };

                // Subtle inner preview frame rim
                let pv_rim = if is_cur { c.accent } else if light { rgba(0, 0, 0, 0.14) } else { rgba(255, 255, 255, 0.16) };
                set_color(pv_rim, if is_cur { 0.85 } else { 1.0 });
                ov_outline(&ov_rr(pv_l + 0.5, pv_t + 0.5, pv_r - 0.5, pv_b - 0.5, sf(5.0)), 1.0);

                // Active desktop glowing accent ring, or live drop-target highlight during window drag.
                let drop_target = ov().drag_on.get() && is_hot && !is_cur;
                if drop_target {
                    fill_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                        c.accent_soft,
                        0.85,
                    );
                    let rr = ov_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                    );
                    set_color(c.accent, 1.0);
                    ov_outline(&rr, sf(2.6));
                    // Floating "Move here" pill centered in the preview area.
                    let pw = sf(96.0).min((pv_r - pv_l - sf(8.0)).max(sf(64.0)));
                    let ph = sf(24.0);
                    let px = (pv_l + pv_r - pw) * 0.5;
                    let py = (pv_t + pv_b - ph) * 0.5;
                    fill_rr(px, py, px + pw, py + ph, ph * 0.5, c.accent, 0.96);
                    text(
                        "Move here",
                        TF_SS.borrow().as_ref(),
                        px,
                        py,
                        px + pw,
                        py + ph,
                        rgba(255, 255, 255, 1.0),
                        1.0,
                    );
                } else if is_cur {
                    let rr = ov_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                    );
                    set_color(c.accent, 1.0);
                    ov_outline(&rr, sf(2.2));
                } else if ov().drag_on.get() {
                    let rr = ov_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                    );
                    set_color(c.accent, 0.45);
                    ov_outline(&rr, sf(1.4));
                } else if is_hot {
                    let rr = ov_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                    );
                    set_color(c.line, 1.0);
                    ov_outline(&rr, sf(1.2));
                }

                if ov().rename_desk.get() == k as i32 {
                    let bx_l = r.left as f32 + sf(8.0);
                    let bx_t = r.bottom as f32 - sf(27.0);
                    let bx_r = r.right as f32 - sf(8.0);
                    let bx_b = r.bottom as f32 - sf(5.0);
                    fill_rr(bx_l, bx_t, bx_r, bx_b, sf(5.0), if light { rgba(255, 255, 255, 0.96) } else { rgba(20, 24, 38, 0.96) }, 1.0);
                    let rrb = ov_rr(bx_l + 0.5, bx_t + 0.5, bx_r - 0.5, bx_b - 0.5, sf(5.0));
                    set_color(c.accent, 1.0);
                    ov_outline(&rrb, sf(1.5));
                    let edit_txt = format!("{}|", lists().rename_text.borrow());
                    aether_core::ime::here(bx_l + sf(6.0) + aether_shell_rt::drawing::measure_text(&edit_txt, TF_S.borrow().as_ref()), bx_t, bx_b);
                    text(
                        crate::lang::keep(&edit_txt),
                        TF_S.borrow().as_ref(),
                        bx_l + sf(6.0),
                        bx_t,
                        bx_r - sf(6.0),
                        bx_b,
                        c.text,
                        1.0,
                    );
                } else {
                    let base_name = super::desktops::vd_name(k as i32);
                    let label = if desk_win_cnt > 0 {
                        format!("{base_name} \u{00B7} {desk_win_cnt}")
                    } else {
                        base_name
                    };
                    let tf_label = if is_cur { TF_SS.borrow() } else { TF_SC.borrow() };
                    text(
                        &label,
                        tf_label.as_ref(),
                        r.left as f32 + sf(10.0),
                        r.bottom as f32 - sf(28.0),
                        r.right as f32 - if is_hot && cnt > 1 { sf(28.0) } else { sf(10.0) },
                        r.bottom as f32 - sf(4.0),
                        if is_cur { c.accent } else { c.text },
                        1.0,
                    );
                }
                if is_hot && cnt > 1 {
                    let xb_l = r.right as f32 - sf(25.0);
                    let xb_t = r.bottom as f32 - sf(25.0);
                    if dk_hot_x {
                        fill_rr(xb_l, xb_t, xb_l + sf(20.0), xb_t + sf(20.0), sf(6.0), rgba(196, 43, 28, 0.92), 1.0);
                    }
                    glyph(
                        0xE711,
                        TF_GLYPH_SM.borrow().as_ref(),
                        xb_l + sf(10.0),
                        xb_t + sf(10.0),
                        sf(9.0),
                        if dk_hot_x { rgba(255, 255, 255, 1.0) } else { c.sub },
                        1.0,
                    );
                }
            } else {
                let drop_new = ov().drag_on.get() && is_hot;
                if drop_new {
                    fill_rr(
                        r.left as f32 + 1.0,
                        r.top as f32 + 1.0,
                        r.right as f32 - 1.0,
                        r.bottom as f32 - 1.0,
                        sf(11.0),
                        c.accent_soft,
                        0.90,
                    );
                }
                let rr = ov_rr(
                    r.left as f32 + 1.0,
                    r.top as f32 + 1.0,
                    r.right as f32 - 1.0,
                    r.bottom as f32 - 1.0,
                    sf(11.0),
                );
                set_color(
                    if is_hot || ov().drag_on.get() { c.accent } else { c.line },
                    if drop_new { 1.0 } else if ov().drag_on.get() { 0.55 } else { 0.8 },
                );
                ov_outline(&rr, if drop_new { sf(2.6) } else { sf(1.2) });
                glyph(
                    0xE710,
                    TF_GLYPH.borrow().as_ref(),
                    (r.left + r.right) as f32 / 2.0,
                    (r.top + r.bottom) as f32 / 2.0 - sf(12.0),
                    sf(18.0),
                    if is_hot { c.accent } else { c.text },
                    1.0,
                );
                let tf_new = if drop_new { TF_SS.borrow() } else { TF_SC.borrow() };
                text(
                    if drop_new { "Move to New desktop" } else { "New desktop" },
                    tf_new.as_ref(),
                    r.left as f32 + sf(4.0),
                    r.bottom as f32 - sf(30.0),
                    r.right as f32 - sf(4.0),
                    r.bottom as f32 - sf(6.0),
                    if drop_new { c.accent } else { c.text },
                    1.0,
                );
            }
        }
        if lists().items.borrow().is_empty() {
            let col = if light { c.text } else { rgba(255, 255, 255, 0.9) };
            text(
                "No windows on this desktop",
                TF_SC.borrow().as_ref(),
                0.0,
                hf / 2.0 - sf(20.0) + (1.0 - tv_bg_p) * sf(12.0),
                wf,
                hf / 2.0 + sf(20.0) + (1.0 - tv_bg_p) * sf(12.0),
                col,
                tv_bg_p,
            );
        }
    } else {
        fill_rr(0.5, 0.5, wf - 0.5, hf - 0.5, sf(14.0), panel, 1.0);
        let rr = ov_rr(0.5, 0.5, wf - 0.5, hf - 0.5, sf(14.0));
        set_color(c.line, 1.0);
        ov_outline(&rr, 1.0);
    }
    let tv_drag_on = mode == OV_TV && ov().drag_on.get();
    let tv_drag_idx = ov().drag_item.get();
    let items_n = lists().items.borrow().len();
    for i in 0..items_n {
        let it = lists().items.borrow()[i];
        let (cr, trc, af) = if mode == OV_TV {
            let (_, _, sc, dy, dx, a) = tv_anim_params(i);
            (
                tv_xform_rect(it.card, cx, cy, sc, dx, dy),
                tv_xform_rect(it.thumb, cx, cy, sc, dx, dy),
                a,
            )
        } else {
            (it.card, it.thumb, 1.0)
        };
        if af <= 0.01 {
            continue;
        }
        // When this card is actively lifted and dragged, render a subtle ghost placeholder in its
        // original grid slot so the user clearly sees where it came from.
        if tv_drag_on && i as i32 == tv_drag_idx {
            fill_rr(cr.left as f32, cr.top as f32, cr.right as f32, cr.bottom as f32, sf(10.0), panel, 0.24 * af);
            let rr = ov_rr(
                cr.left as f32 + 1.0,
                cr.top as f32 + 1.0,
                cr.right as f32 - 1.0,
                cr.bottom as f32 - 1.0,
                sf(10.0),
            );
            set_color(c.accent, 0.48 * af);
            ov_outline(&rr, sf(1.5));
            continue;
        }
        let is_sel = i as i32 == sel && !tv_drag_on;
        let hv = i as i32 == hot_i && !tv_drag_on;
        // Alt+Tab: the selection is a light fill + a neutral ring; Task View uses the accent.
        let sw = mode == OV_SWITCH;
        if mode == OV_TV {
            let mul = (if is_sel || hv { 1.0 } else { 0.92 }) * af;
            fill_rr(cr.left as f32, cr.top as f32, cr.right as f32, cr.bottom as f32, sf(10.0), panel, mul);
        }
        if is_sel || hv {
            let fill = if is_sel && !sw { c.accent_soft } else { hot };
            fill_rr(cr.left as f32, cr.top as f32, cr.right as f32, cr.bottom as f32, sf(10.0), fill, af);
        }
        if is_sel {
            let inset = if sw { sf(1.5) } else { 1.0 };
            let rr = ov_rr(
                cr.left as f32 + inset,
                cr.top as f32 + inset,
                cr.right as f32 - inset,
                cr.bottom as f32 - inset,
                sf(10.0),
            );
            let col = if sw {
                if light { rgba(0, 0, 0, 0.85) } else { rgba(255, 255, 255, 0.92) }
            } else {
                c.accent
            };
            set_color(col, af);
            ov_outline(&rr, if sw { sf(3.0) } else { sf(2.0) });
        }
        let mut tx = cr.left as f32 + sf(10.0);
        if it.app >= 0 {
            if let Some(app) = APPS.borrow_mut().get_mut(it.app as usize) {
                draw_icon_at(&mut app.icon, tx, cr.top as f32 + sf(9.0), sf(16.0), af);
            }
            tx += sf(22.0);
        }
        let tr = if mode == OV_TV && hv { cr.right as f32 - sf(34.0) } else { cr.right as f32 - sf(10.0) };
        let title = ov_title(&it.title);
        text(
            &title,
            TF_S.borrow().as_ref(),
            tx,
            cr.top as f32 + sf(4.0),
            tr,
            cr.top as f32 + sf(30.0),
            c.text,
            af,
        );
        if mode == OV_TV && hv {
            let x = ov_close_rect(&cr);
            let hx = ov().hot_x.get();
            if hx {
                fill_rr(x.left as f32, x.top as f32, x.right as f32, x.bottom as f32, sf(5.0), rgba(196, 43, 28, 1.0), af);
            }
            let gc = if hx { rgba(255, 255, 255, 1.0) } else { c.text };
            glyph(
                0xE711,
                TF_GLYPH_SM.borrow().as_ref(),
                (x.left + x.right) as f32 / 2.0,
                (x.top + x.bottom) as f32 / 2.0,
                sf(10.0),
                gc,
                af,
            );
        }
        // Minimized or without a thumbnail: a large icon.
        if it.th == 0 {
            let t = trc;
            fill_rr(t.left as f32, t.top as f32, t.right as f32, t.bottom as f32, sf(6.0), hot, af);
            let sz = sf(48.0);
            if it.app >= 0 {
                if let Some(app) = APPS.borrow_mut().get_mut(it.app as usize) {
                    draw_icon_at(
                        &mut app.icon,
                        ((t.left + t.right) as f32 - sz) / 2.0,
                        ((t.top + t.bottom) as f32 - sz) / 2.0,
                        sz,
                        af,
                    );
                }
            }
        }
    }
    // Live floating drag card following the pointer 1:1 (paired with its live DWM thumbnail on Overlay::th).
    if tv_drag_on && tv_drag_idx >= 0 && (tv_drag_idx as usize) < items_n {
        let it = lists().items.borrow()[tv_drag_idx as usize];
        let (fc, ft) = tv_drag_rects(&it, ov().drag_at.get());
        // Soft elevated drop shadow
        for (pad, a) in [(sf(10.0), 0.14), (sf(5.0), 0.22)] {
            fill_rr(
                fc.left as f32 - pad,
                fc.top as f32 - pad * 0.5 + sf(4.0),
                fc.right as f32 + pad,
                fc.bottom as f32 + pad + sf(4.0),
                sf(14.0),
                rgba(0, 0, 0, a),
                1.0,
            );
        }
        fill_rr(fc.left as f32, fc.top as f32, fc.right as f32, fc.bottom as f32, sf(11.0), panel, 0.96);
        let rr = ov_rr(
            fc.left as f32 + 1.0,
            fc.top as f32 + 1.0,
            fc.right as f32 - 1.0,
            fc.bottom as f32 - 1.0,
            sf(11.0),
        );
        set_color(c.accent, 0.95);
        ov_outline(&rr, sf(2.0));

        let mut tx = fc.left as f32 + sf(8.0);
        if it.app >= 0 {
            if let Some(app) = APPS.borrow_mut().get_mut(it.app as usize) {
                draw_icon_at(&mut app.icon, tx, fc.top as f32 + sf(6.0), sf(14.0), 1.0);
            }
            tx += sf(20.0);
        }
        let title = ov_title(&it.title);
        text(
            &title,
            TF_S.borrow().as_ref(),
            tx,
            fc.top as f32 + sf(2.0),
            fc.right as f32 - sf(8.0),
            fc.top as f32 + sf(24.0),
            c.text,
            1.0,
        );
        if it.th == 0 {
            fill_rr(ft.left as f32, ft.top as f32, ft.right as f32, ft.bottom as f32, sf(6.0), hot, 1.0);
            let sz = sf(34.0);
            if it.app >= 0 {
                if let Some(app) = APPS.borrow_mut().get_mut(it.app as usize) {
                    draw_icon_at(
                        &mut app.icon,
                        ((ft.left + ft.right) as f32 - sz) * 0.5,
                        ((ft.top + ft.bottom) as f32 - sz) * 0.5,
                        sz,
                        1.0,
                    );
                }
            }
        }
    }
    let _ = unsafe { rt.EndDraw(None, None) };
    let ui_alpha = if mode == OV_TV {
        (tv_bg_p * 255.0).round().clamp(0.0, 255.0) as u8
    } else {
        255
    };
    layer_present(ui, &rc, ui_alpha);
}

/// arranges the cards in centered rows; the thumbnails get smaller until everything fits. Coordinates from (0,0).
/// Gives (outW, outH).
pub(super) fn ov_layout(max_w: f32, max_h: f32, th0: f32) -> (f32, f32) {
    let mut items = lists().items.borrow_mut();
    let n = items.len().min(OV_ITEM_MAX);
    let mut asp = [0f32; OV_ITEM_MAX];
    for (i, it) in items.iter().take(n).enumerate() {
        asp[i] = it.asp;
    }
    let p = W12FlowParams {
        max_w,
        max_h,
        th0,
        header: sf(34.0),
        pad: sf(6.0),
        gap: sf(14.0),
        min_th: sf(56.0),
        shrink: 0.88,
    };
    let mut card = [W12RectF::default(); OV_ITEM_MAX];
    let mut thumb = [W12RectF::default(); OV_ITEM_MAX];
    let (mut out_w, mut out_h) = (0f32, 0f32);
    w12_flow_layout(
        &asp[..n],
        n as i32,
        &p,
        &mut card[..n],
        &mut thumb[..n],
        &mut out_w,
        &mut out_h,
    );
    for (i, it) in items.iter_mut().take(n).enumerate() {
        let c = card[i];
        let t = thumb[i];
        it.card = ov_rc(c.l as i32, c.t as i32, c.r as i32, c.b as i32);
        it.thumb = ov_rc(t.l as i32, t.t as i32, t.r as i32, t.b as i32);
    }
    (out_w, out_h)
}

/// moves all cards and thumbnails.
pub(super) fn ov_offset(dx: i32, dy: i32) {
    for it in lists().items.borrow_mut().iter_mut() {
        ov_rc_off(&mut it.card, dx, dy);
        ov_rc_off(&mut it.thumb, dx, dy);
    }
}

/// The window of card `i` (null when there is none).
pub(super) fn ov_item_h(i: i32) -> HWND {
    if i < 0 {
        return ov_null();
    }
    let items = lists().items.borrow();
    match items.get(i as usize) {
        Some(it) => it.h,
        None => ov_null(),
    }
}
