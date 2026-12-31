//! Edit Desktop: its frame, top bar and tools.

use aether_core::canvas::{Canvas, Color as Ink, Font, Rect as CR};
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE};
use super::bar::bar_here;
use super::bar_edit::bar_drag_note;
use super::bar_shelf::SEC_BAR;
use super::desktop_menu::{CMD_DESK_PRESET_MIN, CMD_DESK_PRESET_POWER, CMD_DESK_PRESET_PROD};
use super::history::desk_now;
use super::stage::Pose;
use super::state::WG;
use super::studio_layout::{StudioHit, studio_layout_full, studio_layout_now, studio_offset_rect};
use super::studio_library::studio_library;
use super::studio_props::studio_props;

/// Colors, fonts, and controls of the Studio, and the places that can be clicked.
pub(super) struct Pen<'a> {
    pub(super) c: &'a Canvas,
    pub(super) k: f32,
    /// 0..1 while the Studio opens or closes.
    pub(super) ease: f32,
    pub(super) dark: bool,
    pub(super) accent: Ink,
    /// Letters on the accent color.
    pub(super) on: Ink,
    pub(super) panel: Ink,
    pub(super) card: Ink,
    pub(super) chip: Ink,
    pub(super) chip_hot: Ink,
    pub(super) line: Ink,
    pub(super) title: Font,
    pub(super) strong: Font,
    pub(super) text: Font,
    pub(super) small: Font,
    /// The same in the middle of their place.
    pub(super) m_strong: Font,
    pub(super) m_small: Font,
    pub(super) glyph: Font,
    pub(super) g_big: Font,
    pub(super) hover: Option<StudioHit>,
    pub(super) hits: RefCell<Vec<(CR, StudioHit)>>,
    /// What scrolls can only be clicked between these heights.
    pub(super) view: Cell<(f32, f32)>,
}

const STUDIO_RED: Ink = Ink { r: 0.87, g: 0.27, b: 0.30, a: 1.0 };

pub(super) fn studio_box(left: f32, top: f32, w: f32, h: f32) -> CR {
    CR { left, top, right: left + w, bottom: top + h }
}

impl<'a> Pen<'a> {
    pub(super) fn new(c: &'a Canvas, k: f32, ease: f32) -> Self {
        let dark = !LIGHT.get();
        let gray = |v: f32, blue: f32, a: f32| Ink { r: v, g: v + blue * 0.35, b: v + blue, a: a * ease };
        let p = PALETTE.borrow().accent;
        let accent = Ink { r: p.r, g: p.g, b: p.b, a: 1.0 };
        let bright = 0.299 * accent.r + 0.587 * accent.g + 0.114 * accent.b > 0.62;
        let words = |size: f32, weight: i32, mid: bool| Font::new("Segoe UI Variable Text", size, weight, mid, k);
        let signs = |size: f32| Font::new("Segoe Fluent Icons", size, 400, true, k);
        Pen {
            c,
            k,
            ease,
            dark,
            accent,
            on: if bright { Ink { r: 0.06, g: 0.07, b: 0.10, a: ease } } else { Ink { r: 1.0, g: 1.0, b: 1.0, a: ease } },
            panel: if dark { gray(0.105, 0.030, 0.94) } else { gray(0.975, 0.017, 0.95) },
            card: if dark { gray(0.155, 0.043, 0.95) } else { gray(0.995, 0.005, 0.98) },
            chip: if dark { gray(0.185, 0.053, 0.95) } else { gray(0.915, 0.035, 0.98) },
            chip_hot: if dark { gray(0.245, 0.067, 0.98) } else { gray(0.855, 0.055, 0.98) },
            line: if dark { Ink { r: 1.0, g: 1.0, b: 1.0, a: 0.12 * ease } } else { Ink { r: 0.07, g: 0.09, b: 0.14, a: 0.12 * ease } },
            title: Font::new("Segoe UI Variable Display", 16.0, 600, false, k),
            strong: words(12.0, 600, false),
            text: words(12.0, 400, false),
            small: words(11.0, 400, false),
            m_strong: words(12.0, 600, true),
            m_small: words(11.5, 400, true),
            glyph: signs(12.0),
            g_big: signs(18.0),
            hover: WG.studio.borrow().hover.clone(),
            hits: RefCell::new(Vec::with_capacity(96)),
            view: Cell::new((0.0, f32::MAX)),
        }
    }

    pub(super) fn ink(&self, a: f32) -> Ink {
        if self.dark { Ink { r: 1.0, g: 1.0, b: 1.0, a: a * self.ease } } else { Ink { r: 0.07, g: 0.09, b: 0.14, a: a * self.ease } }
    }

    pub(super) fn acc(&self, a: f32) -> Ink {
        Ink { a: a * self.ease, ..self.accent }
    }

    pub(super) fn red(&self, a: f32) -> Ink {
        Ink { a: a * self.ease, ..STUDIO_RED }
    }

    pub(super) fn hot(&self, h: &StudioHit) -> bool {
        self.hover.as_ref() == Some(h)
    }

    /// `r` does something when it is clicked.
    pub(super) fn hit(&self, r: CR, h: StudioHit) {
        let (top, bottom) = self.view.get();
        let r = CR { top: r.top.max(top), bottom: r.bottom.min(bottom), ..r };
        if r.bottom > r.top {
            self.hits.borrow_mut().push((r, h));
        }
    }

    /// Is any of it to be seen?
    pub(super) fn seen(&self, top: f32, bottom: f32) -> bool {
        let v = self.view.get();
        bottom > v.0 && top < v.1
    }

    pub(super) fn words(&self, s: &str, f: &Font, r: CR, c: Ink) {
        self.c.text(s, f, r, c);
    }

    /// For the fonts that stand in the middle.
    pub(super) fn mid(&self, s: &str, f: &Font, r: CR, c: Ink) {
        self.c.text(s, f, r, c);
    }

    pub(super) fn sheet(&self, r: CR) {
        self.c.fill(r, 14.0, self.panel);
        self.c.stroke(r, 14.0, self.line, 1.0);
    }

    /// A button with words; `on` = it is the chosen one.
    pub(super) fn button(&self, r: CR, label: &str, on: bool, h: StudioHit) {
        let hot = self.hot(&h);
        self.c.fill(r, 8.0, if on { self.acc(if hot { 0.88 } else { 1.0 }) } else if hot { self.chip_hot } else { self.chip });
        self.mid(label, &self.m_small, CR { left: r.left + 4.0, right: r.right - 4.0, ..r }, if on { self.on } else { self.ink(0.9) });
        self.hit(r, h);
    }

    /// A button that takes something away.
    pub(super) fn button_red(&self, r: CR, label: &str, h: StudioHit) {
        self.c.fill(r, 8.0, self.red(if self.hot(&h) { 0.30 } else { 0.14 }));
        self.mid(label, &self.m_small, CR { left: r.left + 4.0, right: r.right - 4.0, ..r }, if self.dark { Ink { r: 1.0, g: 0.62, b: 0.64, a: self.ease } } else { self.red(1.0) });
        self.hit(r, h);
    }

    /// Buttons beside each other over the whole width; returns where the next thing begins.
    pub(super) fn row(&self, x0: f32, x1: f32, y: f32, items: &[(&str, StudioHit, bool)]) -> f32 {
        let (gap, n) = (6.0, items.len().max(1) as f32);
        let w = (x1 - x0 - gap * (n - 1.0)) / n;
        for (i, (label, h, red)) in items.iter().enumerate() {
            let r = studio_box(x0 + i as f32 * (w + gap), y, w, 30.0);
            if *red {
                self.button_red(r, label, h.clone());
            } else {
                self.button(r, label, false, h.clone());
            }
        }
        y + 30.0
    }

    /// Text over as many lines as it needs; returns where it ends.
    pub(super) fn note(&self, s: &str, x0: f32, x1: f32, mut y: f32, c: Ink) -> f32 {
        let all = crate::lang::tr(s).into_owned();
        let mut row = String::new();
        let put = |row: &str, y: &mut f32| {
            if !row.is_empty() {
                self.words(row, &self.small, CR { left: x0, top: *y, right: x1 + 2.0, bottom: *y + 16.0 }, c);
                *y += 16.0;
            }
        };
        // Chinese has no spaces: there a line may break after every sign.
        let pieces: Vec<String> = if all.contains(' ') { all.split_inclusive(' ').map(String::from).collect() } else { all.chars().map(String::from).collect() };
        for piece in pieces {
            let next = format!("{row}{piece}");
            if !row.is_empty() && self.c.text_w(next.trim_end(), &self.small) > x1 - x0 {
                put(row.trim_end(), &mut y);
                row = piece;
            } else {
                row = next;
            }
        }
        put(row.trim_end(), &mut y);
        y
    }

    /// The thin mark that shows how far a list is scrolled.
    pub(super) fn scroll_mark(&self, right: f32, top: f32, bottom: f32, scroll: f32, most: f32) {
        if most <= 1.0 {
            return;
        }
        let view = bottom - top;
        let h = (view * view / (view + most)).clamp(28.0, view.max(28.0));
        let y = top + (view - h) * (scroll / most).clamp(0.0, 1.0);
        self.c.fill(CR { left: right - 6.0, top: y, right: right - 3.0, bottom: y + h }, 1.5, self.ink(0.3));
    }
}

pub(super) fn studio_paint(c: &Canvas, w: f32, h: f32, k: f32, now: Pose, mon: RECT, leaving: bool) {
    c.backdrop(!LIGHT.get());
    let (open, left, right) = {
        let st = WG.studio.borrow();
        (st.open_anim, st.left_anim, st.right_anim)
    };
    let soft = |v: f32| 1.0 - (1.0 - v.clamp(0.0, 1.0)).powi(3);
    let ease = if leaving { open.clamp(0.0, 1.0) } else { soft(open) };
    if ease <= 0.01 {
        return;
    }
    let pen = Pen::new(c, k, ease);
    let lay = studio_layout_now(w, h);
    let full = studio_layout_full(w, h);
    studio_top_bar(&pen, studio_offset_rect(lay.top, 0.0, (ease - 1.0) * 56.0));
    if left > 0.01 {
        let r = studio_offset_rect(full.left, (soft(left) - 1.0) * (full.left.right + 22.0), 0.0);
        pen.sheet(r);
        studio_library(&pen, r);
        pen.view.set((0.0, f32::MAX));
        pen.hit(CR { left: r.right - 4.0, right: r.right + 7.0, ..r }, StudioHit::Grip(true));
    }
    if right > 0.01 {
        let r = studio_offset_rect(full.right, (1.0 - soft(right)) * (w - full.right.left + 22.0), 0.0);
        pen.sheet(r);
        studio_props(&pen, r);
        pen.view.set((0.0, f32::MAX));
        pen.hit(CR { left: r.left - 7.0, right: r.left + 4.0, ..r }, StudioHit::Grip(false));
    }
    if !leaving {
        studio_frame(&pen, now, &mon);
        studio_tools(&pen, lay.footer);
    }
    let hits = pen.hits.into_inner();
    WG.studio.borrow_mut().hits = hits;
}

/// What is edited, what just happened, and the way back.
fn studio_top_bar(pen: &Pen, r: CR) {
    pen.c.fill(r, 0.0, pen.panel);
    pen.c.line(r.left, r.bottom - 1.0, r.right, r.bottom - 1.0, pen.line, 1.0);
    let bar = WG.shelf.section.get() == SEC_BAR;
    let mut x = r.left + 10.0;
    let mut kinds = vec![("\u{F246}", "Widgets", StudioHit::ModeWidgets, !bar)];
    if bar_here() {
        kinds.push(("\u{E7C4}", "Taskbar", StudioHit::ModeTaskbar, bar));
    }
    let wide: f32 = kinds.iter().map(|q| pen.c.text_w(q.1, &pen.strong) + 48.0).sum();
    pen.c.fill(studio_box(x - 3.0, r.top + 6.0, wide + 6.0, 36.0), 10.0, pen.chip);
    for (sign, label, hit, on) in kinds {
        let q = studio_box(x, r.top + 9.0, pen.c.text_w(label, &pen.strong) + 48.0, 30.0);
        if on || pen.hot(&hit) {
            pen.c.fill(q, 8.0, if on { pen.acc(1.0) } else { pen.chip_hot });
        }
        let ink = if on { pen.on } else { pen.ink(0.9) };
        pen.mid(sign, &pen.glyph, studio_box(q.left + 8.0, q.top, 20.0, 30.0), ink);
        pen.words(label, &pen.strong, CR { left: q.left + 32.0, ..q }, ink);
        pen.hit(q, hit);
        x = q.right;
    }

    let (undo, redo) = {
        let h = WG.history.borrow();
        (h.can_undo(&desk_now()), h.can_redo())
    };
    let mut rx = r.right - 10.0;
    for (sign, label, hit, on, can) in [
        ("", "Done", StudioHit::Done, true, true),
        ("", "Cancel", StudioHit::Cancel, false, true),
        ("", "Layouts", StudioHit::Layouts, false, true),
        ("\u{E7A6}", "", StudioHit::Redo, false, redo),
        ("\u{E7A7}", "", StudioHit::Undo, false, undo),
    ] {
        let bw = if label.is_empty() { 34.0 } else { pen.c.text_w(label, &pen.strong) + 30.0 };
        let q = studio_box(rx - bw, r.top + 8.0, bw, 32.0);
        let hot = can && pen.hot(&hit);
        pen.c.fill(q, 8.0, if on { pen.acc(if hot { 0.88 } else { 1.0 }) } else if hot { pen.chip_hot } else { pen.chip });
        let ink = if on { pen.on } else { pen.ink(if can { 0.92 } else { 0.32 }) };
        if label.is_empty() {
            pen.mid(sign, &pen.glyph, q, ink);
        } else {
            pen.mid(label, &pen.m_strong, q, ink);
        }
        if can {
            pen.hit(q, hit);
        }
        rx = q.left - 6.0;
    }

    let said = WG.shelf.note.borrow().clone();
    let t = if let Some(m) = bar_drag_note() {
        m.to_string()
    } else if !said.is_empty() {
        said
    } else if bar {
        "Click a part to change it, drag it to move it. Tab and the arrow keys do the same".into()
    } else {
        "Click a widget to change it, drag it to move it. Tab and the arrow keys do the same".into()
    };
    pen.words(&t, &pen.text, CR { left: x + 18.0, right: rx - 10.0, ..r }, pen.ink(0.72));
}

/// The edge of the live desktop. The desktop itself is a picture that Windows puts on top.
fn studio_frame(pen: &Pen, now: Pose, mon: &RECT) {
    let k = pen.k;
    let r = studio_box(
        (now.0 - mon.left as f32) / k,
        (now.1 - mon.top as f32) / k,
        (mon.right - mon.left) as f32 * now.2 / k,
        (mon.bottom - mon.top) as f32 * now.2 / k,
    );
    let out = |d: f32| CR { left: r.left - d, top: r.top - d, right: r.right + d, bottom: r.bottom + d };
    for (d, a) in [(7.0, 0.04), (4.5, 0.07)] {
        pen.c.stroke(out(d), 8.0 + d, pen.ink(a), 2.0);
    }
    let carried = WG.shelf.drag.get() >= 0 || WG.bar.drag.borrow().is_some();
    pen.c.stroke(out(1.5), 4.0, pen.acc(if carried { 1.0 } else { 0.6 }), if carried { 2.6 } else { 1.6 });
}

/// The row below the desktop, and the ready-made layouts above it when they are asked for.
fn studio_tools(pen: &Pen, r: CR) {
    let (library, properties, presets, folded) = {
        let st = WG.studio.borrow();
        (st.left_open, st.right_open, st.presets_open, st.bottom_collapsed)
    };
    let mid = (r.left + r.right) / 2.0;
    if folded {
        let q = CR { left: mid - 34.0, top: r.bottom - 22.0, right: mid + 34.0, bottom: r.bottom };
        pen.c.fill(q, 11.0, if pen.hot(&StudioHit::ToggleBottomDock) { pen.chip_hot } else { pen.panel });
        pen.mid("\u{E70E}", &pen.glyph, q, pen.ink(0.8));
        return pen.hit(q, StudioHit::ToggleBottomDock);
    }
    if presets {
        studio_presets(pen, CR { bottom: r.bottom - 46.0, ..r });
    }
    let snap = WG.board.borrow().config.snap_to_grid;
    let items = [
        ("Library", StudioHit::ToggleLeftDrawer, library),
        ("Snap to grid", StudioHit::ToggleSnapGrid, snap),
        ("Presets", StudioHit::TogglePresetsPopover, presets),
        ("Wallpaper", StudioHit::OpenWallpaper, false),
        ("Notch", StudioHit::OpenNotchEdit, false),
        ("Properties", StudioHit::ToggleRightDrawer, properties),
    ];
    let widths: Vec<f32> = items.iter().map(|i| pen.c.text_w(i.0, &pen.m_small) + 26.0).collect();
    // On a narrow screen the last ones are left out; everything here is somewhere else too.
    let mut n = items.len();
    let whole = |n: usize| widths[..n].iter().sum::<f32>() + 6.0 * n as f32 + 42.0;
    while n > 1 && whole(n) > r.right - r.left {
        n -= 1;
    }
    let q = CR { left: mid - whole(n) / 2.0, top: r.bottom - 40.0, right: mid + whole(n) / 2.0, bottom: r.bottom };
    pen.sheet(q);
    let mut x = q.left + 6.0;
    for ((label, hit, on), w) in items.into_iter().zip(&widths).take(n) {
        pen.button(studio_box(x, q.top + 6.0, *w, 28.0), label, on, hit);
        x += w + 6.0;
    }
    let fold = studio_box(x, q.top + 6.0, 28.0, 28.0);
    if pen.hot(&StudioHit::ToggleBottomDock) {
        pen.c.fill(fold, 8.0, pen.chip_hot);
    }
    pen.mid("\u{E70D}", &pen.glyph, fold, pen.ink(0.7));
    pen.hit(fold, StudioHit::ToggleBottomDock);
}

/// Ready-made layouts, each with a small sketch.
fn studio_presets(pen: &Pen, r: CR) {
    let items = [
        ("Minimal", StudioHit::QuickPreset(CMD_DESK_PRESET_MIN)),
        ("Productivity", StudioHit::QuickPreset(CMD_DESK_PRESET_PROD)),
        ("Power user", StudioHit::QuickPreset(CMD_DESK_PRESET_POWER)),
    ];
    let w = 116.0f32.min((r.right - r.left - 40.0) / 3.0);
    let whole = w * 3.0 + 28.0;
    let x0 = (r.left + r.right - whole) / 2.0;
    let q = studio_box(x0, r.bottom - 84.0, whole, 84.0);
    pen.sheet(q);
    for (i, (label, hit)) in items.into_iter().enumerate() {
        let p = studio_box(q.left + 8.0 + i as f32 * (w + 6.0), q.top + 8.0, w, 68.0);
        pen.c.fill(p, 9.0, if pen.hot(&hit) { pen.chip_hot } else { pen.card });
        let m = CR { left: p.left + 14.0, top: p.top + 8.0, right: p.right - 14.0, bottom: p.top + 44.0 };
        pen.c.fill(m, 4.0, pen.chip);
        let tile = |l: f32, t: f32, w: f32, h: f32, c: Ink| pen.c.fill(studio_box(m.left + l, m.top + t, w, h), 2.0, c);
        let mw = m.right - m.left;
        tile(mw * 0.3, 31.0, mw * 0.4, 3.0, pen.acc(0.95));
        tile(mw - 24.0, 5.0, 19.0, 9.0, pen.ink(0.35));
        if i > 0 {
            tile(mw - 24.0, 17.0, 19.0, 10.0, pen.ink(0.35));
            tile(5.0, 5.0, 20.0, 12.0, pen.ink(0.35));
        }
        if i > 1 {
            tile(5.0, 20.0, 20.0, 7.0, pen.ink(0.35));
            tile(mw * 0.5 - 11.0, 5.0, 22.0, 9.0, pen.ink(0.35));
        }
        pen.mid(label, &pen.m_small, CR { top: p.top + 46.0, bottom: p.bottom - 2.0, ..p }, pen.ink(0.9));
        pen.hit(p, hit);
    }
}
