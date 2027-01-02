//! The number and its keys: Standard, Scientific, Programmer.

use super::{Colors, Fonts, Pen, PAD};
use crate::calc::act::BtnAct;
use crate::calc::edit::raw_pos_to_formatted;
use crate::calc::engine::{Mode, Op, Radix};
use crate::calc::pads::{self, BtnStyle};
use crate::calc::AppState;
use crate::canvas::{Color, Rect};

impl AppState {
    pub(super) fn paint_number(&mut self, p: &mut Pen) {
        let c = p.c;
        let Colors { dark, text, sub, border, border_hov, fn_bg, fn_hov, card_bg, .. } = p.colors;
        let Fonts { f_mode, f_expr, f_big, f_med, f_sub, .. } = p.fonts;
        let calc_w = p.calc_w;
        let main_hover = p.hover;

        // Expression + clickable/editable main value readout
        let disp = self.eng.display_formatted();
        let ew = c.text_w(&self.eng.expr, f_expr) + 6.0;
        c.text(&self.eng.expr, f_expr, Rect { left: (calc_w - PAD - ew).max(PAD), top: 44.0, right: calc_w - PAD, bottom: 64.0 }, sub);

        let disp_rect = Rect { left: PAD, top: 66.0, right: calc_w - PAD, bottom: 122.0 };
        if self.edit_caret.is_some() {
            c.fill(disp_rect, 8.0, card_bg);
            c.stroke(disp_rect, 8.0, self.accent, 1.5);
        } else if main_hover == Some(BtnAct::ClickDisplay) {
            c.fill(disp_rect, 8.0, fn_bg);
            c.stroke(disp_rect, 8.0, border_hov, 1.0);
        } else {
            c.fill(disp_rect, 8.0, Color { a: if dark { 0.03 } else { 0.45 }, ..card_bg });
            c.stroke(disp_rect, 8.0, border, 1.0);
        }
        let big_font = if disp.len() > 14 { f_med } else { f_big };
        let dw = c.text_w(&disp, big_font);
        let d_left = (disp_rect.right - 8.0 - dw).max(disp_rect.left + 8.0);
        if self.edit_select_all && self.edit_caret.is_some() {
            c.fill(
                Rect { left: d_left - 3.0, top: disp_rect.top + 8.0, right: disp_rect.right - 5.0, bottom: disp_rect.bottom - 8.0 },
                4.0,
                Color { r: self.accent.r, g: self.accent.g, b: self.accent.b, a: 0.30 },
            );
        }
        c.text(&disp, big_font, Rect { left: d_left, top: disp_rect.top, right: disp_rect.right - 6.0, bottom: disp_rect.bottom }, text);
        if let Some(pos) = self.edit_caret {
            if !self.edit_select_all && self.editable_display_mode() {
                let fci = raw_pos_to_formatted(&disp, pos);
                let prefix: String = disp.chars().take(fci).collect();
                let cx = (d_left + c.text_w(&prefix, big_font)).min(disp_rect.right - 6.0);
                c.fill(Rect { left: cx, top: disp_rect.top + 10.0, right: cx + 2.0, bottom: disp_rect.bottom - 10.0 }, 1.0, self.accent);
            }
        }
        self.display_rect = disp_rect;
        self.display_text_left = d_left;
        self.display_text_w = dw;
        p.hits.push((disp_rect, BtnAct::ClickDisplay));

        if self.eng.mode == Mode::Programmer {
            // HEX / DEC / OCT / BIN rows + word-size toggle
            let radices = [(Radix::Hex, "HEX"), (Radix::Dec, "DEC"), (Radix::Oct, "OCT"), (Radix::Bin, "BIN")];
            for (i, (rad, tag)) in radices.iter().enumerate() {
                let y = 126.0 + i as f32 * 23.0;
                let r = Rect { left: PAD, top: y, right: calc_w - PAD, bottom: y + 21.0 };
                let active = self.eng.radix == *rad;
                let hov = main_hover == Some(BtnAct::Radix(*rad));
                if active {
                    c.fill(r, 5.0, Color { a: if dark { 0.16 } else { 0.11 }, ..self.accent });
                } else if hov {
                    c.fill(r, 5.0, fn_hov);
                }
                if active {
                    c.fill(Rect { left: r.left + 1.0, top: r.top + 3.0, right: r.left + 4.0, bottom: r.bottom - 3.0 }, 1.5, self.accent);
                }
                c.text(tag, f_mode, Rect { left: r.left + 8.0, top: r.top, right: r.left + 44.0, bottom: r.bottom }, if active { self.accent } else if hov { text } else { sub });
                let val_s = self.eng.fmt_radix(self.eng.prog_val, *rad);
                c.text(&val_s, f_sub, Rect { left: r.left + 50.0, top: r.top + 2.0, right: r.right - 6.0, bottom: r.bottom }, if active || hov { text } else { sub });
                p.hits.push((r, BtnAct::Radix(*rad)));
            }
            // Programmer quick bar: QWORD / NAND / NOR
            let qbar_y = 222.0;
            let qw = (calc_w - PAD * 2.0 - 8.0) / 3.0;
            p.btn(Rect { left: PAD, top: qbar_y, right: PAD + qw, bottom: qbar_y + 24.0 }, self.eng.word_size.label(), BtnStyle::Subtle, BtnAct::WordSizeCycle, true);
            p.btn(Rect { left: PAD + qw + 4.0, top: qbar_y, right: PAD + qw * 2.0 + 4.0, bottom: qbar_y + 24.0 }, "NAND", BtnStyle::Subtle, BtnAct::Op(Op::BitNand), true);
            p.btn(Rect { left: PAD + qw * 2.0 + 8.0, top: qbar_y, right: calc_w - PAD, bottom: qbar_y + 24.0 }, "NOR", BtnStyle::Subtle, BtnAct::Op(Op::BitNor), true);

            let grid_top = 250.0;
            let grid_h = (self.h - grid_top - PAD).max(150.0);
            p.keys(&pads::programmer(self.eng.radix), grid_top, grid_h);
        } else {
            // Memory row
            let mem_y = 128.0;
            let mems = ["MC", "MR", "M+", "M-", "MS"];
            let mem_w = (calc_w - PAD * 2.0 - 16.0) / 5.0;
            for (i, &m) in mems.iter().enumerate() {
                let r = Rect { left: PAD + i as f32 * (mem_w + 4.0), top: mem_y, right: PAD + i as f32 * (mem_w + 4.0) + mem_w, bottom: mem_y + 26.0 };
                let en = !matches!(m, "MC" | "MR") || self.eng.memory.is_some();
                p.btn(r, m, BtnStyle::Subtle, BtnAct::Mem(m), en);
            }

            let grid_top = 160.0;
            let grid_h = (self.h - grid_top - PAD).max(160.0);

            if self.eng.mode == Mode::Scientific {
                p.keys(&pads::scientific(self.eng.deg_mode, self.eng.sci_second, self.eng.sci_fe), grid_top, grid_h);
            } else {
                p.keys(&pads::standard(), grid_top, grid_h);
            }
        }
    }
}
