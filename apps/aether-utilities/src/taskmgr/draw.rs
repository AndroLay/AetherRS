//! Task Manager drawing — calibrated to native Windows 11 (24H2) Task Manager:
//! Mica title bar & NavigationView rail, unified Layer-1 surface with rounded top-left corner,
//! borderless WinUI 3 CommandBar, edge-to-edge dense DataGrid with vertical column dividers,
//! precision sharp-bordered Performance charts with compact two-column KPI/spec flow,
//! and cards that open with Checkboxes, RadioButtons, and ComboBoxes.

use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};

use super::rows::{bits, gb, pct, rate, Col, Row};
use super::ui::{page_index, App, Btn, Hit, Page, HEAD_H, PAGES, ROW_H, TITLE_H};
use crate::canvas::{rgb, Font};

fn rf(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

fn alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a, ..c }
}

/// Page title + borderless WinUI 3 CommandBar row directly below the Mica title bar.
const BAR_Y: f32 = TITLE_H + 6.0;
const BAR_H: f32 = 42.0;
/// Full-width 1px divider below the CommandBar.
const DIV_Y: f32 = TITLE_H + 52.0;
/// Content starts directly beneath the CommandBar divider (edge-to-edge for tables).
const BODY_Y: f32 = DIV_Y + 1.0;

/// Graph color per resource type (exact Windows 11 Task Manager dark/light hues).
fn kind_color(kind: usize, dark: bool) -> D2D1_COLOR_F {
    match (kind, dark) {
        (0, true) => rgb(76, 166, 255),
        (0, false) => rgb(17, 125, 187),
        (1, true) => rgb(196, 118, 240),
        (1, false) => rgb(139, 18, 174),
        (2, true) => rgb(118, 206, 86),
        (2, false) => rgb(77, 166, 12),
        (3, true) => rgb(244, 152, 72),
        (3, false) => rgb(167, 79, 1),
        (_, true) => rgb(78, 204, 204),
        (_, false) => rgb(0, 140, 140),
    }
}

/// Authentic Windows 11 Task Manager tiered amber heat scale.
/// Keeps idle zero cells clean on the surface while ramping active usage cleanly.
fn heat_alpha(v: f32, dark: bool) -> f32 {
    if v < 0.006 {
        if dark { 0.07 } else { 0.09 }
    } else if v < 0.05 {
        if dark { 0.13 } else { 0.16 }
    } else if v < 0.18 {
        if dark { 0.24 } else { 0.30 }
    } else if v < 0.45 {
        if dark { 0.38 } else { 0.46 }
    } else if dark {
        0.54
    } else {
        0.62
    }
}

fn hms(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}:{:02}:{:02}", s / 86400, (s / 3600) % 24, (s / 60) % 60, s % 60)
}

fn cache_sz(b: u64) -> String {
    if b >= 1_048_576 {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    } else if b >= 1024 {
        format!("{} KB", b / 1024)
    } else {
        "—".into()
    }
}

fn cap_gb(b: u64) -> String {
    if b >= 1_073_741_824 {
        format!("{:.0} GB", b as f64 / 1_073_741_824.0)
    } else if b >= 1_048_576 {
        format!("{:.0} MB", b as f64 / 1_048_576.0)
    } else {
        "—".into()
    }
}

/// One item in the Performance resource sidebar.
struct PerfItem {
    kind: usize,
    name: String,
    sub: String,
    hist: Vec<f32>,
}

impl App {
    fn cv_fill(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.fill(r, rad, c);
        }
    }
    fn cv_stroke(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F, w: f32) {
        if let Some(cv) = &self.cv {
            cv.stroke(r, rad, c, w);
        }
    }
    fn cv_circle(&self, cx: f32, cy: f32, rad: f32, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.circle(cx, cy, rad, c);
        }
    }
    fn cv_line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.line(x0, y0, x1, y1, c, 1.0);
        }
    }
    fn cv_text(&self, s: &str, f: &Font, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.text(s, f, r, c);
        }
    }
    fn cv_text_w(&self, s: &str, f: &Font) -> f32 {
        self.cv.as_ref().map_or(0.0, |cv| cv.text_w(s, f))
    }
    fn clip(&self, r: Option<D2D_RECT_F>) {
        if let Some(cv) = &self.cv {
            cv.set_clip(r);
        }
    }
    fn push(&self, h: Hit, r: D2D_RECT_F) {
        self.hits.borrow_mut().push((h, r));
    }
    fn is_hot(&self, h: &Hit) -> bool {
        self.hot.as_ref() == Some(h)
    }
    fn text_right(&self, s: &str, f: &Font, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        let w = self.cv_text_w(s, f);
        self.cv_text(s, f, rf((r.right - w).max(r.left), r.top, r.right, r.bottom), c);
    }
    fn text_center(&self, s: &str, f: &Font, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        let w = self.cv_text_w(s, f);
        let l = r.left + ((r.right - r.left) - w).max(0.0) / 2.0;
        self.cv_text(s, f, rf(l, r.top, r.right, r.bottom), c);
    }

    pub fn draw(&mut self) {
        if self.page == Page::Details {
            let pids: Vec<u32> = self.m.procs.iter().filter(|p| p.meta.user.is_none()).map(|p| p.pid).collect();
            for p in pids {
                self.m.user_of(p);
            }
        }
        let Some(cv) = &self.cv else { return };
        self.hits.borrow_mut().clear();
        let (w, h) = self.size();
        cv.set_clip(None);
        // Pure transparent pixels in title bar and left navigation rail reveal genuine Windows 11 Mica.
        cv.backdrop(self.dark);
        self.draw_title(w);
        self.draw_nav(h);
        let x0 = self.nav_w();
        // Single unified WinUI 3 Layer-1 content surface with rounded top-left corner over Mica.
        self.cv_fill(rf(x0, TITLE_H, w + 12.0, h + 12.0), 8.0, self.pal.surf);
        self.cv_stroke(rf(x0, TITLE_H, w + 12.0, h + 12.0), 8.0, self.pal.line, 1.0);
        self.draw_top(x0, w);
        match self.page {
            Page::Perf => self.draw_perf(x0, w, h),
            Page::Settings => self.draw_settings(x0, w, h),
            _ => {
                let (cols, rows) = self.table();
                // Edge-to-edge full-bleed DataGrid directly on the Layer-1 surface (matching Windows 11 Task Manager).
                self.draw_table(rf(x0 + 1.0, BODY_Y, w, h), &cols, &rows);
            }
        }
        self.draw_status(x0, w, h);
        self.draw_nav_tooltip(h);
        if self.run_open {
            self.draw_run(w, h);
        }
    }

    fn nav_item_y(pg: Page, idx: usize, h: f32) -> f32 {
        if pg == Page::Settings {
            h - 46.0
        } else {
            TITLE_H + 44.0 + idx as f32 * 42.0
        }
    }

    fn draw_nav(&self, h: f32) {
        let p = self.pal;
        let nw = self.nav_w();
        let glass_hot = if self.dark { alpha(rgb(255, 255, 255), 0.055) } else { alpha(rgb(0, 0, 0), 0.04) };
        let glass_sel = if self.dark { alpha(rgb(255, 255, 255), 0.065) } else { alpha(rgb(0, 0, 0), 0.05) };
        let hb = rf(4.0, TITLE_H + 4.0, 44.0, TITLE_H + 40.0);
        if self.is_hot(&Hit::NavToggle) {
            self.cv_fill(hb, 4.0, glass_hot);
        }
        self.cv_text("\u{E700}", &self.fonts.icon, hb, p.text);
        self.push(Hit::NavToggle, hb);
        for (i, (pg, label, icon, _)) in PAGES.iter().enumerate() {
            let y = Self::nav_item_y(*pg, i, h);
            let r = rf(4.0, y, nw - 4.0, y + 38.0);
            let on = self.page == *pg;
            if on {
                self.cv_fill(r, 4.0, glass_sel);
                // Authentic WinUI 3 NavigationView: 3px accent indicator pill; icon itself stays crisp primary text color.
                self.cv_fill(rf(4.0, y + 11.0, 7.0, y + 27.0), 1.5, p.accent);
            } else if self.is_hot(&Hit::Nav(i)) {
                self.cv_fill(r, 4.0, glass_hot);
            }
            self.cv_text(&icon.to_string(), &self.fonts.icon, rf(4.0, y, 44.0, y + 38.0), p.text);
            if self.nav_wide {
                let f = if on { &self.fonts.semi } else { &self.fonts.body };
                self.cv_text(label, f, rf(50.0, y, nw - 10.0, y + 38.0), p.text);
            }
            self.push(Hit::Nav(i), r);
        }
    }

    /// Floating Fluent tooltip beside the collapsed navigation rail when hovering a nav button.
    fn draw_nav_tooltip(&self, h: f32) {
        if self.nav_wide || self.run_open {
            return;
        }
        let (label, cy) = match &self.hot {
            Some(Hit::NavToggle) => ("Open navigation", TITLE_H + 22.0),
            Some(Hit::Nav(i)) => match PAGES.get(*i) {
                Some((pg, lbl, _, _)) => (*lbl, Self::nav_item_y(*pg, *i, h) + 19.0),
                None => return,
            },
            _ => return,
        };
        let p = self.pal;
        let tw = self.cv_text_w(label, &self.fonts.small);
        let x = self.nav_w() + 8.0;
        let r = rf(x, cy - 13.0, x + tw + 18.0, cy + 13.0);
        self.cv_fill(rf(r.left + 1.0, r.top + 2.0, r.right + 1.0, r.bottom + 2.0), 4.0, alpha(rgb(0, 0, 0), 0.22));
        self.cv_fill(r, 4.0, p.card);
        self.cv_stroke(r, 4.0, p.line, 1.0);
        self.cv_text(label, &self.fonts.small, rf(r.left + 9.0, r.top, r.right - 9.0, r.bottom), p.text);
    }

    fn buttons(&self) -> Vec<(Btn, char, &'static str, bool)> {
        let sel = !self.selected().is_empty() && !self.selected().starts_with("sec:");
        let pid_sel = !self.selected_pids().is_empty();
        let mut v = self.page_buttons(sel, pid_sel);
        if self.page != Page::Settings {
            v.push((Btn::More, '\u{E712}', "", true));
        }
        v
    }

    fn page_buttons(&self, sel: bool, pid_sel: bool) -> Vec<(Btn, char, &'static str, bool)> {
        match self.page {
            Page::Procs | Page::Details => vec![
                (Btn::RunTask, '\u{ECC8}', "Run new task", true),
                (Btn::EndTask, '\u{E733}', "End task", pid_sel),
                (Btn::Efficiency, '\u{EC0A}', "Efficiency mode", pid_sel),
            ],
            Page::Users => vec![(Btn::EndTask, '\u{E711}', "End task", pid_sel)],
            Page::Startup => {
                let en = self.selected_startup().map(|e| e.enabled);
                vec![
                    (Btn::RunTask, '\u{E710}', "Run new task", true),
                    (Btn::Enable, '\u{E73E}', "Enable", en == Some(false)),
                    (Btn::Disable, '\u{E711}', "Disable", en == Some(true)),
                ]
            }
            Page::Services => {
                let st = self.selected_service().and_then(|n| self.services.iter().find(|s| s.name == n).map(|s| s.state));
                vec![
                    (Btn::SvcStart, '\u{E768}', "Start", sel && st == Some(1)),
                    (Btn::SvcStop, '\u{E71A}', "Stop", sel && st == Some(4)),
                    (Btn::SvcRestart, '\u{E72C}', "Restart", sel && st == Some(4)),
                ]
            }
            Page::Perf => {
                let mut v = vec![
                    (Btn::RunTask, '\u{E710}', "Run new task", true),
                    (Btn::CopyPerf, '\u{E8C8}', "Copy", true),
                    (Btn::ResMon, '\u{E9D9}', "Resource Monitor", true),
                ];
                if self.perf_sel == 0 && !self.m.core_hist.is_empty() {
                    v.push((
                        Btn::ToggleCore,
                        '\u{E950}',
                        if self.per_core { "Overall utilization" } else { "Logical processors" },
                        true,
                    ));
                }
                v
            }
            Page::AppHistory => vec![(Btn::ClearHist, '\u{E74D}', "Delete usage history", true)],
            Page::Settings => Vec::new(),
        }
    }

    /// WinUI 3 CommandBar: page title on left, flat borderless action buttons on right, 1px divider below.
    fn draw_top(&self, x0: f32, w: f32) {
        let p = self.pal;
        let title = PAGES[page_index(self.page)].1;
        self.cv_text(title, &self.fonts.title, rf(x0 + 20.0, BAR_Y, w - 20.0, BAR_Y + BAR_H), p.text);
        let btns = self.buttons();
        let mut x = w - 16.0;
        let btn_t = BAR_Y + 4.0;
        let btn_b = BAR_Y + BAR_H - 4.0;
        for (bi, (b, icon, label, enabled)) in btns.iter().enumerate().rev() {
            let icon_only = label.is_empty();
            let tw = self.cv_text_w(label, &self.fonts.body);
            let bw = if icon_only { 36.0 } else { tw + 38.0 };
            let r = rf(x - bw, btn_t, x, btn_b);
            let hot = *enabled && self.is_hot(&Hit::Btn(*b));
            // Borderless transparent at rest (exact WinUI 3 CommandBar), subtle fill only on hover.
            if hot {
                self.cv_fill(r, 4.0, p.hot);
            }
            let ic_col = if !*enabled {
                p.faint
            } else if *b == Btn::Efficiency {
                p.leaf
            } else {
                p.text
            };
            let tx_col = if *enabled { p.text } else { p.faint };
            if icon_only {
                self.cv_text(&icon.to_string(), &self.fonts.icon_s, r, ic_col);
            } else {
                self.cv_text(&icon.to_string(), &self.fonts.icon_s, rf(r.left + 6.0, r.top, r.left + 26.0, r.bottom), ic_col);
                self.cv_text(label, &self.fonts.body, rf(r.left + 30.0, r.top, r.right - 6.0, r.bottom), tx_col);
            }
            if *enabled {
                self.push(Hit::Btn(*b), r);
            }
            x -= bw + 4.0;
            if bi == 1 && btns[0].0 == Btn::RunTask && *b != Btn::More {
                self.cv_line(x - 2.0, btn_t + 6.0, x - 2.0, btn_b - 6.0, p.line);
                x -= 8.0;
            }
        }
        // Full-width subtle separator line below the command bar (skipped on Settings where cards have their own spacing).
        if self.page != Page::Settings {
            self.cv_line(x0 + 1.0, DIV_Y, w, DIV_Y, p.line);
        }
    }

    /// Interactive Windows 11 overlay scrollbar: thin at rest, expands cleanly on hover/drag.
    fn draw_scrollbar(&self, right_edge: f32, top: f32, view: f32, content: f32, scroll: f32) {
        if content <= view + 0.5 {
            self.sb_geom.set((top, view, top, view));
            return;
        }
        let p = self.pal;
        let track_h = (view - 4.0).max(16.0);
        let th = (track_h * view / content).max(28.0).min(track_h);
        let max_s = (content - view).max(1.0);
        let ty = top + 2.0 + (track_h - th) * (scroll / max_s).clamp(0.0, 1.0);
        self.sb_geom.set((top + 2.0, track_h, ty, th));
        let expanded = self.sb_drag.is_some() || matches!(self.hot, Some(Hit::ScrollThumb | Hit::ScrollTrack));
        let track_r = rf(right_edge - 12.0, top + 2.0, right_edge - 1.0, top + view - 2.0);
        if expanded {
            let tbg = if self.dark { alpha(rgb(255, 255, 255), 0.05) } else { alpha(rgb(0, 0, 0), 0.04) };
            self.cv_fill(track_r, 5.0, tbg);
        }
        let tw = if expanded { 6.0 } else { 3.0 };
        let thumb_r = rf(right_edge - 3.0 - tw, ty, right_edge - 3.0, ty + th);
        let col = if self.sb_drag.is_some() {
            alpha(p.sub, 0.82)
        } else if expanded {
            alpha(p.sub, 0.65)
        } else {
            alpha(p.sub, 0.40)
        };
        self.cv_fill(thumb_r, tw / 2.0, col);
        self.push(Hit::ScrollTrack, track_r);
        self.push(Hit::ScrollThumb, rf(right_edge - 14.0, ty - 2.0, right_edge, ty + th + 2.0));
    }

    fn draw_table(&self, area: D2D_RECT_F, cols: &[Col], rows: &[Row]) {
        let p = self.pal;
        let i = page_index(self.page);
        let has_totals = cols.iter().any(|c| c.total.is_some());
        let head_h = if has_totals { HEAD_H } else { 32.0 };
        let custom = &self.col_widths[i];
        let mut eff_w: Vec<f32> = cols
            .iter()
            .enumerate()
            .map(|(ci, c)| {
                let cw = custom.get(ci).copied().unwrap_or(0.0);
                if cw > 0.0 { cw } else { c.w }
            })
            .collect();
        // Little room: the name matters more than the status, which is empty for most processes.
        let short = 220.0 - (area.right - area.left - eff_w.iter().sum::<f32>());
        if short > 0.0 && eff_w.contains(&0.0) {
            if let Some(si) = cols.iter().position(|c| c.title == "Status" && c.w > 0.0) {
                if custom.get(si).copied().unwrap_or(0.0) <= 0.0 {
                    eff_w[si] = (eff_w[si] - short).max(if self.page == Page::Procs { 64.0 } else { 86.0 });
                }
            }
        }
        let fixed: f32 = eff_w.iter().sum();
        let flex = eff_w.iter().filter(|&&w| w == 0.0).count().max(1) as f32;
        let flex_w = ((area.right - area.left - fixed) / flex).clamp(180.0, 620.0);
        let mut xs = Vec::with_capacity(cols.len() + 1);
        let mut x = area.left;
        for w in eff_w {
            xs.push(x);
            x += if w == 0.0 { flex_w } else { w };
        }
        xs.push(x);

        // Flat edge-to-edge column headers directly on the Layer-1 surface.
        let (sc, desc) = self.sort[i];
        for (ci, c) in cols.iter().enumerate() {
            let r = rf(xs[ci], area.top, xs[ci + 1], area.top + head_h);
            if self.is_hot(&Hit::Head(ci)) {
                self.cv_fill(r, 0.0, p.hot);
            }
            let pad = rf(r.left + 10.0, r.top, r.right - 10.0, r.bottom);
            let sorted = sc == ci;
            let chevron = if desc { "\u{E70D}" } else { "\u{E70E}" };
            if sorted {
                // Exact Windows 11 Task Manager sort chevron: small subtle arrow centered at top of the sorted column.
                self.cv_text(chevron, &self.fonts.icon_xs, rf(r.left, r.top + 1.0, r.right, r.top + 11.0), p.sub);
            }
            if let Some(t) = &c.total {
                let top = rf(pad.left, r.top + 9.0, pad.right, r.top + 33.0);
                let bot = rf(pad.left, r.top + 33.0, pad.right, r.bottom - 3.0);
                let lbl_col = if sorted { p.text } else { p.sub };
                if c.right {
                    self.text_right(t, &self.fonts.col_num, top, p.text);
                    self.text_right(c.title, &self.fonts.small, bot, lbl_col);
                } else {
                    self.cv_text(t, &self.fonts.col_num, top, p.text);
                    self.cv_text(c.title, &self.fonts.small, bot, lbl_col);
                }
            } else {
                let lbl_col = if sorted { p.text } else { p.sub };
                let tr = rf(pad.left, r.top + if has_totals { 28.0 } else { 2.0 }, pad.right, r.bottom - 2.0);
                if c.right {
                    self.text_right(c.title, &self.fonts.small, tr, lbl_col);
                } else {
                    self.cv_text(c.title, &self.fonts.small, tr, lbl_col);
                }
            }
            if ci > 0 {
                self.cv_line(r.left, r.top, r.left, r.bottom, p.line);
            }
            self.push(Hit::Head(ci), r);
        }
        // Draggable column resize splitters at header borders.
        for ci in 0..cols.len().saturating_sub(1) {
            let sx = xs[ci + 1];
            if sx > area.left + 20.0 && sx < area.right - 8.0 {
                let split_r = rf(sx - 4.0, area.top, sx + 4.0, area.top + head_h);
                if self.is_hot(&Hit::ColSplit(ci)) || self.col_drag.is_some_and(|d| d.0 == ci) {
                    self.cv_fill(rf(sx - 1.0, area.top + 4.0, sx + 1.0, area.top + head_h - 4.0), 1.0, p.accent);
                }
                self.push(Hit::ColSplit(ci), split_r);
            }
        }
        self.cv_line(area.left, area.top + head_h, area.right, area.top + head_h, p.line);

        // Table body (edge-to-edge dense rows, subtle vertical metric dividers, no horizontal row clutter).
        let body = rf(area.left, area.top + head_h + 1.0, area.right, area.bottom);
        let view = (body.bottom - body.top).max(1.0);
        let content = rows.len() as f32 * ROW_H;
        self.table_h.set((view, content));
        let scroll = self.scroll[i].clamp(0.0, (content - view).max(0.0));
        *self.order.borrow_mut() = rows.iter().filter(|r| !r.section).map(|r| r.id.clone()).collect();
        self.clip(Some(body));
        let first = (scroll / ROW_H) as usize;
        let sel = &self.sel[i];
        let status_col = cols.iter().position(|c| c.title == "Status");
        let first_metric_col = cols.iter().position(|c| c.total.is_some());

        for (ri, row) in rows.iter().enumerate().skip(first) {
            let y = body.top + ri as f32 * ROW_H - scroll;
            if y > body.bottom {
                break;
            }
            let rr = rf(body.left, y, body.right, y + ROW_H);
            if row.section {
                // Clean flat Windows 11 group row (no heavy dark shaded bar).
                let sec_hit = Hit::Section(row.id.clone());
                if self.is_hot(&sec_hit) {
                    self.cv_fill(rr, 0.0, p.hot);
                }
                let label = row.cells.first().map(String::as_str).unwrap_or("");
                self.cv_text(label, &self.fonts.sec, rf(rr.left + 12.0, y, rr.right - 12.0, y + ROW_H), p.text);
                self.push(sec_hit, rf(rr.left, y.max(body.top), rr.right, (y + ROW_H).min(body.bottom)));
                continue;
            }

            let hit = Hit::Row(row.id.clone());
            let selected = *sel == row.id;
            let hovered = !selected && self.is_hot(&hit);
            if selected {
                self.cv_fill(rr, 0.0, p.sel);
            } else if hovered {
                self.cv_fill(rr, 0.0, p.hot);
            }
            self.push(hit, rf(rr.left, y.max(body.top), rr.right, (y + ROW_H).min(body.bottom)));

            for (ci, cell) in row.cells.iter().enumerate() {
                let (cl, cr) = (xs[ci], xs[ci + 1]);
                // Subtle vertical gridlines between metric columns .
                if let Some(fmc) = first_metric_col {
                    if ci >= fmc {
                        self.cv_line(cl, y, cl, y + ROW_H, p.row_line);
                    }
                }
                if let Some(&v) = row.heat.get(ci) {
                    if v >= 0.0 {
                        let a = heat_alpha(v, self.dark);
                        if a > 0.0 {
                            self.cv_fill(rf(cl + 1.0, y, cr, y + ROW_H), 0.0, alpha(p.heat, a));
                        }
                    }
                }
                let mut tl = cl + 10.0;
                if ci == 0 {
                    tl += row.indent as f32 * 22.0;
                    if let Some(open) = row.expand {
                        let er = rf(tl - 4.0, y + 3.0, tl + 16.0, y + ROW_H - 3.0);
                        if self.is_hot(&Hit::Expand(row.id.clone())) {
                            self.cv_fill(er, 3.0, p.hot);
                        }
                        self.cv_text(if open { "\u{E70D}" } else { "\u{E76C}" }, &self.fonts.icon_xs, er, p.sub);
                        self.push(Hit::Expand(row.id.clone()), er);
                    }
                    tl += 18.0;
                    if let Some(path) = &row.icon {
                        match (self.icon_for(path.as_deref()), &self.cv) {
                            (Some(ic), Some(cv)) => cv.icon(ic, tl, y + (ROW_H - 16.0) / 2.0, 16.0),
                            _ => {
                                // Gears for what belongs to Windows, a small window for every other program.
                                let ours = path.as_deref().is_none_or(|p| self.m.is_windows(p));
                                self.cv_text(if ours { "\u{E9F5}" } else { "\u{ECAA}" }, &self.fonts.icon_s, rf(tl - 2.0, y, tl + 18.0, y + ROW_H), p.sub);
                            }
                        }
                        tl += 22.0;
                    }
                }
                let tr = rf(tl, y, cr - 10.0, y + ROW_H);
                if status_col == Some(ci) && !cell.is_empty() {
                    if cell == "Efficiency mode" {
                        self.cv_text("\u{EC0A}", &self.fonts.icon_s, rf(tl, y, tl + 16.0, y + ROW_H), p.leaf);
                        self.cv_text(cell, &self.fonts.small, rf(tl + 20.0, y, cr - 8.0, y + ROW_H), p.text);
                    } else if self.page == Page::Services {
                        let c = if cell == "Running" { p.text } else { p.sub };
                        self.cv_text(cell, &self.fonts.body, tr, c);
                    } else {
                        self.cv_text(cell, &self.fonts.body, tr, p.text);
                    }
                } else if cols.get(ci).is_some_and(|c| c.right) {
                    let c = if row.heat.get(ci).is_some_and(|&v| v >= 0.0 && heat_alpha(v, self.dark) == 0.0)
                        && (cell.starts_with("0.0") || cell == "0 Mbps" || cell == "0 MB" || cell == "0:00:00")
                    {
                        p.sub
                    } else {
                        p.text
                    };
                    self.text_right(cell, &self.fonts.body, tr, c);
                } else {
                    self.cv_text(cell, &self.fonts.body, tr, p.text);
                }
            }
        }
        self.clip(None);
        if rows.is_empty() {
            let msg = if self.filter.is_empty() { "No items" } else { "No results match your search" };
            self.cv_text(msg, &self.fonts.body, rf(area.left + 16.0, body.top + 14.0, area.right - 16.0, body.top + 44.0), p.sub);
        }
        self.draw_scrollbar(area.right, body.top, view, content, scroll);
    }

    fn perf_items(&self) -> Vec<PerfItem> {
        let m = &self.m;
        let mut v = vec![
            PerfItem {
                kind: 0,
                name: "CPU".into(),
                sub: format!("{}  {:.2} GHz", pct(m.cpu), m.cpu_mhz as f64 / 1000.0),
                hist: m.cpu_hist.0.iter().map(|x| x / 100.0).collect(),
            },
            PerfItem {
                kind: 1,
                name: "Memory".into(),
                sub: format!("{}/{} ({:.0}%)", gb(m.mem.total.saturating_sub(m.mem.avail) as f64), gb(m.mem.total as f64), m.mem_hist.last()),
                hist: m.mem_hist.0.iter().map(|x| x / 100.0).collect(),
            },
        ];
        for d in m.disks.iter() {
            let (num, letters) = d.name.split_once(' ').unwrap_or((d.name.as_str(), ""));
            let name = if letters.is_empty() { format!("Disk {num}") } else { format!("Disk {num} ({})", letters.trim()) };
            let kind_sub = if d.spec.kind.is_empty() { format!("{:.0}%", d.active) } else { format!("{}\n{:.0}%", d.spec.kind, d.active) };
            v.push(PerfItem { kind: 2, name, sub: kind_sub, hist: d.hist.0.iter().map(|x| x / 100.0).collect() });
        }
        for n in m.nets.iter() {
            let mx = n.hist_rx.0.iter().chain(n.hist_tx.0.iter()).fold(1e5f32, |a, b| a.max(*b));
            v.push(PerfItem {
                kind: 3,
                name: if n.wifi { "Wi-Fi".into() } else { "Ethernet".into() },
                sub: format!("{}\nS: {} R: {}", n.alias, bits(n.tx), bits(n.rx)),
                hist: n.hist_rx.0.iter().zip(n.hist_tx.0.iter()).map(|(a, b)| a.max(*b) / mx).collect(),
            });
        }
        for (gi, g) in m.gpus.iter().enumerate() {
            v.push(PerfItem { kind: 4, name: format!("GPU {gi}"), sub: format!("{}\n{:.0}%", g.name, g.util), hist: g.hist.0.iter().map(|x| x / 100.0).collect() });
        }
        v
    }

    fn graph_card(&self, r: D2D_RECT_F, vals: &[f32], secondary: Option<&[f32]>, color: D2D1_COLOR_F, grid: bool) {
        self.graph_card_ex(r, vals, secondary, None, color, grid);
    }

    /// Precision Windows 11 Task Manager chart: crisp 0px corners, 10x12 scrolling grid, translucent area fill, 1px resource border.
    fn graph_card_ex(
        &self,
        r: D2D_RECT_F,
        vals: &[f32],
        dashed_sec: Option<&[f32]>,
        kernel_fill: Option<&[f32]>,
        color: D2D1_COLOR_F,
        grid: bool,
    ) {
        let bg = if self.dark { rgb(30, 30, 30) } else { rgb(255, 255, 255) };
        self.cv_fill(r, 0.0, bg);
        if grid {
            let gc = alpha(color, if self.dark { 0.14 } else { 0.16 });
            // Fine 10-row horizontal grid matching native Windows 11 Task Manager.
            for k in 1..10 {
                let y = r.top + (r.bottom - r.top) * k as f32 / 10.0;
                self.cv_line(r.left + 1.0, y, r.right - 1.0, y, gc);
            }
            // Smoothly scrolling vertical gridlines (12 divisions shifting left every tick).
            let divs = 12usize;
            let step = (r.right - r.left) / divs as f32;
            let shift = ((self.m.tick_count % 5) as f32 / 5.0) * step;
            for k in 1..=divs {
                let x = r.left + k as f32 * step - shift;
                if x > r.left + 1.0 && x < r.right - 1.0 {
                    self.cv_line(x, r.top + 1.0, x, r.bottom - 1.0, gc);
                }
            }
        }
        if let Some(cv) = &self.cv {
            cv.set_clip(Some(r));
            let top_a = if self.dark { 0.24 } else { 0.20 };
            let bot_a = if self.dark { 0.10 } else { 0.08 };
            let lw = if grid { 1.35 } else { 1.1 };
            cv.area_grad(r, 0.0, vals, alpha(color, top_a), alpha(color, bot_a), color, lw);
            if let Some(kern) = kernel_fill {
                let kc = if self.dark { rgb(135, 195, 255) } else { rgb(0, 82, 148) };
                cv.area_grad(r, 0.0, kern, alpha(kc, 0.36), alpha(kc, 0.14), kc, 1.1);
            }
            if let Some(sec) = dashed_sec {
                cv.curve(r, 0.0, sec, color, 1.35, true);
            }
            cv.set_clip(None);
        }
        self.cv_stroke(r, 0.0, alpha(color, if grid { 0.80 } else { 0.72 }), 1.0);
    }

    fn draw_perf(&self, x0: f32, w: f32, h: f32) {
        let p = self.pal;
        let items = self.perf_items();
        let sel = self.perf_sel.min(items.len().saturating_sub(1));
        let lw = 228.0;
        let top = BODY_Y + 8.0;
        let sb_x = x0 + 10.0;
        // Resource sidebar items: clean flat Win11 selection highlight + sharp-bordered mini sparklines.
        for (i, it) in items.iter().enumerate() {
            let y = top + i as f32 * 64.0;
            if y + 36.0 > h - 8.0 {
                break;
            }
            let r = rf(sb_x, y, sb_x + lw, y + 60.0);
            let c = kind_color(it.kind, self.dark);
            if i == sel {
                self.cv_fill(r, 4.0, p.sel);
            } else if self.is_hot(&Hit::PerfItem(i)) {
                self.cv_fill(r, 4.0, p.hot);
            }
            self.graph_card(rf(r.left + 8.0, y + 8.0, r.left + 70.0, y + 52.0), &it.hist, None, c, false);
            self.cv_text(&it.name, &self.fonts.semi, rf(r.left + 80.0, y + 6.0, r.right - 6.0, y + 25.0), p.text);
            let mut lines = it.sub.lines();
            self.cv_text(lines.next().unwrap_or(""), &self.fonts.small, rf(r.left + 80.0, y + 25.0, r.right - 6.0, y + 41.0), p.sub);
            self.cv_text(lines.next().unwrap_or(""), &self.fonts.tiny, rf(r.left + 80.0, y + 41.0, r.right - 6.0, y + 56.0), p.sub);
            self.push(Hit::PerfItem(i), r);
        }
        // Subtle 1px divider between sidebar and detail pane.
        let div_x = sb_x + lw + 10.0;
        self.cv_line(div_x, BODY_Y, div_x, h, p.line);

        let Some(it) = items.get(sel) else { return };
        let gx = div_x + 20.0;
        let gr = w - 20.0;
        let m = &self.m;
        let color = kind_color(it.kind, self.dark);

        // Resource title + right-aligned hardware name (crisp primary text matching Windows 11).
        let title = it.name.split(" (").next().unwrap_or(&it.name).to_string();
        self.cv_text(&title, &self.fonts.big, rf(gx, top, gx + 200.0, top + 34.0), p.text);
        let device = match it.kind {
            0 => m.cpu_name.clone(),
            1 => gb(m.mem.total as f64),
            2 => m
                .disks
                .get(sel.saturating_sub(2))
                .map(|d| if !d.spec.model.is_empty() { d.spec.model.clone() } else { it.name.clone() })
                .unwrap_or_else(|| it.name.clone()),
            3 => m.nets.get(sel.saturating_sub(2 + m.disks.len())).map(|n| n.desc.clone()).unwrap_or_default(),
            _ => m.gpus.get(sel.saturating_sub(2 + m.disks.len() + m.nets.len())).map(|g| g.name.clone()).unwrap_or_default(),
        };
        self.text_right(&device, &self.fonts.h, rf(gx + 150.0, top + 6.0, gr, top + 32.0), p.text);

        let stats_h = 186.0;
        let g_top = top + 54.0;
        let g_bot = (h - 12.0 - stats_h - 14.0).max(g_top + 140.0);
        self.push(Hit::PerfGraph, rf(gx, g_top, gr, g_bot));

        match it.kind {
            0 => {
                self.cv_text("% Utilization", &self.fonts.tiny, rf(gx, top + 36.0, gr, top + 51.0), p.sub);
                self.text_right("100%", &self.fonts.tiny, rf(gx, top + 36.0, gr, top + 51.0), p.sub);
                let grect = rf(gx, g_top, gr, g_bot);
                if self.per_core && !m.core_hist.is_empty() {
                    let n = m.core_hist.len();
                    let cols = (n as f32).sqrt().ceil() as usize;
                    let rows_n = n.div_ceil(cols);
                    let gap = 4.0;
                    let cw = (grect.right - grect.left - (cols as f32 - 1.0) * gap) / cols as f32;
                    let ch = (grect.bottom - grect.top - (rows_n as f32 - 1.0) * gap) / rows_n as f32;
                    for (k, r) in m.core_hist.iter().enumerate() {
                        let (cx, cy) = (k % cols, k / cols);
                        let l = grect.left + cx as f32 * (cw + gap);
                        let t = grect.top + cy as f32 * (ch + gap);
                        let v: Vec<f32> = r.0.iter().map(|x| x / 100.0).collect();
                        self.graph_card(rf(l, t, l + cw, t + ch), &v, None, color, false);
                        if ch >= 34.0 && cw >= 58.0 {
                            self.cv_text(&format!("CPU {k}"), &self.fonts.tiny, rf(l + 5.0, t + 2.0, l + cw - 4.0, t + 16.0), p.sub);
                        }
                    }
                } else {
                    let kern_v: Option<Vec<f32>> = self.show_kernel.then(|| m.cpu_kernel_hist.0.iter().map(|x| x / 100.0).collect());
                    self.graph_card_ex(grect, &it.hist, None, kern_v.as_deref(), color, true);
                }
                self.cv_text("60 seconds", &self.fonts.tiny, rf(gx, g_bot + 2.0, gr, g_bot + 16.0), p.sub);
                self.text_right("0", &self.fonts.tiny, rf(gx, g_bot + 2.0, gr, g_bot + 16.0), p.sub);
            }
            1 => {
                self.cv_text("Memory usage", &self.fonts.tiny, rf(gx, top + 36.0, gr, top + 51.0), p.sub);
                self.text_right(&gb(m.mem.total as f64), &self.fonts.tiny, rf(gx, top + 36.0, gr, top + 51.0), p.sub);
                let comp_h = 68.0;
                let mg_bot = (g_bot - comp_h).max(g_top + 80.0);
                self.graph_card(rf(gx, g_top, gr, mg_bot), &it.hist, None, color, true);
                self.cv_text("60 seconds", &self.fonts.tiny, rf(gx, mg_bot + 2.0, gr, mg_bot + 16.0), p.sub);
                self.text_right("0", &self.fonts.tiny, rf(gx, mg_bot + 2.0, gr, mg_bot + 16.0), p.sub);
                // Sharp-edged Windows 11 Memory Composition Bar with segment dividers.
                let cy = mg_bot + 20.0;
                self.cv_text("Memory composition", &self.fonts.tiny, rf(gx, cy, gr, cy + 15.0), p.sub);
                let bar = rf(gx, cy + 17.0, gr, cy + 43.0);
                let bw = (bar.right - bar.left).max(1.0);
                let tot = m.mem.total.max(1) as f64;
                let used = m.mem.total.saturating_sub(m.mem.avail) as f64;
                let cached = (m.mem.cached as f64).min(m.mem.avail as f64);
                let w_used = (bw * (used / tot) as f32).clamp(0.0, bw);
                let w_cached = (bw * (cached / tot) as f32).clamp(0.0, (bw - w_used).max(0.0));
                let bg = if self.dark { rgb(30, 30, 30) } else { rgb(255, 255, 255) };
                self.cv_fill(bar, 0.0, bg);
                if w_used > 1.0 {
                    self.cv_fill(rf(bar.left, bar.top, bar.left + w_used, bar.bottom), 0.0, alpha(color, 0.50));
                    self.cv_line(bar.left + w_used, bar.top, bar.left + w_used, bar.bottom, color);
                }
                if w_cached > 1.0 {
                    self.cv_fill(rf(bar.left + w_used, bar.top, bar.left + w_used + w_cached, bar.bottom), 0.0, alpha(color, 0.22));
                    self.cv_line(bar.left + w_used + w_cached, bar.top, bar.left + w_used + w_cached, bar.bottom, alpha(color, 0.7));
                }
                self.cv_stroke(bar, 0.0, alpha(color, 0.80), 1.0);
                let ly = cy + 47.0;
                let mut lx = gx;
                for (dot, txt) in [
                    (alpha(color, 0.72), format!("In use ({})", gb(used))),
                    (alpha(color, 0.34), format!("Standby ({})", gb(cached))),
                    (p.faint, format!("Free ({})", gb(m.mem.avail.saturating_sub(m.mem.cached) as f64))),
                ] {
                    self.cv_fill(rf(lx, ly + 4.0, lx + 8.0, ly + 12.0), 0.0, dot);
                    let tw = self.cv_text_w(&txt, &self.fonts.tiny);
                    self.cv_text(&txt, &self.fonts.tiny, rf(lx + 12.0, ly, lx + 16.0 + tw, ly + 15.0), p.sub);
                    lx += tw + 26.0;
                }
            }
            2 => {
                self.cv_text("Active time", &self.fonts.tiny, rf(gx, top + 36.0, gr, top + 51.0), p.sub);
                self.text_right("100%", &self.fonts.tiny, rf(gx, top + 36.0, gr, top + 51.0), p.sub);
                let avail_h = (g_bot - g_top).max(120.0);
                let top_bot = g_top + avail_h * 0.58;
                self.graph_card(rf(gx, g_top, gr, top_bot), &it.hist, None, color, true);
                if let Some(d) = m.disks.get(sel.saturating_sub(2)) {
                    let peak = d.hist_rw.0.iter().copied().fold(1_048_576.0f32, f32::max);
                    let rw_vals: Vec<f32> = d.hist_rw.0.iter().map(|x| (x / peak).clamp(0.0, 1.0)).collect();
                    let sub_lbl_y = top_bot + 7.0;
                    self.cv_text("Disk transfer rate", &self.fonts.tiny, rf(gx, sub_lbl_y, gr, sub_lbl_y + 15.0), p.sub);
                    self.text_right(&rate(peak as f64), &self.fonts.tiny, rf(gx, sub_lbl_y, gr, sub_lbl_y + 15.0), p.sub);
                    self.graph_card(rf(gx, sub_lbl_y + 16.0, gr, g_bot), &rw_vals, None, color, true);
                }
                self.cv_text("60 seconds", &self.fonts.tiny, rf(gx, g_bot + 2.0, gr, g_bot + 16.0), p.sub);
                self.text_right("0", &self.fonts.tiny, rf(gx, g_bot + 2.0, gr, g_bot + 16.0), p.sub);
            }
            3 => {
                if let Some(n) = m.nets.get(sel.saturating_sub(2 + m.disks.len())) {
                    let mx = n.hist_rx.0.iter().chain(n.hist_tx.0.iter()).fold(100_000.0f32, |a, b| a.max(*b));
                    let rx_v: Vec<f32> = n.hist_rx.0.iter().map(|x| (x / mx).clamp(0.0, 1.0)).collect();
                    let tx_v: Vec<f32> = n.hist_tx.0.iter().map(|x| (x / mx).clamp(0.0, 1.0)).collect();
                    self.cv_text("Throughput", &self.fonts.tiny, rf(gx, top + 36.0, gx + 80.0, top + 51.0), p.sub);
                    let lx = gx + 82.0;
                    self.cv_line(lx, top + 44.0, lx + 14.0, top + 44.0, color);
                    self.cv_text("Receive", &self.fonts.tiny, rf(lx + 18.0, top + 36.0, lx + 72.0, top + 51.0), p.sub);
                    let sx = lx + 74.0;
                    self.cv_line(sx, top + 44.0, sx + 5.0, top + 44.0, color);
                    self.cv_line(sx + 8.0, top + 44.0, sx + 13.0, top + 44.0, color);
                    self.cv_text("Send", &self.fonts.tiny, rf(sx + 18.0, top + 36.0, sx + 66.0, top + 51.0), p.sub);
                    self.text_right(&bits(mx as f64), &self.fonts.tiny, rf(gx, top + 36.0, gr, top + 51.0), p.sub);
                    self.graph_card(rf(gx, g_top, gr, g_bot), &rx_v, Some(&tx_v), color, true);
                } else {
                    self.graph_card(rf(gx, g_top, gr, g_bot), &it.hist, None, color, true);
                }
                self.cv_text("60 seconds", &self.fonts.tiny, rf(gx, g_bot + 2.0, gr, g_bot + 16.0), p.sub);
                self.text_right("0", &self.fonts.tiny, rf(gx, g_bot + 2.0, gr, g_bot + 16.0), p.sub);
            }
            _ => {
                if let Some(g) = m.gpus.get(sel.saturating_sub(2 + m.disks.len() + m.nets.len())) {
                    let mem_h = 68.0;
                    let grid_bot = (g_bot - mem_h - 12.0).max(g_top + 96.0);
                    let gap = 10.0;
                    let cw = ((gr - gx) - gap) / 2.0;
                    let ch = ((grid_bot - (top + 38.0)) - gap) / 2.0;
                    let mut chosen: Vec<String> = Vec::new();
                    for pref in ["3D", "Copy", "Video Decode", "Video Codec", "Video Processing", "Compute"] {
                        if chosen.len() < 4 {
                            if let Some(k) = g.engine_hist.keys().find(|k| k.starts_with(pref)) {
                                if !chosen.contains(k) {
                                    chosen.push(k.clone());
                                }
                            }
                        }
                    }
                    for (k, _) in g.engines.iter() {
                        if chosen.len() >= 4 {
                            break;
                        }
                        if !chosen.contains(k) {
                            chosen.push(k.clone());
                        }
                    }
                    while chosen.len() < 4 {
                        chosen.push(["3D", "Copy", "Video Decode", "Video Processing"][chosen.len()].into());
                    }
                    for (idx, eng_name) in chosen.iter().take(4).enumerate() {
                        let (cx, cy) = (idx % 2, idx / 2);
                        let l = gx + cx as f32 * (cw + gap);
                        let t = (top + 38.0) + cy as f32 * (ch + gap);
                        let vals: Vec<f32> = g
                            .engine_hist
                            .get(eng_name)
                            .map(|r| r.0.iter().map(|x| x / 100.0).collect())
                            .unwrap_or_else(|| vec![0.0; 2]);
                        let cur_v = g.engines.iter().find(|e| &e.0 == eng_name).map_or(0.0, |e| e.1);
                        self.cv_text(eng_name, &self.fonts.tiny, rf(l, t, l + cw - 40.0, t + 15.0), p.sub);
                        self.text_right(&format!("{:.0}%", cur_v), &self.fonts.tiny, rf(l, t, l + cw, t + 15.0), p.sub);
                        self.graph_card(rf(l, t + 16.0, l + cw, t + ch), &vals, None, color, true);
                    }
                    let mt = grid_bot + 8.0;
                    let ded_v: Vec<f32> = g.ded_hist.0.iter().map(|x| x / 100.0).collect();
                    let sh_v: Vec<f32> = g.shared_hist.0.iter().map(|x| x / 100.0).collect();
                    self.cv_text("Dedicated GPU memory usage", &self.fonts.tiny, rf(gx, mt, gx + cw - 55.0, mt + 14.0), p.sub);
                    self.text_right(&gb(g.dedicated_total as f64), &self.fonts.tiny, rf(gx, mt, gx + cw, mt + 14.0), p.sub);
                    self.graph_card(rf(gx, mt + 16.0, gx + cw, g_bot), &ded_v, None, color, false);
                    let sl = gx + cw + gap;
                    self.cv_text("Shared GPU memory usage", &self.fonts.tiny, rf(sl, mt, gr - 55.0, mt + 14.0), p.sub);
                    self.text_right(&gb(g.shared_total as f64), &self.fonts.tiny, rf(sl, mt, gr, mt + 14.0), p.sub);
                    self.graph_card(rf(sl, mt + 16.0, gr, g_bot), &sh_v, None, color, false);
                } else {
                    self.graph_card(rf(gx, g_top, gr, g_bot), &it.hist, None, color, true);
                }
                self.cv_text("60 seconds", &self.fonts.tiny, rf(gx, g_bot + 2.0, gr, g_bot + 16.0), p.sub);
                self.text_right("0", &self.fonts.tiny, rf(gx, g_bot + 2.0, gr, g_bot + 16.0), p.sub);
            }
        }

        // Authentic Windows 11 compact two-column bottom stats flow (no artificial divider, no wide dead gap!).
        let sy = g_bot + 22.0;
        let kpi_w = if it.kind == 0 { 122.0f32 } else { 174.0f32 };
        let kpi = |col: usize, row: usize, k: &str, v: &str| {
            let x = gx + col as f32 * kpi_w;
            let y = sy + row as f32 * 50.0;
            self.cv_text(k, &self.fonts.small, rf(x, y, x + kpi_w - 8.0, y + 15.0), p.sub);
            self.cv_text(v, &self.fonts.kpi, rf(x, y + 16.0, x + kpi_w - 6.0, y + 43.0), p.text);
        };
        let mut specs: Vec<(&str, String)> = Vec::new();
        let mut kpi_block_w = 388.0f32;
        match it.kind {
            0 => {
                kpi(0, 0, "Utilization", &format!("{:.0}%", m.cpu));
                kpi(1, 0, "Speed", &format!("{:.2} GHz", m.cpu_mhz as f64 / 1000.0));
                kpi(0, 1, "Processes", &m.mem.processes.to_string());
                kpi(1, 1, "Threads", &m.mem.threads.to_string());
                kpi(2, 1, "Handles", &m.mem.handles.to_string());
                kpi(0, 2, "Up time", &hms(super::sys::uptime_ms()));
                specs.push(("Base speed:", format!("{:.2} GHz", m.cpu_max_mhz as f64 / 1000.0)));
                specs.push(("Sockets:", m.sockets.to_string()));
                specs.push(("Cores:", m.cores.to_string()));
                specs.push(("Logical processors:", m.ncpu.to_string()));
                specs.push(("Virtualization:", if m.cpu_spec.virt { "Enabled".into() } else { "Disabled".into() }));
                if m.cpu_spec.l1 > 0 {
                    specs.push(("L1 cache:", cache_sz(m.cpu_spec.l1)));
                }
                if m.cpu_spec.l2 > 0 {
                    specs.push(("L2 cache:", cache_sz(m.cpu_spec.l2)));
                }
                if m.cpu_spec.l3 > 0 {
                    specs.push(("L3 cache:", cache_sz(m.cpu_spec.l3)));
                }
            }
            1 => {
                kpi_block_w = 376.0;
                let used = m.mem.total.saturating_sub(m.mem.avail) as f64;
                kpi(0, 0, "In use", &gb(used));
                kpi(1, 0, "Available", &gb(m.mem.avail as f64));
                kpi(0, 1, "Committed", &format!("{}/{}", gb(m.mem.commit_used as f64), gb(m.mem.commit_limit as f64)));
                kpi(1, 1, "Cached", &gb(m.mem.cached as f64));
                kpi(0, 2, "Paged pool", &format!("{:.0} MB", m.mem.paged as f64 / 1_048_576.0));
                kpi(1, 2, "Non-paged pool", &format!("{:.0} MB", m.mem.nonpaged as f64 / 1_048_576.0));
                if m.mem_spec.speed_mts > 0 {
                    specs.push(("Speed:", format!("{} MT/s", m.mem_spec.speed_mts)));
                }
                if m.mem_spec.slots_total > 0 {
                    specs.push(("Slots used:", format!("{} of {}", m.mem_spec.slots_used, m.mem_spec.slots_total)));
                }
                if !m.mem_spec.form_factor.is_empty() {
                    specs.push(("Form factor:", m.mem_spec.form_factor.into()));
                }
                if m.mem_spec.hw_reserved > 0 {
                    specs.push(("Hardware reserved:", format!("{:.0} MB", m.mem_spec.hw_reserved as f64 / 1_048_576.0)));
                }
                specs.push(("Total installed:", gb(m.mem.total as f64)));
            }
            2 => {
                kpi_block_w = 376.0;
                if let Some(d) = m.disks.get(sel.saturating_sub(2)) {
                    kpi(0, 0, "Active time", &format!("{:.0}%", d.active));
                    kpi(1, 0, "Average response time", &format!("{:.1} ms", d.resp_ms));
                    kpi(0, 1, "Read speed", &rate(d.read));
                    kpi(1, 1, "Write speed", &rate(d.write));
                    specs.push(("Capacity:", cap_gb(d.spec.capacity)));
                    specs.push(("Formatted:", cap_gb(d.spec.formatted)));
                    specs.push(("System disk:", if d.spec.system_disk { "Yes".into() } else { "No".into() }));
                    specs.push(("Page file:", if d.spec.page_file { "Yes".into() } else { "No".into() }));
                    if !d.spec.kind.is_empty() {
                        specs.push(("Type:", d.spec.kind.into()));
                    }
                }
            }
            3 => {
                kpi_block_w = 368.0;
                if let Some(n) = m.nets.get(sel.saturating_sub(2 + m.disks.len())) {
                    kpi(0, 0, "Send", &bits(n.tx));
                    kpi(1, 0, "Receive", &bits(n.rx));
                    specs.push(("Adapter name:", n.alias.clone()));
                    if !n.extra.ssid.is_empty() {
                        specs.push(("SSID:", n.extra.ssid.clone()));
                    }
                    specs.push(("Connection type:", if n.wifi { "Wi-Fi".into() } else { "Ethernet".into() }));
                    specs.push(("Link speed:", bits(n.speed as f64)));
                    if !n.extra.ipv4.is_empty() {
                        specs.push(("IPv4 address:", n.extra.ipv4.clone()));
                    }
                    if !n.extra.ipv6.is_empty() {
                        specs.push(("IPv6 address:", n.extra.ipv6.clone()));
                    }
                }
            }
            _ => {
                kpi_block_w = 384.0;
                if let Some(g) = m.gpus.get(sel.saturating_sub(2 + m.disks.len() + m.nets.len())) {
                    kpi(0, 0, "Utilization", &format!("{:.0}%", g.util));
                    kpi(1, 0, "Dedicated GPU memory", &format!("{}/{}", gb(g.dedicated_used), gb(g.dedicated_total as f64)));
                    kpi(0, 1, "Shared GPU memory", &format!("{}/{}", gb(g.shared_used), gb(g.shared_total as f64)));
                    if !g.driver_ver.is_empty() {
                        specs.push(("Driver version:", g.driver_ver.clone()));
                    }
                    if !g.driver_date.is_empty() {
                        specs.push(("Driver date:", g.driver_date.clone()));
                    }
                    specs.push(("DirectX version:", "12 (FL 12.1)".into()));
                    specs.push(("Dedicated memory:", gb(g.dedicated_total as f64)));
                    specs.push(("Shared memory:", gb(g.shared_total as f64)));
                }
            }
        }
        // Compact left-aligned spec pairs placed right beside KPIs (exact Windows 11 Task Manager rhythm).
        let spec_x = gx + kpi_block_w;
        if !specs.is_empty() && gr - spec_x > 160.0 {
            let row_step = if specs.len() > 6 { 20.0 } else { 22.0 };
            for (ri, (k, v)) in specs.iter().enumerate() {
                let ry = sy + ri as f32 * row_step;
                if ry + 18.0 > h - 6.0 {
                    break;
                }
                self.cv_text(k, &self.fonts.small, rf(spec_x, ry, spec_x + 132.0, ry + 18.0), p.sub);
                self.cv_text(v, &self.fonts.semi, rf(spec_x + 136.0, ry, gr, ry + 18.0), p.text);
            }
        }
    }

    /// Fluent WinUI 3 CheckBox row inside a SettingsExpander group card.
    fn draw_checkbox_row(&self, x: f32, y: f32, right: f32, label: &str, checked: bool, hit: Hit, clip_t: f32, clip_b: f32) {
        if y + 34.0 < clip_t || y > clip_b {
            return;
        }
        let p = self.pal;
        let hot = self.is_hot(&hit);
        let cb = rf(x, y + 8.0, x + 18.0, y + 26.0);
        if checked {
            self.cv_fill(cb, 3.0, if hot { alpha(p.accent, 0.88) } else { p.accent });
            self.cv_text("\u{E73E}", &self.fonts.icon_xs, cb, p.on_accent);
        } else {
            self.cv_fill(cb, 3.0, if hot { p.hot } else { p.field });
            self.cv_stroke(cb, 3.0, if hot { p.text } else { p.sub }, 1.2);
        }
        self.cv_text(label, &self.fonts.body, rf(x + 28.0, y, right - 16.0, y + 34.0), p.text);
        let hr = rf(x - 4.0, y.max(clip_t), right - 16.0, (y + 34.0).min(clip_b));
        if hr.bottom > hr.top {
            self.push(hit, hr);
        }
    }

    /// Fluent WinUI 3 RadioButton row inside the App theme SettingsExpander card.
    fn draw_radio_row(&self, x: f32, y: f32, right: f32, label: &str, selected: bool, hit: Hit, clip_t: f32, clip_b: f32) {
        if y + 34.0 < clip_t || y > clip_b {
            return;
        }
        let p = self.pal;
        let hot = self.is_hot(&hit);
        let cx = x + 9.0;
        let cy = y + 17.0;
        if selected {
            self.cv_circle(cx, cy, 9.0, if hot { alpha(p.accent, 0.88) } else { p.accent });
            self.cv_circle(cx, cy, 4.0, p.on_accent);
        } else {
            self.cv_circle(cx, cy, 9.0, if hot { p.hot } else { p.field });
            self.cv_stroke(rf(cx - 9.0, cy - 9.0, cx + 9.0, cy + 9.0), 9.0, if hot { p.text } else { p.sub }, 1.2);
        }
        self.cv_text(label, &self.fonts.body, rf(x + 28.0, y, right - 16.0, y + 34.0), p.text);
        let hr = rf(x - 4.0, y.max(clip_t), right - 16.0, (y + 34.0).min(clip_b));
        if hr.bottom > hr.top {
            self.push(hit, hr);
        }
    }

    /// Fluent ComboBox dropdown button matching WinUI 3 SettingsCard.
    fn draw_dropdown(&self, rx: f32, cy: f32, w: f32, value: &str, hit: Hit, clip_t: f32, clip_b: f32) {
        let p = self.pal;
        let r = rf(rx - w, cy - 15.0, rx, cy + 15.0);
        let hot = self.is_hot(&hit);
        self.cv_fill(r, 4.0, if hot { p.hot } else { p.btn });
        self.cv_stroke(r, 4.0, if hot { p.line } else { p.card_stroke }, 1.0);
        self.cv_text(value, &self.fonts.body, rf(r.left + 11.0, r.top, r.right - 26.0, r.bottom), p.text);
        self.cv_text("\u{E70D}", &self.fonts.icon_xs, rf(r.right - 24.0, r.top, r.right - 8.0, r.bottom), p.sub);
        let hit_r = rf(r.left, r.top.max(clip_t), r.right, r.bottom.min(clip_b));
        if hit_r.bottom > hit_r.top {
            self.push(hit, hit_r);
        }
    }

    /// Authentic Windows 11 24H2 Task Manager Settings: SettingsCards + Expander groups with Checkboxes & RadioButtons.
    fn draw_settings(&self, x0: f32, w: f32, h: f32) {
        let p = self.pal;
        let pi = page_index(Page::Settings);
        let area = rf(x0 + 16.0, DIV_Y + 4.0, w - 12.0, h - 12.0);
        let view = (area.bottom - area.top).max(1.0);
        // Exact total content height matching the rendered card stack (eliminates dead scroll space when maximized).
        let content_h = 28.0 + 62.0 + 64.0 + (168.0 + 6.0) * 3.0 + 70.0 + 42.0;
        self.table_h.set((view, content_h));
        let scroll = self.scroll[pi].clamp(0.0, (content_h - view).max(0.0));

        // Fill wide / maximized windows cleanly with responsive centered layout (up to 1240 DIP wide).
        let avail_w = (area.right - area.left - 24.0).max(320.0);
        let card_w = avail_w.min(1240.0);
        let card_l = area.left + ((avail_w - card_w) * 0.5).max(4.0);
        let card_r = card_l + card_w;
        let mut y = area.top - scroll;
        let clip_t = area.top;
        let clip_b = area.bottom;
        self.clip(Some(area));

        let heading = |y: &mut f32, title: &str| {
            if *y + 24.0 > clip_t && *y < clip_b {
                self.cv_text(title, &self.fonts.semi, rf(card_l + 2.0, *y, card_r, *y + 22.0), p.text);
            }
            *y += 28.0;
        };

        let single_card = |y: f32, ch: f32, glyph: char, title: &str, sub: &str| -> Option<D2D_RECT_F> {
            if y + ch < clip_t || y > clip_b {
                return None;
            }
            let r = rf(card_l, y, card_r, y + ch);
            self.cv_fill(r, 4.0, p.card);
            self.cv_stroke(r, 4.0, p.card_stroke, 1.0);
            self.cv_text(&glyph.to_string(), &self.fonts.icon, rf(r.left + 14.0, y, r.left + 42.0, y + ch), p.text);
            let txt_r = r.right - 210.0;
            if sub.is_empty() {
                self.cv_text(title, &self.fonts.body, rf(r.left + 50.0, y, txt_r, y + ch), p.text);
            } else {
                self.cv_text(title, &self.fonts.body, rf(r.left + 50.0, y + 10.0, txt_r, y + 29.0), p.text);
                self.cv_text(sub, &self.fonts.small, rf(r.left + 50.0, y + 29.0, txt_r, y + 46.0), p.sub);
            }
            Some(r)
        };

        // ---- General ----
        heading(&mut y, "General");
        let cur_page = crate::reg::get_string(crate::reg::OUR_KEY, "TaskMgrPage").unwrap_or_default();
        let page_lbl = PAGES[..7].iter().find(|x| x.3 == cur_page).map_or("Processes", |x| x.1);
        if let Some(r) = single_card(y, 58.0, '\u{E80F}', "Default start page", "Choose which page opens when Task Manager starts") {
            self.draw_dropdown(r.right - 16.0, y + 29.0, 172.0, page_lbl, Hit::SettingDrop(0), clip_t, clip_b);
        }
        y += 62.0;

        let speed_lbl = match self.speed {
            0 => "Paused",
            s if s <= 500 => "High",
            s if s <= 1000 => "Normal",
            _ => "Low",
        };
        if let Some(r) = single_card(y, 58.0, '\u{E916}', "Real time update speed", "Set how frequently data is refreshed") {
            self.draw_dropdown(r.right - 16.0, y + 29.0, 172.0, speed_lbl, Hit::SettingDrop(1), clip_t, clip_b);
        }
        y += 64.0;

        // ---- Window management (WinUI 3 Expander card with CheckBoxes) ----
        let wm_h = 54.0 + 3.0 * 34.0 + 12.0;
        if y + wm_h > clip_t && y < clip_b {
            let r = rf(card_l, y, card_r, y + wm_h);
            self.cv_fill(r, 4.0, p.card);
            self.cv_stroke(r, 4.0, p.card_stroke, 1.0);
            self.cv_text("\u{E737}", &self.fonts.icon, rf(r.left + 14.0, y, r.left + 42.0, y + 54.0), p.text);
            self.cv_text("Window management", &self.fonts.body, rf(r.left + 50.0, y + 9.0, r.right - 16.0, y + 28.0), p.text);
            self.cv_text("Control how the Task Manager window behaves", &self.fonts.small, rf(r.left + 50.0, y + 28.0, r.right - 16.0, y + 45.0), p.sub);
            self.cv_line(r.left + 1.0, y + 54.0, r.right - 1.0, y + 54.0, p.row_line);
            let cy = y + 60.0;
            self.draw_checkbox_row(r.left + 50.0, cy, r.right, "Always on top", self.top, Hit::SettingToggle(0), clip_t, clip_b);
            self.draw_checkbox_row(r.left + 50.0, cy + 34.0, r.right, "Minimize on use", self.min_on_use, Hit::SettingToggle(1), clip_t, clip_b);
            self.draw_checkbox_row(r.left + 50.0, cy + 68.0, r.right, "Hide when minimized", self.hide_when_min, Hit::SettingToggle(2), clip_t, clip_b);
        }
        y += wm_h + 6.0;

        // ---- App theme (WinUI 3 Expander card with RadioButtons: Light / Dark / Use system setting) ----
        let th_h = 54.0 + 3.0 * 34.0 + 12.0;
        if y + th_h > clip_t && y < clip_b {
            let r = rf(card_l, y, card_r, y + th_h);
            self.cv_fill(r, 4.0, p.card);
            self.cv_stroke(r, 4.0, p.card_stroke, 1.0);
            self.cv_text("\u{E790}", &self.fonts.icon, rf(r.left + 14.0, y, r.left + 42.0, y + 54.0), p.text);
            self.cv_text("App theme", &self.fonts.body, rf(r.left + 50.0, y + 9.0, r.right - 16.0, y + 28.0), p.text);
            self.cv_text("Select which app theme to display", &self.fonts.small, rf(r.left + 50.0, y + 28.0, r.right - 16.0, y + 45.0), p.sub);
            self.cv_line(r.left + 1.0, y + 54.0, r.right - 1.0, y + 54.0, p.row_line);
            let cy = y + 60.0;
            self.draw_radio_row(r.left + 50.0, cy, r.right, "Light", self.theme_mode == 1, Hit::SettingRadio(1), clip_t, clip_b);
            self.draw_radio_row(r.left + 50.0, cy + 34.0, r.right, "Dark", self.theme_mode == 2, Hit::SettingRadio(2), clip_t, clip_b);
            self.draw_radio_row(r.left + 50.0, cy + 68.0, r.right, "Use system setting", self.theme_mode == 0, Hit::SettingRadio(0), clip_t, clip_b);
        }
        y += th_h + 6.0;

        // ---- Other options (WinUI 3 Expander card with CheckBoxes) ----
        let oo_h = 54.0 + 3.0 * 34.0 + 12.0;
        if y + oo_h > clip_t && y < clip_b {
            let r = rf(card_l, y, card_r, y + oo_h);
            self.cv_fill(r, 4.0, p.card);
            self.cv_stroke(r, 4.0, p.card_stroke, 1.0);
            self.cv_text("\u{E713}", &self.fonts.icon, rf(r.left + 14.0, y, r.left + 42.0, y + 54.0), p.text);
            self.cv_text("Other options", &self.fonts.body, rf(r.left + 50.0, y + 9.0, r.right - 16.0, y + 28.0), p.text);
            self.cv_text("Account display, App history, and Efficiency mode prompts", &self.fonts.small, rf(r.left + 50.0, y + 28.0, r.right - 16.0, y + 45.0), p.sub);
            self.cv_line(r.left + 1.0, y + 54.0, r.right - 1.0, y + 54.0, p.row_line);
            let cy = y + 60.0;
            self.draw_checkbox_row(r.left + 50.0, cy, r.right, "Show full account name", self.full_acct, Hit::SettingToggle(3), clip_t, clip_b);
            self.draw_checkbox_row(r.left + 50.0, cy + 34.0, r.right, "Show history for all processes", self.show_all_hist, Hit::SettingToggle(4), clip_t, clip_b);
            self.draw_checkbox_row(r.left + 50.0, cy + 68.0, r.right, "Ask for confirmation before turning on Efficiency mode", self.eff_confirm, Hit::SettingToggle(5), clip_t, clip_b);
        }
        y += oo_h + 6.0;

        // ---- Administrator rights ----
        let adm_sub = if self.admin {
            "Running as administrator"
        } else {
            "Restart elevated to manage system processes and services"
        };
        if let Some(r) = single_card(y, 58.0, '\u{EA18}', "Administrator rights", adm_sub) {
            if !self.admin {
                let br = rf(r.right - 188.0, y + 14.0, r.right - 16.0, y + 44.0);
                let hot = self.is_hot(&Hit::SettingAdmin);
                self.cv_fill(br, 4.0, if hot { p.hot } else { p.btn });
                self.cv_stroke(br, 4.0, if hot { p.line } else { p.card_stroke }, 1.0);
                self.text_center("Restart as administrator", &self.fonts.body, br, p.text);
                let hr = rf(br.left, br.top.max(clip_t), br.right, br.bottom.min(clip_b));
                if hr.bottom > hr.top {
                    self.push(Hit::SettingAdmin, hr);
                }
            } else {
                self.text_right("Elevated", &self.fonts.semi, rf(r.right - 120.0, y, r.right - 16.0, y + 58.0), p.ok);
            }
        }
        y += 70.0;

        // Footer: Reset to default + About note.
        if y + 34.0 > clip_t && y < clip_b {
            let rst = rf(card_l, y, card_l + 136.0, y + 30.0);
            let hot = self.is_hot(&Hit::SettingReset);
            self.cv_fill(rst, 4.0, if hot { p.hot } else { p.btn });
            self.cv_stroke(rst, 4.0, if hot { p.line } else { p.card_stroke }, 1.0);
            self.text_center("Reset to default", &self.fonts.body, rst, p.text);
            let hr = rf(rst.left, rst.top.max(clip_t), rst.right, rst.bottom.min(clip_b));
            if hr.bottom > hr.top {
                self.push(Hit::SettingReset, hr);
            }
            self.cv_text(
                "About Task Manager · AetherRS Task Manager (choose Windows version in AetherRS Settings > Apps)",
                &self.fonts.small,
                rf(rst.right + 16.0, y, card_r, y + 30.0),
                p.sub,
            );
        }

        self.clip(None);
        self.draw_scrollbar(area.right, area.top, view, content_h, scroll);
    }

    /// Action result: compact Fluent InfoBar at bottom right.
    fn draw_status(&self, x0: f32, w: f32, h: f32) {
        let p = self.pal;
        let (msg, ok) = if !self.status.is_empty() {
            (self.status.clone(), self.status_ok)
        } else if self.speed == 0 {
            ("Updates paused · press F5 to refresh".to_string(), true)
        } else {
            return;
        };
        let tw = self.cv_text_w(&msg, &self.fonts.body);
        let bw = (tw + 52.0).min(w - x0 - 48.0);
        let r = rf(w - 20.0 - bw, h - 52.0, w - 20.0, h - 14.0);
        let (bg, ic, glyph) = match (ok, self.dark) {
            (true, true) => (rgb(57, 61, 27), p.ok, "\u{E73E}"),
            (true, false) => (rgb(223, 246, 221), p.ok, "\u{E73E}"),
            (false, true) => (rgb(68, 39, 38), p.bad, "\u{E783}"),
            (false, false) => (rgb(253, 231, 233), p.bad, "\u{E783}"),
        };
        let bg = if self.speed == 0 && self.status.is_empty() { p.card } else { bg };
        self.cv_fill(r, 4.0, bg);
        self.cv_stroke(r, 4.0, p.line, 1.0);
        self.cv_text(glyph, &self.fonts.icon_s, rf(r.left + 12.0, r.top, r.left + 32.0, r.bottom), ic);
        self.cv_text(&msg, &self.fonts.body, rf(r.left + 36.0, r.top, r.right - 12.0, r.bottom), p.text);
    }

    /// Custom-drawn Mica title bar: Task Manager icon + title, WinUI 3 AutoSuggestBox search pill, caption buttons.
    fn draw_title(&self, w: f32) {
        let p = self.pal;
        let tc = if self.active { p.text } else { p.faint };
        if !self.app_icon.is_invalid() {
            if let Some(cv) = &self.cv {
                cv.icon(self.app_icon, 16.0, (TITLE_H - 16.0) / 2.0, 16.0);
            }
        }
        let name = if self.admin { "Task Manager (Administrator)" } else { "Task Manager" };
        let sr = self.search_rect();
        self.cv_text(name, &self.fonts.small, rf(44.0, 0.0, sr.left - 8.0, TITLE_H), tc);
        if self.search_visible() {
            let focused = self.search_focused;
            self.cv_fill(sr, 4.0, p.field);
            let border = if self.dark { alpha(rgb(255, 255, 255), 0.08) } else { alpha(rgb(0, 0, 0), 0.08) };
            self.cv_stroke(sr, 4.0, border, 1.0);
            if focused {
                self.cv_fill(rf(sr.left + 1.0, sr.bottom - 2.0, sr.right - 1.0, sr.bottom), 1.0, p.accent);
            } else {
                let bot_line = if self.dark { alpha(rgb(255, 255, 255), 0.35) } else { alpha(rgb(0, 0, 0), 0.25) };
                self.cv_line(sr.left + 2.0, sr.bottom - 1.0, sr.right - 2.0, sr.bottom - 1.0, bot_line);
            }
            self.cv_text("\u{E721}", &self.fonts.icon_s, rf(sr.left + 12.0, sr.top, sr.left + 32.0, sr.bottom), p.sub);
            self.push(Hit::Search, sr);
            if !self.filter.is_empty() {
                let clr = rf(sr.right - 28.0, sr.top + 4.0, sr.right - 4.0, sr.bottom - 4.0);
                if self.is_hot(&Hit::SearchClear) {
                    self.cv_fill(clr, 4.0, p.hot);
                }
                self.cv_text("\u{E711}", &self.fonts.icon_xs, clr, p.sub);
                self.push(Hit::SearchClear, clr);
            }
        }
        let zoomed = self.zoomed();
        let (mr, mg, mb) = aether_ui::caption::MIN_HOVER_RGB;
        let (xr, xg, xb) = aether_ui::caption::MAX_HOVER_RGB;
        let (cr, cg, cb) = aether_ui::caption::CLOSE_HOVER_RGB;
        for (i, (hit, glyph, hcol)) in [
            (Hit::Min, "\u{E921}", rgb(mr, mg, mb)),
            (Hit::Max, if zoomed { "\u{E923}" } else { "\u{E922}" }, rgb(xr, xg, xb)),
            (Hit::Close, "\u{E8BB}", rgb(cr, cg, cb)),
        ]
        .into_iter()
        .enumerate()
        {
            let r = rf(w - 46.0 * (3 - i) as f32, 0.0, w - 46.0 * (2 - i) as f32, TITLE_H);
            let hot = self.is_hot(&hit);
            if hit == Hit::Close && hot {
                self.cv_fill(r, 0.0, hcol);
                self.cv_text(glyph, &self.fonts.cap, r, rgb(255, 255, 255));
            } else {
                if hot {
                    self.cv_fill(r, 0.0, if self.dark { alpha(rgb(255, 255, 255), 0.10) } else { alpha(rgb(0, 0, 0), 0.06) });
                }
                self.cv_text(glyph, &self.fonts.cap, r, if hot { hcol } else { tc });
            }
            self.push(hit, r);
        }
    }

    fn draw_run(&self, w: f32, h: f32) {
        let p = self.pal;
        self.cv_fill(rf(0.0, 0.0, w, h), 0.0, alpha(rgb(0, 0, 0), 0.48));
        let (dw, dh) = (440.0f32, 204.0f32);
        let (dx, dy) = ((w - dw) / 2.0, (h - dh) / 2.0);
        let card = rf(dx, dy, dx + dw, dy + dh);
        self.cv_fill(rf(dx - 2.0, dy + 4.0, dx + dw + 2.0, dy + dh + 8.0), 8.0, alpha(rgb(0, 0, 0), 0.24));
        self.cv_fill(card, 8.0, p.card);
        self.cv_stroke(card, 8.0, p.line, 1.0);
        self.cv_text("Create new task", &self.fonts.h, rf(dx + 24.0, dy + 16.0, dx + dw - 24.0, dy + 40.0), p.text);
        self.cv_text("Type the name of a program, folder, document, or Internet resource.", &self.fonts.small, rf(dx + 24.0, dy + 44.0, dx + dw - 24.0, dy + 62.0), p.sub);
        let field = rf(dx + 24.0, dy + 78.0, dx + dw - 24.0, dy + 114.0);
        self.cv_fill(field, 4.0, p.field);
        self.cv_stroke(field, 4.0, p.line, 1.0);
        self.cv_fill(rf(field.left + 2.0, field.bottom - 2.0, field.right - 2.0, field.bottom), 1.0, p.accent);
        let cb = rf(dx + 24.0, dy + 128.0, dx + 42.0, dy + 146.0);
        if self.run_admin {
            self.cv_fill(cb, 3.0, p.accent);
            self.cv_text("\u{E73E}", &self.fonts.icon_xs, cb, p.on_accent);
        } else {
            self.cv_fill(cb, 3.0, p.field);
            self.cv_stroke(cb, 3.0, p.sub, 1.2);
        }
        self.cv_text("Create this task with administrative privileges", &self.fonts.body, rf(dx + 50.0, dy + 125.0, dx + dw - 24.0, dy + 149.0), p.text);
        self.push(Hit::RunAdmin, rf(dx + 20.0, dy + 122.0, dx + dw - 24.0, dy + 152.0));
        let ok = rf(dx + dw - 224.0, dy + dh - 44.0, dx + dw - 124.0, dy + dh - 14.0);
        let cancel = rf(dx + dw - 116.0, dy + dh - 44.0, dx + dw - 24.0, dy + dh - 14.0);
        self.cv_fill(ok, 4.0, p.accent);
        self.text_center("OK", &self.fonts.semi, ok, p.on_accent);
        self.cv_fill(cancel, 4.0, if self.is_hot(&Hit::RunCancel) { p.hot } else { p.btn });
        self.cv_stroke(cancel, 4.0, p.card_stroke, 1.0);
        self.text_center("Cancel", &self.fonts.body, cancel, p.text);
        self.push(Hit::RunOk, ok);
        self.push(Hit::RunCancel, cancel);
    }
}
