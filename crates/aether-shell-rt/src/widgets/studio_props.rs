//! Edit Desktop: the settings of what is chosen, on the right.

use aether_core::canvas::{Color as Ink, Rect as CR};
use aether_schema::widget_catalog::BUILTIN_WIDGETS;
use aether_ui::dock_picture::{DockLook, dock_picture, dock_wallpaper};
use aether_widget_sdk::{WidgetBoard, WidgetCorners, WidgetStyle, WidgetSurface};
use crate::bar::{MODE_DOCK, MODE_SPLIT};
use crate::bar_fields::{At, FIELDS, Field, Kind, field};
use crate::bar_plan::{Part, Setup};
use crate::dock_style::{self, DockStyle};
use super::bar_edit::{bar_fits, bar_note, bar_save, bar_setup, bar_show};
use super::bar_shelf::SEC_BAR;
use super::board::widgets_save;
use super::history::wg_kind;
use super::designs::{design_size, designs_of};
use super::place::{card_size, shown_scale, sizes_of, wg_set_design, wg_set_size};
use super::refresh::invalidate_widget_by_id;
use super::stage::stage_changed;
use super::state::WG;
use super::studio_layout::{
    STUDIO_SWATCHES, StudioHit, studio_active_widget_ids, studio_ensure_selected, studio_repaint, studio_title_for_id,
};
use super::studio_library::{studio_list, studio_list_end};
use super::studio_paint::{Pen, studio_box};
use super::studio_shots::part_picture;

/// What on the taskbar the properties belong to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Focus {
    Bar,
    /// The upper bar of "Top bar and dock".
    Top,
    Part(Part),
}

/// A dock style in the list.
pub(super) struct StyleCard {
    pub(super) style: DockStyle,
    /// Saved by the user; its folder.
    pub(super) own: Option<std::path::PathBuf>,
}

/// Options of a widget, with the same kinds of rows as the taskbar.
static WIDGET_FIELDS: [(&str, &str, Kind); 16] = [
    // Every widget has its own designs: `studio_kind` puts them in.
    ("w.design", "Design", Kind::Choice(&[])),
    ("w.surface", "Background", Kind::Choice(&["Glass", "Tinted", "Solid", "Frameless", "Outline"])),
    ("w.size", "Layout", Kind::Choice(&["Usual", "Small", "Medium", "Large"])),
    ("w.scale", "Size", Kind::Range { min: 70, max: 180, step: 5, unit: "%" }),
    ("w.font", "Text size", Kind::Range { min: 80, max: 130, step: 5, unit: "%" }),
    ("w.letters", "Letters", Kind::Choice(&["Usual", "Narrow", "Monospace"])),
    ("w.opacity", "Opacity", Kind::Range { min: 0, max: 100, step: 5, unit: "%" }),
    ("w.corners", "Corners", Kind::Choice(&["Sharp", "Medium", "Rounded", "Soft"])),
    ("w.accent", "Accent color", Kind::Color),
    ("w.border", "Border", Kind::Switch),
    ("w.shadow", "Shadow", Kind::Switch),
    ("w.24h", "24-hour", Kind::Switch),
    ("w.seconds", "Seconds", Kind::Switch),
    ("w.date", "Date", Kind::Switch),
    ("w.weather", "Show the weather", Kind::Switch),
    ("w.hide", "Hide without music", Kind::Switch),
];

pub(super) fn studio_kind(key: &str) -> Option<Kind> {
    if key == "w.design" {
        return Some(Kind::Choice(studio_ensure_selected().map_or(&[], |id| designs_of(&id))));
    }
    WIDGET_FIELDS.iter().find(|f| f.0 == key).map(|f| f.2).or_else(|| field(key).map(|f| f.kind))
}

/// Value of an option now. -1 = no color of its own.
pub(super) fn studio_value(key: &str) -> i32 {
    if !key.starts_with("w.") {
        return field(key).map_or(0, |f| f.get(&bar_setup()));
    }
    let Some(id) = studio_ensure_selected() else { return 0 };
    let board = WG.board.borrow();
    let pl = board.get(&id);
    let st = pl.map_or_else(WidgetStyle::default, |p| p.style);
    match key {
        "w.surface" => match st.surface {
            WidgetSurface::Glass => 0,
            WidgetSurface::Tinted => 1,
            WidgetSurface::Solid => 2,
            WidgetSurface::Transparent => 3 + st.border as i32,
        },
        "w.design" => st.design as i32,
        "w.weather" => st.weather as i32,
        "w.hide" => st.hide_idle as i32,
        "w.size" => pl.map_or(0, |p| p.size as i32),
        "w.scale" => (pl.map_or(1.0, shown_scale) * 100.0).round() as i32,
        "w.font" => st.font_scale.clamp(80, 130) as i32,
        "w.letters" => st.letters as i32,
        "w.opacity" => st.clamped_opacity() as i32,
        "w.corners" => match st.corners {
            WidgetCorners::Sharp => 0,
            WidgetCorners::Medium => 1,
            WidgetCorners::Rounded => 2,
            WidgetCorners::Soft => 3,
        },
        "w.accent" => st.accent_rgb.map_or(-1, |v| v as i32),
        "w.border" => st.border as i32,
        "w.shadow" => st.shadow as i32,
        "w.24h" => st.flip_24h as i32,
        "w.seconds" => st.flip_seconds as i32,
        "w.date" => st.flip_date as i32,
        _ => 0,
    }
}

fn studio_put_widget(key: &str, v: i32, keep: bool) {
    let Some(id) = studio_ensure_selected() else { return };
    if key == "w.size" {
        return wg_set_size(&id, v.clamp(0, 3) as u8);
    }
    if key == "w.design" {
        return wg_set_design(&id, v.clamp(0, 9) as u8);
    }
    {
        let mut b = WG.board.borrow_mut();
        let pl = b.ensure(&id, true);
        let (st, on) = (&mut pl.style, v != 0);
        match key {
            "w.surface" => {
                st.surface = [WidgetSurface::Glass, WidgetSurface::Tinted, WidgetSurface::Solid, WidgetSurface::Transparent, WidgetSurface::Transparent][v.clamp(0, 4) as usize];
                if v >= 3 {
                    st.border = v == 4;
                }
            }
            "w.scale" => pl.scale = WidgetBoard::clamp_scale(v as f32 / 100.0),
            "w.font" => st.font_scale = v.clamp(80, 130) as u8,
            "w.letters" => st.letters = v.clamp(0, 2) as u8,
            "w.opacity" => st.opacity = v.clamp(0, 100) as u8,
            "w.corners" => st.corners = [WidgetCorners::Sharp, WidgetCorners::Medium, WidgetCorners::Rounded, WidgetCorners::Soft][v.clamp(0, 3) as usize],
            "w.accent" => st.accent_rgb = u32::try_from(v).ok(),
            "w.border" => st.border = on,
            "w.shadow" => st.shadow = on,
            "w.24h" => st.flip_24h = on,
            "w.seconds" => st.flip_seconds = on,
            "w.date" => st.flip_date = on,
            "w.weather" => st.weather = on,
            "w.hide" => st.hide_idle = on,
            _ => {}
        }
    }
    crate::hooks::relayout();
    invalidate_widget_by_id(&id);
    if keep {
        widgets_save();
    }
}

/// Another arrangement for the taskbar, unless it would no longer have room. False = it stays as it was.
pub(super) fn studio_try_bar(b: &Setup) -> bool {
    let was = bar_setup();
    if *b == was {
        return true;
    }
    // With very many open apps it can be too full already; then this change is not to blame.
    let had_room = bar_fits();
    bar_show(b);
    if had_room && !bar_fits() {
        bar_show(&was);
        bar_note("No room left on the taskbar");
        return false;
    }
    true
}

/// Gives an option a value. `keep` = false while a slider is still held: it is shown but not written yet.
pub(super) fn studio_put(key: &str, v: i32, keep: bool) {
    if key.starts_with("w.") {
        studio_put_widget(key, v, keep);
    } else if let Some(f) = field(key) {
        let mut b = bar_setup();
        f.set(&mut b, v);
        studio_try_bar(&b);
        if keep {
            bar_save(&bar_setup());
        }
    }
    stage_changed();
    studio_repaint();
}

/// Where the mouse is on a slider, as a value.
pub(super) fn studio_slide_at(key: &str, left: f32, right: f32, x: f32) -> Option<i32> {
    let Some(Kind::Range { min, max, step, .. }) = studio_kind(key) else { return None };
    let part = ((x - left) / (right - left).max(1.0)).clamp(0.0, 1.0);
    let step = step.max(1);
    let v = min + ((part * (max - min) as f32) / step as f32).round() as i32 * step;
    Some(v.clamp(min, max))
}

fn studio_words(key: &str, v: i32, unit: &str) -> String {
    match (key, unit) {
        ("barlen", _) if v == 0 => crate::lang::tr("As needed").into_owned(),
        ("barcorners", _) if v == 0 => crate::lang::tr("Square").into_owned(),
        (_, "/10") => format!("{:.1}", v as f32 / 10.0),
        (_, "ms") => format!("{:.2} s", v as f32 / 1000.0),
        _ => format!("{v}{unit}"),
    }
}

/// A column of rows, from the top down.
struct Rows<'p, 'c> {
    pen: &'p Pen<'c>,
    x0: f32,
    x1: f32,
    y: f32,
}

impl Rows<'_, '_> {
    pub(super) fn line(&self, high: f32) -> CR {
        CR { left: self.x0, top: self.y, right: self.x1, bottom: self.y + high }
    }

    pub(super) fn head(&mut self, t: &str) {
        self.y += 4.0;
        self.pen.words(t, &self.pen.strong, self.line(18.0), self.pen.acc(1.0));
        self.y += 26.0;
    }

    pub(super) fn note(&mut self, t: &str) {
        self.y = self.pen.note(t, self.x0, self.x1, self.y, self.pen.ink(0.62)) + 10.0;
    }

    /// One of a few words. As many beside each other as can be read, the rest below.
    pub(super) fn pick(&mut self, title: &str, items: &[(&str, bool, StudioHit)]) {
        let (pen, gap) = (self.pen, 5.0);
        if !title.is_empty() {
            pen.words(title, &pen.text, self.line(18.0), pen.ink(0.78));
            self.y += 22.0;
        }
        let need = items.iter().map(|i| pen.c.text_w(i.0, &pen.m_small) + 16.0).fold(30.0, f32::max);
        let (wide, n) = (self.x1 - self.x0, items.len().max(1));
        let mut cols = (((wide + gap) / (need + gap)).floor() as usize).clamp(1, n);
        // Three and one look lost; two and two don't.
        if n > cols && n % cols == 1 && cols > 2 {
            cols -= 1;
        }
        let w = (wide - gap * (cols as f32 - 1.0)) / cols as f32;
        for (i, (label, on, hit)) in items.iter().enumerate() {
            let r = studio_box(self.x0 + (i % cols) as f32 * (w + gap), self.y + (i / cols) as f32 * 33.0, w, 28.0);
            if pen.seen(r.top, r.bottom) {
                pen.button(r, label, *on, hit.clone());
            }
        }
        self.y += n.div_ceil(cols) as f32 * 33.0 + 7.0;
    }

    pub(super) fn switch(&mut self, title: &str, key: &'static str, on: bool) {
        let pen = self.pen;
        let r = self.line(30.0);
        self.y += 36.0;
        if !pen.seen(r.top, r.bottom) {
            return;
        }
        let hit = StudioHit::Set(key, !on as i32);
        if pen.hot(&hit) {
            pen.c.fill(CR { left: r.left - 6.0, right: r.right + 6.0, ..r }, 8.0, pen.chip);
        }
        pen.words(title, &pen.text, CR { right: r.right - 48.0, ..r }, pen.ink(0.88));
        let q = CR { left: r.right - 38.0, top: r.top + 5.0, right: r.right, bottom: r.top + 25.0 };
        pen.c.fill(q, 10.0, if on { pen.acc(1.0) } else { pen.chip_hot });
        let x = if on { q.right - 10.0 } else { q.left + 10.0 };
        pen.c.circle(x, q.top + 10.0, 7.0, if on { pen.on } else { pen.ink(0.75) });
        pen.hit(CR { left: r.left - 6.0, right: r.right + 6.0, ..r }, hit);
    }

    /// A slider that follows the mouse, with a button for one step at each side of the number.
    pub(super) fn slide(&mut self, title: &str, key: &'static str, v: i32) {
        let Some(Kind::Range { min, max, unit, .. }) = studio_kind(key) else { return };
        let pen = self.pen;
        let r = self.line(22.0);
        self.y += 52.0;
        if !pen.seen(r.top, r.top + 48.0) {
            return;
        }
        let words = studio_words(key, v, unit);
        let wide = pen.c.text_w(&words, &pen.m_small).max(40.0) + 10.0;
        let more = studio_box(r.right - 24.0, r.top, 24.0, 22.0);
        let value = studio_box(more.left - wide, r.top, wide, 22.0);
        let less = studio_box(value.left - 24.0, r.top, 24.0, 22.0);
        pen.words(title, &pen.text, CR { right: less.left - 6.0, ..r }, pen.ink(0.78));
        for (q, sign, by) in [(less, "\u{E738}", -1), (more, "\u{E710}", 1)] {
            let hit = StudioHit::Step(key, by);
            if pen.hot(&hit) {
                pen.c.fill(q, 6.0, pen.chip_hot);
            }
            let can = if by < 0 { v > min } else { v < max };
            pen.mid(sign, &pen.glyph, q, pen.ink(if can { 0.8 } else { 0.25 }));
            if can {
                pen.hit(q, hit);
            }
        }
        pen.mid(&words, &pen.m_small, value, pen.ink(0.95));
        let held = WG.studio.borrow().slide.is_some_and(|s| s.0 == key);
        let track = CR { left: r.left + 8.0, top: r.top + 26.0, right: r.right - 8.0, bottom: r.top + 46.0 };
        let my = track.top + 10.0;
        let x = track.left + (track.right - track.left) * ((v - min) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0);
        pen.c.fill(CR { left: r.left, top: my - 2.0, right: r.right, bottom: my + 2.0 }, 2.0, pen.chip_hot);
        pen.c.fill(CR { left: r.left, top: my - 2.0, right: x, bottom: my + 2.0 }, 2.0, pen.acc(1.0));
        let big = held || pen.hot(&StudioHit::Slide(key));
        pen.c.circle(x, my, if big { 9.0 } else { 8.0 }, if pen.dark { pen.chip_hot } else { pen.card });
        pen.c.circle(x, my, if big { 6.0 } else { 4.8 }, pen.acc(1.0));
        pen.hit(track, StudioHit::Slide(key));
    }

    pub(super) fn color(&mut self, title: &str, key: &'static str, v: i32) {
        let pen = self.pen;
        pen.words(title, &pen.text, self.line(18.0), pen.ink(0.78));
        self.y += 24.0;
        let mut x = self.x0;
        if key == "w.accent" {
            let w = pen.c.text_w("Auto", &pen.m_small) + 20.0;
            pen.button(studio_box(x, self.y, w, 26.0), "Auto", v < 0, StudioHit::Set(key, -1));
            x += w + 8.0;
        }
        let known = STUDIO_SWATCHES.iter().any(|s| *s as i32 == v);
        // A color of one's own has a place in the row too.
        let list = STUDIO_SWATCHES.iter().copied().chain((v >= 0 && !known).then_some(v as u32));
        for rgb in list {
            if x + 26.0 > self.x1 - 32.0 {
                break;
            }
            let q = studio_box(x, self.y, 26.0, 26.0);
            let hit = StudioHit::Set(key, rgb as i32);
            let part = |s: u32| ((rgb >> s) & 0xFF) as f32 / 255.0;
            let (mx, my) = (x + 13.0, self.y + 13.0);
            pen.c.circle(mx, my, 10.0, Ink { r: part(16), g: part(8), b: part(0), a: pen.ease });
            if v == rgb as i32 || pen.hot(&hit) {
                pen.c.stroke(q, 13.0, pen.ink(0.95), 1.8);
            }
            pen.hit(q, hit);
            x += 30.0;
        }
        let q = studio_box(self.x1 - 28.0, self.y, 28.0, 26.0);
        pen.c.fill(q, 7.0, if pen.hot(&StudioHit::Pick(key)) { pen.chip_hot } else { pen.chip });
        pen.mid("\u{E790}", &pen.glyph, q, pen.ink(0.9));
        pen.hit(q, StudioHit::Pick(key));
        self.y += 38.0;
    }

    pub(super) fn any(&mut self, title: &str, key: &'static str, kind: Kind, v: i32) {
        match kind {
            Kind::Switch => self.switch(title, key, v != 0),
            Kind::Choice(names) => {
                let items: Vec<_> = names.iter().enumerate().map(|(i, n)| (*n, v == i as i32, StudioHit::Set(key, i as i32))).collect();
                self.pick(title, &items);
            }
            Kind::Range { .. } => self.slide(title, key, v),
            Kind::Color => self.color(title, key, v),
        }
    }

    pub(super) fn field(&mut self, f: &'static Field, b: &Setup) {
        if f.counts(b) {
            self.any(f.title, f.key, f.kind, f.get(b));
        }
    }

    pub(super) fn fields(&mut self, at: At, b: &Setup) {
        for f in FIELDS.iter().filter(|f| f.at == at) {
            self.field(f, b);
        }
    }

    /// A choice where each one is a small screen with the taskbar on it.
    pub(super) fn screens(&mut self, f: &'static Field, b: &Setup) {
        let Kind::Choice(names) = f.kind else { return };
        if !f.counts(b) {
            return;
        }
        let pen = self.pen;
        pen.words(f.title, &pen.text, self.line(18.0), pen.ink(0.78));
        self.y += 22.0;
        let (gap, n) = (6.0, names.len());
        let cols = if (self.x1 - self.x0) / n as f32 >= 78.0 { n } else { n.div_ceil(2) };
        let w = (self.x1 - self.x0 - gap * (cols as f32 - 1.0)) / cols as f32;
        for (i, name) in names.iter().enumerate() {
            let r = studio_box(self.x0 + (i % cols) as f32 * (w + gap), self.y + (i / cols) as f32 * 72.0, w, 66.0);
            let hit = StudioHit::Set(f.key, i as i32);
            let on = f.get(b) == i as i32;
            pen.c.fill(r, 9.0, if pen.hot(&hit) { pen.chip_hot } else { pen.card });
            pen.c.stroke(r, 9.0, if on { pen.acc(1.0) } else { pen.line }, if on { 1.8 } else { 1.0 });
            let mx = (r.left + r.right) / 2.0;
            let s = CR { left: mx - 25.0, top: r.top + 8.0, right: mx + 25.0, bottom: r.top + 40.0 };
            pen.c.fill(s, 4.0, pen.chip_hot);
            let ink = if on { pen.acc(1.0) } else { pen.ink(0.7) };
            let part = |l: f32, t: f32, w: f32, h: f32| pen.c.fill(studio_box(s.left + l, s.top + t, w, h), 1.5, ink);
            if f.key == "dockside" {
                part(0.0, 0.0, 50.0, 3.0);
            }
            match (f.key, i) {
                ("barpos" | "dockside", 0) => part(11.0, 26.0, 28.0, 3.5),
                ("barpos", 1) => part(11.0, 2.5, 28.0, 3.5),
                ("barpos", 2) | ("dockside", 1) => part(2.5, 6.0, 3.5, 20.0),
                ("barpos" | "dockside", _) => part(44.0, 6.0, 3.5, 20.0),
                (_, 0) => {
                    part(3.0, 26.0, 8.0, 3.5);
                    part(14.0, 26.0, 22.0, 3.5);
                    part(39.0, 26.0, 8.0, 3.5);
                }
                (_, 1) => part(11.0, 26.0, 28.0, 3.5),
                (_, 2) => part(0.0, 28.0, 50.0, 4.0),
                _ => {
                    part(0.0, 0.0, 50.0, 3.0);
                    part(13.0, 26.0, 24.0, 3.5);
                }
            }
            pen.mid(name, &pen.m_small, CR { left: r.left + 2.0, top: r.top + 43.0, right: r.right - 2.0, bottom: r.bottom - 3.0 }, if on { pen.acc(1.0) } else { pen.ink(0.86) });
            pen.hit(r, hit);
        }
        self.y += names.len().div_ceil(cols) as f32 * 72.0 + 6.0;
    }
}

pub(super) fn studio_props(pen: &Pen, r: CR) {
    if WG.shelf.section.get() == SEC_BAR {
        studio_props_bar(pen, r);
    } else {
        studio_props_widget(pen, r);
    }
}

/// The name at the top, with a way back from a part to the whole.
fn studio_props_title(pen: &Pen, r: CR, title: &str, back: Option<StudioHit>) -> f32 {
    let mut x = r.left + 14.0;
    if let Some(hit) = back {
        let q = studio_box(r.left + 10.0, r.top + 11.0, 26.0, 26.0);
        pen.c.fill(q, 8.0, if pen.hot(&hit) { pen.chip_hot } else { pen.chip });
        pen.mid("\u{E72B}", &pen.glyph, q, pen.ink(0.9));
        pen.hit(q, hit);
        x = q.right + 10.0;
    }
    let shut = studio_box(r.right - 36.0, r.top + 12.0, 24.0, 24.0);
    if pen.hot(&StudioHit::ToggleRightDrawer) {
        pen.c.fill(shut, 7.0, pen.chip_hot);
    }
    pen.mid("\u{E711}", &pen.glyph, shut, pen.ink(0.7));
    pen.hit(shut, StudioHit::ToggleRightDrawer);
    pen.words(title, &pen.title, CR { left: x, top: r.top + 12.0, right: shut.left - 6.0, bottom: r.top + 36.0 }, pen.ink(0.96));
    r.top + 48.0
}

/// Draws what scrolls. Its height is only known afterwards; the next picture has it.
fn studio_props_list(pen: &Pen, r: CR, top: f32, bottom: f32, draw: impl FnOnce(&mut Rows)) {
    let list = CR { left: r.left + 14.0, top, right: r.right - 16.0, bottom };
    let was = WG.studio.borrow().right_max + (bottom - top);
    let at = studio_list(pen, list, was, false);
    let mut rows = Rows { pen, x0: list.left, x1: list.right, y: top - at + 2.0 };
    draw(&mut rows);
    let high = rows.y + at - top;
    studio_list_end(pen);
    let most = (high - (bottom - top)).max(0.0);
    let again = {
        let mut st = WG.studio.borrow_mut();
        let differs = (st.right_max - most).abs() > 0.5;
        st.right_max = most;
        differs
    };
    if again {
        studio_repaint();
    }
}

fn studio_props_bar(pen: &Pen, r: CR) {
    let b = bar_setup();
    let (tab, focus) = {
        let st = WG.studio.borrow();
        (st.tab, st.focus)
    };
    let whole = if matches!(b.mode, MODE_DOCK | MODE_SPLIT) { "Dock" } else { "Taskbar" };
    match focus {
        Focus::Part(p) => return studio_props_part(pen, r, p, &b),
        Focus::Top if b.mode == MODE_SPLIT => {
            let y = studio_props_title(pen, r, "Top bar", Some(StudioHit::Focus(Focus::Bar)));
            return studio_props_list(pen, r, y, r.bottom - 10.0, |rows| {
                rows.fields(At::TopBar, &b);
                rows.note("Click a part of it to change only that part.");
            });
        }
        _ => {}
    }
    let y = studio_props_title(pen, r, whole, None);
    let mut head = Rows { pen, x0: r.left + 14.0, x1: r.right - 16.0, y };
    let tabs = ["Style", "Size and place", "Magnification", "Visibility"];
    let tabs: Vec<_> = tabs.iter().enumerate().map(|(i, t)| (*t, tab as usize == i, StudioHit::Tab(i as u8))).collect();
    head.pick("", &tabs);
    pen.c.line(r.left + 14.0, head.y - 1.0, r.right - 14.0, head.y - 1.0, pen.line, 1.0);
    let foot = r.bottom - 42.0;
    studio_props_list(pen, r, head.y + 4.0, foot - 8.0, |rows| match tab {
        0 => {
            studio_styles(rows, &b);
            rows.head("Shape");
            rows.fields(At::Look, &b);
            rows.head("Color");
            rows.fields(At::Surface, &b);
        }
        1 => {
            for f in FIELDS.iter().filter(|f| f.at == At::Place) {
                if matches!(f.key, "mode" | "barpos" | "dockside") { rows.screens(f, &b) } else { rows.field(f, &b) }
            }
            rows.fields(At::Size, &b);
            if b.mode == MODE_SPLIT {
                rows.pick("", &[("Top bar", false, StudioHit::Focus(Focus::Top))]);
            }
        }
        2 => {
            rows.fields(At::Zoom, &b);
            if b.zoom != 0 {
                rows.note("Move the mouse over the dock after closing this to feel it.");
            }
        }
        _ => rows.fields(At::Hide, &b),
    });
    let q = pen.row(r.left + 14.0, r.right - 14.0, foot, &[("Add parts", StudioHit::ModeTaskbar, false), ("Reset everything", StudioHit::BarReset, true)]);
    debug_assert!(q <= r.bottom);
}

/// The styles as pictures, and what can be done with the one that is worn.
fn studio_styles(rows: &mut Rows, b: &Setup) {
    let pen = rows.pen;
    let (gap, wide) = (8.0, rows.x1 - rows.x0);
    let cols = ((wide + gap) / (138.0 + gap)).floor().clamp(2.0, 4.0);
    let w = (wide - gap * (cols - 1.0)) / cols;
    let (pic, high) = ((w * 0.5).clamp(54.0, 84.0), (w * 0.5).clamp(54.0, 84.0) + 24.0);
    let st = WG.studio.borrow();
    let mut worn_one = false;
    for (i, card) in st.styles.iter().enumerate() {
        let r = studio_box(rows.x0 + (i % cols as usize) as f32 * (w + gap), rows.y + (i / cols as usize) as f32 * (high + gap), w, high);
        let worn = !worn_one && card.style.worn(b);
        worn_one |= worn;
        if !pen.seen(r.top, r.bottom) {
            continue;
        }
        let hit = StudioHit::Style(i);
        let forget = StudioHit::StyleForget(i);
        let hot = pen.hot(&hit) || pen.hot(&forget);
        pen.c.fill(r, 10.0, if hot { pen.chip_hot } else { pen.card });
        let screen = CR { left: r.left + 3.0, top: r.top + 3.0, right: r.right - 3.0, bottom: r.top + pic };
        dock_wallpaper(pen.c, screen, pen.dark, pen.ease);
        dock_picture(pen.c, screen, &DockLook::read(|key| dock_style::value(&card.style, key)), pen.accent, pen.dark, pen.ease);
        pen.c.stroke(r, 10.0, if worn { pen.acc(1.0) } else { pen.line }, if worn { 2.0 } else { 1.0 });
        let label = CR { left: r.left + 9.0, top: r.top + pic + 1.0, right: r.right - if card.own.is_some() { 26.0 } else { 8.0 }, bottom: r.bottom - 1.0 };
        pen.words(&crate::lang::keep(&card.style.name), &pen.small, label, if worn { pen.acc(1.0) } else { pen.ink(0.9) });
        pen.hit(r, hit);
        if card.own.is_some() {
            let q = CR { left: r.right - 26.0, right: r.right - 4.0, ..label };
            let sure = st.forget == Some(i);
            pen.mid("\u{E74D}", &pen.glyph, q, if sure || pen.hot(&forget) { pen.red(1.0) } else { pen.ink(0.5) });
            pen.hit(q, forget);
        }
    }
    rows.y += (st.styles.len() as f32 / cols).ceil() * (high + gap) + 2.0;
    if let Some(name) = &st.naming {
        let r = studio_box(rows.x0, rows.y, wide, 32.0);
        pen.c.fill(r, 9.0, pen.chip);
        pen.c.stroke(r, 9.0, pen.acc(1.0), 1.4);
        let end = if name.is_empty() { 0.0 } else { pen.c.text_w(name, &pen.text) };
        pen.c.text_cursor((r.left + 10.0 + end).min(r.right - 8.0), r.top + 6.0, r.bottom - 6.0);
        let t = if name.is_empty() { crate::lang::tr("Name of the style").into_owned() } else { format!("{name}\u{258F}") };
        pen.words(&crate::lang::keep(&t), &pen.text, CR { left: r.left + 10.0, right: r.right - 8.0, ..r }, pen.ink(if name.is_empty() { 0.5 } else { 0.96 }));
        rows.y = pen.row(rows.x0, rows.x1, rows.y + 38.0, &[("Save", StudioHit::StyleKeep, false), ("Cancel", StudioHit::StyleNaming(false), false)]) + 14.0;
        return;
    }
    rows.y = pen.row(rows.x0, rows.x1, rows.y, &[("Save this look", StudioHit::StyleNaming(true), false), ("Share as a file", StudioHit::StyleShare, false)]) + 6.0;
    rows.y = pen.row(rows.x0, rows.x1, rows.y, &[("More styles in the Store", StudioHit::StyleStore, false)]) + 14.0;
}

/// Options that belong to a part but are kept with the whole taskbar.
pub(super) fn part_more(p: Part) -> &'static [&'static str] {
    match p {
        Part::Apps => &["bariconsize", "barmark", "barmarkside"],
        _ => &[],
    }
}

/// One part: how it looks now, its options, and its place.
fn studio_props_part(pen: &Pen, r: CR, p: Part, b: &Setup) {
    let y = studio_props_title(pen, r, p.info().title, Some(StudioHit::Focus(Focus::Bar)));
    let there = p.spacer() || p.stays() || b.on & p.bit() != 0;
    let foot = r.bottom - 42.0;
    studio_props_list(pen, r, y, foot - 8.0, |rows| {
        if p != Part::Apps {
            let q = studio_box(rows.x0, rows.y, rows.x1 - rows.x0, 58.0);
            pen.c.fill(q, 12.0, pen.card);
            pen.c.stroke(q, 12.0, pen.line, 1.0);
            part_picture(pen, p, CR { left: q.left + 10.0, top: q.top + 9.0, right: q.right - 10.0, bottom: q.bottom - 9.0 }, 0);
            rows.y += 72.0;
        }
        let from = rows.y;
        rows.fields(At::Part(p), b);
        for key in part_more(p) {
            if let Some(f) = field(key) {
                rows.field(f, b);
            }
        }
        if rows.y == from {
            rows.note("This part has nothing more to set.");
        }
        if p.spacer() {
            rows.note("Drag it to another place, or off the taskbar to remove it.");
        } else if there {
            rows.pick("Place", &[("Move left", false, StudioHit::PartMove(p, -1)), ("Move right", false, StudioHit::PartMove(p, 1))]);
        }
    });
    if p.spacer() {
        return;
    }
    let reset = ("Reset", StudioHit::PartReset(p), false);
    let (x0, x1) = (r.left + 14.0, r.right - 14.0);
    if p.stays() {
        pen.row(x0, x1, foot, &[reset]);
    } else if there {
        pen.row(x0, x1, foot, &[reset, ("Remove from taskbar", StudioHit::PartToggle(p), true)]);
    } else {
        pen.row(x0, x1, foot, &[("Add to taskbar", StudioHit::PartToggle(p), false)]);
    }
}

fn studio_props_widget(pen: &Pen, r: CR) {
    let Some(id) = studio_ensure_selected() else {
        let y = studio_props_title(pen, r, "Desktop", None);
        return studio_props_list(pen, r, y, r.bottom - 10.0, |rows| {
            rows.note("There are no widgets on the desktop yet. Open the library and click one, or start with a ready-made layout.");
            let y = pen.row(rows.x0, rows.x1, rows.y, &[("Open the library", StudioHit::ModeWidgets, false)]);
            let y = pen.row(rows.x0, rows.x1, y + 8.0, &[("Presets", StudioHit::TogglePresetsPopover, false)]);
            rows.y = pen.row(rows.x0, rows.x1, y + 8.0, &[("Themes and colors", StudioHit::OpenGlobalTheme, false)]);
        });
    };
    let all = studio_active_widget_ids();
    let mut y = studio_props_title(pen, r, &studio_title_for_id(&id), None);
    if all.len() > 1 {
        // The others, one after the other: also for what lies hidden behind something.
        let at = all.iter().position(|a| *a == id).unwrap_or(0) + 1;
        let q = CR { left: r.left + 14.0, top: y - 6.0, right: r.right - 14.0, bottom: y + 20.0 };
        for (b, sign, hit) in [(studio_box(q.left, q.top, 30.0, 26.0), "\u{E76B}", StudioHit::SelPrev), (studio_box(q.right - 30.0, q.top, 30.0, 26.0), "\u{E76C}", StudioHit::SelNext)] {
            pen.c.fill(b, 7.0, if pen.hot(&hit) { pen.chip_hot } else { pen.chip });
            pen.mid(sign, &pen.glyph, b, pen.ink(0.9));
            pen.hit(b, hit);
        }
        pen.mid(&crate::lang::tr(&format!("Widget {at} of {}", all.len())), &pen.m_small, CR { left: q.left + 34.0, right: q.right - 34.0, ..q }, pen.ink(0.7));
        y += 30.0;
    }
    let kind = wg_kind(&id).to_string();
    let foot = r.bottom - 42.0;
    studio_props_list(pen, r, y, foot - 8.0, |rows| {
        for (key, title, what) in &WIDGET_FIELDS {
            let v = studio_value(key);
            match *key {
                "w.24h" | "w.seconds" | "w.date" if kind != "flipclock" => {}
                "w.weather" if kind != "clock" || studio_value("w.design") != 1 => {}
                "w.hide" if kind != "mini" || studio_value("w.design") != 1 => {}
                "w.design" => {
                    let names = designs_of(&kind);
                    if !names.is_empty() {
                        rows.any(title, key, Kind::Choice(names), v);
                    }
                }
                // This design has its own size.
                "w.size" if design_size(&kind, studio_value("w.design") as u8).is_some() => {}
                // The background already says it.
                "w.border" if studio_value("w.surface") >= 3 => {}
                "w.size" => {
                    let sizes = sizes_of(&kind);
                    if sizes.is_empty() {
                        continue;
                    }
                    let own = BUILTIN_WIDGETS.iter().find(|d| d.id == kind).map(|d| d.size.base_dips()).unwrap_or_default();
                    let now = |n: u8| v == n as i32 || (v == 0 && card_size(&kind, n) == Some((own.0 as f32, own.1 as f32)));
                    let items: Vec<_> = [(1u8, "Small"), (2, "Medium"), (3, "Large")]
                        .into_iter()
                        .filter(|s| sizes.contains(&s.0))
                        .map(|(n, t)| (t, now(n), StudioHit::Set("w.size", n as i32)))
                        .collect();
                    rows.pick(title, &items);
                }
                _ => rows.any(title, key, *what, v),
            }
        }
        studio_corners(rows);
    });
    pen.row(r.left + 14.0, r.right - 14.0, foot, &[("Duplicate", StudioHit::PropDuplicate, false), ("Reset", StudioHit::PropReset, false), ("Remove", StudioHit::PropRemove, true)]);
}

/// A small screen: a click on one of its places puts the widget there.
fn studio_corners(rows: &mut Rows) {
    let pen = rows.pen;
    pen.words("Place", &pen.text, rows.line(18.0), pen.ink(0.78));
    let s = studio_box(rows.x0, rows.y + 24.0, 132.0, 78.0);
    pen.c.fill(s, 8.0, pen.card);
    pen.c.stroke(s, 8.0, pen.line, 1.0);
    for i in 0..6u8 {
        let q = studio_box(s.left + 6.0 + (i % 3) as f32 * 41.0, s.top + 6.0 + (i / 3) as f32 * 36.0, 38.0, 30.0);
        let hit = StudioHit::PropAlign(i);
        pen.c.fill(q, 5.0, if pen.hot(&hit) { pen.acc(0.9) } else { pen.chip });
        pen.hit(q, hit);
    }
    let q = CR { left: s.right + 12.0, top: s.top + 24.0, right: rows.x1, bottom: s.top + 54.0 };
    pen.button(q, "Find a free place", false, StudioHit::PropAlign(6));
    rows.y = s.bottom + 14.0;
}
