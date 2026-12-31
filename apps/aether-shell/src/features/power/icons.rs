//! The icons of the battery panel, drawn as lines.

use aether_shell_rt::battery::BAT;
use aether_shell_rt::drawing::{BR, D2D, RT, fill_rr, rf, rgba, set_color};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::LIGHT;
use aether_shell_rt::win::sf;

// A 1.5 dip line. Points count from the center (cx, cy) with scale s (half the icon's box).

/// A point of the icon: center + (x, y) * s.
fn point(cx: f32, cy: f32, s: f32, x: f32, y: f32) -> Vector2 {
    Vector2 {
        X: cx + x * s,
        Y: cy + y * s,
    }
}

fn curve(k: &ID2D1GeometrySink, cx: f32, cy: f32, s: f32, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32) {
    let b = D2D1_BEZIER_SEGMENT {
        point1: point(cx, cy, s, x1, y1),
        point2: point(cx, cy, s, x2, y2),
        point3: point(cx, cy, s, x3, y3),
    };
    unsafe { k.AddBezier(&b) };
}

fn line(k: &ID2D1GeometrySink, cx: f32, cy: f32, s: f32, x0: f32, y0: f32, x1: f32, y1: f32) {
    unsafe {
        k.BeginFigure(point(cx, cy, s, x0, y0), D2D1_FIGURE_BEGIN_HOLLOW);
        k.AddLine(point(cx, cy, s, x1, y1));
        k.EndFigure(D2D1_FIGURE_END_OPEN);
    }
}

/// A new path geometry with its sink.
fn path() -> Option<(ID2D1PathGeometry, ID2D1GeometrySink)> {
    let d = D2D.borrow();
    let f = d.as_ref()?;
    let g = unsafe { f.CreatePathGeometry() }.ok()?;
    let sk = unsafe { g.Open() }.ok()?;
    Some((g, sk))
}

/// Battery vector icons: 0 leaf, 1 scales, 2 rocket.
pub(super) fn icon(kind: i32, cx: f32, cy: f32, s: f32, c: D2D1_COLOR_F) {
    let Some((g, k)) = path() else {
        return;
    };
    if kind == 0 {
        line(&k, cx, cy, s, -0.62, 0.62, -0.30, 0.30); // stem
        unsafe { k.BeginFigure(point(cx, cy, s, -0.30, 0.30), D2D1_FIGURE_BEGIN_HOLLOW) }; // the leaf
        curve(&k, cx, cy, s, -0.48, -0.20, -0.02, -0.62, 0.62, -0.62);
        curve(&k, cx, cy, s, 0.62, 0.02, 0.20, 0.48, -0.30, 0.30);
        unsafe { k.EndFigure(D2D1_FIGURE_END_CLOSED) };
        line(&k, cx, cy, s, -0.30, 0.30, 0.26, -0.26); // its vein
    } else if kind == 1 {
        line(&k, cx, cy, s, 0.0, -0.62, 0.0, 0.60); // pole
        line(&k, cx, cy, s, -0.28, 0.60, 0.28, 0.60); // alas
        line(&k, cx, cy, s, -0.48, -0.40, 0.48, -0.40); // arms
        for i in 0..2 {
            // a pan of the scales: two cords and a bowl
            let x: f32 = if i == 1 { 0.48 } else { -0.48 };
            unsafe {
                k.BeginFigure(point(cx, cy, s, x - 0.20, 0.06), D2D1_FIGURE_BEGIN_HOLLOW);
                k.AddLine(point(cx, cy, s, x, -0.40));
                k.AddLine(point(cx, cy, s, x + 0.20, 0.06));
            }
            curve(&k, cx, cy, s, x + 0.14, 0.26, x - 0.14, 0.26, x - 0.20, 0.06);
            unsafe { k.EndFigure(D2D1_FIGURE_END_CLOSED) };
        }
    } else {
        // the rocket's body, tilted
        unsafe { k.BeginFigure(point(cx, cy, s, 0.62, -0.62), D2D1_FIGURE_BEGIN_HOLLOW) };
        curve(&k, cx, cy, s, 0.20, -0.58, -0.16, -0.24, -0.26, 0.08);
        unsafe { k.AddLine(point(cx, cy, s, -0.08, 0.26)) };
        curve(&k, cx, cy, s, 0.24, 0.16, 0.58, -0.20, 0.62, -0.62);
        unsafe { k.EndFigure(D2D1_FIGURE_END_CLOSED) };
        unsafe {
            // left fin
            k.BeginFigure(point(cx, cy, s, -0.18, -0.06), D2D1_FIGURE_BEGIN_HOLLOW);
            k.AddLine(point(cx, cy, s, -0.46, -0.04));
            k.AddLine(point(cx, cy, s, -0.26, 0.08));
            k.EndFigure(D2D1_FIGURE_END_OPEN);
            // right fin
            k.BeginFigure(point(cx, cy, s, 0.06, 0.18), D2D1_FIGURE_BEGIN_HOLLOW);
            k.AddLine(point(cx, cy, s, 0.04, 0.46));
            k.AddLine(point(cx, cy, s, -0.08, 0.26));
            k.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        line(&k, cx, cy, s, -0.30, 0.30, -0.56, 0.56); // flame
    }
    unsafe {
        let _ = k.Close();
    }
    set_color(aether_shell_rt::drawing::ink(c, [cx - 1.0, cy - 1.0, cx + 1.0, cy + 1.0]), 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let geo: &ID2D1Geometry = &g;
        let brush: &ID2D1Brush = br;
        unsafe {
            rt.DrawGeometry(geo, brush, sf(1.5), None::<&ID2D1StrokeStyle>);
            if kind == 2 {
                // the rocket's window
                let e = D2D1_ELLIPSE {
                    point: point(cx, cy, s, 0.22, -0.22),
                    radiusX: s * 0.11,
                    radiusY: s * 0.11,
                };
                rt.DrawEllipse(&e, brush, sf(1.3), None::<&ID2D1StrokeStyle>);
            }
        }
    }
}

// ---------------------------------------------------------------- battery: icon and flyout

/// A filled bolt (charging); h = its height.
pub(super) fn bolt(cx: f32, cy: f32, h: f32, c: D2D1_COLOR_F) {
    let Some((g, k)) = path() else {
        return;
    };
    let hs = h * 0.5;
    unsafe {
        k.BeginFigure(point(cx, cy, hs, 0.18, -1.0), D2D1_FIGURE_BEGIN_FILLED);
        k.AddLine(point(cx, cy, hs, -0.52, 0.12));
        k.AddLine(point(cx, cy, hs, -0.04, 0.12));
        k.AddLine(point(cx, cy, hs, -0.18, 1.0));
        k.AddLine(point(cx, cy, hs, 0.52, -0.14));
        k.AddLine(point(cx, cy, hs, 0.04, -0.14));
        k.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = k.Close();
    }
    set_color(aether_shell_rt::drawing::ink(c, [cx - 1.0, cy - 1.0, cx + 1.0, cy + 1.0]), 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let geo: &ID2D1Geometry = &g;
        let brush: &ID2D1Brush = br;
        unsafe { rt.FillGeometry(geo, brush, None::<&ID2D1Brush>) };
    }
}

/// Outline of a rounded rectangle in color c.
fn outline(rr: &D2D1_ROUNDED_RECT, c: D2D1_COLOR_F, lw: f32) {
    set_color(c, 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawRoundedRectangle(rr, brush, lw, None::<&ID2D1StrokeStyle>) };
    }
}

/// The large battery: an outlined body filled in the accent color up to the percentage (red <=15% without a charger),
/// with a bolt while charging.
pub(super) fn battery(l: f32, cy: f32, w: f32, h: f32, charging: bool) {
    let t = cy - h * 0.5;
    let r = l + w - sf(6.0);
    let b = cy + h * 0.5;
    let rad = sf(9.0);
    let rim = if LIGHT.get() {
        rgba(40, 24, 96, 0.55)
    } else {
        rgba(232, 235, 250, 0.78)
    };
    let body = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
        rect: rf(l + 1.0, t + 1.0, r - 1.0, b - 1.0),
        radiusX: rad,
        radiusY: rad,
    });
    outline(&body, rim, sf(2.0));
    fill_rr(r + sf(1.5), cy - h * 0.18, r + sf(5.5), cy + h * 0.18, sf(2.0), rim, 1.0); // terminal
    let inset = sf(4.5);
    let fl = l + inset;
    let fr = r - inset;
    let bat = BAT.get();
    let frac = if bat < 0 {
        0.0
    } else if bat > 100 {
        1.0
    } else {
        bat as f32 / 100.0
    };
    // Semantic battery fill (Part F2): Red 0-20%, Amber 21-59%, Green 60-100% or charging.
    let sem_c = if charging || bat >= 60 {
        rgba(34, 197, 94, 1.0)
    } else if bat <= 20 {
        rgba(239, 68, 68, 1.0)
    } else {
        rgba(245, 158, 11, 1.0)
    };
    // Subtle ambient semantic glow behind hero battery (matching contoh bagian baterai.jpeg)
    fill_rr(l - sf(4.0), t - sf(4.0), r + sf(4.0), b + sf(4.0), rad + sf(4.0), sem_c, 0.14);
    fill_rr(l - sf(1.5), t - sf(1.5), r + sf(1.5), b + sf(1.5), rad + sf(1.5), sem_c, 0.12);
    if frac > 0.0 {
        fill_rr(fl, t + inset, fl + (fr - fl) * frac, b - inset, sf(5.0), sem_c, 1.0);
    }
    if charging {
        bolt((l + r) * 0.5, cy, h * 0.62, rgba(255, 255, 255, 1.0));
    }
}

/// The menu's three dots.
pub(super) fn dots(cx: f32, cy: f32, c: D2D1_COLOR_F) {
    for i in -1..=1i32 {
        let fi = i as f32;
        fill_rr(
            cx + fi * sf(6.0) - sf(1.6),
            cy - sf(1.6),
            cx + fi * sf(6.0) + sf(1.6),
            cy + sf(1.6),
            sf(1.6),
            c,
            1.0,
        );
    }
}
