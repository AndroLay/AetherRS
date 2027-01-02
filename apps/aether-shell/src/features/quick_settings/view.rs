//! Draws the first page: header, tiles, sliders, and the row with the sound output.

use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::battery::draw_battery;
use aether_shell_rt::drawing::{
    BR, RT, TF_GLYPH_MD, TF_GLYPH_SM, TF_S, TF_SS, TF_SSC, TF_T2, TF_XS, TF_XSC, fill_rr, glyph, measure_text, rf, rgba,
    set_color, stroke_rr, text, text_wrap,
};
use aether_shell_rt::network::SSID;
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::volume::{MUTE, VOL, vol_glyph};
use aether_shell_rt::win::{s, sf};
use crate::features::panel_area::{pan_down, pan_hit, pan_hover};
use crate::features::panel_area::ids::{
    PAN_HOV, PAN_ID_BRI_ICON, PAN_ID_BRI_TRACK, PAN_ID_QS_AUDIO, PAN_ID_QS_EDIT, PAN_ID_QS_RESET, PAN_ID_QS_SET,
    PAN_ID_QS_TILE, PAN_ID_VOL_MUTE, PAN_ID_VOL_TRACK, QS_ON_INK,
};
use super::{bluetooth, pages, with};
use super::layout::*;
use super::tiles::*;

/// One slider: icon (can be clicked when `icon_id` >= 0), label, track and percentage.
#[allow(clippy::too_many_arguments)]
fn qs_slider(
    cw: i32,
    t: i32,
    b: i32,
    glyph_ch: u16,
    icon_id: i32,
    label: &str,
    val: i32,
    dim: bool,
    track_id: i32,
) {
    let c = *PALETTE.borrow();
    let pad = sd(QS_PAD);
    let cy = (t + b) as f32 * 0.5;
    let (tf, bf) = (t as f32, b as f32);
    if icon_id >= 0 {
        pan_hover((pad - sd(4)) as f32, tf, (pad + sd(26)) as f32, bf, sf(10.0), icon_id);
    }
    glyph(
        glyph_ch,
        TF_GLYPH_MD.borrow().as_ref(),
        (pad + sd(11)) as f32,
        cy,
        sd(12) as f32,
        if dim { c.sub2 } else { c.glyph },
        1.0,
    );
    text(
        label,
        TF_S.borrow().as_ref(),
        (pad + sd(34)) as f32,
        tf,
        (pad + sd(112)) as f32,
        bf,
        c.text,
        1.0,
    );
    let (trk_li, trk_ri) = qs_slider_cols(s(96.0), cw);
    let trk_l = trk_li as f32;
    let trk_r = trk_ri as f32;
    with(|s| s.track = (trk_l, trk_r));
    pan_hit(trk_l - sf(10.0), tf, trk_r + sf(10.0), bf, track_id);
    let press = pan_down() == track_id;
    let hot = press || PAN_HOV.get() == track_id;
    let bh = sf(4.0);
    let frac = if val < 0 {
        0.0
    } else if val > 100 {
        1.0
    } else {
        val as f32 / 100.0
    };
    let kx = (trk_l + frac * (trk_r - trk_l)).round();
    let fill = if dim { c.sub2 } else { c.accent };
    fill_rr(trk_l, cy - bh * 0.5, trk_r, cy + bh * 0.5, bh * 0.5, c.track, 1.0);
    if kx - trk_l > bh {
        fill_rr(trk_l, cy - bh * 0.5, kx, cy + bh * 0.5, bh * 0.5, fill, 1.0);
    }
    // A handle like in Windows 11: a solid neutral disc with a thin edge and a soft shadow; the dot inside grows
    // under the pointer.
    let ko = sf(10.0);
    let ki = if press {
        sf(4.5)
    } else if hot {
        sf(6.5)
    } else {
        sf(5.5)
    };
    let disc = if LIGHT.get() {
        rgba(255, 255, 255, 1.0)
    } else {
        rgba(66, 72, 110, 1.0)
    };
    fill_rr(kx - ko, cy - ko + sf(1.0), kx + ko, cy + ko + sf(1.0), ko, c.shadow, 0.6);
    fill_rr(kx - ko, cy - ko, kx + ko, cy + ko, ko, disc, 1.0);
    let ring = D2D1_ELLIPSE {
        point: Vector2 { X: kx, Y: cy },
        radiusX: ko - 0.5,
        radiusY: ko - 0.5,
    };
    set_color(c.line, 1.0);
    {
        let rt_g = RT.borrow();
        let br_g = BR.borrow();
        if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
            let brush: &ID2D1Brush = br;
            unsafe { rt.DrawEllipse(&ring, brush, 1.0, None::<&ID2D1StrokeStyle>) };
        }
    }
    fill_rr(kx - ki, cy - ki, kx + ki, cy + ki, ki, fill, 1.0);
    let pct = if val < 0 {
        "--".to_string()
    } else {
        format!("{}%", val)
    };
    text(
        &pct,
        TF_SSC.borrow().as_ref(),
        (cw - pad - sd(38)) as f32,
        tf,
        (cw - pad) as f32,
        bf,
        if press { c.text } else { c.sub },
        1.0,
    );
}

/// Bottom row: ~72% Audio output selector pill on left + compact Mute toggle switch pill on right.
fn qs_audio_row(cw: i32, t: i32, b: i32) {
    let c = *PALETTE.borrow();
    let l = sd(QS_PAD) as f32;
    let total_r = (cw - sd(QS_PAD)) as f32;
    let gap = sf(8.0);
    let mute_w = sf(102.0);
    let aud_r = total_r - mute_w - gap;
    let cy = (t + b) as f32 * 0.5;
    let (tf, bf) = (t as f32, b as f32);

    // Left: Audio output pill
    fill_rr(l, tf, aud_r, bf, sf(12.0), c.chip, 1.0);
    stroke_rr(l, tf, aud_r, bf, sf(12.0), c.sep, 0.9, sf(1.0));
    pan_hover(l, tf, aud_r, bf, sf(12.0), PAN_ID_QS_AUDIO);
    glyph(0xE7F5, TF_GLYPH_MD.borrow().as_ref(), l + sf(20.0), cy, sf(9.5), c.glyph, 1.0);
    text(
        "Audio output",
        TF_XS.borrow().as_ref(),
        l + sf(38.0),
        tf + sf(4.0),
        aud_r - sf(24.0),
        cy,
        c.sub,
        1.0,
    );
    let out = with(|s| s.out.clone());
    let shown: &str = if out.is_empty() {
        "No output device"
    } else {
        &out
    };
    text(
        shown,
        TF_S.borrow().as_ref(),
        l + sf(38.0),
        cy,
        aud_r - sf(24.0),
        bf - sf(4.0),
        c.text,
        1.0,
    );
    glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), aud_r - sf(14.0), cy, sf(7.5), c.sub, 1.0);

    // Right: Compact Mute toggle switch pill (matching conoth bagian quick settings.jpeg)
    let ml = aud_r + gap;
    let muted = MUTE.get();
    fill_rr(ml, tf, total_r, bf, sf(12.0), if muted { c.accent_soft } else { c.chip }, 1.0);
    stroke_rr(ml, tf, total_r, bf, sf(12.0), if muted { c.accent } else { c.sep }, 0.9, sf(1.0));
    pan_hover(ml, tf, total_r, bf, sf(12.0), PAN_ID_VOL_MUTE);
    text("Mute", TF_XS.borrow().as_ref(), ml + sf(10.0), tf, ml + sf(52.0), bf, if muted { c.accent } else { c.text }, 1.0);
    // Pill toggle switch track + circular knob
    let sw_w = sf(34.0);
    let sw_h = sf(18.0);
    let sw_r = total_r - sf(10.0);
    let sw_l = sw_r - sw_w;
    let sw_t = cy - sw_h * 0.5;
    let sw_b = cy + sw_h * 0.5;
    fill_rr(sw_l, sw_t, sw_r, sw_b, sw_h * 0.5, if muted { c.accent } else { c.track }, 1.0);
    let knob_r = sf(6.5);
    let kx = if muted { sw_r - sf(9.0) } else { sw_l + sf(9.0) };
    fill_rr(kx - knob_r, cy - knob_r, kx + knob_r, cy + knob_r, knob_r, if muted { QS_ON_INK } else { c.text }, 0.95);
}

/// One tile: icon at the top center, label below. The click box is only the part visible in the viewport `[vt, vb]`.
/// Only tiles that are on use the accent.
fn qs_tile(i: usize, x0: f32, y0: f32, x1: f32, y1: f32, vt: f32, vb: f32) {
    let d = &G_QS_TILES[i];
    let c = *PALETTE.borrow();
    let id = PAN_ID_QS_TILE + i as i32;
    let editing = with(|s| s.editing);
    let hidden = editing && qs_is_hidden(i);
    let on = if editing { !hidden } else { qs_on(d) };
    let rad = sf(12.0);
    let ct = if y0 < vt { vt } else { y0 };
    let cb = if y1 > vb { vb } else { y1 };
    if cb > ct {
        pan_hit(x0, ct, x1, cb, id);
    }
    let bg_alpha = if hidden { 0.42 } else { 1.0 };
    let fg_alpha = if hidden { 0.50 } else { 1.0 };
    let bg_col = if editing {
        c.chip
    } else if on {
        c.accent
    } else {
        c.chip
    };
    fill_rr(x0, y0, x1, y1, rad, bg_col, bg_alpha);
    if editing && !hidden {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, c.accent, 0.85, sf(1.3));
    } else if editing {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, c.sep, 0.65, sf(1.0));
    } else if !on {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, c.sep, 0.85, sf(1.0));
    }
    if pan_down() == id {
        fill_rr(x0, y0, x1, y1, rad, c.press, 1.0);
    } else if PAN_HOV.get() == id {
        fill_rr(x0, y0, x1, y1, rad, c.hover, 1.0);
    }
    // 6-dot drag grip on top-left for Pinned tiles in Edit Mode (matching conoth bagian quick settings.jpeg)
    if editing && !hidden {
        for r_dot in 0..3 {
            for c_dot in 0..2 {
                let dx = x0 + sf(7.0) + c_dot as f32 * sf(3.5);
                let dy = y0 + sf(7.0) + r_dot as f32 * sf(3.5);
                fill_rr(dx, dy, dx + sf(1.8), dy + sf(1.8), sf(0.9), c.sub2, 0.85);
            }
        }
    }
    let ink = if !editing && on { QS_ON_INK } else { c.text };
    let mid = (x0 + x1) * 0.5;
    if d.glyph != 0 {
        let gc = if !editing && on { QS_ON_INK } else { c.glyph };
        glyph(d.glyph, TF_GLYPH_MD.borrow().as_ref(), mid, y0 + sf(20.0), sf(9.5), gc, fg_alpha);
    } else {
        // Energy saver: a battery icon on a background in the theme's color.
        let bg = if !editing && on {
            c.accent
        } else if LIGHT.get() {
            rgba(251, 250, 254, 1.0)
        } else {
            rgba(30, 35, 66, 1.0)
        };
        let gc = if !editing && on { QS_ON_INK } else { c.glyph };
        draw_battery(mid, y0 + sf(20.0), sf(19.0), gc, bg);
    }
    let dyn_lbl;
    let lbl = if d.st == QST_BT {
        dyn_lbl = bluetooth::tile_label(on);
        dyn_lbl.as_str()
    } else {
        d.label
    };
    let avail_w = (x1 - x0) - sf(6.0);
    let tf_lbl = TF_XSC.borrow();
    if measure_text(&crate::lang::tr(lbl), tf_lbl.as_ref()) > avail_w {
        text_wrap(
            lbl,
            tf_lbl.as_ref(),
            x0 + sf(3.0),
            y1 - sf(27.0),
            x1 - sf(3.0),
            y1 - sf(2.0),
            ink,
            fg_alpha,
        );
    } else {
        text(
            lbl,
            tf_lbl.as_ref(),
            x0 + sf(3.0),
            y1 - sf(25.0),
            x1 - sf(3.0),
            y1 - sf(7.0),
            ink,
            fg_alpha,
        );
    }
    if editing {
        let br = sf(8.0);
        let bx = x1 - sf(12.0);
        let by = y0 + sf(12.0);
        fill_rr(
            bx - br,
            by - br,
            bx + br,
            by + br,
            br,
            if hidden { c.line } else { c.accent },
            if hidden { 0.8 } else { 1.0 },
        );
        glyph(
            if hidden { 0xE710 } else { 0xE73E },
            TF_GLYPH_SM.borrow().as_ref(),
            bx,
            by,
            sf(5.5),
            if hidden { c.text } else { QS_ON_INK },
            1.0,
        );
    }
}

/// Wide single-piece hero pill for Wi-Fi or Bluetooth (Part F1: NO `|` divider and NO `>` chevron).
/// Single click toggles ON/OFF; ~350ms hold or right-click opens its in-place sub-page.
fn qs_hero_pill(i: usize, x0: f32, y0: f32, x1: f32, y1: f32, vt: f32, vb: f32) {
    let d = &G_QS_TILES[i];
    let c = *PALETTE.borrow();
    let id = PAN_ID_QS_TILE + i as i32;
    let on = qs_on(d);
    let rad = sf(14.0);
    let ct = if y0 < vt { vt } else { y0 };
    let cb = if y1 > vb { vb } else { y1 };
    if cb > ct {
        pan_hit(x0, ct, x1, cb, id);
    }
    fill_rr(x0, y0, x1, y1, rad, if on { c.accent } else { c.chip }, 1.0);
    if !on {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, c.sep, 0.9, sf(1.0));
    } else {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, rgba(255, 255, 255, 0.22), 1.0, sf(1.0));
    }
    if pan_down() == id {
        fill_rr(x0, y0, x1, y1, rad, c.press, 1.0);
    } else if PAN_HOV.get() == id {
        fill_rr(x0, y0, x1, y1, rad, c.hover, 1.0);
    }
    let ink = if on { QS_ON_INK } else { c.text };
    let sub_ink = if on { rgba(255, 255, 255, 0.80) } else { c.sub };
    let gc = if on { QS_ON_INK } else { c.glyph };
    let cy = (y0 + y1) * 0.5;
    glyph(d.glyph, TF_GLYPH_MD.borrow().as_ref(), x0 + sf(22.0), cy, sf(10.5), gc, 1.0);
    let sub = if d.st == QST_WIFI {
        if on {
            let ssid = SSID.borrow().clone();
            if ssid.is_empty() { "Available".to_string() } else { ssid }
        } else {
            "Off".to_string()
        }
    } else if d.st == QST_BT {
        if on {
            let lbl = bluetooth::tile_label(true);
            if lbl.eq_ignore_ascii_case("Bluetooth") { "On".to_string() } else { lbl }
        } else {
            "Off".to_string()
        }
    } else {
        String::new()
    };
    text(d.label, TF_SS.borrow().as_ref(), x0 + sf(42.0), y0 + sf(9.0), x1 - sf(10.0), cy + sf(1.0), ink, 1.0);
    text(&sub, TF_XS.borrow().as_ref(), x0 + sf(42.0), cy + sf(1.0), x1 - sf(10.0), y1 - sf(8.0), sub_ink, 1.0);
}

/// The grid of tiles: 2 wide hero pills (Wi-Fi & Bluetooth) + 4-column scrollable grid;
/// in Edit Mode, split clearly into "Pinned on Top" and "Scrollable Drawer (Hidden / Scroll to View)".
fn qs_tiles(cw: i32, vp_t: i32, vp_b: i32) {
    let pad = sd(QS_PAD);
    let gap = sd(QS_TGAP);
    let th = sd(QS_TILEH);
    let tw = (cw - 2 * pad - (QS_TCOLS - 1) * gap) / QS_TCOLS;
    let scroll = with(|s| s.tiles.at);
    let pal = *PALETTE.borrow();

    if with(|s| s.editing) {
        let pinned: Vec<usize> = (0..QS_NTILE).filter(|&i| !qs_is_hidden(i)).collect();
        let hidden: Vec<usize> = (0..QS_NTILE).filter(|&i| qs_is_hidden(i)).collect();
        let mut cy = vp_t as f32 - scroll;

        // Section 1: Pinned on Top
        text("Pinned on Top", TF_SS.borrow().as_ref(), pad as f32, cy, (cw - pad) as f32, cy + sf(20.0), pal.sub, 1.0);
        cy += sf(24.0);
        for (slot, i) in pinned.iter().copied().enumerate() {
            let r = slot as i32 / QS_TCOLS;
            let c = slot as i32 % QS_TCOLS;
            let x0 = (pad + c * (tw + gap)) as f32;
            let y0 = cy + (r * (th + gap)) as f32;
            qs_tile(i, x0, y0, x0 + tw as f32, y0 + th as f32, vp_t as f32, vp_b as f32);
        }
        let p_rows = ((pinned.len() as i32 + QS_TCOLS - 1) / QS_TCOLS).max(1);
        cy += (p_rows * th + (p_rows - 1).max(0) * gap) as f32 + sf(12.0);
        fill_rr(pad as f32, cy, (cw - pad) as f32, cy + sf(1.0), 0.0, pal.sep, 0.85);
        cy += sf(8.0);

        // Section 2: Scrollable Drawer (Hidden / Scroll to View)
        text(
            "Scrollable Drawer (Hidden / Scroll to View)",
            TF_SS.borrow().as_ref(),
            pad as f32,
            cy,
            (cw - pad) as f32,
            cy + sf(20.0),
            pal.sub,
            1.0,
        );
        cy += sf(24.0);
        if hidden.is_empty() {
            text(
                "Click any pinned tile above to move it here.",
                TF_XS.borrow().as_ref(),
                pad as f32,
                cy,
                (cw - pad) as f32,
                cy + sf(24.0),
                pal.sub2,
                1.0,
            );
        } else {
            for (slot, i) in hidden.iter().copied().enumerate() {
                let r = slot as i32 / QS_TCOLS;
                let c = slot as i32 % QS_TCOLS;
                let x0 = (pad + c * (tw + gap)) as f32;
                let y0 = cy + (r * (th + gap)) as f32;
                qs_tile(i, x0, y0, x0 + tw as f32, y0 + th as f32, vp_t as f32, vp_b as f32);
            }
        }
        return;
    }

    let items = qs_visible_tiles();
    let has_hero = items.contains(&0) && items.contains(&1);
    if has_hero {
        let hero_w = (cw - 2 * pad - gap) as f32 * 0.5;
        let hy0 = vp_t as f32 - scroll;
        qs_hero_pill(0, pad as f32, hy0, pad as f32 + hero_w, hy0 + th as f32, vp_t as f32, vp_b as f32);
        qs_hero_pill(1, pad as f32 + hero_w + gap as f32, hy0, (cw - pad) as f32, hy0 + th as f32, vp_t as f32, vp_b as f32);
        let rest_y0 = vp_t + th + gap;
        for (slot, i) in items.into_iter().filter(|&idx| idx != 0 && idx != 1).enumerate() {
            let r = slot as i32 / QS_TCOLS;
            let c = slot as i32 % QS_TCOLS;
            let x0 = (pad + c * (tw + gap)) as f32;
            let y0 = (rest_y0 + r * (th + gap)) as f32 - scroll;
            qs_tile(i, x0, y0, x0 + tw as f32, y0 + th as f32, vp_t as f32, vp_b as f32);
        }
        return;
    }
    for (slot, i) in items.into_iter().enumerate() {
        let r = slot as i32 / QS_TCOLS;
        let c = slot as i32 % QS_TCOLS;
        let x0 = (pad + c * (tw + gap)) as f32;
        let y0 = (vp_t + r * (th + gap)) as f32 - scroll;
        qs_tile(i, x0, y0, x0 + tw as f32, y0 + th as f32, vp_t as f32, vp_b as f32);
    }
}

/// Scroll indicator: only when the content is taller than the viewport.
fn qs_scroll_bar(w: f32, vp_t: i32, vp_b: i32) {
    let m = qs_max_scroll();
    if m <= 0 {
        return;
    }
    let c = *PALETTE.borrow();
    let vh = (vp_b - vp_t) as f32;
    let total = qs_content_h() as f32;
    let mut th = vh * vh / total;
    if th < sf(28.0) {
        th = sf(28.0);
    }
    let ty = vp_t as f32 + (vh - th) * with(|s| s.tiles.at) / m as f32;
    let x0 = w - sf(9.0);
    let x1 = w - sf(6.0);
    fill_rr(x0, ty, x1, ty + th, (x1 - x0) * 0.5, c.sub2, 0.8);
}

/// The title "Quick Settings" and the edit / settings icons.
fn qs_header(cw: i32, t: i32, b: i32) {
    let c = *PALETTE.borrow();
    let l = sd(QS_PAD) as f32;
    let r = (cw - sd(QS_PAD)) as f32;
    if with(|s| s.editing) {
        text(
            "Edit Quick Settings",
            TF_T2.borrow().as_ref(),
            l,
            t as f32,
            r - sf(132.0),
            b as f32,
            c.text,
            1.0,
        );
        let (rx0, rx1) = (r - sf(126.0), r - sf(66.0));
        fill_rr(rx0, t as f32 + sf(3.0), rx1, b as f32 - sf(3.0), sf(10.0), c.chip, 1.0);
        pan_hover(rx0, t as f32 + sf(3.0), rx1, b as f32 - sf(3.0), sf(10.0), PAN_ID_QS_RESET);
        text("Reset", TF_SSC.borrow().as_ref(), rx0, t as f32, rx1, b as f32, c.text, 1.0);
        let (dx0, dx1) = (r - sf(60.0), r);
        fill_rr(dx0, t as f32 + sf(3.0), dx1, b as f32 - sf(3.0), sf(10.0), c.accent, 1.0);
        pan_hover(dx0, t as f32 + sf(3.0), dx1, b as f32 - sf(3.0), sf(10.0), PAN_ID_QS_EDIT);
        text("Done", TF_SSC.borrow().as_ref(), dx0, t as f32, dx1, b as f32, QS_ON_INK, 1.0);
        return;
    }
    text(
        "Quick Settings",
        TF_T2.borrow().as_ref(),
        l,
        t as f32,
        r - sf(74.0),
        b as f32,
        c.text,
        1.0,
    );
    pan_hover(r - sf(66.0), t as f32, r - sf(34.0), b as f32, sf(10.0), PAN_ID_QS_EDIT);
    glyph(
        0xE70F,
        TF_GLYPH_MD.borrow().as_ref(),
        r - sf(50.0),
        (t + b) as f32 * 0.5,
        sf(9.5),
        c.glyph,
        1.0,
    );
    pan_hover(r - sf(32.0), t as f32, r, b as f32, sf(10.0), PAN_ID_QS_SET);
    glyph(
        0xE713,
        TF_GLYPH_MD.borrow().as_ref(),
        r - sf(16.0),
        (t + b) as f32 * 0.5,
        sf(10.0),
        c.glyph,
        1.0,
    );
}

/// Clips drawing to `clip`.
fn qs_clip_push(clip: D2D_RECT_F) {
    let rt_g = RT.borrow();
    if let Some(rt) = rt_g.as_ref() {
        unsafe { rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }
}

fn qs_clip_pop() {
    let rt_g = RT.borrow();
    if let Some(rt) = rt_g.as_ref() {
        unsafe { rt.PopAxisAlignedClip() };
    }
}

/// Draws all of Quick Settings. Called from features/panel/contents.rs.
pub fn draw(w: f32, h: f32) {
    if pages::is_open() {
        pages::draw(w, h);
        return;
    }
    let cw = (w + 0.5) as i32;
    let c = *PALETTE.borrow();
    let pad = sd(QS_PAD);
    let vp_t = qs_vp_top();
    let vp_b = qs_vp_bot();
    qs_header(cw, pad, pad + sd(QS_HEADH));
    let now = unsafe { GetTickCount64() };
    if let Some(msg) = with(|s| s.toast(now)) {
        let tw = measure_text(&msg, TF_S.borrow().as_ref()) + sf(32.0);
        let tx0 = (w - tw) * 0.5;
        let tx1 = tx0 + tw;
        let ty0 = pad as f32;
        let ty1 = (pad + sd(QS_HEADH)) as f32;
        fill_rr(tx0 - sf(2.0), ty0 - sf(1.0), tx1 + sf(2.0), ty1 + sf(1.0), sf(14.0), c.shadow, 0.35);
        fill_rr(tx0, ty0, tx1, ty1, sf(13.0), c.accent, 1.0);
        text(&msg, TF_S.borrow().as_ref(), tx0 + sf(12.0), ty0, tx1 - sf(12.0), ty1, QS_ON_INK, 1.0);
    }
    let clip = rf(0.0, vp_t as f32, w, vp_b as f32);
    qs_clip_push(clip);
    qs_tiles(cw, vp_t, vp_b);
    qs_clip_pop();
    qs_scroll_bar(w, vp_t, vp_b);
    // One rect set for drawing and hit testing.
    let bri = with(|s| s.bri.value);
    let ft = qs_footer_rects(sd, vp_b, bri >= 0);
    fill_rr(
        pad as f32,
        ft.div_y as f32,
        (cw - pad) as f32,
        ft.div_y as f32 + 1.0,
        0.0,
        c.sep,
        1.0,
    );
    let row = |(t, b): (i32, i32)| (t as f32, b as f32);
    with(|s| (s.vol_row, s.bri_row) = (row(ft.vol), row(ft.bri.unwrap_or((0, 0)))));
    qs_slider(
        cw,
        ft.vol.0,
        ft.vol.1,
        vol_glyph(),
        PAN_ID_VOL_MUTE,
        "Volume",
        VOL.get(),
        MUTE.get(),
        PAN_ID_VOL_TRACK,
    );
    if let Some((bt, bb)) = ft.bri {
        // The sun icon opens the Display page in this panel.
        qs_slider(
            cw,
            bt,
            bb,
            0xE706,
            PAN_ID_BRI_ICON,
            "Brightness",
            bri,
            false,
            PAN_ID_BRI_TRACK,
        );
    }
    qs_audio_row(cw, ft.audio.0, ft.audio.1);
}
