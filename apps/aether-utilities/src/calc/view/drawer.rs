//! The list of modes and converters that opens from the left, over everything else.

use super::{Colors, Fonts, Pen, PAD};
use crate::calc::act::BtnAct;
use crate::calc::engine::{ConvKind, Mode};
use crate::calc::{rgba, AppState};
use crate::canvas::{Color, Rect};

impl AppState {
    pub(super) fn paint_drawer(&mut self, p: &mut Pen) {
        let c = p.c;
        let Colors { dark, text, sub, border, border_hov, fn_hov, fn_prs, .. } = p.colors;
        let Fonts { f_mode_l, f_mode_active, f_sec, f_ico, .. } = p.fonts;

        p.hits.clear();
        let dw = 252.0f32.min(self.w - 36.0);
        // Scrim outside drawer closes it
        let scrim = Rect { left: dw, top: 0.0, right: self.w, bottom: self.h };
        c.fill(scrim, 0.0, rgba(0, 0, 0, if dark { 0.36 } else { 0.16 }));
        p.hits.push((scrim, BtnAct::CloseNav));

        let drawer = Rect { left: 0.0, top: 0.0, right: dw, bottom: self.h };
        c.fill(drawer, 0.0, if dark { crate::canvas::tint(true, 0.09) } else { rgba(247, 248, 252, 0.98) });
        c.line(dw - 1.0, 0.0, dw - 1.0, self.h, border, 1.0);

        // Close / hamburger button inside drawer header
        let dhb = Rect { left: PAD, top: 8.0, right: PAD + 34.0, bottom: 38.0 };
        if self.pressed == Some(BtnAct::ToggleNav) {
            c.fill(dhb, 6.0, fn_prs);
            c.stroke(dhb, 6.0, border_hov, 1.0);
        } else if self.hover == Some(BtnAct::ToggleNav) {
            c.fill(dhb, 6.0, fn_hov);
            c.stroke(dhb, 6.0, border, 1.0);
        }
        c.text("\u{E700}", f_ico, dhb, text);
        p.hits.push((dhb, BtnAct::ToggleNav));

        let list_rect = Rect { left: 0.0, top: 44.0, right: dw - 2.0, bottom: self.h - 6.0 };
        let list_h = (list_rect.bottom - list_rect.top).max(1.0);
        let total_items_h = 26.0 + Mode::all_calc().len() as f32 * 36.0 + 34.0 + ConvKind::all().len() as f32 * 36.0 + 16.0;
        self.nav_max_scroll = (total_items_h - list_h).max(0.0);
        self.nav_scroll = self.nav_scroll.clamp(0.0, self.nav_max_scroll);

        c.set_clip(Some(list_rect));
        let mut y = list_rect.top - self.nav_scroll;

        c.text("Calculator", f_sec, Rect { left: 16.0, top: y, right: dw - 12.0, bottom: y + 22.0 }, sub);
        y += 24.0;
        for &m in Mode::all_calc() {
            let r = Rect { left: 8.0, top: y, right: dw - 10.0, bottom: y + 32.0 };
            let act = BtnAct::Mode(m);
            let active = self.eng.mode == m;
            let hov = self.hover == Some(act);
            let prs = self.pressed == Some(act);
            if prs {
                c.fill(r, 7.0, fn_prs);
                c.stroke(r, 7.0, border_hov, 1.0);
            } else if active {
                c.fill(r, 7.0, Color { a: if dark { if hov { 0.22 } else { 0.16 } } else if hov { 0.16 } else { 0.11 }, ..self.accent });
                c.stroke(r, 7.0, Color { a: if hov { 0.50 } else { 0.34 }, ..self.accent }, 1.0);
            } else if hov {
                c.fill(r, 7.0, fn_hov);
                c.stroke(r, 7.0, border, 1.0);
            }
            if active {
                c.fill(Rect { left: r.left + 3.0, top: r.top + 6.0, right: r.left + 6.5, bottom: r.bottom - 6.0 }, 1.75, self.accent);
            }
            c.text(m.icon(), f_ico, Rect { left: r.left + 12.0, top: r.top, right: r.left + 36.0, bottom: r.bottom }, if active { self.accent } else if hov { text } else { sub });
            c.text(m.label(), if active { f_mode_active } else { f_mode_l }, Rect { left: r.left + 40.0, top: r.top, right: r.right - 8.0, bottom: r.bottom }, text);
            if r.bottom > list_rect.top && r.top < list_rect.bottom {
                p.hits.push((
                    Rect { left: r.left, top: r.top.max(list_rect.top), right: r.right, bottom: r.bottom.min(list_rect.bottom) },
                    act,
                ));
            }
            y += 36.0;
        }

        c.line(14.0, y + 4.0, dw - 14.0, y + 4.0, border, 1.0);
        y += 12.0;
        c.text("Converter", f_sec, Rect { left: 16.0, top: y, right: dw - 12.0, bottom: y + 22.0 }, sub);
        y += 24.0;
        for &k in ConvKind::all() {
            let r = Rect { left: 8.0, top: y, right: dw - 10.0, bottom: y + 32.0 };
            let act = BtnAct::ConvMode(k);
            let active = self.eng.mode == Mode::Converter && self.eng.conv_kind == k;
            let hov = self.hover == Some(act);
            let prs = self.pressed == Some(act);
            if prs {
                c.fill(r, 7.0, fn_prs);
                c.stroke(r, 7.0, border_hov, 1.0);
            } else if active {
                c.fill(r, 7.0, Color { a: if dark { if hov { 0.22 } else { 0.16 } } else if hov { 0.16 } else { 0.11 }, ..self.accent });
                c.stroke(r, 7.0, Color { a: if hov { 0.50 } else { 0.34 }, ..self.accent }, 1.0);
            } else if hov {
                c.fill(r, 7.0, fn_hov);
                c.stroke(r, 7.0, border, 1.0);
            }
            if active {
                c.fill(Rect { left: r.left + 3.0, top: r.top + 6.0, right: r.left + 6.5, bottom: r.bottom - 6.0 }, 1.75, self.accent);
            }
            c.text(k.icon(), f_ico, Rect { left: r.left + 12.0, top: r.top, right: r.left + 36.0, bottom: r.bottom }, if active { self.accent } else if hov { text } else { sub });
            c.text(k.label(), if active { f_mode_active } else { f_mode_l }, Rect { left: r.left + 40.0, top: r.top, right: r.right - 8.0, bottom: r.bottom }, text);
            if r.bottom > list_rect.top && r.top < list_rect.bottom {
                p.hits.push((
                    Rect { left: r.left, top: r.top.max(list_rect.top), right: r.right, bottom: r.bottom.min(list_rect.bottom) },
                    act,
                ));
            }
            y += 36.0;
        }
        c.set_clip(None);

        // Thin scrollbar thumb if drawer scrolls
        if self.nav_max_scroll > 0.0 {
            let frac = (list_h / total_items_h).clamp(0.12, 1.0);
            let th = (list_h * frac).max(24.0);
            let ty = list_rect.top + (self.nav_scroll / self.nav_max_scroll) * (list_h - th);
            c.fill(Rect { left: dw - 6.0, top: ty, right: dw - 2.5, bottom: ty + th }, 2.0, sub);
        }
    }
}
