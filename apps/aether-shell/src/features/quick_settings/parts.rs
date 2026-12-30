//! What the pages are drawn with: a card, a switch, a slider, and a button.

use windows::Win32::Graphics::Direct2D::{ID2D1Brush, ID2D1StrokeStyle, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows_numerics::Vector2;

use crate::shell::prelude::*;

pub fn draw_card(x0: f32, y0: f32, x1: f32, y1: f32, rad: f32, fill: D2D1_COLOR_F, stroke: D2D1_COLOR_F) {
    fill_rr(x0, y0, x1, y1, rad, fill, 1.0);
    set_color(stroke, 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let rr = crate::shell::core_c1::shaped(D2D1_ROUNDED_RECT {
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
            let rr = crate::shell::core_c1::shaped(D2D1_ROUNDED_RECT {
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
