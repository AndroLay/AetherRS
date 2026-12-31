//! What was calculated: beside the keys when there is room, else over them.

use super::{Colors, Fonts, Pen};
use crate::calc::act::BtnAct;
use crate::calc::pads::BtnStyle;
use crate::calc::{rgba, AppState};
use crate::canvas::Rect;

impl AppState {
    pub(super) fn paint_history(&mut self, p: &mut Pen) {
        let c = p.c;
        let Colors { dark, text, sub, border, fn_hov, .. } = p.colors;
        let Fonts { f_mode, f_fn, f_sub, .. } = p.fonts;
        let calc_w = p.calc_w;
        let main_hover = p.hover;

        // History panel (side pane when wide, or bottom drawer when toggled)
        let hist_rect = if p.history_beside {
            Some(Rect { left: calc_w + 4.0, top: 8.0, right: self.w - 8.0, bottom: self.h - 8.0 })
        } else if p.has_history && self.hist_open {
            p.hits.retain(|(_, a)| matches!(a, BtnAct::ToggleHist | BtnAct::ToggleNav));
            Some(Rect { left: 8.0, top: 126.0, right: self.w - 8.0, bottom: self.h - 8.0 })
        } else {
            None
        };
        if let Some(hr) = hist_rect {
            c.fill(hr, 8.0, if dark { crate::canvas::tint(true, 0.09) } else { rgba(249, 249, 252, 0.96) });
            c.stroke(hr, 8.0, border, 1.0);
            c.text("History", f_mode, Rect { left: hr.left + 12.0, top: hr.top + 10.0, right: hr.left + 90.0, bottom: hr.top + 30.0 }, text);
            if !self.eng.history.is_empty() {
                let clr = Rect { left: hr.right - 56.0, top: hr.top + 8.0, right: hr.right - 10.0, bottom: hr.top + 30.0 };
                p.btn(clr, "Clear", BtnStyle::Subtle, BtnAct::ClearHist, true);
            }
            if self.eng.history.is_empty() {
                c.text("There's no history yet.", f_sub, Rect { left: hr.left + 14.0, top: hr.top + 46.0, right: hr.right - 14.0, bottom: hr.top + 70.0 }, sub);
            } else {
                let mut hy = hr.top + 38.0;
                for (i, (e, r)) in self.eng.history.iter().enumerate() {
                    if hy + 46.0 > hr.bottom - 8.0 {
                        break;
                    }
                    let ir = Rect { left: hr.left + 8.0, top: hy, right: hr.right - 8.0, bottom: hy + 44.0 };
                    if main_hover == Some(BtnAct::HistItem(i)) {
                        c.fill(ir, 5.0, fn_hov);
                    }
                    c.text(e, f_sub, Rect { left: ir.left + 8.0, top: ir.top + 4.0, right: ir.right - 8.0, bottom: ir.top + 20.0 }, sub);
                    c.text(r, f_fn, Rect { left: ir.left + 8.0, top: ir.top + 20.0, right: ir.right - 8.0, bottom: ir.bottom - 2.0 }, text);
                    p.hits.push((ir, BtnAct::HistItem(i)));
                    hy += 48.0;
                }
            }
        }
    }
}
