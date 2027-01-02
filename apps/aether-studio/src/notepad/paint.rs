//! Draws the whole window into a bitmap in memory and copies it at once (no flicker).

use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, SelectObject, HDC,
    SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{IsZoomed, SetTimer};

use crate::notepad::app::{pristine, App, PCache, Tab, View, TIMER_PREVIEW};
use crate::notepad::chrome;
use crate::notepad::editor;
use crate::notepad::gfx::{px, Canvas, Ctx, Hit, R};
use aether_text::md;
use crate::notepad::pill;
use crate::notepad::preview::{self, Op, Style};
use crate::notepad::selpill;
use crate::notepad::settings;
use crate::notepad::welcome;
use crate::notepad::win;

impl App {
    /// WM_PAINT. `dc` comes from BeginPaint.
    pub fn paint(&mut self, dc: HDC) {
        let (w, h) = unsafe { win::client_size(self.hwnd) };
        if w <= 0 || h <= 0 {
            return;
        }
        self.relayout();
        aether_core::uia::begin();
        let labels = self.labels();
        let editor_on = self.is_editor();
        let zoomed = unsafe { IsZoomed(self.hwnd) }.as_bool();
        let geo = self.geo;
        let dpi = self.dpi;
        // The document's DPI (zoom). Fonts are made at this size; no bitmap is enlarged.
        let zd = self.zdpi();
        let zoom = self.zoom;

        let mem = unsafe { CreateCompatibleDC(Some(dc)) };
        let bmp = unsafe { CreateCompatibleBitmap(dc, w, h) };
        let old = unsafe { SelectObject(mem, bmp.into()) };

        let face = self.cfg.ui_font.clone();
        let base = self.cfg.ui_size;
        let mut cx = Ctx { cv: Canvas::new(mem), th: &self.th, dpi, fonts: &mut self.fonts, hits: Vec::new() };
        let th = cx.th;
        cx.cv.fill(R::new(0, 0, w, h), th.editor_bg);
        let mode = match self.view {
            View::Edit => 0,
            View::Preview => 1,
            View::Split => 2,
        };
        let compact = self.cfg.compact_chrome;
        // Compact mode: the commands are in the title bar. Classic mode: they have their own bar below it.
        let inline_cmd = if compact { Some(mode) } else { None };
        let drag_float = self.tab_drag.and_then(|td| {
            (td.phase == crate::notepad::app::TabDragPhase::Reorder && td.moved)
                .then_some((self.active, td.cursor_x - td.grab_x))
        });
        let tg = chrome::paint_title(
            &mut cx,
            geo.title,
            &face,
            &self.cfg.font,
            base,
            &labels,
            self.active,
            self.hover,
            zoomed,
            inline_cmd,
            self.cfg.line_numbers,
            drag_float,
            &self.tab_slide,
            self.tab_scroll,
            self.tab_follow,
        );
        self.tab_strip_x0 = tg.x0;
        self.tab_strip_x1 = tg.x1;
        self.tab_strip_w = tg.tw;
        self.tab_scroll = tg.scroll;
        self.tab_scroll_max = tg.max_scroll;
        self.tab_follow = false;
        if !compact {
            cx.cv.fill(geo.cmd, th.bar);
            chrome::paint_cmd(&mut cx, geo.cmd, geo.cmd.l + px(dpi, 8), &face, &self.cfg.font, base, mode, self.hover, false, self.cfg.line_numbers);
        }

        self.scroll_ed = None;
        self.scroll_pv = None;
        let mut status_info = chrome::StatusInfo {
            has_doc: false,
            trouble: self.trouble.lines().next(),
            words: 0,
            sel_words: 0,
            sel_chars: 0,
            ln: 0,
            col: 0,
            zoom,
            enc: "UTF-8",
            eol: "CRLF",
            syntax: "Markdown",
        };
        let is_split = self.view == View::Split;
        let ed_lay = editor::Layout::from_app(&self.cfg, self.focus, is_split, dpi);
        match self.tabs.get_mut(self.active) {
            Some(Tab::Doc(d)) if pristine(d) => {
                welcome::paint(&mut cx, geo.content, &self.recent, &face, base, self.hover);
            }
            Some(Tab::Doc(d)) => {
                if self.find.open {
                    self.find.refresh(&d.buf.lines, d.buf.ver);
                }
                if geo.editor.w() > 0 {
                    cx.dpi = zd;
                    let font = cx.font(&self.cfg.font, self.cfg.font_size, 400, false);
                    let mut m = editor::metrics(&cx.cv, font, px(dpi, self.cfg.pad), ed_lay);
                    m.markdown = d.is_markdown() && self.cfg.live_md;
                    if m.markdown {
                        m = m.with_styles(&mut cx, &self.cfg.font, self.cfg.font_size);
                    }
                    cx.dpi = dpi;
                    editor::paint(&mut cx, d, &self.find, geo.editor, &m, self.caret_on, self.follow);
                    cx.hit(geo.editor, Hit::Editor);
                    let (pos, vis, total) = editor::doc_scroll_info(&cx.cv, d, &m, geo.editor);
                    if let Some(sb) = editor::scrollbar_layout(geo.editor, dpi, pos, vis, total) {
                        editor::paint_scrollbar(
                            &cx.cv,
                            &sb,
                            dpi,
                            th.editor_bg,
                            th.text,
                            th.accent,
                            self.hover == Some(Hit::VScroll),
                            self.drag == crate::notepad::app::Drag::VScroll,
                        );
                        cx.hit(sb.track, Hit::VScroll);
                        self.scroll_ed = Some(sb);
                    }
                    // Format bar above the selection (not while searching).
                    if !self.find.open {
                        if let Some((a, b)) = d.buf.sel() {
                            if let Some((x, y)) = editor::caret_pos(&cx.cv, d, &m, geo.editor, a.line, a.col) {
                                if a != b {
                                    let anchor = R::new(x, y, x + 1, y + m.lh);
                                    selpill::paint(&mut cx, geo.editor, anchor, &face, base, self.hover);
                                }
                            }
                        }
                    }
                }
                let words = chrome::word_count(&d.buf.lines);
                let (sel_words, sel_chars) = if d.buf.sel().is_some_and(|(a, b)| a != b) {
                    let st = d.buf.sel_text();
                    (st.split_whitespace().count(), st.chars().count())
                } else {
                    (0, 0)
                };
                status_info.has_doc = true;
                status_info.words = words;
                status_info.sel_words = sel_words;
                status_info.sel_chars = sel_chars;
                status_info.ln = d.buf.cur.line;
                status_info.col = d.buf.char_col(d.buf.cur);
                status_info.enc = d.enc.label();
                status_info.eol = d.eol.label();
                status_info.syntax = if d.is_markdown() { "Markdown" } else { "Text" };

                let pv = geo.preview;
                if pv.w() > 0 {
                    cx.cv.fill(pv, th.pv_bg);
                    // Preview mode: a centered reading column; Split mode: as wide as the pane.
                    let lw = if self.view == View::Preview { pv.w().min(px(zd, 920)) } else { pv.w() };
                    let col_l = pv.l + (pv.w() - lw) / 2;
                    let key = (d.buf.ver, lw, self.gen);
                    let stale = self.pcache.as_ref().map(|c| c.key) != Some(key);
                    // Large documents: a new layout at most every 120 ms; the timer does the rest.
                    let big = d.buf.lines.len() > 3000;
                    let due = self.pcache.is_none() || !big || self.pv_last.elapsed().as_millis() >= 120;
                    if stale && !due {
                        unsafe { SetTimer(Some(self.hwnd), TIMER_PREVIEW, 120, None) };
                    }
                    if stale && due {
                        self.pv_last = std::time::Instant::now();
                        let blocks = md::parse(&d.buf.text());
                        let folder = d.file().and_then(|f| f.parent()).map(|p| p.to_path_buf());
                        let st = Style {
                            body: &face,
                            code: &self.cfg.font,
                            pt: self.cfg.font_size,
                            code_pt: (self.cfg.font_size - 1).max(6),
                            fg: th.pv_fg,
                            muted: th.muted,
                            heading: th.heading,
                            link: th.link,
                            code_fg: th.code,
                            code_bg: th.code_bg,
                            quote: th.muted,
                            rule: th.line,
                            accent: th.accent,
                            bg: th.pv_bg,
                            chip: px(zd, 4),
                            dark: th.dark,
                            dir: folder.as_deref(),
                        };
                        // Layout at the zoomed DPI: fonts and the space between blocks grow together.
                        cx.dpi = zd;
                        let layout = preview::layout(&mut cx, &blocks, lw, &st, &mut self.widths);
                        cx.dpi = dpi;
                        self.pcache = Some(PCache { key, layout });
                    }
                    let mut task_hits: Vec<(R, usize)> = Vec::new();
                    if let Some(c) = &self.pcache {
                        let max = (c.layout.h - pv.h()).max(0);
                        if self.view == View::Split && self.follow {
                            // Split: the preview follows the caret proportionally.
                            let n = d.buf.lines.len().saturating_sub(1).max(1) as i64;
                            d.pscroll = (max as i64 * d.buf.cur.line as i64 / n) as i32;
                        }
                        d.pscroll = d.pscroll.clamp(0, max);
                        let (ox, oy) = (col_l, pv.t - d.pscroll);
                        for (r, n) in &c.layout.boxes {
                            task_hits.push((R::new(r.l + ox, r.t + oy, r.r + ox, r.b + oy), *n));
                        }
                        cx.cv.clip(pv);
                        for op in &c.layout.ops {
                            match op {
                                Op::Text { x, y, font, color, text } => {
                                    let _raw = crate::lang::raw();
                                    if oy + y < pv.b && oy + y + px(zd, 60) > pv.t {
                                        cx.cv.text(*font, ox + x, oy + y, text, *color);
                                    }
                                }
                                Op::Fill { r, color } => {
                                    let rr = R::new(r.l + ox, r.t + oy, r.r + ox, r.b + oy);
                                    if rr.meets(&pv) {
                                        cx.cv.fill(rr, *color);
                                    }
                                }
                                Op::Img { r, file } => {
                                    let rr = R::new(r.l + ox, r.t + oy, r.r + ox, r.b + oy);
                                    if rr.meets(&pv) {
                                        self.pics.draw(cx.cv.dc, file, rr, th.pv_bg);
                                    }
                                }
                            }
                        }
                        cx.cv.unclip();
                        self.pics.done();
                    }
                    cx.hit(pv, Hit::Preview);
                    // The checkboxes are registered after the preview area, so that they win on a click.
                    for (rr, n) in &task_hits {
                        if rr.meets(&pv) {
                            cx.hit(*rr, Hit::Task(*n));
                        }
                    }
                    if let Some(c) = &self.pcache {
                        if let Some(sb) = editor::scrollbar_layout(pv, dpi, d.pscroll, pv.h(), c.layout.h) {
                            editor::paint_scrollbar(
                                &cx.cv,
                                &sb,
                                dpi,
                                th.pv_bg,
                                th.pv_fg,
                                th.accent,
                                self.hover == Some(Hit::PScroll),
                                self.drag == crate::notepad::app::Drag::PScroll,
                            );
                            cx.hit(sb.track, Hit::PScroll);
                            self.scroll_pv = Some(sb);
                        }
                    }
                    let dv = geo.divider;
                    if dv.w() > 0 {
                        cx.cv.fill(dv, th.line);
                        cx.hit(R::new(dv.l - px(dpi, 3), dv.t, dv.r + px(dpi, 3), dv.b), Hit::Divider);
                    }
                }
            }
            None => {}
        }

        if self.cfg.show_status {
            chrome::paint_status(&mut cx, geo.status, &face, base, &status_info, self.hover);
        }
        if self.find.open && editor_on && !self.settings_open {
            pill::paint(&mut cx, geo.editor, &self.find, &face, base, self.hover, self.pill_focus, self.caret_on);
        }
        // The Settings pop-up: above content and bars, below the overlays (so Theme/Font pickers open cleanly above it).
        if self.settings_open {
            cx.cv.scrim(R::new(0, 0, w, h), 120);
            aether_core::uia::begin();
            let items = settings::visible(settings::entries(&self.cfg), self.nav, &self.settings_q);
            let view = settings::geo(R::new(0, 0, w, h), dpi).list.h();
            self.settings_scroll = self.settings_scroll.clamp(0, settings::max_scroll(&items, view, dpi));
            self.settings_sel = self.settings_sel.min(items.len().saturating_sub(1));
            let st = settings::Panel { nav: self.nav, q: &self.settings_q, items: &items, scroll: self.settings_scroll, sel: self.settings_sel };
            settings::modal(&mut cx, R::new(0, 0, w, h), &st, &face, base, self.hover);
        }
        // The comparison with the disk covers the content area (editor and preview), below the overlays.
        if let (Some(dv), Some(Tab::Doc(d))) = (&self.diff, self.tabs.get(self.active)) {
            App::diff_paint(dv, &d.buf.lines, &mut cx, geo.content, &face, base, self.hover);
        }
        // Overlays: slash menu hangs below caret; pickers center cleanly above Settings or content.
        if let Some(ov) = &self.overlay {
            let is_slash = ov.kind == crate::notepad::overlay::Kind::Slash;
            let mut anchor = None;
            if is_slash && editor_on && geo.editor.w() > 0 {
                if let Some(Tab::Doc(d)) = self.tabs.get(self.active) {
                    cx.dpi = zd;
                    let font = cx.font(&self.cfg.font, self.cfg.font_size, 400, false);
                    cx.dpi = dpi;
                    let mut m = editor::metrics(&cx.cv, font, px(dpi, self.cfg.pad), ed_lay);
                    m.markdown = d.is_markdown() && self.cfg.live_md;
                    anchor = editor::caret_pos(&cx.cv, d, &m, geo.editor, d.buf.cur.line, d.buf.cur.col)
                        .map(|(x, y)| R::new(x, y, x + 1, y + m.lh));
                }
            }
            let bounds = if self.settings_open {
                R::new(0, 0, w, h)
            } else if editor_on {
                geo.editor
            } else {
                geo.content
            };
            App::overlay_paint(ov, &mut cx, bounds, anchor, &face, base, self.hover);
        }
        // Floating toolbar / status bar tooltip when no modal or overlay is active.
        if !self.settings_open && self.overlay.is_none() && self.diff.is_none() {
            let hits_snap = cx.hits.clone();
            chrome::paint_tooltip(&mut cx, R::new(0, 0, w, h), &hits_snap, self.hover, &face, base);
        }
        let hits = std::mem::take(&mut cx.hits);
        drop(cx);
        self.hits = hits;
        self.follow = false;
        if let Some(at) = aether_core::uia::offer(self.hwnd, 0.0, 1.0, || self.places()) {
            let cv = Canvas::new(mem);
            let [l, t, r, b] = at.map(|v| v as i32);
            for out in 1..=2 {
                let place = R::new((l - out).max(0), (t - out).max(0), (r + out).min(w), (b + out).min(h));
                cv.round_frame(place, px(dpi, 6), self.th.text);
            }
        }

        unsafe {
            let _ = BitBlt(dc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
        }
    }
}
