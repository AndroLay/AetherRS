//! Folders that a build can make again, one row for each.

use super::*;
use super::view::{fmt_count, on_accent, paint_scrollbar};

impl AppState {
    /// The rows, and choosing by age.
    pub(super) fn paint_developer(&mut self, c: &Canvas, list_r: Rect, look: &Style) {
        let Style { dark, text, sub, row_hov, border, btn_bg, btn_hov, ref f_sec, ref f_body, ref f_sub, ref f_btn, ref f_ico, .. } = *look;
        let vis = self.dev_visible_indices();
        let stale_bytes: u64 = vis
            .iter()
            .filter_map(|&i| self.dev_targets.get(i))
            .filter(|t| !t.active_project && t.age_days >= 14)
            .map(|t| t.bytes)
            .sum();

        let bar_h = 40.0;
        let bar_b = list_r.top + bar_h;
        c.fill(Rect { left: list_r.left, top: list_r.top, right: list_r.right, bottom: bar_b }, 0.0, if dark { rgba(255, 255, 255, 0.025) } else { rgba(0, 0, 0, 0.02) });

        let none_r = Rect { left: list_r.right - 12.0 - look.wide(c, "Select none", 76.0), top: list_r.top + 6.0, right: list_r.right - 12.0, bottom: bar_b - 6.0 };
        c.fill(none_r, 5.0, if self.hover == Hit::DevSelectNone { btn_hov } else { btn_bg });
        c.stroke(none_r, 5.0, border, 1.0);
        c.text("Select none", f_btn, none_r, text);
        if !self.confirm_open {
            self.hits.push((none_r, Hit::DevSelectNone));
        }

        // P1 #2: Show estimated size on "Select stale" button (e.g. "Select stale (9.1 GB)")
        let stale_lbl = if stale_bytes > 0 {
            format!("Select stale ({})", scan::fmt_bytes(stale_bytes))
        } else {
            "Select stale (>14d)".to_string()
        };
        let stale_r = Rect { left: none_r.left - 8.0 - look.wide(c, &stale_lbl, 128.0), top: list_r.top + 6.0, right: none_r.left - 8.0, bottom: bar_b - 6.0 };
        c.fill(stale_r, 5.0, if self.hover == Hit::DevSelectStale { btn_hov } else { btn_bg });
        c.stroke(stale_r, 5.0, border, 1.0);
        c.text(&stale_lbl, f_btn, stale_r, text);
        if !self.confirm_open {
            self.hits.push((stale_r, Hit::DevSelectStale));
        }

        let pick_r = Rect { left: stale_r.left - 8.0 - look.wide(c, "Pick folder...", 92.0), top: list_r.top + 6.0, right: stale_r.left - 8.0, bottom: bar_b - 6.0 };
        c.fill(pick_r, 5.0, if self.hover == Hit::DevPickRoot { btn_hov } else { btn_bg });
        c.stroke(pick_r, 5.0, border, 1.0);
        c.text("Pick folder...", f_btn, pick_r, text);
        if !self.confirm_open {
            self.hits.push((pick_r, Hit::DevPickRoot));
        }

        // P0 #3: Clear synchronized scope label matching drive selector (`All drives` vs active drive vs picked folder)
        let scope_lbl = match &self.dev_root {
            Some(p) => format!("Folder: {}", p.to_string_lossy()),
            None if self.dev_all_drives => format!("Scope: All drives ({} build folders)", fmt_count(vis.len() as u64)),
            None => {
                let dr = self.drives.get(self.drive_idx).map(|d| d.root.trim_end_matches('\\')).unwrap_or("C:");
                format!("Scope: {dr} only ({} build folders)", fmt_count(vis.len() as u64))
            }
        };
        c.text(&scope_lbl, f_sub, Rect { left: list_r.left + 14.0, top: list_r.top + 11.0, right: pick_r.left - 12.0, bottom: bar_b - 6.0 }, sub);
        c.line(list_r.left, bar_b, list_r.right, bar_b, border, 1.0);

        let rows_r = Rect { left: list_r.left, top: bar_b + 1.0, right: list_r.right, bottom: list_r.bottom };
        c.set_clip(Some(rows_r));
        if self.dev_scanning {
            c.text("Scanning developer build folders...", f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
        } else if vis.is_empty() {
            let msg = if !self.dev_all_drives && !self.dev_targets.is_empty() {
                "No developer build folders on this drive. Click All drives above or Pick folder..."
            } else {
                "No rebuildable developer build folders found. Click Pick folder... to scan another directory."
            };
            c.text(msg, f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
        } else {
            let mut y = rows_r.top + 6.0 - c.glide(1, self.scroll);
            let amber_bg = if dark { rgba(245, 166, 35, 0.22) } else { rgba(217, 119, 6, 0.16) };
            let amber_fg = if dark { rgba(255, 200, 90, 1.0) } else { rgba(161, 82, 0, 1.0) };
            let stale_bg = if dark { rgba(148, 163, 184, 0.16) } else { rgba(100, 116, 139, 0.13) };
            let stale_fg = if dark { rgba(176, 188, 206, 0.95) } else { rgba(71, 85, 105, 1.0) };
            let pill_bg = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.06) };
            let check_ink = on_accent(self.accent);

            for i in vis {
                let t = &self.dev_targets[i];
                let rr = Rect { left: list_r.left + 8.0, top: y, right: list_r.right - 14.0, bottom: y + 56.0 };
                if rr.bottom >= rows_r.top && rr.top <= rows_r.bottom {
                    if self.hover == Hit::DevRow(i) {
                        c.fill(rr, 6.0, row_hov);
                    }
                    let cb = Rect { left: rr.left + 10.0, top: rr.top + 18.0, right: rr.left + 30.0, bottom: rr.top + 38.0 };
                    if t.checked {
                        c.fill(cb, 4.0, self.accent);
                        c.text("\u{E73E}", f_ico, cb, check_ink);
                    } else {
                        c.stroke(cb, 4.0, sub, 1.3);
                    }
                    let folder_name = t.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let title = format!("{} / {}", t.project, folder_name);
                    let tw = c.text_w(&title, f_body).min((rr.right - rr.left - 360.0).max(120.0));
                    c.text(crate::lang::keep(&title), f_body, Rect { left: rr.left + 42.0, top: rr.top + 7.0, right: rr.left + 44.0 + tw, bottom: rr.top + 27.0 }, text);

                    let mut px = rr.left + 52.0 + tw;
                    let eco_w = c.text_w(t.ecosystem, f_sub) + 14.0;
                    let eco_r = Rect { left: px, top: rr.top + 8.0, right: (px + eco_w).min(rr.right - 220.0), bottom: rr.top + 26.0 };
                    if eco_r.right > eco_r.left + 20.0 {
                        c.fill(eco_r, 4.0, pill_bg);
                        c.text(crate::lang::keep(t.ecosystem), f_sub, Rect { left: eco_r.left + 7.0, top: eco_r.top + 1.0, right: eco_r.right - 4.0, bottom: eco_r.bottom }, sub);
                        px = eco_r.right + 6.0;
                    }
                    // P1 #2: Paired `Active` (amber) vs `Stale` (muted slate, >14d) status badge
                    if t.active_project {
                        let aw = c.text_w("Active", f_sub) + 14.0;
                        let ar = Rect { left: px, top: rr.top + 8.0, right: (px + aw).min(rr.right - 165.0), bottom: rr.top + 26.0 };
                        if ar.right > ar.left + 24.0 {
                            c.fill(ar, 4.0, amber_bg);
                            c.text("Active", f_sub, Rect { left: ar.left + 7.0, top: ar.top + 1.0, right: ar.right - 4.0, bottom: ar.bottom }, amber_fg);
                        }
                    } else if t.age_days >= 14 {
                        let sw = c.text_w("Stale", f_sub) + 14.0;
                        let sr = Rect { left: px, top: rr.top + 8.0, right: (px + sw).min(rr.right - 165.0), bottom: rr.top + 26.0 };
                        if sr.right > sr.left + 24.0 {
                            c.fill(sr, 4.0, stale_bg);
                            c.text("Stale", f_sub, Rect { left: sr.left + 7.0, top: sr.top + 1.0, right: sr.right - 4.0, bottom: sr.bottom }, stale_fg);
                        }
                    }

                    let age_s = if t.age_days == 0 {
                        "Modified today".into()
                    } else {
                        format!("Modified {}d ago", t.age_days)
                    };
                    let detail = format!("{} \u{b7} {} \u{b7} {}", t.kind_label, age_s, t.path.to_string_lossy());
                    c.text(crate::lang::keep(&detail), f_sub, Rect { left: rr.left + 42.0, top: rr.top + 30.0, right: rr.right - 190.0, bottom: rr.top + 49.0 }, sub);

                    let ob = Rect { left: rr.right - 66.0, top: rr.top + 14.0, right: rr.right - 10.0, bottom: rr.top + 42.0 };
                    c.fill(ob, 5.0, if self.hover == Hit::DevOpen(i) { btn_hov } else { btn_bg });
                    c.stroke(ob, 5.0, border, 1.0);
                    c.text("Open", f_btn, ob, text);

                    let sz_s = scan::fmt_bytes(t.bytes);
                    let sz_w = c.text_w(&sz_s, f_sec) + 4.0;
                    c.text(&sz_s, f_sec, Rect { left: ob.left - 12.0 - sz_w, top: rr.top + 9.0, right: ob.left - 12.0, bottom: rr.top + 28.0 }, text);
                    let fc_s = format!("{} items", fmt_count(t.files));
                    let fc_w = c.text_w(&fc_s, f_sub) + 4.0;
                    c.text(&fc_s, f_sub, Rect { left: ob.left - 12.0 - fc_w, top: rr.top + 30.0, right: ob.left - 12.0, bottom: rr.top + 48.0 }, sub);

                    if !self.confirm_open {
                        self.hits.push((rr, Hit::DevRow(i)));
                        self.hits.push((ob, Hit::DevOpen(i)));
                    }
                }
                y += 62.0;
            }
        }
        paint_scrollbar(c, rows_r, self.scroll, self.max_scroll(), dark);
    }
}
