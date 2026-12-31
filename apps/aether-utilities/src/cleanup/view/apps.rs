//! The installed programs and how much room they take.

use super::*;

impl AppState {
    /// The rows, each with the button that removes the program.
    pub(super) fn paint_apps(&mut self, c: &Canvas, list_r: Rect, look: &Style) {
        let Style { dark, text, sub, row_hov, border, btn_bg, btn_hov, ref f_sec, ref f_body, ref f_sub, ref f_btn, .. } = *look;
        let bar_h = 36.0;
        let bar_b = list_r.top + bar_h;
        c.fill(Rect { left: list_r.left, top: list_r.top, right: list_r.right, bottom: bar_b }, 0.0, if dark { rgba(255, 255, 255, 0.025) } else { rgba(0, 0, 0, 0.02) });
        let head_lbl = if self.apps_scanning {
            "Scanning installed applications and measuring disk usage...".into()
        } else {
            format!("{} installed apps \u{b7} Actual disk usage vs Windows Installer reported size", self.apps.len())
        };
        c.text(&head_lbl, f_sub, Rect { left: list_r.left + 14.0, top: list_r.top + 9.0, right: list_r.right - 14.0, bottom: bar_b - 6.0 }, sub);
        c.line(list_r.left, bar_b, list_r.right, bar_b, border, 1.0);

        let rows_r = Rect { left: list_r.left, top: bar_b + 1.0, right: list_r.right, bottom: list_r.bottom };
        c.set_clip(Some(rows_r));
        if self.apps_scanning {
            c.text("Measuring installed applications...", f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
        } else if self.apps.is_empty() {
            c.text("No installed applications detected.", f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
        } else {
            let mut y = rows_r.top + 6.0 - c.glide(1, self.scroll);
            let pill_bg = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.06) };
            for (i, app) in self.apps.iter().enumerate() {
                let rr = Rect { left: list_r.left + 8.0, top: y, right: list_r.right - 14.0, bottom: y + 52.0 };
                if rr.bottom >= rows_r.top && rr.top <= rows_r.bottom {
                    if self.hover == Hit::AppOpen(i) || self.hover == Hit::AppUninstall(i) {
                        c.fill(rr, 6.0, row_hov);
                    }
                    let un_w = look.wide(c, "Uninstall", 78.0);
                    let un_r = Rect { left: rr.right - 10.0 - un_w, top: rr.top + 12.0, right: rr.right - 10.0, bottom: rr.top + 40.0 };
                    c.fill(un_r, 5.0, if self.hover == Hit::AppUninstall(i) { btn_hov } else { btn_bg });
                    c.stroke(un_r, 5.0, border, 1.0);
                    c.text("Uninstall", f_btn, un_r, text);
                    self.hits.push((un_r, Hit::AppUninstall(i)));

                    let mut right_edge = un_r.left - 8.0;
                    if app.location.is_some() {
                        let ob_w = look.wide(c, "Open", 58.0);
                        let ob = Rect { left: right_edge - ob_w, top: rr.top + 12.0, right: right_edge, bottom: rr.top + 40.0 };
                        c.fill(ob, 5.0, if self.hover == Hit::AppOpen(i) { btn_hov } else { btn_bg });
                        c.stroke(ob, 5.0, border, 1.0);
                        c.text("Open", f_btn, ob, text);
                        self.hits.push((ob, Hit::AppOpen(i)));
                        right_edge = ob.left - 12.0;
                    }

                    // Size column clearly distinguishing Actual vs Reported
                    let (top_sz, bot_sz) = match (app.actual_bytes, app.reported_bytes) {
                        (Some(a), Some(r)) => (format!("Actual: {}", scan::fmt_bytes(a)), format!("Reported: {}", scan::fmt_bytes(r))),
                        (Some(a), None) => (format!("Actual: {}", scan::fmt_bytes(a)), "Measured on disk".into()),
                        (None, Some(r)) => (format!("Reported: {}", scan::fmt_bytes(r)), "Installer estimate".into()),
                        (None, None) => ("Size unavailable".into(), String::new()),
                    };
                    let sz_w = c.text_w(&top_sz, f_sec).max(c.text_w(&bot_sz, f_sub)) + 8.0;
                    let sz_left = (right_edge - sz_w).max(rr.left + 220.0);
                    c.text(&top_sz, f_sec, Rect { left: sz_left, top: rr.top + 8.0, right: right_edge, bottom: rr.top + 27.0 }, text);
                    if !bot_sz.is_empty() {
                        c.text(&bot_sz, f_sub, Rect { left: sz_left, top: rr.top + 28.0, right: right_edge, bottom: rr.top + 46.0 }, sub);
                    }

                    let name_max = (sz_left - rr.left - 76.0).max(110.0);
                    let nw = c.text_w(&app.name, f_body).min(name_max);
                    c.text(crate::lang::keep(&app.name), f_body, Rect { left: rr.left + 12.0, top: rr.top + 7.0, right: rr.left + 14.0 + nw, bottom: rr.top + 26.0 }, text);

                    let tw = c.text_w(app.install_type, f_sub) + 12.0;
                    let tr = Rect { left: rr.left + 22.0 + nw, top: rr.top + 7.0, right: (rr.left + 22.0 + nw + tw).min(sz_left - 8.0), bottom: rr.top + 25.0 };
                    if tr.right > tr.left + 20.0 {
                        c.fill(tr, 4.0, pill_bg);
                        c.text(crate::lang::keep(app.install_type), f_sub, Rect { left: tr.left + 6.0, top: tr.top + 1.0, right: tr.right - 4.0, bottom: tr.bottom }, sub);
                    }

                    let mut meta = Vec::new();
                    if !app.publisher.is_empty() {
                        meta.push(app.publisher.as_str());
                    }
                    if !app.version.is_empty() {
                        meta.push(app.version.as_str());
                    }
                    let loc_s = app.location.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                    let sub_line = if !loc_s.is_empty() {
                        if meta.is_empty() { loc_s } else { format!("{} \u{b7} {}", meta.join(" \u{b7} "), loc_s) }
                    } else if meta.is_empty() {
                        "Install folder not reported".into()
                    } else {
                        meta.join(" \u{b7} ")
                    };
                    c.text(crate::lang::keep(&sub_line), f_sub, Rect { left: rr.left + 12.0, top: rr.top + 28.0, right: sz_left - 10.0, bottom: rr.top + 46.0 }, sub);
                }
                y += 58.0;
            }
        }
    }
}
