//! The line at the top: menu, title, copy, paste, history, and the short message.

use std::time::Duration;

use super::{Colors, Fonts, Pen, PAD};
use crate::calc::act::BtnAct;
use crate::calc::engine::Mode;
use crate::calc::{rgba, AppState};
use crate::canvas::Rect;

impl AppState {
    pub(super) fn paint_header(&mut self, p: &mut Pen) {
        let c = p.c;
        let Colors { text, fn_hov, .. } = p.colors;
        let Fonts { f_title, f_mode, f_sub, f_ico, .. } = p.fonts;
        let calc_w = p.calc_w;
        let main_hover = p.hover;

        // Top Windows 11 header bar: [☰] Mode Title    [Copy] [Paste] [History]
        let hb = Rect { left: PAD, top: 8.0, right: PAD + 34.0, bottom: 38.0 };
        if main_hover == Some(BtnAct::ToggleNav) || self.nav_open {
            c.fill(hb, 6.0, fn_hov);
        }
        c.text("\u{E700}", f_ico, hb, text);
        p.hits.push((hb, BtnAct::ToggleNav));

        let mut right_edge = calc_w - PAD;
        if p.has_history && !p.history_beside {
            let hr = Rect { left: right_edge - 32.0, top: 8.0, right: right_edge, bottom: 38.0 };
            if self.hist_open || main_hover == Some(BtnAct::ToggleHist) {
                c.fill(hr, 6.0, fn_hov);
            }
            c.text("\u{E81C}", f_ico, hr, text);
            p.hits.push((hr, BtnAct::ToggleHist));
            right_edge -= 36.0;
        }
        // Paste button
        if self.eng.mode != Mode::DateCalc {
            let pr = Rect { left: right_edge - 32.0, top: 8.0, right: right_edge, bottom: 38.0 };
            if main_hover == Some(BtnAct::PasteVal) {
                c.fill(pr, 6.0, fn_hov);
            }
            c.text("\u{E77F}", f_ico, pr, text);
            p.hits.push((pr, BtnAct::PasteVal));
            right_edge -= 36.0;
        }
        // Copy button
        let cr = Rect { left: right_edge - 32.0, top: 8.0, right: right_edge, bottom: 38.0 };
        if main_hover == Some(BtnAct::CopyVal) {
            c.fill(cr, 6.0, fn_hov);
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
                c.text(msg, f_mode, tr, rgba(255, 255, 255, 1.0));
            }
        }
    }
}
