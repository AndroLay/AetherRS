//! What can be cleaned up, one row for each kind of file.

use super::*;

impl AppState {
    /// The rows with their ticks.
    pub(super) fn paint_list(&mut self, c: &Canvas, list_r: Rect, look: &Style) {
        let Style { dark, text, sub, row_hov, border, btn_bg, btn_hov, ref f_sec, ref f_body, ref f_sub, ref f_btn, ref f_ico, .. } = *look;
        // Compact top selection bar inside the card so all 5 tabs have clean room above.
        let bar_h = 38.0;
        let bar_b = list_r.top + bar_h;
        c.fill(Rect { left: list_r.left, top: list_r.top, right: list_r.right, bottom: bar_b }, 0.0, if dark { rgba(255, 255, 255, 0.025) } else { rgba(0, 0, 0, 0.02) });
        let none_r = Rect { left: list_r.right - 12.0 - look.wide(c, "Select none", 78.0), top: list_r.top + 5.0, right: list_r.right - 12.0, bottom: bar_b - 5.0 };
        c.fill(none_r, 5.0, if self.hover == Hit::SelectNone { btn_hov } else { btn_bg });
        c.stroke(none_r, 5.0, border, 1.0);
        c.text("Select none", f_btn, none_r, text);
        if !self.confirm_open {
            self.hits.push((none_r, Hit::SelectNone));
        }
        let all_r = Rect { left: none_r.left - 8.0 - look.wide(c, "Select all", 76.0), top: list_r.top + 5.0, right: none_r.left - 8.0, bottom: bar_b - 5.0 };
        c.fill(all_r, 5.0, if self.hover == Hit::SelectAll { btn_hov } else { btn_bg });
        c.stroke(all_r, 5.0, border, 1.0);
        c.text("Select all", f_btn, all_r, text);
        if !self.confirm_open {
            self.hits.push((all_r, Hit::SelectAll));
        }
        c.text("Review items carefully before deleting.", f_sub, Rect { left: list_r.left + 14.0, top: list_r.top + 10.0, right: all_r.left - 12.0, bottom: bar_b - 6.0 }, sub);
        c.line(list_r.left, bar_b, list_r.right, bar_b, border, 1.0);

        let rows_r = Rect { left: list_r.left, top: bar_b + 1.0, right: list_r.right, bottom: list_r.bottom };
        c.set_clip(Some(rows_r));
        let mut y = rows_r.top + 6.0 - c.glide(1, self.scroll);
        for (i, cat) in self.cats.iter().enumerate() {
            let rr = Rect { left: list_r.left + 8.0, top: y, right: list_r.right - 14.0, bottom: y + 54.0 };
            if rr.bottom >= rows_r.top && rr.top <= rows_r.bottom {
                if self.hover == Hit::Row(i) {
                    c.fill(rr, 6.0, row_hov);
                }
                // Checkbox
                let cb = Rect { left: rr.left + 10.0, top: rr.top + 17.0, right: rr.left + 30.0, bottom: rr.top + 37.0 };
                if cat.checked {
                    c.fill(cb, 4.0, self.accent);
                    c.text("\u{E73E}", f_ico, cb, rgba(255, 255, 255, 1.0));
                } else {
                    c.stroke(cb, 4.0, sub, 1.3);
                }
                // Name + admin badge + description
                let title = if cat.needs_admin { format!("{} (Admin)", cat.name) } else { cat.name.to_string() };
                c.text(&title, f_body, Rect { left: rr.left + 42.0, top: rr.top + 7.0, right: rr.right - 130.0, bottom: rr.top + 27.0 }, text);
                c.text(cat.desc, f_sub, Rect { left: rr.left + 42.0, top: rr.top + 28.0, right: rr.right - 130.0, bottom: rr.top + 48.0 }, sub);
                // Right-aligned size & file count
                let sz_s = if self.scanning { "...".into() } else { scan::fmt_bytes(cat.bytes) };
                let sz_w = c.text_w(&sz_s, f_sec) + 4.0;
                c.text(&sz_s, f_sec, Rect { left: rr.right - 12.0 - sz_w, top: rr.top + 8.0, right: rr.right - 12.0, bottom: rr.top + 28.0 }, text);
                let fc_s = format!("{} items", cat.files);
                let fc_w = c.text_w(&fc_s, f_sub) + 4.0;
                c.text(&fc_s, f_sub, Rect { left: rr.right - 12.0 - fc_w, top: rr.top + 29.0, right: rr.right - 12.0, bottom: rr.top + 47.0 }, sub);

                if !self.confirm_open {
                    self.hits.push((rr, Hit::Row(i)));
                }
            }
            y += 60.0;
        }
    }
}
