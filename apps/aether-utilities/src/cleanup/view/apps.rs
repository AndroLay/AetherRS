//! The installed programs and how much room they take, with quick search, sort toggle,
//! app icons, aligned size columns, and subtle red hover feedback on Uninstall.

use super::*;
use super::view::{fmt_count, paint_scrollbar};

/// Subtle deterministic tint for each app's vector icon badge.
fn app_tint(name: &str) -> Color {
    const PAL: [(u8, u8, u8); 6] = [
        (78, 134, 232),
        (132, 108, 234),
        (56, 168, 146),
        (216, 142, 62),
        (206, 92, 136),
        (82, 166, 114),
    ];
    let h = name.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    let (r, g, b) = PAL[h % PAL.len()];
    rgba(r, g, b, 1.0)
}

/// Draw a crisp small app icon badge (28x28 DIP) with subtle app-window vector graphic / monogram.
fn draw_app_badge(c: &Canvas, r: Rect, name: &str, dark: bool, f_mono: &Font) {
    let tint = app_tint(name);
    let bg = Color { a: if dark { 0.22 } else { 0.14 }, ..tint };
    c.fill(r, 7.0, bg);
    c.stroke(r, 7.0, Color { a: if dark { 0.38 } else { 0.28 }, ..tint }, 1.0);
    let initial = name
        .chars()
        .find(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_ascii_uppercase().to_string());
    if let Some(ch) = initial {
        c.text(crate::lang::keep(&ch), f_mono, r, tint);
    } else {
        // Generic app window fallback icon
        let ir = Rect { left: r.left + 6.0, top: r.top + 7.0, right: r.right - 6.0, bottom: r.bottom - 7.0 };
        c.stroke(ir, 2.5, tint, 1.3);
        c.line(ir.left, ir.top + 4.5, ir.right, ir.top + 4.5, tint, 1.2);
    }
}

impl AppState {
    /// The rows, with search input, sort toggle, app icons, aligned size column, and red-hover Uninstall button.
    pub(super) fn paint_apps(&mut self, c: &Canvas, list_r: Rect, look: &Style) {
        let Style { dark, text, sub, row_hov, border, btn_bg, btn_hov, ref f_sec, ref f_body, ref f_sub, ref f_btn, .. } = *look;
        let vis = self.apps_visible_indices();

        let bar_h = 42.0;
        let bar_b = list_r.top + bar_h;
        c.fill(
            Rect { left: list_r.left, top: list_r.top, right: list_r.right, bottom: bar_b },
            0.0,
            if dark { rgba(255, 255, 255, 0.025) } else { rgba(0, 0, 0, 0.02) },
        );

        // Right: Sort dropdown/toggle (`Actual size ↓` / `Name A-Z`)
        let sort_lbl = match self.app_sort {
            AppSort::ActualDesc => "Actual size \u{2193}",
            AppSort::NameAsc => "Name A\u{2013}Z \u{2191}",
        };
        let sort_w = look.wide(c, sort_lbl, 114.0);
        let sort_r = Rect { left: list_r.right - 12.0 - sort_w, top: list_r.top + 7.0, right: list_r.right - 12.0, bottom: bar_b - 7.0 };
        c.fill(sort_r, 6.0, if self.hover == Hit::AppSortToggle { btn_hov } else { btn_bg });
        c.stroke(sort_r, 6.0, border, 1.0);
        c.text(sort_lbl, f_btn, sort_r, text);
        self.hits.push((sort_r, Hit::AppSortToggle));

        // Left: Quick search input (`Filter 109 apps...`)
        let search_w = (sort_r.left - list_r.left - 26.0).clamp(180.0, 320.0);
        let sr = Rect { left: list_r.left + 12.0, top: list_r.top + 7.0, right: list_r.left + 12.0 + search_w, bottom: bar_b - 7.0 };
        let search_bg = if dark { rgba(255, 255, 255, 0.05) } else { rgba(255, 255, 255, 0.92) };
        c.fill(sr, 6.0, search_bg);
        c.stroke(sr, 6.0, if !self.app_filter.is_empty() { Color { a: 0.65, ..self.accent } } else { border }, 1.0);
        // Magnifying glass vector icon
        let sx = sr.left + 14.0;
        let sy = (sr.top + sr.bottom) * 0.5 - 1.0;
        c.ring(sx, sy, 4.2, 1.3, 1.0, rgba(0, 0, 0, 0.0), sub);
        c.line(sx + 3.0, sy + 3.0, sx + 6.2, sy + 6.2, sub, 1.4);

        let text_r = Rect { left: sr.left + 26.0, top: sr.top, right: sr.right - 24.0, bottom: sr.bottom };
        if self.app_filter.is_empty() {
            let cue = format!("Filter {} apps\u{2026}", fmt_count(self.apps.len() as u64));
            c.text(&cue, f_sub, text_r, sub);
            c.text_cursor(text_r.left, sr.top + 5.0, sr.bottom - 5.0);
        } else {
            c.text(crate::lang::keep(&self.app_filter), f_sub, text_r, text);
            let tw = c.text_w(crate::lang::keep(&self.app_filter), f_sub);
            c.text_cursor((text_r.left + tw).min(text_r.right), sr.top + 5.0, sr.bottom - 5.0);
            let clr_r = Rect { left: sr.right - 22.0, top: sr.top + 3.0, right: sr.right - 3.0, bottom: sr.bottom - 3.0 };
            if self.hover == Hit::AppFilterClear {
                c.fill(clr_r, 4.0, btn_hov);
            }
            let cx = (clr_r.left + clr_r.right) * 0.5;
            let cy = (clr_r.top + clr_r.bottom) * 0.5;
            let cc = if self.hover == Hit::AppFilterClear { text } else { sub };
            c.line(cx - 3.5, cy - 3.5, cx + 3.5, cy + 3.5, cc, 1.3);
            c.line(cx + 3.5, cy - 3.5, cx - 3.5, cy + 3.5, cc, 1.3);
            self.hits.push((clr_r, Hit::AppFilterClear));
        }

        // Middle summary count when room allows
        let mid_l = sr.right + 12.0;
        if sort_r.left - mid_l > 110.0 {
            let cnt = if self.apps_scanning {
                "Measuring disk usage\u{2026}".into()
            } else if !self.app_filter.is_empty() {
                format!("{} of {} shown", fmt_count(vis.len() as u64), fmt_count(self.apps.len() as u64))
            } else {
                format!("{} installed apps", fmt_count(self.apps.len() as u64))
            };
            c.text(&cnt, f_sub, Rect { left: mid_l, top: list_r.top + 11.0, right: sort_r.left - 10.0, bottom: bar_b - 6.0 }, sub);
        }

        c.line(list_r.left, bar_b, list_r.right, bar_b, border, 1.0);

        let rows_r = Rect { left: list_r.left, top: bar_b + 1.0, right: list_r.right, bottom: list_r.bottom };
        c.set_clip(Some(rows_r));
        if self.apps_scanning {
            c.text("Measuring installed applications...", f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
        } else if vis.is_empty() {
            let msg = if self.apps.is_empty() {
                "No installed applications detected."
            } else {
                "No applications match your filter."
            };
            c.text(msg, f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
        } else {
            let f_mono = Font::new("Segoe UI Variable Text", 12.0, 700, true, self.scale);
            let mut y = rows_r.top + 6.0 - c.glide(1, self.scroll);
            let pill_bg = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.06) };
            let un_w = look.wide(c, "Uninstall", 78.0);
            // P0 #6: Always reserve a uniform `Open` slot width so every row's Size column aligns vertically!
            let open_w = look.wide(c, "Open", 58.0);
            let red_bg = if dark { rgba(224, 62, 62, 0.24) } else { rgba(220, 38, 38, 0.14) };
            let red_border = if dark { rgba(242, 92, 92, 0.65) } else { rgba(220, 38, 38, 0.45) };
            let red_fg = if dark { rgba(255, 140, 136, 1.0) } else { rgba(185, 28, 28, 1.0) };

            for i in vis {
                let app = &self.apps[i];
                let rr = Rect { left: list_r.left + 8.0, top: y, right: list_r.right - 14.0, bottom: y + 52.0 };
                if rr.bottom >= rows_r.top && rr.top <= rows_r.bottom {
                    let un_hot = self.hover == Hit::AppUninstall(i);
                    let op_hot = self.hover == Hit::AppOpen(i);
                    if un_hot || op_hot {
                        c.fill(rr, 6.0, row_hov);
                    }
                    let un_r = Rect { left: rr.right - 10.0 - un_w, top: rr.top + 12.0, right: rr.right - 10.0, bottom: rr.top + 40.0 };
                    c.fill(un_r, 5.0, if un_hot { red_bg } else { btn_bg });
                    c.stroke(un_r, 5.0, if un_hot { red_border } else { border }, 1.0);
                    c.text("Uninstall", f_btn, un_r, if un_hot { red_fg } else { text });
                    self.hits.push((un_r, Hit::AppUninstall(i)));

                    let ob_r = Rect { left: un_r.left - 8.0 - open_w, top: rr.top + 12.0, right: un_r.left - 8.0, bottom: rr.top + 40.0 };
                    if app.location.is_some() {
                        c.fill(ob_r, 5.0, if op_hot { btn_hov } else { btn_bg });
                        c.stroke(ob_r, 5.0, border, 1.0);
                        c.text("Open", f_btn, ob_r, text);
                        self.hits.push((ob_r, Hit::AppOpen(i)));
                    }
                    let right_edge = ob_r.left - 14.0;

                    // Vertically aligned Size column (Actual vs Reported)
                    let (top_sz, bot_sz) = match (app.actual_bytes, app.reported_bytes) {
                        (Some(a), Some(r)) => (format!("Actual: {}", scan::fmt_bytes(a)), format!("Reported: {}", scan::fmt_bytes(r))),
                        (Some(a), None) => (format!("Actual: {}", scan::fmt_bytes(a)), "Measured on disk".into()),
                        (None, Some(r)) => (format!("Reported: {}", scan::fmt_bytes(r)), "Installer estimate".into()),
                        (None, None) => ("Size unavailable".into(), String::new()),
                    };
                    let top_w = c.text_w(&top_sz, f_sec) + 4.0;
                    let bot_w = c.text_w(&bot_sz, f_sub) + 4.0;
                    let sz_block_w = top_w.max(bot_w).max(118.0);
                    let sz_left = (right_edge - sz_block_w).max(rr.left + 230.0);
                    c.text(&top_sz, f_sec, Rect { left: (right_edge - top_w).max(sz_left), top: rr.top + 8.0, right: right_edge, bottom: rr.top + 27.0 }, text);
                    if !bot_sz.is_empty() {
                        c.text(&bot_sz, f_sub, Rect { left: (right_edge - bot_w).max(sz_left), top: rr.top + 28.0, right: right_edge, bottom: rr.top + 46.0 }, sub);
                    }

                    // P1 #1: Small app icon on the left of the name
                    let ic_r = Rect { left: rr.left + 12.0, top: rr.top + 12.0, right: rr.left + 40.0, bottom: rr.top + 40.0 };
                    draw_app_badge(c, ic_r, &app.name, dark, &f_mono);

                    let text_l = ic_r.right + 12.0;
                    let name_max = (sz_left - text_l - 76.0).max(100.0);
                    let nw = c.text_w(&app.name, f_body).min(name_max);
                    c.text(crate::lang::keep(&app.name), f_body, Rect { left: text_l, top: rr.top + 7.0, right: text_l + nw + 2.0, bottom: rr.top + 26.0 }, text);

                    let tw = c.text_w(app.install_type, f_sub) + 12.0;
                    let tr = Rect { left: text_l + nw + 10.0, top: rr.top + 7.0, right: (text_l + nw + 10.0 + tw).min(sz_left - 8.0), bottom: rr.top + 25.0 };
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
                    c.text(crate::lang::keep(&sub_line), f_sub, Rect { left: text_l, top: rr.top + 28.0, right: sz_left - 10.0, bottom: rr.top + 46.0 }, sub);
                }
                y += 58.0;
            }
        }
        paint_scrollbar(c, rows_r, self.scroll, self.max_scroll(), dark);
    }
}
