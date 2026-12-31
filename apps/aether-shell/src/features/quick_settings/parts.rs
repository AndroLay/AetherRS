//! What the pages are drawn with: cards, rows with a switch, choices, sliders, and buttons.

use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT, ID2D1Brush, ID2D1StrokeStyle};
use windows_numerics::Vector2;
use aether_shell_rt::drawing::{
    BR, RT, TF_GLYPH, TF_S, TF_SC, TF_SUB, fill_rr, glyph, measure_text_wrap_h, rf, rgba, set_color, text, text_wrap,
};
use aether_shell_core::media::qr::QrMatrix;
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::win::sf;
use crate::features::panel_area::{pan_down, pan_hit, pan_hover};
use crate::features::panel_area::ids::{PAN_HOV, QS_ON_INK};

pub fn draw_card(x0: f32, y0: f32, x1: f32, y1: f32, rad: f32, fill: D2D1_COLOR_F, stroke: D2D1_COLOR_F) {
    fill_rr(x0, y0, x1, y1, rad, fill, 1.0);
    set_color(stroke, 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
            rect: rf(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5),
            radiusX: rad,
            radiusY: rad,
        });
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>) };
    }
}

pub fn draw_toggle(cx: f32, cy: f32, on: bool, id: i32) {
    let pal = *PALETTE.borrow();
    let tw = sf(42.0);
    let th = sf(22.0);
    let x0 = cx - tw * 0.5;
    let y0 = cy - th * 0.5;
    pan_hit(x0 - sf(6.0), y0 - sf(6.0), x0 + tw + sf(6.0), y0 + th + sf(6.0), id);
    let fill = if on { pal.accent } else { pal.chip };
    fill_rr(x0, y0, x0 + tw, y0 + th, th * 0.5, fill, 1.0);
    if !on {
        set_color(pal.line, 1.0);
        let rt_g = RT.borrow();
        let br_g = BR.borrow();
        if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
            let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
                rect: rf(x0 + 0.5, y0 + 0.5, x0 + tw - 0.5, y0 + th - 0.5),
                radiusX: th * 0.5,
                radiusY: th * 0.5,
            });
            let brush: &ID2D1Brush = br;
            unsafe { rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>) };
        }
    }
    let kr = sf(7.0);
    let kx = if on { x0 + tw - th * 0.5 } else { x0 + th * 0.5 };
    let knob = if on {
        rgba(255, 255, 255, 0.96)
    } else if LIGHT.get() {
        rgba(96, 102, 124, 0.92)
    } else {
        rgba(220, 226, 248, 0.88)
    };
    fill_rr(kx - kr, cy - kr, kx + kr, cy + kr, kr, knob, 1.0);
}

pub fn draw_slider_track(l: f32, r: f32, cy: f32, frac: f32, dim: bool, id: i32) {
    let pal = *PALETTE.borrow();
    let frac = frac.clamp(0.0, 1.0);
    let bh = sf(4.0);
    let kx = (l + frac * (r - l)).round();
    let fill = if dim { pal.sub2 } else { pal.accent };
    fill_rr(l, cy - bh * 0.5, r, cy + bh * 0.5, bh * 0.5, pal.track, 1.0);
    if kx - l > bh {
        fill_rr(l, cy - bh * 0.5, kx, cy + bh * 0.5, bh * 0.5, fill, 1.0);
    }
    let press = pan_down() == id;
    let hot = press || PAN_HOV.get() == id;
    let ko = sf(8.5);
    let ki = if press { sf(4.0) } else if hot { sf(5.5) } else { sf(4.5) };
    let disc = if LIGHT.get() { rgba(255, 255, 255, 1.0) } else { rgba(66, 72, 110, 1.0) };
    fill_rr(kx - ko, cy - ko, kx + ko, cy + ko, ko, disc, 1.0);
    let ring = D2D1_ELLIPSE { point: Vector2 { X: kx, Y: cy }, radiusX: ko - 0.5, radiusY: ko - 0.5 };
    set_color(pal.line, 1.0);
    {
        let rt_g = RT.borrow();
        let br_g = BR.borrow();
        if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
            let brush: &ID2D1Brush = br;
            unsafe { rt.DrawEllipse(&ring, brush, 1.0, None::<&ID2D1StrokeStyle>) };
        }
    }
    fill_rr(kx - ki, cy - ki, kx + ki, cy + ki, ki, fill, 1.0);
}

pub fn draw_pill_btn(x0: f32, y0: f32, x1: f32, y1: f32, label: &str, primary: bool, id: i32) {
    let pal = *PALETTE.borrow();
    let rad = sf(9.0);
    if primary {
        fill_rr(x0, y0, x1, y1, rad, pal.accent, 1.0);
        pan_hover(x0, y0, x1, y1, rad, id);
        text(label, TF_SC.borrow().as_ref(), x0, y0, x1, y1, QS_ON_INK, 1.0);
    } else {
        draw_card(x0, y0, x1, y1, rad, pal.chip, pal.line);
        pan_hover(x0, y0, x1, y1, rad, id);
        text(label, TF_SC.borrow().as_ref(), x0, y0, x1, y1, pal.text, 1.0);
    }
}

// Ids that several pages use; the others are in `pages.rs` and beside their page (851..=899).
pub const ROW: i32 = 851; // switches, 851..=859
pub const PICK: i32 = 860; // one of several, 860..=865
pub const ADD: i32 = 881;

pub struct At {
    pub l: f32,
    pub r: f32,
    /// The part of the page that can be seen.
    pub t: f32,
    pub b: f32,
}

/// Clicks only count where the page can be seen.
pub fn hit(a: &At, x0: f32, y0: f32, x1: f32, y1: f32, id: i32) {
    let (t, b) = (y0.max(a.t), y1.min(a.b));
    if b > t {
        pan_hit(x0, t, x1, b, id);
    }
}

pub fn row(a: &At, y: &mut f32, g: u16, title: &str, sub: &str, on: bool, id: i32) {
    let pal = *PALETTE.borrow();
    let b = *y + sf(52.0);
    draw_card(a.l, *y, a.r, b, sf(11.0), pal.chip, pal.line);
    let cy = (*y + b) * 0.5;
    glyph(g, TF_GLYPH.borrow().as_ref(), a.l + sf(24.0), cy, sf(11.0), if on { pal.accent_ink } else { pal.glyph }, 1.0);
    if sub.is_empty() {
        text(title, TF_S.borrow().as_ref(), a.l + sf(46.0), *y, a.r - sf(64.0), b, pal.text, 1.0);
    } else {
        text(title, TF_S.borrow().as_ref(), a.l + sf(46.0), *y + sf(6.0), a.r - sf(64.0), *y + sf(27.0), pal.text, 1.0);
        text(sub, TF_SUB.borrow().as_ref(), a.l + sf(46.0), *y + sf(27.0), a.r - sf(64.0), b - sf(6.0), pal.sub, 1.0);
    }
    if b > a.t && *y < a.b {
        draw_toggle(a.r - sf(30.0), cy, on, id);
        hit(a, a.l, *y, a.r, b, id); // the whole row can be clicked
    }
    *y = b + sf(8.0);
}

pub fn label(a: &At, y: &mut f32, s: &str) {
    text(s, TF_SUB.borrow().as_ref(), a.l + sf(2.0), *y, a.r, *y + sf(16.0), PALETTE.borrow().sub, 1.0);
    *y += sf(20.0);
}

/// A few lines of explanation.
/// A QR code, `side` pixels wide at most, around `mid`. Black on white in every theme: cameras need that.
pub fn draw_code(code: &QrMatrix, mid: f32, top: f32, side: f32) {
    // whole pixels per square, so that no seams show; four squares of white around it
    let one = (side / (code.size + 8) as f32).floor().max(1.0);
    let wide = one * (code.size + 8) as f32;
    let (l, t) = ((mid - wide * 0.5).round(), top.round());
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) else { return };
    let fill = |x0: f32, y0: f32, x1: f32, y1: f32| {
        // SAFETY: called between BeginDraw and EndDraw; target and brush live as long as the borrows above.
        unsafe { rt.FillRectangle(&rf(x0, y0, x1, y1), br) };
    };
    set_color(rgba(255, 255, 255, 1.0), 1.0);
    fill(l, t, l + wide, t + wide);
    set_color(rgba(0, 0, 0, 1.0), 1.0);
    for (i, row) in code.modules.chunks(code.size).enumerate() {
        let y = t + (i + 4) as f32 * one;
        let mut x = 0;
        while x < row.len() {
            let dark = row[x..].iter().take_while(|&&d| d).count();
            if dark > 0 {
                let x0 = l + (x + 4) as f32 * one;
                fill(x0, y, x0 + dark as f32 * one, y + one);
            }
            x += dark.max(1);
        }
    }
}

pub fn note(a: &At, y: &mut f32, s: &str) {
    let h = measure_text_wrap_h(s, TF_SUB.borrow().as_ref(), a.r - a.l - sf(4.0)).max(sf(16.0));
    text_wrap(s, TF_SUB.borrow().as_ref(), a.l + sf(2.0), *y, a.r - sf(2.0), *y + h + sf(2.0), PALETTE.borrow().sub, 1.0);
    *y += h + sf(10.0);
}

pub fn picks(a: &At, y: &mut f32, names: &[&str], cur: i32) {
    let pal = *PALETTE.borrow();
    let gap = sf(6.0);
    let w = (a.r - a.l - gap * (names.len() as f32 - 1.0)) / names.len() as f32;
    let b = *y + sf(34.0);
    for (i, n) in names.iter().enumerate() {
        let x = a.l + i as f32 * (w + gap);
        let on = i as i32 == cur;
        if on {
            fill_rr(x, *y, x + w, b, sf(9.0), pal.accent, 1.0);
        } else {
            draw_card(x, *y, x + w, b, sf(9.0), pal.chip, pal.line);
        }
        if PAN_HOV.get() == PICK + i as i32 {
            fill_rr(x, *y, x + w, b, sf(9.0), pal.hover, 1.0);
        }
        hit(a, x, *y, x + w, b, PICK + i as i32);
        text(n, TF_SC.borrow().as_ref(), x + sf(2.0), *y, x + w - sf(2.0), b, if on { QS_ON_INK } else { pal.text }, 1.0);
    }
    *y = b + sf(10.0);
}

pub fn button(a: &At, x0: f32, x1: f32, y0: f32, s: &str, main: bool, id: i32) {
    let y1 = y0 + sf(32.0);
    if y1 > a.t && y0 < a.b {
        draw_pill_btn(x0, y0, x1, y1, s, main, id);
    }
}
