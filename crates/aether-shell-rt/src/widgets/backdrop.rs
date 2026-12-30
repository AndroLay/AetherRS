//! What is below a widget: glass, colour, border, shadow.

use aether_widget_sdk::{WidgetStyle, WidgetSurface};
use crate::drawing::{BR, D2D, RT, fill_rr, rf, rgba, set_color};
use crate::mica::{mica_fill, surface};
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE, Palette};
use crate::win::sf;
use super::board::{wg_id_for_pill, wg_style};
use super::moving::wg_is_edit_mode;
use super::nodes::draw_ellipse_br;
use super::state::WG;

/// Preset accent swatch palette for quick right-click customization.
pub(super) const ACCENT_PRESETS: &[(&str, Option<u32>)] = &[
    ("Auto (Wallpaper)", None),
    ("Aether Blue", Some(0x3B82F6)),
    ("Emerald", Some(0x10B981)),
    ("Violet", Some(0x8B5CF6)),
    ("Amber", Some(0xF59E0B)),
    ("Rose", Some(0xF43F5E)),
    ("Cyan", Some(0x06B6D4)),
];

pub(super) fn wg_rrect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
    crate::drawing::shaped(D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad })
}

pub(super) fn rgb_to_d2d(rgb: u32, a: f32) -> D2D1_COLOR_F {
    rgba(((rgb >> 16) & 0xFF) as i32, ((rgb >> 8) & 0xFF) as i32, (rgb & 0xFF) as i32, a)
}

pub(super) fn widget_accent_colors(style: WidgetStyle, pal: &Palette) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
    if let Some(rgb) = style.accent_rgb {
        let c = rgb_to_d2d(rgb, 1.0);
        (c, c)
    } else {
        (pal.accent, pal.accent_ink)
    }
}

pub(super) fn ring_colored(cx: f32, cy: f32, r: f32, v: f32, stroke_col: D2D1_COLOR_F) {
    let pal = *PALETTE.borrow();
    let e = D2D1_ELLIPSE {
        point: Vector2 { X: cx, Y: cy },
        radiusX: r,
        radiusY: r,
    };
    set_color(pal.track, 1.0);
    draw_ellipse_br(&e, sf(5.0));
    if v <= 0.5 {
        return;
    }
    if v >= 99.5 {
        set_color(stroke_col, 1.0);
        draw_ellipse_br(&e, sf(5.0));
        return;
    }

    let pg = {
        let d = D2D.borrow();
        let Some(f) = d.as_ref() else { return };
        match unsafe { f.CreatePathGeometry() } {
            Ok(p) => p,
            Err(_) => return,
        }
    };
    let Ok(sk) = (unsafe { pg.Open() }) else { return };
    let a = (v / 100.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let p0 = Vector2 { X: cx, Y: cy - r };
    let p1 = Vector2 { X: cx + r * a.cos(), Y: cy + r * a.sin() };
    let arc = D2D1_ARC_SEGMENT {
        point: p1,
        size: D2D_SIZE_F { width: r, height: r },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: if v > 50.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
    };
    unsafe {
        sk.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
        sk.AddArc(&arc);
        sk.EndFigure(D2D1_FIGURE_END_OPEN);
        let _ = sk.Close();
    }

    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };
    let ss = {
        let d = D2D.borrow();
        let Some(f) = d.as_ref() else { return };
        match unsafe { f.CreateStrokeStyle(&props, None) } {
            Ok(s) => s,
            Err(_) => return,
        }
    };

    set_color(stroke_col, 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let geo: &ID2D1Geometry = &pg;
        let brush: &ID2D1Brush = br;
        let _ = unsafe { rt.DrawGeometry(geo, brush, sf(5.0), &ss) };
    }
}

/// Draw the customizable card backdrop for widget pill `pi` (called from `render_pill` in `dock/render.rs`).
pub fn widget_draw_backdrop(pi: i32, fw: f32, fh: f32, rad: f32, hovered: bool) {
    let pal = *PALETTE.borrow();
    let st = wg_style(pi);
    let (acc, _) = widget_accent_colors(st, &pal);
    let border_col = if let Some(rgb) = st.border_rgb {
        rgb_to_d2d(rgb, 0.85)
    } else if st.accent_rgb.is_some() {
        D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: 0.45 }
    } else {
        pal.line
    };

    if st.shadow && st.surface != WidgetSurface::Transparent {
        fill_rr(sf(1.0), sf(3.0), fw - sf(1.0), fh + sf(1.0), rad, rgba(0, 0, 0, if LIGHT.get() { 0.09 } else { 0.28 }), 1.0);
        fill_rr(0.0, sf(1.5), fw, fh, rad, rgba(0, 0, 0, if LIGHT.get() { 0.05 } else { 0.16 }), 1.0);
    }

    if let Some(bg_rgb) = st.bg_rgb {
        let a = if st.surface == WidgetSurface::Transparent {
            0.35
        } else if st.surface == WidgetSurface::Solid {
            0.96
        } else {
            0.80
        };
        fill_rr(0.0, 0.0, fw, fh, rad, rgb_to_d2d(bg_rgb, a), 1.0);
        if st.border {
            if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                set_color(border_col, 1.0);
                let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
            }
        }
    } else {
        match st.surface {
            WidgetSurface::Transparent => {
                // `None (Frameless)` when `border == false`; `Outline` when `border == true`.
                if st.border || hovered {
                    if hovered {
                        let hover_bg = if LIGHT.get() { rgba(255, 255, 255, 0.18) } else { rgba(255, 255, 255, 0.06) };
                        fill_rr(0.0, 0.0, fw, fh, rad, hover_bg, 1.0);
                    }
                    if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                        set_color(border_col, if st.border { 0.85 } else { 0.65 });
                        let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                        unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                    }
                }
            }
            WidgetSurface::Solid => {
                let fill = if LIGHT.get() { rgba(248, 249, 252, 0.96) } else { rgba(24, 26, 32, 0.96) };
                fill_rr(0.0, 0.0, fw, fh, rad, fill, 1.0);
                if st.border {
                    if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                        set_color(border_col, 1.0);
                        let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                        unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                    }
                }
            }
            WidgetSurface::Tinted => {
                let live_wall = crate::hooks::wallapps_live_here();
                if !live_wall {
                    mica_fill(0.0, 0.0, fw, fh, rad);
                }
                let mut fill = pal.veil;
                if live_wall {
                    fill.a = if LIGHT.get() { 0.72 } else { 0.66 };
                }
                fill_rr(0.0, 0.0, fw, fh, rad, fill, 1.0);
                let tint_a = if LIGHT.get() { 0.14 } else { 0.16 };
                fill_rr(0.0, 0.0, fw, fh, rad, D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: tint_a }, 1.0);
                if st.border {
                    if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                        set_color(border_col, 1.0);
                        let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                        unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                    }
                }
            }
            WidgetSurface::Glass => {
                if crate::hooks::wallapps_live_here() {
                    let mut fill = pal.veil;
                    fill.a = if LIGHT.get() { 0.72 } else { 0.66 };
                    fill_rr(0.0, 0.0, fw, fh, rad, fill, 1.0);
                    if st.border {
                        if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                            let rim = if st.border_rgb.is_some() || st.accent_rgb.is_some() {
                                border_col
                            } else if LIGHT.get() {
                                rgba(0, 0, 0, 0.14)
                            } else {
                                rgba(255, 255, 255, 0.22)
                            };
                            set_color(rim, 1.0);
                            let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                            unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                        }
                    }
                } else if st.border && st.border_rgb.is_none() && st.accent_rgb.is_none() {
                    surface(0.0, 0.0, fw, fh, rad, pal.veil);
                } else {
                    mica_fill(0.0, 0.0, fw, fh, rad);
                    fill_rr(0.0, 0.0, fw, fh, rad, pal.veil, 1.0);
                    if st.border {
                        if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                            set_color(border_col, 1.0);
                            let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                            unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                        }
                    }
                }
            }
        }
    }
    // Subtle top specular highlight rim across Glass/Tinted/Solid cards for cohesive v0.8.0 polish.
    if st.surface != WidgetSurface::Transparent && st.border {
        let spec_a = if LIGHT.get() { 0.55 } else { 0.12 };
        let ins = (rad * 0.55).clamp(sf(8.0), (fw * 0.25).max(sf(8.0)));
        fill_rr(ins, sf(1.0), fw - ins, sf(2.0), sf(0.5), rgba(255, 255, 255, spec_a), 1.0);
    }
    if wg_is_edit_mode() {
        let selected = wg_id_for_pill(pi).is_some_and(|id| WG.studio.borrow().selected.as_deref() == Some(id.as_str()));
        // Keep every widget's surface 100% visually accurate (no color tint overlay); only show a crisp
        // selection outline when the user hovers or actively selects/interacts with this widget.
        if selected || hovered {
            if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                let stroke_a = if selected { 0.96 } else { 0.72 };
                let stroke_w = if selected { sf(2.4).max(2.0) } else { sf(1.6).max(1.2) };
                set_color(D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: stroke_a }, 1.0);
                let ins = stroke_w * 0.5;
                let rr = if rad > ins { rad - ins } else { 0.0 };
                unsafe {
                    rt.DrawRoundedRectangle(
                        &wg_rrect(ins, ins, fw - ins, fh - ins, rr),
                        br,
                        stroke_w,
                        None::<&ID2D1StrokeStyle>,
                    );
                }
            }
        }
    }
}
