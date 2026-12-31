//! Choosing a unit, over everything else.

use super::{Colors, Fonts, Pen};
use crate::calc::act::BtnAct;
use crate::calc::engine;
use crate::calc::{rgba, AppState, UnitPicker};
use crate::canvas::Rect;

impl AppState {
    pub(super) fn paint_unit_picker(&mut self, mut picker: UnitPicker, p: &mut Pen) {
        let c = p.c;
        let Colors { dark, text, sub, border, fn_hov, fn_prs, .. } = p.colors;
        let Fonts { f_mode, f_mode_l, f_sub, .. } = p.fonts;

        // Modern in-app Unit Picker overlay (replaces native Win32 TrackPopupMenu)
        p.hits.clear();
        let full = Rect { left: 0.0, top: 0.0, right: self.w, bottom: self.h };
        c.fill(full, 0.0, rgba(0, 0, 0, if dark { 0.42 } else { 0.20 }));
        p.hits.push((full, BtnAct::CloseUnitPicker));

        let units = self.eng.conv_kind.units();
        let cur = if picker.is_to { self.eng.conv_to } else { self.eng.conv_from };
        let other = if picker.is_to { self.eng.conv_from } else { self.eng.conv_to };
        let card_w = (self.w - 32.0).clamp(240.0, 340.0);
        let row_h = 38.0;
        let max_list_h = (self.h - 120.0).max(160.0);
        let content_h = units.len() as f32 * row_h + 8.0;
        let list_h = content_h.min(max_list_h);
        let card_h = 46.0 + list_h + 8.0;
        let card_l = (self.w - card_w) * 0.5;
        let card_t = ((self.h - card_h) * 0.5).max(20.0);
        let card = Rect { left: card_l, top: card_t, right: card_l + card_w, bottom: card_t + card_h };

        c.fill(card, 10.0, if dark { rgba(36, 37, 43, 0.98) } else { rgba(250, 251, 254, 0.99) });
        c.stroke(card, 10.0, border, 1.0);
        // Swallow clicks on the card background so only clicking outside dismisses the picker.
        p.hits.push((card, BtnAct::PickUnit(cur)));

        let hdr_title = if picker.is_to { "To unit" } else { "From unit" };
        let title_s = format!("{} \u{00B7} {}", crate::lang::tr(hdr_title), crate::lang::tr(self.eng.conv_kind.label()));
        {
            let _raw = crate::lang::raw();
            c.text(&title_s, f_mode, Rect { left: card.left + 14.0, top: card.top + 8.0, right: card.right - 40.0, bottom: card.top + 38.0 }, text);
        }
        let close_r = Rect { left: card.right - 36.0, top: card.top + 8.0, right: card.right - 8.0, bottom: card.top + 36.0 };
        if self.hover == Some(BtnAct::CloseUnitPicker) {
            c.fill(close_r, 6.0, fn_hov);
        }
        c.text("\u{E711}", f_sub, close_r, sub);
        p.hits.push((close_r, BtnAct::CloseUnitPicker));
        c.line(card.left + 10.0, card.top + 42.0, card.right - 10.0, card.top + 42.0, border, 1.0);

        let list_rect = Rect { left: card.left + 4.0, top: card.top + 46.0, right: card.right - 4.0, bottom: card.bottom - 6.0 };
        picker.max_scroll = (content_h - (list_rect.bottom - list_rect.top)).max(0.0);
        picker.scroll = picker.scroll.clamp(0.0, picker.max_scroll);
        self.unit_picker = Some(picker);

        c.set_clip(Some(list_rect));
        let mut y = list_rect.top + 4.0 - picker.scroll;
        let other_sym = engine::unit_symbol(units[other.min(units.len() - 1)].0);
        for (i, &(uname, _)) in units.iter().enumerate() {
            let r = Rect { left: list_rect.left + 6.0, top: y, right: list_rect.right - 10.0, bottom: y + row_h - 4.0 };
            let act = BtnAct::PickUnit(i);
            let active = i == cur;
            let hov = self.hover == Some(act);
            let prs = self.pressed == Some(act);
            if prs {
                c.fill(r, 6.0, fn_prs);
            } else if active && hov {
                c.fill(r, 6.0, if dark { rgba(255, 255, 255, 0.14) } else { rgba(0, 0, 0, 0.10) });
            } else if active {
                c.fill(r, 6.0, if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.06) });
            } else if hov {
                c.fill(r, 6.0, fn_hov);
            }
            if active {
                c.fill(Rect { left: r.left + 2.0, top: r.top + 7.0, right: r.left + 5.0, bottom: r.bottom - 7.0 }, 1.5, self.accent);
            }
            c.text(uname, f_mode_l, Rect { left: r.left + 12.0, top: r.top, right: r.right - 88.0, bottom: r.bottom }, if active { self.accent } else { text });
            let preview_v = if picker.is_to {
                self.eng.convert_value(1.0, other, i)
            } else {
                self.eng.convert_value(1.0, i, other)
            };
            let pv_s = if picker.is_to {
                format!("{} {}", engine::fmt_with_commas(&engine::fmt_num(preview_v)), engine::unit_symbol(uname))
            } else {
                format!("{} {other_sym}", engine::fmt_with_commas(&engine::fmt_num(preview_v)))
            };
            {
                let _raw = crate::lang::raw();
                let pw = c.text_w(&pv_s, f_sub).min(82.0);
                c.text(&pv_s, f_sub, Rect { left: r.right - pw - 8.0, top: r.top + 2.0, right: r.right - 8.0, bottom: r.bottom }, sub);
            }
            if r.bottom > list_rect.top && r.top < list_rect.bottom {
                p.hits.push((
                    Rect { left: r.left, top: r.top.max(list_rect.top), right: r.right, bottom: r.bottom.min(list_rect.bottom) },
                    act,
                ));
            }
            y += row_h;
        }
        c.set_clip(None);

        if picker.max_scroll > 0.0 {
            let lh = (list_rect.bottom - list_rect.top).max(1.0);
            let frac = (lh / content_h).clamp(0.15, 1.0);
            let th = (lh * frac).max(24.0);
            let ty = list_rect.top + (picker.scroll / picker.max_scroll) * (lh - th);
            c.fill(Rect { left: card.right - 7.0, top: ty, right: card.right - 3.5, bottom: ty + th }, 2.0, sub);
        }
    }
}
