//! The taskbar without its items: background, frame and rim.

use aether_shell_rt::drawing::stroke_rr;
use aether_shell_rt::contrast;
use aether_shell_rt::drawing::{gstop, rrect, v2};
use aether_shell_rt::mica::{SURF_BRUSHES, mica_fill};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::GLASS_OK;
use crate::features::dock::state::DOCK_HX;

/// The widget being pressed or dragged; -1 = none.
use crate::bar_fields::{frame, shape, Look};
use aether_shell_rt::prefs::look;
use std::cell::RefCell;
use crate::sync::SyncCell;
use aether_shell_rt::win::sf;
use aether_shell_rt::prefs::MODE;
use aether_shell_rt::bar::{IT_APP, IT_SEARCH, IT_START, IT_TASKVIEW, MODE_SEGMENTED};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use aether_shell_rt::drawing::{fill_rr, rf, rgba, set_color};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::drawing::{BR, RT, RT_GEN};
use aether_shell_rt::theme::LIGHT;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle;

/// Render a taskbar pill / segment surface respecting Live Screen Acrylic / Static Wallpaper / Solid + Opacity + Color Mode.
fn surface_taskbar(l: f32, t: f32, r: f32, b: f32, rad: f32) {
    let fill = crate::features::glass::taskbar_backdrop_fill();
    let style = look(Look::Behind);
    if style == 0 && !crate::features::wallpaper::programs::wallapps_live_here() {
        crate::features::glass::live_glass_capture(false);
        crate::features::glass::live_glass_fill(l, t, r, b, rad);
    } else if crate::features::glass::taskbar_wants_static_mica() {
        mica_fill(l, t, r, b, rad);
    }
    if fill.a > 0.005 {
        fill_rr(l, t, r, b, rad, fill, 1.0);
    }
    if contrast::now().is_some() {
        return stroke_rr(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rad, PALETTE.borrow().line, 1.0, 1.0);
    }
    let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
    let ed = rrect(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rr);
    let inner_ed = rrect(l + 1.5, t + 1.5, r - 1.5, b - 1.5, (rad - 1.5).max(0.0));
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if look(Look::Frame) != frame::THEME {
        return bar_frame(&rt, l, t, r, b, rad);
    }
    let is_seg = MODE.get() == MODE_SEGMENTED;
    if (GLASS_OK.get() || look(Look::Behind) == 1 || crate::features::wallpaper::windows::wallapps_active()) && !LIGHT.get() {
        let gen = RT_GEN.get();
        let (sh_br, rim_br) = {
            let mut cache = SURF_BRUSHES.borrow_mut();
            if cache.0 != gen || cache.1.is_none() || cache.2.is_none() {
                let sh = [gstop(0.0, rgba(255, 255, 255, 0.105)), gstop(1.0, rgba(255, 255, 255, 0.0))];
                let rim = [gstop(0.0, rgba(255, 255, 255, 0.34)), gstop(1.0, rgba(255, 255, 255, 0.09))];
                let p0 = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v2(0.0, 0.0), endPoint: v2(0.0, 1.0) };
                let b1 = unsafe {
                    rt.CreateGradientStopCollection(&sh, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                        .ok()
                        .and_then(|sc| rt.CreateLinearGradientBrush(&p0, None, &sc).ok())
                };
                let b2 = unsafe {
                    rt.CreateGradientStopCollection(&rim, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                        .ok()
                        .and_then(|sc| rt.CreateLinearGradientBrush(&p0, None, &sc).ok())
                };
                *cache = (gen, b1, b2);
            }
            (cache.1.clone(), cache.2.clone())
        };
        unsafe {
            if let Some(lb) = sh_br {
                lb.SetStartPoint(v2(l, t));
                lb.SetEndPoint(v2(l, t + (b - t) * 0.48));
                rt.FillRoundedRectangle(&rrect(l, t, r, b, rad), &lb);
            }
            if is_seg {
                // Subtle outer dark hairline + crisp top specular glass highlight for 3D floating depth
                set_color(rgba(0, 0, 0, 0.24), 1.0);
                if let Some(br) = BR.borrow().as_ref() {
                    rt.DrawRoundedRectangle(&ed, br, 1.0, None::<&ID2D1StrokeStyle>);
                }
                if let Some(lb) = rim_br {
                    lb.SetStartPoint(v2(l, t));
                    lb.SetEndPoint(v2(l, b));
                    rt.DrawRoundedRectangle(&inner_ed, &lb, 1.0, None::<&ID2D1StrokeStyle>);
                    return;
                }
            } else if let Some(lb) = rim_br {
                lb.SetStartPoint(v2(l, t));
                lb.SetEndPoint(v2(l, b));
                rt.DrawRoundedRectangle(&ed, &lb, 1.0, None::<&ID2D1StrokeStyle>);
                return;
            }
        }
    }
    if LIGHT.get() && is_seg {
        // Crisp light-mode floating glass: soft white inner rim + delicate outer hairline
        set_color(rgba(255, 255, 255, 0.72), 1.0);
        if let Some(br) = BR.borrow().as_ref() {
            unsafe { rt.DrawRoundedRectangle(&inner_ed, br, 1.0, None::<&ID2D1StrokeStyle>) };
        }
        set_color(rgba(0, 0, 0, 0.11), 1.0);
        if let Some(br) = BR.borrow().as_ref() {
            unsafe { rt.DrawRoundedRectangle(&ed, br, 1.0, None::<&ID2D1StrokeStyle>) };
        }
        return;
    }
    set_color(PALETTE.borrow().line, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawRoundedRectangle(&ed, br, 1.0, None::<&ID2D1StrokeStyle>) };
    }
}

/// The chosen edge of the taskbar.
fn bar_frame(rt: &ID2D1DCRenderTarget, l: f32, t: f32, r: f32, b: f32, rad: f32) {
    let pal = *PALETTE.borrow();
    let (c, w) = match look(Look::Frame) {
        frame::NONE => return,
        frame::BRIGHT => (if LIGHT.get() { rgba(0, 0, 0, 0.38) } else { rgba(255, 255, 255, 0.5) }, sf(1.2)),
        frame::ACCENT => (pal.accent, sf(1.6)),
        frame::ACCENT_THIN => (pal.accent, 1.0),
        frame::OWN => {
            let c = look(Look::FrameColor);
            (rgba(c >> 16 & 255, c >> 8 & 255, c & 255, 1.0), 1.0)
        },
        _ => (pal.line, 1.0),
    };
    let q = w / 2.0;
    set_color(c, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        // SAFETY: the target is drawing.
        unsafe { rt.DrawRoundedRectangle(&rrect(l + q, t + q, r - q, b - q, (rad - q).max(0.0)), br, w, None::<&ID2D1StrokeStyle>) };
    }
}

/// The taskbar behind its things, in the chosen shape. `bar` = the visible bar, `items` = what lies on it: kind, place
/// and length along it.
pub(crate) fn bar_shape(pi: i32, bar: D2D_RECT_F, rad: f32, items: &[(i32, f32, f32)]) {
    // Only plates: that is the shape "Clear".
    let kind = if pi == 2 && crate::features::bar_place::top_groups() { shape::CLEAR } else { look(Look::Shape) };
    if kind == shape::CAPSULE {
        return surface_taskbar(bar.left, bar.top, bar.right, bar.bottom, rad);
    }
    // Where nothing at all is painted, a click would go to the window below.
    fill_rr(bar.left, bar.top, bar.right, bar.bottom, 0.0, rgba(0, 0, 0, 0.012), 1.0);
    let edge = crate::features::bar_place::edge_of(pi);
    let lies = edge < 2;
    // The part of the bar at the edge of the screen, `d` thick.
    let at_edge = |d: f32| match edge {
        1 => rf(bar.left, bar.top, bar.right, bar.top + d),
        2 => rf(bar.left, bar.top, bar.left + d, bar.bottom),
        3 => rf(bar.right - d, bar.top, bar.right, bar.bottom),
        _ => rf(bar.left, bar.bottom - d, bar.right, bar.bottom),
    };
    let thick = if lies { bar.bottom - bar.top } else { bar.right - bar.left };
    let round = aether_shell_rt::prefs::BAR_ROUND.get() as f32 / 100.0;
    match kind {
        shape::SHELF => {
            let d = (thick * 0.42).round();
            let r = at_edge(d);
            surface_taskbar(r.left, r.top, r.right, r.bottom, (d * 0.5 * round).round());
        }
        shape::LINE => {
            let d = sf(3.0);
            let r = at_edge(d);
            fill_rr(r.left, r.top, r.right, r.bottom, d / 2.0, PALETTE.borrow().accent, 0.9);
        }
        _ => {}
    }
    // Every app gets a plate of its own in "Tiles". What has words on it always gets one, or they couldn't be read on
    // the wallpaper; neighbors share it.
    let words = |ty: i32| match ty {
        IT_APP | IT_START | IT_TASKVIEW | aether_shell_rt::bar::IT_GAP | aether_shell_rt::bar::IT_LINE => false,
        IT_SEARCH => super::parts::search_field(),
        _ => true,
    };
    let mut plates: Vec<(f32, f32, bool)> = Vec::new();
    for &(ty, at, len) in items {
        let w = words(ty);
        let alone = ty == IT_START && pi == 2;
        if !w && !alone && (kind != shape::TILES || matches!(ty, aether_shell_rt::bar::IT_GAP | aether_shell_rt::bar::IT_LINE)) {
            continue;
        }
        match plates.last_mut() {
            Some(p) if w && p.2 && at - p.1 < sf(20.0) => p.1 = at + len,
            _ => plates.push((at, at + len, w)),
        }
    }
    // The groups of the upper bar are as tall as the bar, and as round as the dock.
    let (out, gap) = if pi == 2 { (0.0, 0.0) } else { (sf(4.0).min(thick * 0.1), sf(1.5)) };
    let rad = if pi == 2 { rad } else { ((thick - 2.0 * out) * 0.5 * round).round() };
    for (a, b, w) in plates {
        // Beside each other they need a gap; one with words gets a little more room at its ends.
        let (a, b) = if w && kind != shape::TILES { (a - sf(2.0), b + sf(2.0)) } else { (a + gap, b - gap) };
        if lies {
            surface_taskbar(a, bar.top + out, b, bar.bottom - out, rad.min((b - a) * 0.5));
        } else {
            surface_taskbar(bar.left + out, a, bar.right - out, b, rad.min((b - a) * 0.5));
        }
    }
}

/// a shine on the dock's rim that follows the pointer, and a soft glow inside.
#[derive(Clone, Copy, PartialEq, Eq)]
struct RimBrushKey {
    gen: i32,
    light: bool,
    accent: (u8, u8, u8),
    ink: (u8, u8, u8),
}

fn c_rgb(c: D2D1_COLOR_F) -> (u8, u8, u8) {
    (
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Cached radial gradient brushes for `dock_rim()` (recreated only when RT_GEN, theme, or accent changes).
static RIM_BRUSHES: SyncCell<
    RefCell<Option<(RimBrushKey, Option<ID2D1RadialGradientBrush>, Option<ID2D1RadialGradientBrush>)>>,
> = SyncCell::new(RefCell::new(None));

pub fn dock_rim(w: f32, h: f32, rad: f32) {
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let pal = *PALETTE.borrow();
    let light = LIGHT.get();
    let hx = DOCK_HX.get();
    let key = RimBrushKey {
        gen: RT_GEN.get(),
        light,
        accent: c_rgb(pal.accent),
        ink: c_rgb(pal.accent_ink),
    };
    let (rb_stroke, rb_glow) = {
        let mut cache = RIM_BRUSHES.borrow_mut();
        let hit = cache.as_ref().is_some_and(|(k, _, _)| *k == key);
        if !hit {
            let mut hot = if light { pal.accent } else { rgba(255, 255, 255, 1.0) };
            hot.a = if light { 0.65 } else { 0.90 };
            let mut mid = if light { pal.accent } else { pal.accent_ink };
            mid.a = if light { 0.30 } else { 0.50 };
            let mut transparent_accent = pal.accent_ink;
            transparent_accent.a = 0.0;
            let st = [gstop(0.0, hot), gstop(0.42, mid), gstop(1.0, transparent_accent)];
            let mut glow = pal.accent_ink;
            glow.a = if light { 0.10 } else { 0.16 };
            let mut clear_glow = pal.accent_ink;
            clear_glow.a = 0.0;
            let s2 = [gstop(0.0, glow), gstop(1.0, clear_glow)];
            let p0 = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: v2(0.0, 0.0),
                gradientOriginOffset: v2(0.0, 0.0),
                radiusX: 1.0,
                radiusY: 1.0,
            };
            let b1 = unsafe {
                rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .ok()
                    .and_then(|sc| rt.CreateRadialGradientBrush(&p0, None, &sc).ok())
            };
            let b2 = unsafe {
                rt.CreateGradientStopCollection(&s2, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .ok()
                    .and_then(|sc| rt.CreateRadialGradientBrush(&p0, None, &sc).ok())
            };
            *cache = Some((key, b1, b2));
        }
        cache.as_ref().map(|(_, b1, b2)| (b1.clone(), b2.clone())).unwrap_or((None, None))
    };
    unsafe {
        if let Some(rb) = rb_stroke {
            rb.SetCenter(v2(hx, 0.0));
            rb.SetRadiusX(sf(130.0));
            rb.SetRadiusY(sf(50.0));
            let e = rrect(0.5, 0.5, w - 0.5, h - 0.5, rad - 0.5);
            rt.DrawRoundedRectangle(&e, &rb, sf(1.2), None::<&ID2D1StrokeStyle>);
        }
        if let Some(rb) = rb_glow {
            rb.SetCenter(v2(hx, 0.0));
            rb.SetRadiusX(sf(150.0));
            rb.SetRadiusY(sf(64.0));
            rt.FillRoundedRectangle(&rrect(0.0, 0.0, w, h, rad), &rb);
        }
    }
}
