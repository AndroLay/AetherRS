//! What the faces are drawn with: fonts, colours, text, arcs, gauges and graphs.

use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP};
use windows::Win32::Graphics::Direct2D::{
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, ID2D1DCRenderTarget, ID2D1LinearGradientBrush, ID2D1PathGeometry,
};
use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT, DWRITE_TEXT_ALIGNMENT_TRAILING};
use aether_widget_sdk::WidgetStyle;
use crate::drawing::{BR, D2D, RT, RT_GEN, fill_rr, make_format, round_ends, set_color, stroke_rr, text, text_number};
use crate::prelude::*;
use crate::theme::Palette;
use crate::win::sf;
use super::act::ActionHit;
use super::backdrop::{rgb_to_d2d, wg_rrect};
use super::samples::HIST_LEN;
use super::state::WG;

pub(super) const THIN: i32 = 300;
pub(super) const REG: i32 = 400;
pub(super) const SEMI: i32 = 600;
pub(super) const BOLD: i32 = 700;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Al {
    L,
    C,
    R,
}

/// Widget text formats by (size in 1/10 px, weight, alignment). Font sizes already include the display scale.
static WF: SyncCell<RefCell<Vec<((i32, i32, u8), IDWriteTextFormat)>>> = SyncCell::new(RefCell::new(Vec::new()));

pub(super) fn wf(dip: f32, weight: i32, al: Al) -> Option<IDWriteTextFormat> {
    let px = sf(dip);
    let key = ((px * 10.0).round() as i32, weight, al as u8);
    if let Some(f) = WF.borrow().iter().find(|(k, _)| *k == key) {
        return Some(f.1.clone());
    }
    let family = if dip >= 20.0 { "Segoe UI Variable Display" } else { "Segoe UI Variable Text" };
    let f = make_format(family, px, DWRITE_FONT_WEIGHT(weight), al == Al::C)?;
    if al == Al::R {
        let _ = unsafe { f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING) };
    }
    let mut c = WF.borrow_mut();
    if c.len() > 80 {
        c.clear(); // the display scale changed a few times
    }
    c.push((key, f.clone()));
    Some(f)
}

/// What a widget needs while it draws, and what it leaves behind for clicks.
pub(super) struct Cx {
    pub(super) pal: Palette,
    /// The text stands on a wallpaper that doesn't make it readable everywhere: a soft shadow helps.
    pub(super) shadow: bool,
    pub(super) acc: D2D1_COLOR_F,
    /// Explicitly chosen per-widget accent color (`None` = follows global accent / semantic color).
    pub(super) custom_acc: Option<D2D1_COLOR_F>,
    pub(super) style: WidgetStyle,
    pub(super) fscale: f32,
    pub(super) rad: f32,
    pub(super) w: f32,
    pub(super) h: f32,
    /// Drawn in the gallery: no network, nothing to click.
    pub(super) preview: bool,
    pub(super) clear: bool,
    pub(super) hits: Vec<ActionHit>,
    pub(super) bg: Option<String>,
}

impl Cx {
    /// Resolve a widget's primary accent color: per-widget override first, then global AetherRS accent.
    pub(super) fn accent(&self) -> D2D1_COLOR_F {
        self.custom_acc.unwrap_or(self.acc)
    }

    /// Resolve a secondary/semantic tint: per-widget override when explicitly set, else the semantic color.
    pub(super) fn tint(&self, default_hex: u32) -> D2D1_COLOR_F {
        self.custom_acc.unwrap_or_else(|| hue(default_hex))
    }

    pub(super) fn hit(&mut self, r: D2D_RECT_F, act: impl Into<String>) {
        self.hits.push(ActionHit { rect: r, action_id: act.into() });
    }

    pub(super) fn t(&self, s: &str, dip: f32, wt: i32, al: Al, r: [f32; 4], c: D2D1_COLOR_F) {
        let f = wf(dip * self.fscale, wt, al);
        // Translated once: `keep` counts for one use only, and with a shadow there are two.
        let shown = crate::lang::tr(s);
        let put = |down: f32, c: D2D1_COLOR_F| {
            let s = crate::lang::keep(&shown);
            let (l, t, r, b) = (sf(r[0]), sf(r[1]) + down, sf(r[2]), sf(r[3]) + down);
            if is_number(s) {
                text_number(s, f.as_ref(), l, t, r, b, c);
            } else {
                text(s, f.as_ref(), l, t, r, b, c, 1.0);
            }
        };
        if self.shadow {
            let v = if c.g > 0.5 { 0.0 } else { 1.0 };
            put(sf(1.0), D2D1_COLOR_F { r: v, g: v, b: v, a: 0.40 * c.a });
        }
        put(0.0, c);
    }

    /// Width in DIP.
    pub(super) fn wd(&self) -> f32 {
        self.w / sf(1.0)
    }

    /// Fill the whole card with a vertical blend; skipped for the Transparent surface.
    pub(super) fn flood(&self, top: D2D1_COLOR_F, bottom: D2D1_COLOR_F) {
        if self.clear {
            return;
        }
        let Some(rt) = RT.borrow().as_ref().cloned() else { return };
        if let Some(b) = blend(&rt, top, bottom, 0.0, self.h) {
            // SAFETY: a valid render target between BeginDraw and EndDraw.
            unsafe { rt.FillRoundedRectangle(&wg_rrect(0.0, 0.0, self.w, self.h, self.rad), &b) };
        }
    }
}

/// The last few vertical blends of two colours. Making one costs more than drawing with it, and a widget asks for the
/// same one each time.
pub(super) struct Blends {
    /// The render target they belong to (`RT_GEN`).
    gen: i32,
    kept: Vec<([D2D1_COLOR_F; 2], ID2D1LinearGradientBrush)>,
}

impl Blends {
    pub(super) const NEW: Blends = Blends { gen: 0, kept: Vec::new() };
    const MOST: usize = 6;
}

/// A brush from `top` at `y0` to `bottom` at `y1` (pixels).
fn blend(rt: &ID2D1DCRenderTarget, top: D2D1_COLOR_F, bottom: D2D1_COLOR_F, y0: f32, y1: f32) -> Option<ID2D1LinearGradientBrush> {
    let mut b = WG.blends.borrow_mut();
    if b.gen != RT_GEN.get() {
        (b.gen, b.kept) = (RT_GEN.get(), Vec::new());
    }
    let found = b.kept.iter().position(|k| k.0 == [top, bottom]);
    let brush = match found {
        Some(i) => b.kept[i].1.clone(),
        None => {
            let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: top }, D2D1_GRADIENT_STOP { position: 1.0, color: bottom }];
            // SAFETY: a render target that is alive; the brush is dropped with it (`RT_GEN`).
            let new = unsafe {
                rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .and_then(|sc| rt.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default(), None, &sc))
            }
            .ok()?;
            if b.kept.len() >= Blends::MOST {
                b.kept.remove(0);
            }
            b.kept.push(([top, bottom], new.clone()));
            new
        }
    };
    // SAFETY: as above.
    unsafe {
        brush.SetStartPoint(Vector2 { X: 0.0, Y: y0 });
        brush.SetEndPoint(Vector2 { X: 0.0, Y: y1 });
    }
    Some(brush)
}

/// Points of a line through `v`, the newest at the right edge of `r` (pixels), `full` values from edge to edge. The two
/// after them are the corners below, which close the area. Gives the number of values.
fn line_points(r: [f32; 4], v: &[f32], full: usize, max: f32, pts: &mut [(f32, f32)]) -> usize {
    let n = v.len();
    let step = (r[2] - r[0]) / (full - 1) as f32;
    let x0 = r[2] - step * (n.max(1) - 1) as f32;
    for (i, (p, y)) in pts.iter_mut().zip(v).enumerate() {
        *p = (x0 + step * i as f32, r[3] - (r[3] - r[1]) * (y / max.max(0.001)).clamp(0.0, 1.0));
    }
    pts[n] = (r[2], r[3]);
    pts[n + 1] = (x0, r[3]);
    n
}

/// A curve over all kept values; `filled` = with its colour fading out below.
pub(super) fn soft_curve(r: [f32; 4], v: &[f32], max: f32, c: D2D1_COLOR_F, filled: bool) {
    if v.len() < 2 {
        return;
    }
    let mut pts = [(0.0f32, 0.0f32); HIST_LEN + 2];
    let n = line_points(r, v, HIST_LEN, max, &mut pts);
    let rt = RT.borrow().as_ref().cloned();
    if let Some(rt) = rt.filter(|_| filled) {
        if let (Some(g), Some(b)) = (shape(&pts[..n + 2], true), blend(&rt, fade(c, 0.34), fade(c, 0.0), r[1], r[3])) {
            // SAFETY: between BeginDraw and EndDraw, with a closed geometry owned here.
            unsafe { rt.FillGeometry(&g, &b, None::<&ID2D1Brush>) };
        }
    }
    path(&pts[..n], sf(if filled { 2.0 } else { 1.3 }), c, false);
}

pub(crate) fn col(hex: u32) -> D2D1_COLOR_F {
    rgb_to_d2d(hex, 1.0)
}

/// A time, a percentage, a speed: something that begins with a digit and may change while one looks at it.
pub(super) fn is_number(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_digit)
}

/// One of the colours below. In the dark it is a little less saturated, so that it doesn't glare.
pub(super) fn hue(hex: u32) -> D2D1_COLOR_F {
    let c = col(hex);
    if crate::theme::LIGHT.get() { c } else { crate::theme::calmer(c, 0.13) }
}

pub(super) fn fade(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a: c.a * a, ..c }
}

pub(super) const RED: u32 = 0xFF453A;
pub(super) const ORANGE: u32 = 0xFF9F0A;
pub(super) const GREEN: u32 = 0x30D158;
pub(super) const BLUE: u32 = 0x0A84FF;
pub(super) const TEAL: u32 = 0x40C8E0;
pub(super) const VIOLET: u32 = 0xBF5AF2;

/// Rounded-cap stroke along `pts` (pixels); `close` fills the shape instead.
pub(super) fn path(pts: &[(f32, f32)], thick: f32, c: D2D1_COLOR_F, close: bool) {
    if let Some(g) = shape(pts, close) {
        // SAFETY: between BeginDraw and EndDraw, with a closed geometry owned here.
        unsafe { stroke_or_fill(&g, thick, c, close) };
    }
}

/// The geometry of a line, or of the area it encloses.
fn shape(pts: &[(f32, f32)], close: bool) -> Option<ID2D1PathGeometry> {
    if pts.len() < 2 {
        return None;
    }
    let f = D2D.borrow().as_ref().cloned()?;
    // SAFETY: COM objects owned here; the sink is closed before the geometry is used.
    unsafe {
        let g = f.CreatePathGeometry().ok()?;
        let k = g.Open().ok()?;
        k.BeginFigure(Vector2 { X: pts[0].0, Y: pts[0].1 }, if close { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
        for p in &pts[1..] {
            k.AddLine(Vector2 { X: p.0, Y: p.1 });
        }
        k.EndFigure(if close { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
        let _ = k.Close();
        Some(g)
    }
}

unsafe fn stroke_or_fill(g: &ID2D1PathGeometry, thick: f32, c: D2D1_COLOR_F, fill: bool) {
    set_color(c, 1.0);
    let (rt, br) = (RT.borrow().as_ref().cloned(), BR.borrow().as_ref().cloned());
    if let (Some(rt), Some(br)) = (rt, br) {
        if fill {
            rt.FillGeometry(g, &br, None::<&ID2D1Brush>);
        } else if let Some(ss) = round_ends() {
            rt.DrawGeometry(g, &br, thick, &ss);
        }
    }
}

/// Arc in degrees, clockwise from 12 o'clock.
pub(super) fn arc(cx: f32, cy: f32, r: f32, from: f32, sweep: f32, thick: f32, c: D2D1_COLOR_F) {
    let n = ((sweep.abs() / 5.0).ceil() as usize).max(2);
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|i| {
            let a = (from + sweep * i as f32 / n as f32 - 90.0).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    path(&pts, thick, c, false);
}

pub(super) fn disc(cx: f32, cy: f32, r: f32, c: D2D1_COLOR_F) {
    fill_rr(cx - r, cy - r, cx + r, cy + r, r, c, 1.0);
}

/// Ring with a track and soft accent halo; `v` runs 0..1.
pub(super) fn gauge(cx: f32, cy: f32, r: f32, v: f32, thick: f32, c: D2D1_COLOR_F) {
    arc(cx, cy, r, 0.0, 360.0, thick, fade(c, 0.16));
    if v > 0.004 {
        let sweep = 360.0 * v.min(1.0);
        arc(cx, cy, r, 0.0, sweep, thick + sf(2.5), fade(c, 0.16));
        arc(cx, cy, r, 0.0, sweep, thick, c);
    }
}

/// A line one screen pixel high at `y`, on whole pixels, so that it is sharp at every display scale.
pub(super) fn hairline(l: f32, y: f32, r: f32, c: D2D1_COLOR_F) {
    let y = y.round();
    fill_rr(l, y, r, y + 1.0, 0.0, c, 1.0);
}

/// The one-pixel edge around a card of `w` x `h`, on whole pixels.
pub(super) fn rim(w: f32, h: f32, rad: f32, c: D2D1_COLOR_F, mul: f32) {
    stroke_rr(0.5, 0.5, w - 0.5, h - 0.5, (rad - 0.5).max(0.0), c, mul, 1.0);
}

/// How many values a graph shows.
const GRAPH_LEN: usize = 48;

/// Filled line graph inside `r` (pixels) with subtle grid guides and live endpoint dot; `max` is the top of the scale.
pub(super) fn graph(r: [f32; 4], v: &[f32], max: f32, c: D2D1_COLOR_F) {
    let h = r[3] - r[1];
    for frac in [0.25f32, 0.5, 0.75] {
        hairline(r[0], r[3] - h * frac, r[2], fade(c, 0.10));
    }
    hairline(r[0], r[3] - 1.0, r[2], fade(c, 0.25));
    let v = &v[v.len().saturating_sub(GRAPH_LEN)..];
    if v.len() < 2 {
        return;
    }
    let mut pts = [(0.0f32, 0.0f32); GRAPH_LEN + 2];
    let n = line_points(r, v, GRAPH_LEN, max, &mut pts);
    path(&pts[..n + 2], 0.0, fade(c, 0.24), true);
    path(&pts[..n], sf(2.0), c, false);
    let (lx, ly) = pts[n - 1];
    disc(lx, ly, sf(4.2), fade(c, 0.26));
    disc(lx, ly, sf(2.4), c);
}

/// A line over its own range, filling the box.
pub(super) fn spark(r: [f32; 4], v: &[f32], c: D2D1_COLOR_F) {
    if v.len() < 2 {
        return;
    }
    let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |a, x| (a.0.min(*x), a.1.max(*x)));
    let span = (hi - lo).max(hi.abs() * 1e-6).max(f32::MIN_POSITIVE);
    let at = |i: usize, y: f32| (r[0] + (r[2] - r[0]) * i as f32 / (v.len() - 1) as f32, r[3] - (r[3] - r[1]) * (y - lo) / span);
    let line: Vec<(f32, f32)> = v.iter().enumerate().map(|(i, y)| at(i, *y)).collect();
    path(&line, sf(1.6), c, false);
}
