//! The contrast themes of Windows in what the shell draws. `drawing` passes every shape and every word through here, so
//! that a feature needs no colors of its own for it. Without a contrast theme this is one look at a flag.

use std::cell::{Cell, RefCell};

use aether_core::contrast::{Contrast, Shape};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

thread_local! {
    static NOW: Cell<Option<Contrast>> = const { Cell::new(None) };
    /// What lies on the picture that is being drawn, the last one on top.
    static BELOW: RefCell<Vec<([f32; 4], D2D1_COLOR_F)>> = const { RefCell::new(Vec::new()) };
}

fn ask() -> Option<Contrast> {
    aether_core::contrast::dark().and_then(|_| aether_core::contrast::now())
}

/// Takes the colors of Windows. Only `theme` does it, on the thread that draws.
pub(crate) fn load() {
    NOW.set(ask());
}

/// Whether Windows has other colors now than the ones the shell draws with.
pub fn changed() -> bool {
    ask() != NOW.get()
}

/// The colors of the contrast theme, if there is one.
pub fn now() -> Option<Contrast> {
    NOW.get()
}

/// A new picture.
pub(crate) fn begin() {
    if NOW.get().is_some() {
        BELOW.with_borrow_mut(Vec::clear);
    }
}

fn below(h: &Contrast, [l, t, r, b]: [f32; 4]) -> D2D1_COLOR_F {
    let (x, y) = ((l + r) / 2.0, (t + b) / 2.0);
    let hit = |p: &&([f32; 4], D2D1_COLOR_F)| x >= p.0[0] && x < p.0[2] && y >= p.0[1] && y < p.0[3];
    BELOW.with_borrow(|v| v.iter().rev().find(hit).map_or(h.ground, |p| p.1))
}

/// What becomes of a filled shape. `at` = its place on the picture, `line` is the thickness up to which it is only a line.
pub(crate) fn shape(h: &Contrast, at: [f32; 4], c: D2D1_COLOR_F, line: f32) -> Shape {
    let thin = (at[2] - at[0]).min(at[3] - at[1]) <= line;
    let s = h.shape(c, h.ground, below(h, at), thin);
    if let Shape::Plain(c) | Shape::Framed(c, _) = s {
        BELOW.with_borrow_mut(|v| v.push((at, c)));
    }
    s
}

/// The color of a word or a sign in this place on the picture.
pub(crate) fn ink(c: D2D1_COLOR_F, at: [f32; 4]) -> D2D1_COLOR_F {
    NOW.get().map_or(c, |h| h.ink_on(below(&h, at)))
}

/// The color of an edge. Shadows and edges nobody sees are left out.
pub(crate) fn edge(c: D2D1_COLOR_F) -> D2D1_COLOR_F {
    match NOW.get() {
        None => c,
        Some(_) if c.a < 0.02 || c.a < 0.5 && c.r + c.g + c.b < 0.1 => D2D1_COLOR_F { a: 0.0, ..c },
        Some(h) => h.line(c),
    }
}
