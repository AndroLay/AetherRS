//! The question before anything is deleted.

use super::*;

impl AppState {
    /// Lies over the window; nothing below it can be clicked.
    pub(super) fn paint_confirm(&mut self, c: &Canvas, look: &Style, (sel_bytes, sel_files): (u64, u64)) {
        let Style { dark, text, sub, border, btn_bg, btn_hov, ref f_h1, ref f_body, ref f_sub, ref f_btn, .. } = *look;
        self.hits.clear();
        c.fill(Rect { left: 0.0, top: 0.0, right: self.w, bottom: self.h }, 0.0, rgba(0, 0, 0, 0.56));
        let mw = 460.0f32.min(self.w - 40.0);
        let rows_preview: Vec<(String, u64)> = if self.confirm_dev {
            self.dev_targets
                .iter()
                .filter(|x| x.checked)
                .map(|t| {
                    let leaf = t.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    (format!("{} / {}", t.project, leaf), t.bytes)
                })
                .collect()
        } else {
            self.cats.iter().filter(|x| x.checked).map(|x| (x.name.to_string(), x.bytes)).collect()
        };
        let has_active_dev = self.confirm_dev && self.dev_targets.iter().any(|x| x.checked && x.active_project);
        let extra_h = if has_active_dev { 26.0 } else { 0.0 };
        let mh = (186.0 + extra_h + (rows_preview.len().min(7) as f32 * 24.0)).min(self.h - 40.0);
        let mx = (self.w - mw) * 0.5;
        let my = (self.h - mh) * 0.5;
        let mr = Rect { left: mx, top: my, right: mx + mw, bottom: my + mh };
        chrome::draw_card(
            c,
            mr,
            14.0,
            dark,
            if dark { crate::canvas::tint(true, 0.09) } else { rgba(250, 250, 252, 0.98) },
            border,
        );

        c.text(
            if self.dry_run { "Confirm Dry-Run Cleanup" } else { "Permanently delete these files?" },
            f_h1,
            Rect { left: mx + 20.0, top: my + 16.0, right: mx + mw - 20.0, bottom: my + 44.0 },
            text,
        );
        c.text(
            &format!("Total to free: {} ({} items). This cannot be undone.", scan::fmt_bytes(sel_bytes), view::fmt_count(sel_files)),
            f_sub,
            Rect { left: mx + 20.0, top: my + 48.0, right: mx + mw - 20.0, bottom: my + 68.0 },
            sub,
        );

        let mut cy = my + 74.0;
        if has_active_dev {
            let warn_col = if dark { rgba(255, 200, 90, 1.0) } else { rgba(161, 82, 0, 1.0) };
            c.text(
                "Warning: includes active project folders modified recently.",
                f_sub,
                Rect { left: mx + 20.0, top: cy, right: mx + mw - 20.0, bottom: cy + 20.0 },
                warn_col,
            );
            cy += 24.0;
        }
        for (name, bytes) in rows_preview.iter().take(7) {
            c.text(crate::lang::keep(name), f_body, Rect { left: mx + 24.0, top: cy, right: mx + mw - 120.0, bottom: cy + 20.0 }, text);
            let sz = scan::fmt_bytes(*bytes);
            let sw = c.text_w(&sz, f_sub) + 4.0;
            c.text(&sz, f_sub, Rect { left: mx + mw - 24.0 - sw, top: cy + 1.0, right: mx + mw - 24.0, bottom: cy + 20.0 }, sub);
            cy += 24.0;
        }

        let cancel_r = Rect { left: mx + 20.0, top: my + mh - 52.0, right: mx + mw * 0.5 - 6.0, bottom: my + mh - 16.0 };
        let del_r = Rect { left: mx + mw * 0.5 + 6.0, top: my + mh - 52.0, right: mx + mw - 20.0, bottom: my + mh - 16.0 };
        c.fill(cancel_r, 6.0, if self.hover == Hit::ConfirmCancel { btn_hov } else { btn_bg });
        c.stroke(cancel_r, 6.0, border, 1.0);
        c.text("Cancel", f_btn, cancel_r, text);
        self.hits.push((cancel_r, Hit::ConfirmCancel));

        let del_bg = if self.dry_run { self.accent } else { rgba(196, 43, 28, 1.0) };
        let del_fg = if self.dry_run { view::on_accent(self.accent) } else { rgba(255, 255, 255, 1.0) };
        c.fill(del_r, 6.0, del_bg);
        c.text(if self.dry_run { "Run dry-run" } else { "Delete files" }, f_btn, del_r, del_fg);
        self.hits.push((del_r, Hit::ConfirmDelete));
    }
}
