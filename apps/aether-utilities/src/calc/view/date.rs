//! Days between two dates, and a date some days later or earlier.

use super::{Colors, Fonts, Pen, PAD};
use crate::calc::act::BtnAct;
use crate::calc::engine::SimpleDate;
use crate::calc::pads::BtnStyle;
use crate::calc::AppState;
use crate::canvas::Rect;

impl AppState {
    pub(super) fn paint_date(&mut self, p: &mut Pen) {
        let c = p.c;
        let Colors { text, sub, border, fn_hov, card_bg, .. } = p.colors;
        let Fonts { f_title, f_mode, f_mode_l, f_sec, f_expr, f_med, f_key, f_sub, .. } = p.fonts;
        let calc_w = p.calc_w;
        let main_hover = p.hover;

        // Sub-mode selector pills
        let half = (calc_w - PAD * 2.0 - 6.0) * 0.5;
        p.btn(
            Rect { left: PAD, top: 48.0, right: PAD + half, bottom: 78.0 },
            "Days between dates",
            if !self.eng.date_add_mode { BtnStyle::Accent } else { BtnStyle::Func },
            BtnAct::DateSubMode(false),
            true,
        );
        p.btn(
            Rect { left: PAD + half + 6.0, top: 48.0, right: calc_w - PAD, bottom: 78.0 },
            "Add or subtract days",
            if self.eng.date_add_mode { BtnStyle::Accent } else { BtnStyle::Func },
            BtnAct::DateSubMode(true),
            true,
        );

        // Helper closure to paint a Date Card (Year / Month / Day steppers + Today)
        let mut draw_date_card = |y0: f32, title: &str, dt: SimpleDate, base_id: u8, is_to: bool| {
            let card = Rect { left: PAD, top: y0, right: calc_w - PAD, bottom: y0 + 114.0 };
            c.fill(card, 8.0, card_bg);
            c.stroke(card, 8.0, border, 1.0);
            c.text(title, f_sec, Rect { left: card.left + 12.0, top: card.top + 8.0, right: card.left + 90.0, bottom: card.top + 26.0 }, sub);
            c.text(&dt.fmt_short(), f_mode_l, Rect { left: card.left + 70.0, top: card.top + 8.0, right: card.right - 74.0, bottom: card.top + 26.0 }, text);
            p.btn(
                Rect { left: card.right - 68.0, top: card.top + 6.0, right: card.right - 8.0, bottom: card.top + 28.0 },
                "Today",
                BtnStyle::Subtle,
                BtnAct::DateToday(is_to),
                true,
            );
            let cols = [("Year", dt.y.to_string(), base_id), ("Month", SimpleDate::month_name(dt.m)[..3].to_string(), base_id + 1), ("Day", dt.d.to_string(), base_id + 2)];
            let cw = (card.right - card.left - 32.0) / 3.0;
            for (i, (lbl, val, fid)) in cols.iter().enumerate() {
                let cx = card.left + 10.0 + i as f32 * (cw + 6.0);
                c.text(lbl, f_sub, Rect { left: cx, top: card.top + 32.0, right: cx + cw, bottom: card.top + 48.0 }, sub);
                p.btn(Rect { left: cx, top: card.top + 52.0, right: cx + 28.0, bottom: card.top + 82.0 }, "\u{2212}", BtnStyle::Func, BtnAct::DateStep(*fid, -1), true);
                c.text(val, f_mode, Rect { left: cx + 28.0, top: card.top + 52.0, right: cx + cw - 28.0, bottom: card.top + 82.0 }, text);
                p.btn(Rect { left: cx + cw - 28.0, top: card.top + 52.0, right: cx + cw, bottom: card.top + 82.0 }, "+", BtnStyle::Func, BtnAct::DateStep(*fid, 1), true);
                p.btn(Rect { left: cx, top: card.top + 86.0, right: cx + cw * 0.5 - 2.0, bottom: card.top + 106.0 }, "\u{2212}10", BtnStyle::Subtle, BtnAct::DateStep(*fid, -10), true);
                p.btn(Rect { left: cx + cw * 0.5 + 2.0, top: card.top + 86.0, right: cx + cw, bottom: card.top + 106.0 }, "+10", BtnStyle::Subtle, BtnAct::DateStep(*fid, 10), true);
            }
        };

        draw_date_card(90.0, "From", self.eng.date_from, 0, false);

        if !self.eng.date_add_mode {
            draw_date_card(214.0, "To", self.eng.date_to, 3, true);
            let (summary, days) = SimpleDate::diff_summary(self.eng.date_from, self.eng.date_to);
            let res_card = Rect { left: PAD, top: 342.0, right: calc_w - PAD, bottom: (self.h - PAD).max(450.0) };
            c.fill(res_card, 8.0, if main_hover == Some(BtnAct::DateCopyResult) { fn_hov } else { card_bg });
            c.stroke(res_card, 8.0, border, 1.0);
            c.text("Difference", f_sec, Rect { left: res_card.left + 14.0, top: res_card.top + 12.0, right: res_card.right - 14.0, bottom: res_card.top + 30.0 }, sub);
            let sum_font = if summary.len() > 26 { f_key } else { f_med };
            c.text(&summary, sum_font, Rect { left: res_card.left + 14.0, top: res_card.top + 34.0, right: res_card.right - 14.0, bottom: res_card.top + 74.0 }, self.accent);
            if days > 0 {
                c.text(&format!("{days} {}", if days == 1 { "day" } else { "days" }), f_expr, Rect { left: res_card.left + 14.0, top: res_card.top + 76.0, right: res_card.right - 14.0, bottom: res_card.top + 98.0 }, text);
            }
            c.text("Click to copy result", f_sub, Rect { left: res_card.left + 14.0, top: res_card.bottom - 26.0, right: res_card.right - 14.0, bottom: res_card.bottom - 8.0 }, sub);
            p.hits.push((res_card, BtnAct::DateCopyResult));
        } else {
            // Add / Subtract radio pills
            p.btn(
                Rect { left: PAD, top: 214.0, right: PAD + half, bottom: 244.0 },
                "Add",
                if self.eng.date_add_op { BtnStyle::Accent } else { BtnStyle::Func },
                BtnAct::DateAddOp(true),
                true,
            );
            p.btn(
                Rect { left: PAD + half + 6.0, top: 214.0, right: calc_w - PAD, bottom: 244.0 },
                "Subtract",
                if !self.eng.date_add_op { BtnStyle::Accent } else { BtnStyle::Func },
                BtnAct::DateAddOp(false),
                true,
            );
            // Delta steppers
            let dcard = Rect { left: PAD, top: 254.0, right: calc_w - PAD, bottom: 344.0 };
            c.fill(dcard, 8.0, card_bg);
            c.stroke(dcard, 8.0, border, 1.0);
            let cols = [("Years", self.eng.date_delta_y, 6u8), ("Months", self.eng.date_delta_m, 7u8), ("Days", self.eng.date_delta_d, 8u8)];
            let cw = (dcard.right - dcard.left - 32.0) / 3.0;
            for (i, (lbl, val, fid)) in cols.iter().enumerate() {
                let cx = dcard.left + 10.0 + i as f32 * (cw + 6.0);
                c.text(lbl, f_sub, Rect { left: cx, top: dcard.top + 8.0, right: cx + cw, bottom: dcard.top + 26.0 }, sub);
                p.btn(Rect { left: cx, top: dcard.top + 28.0, right: cx + 28.0, bottom: dcard.top + 58.0 }, "\u{2212}", BtnStyle::Func, BtnAct::DateStep(*fid, -1), true);
                c.text(&val.to_string(), f_mode, Rect { left: cx + 28.0, top: dcard.top + 28.0, right: cx + cw - 28.0, bottom: dcard.top + 58.0 }, text);
                p.btn(Rect { left: cx + cw - 28.0, top: dcard.top + 28.0, right: cx + cw, bottom: dcard.top + 58.0 }, "+", BtnStyle::Func, BtnAct::DateStep(*fid, 1), true);
                p.btn(Rect { left: cx, top: dcard.top + 62.0, right: cx + cw * 0.5 - 2.0, bottom: dcard.top + 82.0 }, "\u{2212}10", BtnStyle::Subtle, BtnAct::DateStep(*fid, -10), true);
                p.btn(Rect { left: cx + cw * 0.5 + 2.0, top: dcard.top + 62.0, right: cx + cw, bottom: dcard.top + 82.0 }, "+10", BtnStyle::Subtle, BtnAct::DateStep(*fid, 10), true);
            }
            let res = self.eng.date_add_result();
            let res_card = Rect { left: PAD, top: 356.0, right: calc_w - PAD, bottom: (self.h - PAD).max(450.0) };
            c.fill(res_card, 8.0, if main_hover == Some(BtnAct::DateCopyResult) { fn_hov } else { card_bg });
            c.stroke(res_card, 8.0, border, 1.0);
            c.text("Date", f_sec, Rect { left: res_card.left + 14.0, top: res_card.top + 12.0, right: res_card.right - 14.0, bottom: res_card.top + 30.0 }, sub);
            c.text(&res.fmt_long(), f_title, Rect { left: res_card.left + 14.0, top: res_card.top + 38.0, right: res_card.right - 14.0, bottom: res_card.top + 74.0 }, self.accent);
            c.text("Click to copy date", f_sub, Rect { left: res_card.left + 14.0, top: res_card.bottom - 26.0, right: res_card.right - 14.0, bottom: res_card.bottom - 8.0 }, sub);
            p.hits.push((res_card, BtnAct::DateCopyResult));
        }
    }
}
