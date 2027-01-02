//! What the window shows. Each tab has a file; here are the parts that all of them share.

use super::*;

mod apps;
mod boxes;
mod confirm;
mod developer;
mod list;
mod storage;

/// High-contrast ink color (`#0b0d14` on bright cyan/light accents, white on deep indigo/dark accents).
pub(in crate::cleanup) fn on_accent(c: Color) -> Color {
    let lum = c.r * 0.299 + c.g * 0.587 + c.b * 0.114;
    if lum > 0.55 {
        rgba(11, 13, 20, 1.0)
    } else {
        rgba(255, 255, 255, 1.0)
    }
}

/// Format an integer with comma thousand separators (e.g. `157,493`).
pub(in crate::cleanup) fn fmt_count(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Paint a crisp thin vertical scrollbar thumb along the right edge of `viewport` when content overflows.
pub(in crate::cleanup) fn paint_scrollbar(c: &Canvas, viewport: Rect, scroll: f32, max_scroll: f32, dark: bool) {
    if max_scroll <= 0.5 {
        return;
    }
    let view_h = (viewport.bottom - viewport.top).max(1.0);
    let total_h = view_h + max_scroll;
    let track_h = (view_h - 10.0).max(1.0);
    let thumb_h = (track_h * (view_h / total_h)).clamp(26.0, track_h);
    let frac = (scroll / max_scroll).clamp(0.0, 1.0);
    let ty = viewport.top + 5.0 + (track_h - thumb_h) * frac;
    let col = if dark { rgba(255, 255, 255, 0.24) } else { rgba(0, 0, 0, 0.24) };
    c.fill(
        Rect { left: viewport.right - 6.5, top: ty, right: viewport.right - 2.5, bottom: ty + thumb_h },
        2.0,
        col,
    );
}

/// Colors and fonts of one picture of the window.
struct Style {
    dark: bool,
    text: Color,
    sub: Color,
    card: Color,
    row_hov: Color,
    border: Color,
    btn_bg: Color,
    btn_hov: Color,
    f_h1: Font,
    f_sec: Font,
    f_body: Font,
    f_sub: Font,
    f_btn: Font,
    f_ico: Font,
}

impl Style {
    fn new(dark: bool, scale: f32) -> Style {
        let text = if dark { rgba(244, 244, 246, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.82) };
        let row_hov = if dark { rgba(255, 255, 255, 0.06) } else { rgba(0, 0, 0, 0.04) };
        let border = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(242, 242, 246, 0.98) };

        let f_h1 = Font::new("Segoe UI Variable Display", 17.5, 600, false, scale);
        let f_sec = Font::new("Segoe UI Variable Text", 13.0, 600, false, scale);
        let f_body = Font::new("Segoe UI Variable Text", 13.0, 500, false, scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, true, scale);
        let f_ico = Font::new("Segoe Fluent Icons", 13.0, 400, true, scale);
        Style { dark, text, sub, card, row_hov, border, btn_bg, btn_hov, f_h1, f_sec, f_body, f_sub, f_btn, f_ico }
    }

    /// How wide a button with this text is.
    fn wide(&self, c: &Canvas, s: &str, least: f32) -> f32 {
        (c.text_w(s, &self.f_btn) + 22.0).max(least)
    }
}

impl AppState {
    pub(super) fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_with(hdc, &self.hits);
        });
    }

    fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        self.hits.clear();

        let dark = self.dark;
        let look = &Style::new(dark, self.scale);
        let Style { text, sub, card, row_hov, border, btn_bg, btn_hov, ref f_h1, ref f_sub, ref f_btn, .. } = *look;
        let accent_ink = on_accent(self.accent);

        let pad = 20.0f32;
        let title_str = if self.sandbox.is_some() {
            "Disk Cleanup & Storage (Sandbox)"
        } else if self.dry_run {
            "Disk Cleanup & Storage (Dry Run)"
        } else {
            "Disk Cleanup & Storage"
        };
        chrome::draw_titlebar(
            c,
            self.hwnd,
            self.w,
            self.scale,
            dark,
            self.accent,
            Some("\u{E74D}"),
            title_str,
            self.cap_hot,
        );

        // Subheader row + Drive selector pills cleanly below the borderless Mica title strip.
        let hdr_y = 44.0f32;
        c.text("Drives & Storage", f_h1, Rect { left: pad, top: hdr_y, right: 240.0, bottom: hdr_y + 28.0 }, text);
        let mut dx = self.w - pad;
        let dev_all = self.tab == Tab::Developer && self.dev_all_drives && self.dev_root.is_none();
        for (i, d) in self.drives.iter().enumerate().rev() {
            let lbl = format!("{} {}", d.root.trim_end_matches('\\'), d.label);
            let tw = c.text_w(&lbl, f_sub).min(130.0) + 26.0;
            let r = Rect { left: dx - tw, top: hdr_y + 1.0, right: dx, bottom: hdr_y + 28.0 };
            let active = i == self.drive_idx && !dev_all;
            let bg = if active {
                self.accent
            } else if self.hover == Hit::Drive(i) {
                btn_hov
            } else {
                btn_bg
            };
            c.fill(r, 13.5, bg);
            if !active {
                c.stroke(r, 13.5, border, 1.0);
            }
            c.text(&lbl, f_btn, r, if active { accent_ink } else { text });
            self.hits.push((r, Hit::Drive(i)));
            dx -= tw + 8.0;
        }
        // P0 #3: Show synchronized "All drives" scope pill when on the Developer tab.
        if self.tab == Tab::Developer && self.drives.len() > 1 {
            let lbl = "All drives";
            let tw = look.wide(c, lbl, 84.0);
            let r = Rect { left: dx - tw, top: hdr_y + 1.0, right: dx, bottom: hdr_y + 28.0 };
            let bg = if dev_all {
                self.accent
            } else if self.hover == Hit::DriveAll {
                btn_hov
            } else {
                btn_bg
            };
            c.fill(r, 13.5, bg);
            if !dev_all {
                c.stroke(r, 13.5, border, 1.0);
            }
            c.text(lbl, f_btn, r, if dev_all { accent_ink } else { text });
            self.hits.push((r, Hit::DriveAll));
        }

        self.paint_capacity(c, look, pad);

        // P0 #2: Identical active bottom underline across all 5 tabs inside the pill strip.
        let tab_y = 158.0f32;
        let tabs = [
            (Tab::Cleanup, "Disk Cleanup"),
            (Tab::Developer, "Developer"),
            (Tab::Apps, "Applications"),
            (Tab::Storage, "Storage Usage"),
            (Tab::Map, "Disk map"),
        ];
        let tab_busy = match self.tab {
            Tab::Developer => self.dev_scanning,
            Tab::Apps => self.apps_scanning,
            _ => self.scanning,
        };
        let rescan = if tab_busy { "Scanning..." } else { "Re-scan" };
        let rescan_w = look.wide(c, rescan, 86.0);
        let rescan_r = Rect { left: self.w - pad - rescan_w, top: tab_y, right: self.w - pad, bottom: tab_y + 32.0 };

        let tab_widths: Vec<f32> = tabs.iter().map(|(_, l)| look.wide(c, l, 76.0)).collect();
        let tabs_total_w: f32 = tab_widths.iter().sum::<f32>() + (tabs.len() as f32) * 4.0 + 4.0;
        let strip_r = Rect { left: pad, top: tab_y - 2.0, right: (pad + tabs_total_w).min(rescan_r.left - 10.0), bottom: tab_y + 34.0 };
        c.fill(strip_r, 10.0, if dark { rgba(255, 255, 255, 0.04) } else { rgba(0, 0, 0, 0.04) });
        c.stroke(strip_r, 10.0, border, 1.0);
        let mut left = pad + 4.0;
        for ((t, label), tw) in tabs.into_iter().zip(tab_widths) {
            let r = Rect { left, top: tab_y + 1.0, right: left + tw, bottom: tab_y + 31.0 };
            left = r.right + 4.0;
            let active = self.tab == t;
            if active || self.hover == Hit::Tab(t) {
                c.fill(r, 7.5, if active { btn_hov } else { row_hov });
            }
            c.text(label, f_btn, r, if active { text } else { sub });
            if active {
                let inset = (tw * 0.16).clamp(8.0, 16.0);
                c.fill(
                    Rect { left: r.left + inset, top: r.bottom - 3.0, right: r.right - inset, bottom: r.bottom },
                    1.5,
                    self.accent,
                );
            }
            self.hits.push((r, Hit::Tab(t)));
        }

        // Right-aligned toolbar action on tab row.
        c.fill(rescan_r, 8.0, if self.hover == Hit::Rescan { btn_hov } else { btn_bg });
        c.stroke(rescan_r, 8.0, border, 1.0);
        c.text(rescan, f_btn, rescan_r, text);
        self.hits.push((rescan_r, Hit::Rescan));

        // P0 #1: Tabs with deletion selection (Disk Cleanup & Developer) reserve 70 DIP footer;
        // read-only summary tabs (Storage Usage, Applications, Disk map) use a compact 42 DIP bottom area.
        let has_clean_footer = matches!(self.tab, Tab::Cleanup | Tab::Developer);
        let list_bottom = if has_clean_footer { self.h - 70.0 } else { self.h - 42.0 };
        let list_r = Rect { left: pad, top: 202.0, right: self.w - pad, bottom: list_bottom };
        chrome::draw_card(c, list_r, 12.0, dark, card, border);
        c.set_clip(Some(list_r));

        match self.tab {
            Tab::Map => self.paint_disk(c, list_r, text, sub, (btn_bg, btn_hov)),
            Tab::Cleanup => self.paint_list(c, list_r, look),
            Tab::Developer => self.paint_developer(c, list_r, look),
            Tab::Apps => self.paint_apps(c, list_r, look),
            Tab::Storage => self.paint_storage(c, list_r, look),
        }
        c.set_clip(None);

        if self.tab == Tab::Map {
            return;
        }
        if has_clean_footer {
            let (sel_bytes, sel_files, sel_count) = if self.tab == Tab::Developer {
                self.selected_dev_totals()
            } else {
                self.selected_totals()
            };
            self.paint_footer(c, look, pad, (sel_bytes, sel_files, sel_count));
            if self.confirm_open {
                self.paint_confirm(c, look, (sel_bytes, sel_files));
            }
        } else {
            self.paint_summary_bar(c, look, pad);
        }
    }

    /// How full the chosen drive is.
    fn paint_capacity(&mut self, c: &Canvas, look: &Style, pad: f32) {
        let Style { dark, text, sub, card, border, ref f_sec, ref f_sub, ref f_ico, .. } = *look;
        let cap_r = Rect { left: pad, top: 82.0, right: self.w - pad, bottom: 148.0 };
        chrome::draw_card(c, cap_r, 12.0, dark, card, border);
        if let Some(d) = self.drives.get(self.drive_idx) {
            let frac = (d.used() as f64 / d.total.max(1) as f64).clamp(0.0, 1.0) as f32;
            let bar_col = if frac > 0.90 {
                rgba(224, 78, 78, 1.0)
            } else if frac > 0.78 {
                rgba(235, 168, 52, 1.0)
            } else {
                self.accent
            };
            let ico_r = Rect { left: cap_r.left + 14.0, top: cap_r.top + 11.0, right: cap_r.left + 34.0, bottom: cap_r.top + 31.0 };
            c.fill(ico_r, 6.0, Color { a: if dark { 0.18 } else { 0.13 }, ..bar_col });
            c.text("\u{EDA2}", f_ico, ico_r, bar_col);

            let head = format!("{} ({})", d.label, d.root.trim_end_matches('\\'));
            let hw = c.text_w(&head, f_sec).min(240.0) + 4.0;
            c.text(&head, f_sec, Rect { left: ico_r.right + 10.0, top: cap_r.top + 11.0, right: ico_r.right + 10.0 + hw, bottom: cap_r.top + 31.0 }, text);

            let pct_s = format!("{}% used", (frac * 100.0).round() as u32);
            let pw = c.text_w(&pct_s, f_sub) + 14.0;
            let pr = Rect { left: ico_r.right + 18.0 + hw, top: cap_r.top + 12.0, right: ico_r.right + 18.0 + hw + pw, bottom: cap_r.top + 30.0 };
            c.fill(pr, 9.0, Color { a: if dark { 0.22 } else { 0.14 }, ..bar_col });
            c.text(&pct_s, f_sub, Rect { left: pr.left + 7.0, top: pr.top + 1.0, right: pr.right - 4.0, bottom: pr.bottom }, bar_col);

            let stats = format!(
                "{} used  \u{b7}  {} free  of  {}",
                scan::fmt_bytes(d.used()),
                scan::fmt_bytes(d.free),
                scan::fmt_bytes(d.total)
            );
            let sw = c.text_w(&stats, f_sub) + 8.0;
            c.text(&stats, f_sub, Rect { left: cap_r.right - 14.0 - sw, top: cap_r.top + 13.0, right: cap_r.right - 14.0, bottom: cap_r.top + 31.0 }, sub);

            let bar_r = Rect { left: cap_r.left + 14.0, top: cap_r.top + 43.0, right: cap_r.right - 14.0, bottom: cap_r.top + 54.0 };
            c.fill(bar_r, 5.5, if dark { rgba(255, 255, 255, 0.085) } else { rgba(0, 0, 0, 0.075) });
            let fill_w = (bar_r.right - bar_r.left) * frac;
            if fill_w > 2.0 {
                c.fill(Rect { left: bar_r.left, top: bar_r.top, right: bar_r.left + fill_w, bottom: bar_r.bottom }, 5.5, bar_col);
            }
        }
    }

    /// Compact read-only status bar for `Storage Usage` and `Applications` (no `Clean up` button leak).
    fn paint_summary_bar(&self, c: &Canvas, look: &Style, pad: f32) {
        let Style { sub, ref f_sub, .. } = *look;
        let msg = if !self.status.is_empty() {
            self.status.clone()
        } else if self.tab == Tab::Apps {
            let vis = self.apps_visible_indices();
            let total_actual: u64 = vis.iter().filter_map(|&i| self.apps[i].actual_bytes).sum();
            if self.app_filter.trim().is_empty() {
                format!(
                    "{} installed apps \u{b7} Measured folder total: {} \u{b7} Type to filter",
                    fmt_count(self.apps.len() as u64),
                    scan::fmt_bytes(total_actual)
                )
            } else {
                format!(
                    "Showing {} of {} apps \u{b7} Measured total: {} \u{b7} Esc to clear filter",
                    fmt_count(vis.len() as u64),
                    fmt_count(self.apps.len() as u64),
                    scan::fmt_bytes(total_actual)
                )
            }
        } else {
            let total_b: u64 = self.buckets.iter().map(|b| b.bytes).sum();
            format!(
                "{} storage categories \u{b7} Accounted total: {}",
                fmt_count(self.buckets.len() as u64),
                scan::fmt_bytes(total_b)
            )
        };
        c.text(&msg, f_sub, Rect { left: pad, top: self.h - 32.0, right: self.w - pad, bottom: self.h - 10.0 }, sub);
    }

    /// Footer with selection totals and `Clean up` button (only for `Disk Cleanup` and `Developer`).
    fn paint_footer(&mut self, c: &Canvas, look: &Style, pad: f32, (sel_bytes, sel_files, sel_count): (u64, u64, usize)) {
        let Style { dark, sub, border, ref f_sub, ref f_btn, .. } = *look;
        let footer_msg = if !self.status.is_empty() {
            self.status.clone()
        } else if self.tab == Tab::Developer {
            format!(
                "Selected: {} ({} items across {} build folders)",
                scan::fmt_bytes(sel_bytes),
                fmt_count(sel_files),
                fmt_count(sel_count as u64)
            )
        } else {
            format!(
                "Selected: {} ({} items across {} categories)",
                scan::fmt_bytes(sel_bytes),
                fmt_count(sel_files),
                fmt_count(sel_count as u64)
            )
        };
        c.text(&footer_msg, f_sub, Rect { left: pad, top: self.h - 48.0, right: self.w - 250.0, bottom: self.h - 20.0 }, sub);

        let can_clean = match self.tab {
            Tab::Cleanup => !self.scanning && !self.cleaning && sel_count > 0,
            Tab::Developer => !self.dev_scanning && !self.cleaning && sel_count > 0,
            _ => false,
        };
        let clean_lbl = if self.cleaning {
            "Cleaning...".into()
        } else {
            format!("Clean up ({})", scan::fmt_bytes(sel_bytes))
        };
        let clean_r = Rect { left: self.w - pad - 210.0, top: self.h - 54.0, right: self.w - pad, bottom: self.h - 16.0 };
        let clean_bg = if can_clean {
            self.accent
        } else if dark {
            rgba(255, 255, 255, 0.08)
        } else {
            rgba(0, 0, 0, 0.08)
        };
        c.fill(clean_r, 8.0, clean_bg);
        if !can_clean {
            c.stroke(clean_r, 8.0, border, 1.0);
        }
        c.text(&clean_lbl, f_btn, clean_r, if can_clean { on_accent(self.accent) } else { sub });
        if can_clean && !self.confirm_open {
            self.hits.push((clean_r, Hit::CleanBtn));
        }
    }
}
