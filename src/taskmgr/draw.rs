//! Task Manager drawing: left navigation, page title + commands, tables, the Performance page (graphs),
//! Settings, the status InfoBar, and the "Run new task" dialog.

use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};

use super::rows::{bits, gb, pct, rate, Col, Row};
use super::ui::{page_index, App, Btn, Hit, Page, HEAD_H, PAGES, ROW_H, TITLE_H};
use crate::aether_settings::canvas::Font;
use crate::aether_settings::ui::rgb;

fn rf(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

fn alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a, ..c }
}

/// Bottom padding of the content (no status bar, like Windows 11 Task Manager).
const STATUS_H: f32 = 8.0;
/// Page title + command row (one line), right below the window title bar.
const BAR_Y: f32 = TITLE_H + 10.0;
const BAR_H: f32 = 40.0;
const TABLE_Y: f32 = TITLE_H + 60.0;

/// Graph color per resource type (matches Task Manager).
fn kind_color(kind: usize, dark: bool) -> D2D1_COLOR_F {
    match (kind, dark) {
        (0, true) => rgb(76, 160, 255),
        (0, false) => rgb(17, 125, 187),
        (1, true) => rgb(190, 110, 230),
        (1, false) => rgb(139, 18, 174),
        (2, true) => rgb(120, 200, 70),
        (2, false) => rgb(77, 166, 12),
        (3, true) => rgb(240, 150, 70),
        (3, false) => rgb(167, 79, 1),
        (_, true) => rgb(80, 200, 200),
        (_, false) => rgb(0, 140, 140),
    }
}

fn hms(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}:{:02}:{:02}", s / 86400, (s / 3600) % 24, (s / 60) % 60, s % 60)
}

/// One item in the Performance list.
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
    /// Right-aligned text inside r.
    fn text_right(&self, s: &str, f: &Font, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        let w = self.cv_text_w(s, f);
        self.cv_text(s, f, rf((r.right - w).max(r.left), r.top, r.right, r.bottom), c);
    }

    pub fn draw(&mut self) {
        if self.page == Page::Details {
            // User names are read once per process (needs OpenProcessToken).
            let pids: Vec<u32> = self.m.procs.iter().filter(|p| p.meta.user.is_none()).map(|p| p.pid).collect();
            for p in pids {
                self.m.user_of(p);
            }
        }
        let Some(cv) = &self.cv else { return };
        self.hits.borrow_mut().clear();
        let (w, h) = self.size();
        cv.set_clip(None);
        cv.clear(self.pal.bg);
        self.draw_title(w);
        self.draw_nav(h);
        let x0 = self.nav_w();
        // Content surface (slightly lighter layer) with a rounded top-left corner like Windows 11.
        let surf = if self.dark { rgb(39, 39, 39) } else { rgb(249, 249, 249) };
        self.cv_fill(rf(x0, TITLE_H, w + 12.0, h + 12.0), 8.0, surf);
        self.cv_stroke(rf(x0, TITLE_H, w + 12.0, h + 12.0), 8.0, self.pal.line, 1.0);
        self.draw_top(x0, w);
        match self.page {
            Page::Perf => self.draw_perf(x0, w, h),
            Page::Settings => self.draw_settings(x0, w),
            _ => {
                let (cols, rows) = self.table();
                self.draw_table(rf(x0 + 12.0, TABLE_Y, w - 12.0, h - STATUS_H), &cols, &rows);
            }
        }
        self.draw_status(x0, w, h);
        if self.run_open {
            self.draw_run(w, h);
        }
    }

    fn draw_nav(&self, h: f32) {
        let p = self.pal;
        let nw = self.nav_w();
        let hb = rf(4.0, TITLE_H + 2.0, 44.0, TITLE_H + 38.0);
        if self.is_hot(&Hit::NavToggle) {
            self.cv_fill(hb, 4.0, p.hot);
        }
        self.cv_text("\u{E700}", &self.fonts.icon, hb, p.text);
        self.push(Hit::NavToggle, hb);
        for (i, (pg, label, icon, _)) in PAGES.iter().enumerate() {
            let y = if *pg == Page::Settings { h - 48.0 } else { TITLE_H + 44.0 + i as f32 * 44.0 };
            let r = rf(4.0, y, nw - 4.0, y + 40.0);
            let on = self.page == *pg;
            if on {
                self.cv_fill(r, 4.0, p.nav_sel);
                self.cv_fill(rf(4.0, y + 12.0, 7.0, y + 28.0), 1.5, p.accent);
            } else if self.is_hot(&Hit::Nav(i)) {
                self.cv_fill(r, 4.0, p.hot);
            }
            self.cv_text(&icon.to_string(), &self.fonts.icon, rf(4.0, y, 44.0, y + 40.0), p.text);
            if self.nav_wide {
                self.cv_text(label, &self.fonts.body, rf(52.0, y, nw - 8.0, y + 40.0), p.text);
            }
            self.push(Hit::Nav(i), r);
        }
    }

    fn buttons(&self) -> Vec<(Btn, char, &'static str, bool)> {
        let sel = !self.selected().is_empty() && !self.selected().starts_with("sec:");
        let pid_sel = !self.selected_pids().is_empty();
        let v = match self.page {
            Page::Procs | Page::Details => vec![
                (Btn::RunTask, '\u{E710}', "Run new task", true),
                (Btn::EndTask, '\u{E711}', "End task", pid_sel),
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
            Page::Perf => vec![(Btn::RunTask, '\u{E710}', "Run new task", true)],
            Page::Settings => Vec::new(),
        };
        v
    }

    fn draw_top(&self, x0: f32, w: f32) {
        let p = self.pal;
        let title = PAGES[page_index(self.page)].1;
        self.cv_text(title, &self.fonts.title, rf(x0 + 24.0, BAR_Y, w - 24.0, BAR_Y + BAR_H), p.text);
        // Command buttons right-aligned, on the same row as the page title.
        let mut x = w - 24.0;
        for (b, icon, label, enabled) in self.buttons().into_iter().rev() {
            let tw = self.cv_text_w(label, &self.fonts.body);
            let bw = tw + 44.0;
            let r = rf(x - bw, BAR_Y + 2.0, x, BAR_Y + BAR_H - 4.0);
            if enabled && self.is_hot(&Hit::Btn(b)) {
                self.cv_fill(r, 4.0, p.hot);
            }
            let c = if enabled { p.text } else { p.faint };
            self.cv_text(&icon.to_string(), &self.fonts.icon_s, rf(r.left + 8.0, r.top, r.left + 30.0, r.bottom), c);
            self.cv_text(label, &self.fonts.body, rf(r.left + 34.0, r.top, r.right, r.bottom), c);
            if enabled {
                self.push(Hit::Btn(b), r);
            }
            x -= bw + 6.0;
        }
    }

    fn draw_table(&self, area: D2D_RECT_F, cols: &[Col], rows: &[Row]) {
        let p = self.pal;
        let i = page_index(self.page);
        let head_h = if cols.iter().any(|c| c.total.is_some()) { HEAD_H } else { 34.0 };
        let fixed: f32 = cols.iter().map(|c| c.w).sum();
        let flex = cols.iter().filter(|c| c.w == 0.0).count().max(1) as f32;
        let flex_w = ((area.right - area.left - fixed) / flex).max(120.0);
        let mut xs = Vec::with_capacity(cols.len() + 1);
        let mut x = area.left;
        for c in cols {
            xs.push(x);
            x += if c.w == 0.0 { flex_w } else { c.w };
        }
        xs.push(x);
        // Column headers.
        let (sc, desc) = self.sort[i];
        for (ci, c) in cols.iter().enumerate() {
            let r = rf(xs[ci], area.top, xs[ci + 1], area.top + head_h);
            if self.is_hot(&Hit::Head(ci)) {
                self.cv_fill(r, 2.0, p.hot);
            }
            let pad = rf(r.left + 8.0, r.top, r.right - 8.0, r.bottom);
            if let Some(t) = &c.total {
                let top = rf(pad.left, r.top + 6.0, pad.right, r.top + 28.0);
                let bot = rf(pad.left, r.top + 28.0, pad.right, r.bottom - 4.0);
                if c.right {
                    self.text_right(t, &self.fonts.h, top, p.text);
                    self.text_right(c.title, &self.fonts.small, bot, p.sub);
                } else {
                    self.cv_text(t, &self.fonts.h, top, p.text);
                    self.cv_text(c.title, &self.fonts.small, bot, p.sub);
                }
            } else if c.right {
                self.text_right(c.title, &self.fonts.small, pad, p.sub);
            } else {
                self.cv_text(c.title, &self.fonts.small, pad, p.sub);
            }
            if sc == ci {
                let g = if desc { "\u{E70D}" } else { "\u{E70E}" };
                self.cv_text(g, &self.fonts.icon_s, rf(r.left, r.top - 2.0, r.right, r.top + 10.0), p.faint);
            }
            if ci > 0 {
                self.cv_line(r.left, r.top + 6.0, r.left, r.bottom - 6.0, p.line);
            }
            self.push(Hit::Head(ci), r);
        }
        self.cv_line(area.left, area.top + head_h, area.right, area.top + head_h, p.line);
        // Rows (visible ones only).
        let body = rf(area.left, area.top + head_h + 1.0, area.right, area.bottom);
        let view = body.bottom - body.top;
        let content = rows.len() as f32 * ROW_H;
        self.table_h.set((view, content));
        let scroll = self.scroll[i].clamp(0.0, (content - view).max(0.0));
        *self.order.borrow_mut() = rows.iter().filter(|r| !r.section).map(|r| r.id.clone()).collect();
        self.clip(Some(body));
        let first = (scroll / ROW_H) as usize;
        let sel = &self.sel[i];
        for (ri, row) in rows.iter().enumerate().skip(first) {
            let y = body.top + ri as f32 * ROW_H - scroll;
            if y > body.bottom {
                break;
            }
            let rr = rf(area.left, y, area.right, y + ROW_H);
            let hit = Hit::Row(row.id.clone());
            if row.section {
                self.cv_text(&row.cells[0], &self.fonts.semi, rf(rr.left + 12.0, y + 6.0, rr.right, y + ROW_H), p.text);
                continue;
            }
            if *sel == row.id {
                self.cv_fill(rf(rr.left, y + 1.0, rr.right, y + ROW_H - 1.0), 4.0, p.sel);
            } else if self.is_hot(&hit) {
                self.cv_fill(rf(rr.left, y + 1.0, rr.right, y + ROW_H - 1.0), 4.0, p.hot);
            }
            self.push(hit, rf(rr.left, y.max(body.top), rr.right, (y + ROW_H).min(body.bottom)));
            for (ci, cell) in row.cells.iter().enumerate() {
                let (cl, cr) = (xs[ci], xs[ci + 1]);
                if let Some(&v) = row.heat.get(ci) {
                    if v >= 0.0 {
                        let a = 0.10 + 0.55 * v.clamp(0.0, 1.0);
                        self.cv_fill(rf(cl + 1.0, y + 1.0, cr - 1.0, y + ROW_H - 1.0), 0.0, alpha(p.heat, a));
                    }
                }
                let mut tl = cl + 8.0;
                if ci == 0 {
                    tl += row.indent as f32 * 28.0;
                    if let Some(open) = row.expand {
                        let er = rf(tl - 4.0, y + 4.0, tl + 20.0, y + ROW_H - 4.0);
                        if self.is_hot(&Hit::Expand(row.id.clone())) {
                            self.cv_fill(er, 3.0, p.hot);
                        }
                        self.cv_text(if open { "\u{E70D}" } else { "\u{E76C}" }, &self.fonts.icon_s, er, p.sub);
                        self.push(Hit::Expand(row.id.clone()), er);
                    }
                    tl += 22.0;
                    if let Some(path) = &row.icon {
                        let ic = self.icon_for(path.as_deref());
                        if !ic.is_invalid() {
                            if let Some(cv) = &self.cv {
                                cv.icon(ic, tl, y + (ROW_H - 16.0) / 2.0, 16.0);
                            }
                        }
                        tl += 24.0;
                    }
                }
                let tr = rf(tl, y, cr - 8.0, y + ROW_H);
                let c = if ci == 1 && cell == "Efficiency mode" { p.accent } else { p.text };
                if cols.get(ci).is_some_and(|c| c.right) {
                    self.text_right(cell, &self.fonts.body, tr, c);
                } else {
                    self.cv_text(cell, &self.fonts.body, tr, c);
                }
            }
        }
        self.clip(None);
        if rows.is_empty() {
            let msg = if self.filter.is_empty() { "No items" } else { "No results match your search" };
            self.cv_text(msg, &self.fonts.body, rf(area.left + 12.0, body.top + 8.0, area.right, body.top + 40.0), p.sub);
        }
        // Thin scrollbar.
        if content > view {
            let th = (view * view / content).max(24.0);
            let ty = body.top + (view - th) * scroll / (content - view);
            self.cv_fill(rf(area.right - 4.0, ty, area.right - 1.0, ty + th), 1.5, p.faint);
        }
    }

    fn perf_items(&self) -> Vec<PerfItem> {
        let m = &self.m;
        let mut v = vec![
            PerfItem { kind: 0, name: "CPU".into(), sub: format!("{}  {:.2} GHz", pct(m.cpu), m.cpu_mhz as f64 / 1000.0), hist: m.cpu_hist.0.iter().map(|x| x / 100.0).collect() },
            PerfItem {
                kind: 1,
                name: "Memory".into(),
                sub: format!("{}/{} ({:.0}%)", gb(m.mem.total.saturating_sub(m.mem.avail) as f64), gb(m.mem.total as f64), m.mem_hist.last()),
                hist: m.mem_hist.0.iter().map(|x| x / 100.0).collect(),
            },
        ];
        for d in m.disks.iter() {
            let (num, letters) = d.name.split_once(' ').unwrap_or((d.name.as_str(), ""));
            let name = if letters.is_empty() { format!("Disk {num}") } else { format!("Disk {num} ({})", letters.replace(' ', " ")) };
            v.push(PerfItem { kind: 2, name, sub: format!("{:.0}%", d.active), hist: d.hist.0.iter().map(|x| x / 100.0).collect() });
        }
        for n in m.nets.iter() {
            let mx = n.hist_rx.0.iter().chain(n.hist_tx.0.iter()).fold(1e5f32, |a, b| a.max(*b));
            v.push(PerfItem {
                kind: 3,
                name: if n.wifi { format!("Wi-Fi ({})", n.alias) } else { format!("Ethernet ({})", n.alias) },
                sub: format!("S: {}  R: {}", bits(n.tx), bits(n.rx)),
                hist: n.hist_rx.0.iter().zip(n.hist_tx.0.iter()).map(|(a, b)| a.max(*b) / mx).collect(),
            });
        }
        for (gi, g) in m.gpus.iter().enumerate() {
            v.push(PerfItem { kind: 4, name: format!("GPU {gi}"), sub: format!("{}\n{:.0}%", g.name, g.util), hist: g.hist.0.iter().map(|x| x / 100.0).collect() });
        }
        v
    }

    fn graph(&self, r: D2D_RECT_F, vals: &[f32], color: D2D1_COLOR_F, grid: bool) {
        let p = self.pal;
        let bg = if self.dark { rgb(28, 28, 28) } else { rgb(255, 255, 255) };
        self.cv_fill(r, 0.0, bg);
        if grid {
            for k in 1..10 {
                let y = r.top + (r.bottom - r.top) * k as f32 / 10.0;
                self.cv_line(r.left, y, r.right, y, alpha(color, 0.12));
            }
            for k in 1..20 {
                let x = r.left + (r.right - r.left) * k as f32 / 20.0;
                self.cv_line(x, r.top, x, r.bottom, alpha(color, 0.12));
            }
        }
        if let Some(cv) = &self.cv {
            cv.set_clip(Some(r));
            cv.area(r, vals, alpha(color, 0.18), color, 1.0);
            cv.set_clip(None);
        }
        self.cv_stroke(r, 0.0, alpha(color, 0.7), 1.0);
        let _ = p;
    }

    fn draw_perf(&self, x0: f32, w: f32, h: f32) {
        let p = self.pal;
        let items = self.perf_items();
        let sel = self.perf_sel.min(items.len().saturating_sub(1));
        let lw = 230.0;
        let top = TABLE_Y;
        for (i, it) in items.iter().enumerate() {
            let y = top + i as f32 * 70.0;
            if y > h - STATUS_H {
                break;
            }
            let r = rf(x0 + 12.0, y, x0 + 12.0 + lw, y + 66.0);
            if i == sel {
                self.cv_fill(r, 4.0, p.sel);
            } else if self.is_hot(&Hit::PerfItem(i)) {
                self.cv_fill(r, 4.0, p.hot);
            }
            let c = kind_color(it.kind, self.dark);
            self.graph(rf(r.left + 8.0, y + 10.0, r.left + 72.0, y + 56.0), &it.hist, c, false);
            self.cv_text(&it.name, &self.fonts.semi, rf(r.left + 84.0, y + 8.0, r.right - 6.0, y + 30.0), p.text);
            let mut lines = it.sub.lines();
            self.cv_text(lines.next().unwrap_or(""), &self.fonts.small, rf(r.left + 84.0, y + 30.0, r.right - 6.0, y + 46.0), p.sub);
            self.cv_text(lines.next().unwrap_or(""), &self.fonts.small, rf(r.left + 84.0, y + 46.0, r.right - 6.0, y + 62.0), p.sub);
            self.push(Hit::PerfItem(i), r);
        }
        let Some(it) = items.get(sel) else { return };
        let gx = x0 + lw + 36.0;
        let gr = w - 24.0;
        let m = &self.m;
        let color = kind_color(it.kind, self.dark);
        // Title + device name.
        let title = it.name.split(" (").next().unwrap_or(&it.name).to_string();
        self.cv_text(&title, &self.fonts.big, rf(gx, top, gr, top + 40.0), p.text);
        let device = match it.kind {
            0 => m.cpu_name.clone(),
            1 => gb(m.mem.total as f64),
            2 => it.name.clone(),
            3 => m.nets.get(sel.saturating_sub(2 + m.disks.len())).map(|n| n.desc.clone()).unwrap_or_default(),
            _ => m.gpus.get(sel.saturating_sub(2 + m.disks.len() + m.nets.len())).map(|g| g.name.clone()).unwrap_or_default(),
        };
        self.text_right(&device, &self.fonts.h, rf(gx + 140.0, top + 8.0, gr, top + 36.0), p.text);
        let label = match it.kind {
            0 => "% Utilization",
            1 => "Memory usage",
            2 => "Active time",
            3 => "Throughput",
            _ => "Utilization (busiest engine)",
        };
        self.cv_text(label, &self.fonts.small, rf(gx, top + 44.0, gr, top + 60.0), p.sub);
        self.text_right(if it.kind == 3 { "auto scale" } else { "100%" }, &self.fonts.small, rf(gx, top + 44.0, gr, top + 60.0), p.sub);
        let stats_h = 150.0;
        let g_bot = (h - STATUS_H - stats_h - 24.0).max(top + 140.0);
        let grect = rf(gx, top + 62.0, gr, g_bot);
        if it.kind == 0 && self.per_core && !m.core_hist.is_empty() {
            let n = m.core_hist.len();
            let cols = (n as f32).sqrt().ceil() as usize;
            let rows_n = n.div_ceil(cols);
            let cw = (grect.right - grect.left - (cols as f32 - 1.0) * 4.0) / cols as f32;
            let ch = (grect.bottom - grect.top - (rows_n as f32 - 1.0) * 4.0) / rows_n as f32;
            for (k, r) in m.core_hist.iter().enumerate() {
                let (cx, cy) = (k % cols, k / cols);
                let l = grect.left + cx as f32 * (cw + 4.0);
                let t = grect.top + cy as f32 * (ch + 4.0);
                let v: Vec<f32> = r.0.iter().map(|x| x / 100.0).collect();
                self.graph(rf(l, t, l + cw, t + ch), &v, color, false);
            }
        } else {
            self.graph(grect, &it.hist, color, true);
        }
        self.cv_text("60 seconds", &self.fonts.small, rf(gx, g_bot + 2.0, gr, g_bot + 18.0), p.sub);
        self.text_right("0", &self.fonts.small, rf(gx, g_bot + 2.0, gr, g_bot + 18.0), p.sub);
        // Statistik.
        let sy = g_bot + 26.0;
        let stat = |col: usize, row: usize, k: &str, v: &str, big: bool| {
            let x = gx + col as f32 * 170.0;
            let y = sy + row as f32 * 44.0;
            self.cv_text(k, &self.fonts.small, rf(x, y, x + 165.0, y + 16.0), p.sub);
            self.cv_text(v, if big { &self.fonts.h } else { &self.fonts.body }, rf(x, y + 16.0, x + 165.0, y + 40.0), p.text);
        };
        match it.kind {
            0 => {
                stat(0, 0, "Utilization", &pct(m.cpu), true);
                stat(1, 0, "Speed", &format!("{:.2} GHz", m.cpu_mhz as f64 / 1000.0), true);
                stat(0, 1, "Processes", &m.mem.processes.to_string(), true);
                stat(1, 1, "Threads", &m.mem.threads.to_string(), true);
                stat(2, 1, "Handles", &m.mem.handles.to_string(), true);
                stat(0, 2, "Up time", &hms(super::sys::uptime_ms()), true);
                stat(3, 0, "Base speed", &format!("{:.2} GHz", m.cpu_max_mhz as f64 / 1000.0), false);
                stat(3, 1, "Sockets · Cores", &format!("{} · {}", m.sockets, m.cores), false);
                stat(3, 2, "Logical processors", &m.ncpu.to_string(), false);
                let r = rf(gx + 170.0, sy + 104.0, gx + 500.0, sy + 128.0);
                let t = if self.per_core { "Show overall utilization" } else { "Show logical processors" };
                self.cv_text(t, &self.fonts.body, r, if self.is_hot(&Hit::PerCore) { p.text } else { p.accent });
                self.push(Hit::PerCore, r);
            }
            1 => {
                let used = m.mem.total.saturating_sub(m.mem.avail) as f64;
                stat(0, 0, "In use", &gb(used), true);
                stat(1, 0, "Available", &gb(m.mem.avail as f64), true);
                stat(0, 1, "Committed", &format!("{}/{}", gb(m.mem.commit_used as f64), gb(m.mem.commit_limit as f64)), true);
                stat(1, 1, "Cached", &gb(m.mem.cached as f64), true);
                stat(0, 2, "Paged pool", &format!("{:.0} MB", m.mem.paged as f64 / 1_048_576.0), false);
                stat(1, 2, "Non-paged pool", &format!("{:.0} MB", m.mem.nonpaged as f64 / 1_048_576.0), false);
                stat(3, 0, "Total", &gb(m.mem.total as f64), false);
            }
            2 => {
                if let Some(d) = m.disks.get(sel - 2) {
                    stat(0, 0, "Active time", &format!("{:.0}%", d.active), true);
                    stat(1, 0, "Read speed", &rate(d.read), true);
                    stat(2, 0, "Write speed", &rate(d.write), true);
                }
            }
            3 => {
                if let Some(n) = m.nets.get(sel - 2 - m.disks.len()) {
                    stat(0, 0, "Send", &bits(n.tx), true);
                    stat(1, 0, "Receive", &bits(n.rx), true);
                    stat(0, 1, "Adapter name", &n.alias, false);
                    stat(1, 1, "Link speed", &bits(n.speed as f64), false);
                }
            }
            _ => {
                if let Some(g) = m.gpus.get(sel - 2 - m.disks.len() - m.nets.len()) {
                    stat(0, 0, "Utilization", &format!("{:.0}%", g.util), true);
                    stat(1, 0, "Dedicated GPU memory", &format!("{}/{}", gb(g.dedicated_used), gb(g.dedicated_total as f64)), true);
                    for (k, (e, v)) in g.engines.iter().take(4).enumerate() {
                        stat(k, 1, e, &format!("{:.0}%", v), false);
                    }
                }
            }
        }
    }

    fn draw_settings(&self, x0: f32, w: f32) {
        let p = self.pal;
        let mut y = TABLE_Y;
        let groups: [(&str, &str, Vec<&str>, usize); 3] = [
            (
                "Real time update speed",
                "Seberapa sering data diperbarui",
                vec!["High (0.5 s)", "Normal (1 s)", "Low (4 s)", "Paused"],
                match self.speed {
                    0 => 3,
                    s if s <= 500 => 0,
                    s if s <= 1000 => 1,
                    _ => 2,
                },
            ),
            (
                "Default start page",
                "The page shown when Task Manager starts",
                PAGES[..6].iter().map(|x| x.1).collect(),
                {
                    let cur = crate::reg::get_string(crate::reg::OUR_KEY, "TaskMgrPage").unwrap_or_default();
                    PAGES[..6].iter().position(|x| x.3 == cur).unwrap_or(0)
                },
            ),
            ("Always on top", "Keep the window above other windows", vec!["Off", "On"], self.top as usize),
        ];
        for (gi, (t, d, opts, cur)) in groups.iter().enumerate() {
            let r = rf(x0 + 24.0, y, w - 24.0, y + 92.0);
            self.cv_fill(r, 6.0, p.card);
            self.cv_text(t, &self.fonts.semi, rf(r.left + 16.0, y + 8.0, r.right, y + 30.0), p.text);
            self.cv_text(d, &self.fonts.small, rf(r.left + 16.0, y + 28.0, r.right, y + 46.0), p.sub);
            let mut x = r.left + 16.0;
            for (oi, o) in opts.iter().enumerate() {
                let ow = self.cv_text_w(o, &self.fonts.body) + 28.0;
                let orr = rf(x, y + 52.0, x + ow, y + 82.0);
                let on = oi == *cur;
                if on {
                    self.cv_fill(orr, 4.0, p.accent);
                } else {
                    self.cv_fill(orr, 4.0, if self.is_hot(&Hit::Opt(gi, oi)) { p.hot } else { p.field });
                    self.cv_stroke(orr, 4.0, p.line, 1.0);
                }
                self.cv_text(o, &self.fonts.body, rf(orr.left + 14.0, orr.top, orr.right, orr.bottom), if on { p.on_accent } else { p.text });
                self.push(Hit::Opt(gi, oi), orr);
                x += ow + 8.0;
            }
            y += 100.0;
        }
        let r = rf(x0 + 24.0, y, w - 24.0, y + 92.0);
        self.cv_fill(r, 6.0, p.card);
        self.cv_text("Administrator rights", &self.fonts.semi, rf(r.left + 16.0, y + 8.0, r.right, y + 30.0), p.text);
        let d = if self.admin { "Running as administrator: all processes and services can be changed" } else { "Without administrator rights, system processes, services, and all-users startup apps are read-only" };
        self.cv_text(d, &self.fonts.small, rf(r.left + 16.0, y + 28.0, r.right - 16.0, y + 46.0), p.sub);
        if !self.admin {
            let label = "Restart as administrator";
            let ow = self.cv_text_w(label, &self.fonts.body) + 28.0;
            let orr = rf(r.left + 16.0, y + 52.0, r.left + 16.0 + ow, y + 82.0);
            self.cv_fill(orr, 4.0, if self.is_hot(&Hit::Opt(3, 0)) { p.hot } else { p.field });
            self.cv_stroke(orr, 4.0, p.line, 1.0);
            self.cv_text(label, &self.fonts.body, rf(orr.left + 14.0, orr.top, orr.right, orr.bottom), p.text);
            self.push(Hit::Opt(3, 0), orr);
        }
        y += 100.0;
        self.cv_text(
            "AetherRS uses this Task Manager for Ctrl+Shift+Esc, Start, and Win+X. Choose the Windows version in AetherRS Settings > Apps.",
            &self.fonts.small,
            rf(x0 + 28.0, y, w - 24.0, y + 20.0),
            p.sub,
        );
    }

    /// Action result: small InfoBar at the bottom right (Windows 11 Task Manager has no status bar).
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
        let bw = (tw + 56.0).min(w - x0 - 48.0);
        let r = rf(w - 24.0 - bw, h - 56.0, w - 24.0, h - 16.0);
        let (bg, ic, glyph) = match (ok, self.dark) {
            (true, true) => (rgb(57, 61, 27), p.ok, "\u{E73E}"),
            (true, false) => (rgb(223, 246, 221), p.ok, "\u{E73E}"),
            (false, true) => (rgb(68, 39, 38), p.bad, "\u{E783}"),
            (false, false) => (rgb(253, 231, 233), p.bad, "\u{E783}"),
        };
        let bg = if self.speed == 0 && self.status.is_empty() { p.card } else { bg };
        self.cv_fill(r, 6.0, bg);
        self.cv_stroke(r, 6.0, p.line, 1.0);
        self.cv_text(glyph, &self.fonts.icon_s, rf(r.left + 14.0, r.top, r.left + 34.0, r.bottom), ic);
        self.cv_text(&msg, &self.fonts.body, rf(r.left + 40.0, r.top, r.right - 12.0, r.bottom), p.text);
    }

    /// Custom-drawn window title bar: icon + "Task Manager", centered search box, window buttons.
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
        self.cv_text(name, &self.fonts.small, rf(48.0, 0.0, sr.left - 8.0, TITLE_H), tc);
        if self.search_visible() {
            let focused = self.search_focused;
            self.cv_fill(sr, 4.0, p.field);
            self.cv_stroke(sr, 4.0, p.line, 1.0);
            if focused {
                self.cv_fill(rf(sr.left + 1.0, sr.bottom - 2.0, sr.right - 1.0, sr.bottom), 1.0, p.accent);
            }
            self.cv_text("\u{E721}", &self.fonts.icon_s, rf(sr.left + 12.0, sr.top, sr.left + 32.0, sr.bottom), p.sub);
            self.push(Hit::Search, sr);
        }
        // Window buttons (46 DIP, full title bar height). Close turns red on hover.
        let zoomed = self.zoomed();
        for (i, (hit, glyph)) in [(Hit::Min, "\u{E921}"), (Hit::Max, if zoomed { "\u{E923}" } else { "\u{E922}" }), (Hit::Close, "\u{E8BB}")].into_iter().enumerate() {
            let r = rf(w - 46.0 * (3 - i) as f32, 0.0, w - 46.0 * (2 - i) as f32, TITLE_H);
            let hot = self.is_hot(&hit);
            let close = hit == Hit::Close;
            if hot {
                self.cv_fill(r, 0.0, if close { rgb(196, 43, 28) } else { p.hot });
            }
            self.cv_text(glyph, &self.fonts.cap, r, if hot && close { rgb(255, 255, 255) } else { tc });
            self.push(hit, r);
        }
    }

    fn draw_run(&self, w: f32, h: f32) {
        let p = self.pal;
        self.cv_fill(rf(0.0, 0.0, w, h), 0.0, alpha(rgb(0, 0, 0), 0.45));
        let (dw, dh) = (440.0f32, 200.0f32);
        let (dx, dy) = ((w - dw) / 2.0, (h - dh) / 2.0);
        let card = rf(dx, dy, dx + dw, dy + dh);
        self.cv_fill(card, 8.0, if self.dark { rgb(43, 43, 43) } else { rgb(249, 249, 249) });
        self.cv_stroke(card, 8.0, p.line, 1.0);
        self.cv_text("Create new task", &self.fonts.h, rf(dx + 24.0, dy + 16.0, dx + dw, dy + 40.0), p.text);
        self.cv_text("Type the name of a program, folder, document, or Internet resource.", &self.fonts.small, rf(dx + 24.0, dy + 44.0, dx + dw - 16.0, dy + 62.0), p.sub);
        let field = rf(dx + 24.0, dy + 78.0, dx + dw - 24.0, dy + 114.0);
        self.cv_fill(field, 4.0, p.field);
        self.cv_stroke(field, 4.0, p.accent, 1.0);
        // Administrator check box.
        let cb = rf(dx + 24.0, dy + 126.0, dx + 44.0, dy + 146.0);
        if self.run_admin {
            self.cv_fill(cb, 4.0, p.accent);
            self.cv_text("\u{E73E}", &self.fonts.icon_s, cb, p.on_accent);
        } else {
            self.cv_stroke(cb, 4.0, p.sub, 1.0);
        }
        self.cv_text("Create this task with administrative privileges", &self.fonts.body, rf(dx + 52.0, dy + 124.0, dx + dw, dy + 148.0), p.text);
        self.push(Hit::RunAdmin, rf(dx + 20.0, dy + 122.0, dx + dw - 24.0, dy + 150.0));
        let ok = rf(dx + dw - 224.0, dy + dh - 44.0, dx + dw - 124.0, dy + dh - 12.0);
        let cancel = rf(dx + dw - 116.0, dy + dh - 44.0, dx + dw - 24.0, dy + dh - 12.0);
        self.cv_fill(ok, 4.0, p.accent);
        self.cv_text("OK", &self.fonts.body, rf(ok.left + 40.0, ok.top, ok.right, ok.bottom), p.on_accent);
        self.cv_fill(cancel, 4.0, if self.is_hot(&Hit::RunCancel) { p.hot } else { p.field });
        self.cv_stroke(cancel, 4.0, p.line, 1.0);
        self.cv_text("Cancel", &self.fonts.body, rf(cancel.left + 28.0, cancel.top, cancel.right, cancel.bottom), p.text);
        self.push(Hit::RunOk, ok);
        self.push(Hit::RunCancel, cancel);
    }
}
