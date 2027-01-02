//! What the window shows. One file for each surface; `Pen` holds what all of them need: the colors, the fonts, and where
//! a click does what.

mod converter;
mod date;
mod drawer;
mod graph;
mod header;
mod history;
mod number;
mod unit_picker;

use super::act::BtnAct;
use super::engine::Mode;
use super::pads::{self, BtnStyle, Key};
use super::{rgba, AppState};
use crate::canvas::{Canvas, Color, Font, Rect};

/// The space around everything.
const PAD: f32 = 10.0;

#[derive(Clone, Copy)]
struct Colors {
    dark: bool,
    accent: Color,
    on_accent: Color,
    text: Color,
    sub: Color,
    border: Color,
    border_hov: Color,
    num_bg: Color,
    num_hov: Color,
    num_prs: Color,
    fn_bg: Color,
    fn_hov: Color,
    fn_prs: Color,
    card_bg: Color,
}

impl Colors {
    fn new(dark: bool, accent: Color) -> Self {
        let on_accent = if accent.r * 0.299 + accent.g * 0.587 + accent.b * 0.114 > 0.58 {
            rgba(16, 16, 22, 1.0)
        } else {
            rgba(255, 255, 255, 1.0)
        };
        Self {
            dark,
            accent,
            on_accent,
            text: if dark { rgba(246, 246, 250, 1.0) } else { rgba(22, 22, 26, 1.0) },
            sub: if dark { rgba(170, 176, 190, 1.0) } else { rgba(90, 96, 110, 1.0) },
            border: if dark { rgba(255, 255, 255, 0.085) } else { rgba(0, 0, 0, 0.09) },
            border_hov: if dark { rgba(255, 255, 255, 0.20) } else { rgba(0, 0, 0, 0.18) },
            num_bg: if dark { rgba(58, 58, 66, 0.88) } else { rgba(255, 255, 255, 0.94) },
            num_hov: if dark { rgba(74, 74, 84, 0.96) } else { rgba(244, 245, 249, 0.99) },
            num_prs: if dark { crate::canvas::tint(true, 0.09) } else { rgba(232, 234, 240, 0.99) },
            fn_bg: if dark { rgba(255, 255, 255, 0.055) } else { rgba(245, 246, 250, 0.88) },
            fn_hov: if dark { rgba(64, 64, 74, 0.92) } else { rgba(235, 236, 243, 0.97) },
            fn_prs: if dark { crate::canvas::tint(true, 0.09) } else { rgba(224, 226, 234, 0.98) },
            card_bg: if dark { rgba(255, 255, 255, 0.055) } else { rgba(252, 252, 255, 0.90) },
        }
    }
}

struct Fonts {
    f_title: Font,
    f_mode: Font,
    f_mode_l: Font,
    f_mode_active: Font,
    f_sec: Font,
    f_expr: Font,
    f_big: Font,
    f_med: Font,
    f_hist_val: Font,
    f_key: Font,
    f_fn: Font,
    f_key_l: Font,
    f_fn_l: Font,
    f_sub: Font,
    f_ico: Font,
}

impl Fonts {
    /// `w`, `h`: the size of the window.
    fn new(w: f32, h: f32, scale: f32) -> Self {
        // Labels of the large keypad grow with the window, like Windows Calculator.
        let key_size = (h / 34.0).min(w / 20.0).clamp(15.0, 24.0);
        Self {
            f_title: Font::new("Segoe UI Variable Display", 17.5, 600, false, scale),
            f_mode: Font::new("Segoe UI Variable Text", 12.0, 600, true, scale),
            f_mode_l: Font::new("Segoe UI Variable Text", 12.5, 500, false, scale),
            f_mode_active: Font::new("Segoe UI Variable Text", 12.5, 600, false, scale),
            f_sec: Font::new("Segoe UI Variable Text", 11.0, 600, false, scale),
            f_expr: Font::new("Segoe UI Variable Text", 13.0, 400, false, scale),
            f_big: Font::new("Segoe UI Variable Display", 38.0, 600, false, scale),
            f_med: Font::new("Segoe UI Variable Display", 25.0, 600, false, scale),
            f_hist_val: Font::new("Segoe UI Variable Display", 16.5, 600, false, scale),
            f_key: Font::new("Segoe UI Variable Text", 15.0, 500, true, scale),
            f_fn: Font::new("Segoe UI Variable Text", 13.0, 400, true, scale),
            f_key_l: Font::new("Segoe UI Variable Text", key_size, 500, true, scale),
            f_fn_l: Font::new("Segoe UI Variable Text", (key_size - 3.0).max(13.0), 400, true, scale),
            f_sub: Font::new("Segoe UI Variable Text", 11.5, 400, false, scale),
            f_ico: Font::new("Segoe Fluent Icons", 14.0, 400, true, scale),
        }
    }
}

struct Pen<'a> {
    c: &'a Canvas,
    colors: Colors,
    fonts: &'a Fonts,
    /// Where a click does what; the last one that fits counts.
    hits: Vec<(Rect, BtnAct)>,
    /// What the mouse is over and what it holds down. Nothing while a list covers the keys.
    hover: Option<BtnAct>,
    pressed: Option<BtnAct>,
    /// How wide the calculator itself is, without the history beside it.
    calc_w: f32,
    has_history: bool,
    history_beside: bool,
}

impl Pen<'_> {
    /// One button. It can be clicked while it is `enabled`.
    fn btn(&mut self, r: Rect, lbl: &str, style: BtnStyle, act: BtnAct, enabled: bool) {
        let Colors { dark, accent, on_accent, text, sub, border, border_hov, num_bg, num_hov, num_prs, fn_bg, fn_hov, fn_prs, .. } = self.colors;
        let Fonts { f_key, f_key_l, f_fn, f_fn_l, .. } = self.fonts;
        let hov = enabled && self.hover == Some(act);
        let prs = enabled && self.pressed == Some(act);
        let bg = match style {
            BtnStyle::Num => if prs { num_prs } else if hov { num_hov } else { num_bg },
            BtnStyle::Func => if prs { fn_prs } else if hov { fn_hov } else { fn_bg },
            BtnStyle::Accent => if prs {
                Color {
                    r: (accent.r * 0.84).clamp(0.0, 1.0),
                    g: (accent.g * 0.84).clamp(0.0, 1.0),
                    b: (accent.b * 0.84).clamp(0.0, 1.0),
                    a: 1.0,
                }
            } else if hov {
                if dark {
                    Color {
                        r: (accent.r + (1.0 - accent.r) * 0.14).clamp(0.0, 1.0),
                        g: (accent.g + (1.0 - accent.g) * 0.14).clamp(0.0, 1.0),
                        b: (accent.b + (1.0 - accent.b) * 0.14).clamp(0.0, 1.0),
                        a: 1.0,
                    }
                } else {
                    Color {
                        r: (accent.r * 0.90).clamp(0.0, 1.0),
                        g: (accent.g * 0.90).clamp(0.0, 1.0),
                        b: (accent.b * 0.90).clamp(0.0, 1.0),
                        a: 1.0,
                    }
                }
            } else {
                accent
            },
            BtnStyle::Subtle => if prs { fn_prs } else if hov { fn_hov } else { rgba(0, 0, 0, 0.0) },
        };
        if bg.a > 0.0 {
            self.c.fill(r, 6.0, bg);
        }
        match style {
            BtnStyle::Num | BtnStyle::Func => {
                self.c.stroke(r, 6.0, if hov || prs { border_hov } else { border }, 1.0);
            }
            BtnStyle::Accent => {
                self.c.stroke(r, 6.0, Color { a: if prs { 0.12 } else if hov { 0.34 } else { 0.20 }, ..on_accent }, 1.0);
            }
            BtnStyle::Subtle if hov || prs => {
                self.c.stroke(r, 6.0, if prs { border_hov } else { border }, 1.0);
            }
            BtnStyle::Subtle => {}
        }
        let fg = if !enabled {
            rgba((sub.r * 255.0) as u8, (sub.g * 255.0) as u8, (sub.b * 255.0) as u8, 0.45)
        } else if style == BtnStyle::Accent {
            on_accent
        } else {
            text
        };
        let big = r.bottom - r.top >= 40.0 && r.right - r.left >= 44.0 && lbl.chars().count() <= 4;
        let font = match (matches!(style, BtnStyle::Num | BtnStyle::Accent), big) {
            (true, true) => f_key_l,
            (true, false) => f_key,
            (false, true) => f_fn_l,
            (false, false) => f_fn,
        };
        self.c.text(lbl, font, r, fg);
        if enabled {
            self.hits.push((r, act));
        }
    }

    fn keys<const C: usize>(&mut self, rows: &[[Key; C]], top: f32, height: f32) {
        let area = Rect { left: PAD, top, right: self.calc_w - PAD, bottom: top + height };
        pads::place(rows, area, |r, k| self.btn(r, k.label, k.style, k.act, k.on));
    }
}

/// Whether what was calculated stands beside the keys, and how much room is left for them.
fn beside(mode: Mode, w: f32) -> (bool, bool, f32) {
    let has = matches!(mode, Mode::Standard | Mode::Scientific | Mode::Programmer);
    let beside = has && w >= 580.0;
    (has, beside, if beside { w - 224.0 } else { w })
}

impl AppState {
    pub(super) fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        self.display_rect = Rect::default();
        self.graph_rect = Rect::default();

        let covered = self.nav_open || self.unit_picker.is_some();
        let (has_history, history_beside, calc_w) = beside(self.eng.mode, self.w);
        let fonts = Fonts::new(self.w, self.h, self.scale);
        let mut p = Pen {
            c,
            colors: Colors::new(self.dark, self.accent),
            fonts: &fonts,
            hits: Vec::new(),
            hover: if covered { None } else { self.hover },
            pressed: if covered { None } else { self.pressed },
            calc_w,
            has_history,
            history_beside,
        };
        self.paint_header(&mut p);
        match self.eng.mode {
            Mode::Converter => self.paint_converter(&mut p),
            Mode::DateCalc => self.paint_date(&mut p),
            Mode::Graphing => self.paint_graph(&mut p),
            Mode::Standard | Mode::Scientific | Mode::Programmer => self.paint_number(&mut p),
        }
        self.paint_history(&mut p);
        if self.nav_open {
            self.paint_drawer(&mut p);
        } else if let Some(picker) = self.unit_picker {
            self.paint_unit_picker(picker, &mut p);
        }
        self.hits = p.hits;
    }
}
