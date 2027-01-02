//! The line at the top: menu, title, copy, paste, history, and the short message.

use std::time::Duration;

use super::{Colors, Fonts, Pen, PAD};
use crate::calc::act::BtnAct;
use crate::calc::engine::Mode;
use crate::calc::AppState;
use crate::canvas::{Color, Rect};

impl AppState {
    pub(super) fn paint_header(&mut self, p: &mut Pen) {
        let c = p.c;
        let Colors { dark, on_accent, text, border, border_hov, fn_hov, fn_prs, .. } = p.colors;
        let Fonts { f_title, f_mode, f_sub, f_ico, .. } = p.fonts;
        let calc_w = p.calc_w;
        let main_hover = p.hover;
        let main_pressed = p.pressed;

        // Top Windows 11 header bar: [☰] Mode Title    [Copy] [Paste] [History]
        let hb = Rect { left: PAD, top: 8.0, right: PAD + 34.0, bottom: 38.0 };
        let hb_hov = main_hover == Some(BtnAct::ToggleNav);
        let hb_prs = main_pressed == Some(BtnAct::ToggleNav);
        if hb_prs {
            c.fill(hb, 6.0, fn_prs);
            c.stroke(hb, 6.0, border_hov, 1.0);
        } else if hb_hov || self.nav_open {
            c.fill(hb, 6.0, fn_hov);
            c.stroke(hb, 6.0, border, 1.0);
        }
        c.text("\u{E700}", f_ico, hb, text);
        p.hits.push((hb, BtnAct::ToggleNav));

        let mut right_edge = calc_w - PAD;
        if p.has_history && !p.history_beside {
            let hr = Rect { left: right_edge - 32.0, top: 8.0, right: right_edge, bottom: 38.0 };
            let hov = main_hover == Some(BtnAct::ToggleHist);
            let prs = main_pressed == Some(BtnAct::ToggleHist);
            if prs {
                c.fill(hr, 6.0, fn_prs);
                c.stroke(hr, 6.0, border_hov, 1.0);
            } else if self.hist_open {
                c.fill(hr, 6.0, Color { a: if dark { 0.20 } else { 0.14 }, ..self.accent });
                c.stroke(hr, 6.0, Color { a: 0.45, ..self.accent }, 1.0);
            } else if hov {
                c.fill(hr, 6.0, fn_hov);
                c.stroke(hr, 6.0, border, 1.0);
            }
            c.text("\u{E81C}", f_ico, hr, if self.hist_open { self.accent } else { text });
            p.hits.push((hr, BtnAct::ToggleHist));
            right_edge -= 36.0;
        }
        // Paste button
        if self.eng.mode != Mode::DateCalc {
            let pr = Rect { left: right_edge - 32.0, top: 8.0, right: right_edge, bottom: 38.0 };
            let hov = main_hover == Some(BtnAct::PasteVal);
            let prs = main_pressed == Some(BtnAct::PasteVal);
            if prs {
                c.fill(pr, 6.0, fn_prs);
                c.stroke(pr, 6.0, border_hov, 1.0);
            } else if hov {
                c.fill(pr, 6.0, fn_hov);
                c.stroke(pr, 6.0, border, 1.0);
            }
            c.text("\u{E77F}", f_ico, pr, text);
            p.hits.push((pr, BtnAct::PasteVal));
            right_edge -= 36.0;
        }
        // Copy button
        let cr = Rect { left: right_edge - 32.0, top: 8.0, right: right_edge, bottom: 38.0 };
        let hov = main_hover == Some(BtnAct::CopyVal);
        let prs = main_pressed == Some(BtnAct::CopyVal);
        if prs {
            c.fill(cr, 6.0, fn_prs);
            c.stroke(cr, 6.0, border_hov, 1.0);
        } else if hov {
            c.fill(cr, 6.0, fn_hov);
            c.stroke(cr, 6.0, border, 1.0);
        }
        c.text("\u{E8C8}", f_ico, cr, text);
        p.hits.push((cr, BtnAct::CopyVal));
        right_edge -= 38.0;

        // Title
        c.text(
            self.eng.title(),
            f_title,
            Rect { left: hb.right + 8.0, top: 8.0, right: right_edge.max(hb.right + 60.0), bottom: 38.0 },
            text,
        );

        // Toast pill if recent
        if let Some((msg, t0)) = &self.toast {
            if t0.elapsed() < Duration::from_millis(1400) {
                let tw = c.text_w(msg, f_sub) + 18.0;
                let tr = Rect {
                    left: (right_edge - tw).max(hb.right + 40.0),
                    top: 12.0,
                    right: right_edge,
                    bottom: 34.0,
                };
                c.fill(tr, 11.0, self.accent);
                c.text(msg, f_mode, tr, on_accent);
            }
        }
    }
}
