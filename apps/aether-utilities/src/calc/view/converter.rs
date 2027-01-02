//! Converting units and currencies.

use super::{Colors, Fonts, Pen, PAD};
use crate::calc::act::BtnAct;
use crate::calc::edit::raw_pos_to_formatted;
use crate::calc::engine::{self, ConvKind};
use crate::calc::pads::{self, BtnStyle};
use crate::calc::{rgba, AppState};
use crate::canvas::{Color, Rect};

impl AppState {
    pub(super) fn paint_converter(&mut self, p: &mut Pen) {
        let c = p.c;
        let Colors { dark, text, sub, border, border_hov, fn_bg, fn_hov, fn_prs, card_bg, .. } = p.colors;
        let Fonts { f_mode_l, f_sec, f_med, f_key, f_sub, f_ico, .. } = p.fonts;
        let calc_w = p.calc_w;
        let main_hover = p.hover;
        let main_pressed = p.pressed;

        let units = self.eng.conv_kind.units();
        let fi = self.eng.conv_from.min(units.len() - 1);
        let ti = self.eng.conv_to.min(units.len() - 1);
        let fu = units[fi].0;
        let tu = units[ti].0;
        let in_s = engine::fmt_with_commas(&self.eng.display);
        let out_s = engine::fmt_with_commas(&engine::fmt_num(self.eng.convert_result()));
        let is_fx = self.eng.conv_kind == ConvKind::Currency;

        // Source unit card
        let from_card = Rect { left: PAD, top: 44.0, right: calc_w - PAD, bottom: 128.0 };
        c.fill(from_card, 8.0, card_bg);
        c.stroke(from_card, 8.0, if self.edit_caret.is_some() { self.accent } else { border }, if self.edit_caret.is_some() { 1.5 } else { 1.0 });
        c.text("From", f_sec, Rect { left: from_card.left + 10.0, top: from_card.top + 4.0, right: from_card.right - 80.0, bottom: from_card.top + 20.0 }, sub);

        let in_rect = Rect { left: from_card.left + 6.0, top: from_card.top + 18.0, right: from_card.right - 6.0, bottom: from_card.top + 52.0 };
        if main_hover == Some(BtnAct::ClickDisplay) && self.edit_caret.is_none() {
            c.fill(in_rect, 6.0, fn_bg);
        }
        let in_font = if in_s.len() > 14 { f_key } else { f_med };
        let in_tw = c.text_w(&in_s, in_font);
        let in_tl = in_rect.left + 6.0;
        if self.edit_select_all && self.edit_caret.is_some() {
            c.fill(
                Rect { left: in_tl - 2.0, top: in_rect.top + 4.0, right: (in_tl + in_tw + 2.0).min(in_rect.right - 6.0), bottom: in_rect.bottom - 4.0 },
                4.0,
                Color { r: self.accent.r, g: self.accent.g, b: self.accent.b, a: 0.30 },
            );
        }
        c.text(&in_s, in_font, Rect { left: in_tl, top: in_rect.top, right: in_rect.right - 6.0, bottom: in_rect.bottom }, text);
        if let Some(pos) = self.edit_caret {
            if !self.edit_select_all {
                let fci = raw_pos_to_formatted(&in_s, pos);
                let prefix: String = in_s.chars().take(fci).collect();
                let cx = (in_tl + c.text_w(&prefix, in_font)).min(in_rect.right - 6.0);
                c.fill(Rect { left: cx, top: in_rect.top + 5.0, right: cx + 2.0, bottom: in_rect.bottom - 5.0 }, 1.0, self.accent);
            }
        }
        self.display_rect = in_rect;
        self.display_text_left = in_tl;
        self.display_text_w = in_tw;
        p.hits.push((in_rect, BtnAct::ClickDisplay));

        // Source unit dropdown pill + Swap button
        let from_btn = Rect { left: from_card.left + 8.0, top: from_card.bottom - 32.0, right: from_card.right - 74.0, bottom: from_card.bottom - 6.0 };
        let from_hov = main_hover == Some(BtnAct::ConvFromMenu);
        let from_prs = main_pressed == Some(BtnAct::ConvFromMenu);
        c.fill(from_btn, 6.0, if from_prs { fn_prs } else if from_hov { fn_hov } else { fn_bg });
        c.stroke(from_btn, 6.0, if from_prs || from_hov { border_hov } else { border }, 1.0);
        c.text(fu, f_mode_l, Rect { left: from_btn.left + 10.0, top: from_btn.top, right: from_btn.right - 24.0, bottom: from_btn.bottom }, text);
        c.text("\u{E70D}", f_sub, Rect { left: from_btn.right - 22.0, top: from_btn.top + 1.0, right: from_btn.right - 6.0, bottom: from_btn.bottom }, if from_hov || from_prs { text } else { sub });
        p.hits.push((from_btn, BtnAct::ConvFromMenu));

        p.btn(Rect { left: from_card.right - 68.0, top: from_card.bottom - 32.0, right: from_card.right - 8.0, bottom: from_card.bottom - 6.0 }, "\u{21C5}", BtnStyle::Func, BtnAct::ConvSwap, true);

        // Target unit card
        let to_card = Rect { left: PAD, top: 134.0, right: calc_w - PAD, bottom: 218.0 };
        c.fill(to_card, 8.0, card_bg);
        c.stroke(to_card, 8.0, border, 1.0);
        c.text("To", f_sec, Rect { left: to_card.left + 10.0, top: to_card.top + 4.0, right: to_card.right - 10.0, bottom: to_card.top + 20.0 }, sub);

        let out_rect = Rect { left: to_card.left + 6.0, top: to_card.top + 18.0, right: to_card.right - 6.0, bottom: to_card.top + 52.0 };
        if main_hover == Some(BtnAct::ClickConvOut) {
            c.fill(out_rect, 6.0, fn_hov);
            c.stroke(out_rect, 6.0, border, 1.0);
        }
        let out_font = if out_s.len() > 14 { f_key } else { f_med };
        c.text(&out_s, out_font, Rect { left: out_rect.left + 6.0, top: out_rect.top, right: out_rect.right - 6.0, bottom: out_rect.bottom }, self.accent);
        p.hits.push((out_rect, BtnAct::ClickConvOut));

        let to_btn = Rect { left: to_card.left + 8.0, top: to_card.bottom - 32.0, right: to_card.right - 8.0, bottom: to_card.bottom - 6.0 };
        let to_hov = main_hover == Some(BtnAct::ConvToMenu);
        let to_prs = main_pressed == Some(BtnAct::ConvToMenu);
        c.fill(to_btn, 6.0, if to_prs { fn_prs } else if to_hov { fn_hov } else { fn_bg });
        c.stroke(to_btn, 6.0, if to_prs || to_hov { border_hov } else { border }, 1.0);
        c.text(tu, f_mode_l, Rect { left: to_btn.left + 10.0, top: to_btn.top, right: to_btn.right - 24.0, bottom: to_btn.bottom }, text);
        c.text("\u{E70D}", f_sub, Rect { left: to_btn.right - 22.0, top: to_btn.top + 1.0, right: to_btn.right - 6.0, bottom: to_btn.bottom }, if to_hov || to_prs { text } else { sub });
        p.hits.push((to_btn, BtnAct::ConvToMenu));

        // Unit ratio line & Currency status bar (live/offline badge + timestamp + source + refresh)
        let sym_f = engine::unit_symbol(fu);
        let sym_t = engine::unit_symbol(tu);
        let one_val = engine::fmt_with_commas(&engine::fmt_num(self.eng.convert_value(1.0, fi, ti)));
        let ratio = format!("1 {sym_f} = {one_val} {sym_t}");

        let grid_top = if is_fx {
            let ref_btn = Rect { left: calc_w - PAD - 28.0, top: 222.0, right: calc_w - PAD, bottom: 248.0 };
            let ref_hov = main_hover == Some(BtnAct::FxRefresh);
            let ref_prs = main_pressed == Some(BtnAct::FxRefresh);
            if ref_prs {
                c.fill(ref_btn, 6.0, fn_prs);
                c.stroke(ref_btn, 6.0, border_hov, 1.0);
            } else if ref_hov {
                c.fill(ref_btn, 6.0, fn_hov);
                c.stroke(ref_btn, 6.0, border, 1.0);
            }
            c.text("\u{E72C}", f_ico, ref_btn, if self.fx.fetching { self.accent } else { text });
            if !self.fx.fetching {
                p.hits.push((ref_btn, BtnAct::FxRefresh));
            }

            {
                let _raw = crate::lang::raw();
                c.text(&ratio, f_sec, Rect { left: PAD + 4.0, top: 222.0, right: ref_btn.left - 6.0, bottom: 238.0 }, text);
            }
            let (status_s, status_col) = if self.fx.fetching {
                ("Updating rates\u{2026}".to_string(), self.accent)
            } else if self.fx.live && self.fx.has_saved() {
                let base = crate::lang::tr("Updated {}").replace("{}", &self.fx.updated);
                if self.fx.source.is_empty() {
                    (base, sub)
                } else {
                    let src = crate::lang::tr("Source: {}").replace("{}", &self.fx.source);
                    (format!("{base} \u{00B7} {src}"), sub)
                }
            } else if self.fx.has_saved() {
                let base = crate::lang::tr("Offline \u{00B7} Updated {}").replace("{}", &self.fx.updated);
                let warn = if dark { rgba(242, 196, 108, 1.0) } else { rgba(176, 104, 16, 1.0) };
                if self.fx.source.is_empty() {
                    (base, warn)
                } else {
                    (format!("{base} \u{00B7} {}", self.fx.source), warn)
                }
            } else {
                let warn = if dark { rgba(242, 196, 108, 1.0) } else { rgba(176, 104, 16, 1.0) };
                (crate::lang::tr("Offline \u{00B7} Reference rates").into_owned(), warn)
            };
            {
                let _raw = crate::lang::raw();
                c.text(&status_s, f_sub, Rect { left: PAD + 4.0, top: 238.0, right: ref_btn.left - 6.0, bottom: 254.0 }, status_col);
            }
            260.0
        } else {
            {
                let _raw = crate::lang::raw();
                c.text(&ratio, f_sub, Rect { left: PAD + 4.0, top: 222.0, right: calc_w - PAD, bottom: 238.0 }, sub);
            }
            244.0
        };

        // Numeric keypad
        let grid_h = (self.h - grid_top - PAD).max(140.0);
        p.keys(&pads::converter(), grid_top, grid_h);
    }
}
