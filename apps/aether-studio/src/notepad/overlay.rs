//! Floating overlays: slash menu (/table, /note, /code, /todo), command palette (Ctrl+K), quick switcher (Ctrl+P),
//! export (Ctrl+Shift+E), and searchable + scrollable live-preview pickers for Theme, Editor Font, and UI Font.
//! Only one is open at a time. Esc, a click outside, or losing focus closes it.
//! Hits: `Hit::Ov(i)` for row i (index in `shown`); `usize::MAX` for the panel's background.

use std::path::PathBuf;

use aether_text::buffer::Pos;
use aether_text::{html, md};

use crate::notepad::app::{App, Next};
use crate::notepad::config::Config;
use crate::notepad::gfx::{mix, px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind as IconKind};
use crate::notepad::settings;
use crate::notepad::win;

/// DrawText flags: left, vertically centered, one line.
const LEFT_VC: u32 = 4 | 32 | 2048;
/// DrawText flags: right, vertically centered, one line.
const RIGHT_VC: u32 = 2 | 4 | 32 | 2048;
/// DrawText flags: end ellipsis.
const ELLIPSIS: u32 = 32768;
/// Rows shown at once in scrollable pickers and overlays.
const MAX_ROWS: usize = 12;
/// Most files of a folder offered by the quick switcher.
const MAX_FILES: usize = 300;

/// The kind of overlay.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Slash,
    Palette,
    Switch,
    Export,
    /// Searchable & scrollable theme picker with live preview.
    Theme,
    /// Searchable & scrollable editor font picker with live preview.
    Font,
    /// Searchable & scrollable UI font picker with live preview.
    UiFont,
    /// Ctrl+G: a line number.
    Line,
}

impl Kind {
    fn has_preview(self) -> bool {
        matches!(self, Kind::Theme | Kind::Font | Kind::UiFont)
    }
}

/// What one row does.
#[derive(Clone, Debug)]
pub enum Act {
    /// A command through `Next::Cmd` (the same as the menus).
    Cmd(u32),
    /// Puts a piece of Markdown in place of the slash text on the active line.
    Snippet(&'static str),
    /// Opens a file.
    Open(PathBuf),
    /// Export: 0 copy HTML, 1 export clean HTML (dialog), 2 copy the raw Markdown.
    Export(u8),
    Line(usize),
    /// Chooses theme i (see `settings::choice_label`).
    Theme(usize),
    /// Chooses editor font face.
    Font(String),
    /// Chooses UI font face.
    UiFont(String),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub hint: String,
    pub act: Act,
}

pub struct Overlay {
    pub kind: Kind,
    /// The search query or the text after '/' (Slash).
    pub query: String,
    /// Selected row (index into `shown`).
    pub sel: usize,
    /// First visible row index in `shown` (supports smooth mouse-wheel scrolling independent of selection).
    pub scroll: usize,
    pub all: Vec<Item>,
    /// Indices into `all` that match the query.
    pub shown: Vec<usize>,
    /// The buffer line where the slash menu was opened.
    pub line: usize,
    /// The settings before live preview. Restored when the overlay closes without a choice.
    pub orig: Option<Config>,
}

impl Overlay {
    fn ensure_sel_visible(&mut self) {
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + MAX_ROWS {
            self.scroll = self.sel + 1 - MAX_ROWS;
        }
        let max_scroll = self.shown.len().saturating_sub(MAX_ROWS);
        self.scroll = self.scroll.min(max_scroll);
    }
}

/// Slash: (name, description, piece of Markdown).
const SLASH: [(&str, &str, &str); 15] = [
    ("/table", "Table", "| Column | Column |\n| --- | --- |\n|  |  |"),
    ("/note", "Callout: Note", "> [!NOTE]\n> "),
    ("/tip", "Callout: Tip", "> [!TIP]\n> "),
    ("/code", "Code block", "```\n\n```"),
    ("/todo", "Checklist", "- [ ] "),
    ("/h1", "Heading 1", "# "),
    ("/h2", "Heading 2", "## "),
    ("/h3", "Heading 3", "### "),
    ("/quote", "Quote", "> "),
    ("/bullet", "Bulleted list", "- "),
    ("/number", "Numbered list", "1. "),
    ("/rule", "Horizontal rule", "---"),
    ("/link", "Link", "[text](https://)"),
    ("/image", "Image", "![alt](https://)"),
    ("/strike", "Strikethrough", "~~text~~"),
];

/// Palette: (label, shortcut, command id).
const PALETTE: [(&str, &str, u32); 53] = [
    ("New tab", "Ctrl+N", 1001),
    ("Open…", "Ctrl+O", 1002),
    ("Save", "Ctrl+S", 1003),
    ("Save as…", "Ctrl+Shift+S", 1004),
    ("Close tab", "Ctrl+W", 1005),
    ("Settings", "Ctrl+,", 1006),
    ("Undo", "Ctrl+Z", 1008),
    ("Redo", "Ctrl+Y", 1018),
    ("Cut", "Ctrl+X", 1009),
    ("Copy", "Ctrl+C", 1010),
    ("Paste", "Ctrl+V", 1011),
    ("Select all", "Ctrl+A", 1012),
    ("Find", "Ctrl+F", 1016),
    ("Replace", "Ctrl+H", 1017),
    ("Go to line…", "Ctrl+G", 1046),
    ("Insert time and date", "F5", 1047),
    ("Line endings: Windows (CRLF)", "", 1048),
    ("Line endings: Unix (LF)", "", 1049),
    ("Encoding: UTF-8", "", 1050),
    ("Encoding: UTF-8 with BOM", "", 1051),
    ("Encoding: UTF-16 LE", "", 1052),
    ("Toggle preview", "Ctrl+Shift+M", 1013),
    ("Choose theme…", "Ctrl+T", 1045),
    ("Choose editor font…", "", 1055),
    ("Choose UI font…", "", 1056),
    ("Toggle reading width (Centered / Full)", "", 1029),
    ("Toggle line numbers", "", 1026),
    ("Toggle word wrap", "", 1027),
    ("Focus mode", "Ctrl+Shift+F", 1019),
    ("Next tab", "Ctrl+Tab", 1014),
    ("Quick switcher", "Ctrl+P", 1021),
    ("Export…", "Ctrl+Shift+E", 1022),
    ("Diff against disk", "Ctrl+D", 1025),
    ("Print…", "Ctrl+Shift+P", 1060),
    ("Save as PDF…", "", 1061),
    ("Table of contents…", "", 1062),
    ("Insert link", "Ctrl+L", 1030),
    ("Strikethrough", "Ctrl+Shift+X", 1044),
    ("Insert image", "", 1031),
    ("Insert table", "", 1032),
    ("Insert horizontal rule", "", 1033),
    ("Bulleted list", "", 1034),
    ("Numbered list", "", 1035),
    ("Checklist", "Ctrl+Shift+L", 1036),
    ("Quote", "", 1037),
    ("Heading 1", "", 1038),
    ("Heading 2", "", 1039),
    ("Heading 3", "", 1040),
    ("Code block", "", 1041),
    ("Callout: Note", "", 1042),
    ("Callout: Tip", "", 1043),
    ("About Notepad", "", 1015),
    ("Exit", "", 1007),
];

/// Subsequence match without case: every character of the query has to appear in order.
fn fuzzy(q: &str, s: &str) -> bool {
    let mut it = s.chars().flat_map(|c| c.to_lowercase());
    q.chars().flat_map(|c| c.to_lowercase()).all(|qc| it.any(|sc| sc == qc))
}

fn refilter(ov: &mut Overlay) {
    let q = ov.query.trim().to_string();
    if ov.kind == Kind::Line {
        let n = q.parse::<usize>().ok().filter(|n| *n > 0);
        ov.all = n.map(|n| Item { label: format!("Go to line {n}"), hint: "Enter".into(), act: Act::Line(n) }).into_iter().collect();
        ov.shown = (0..ov.all.len()).collect();
        ov.sel = 0;
        ov.scroll = 0;
        return;
    }
    ov.shown = (0..ov.all.len())
        .filter(|&i| fuzzy(&q, &ov.all[i].label) || (!q.is_empty() && fuzzy(&q, &ov.all[i].hint)))
        .collect();
    ov.sel = 0;
    ov.scroll = 0;
}

fn placeholder(kind: Kind) -> &'static str {
    match kind {
        Kind::Palette => "Type a command…",
        Kind::Switch => "Open a note…",
        Kind::Export => "Export",
        Kind::Theme => "Search themes (dark, light, catppuccin, tokyo, nord…)",
        Kind::Font => "Search editor fonts (cascadia, jetbrains, consolas…)",
        Kind::UiFont => "Search UI fonts (segoe, inter, bahnschrift…)",
        Kind::Line => "Line number…",
        Kind::Slash => "",
    }
}

fn sq(r: R, s: i32) -> R {
    let cx = (r.l + r.r) / 2;
    let cy = (r.t + r.b) / 2;
    R::at(cx - s / 2, cy - s / 2, s, s)
}

impl App {
    /// Opens an overlay. The slash menu is opened from `apply` through `slash_sync`, not directly.
    pub fn open_overlay(&mut self, kind: Kind) {
        let all: Vec<Item> = match kind {
            Kind::Slash => SLASH
                .iter()
                .map(|(n, h, s)| Item { label: n.to_string(), hint: h.to_string(), act: Act::Snippet(s) })
                .collect(),
            Kind::Palette => PALETTE
                .iter()
                .map(|(l, h, id)| Item { label: l.to_string(), hint: h.to_string(), act: Act::Cmd(*id) })
                .collect(),
            Kind::Switch => self.switch_items(),
            Kind::Line => Vec::new(),
            Kind::Theme => (0..settings::CHOICES)
                .map(|i| {
                    let (label, hint) = settings::choice_label(i);
                    Item { label, hint, act: Act::Theme(i) }
                })
                .collect(),
            Kind::Font => settings::editor_fonts()
                .into_iter()
                .map(|(label, hint)| {
                    let act = Act::Font(label.clone());
                    Item { label, hint, act }
                })
                .collect(),
            Kind::UiFont => settings::ui_fonts()
                .into_iter()
                .map(|(label, hint)| {
                    let act = Act::UiFont(label.clone());
                    Item { label, hint, act }
                })
                .collect(),
            Kind::Export => vec![
                Item { label: "Copy as HTML".into(), hint: "clipboard".into(), act: Act::Export(0) },
                Item { label: "Export clean HTML…".into(), hint: ".html".into(), act: Act::Export(1) },
                Item { label: "Markdown (raw)".into(), hint: "clipboard".into(), act: Act::Export(2) },
            ],
        };
        let line = self.doc().map(|d| d.buf.cur.line).unwrap_or(0);
        let orig = kind.has_preview().then(|| self.cfg.clone());
        let mut ov = Overlay { kind, query: String::new(), sel: 0, scroll: 0, all, shown: Vec::new(), line, orig };
        refilter(&mut ov);
        match kind {
            Kind::Theme => {
                ov.sel = settings::current_choice(&self.cfg).min(ov.shown.len().saturating_sub(1));
                ov.ensure_sel_visible();
            }
            Kind::Font => {
                if let Some(pos) = ov.all.iter().position(|it| it.label.eq_ignore_ascii_case(&self.cfg.font)) {
                    ov.sel = pos;
                    ov.ensure_sel_visible();
                }
            }
            Kind::UiFont => {
                if let Some(pos) = ov.all.iter().position(|it| it.label.eq_ignore_ascii_case(&self.cfg.ui_font)) {
                    ov.sel = pos;
                    ov.ensure_sel_visible();
                }
            }
            _ => {}
        }
        self.overlay = Some(ov);
        self.pill_focus = false;
        self.inval();
    }

    pub fn close_overlay(&mut self) {
        let Some(ov) = self.overlay.take() else { return };
        // Restore original config when cancelling live preview (Theme, Font, UI Font).
        if let Some(orig) = ov.orig {
            self.apply_cfg(orig);
        }
        self.inval();
    }

    /// Applies the currently selected Theme / Font / UI Font as a live preview without saving to disk.
    fn live_preview(&mut self) {
        let target = self.overlay.as_ref().and_then(|ov| {
            let base = ov.orig.as_ref()?;
            let &idx = ov.shown.get(ov.sel)?;
            match &ov.all[idx].act {
                Act::Theme(i) => Some(settings::choice_cfg(base, *i)),
                Act::Font(name) => {
                    let mut c = base.clone();
                    c.font = name.clone();
                    Some(c)
                }
                Act::UiFont(name) => {
                    let mut c = base.clone();
                    c.ui_font = name.clone();
                    Some(c)
                }
                _ => None,
            }
        });
        if let Some(c) = target {
            self.apply_cfg(c);
        }
    }

    /// Mouse wheel scrolling inside an open overlay list (scrolls all themes/fonts/items smoothly).
    pub fn overlay_wheel(&mut self, delta: i32) {
        let Some(ov) = self.overlay.as_mut() else { return };
        if ov.shown.len() <= MAX_ROWS || delta == 0 {
            return;
        }
        let max_scroll = ov.shown.len().saturating_sub(MAX_ROWS);
        let step = ((delta.abs() * 3) / 120).max(1) as usize;
        if delta > 0 {
            ov.scroll = ov.scroll.saturating_sub(step);
        } else {
            ov.scroll = (ov.scroll + step).min(max_scroll);
        }
        self.inval();
    }

    /// Recent files, and the .md/.txt files in the active document's folder.
    fn switch_items(&self) -> Vec<Item> {
        let mut out: Vec<Item> = Vec::new();
        for p in &self.recent {
            out.push(Item { label: file_label(p), hint: "recent".into(), act: Act::Open(p.clone()) });
        }
        let dir = self.doc().and_then(|d| d.file()).and_then(|p| p.parent()).map(|p| p.to_path_buf());
        if let Some(dir) = dir {
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten().take(MAX_FILES) {
                    let p = e.path();
                    let ok = p.extension().and_then(|x| x.to_str()).is_some_and(|x| {
                        x.eq_ignore_ascii_case("md") || x.eq_ignore_ascii_case("txt")
                    });
                    if ok && p.is_file() && !out.iter().any(|i| matches!(&i.act, Act::Open(q) if *q == p)) {
                        out.push(Item { label: file_label(&p), hint: "folder".into(), act: Act::Open(p) });
                    }
                }
            }
        }
        out
    }

    /// Called after the buffer changed: opens, updates or closes the slash menu.
    pub fn slash_sync(&mut self) {
        let Some(d) = self.doc() else { return };
        let cur = d.buf.cur.line;
        let text = d.buf.lines.get(cur).cloned().unwrap_or_default();
        match self.overlay.as_mut() {
            Some(ov) if ov.kind == Kind::Slash => {
                let valid = ov.line == cur && text.starts_with('/') && !text[1..].contains(char::is_whitespace);
                if valid {
                    ov.query = text[1..].to_string();
                    refilter(ov);
                    self.inval();
                } else {
                    self.close_overlay();
                }
            }
            Some(_) => {}
            None => {
                if text == "/" && self.editing() && self.doc().is_some_and(|d| d.is_markdown()) {
                    self.open_overlay(Kind::Slash);
                }
            }
        }
    }

    /// A key in an overlay. `Some` when it was handled.
    pub fn overlay_key(&mut self, vk: u32) -> Option<Next> {
        let kind = self.overlay.as_ref()?.kind;
        if kind != Kind::Slash && !matches!(vk, 0x1B | 0x26 | 0x28 | 0x21 | 0x22 | 0x0D | 0x09) {
            let ov = self.overlay.as_mut()?;
            let old = ov.query.clone();
            if crate::text_edit::key("notepad-query", &mut ov.query, vk as u16, 200) {
                if ov.query != old {
                    refilter(ov);
                    self.live_preview();
                }
                self.inval();
                return Some(Next::None);
            }
        }
        match vk {
            0x1B => {
                self.close_overlay();
                Some(Next::None)
            }
            0x26 | 0x28 | 0x21 | 0x22 => {
                if let Some(ov) = self.overlay.as_mut() {
                    let n = ov.shown.len();
                    if n > 0 {
                        ov.sel = match vk {
                            0x26 => (ov.sel + n - 1) % n,
                            0x28 => (ov.sel + 1) % n,
                            0x21 => ov.sel.saturating_sub(MAX_ROWS),
                            _ => (ov.sel + MAX_ROWS).min(n - 1),
                        };
                        ov.ensure_sel_visible();
                    }
                }
                self.live_preview();
                self.inval();
                Some(Next::None)
            }
            0x0D | 0x09 => {
                let i = self.overlay.as_ref()?.sel;
                Some(self.overlay_pick(i))
            }
            _ if kind == Kind::Slash => None,
            _ => Some(Next::None),
        }
    }

    /// A character typed while an overlay is open. True when it went into the query.
    pub fn overlay_chr(&mut self, s: &str) -> bool {
        match self.overlay.as_mut() {
            Some(ov) if ov.kind != Kind::Slash => {
                ov.query.push_str(s);
                refilter(ov);
                self.live_preview();
                self.inval();
                true
            }
            _ => false,
        }
    }

    /// A click or Enter on row `i` (index into `shown`). The overlay closes first.
    pub fn overlay_pick(&mut self, i: usize) -> Next {
        let Some(ov) = self.overlay.take() else { return Next::None };
        self.inval();
        let Some(&idx) = ov.shown.get(i) else { return Next::None };
        let act = ov.all[idx].act.clone();
        match act {
            Act::Cmd(id) => Next::Cmd(id),
            Act::Open(p) => Next::Open(p),
            Act::Snippet(s) => {
                self.insert_snippet(s, ov.line);
                Next::None
            }
            Act::Export(k) => self.export_action(k),
            Act::Line(n) => {
                self.goto_line(n);
                Next::None
            }
            Act::Theme(i) => {
                settings::commit_choice(self, i);
                Next::None
            }
            Act::Font(name) => {
                self.set_cfg("editor", "font", &name);
                Next::None
            }
            Act::UiFont(name) => {
                self.set_cfg("ui", "font", &name);
                Next::None
            }
        }
    }

    /// Replaces the slash text (from column 0 to the end of line `line`) with a piece of Markdown.
    fn insert_snippet(&mut self, s: &str, line: usize) {
        self.apply(|b| {
            let li = line.min(b.lines.len().saturating_sub(1));
            let end = b.lines[li].len();
            b.replace_range(Pos::new(li, 0), Pos::new(li, end), s);
        });
    }

    fn export_action(&mut self, k: u8) -> Next {
        let Some(d) = self.doc() else { return Next::None };
        let text = d.buf.text();
        match k {
            0 => {
                let out = html::fragment(&md::parse(&text)).replace('\n', "\r\n");
                unsafe { win::clip_set(self.hwnd, &out) };
                Next::None
            }
            1 => Next::Cmd(1023),
            _ => {
                unsafe { win::clip_set(self.hwnd, &text.replace('\n', "\r\n")) };
                Next::None
            }
        }
    }

    /// Draws the overlay. `anchor` = the caret's line box (used by the slash menu). `bounds` = container rect.
    pub fn overlay_paint(ov: &Overlay, cx: &mut Ctx, bounds: R, anchor: Option<R>, face: &str, base: i32, hover: Option<Hit>) {
        let dpi = cx.dpi;
        let p = |v: i32| px(dpi, v);
        let th = cx.th;
        let f = cx.font(face, base, 400, false);
        let fh = cx.font(face, (base - 1).max(7), 400, false);
        let gap = p(8);
        let pad = p(8);
        let row_h = p(30);
        let slash = ov.kind == Kind::Slash;
        let has_pv = ov.kind.has_preview();
        let input_h = if slash { 0 } else { p(40) };
        let rows = if has_pv { MAX_ROWS } else { ov.shown.len().min(MAX_ROWS).max(1) };
        let h = (input_h + rows as i32 * row_h + pad * 2).min(bounds.h() - p(24)).max(p(120));
        let w_want = if slash {
            p(270)
        } else if has_pv {
            p(720)
        } else {
            p(500)
        };
        let list_w = p(296);
        let w = w_want.min(bounds.w() - gap * 2).max(p(220));
        let (x, y) = match (slash, anchor) {
            (true, Some(a)) => {
                let mut y = a.b + gap;
                if y + h > bounds.b {
                    y = a.t - h - gap;
                }
                (a.l.clamp(bounds.l + gap, (bounds.r - gap - w).max(bounds.l + gap)), y)
            }
            _ => (bounds.l + (bounds.w() - w) / 2, bounds.t + ((bounds.h() - h) / 3).max(p(32))),
        };
        let panel = R::new(x, y, x + w, y + h);
        let split = (panel.l + pad + list_w).min(panel.r - p(160));
        cx.cv.round(panel, p(12), th.find_bg);
        cx.cv.round_frame(panel, p(12), th.line);
        cx.hit(panel, Hit::Ov(usize::MAX));

        if !slash {
            let ir = R::new(panel.l + pad, panel.t + pad, panel.r - pad, panel.t + pad + input_h - p(6));
            cx.cv.round(ir, p(7), th.input);
            cx.cv.round_frame(ir, p(7), th.accent);
            icons::draw(&cx.cv, IconKind::Search, sq(R::at(ir.l + p(6), ir.t, p(22), ir.h()), p(14)), th.accent);
            let count_txt = if ov.all.len() > 1 {
                format!("{} / {}", ov.shown.len(), ov.all.len())
            } else {
                String::new()
            };
            let cw = if count_txt.is_empty() { 0 } else { cx.cv.width(fh, &count_txt) + p(14) };
            let text_r = R::new(ir.l + p(30), ir.t, ir.r - cw - p(8), ir.b);
            let (txt, col) = if ov.query.is_empty() { (placeholder(ov.kind), th.muted) } else { (ov.query.as_str(), th.text) };
            cx.cv.text_box(f, text_r, txt, col, LEFT_VC | ELLIPSIS);
            if !count_txt.is_empty() {
                cx.cv.text_box(fh, R::new(ir.r - cw - p(6), ir.t, ir.r - p(8), ir.b), &count_txt, th.muted, RIGHT_VC);
            }
            let end = if ov.query.is_empty() { 0 } else { cx.cv.width(f, &ov.query) };
            aether_core::ime::here((text_r.l + end).min(text_r.r) as f32, text_r.t as f32, text_r.b as f32);
        }

        let top = panel.t + pad + input_h;
        let list_b = panel.b - pad;
        let vis_rows = ((list_b - top) / row_h).max(1) as usize;
        let has_sb = ov.shown.len() > vis_rows;
        let sb_w = if has_sb { p(10) } else { 0 };
        let row_r_edge = if has_pv { split - pad - sb_w } else { panel.r - pad - sb_w };

        if ov.shown.is_empty() {
            let r = R::new(panel.l + pad + p(6), top, row_r_edge, top + row_h);
            cx.cv.text_box(f, r, "No matches", th.muted, LEFT_VC);
        }

        let start = ov.scroll.min(ov.shown.len().saturating_sub(vis_rows));
        for (row, (i, &idx)) in ov.shown.iter().enumerate().skip(start).take(vis_rows).enumerate() {
            let item = &ov.all[idx];
            let r = R::new(panel.l + pad, top + row as i32 * row_h, row_r_edge, top + (row as i32 + 1) * row_h);
            let h_here = Hit::Ov(i);
            if i == ov.sel {
                cx.cv.round(r, p(6), mix(th.find_bg, th.accent, 65));
            } else if hover == Some(h_here) {
                cx.cv.round(r, p(6), th.hover);
            }
            let mut lab_l = r.l + p(8);
            let mut hint_w = p(84);
            if let Act::Theme(c) = &item.act {
                // Crisp 3-dot anti-aliased theme swatch (bg, fg, accent)
                let (bg, fg, ac) = settings::choice_swatch(*c);
                let cy = (r.t + r.b) as f32 * 0.5;
                let dr = p(4) as f32;
                let mut sx = lab_l as f32 + dr;
                for col in [bg, fg, ac] {
                    cx.cv.circle_aa(sx, cy, dr + 0.6, th.line, 180);
                    cx.cv.circle_aa(sx, cy, dr, col, 255);
                    sx += dr * 2.0 + p(3) as f32;
                }
                lab_l = sx.ceil() as i32 + p(4);
                hint_w = p(64);
            } else if matches!(&item.act, Act::Font(_) | Act::UiFont(_)) {
                hint_w = p(76);
            }
            let lab = R::new(lab_l, r.t, (r.r - hint_w - p(8)).max(lab_l + p(40)), r.b);
            let label_font = match &item.act {
                Act::Font(name) | Act::UiFont(name) => cx.font(name, base, 400, false),
                _ => f,
            };
            cx.cv.text_box(label_font, lab, &item.label, th.text, LEFT_VC | ELLIPSIS);
            if !item.hint.is_empty() {
                let hr = R::new(r.r - hint_w - p(6), r.t, r.r - p(6), r.b);
                cx.cv.text_box(fh, hr, &item.hint, th.muted, RIGHT_VC | ELLIPSIS);
            }
            cx.hit(r, h_here);
        }

        // Crisp anti-aliased scrollbar thumb for scrollable lists
        if has_sb {
            let track_x = row_r_edge + p(3);
            let track_h = (list_b - top).max(1);
            let total = ov.shown.len() as i32;
            let vis = vis_rows as i32;
            let thumb_h = (track_h * vis / total).max(p(22));
            let max_s = (ov.shown.len() - vis_rows).max(1) as i32;
            let ty = top + (track_h - thumb_h) * (start as i32).clamp(0, max_s) / max_s;
            cx.cv.round_aa(R::at(track_x, ty, p(4), thumb_h), p(2) as f32, mix(th.find_bg, th.text, 105), 220);
        }

        if has_pv {
            cx.cv.fill(R::new(split, top, split + 1, list_b), th.line);
            let pane = R::new(split + pad, top, panel.r - pad, list_b);
            let preview_idx = match hover {
                Some(Hit::Ov(hi)) if hi < ov.shown.len() => hi,
                _ => ov.sel,
            };
            if let Some(&idx) = ov.shown.get(preview_idx) {
                match &ov.all[idx].act {
                    Act::Theme(c) => theme_preview(cx, pane, *c, face, base),
                    Act::Font(name) => font_preview(cx, pane, name, true, base),
                    Act::UiFont(name) => font_preview(cx, pane, name, false, base),
                    _ => {}
                }
            }
        }
    }
}

/// Theme preview on the right: heading, paragraph, code block, link and quote.
fn theme_preview(cx: &mut Ctx, pane: R, c: usize, face: &str, base: i32) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let line = cx.th.line;
    let (bg, fg, ac) = settings::choice_swatch(c);
    let (name, tone) = settings::choice_label(c);
    let body = cx.font(face, base, 400, false);
    let head = cx.font(face, base + 3, 700, false);
    let small = cx.font(face, (base - 1).max(7), 400, false);
    let mono = cx.font("Consolas", base, 400, false);
    let lh = p(22);

    cx.cv.round(pane, p(10), bg);
    cx.cv.round_frame(pane, p(10), line);
    let inner = pane.inset(p(16), p(14));

    let mut y = inner.t;
    cx.cv.text_box(head, R::new(inner.l, y, inner.r, y + lh + p(4)), &name, ac, LEFT_VC | ELLIPSIS);
    y += lh + p(4);
    cx.cv.text_box(small, R::new(inner.l, y, inner.r, y + p(18)), &tone, mix(fg, bg, 110), LEFT_VC);
    y += p(24);
    cx.cv.text_box(body, R::new(inner.l, y, inner.r, y + lh), "The quick brown fox jumps over the lazy dog.", fg, LEFT_VC | ELLIPSIS);
    y += lh + p(10);

    let code = R::new(inner.l, y, inner.r, y + lh * 2 + p(14));
    cx.cv.round_aa(code, p(7) as f32, mix(bg, fg, 26), 255);
    let cl = code.inset(p(10), p(6));
    let half = cl.h() / 2;
    cx.cv.text_box(mono, R::new(cl.l, cl.t, cl.r, cl.t + half), "fn render(fps: u32) -> bool {", fg, LEFT_VC | ELLIPSIS);
    cx.cv.text_box(mono, R::new(cl.l, cl.t + half, cl.r, cl.b), "    fps >= 120 // crisp & smooth", mix(fg, ac, 125), LEFT_VC | ELLIPSIS);
    y = code.b + p(12);

    cx.cv.text_box(body, R::new(inner.l, y, inner.r, y + lh), "Interactive Markdown link", ac, LEFT_VC | ELLIPSIS);
    y += lh + p(8);
    cx.cv.round_aa(R::new(inner.l, y + p(2), inner.l + p(3), y + lh - p(2)), 1.5, ac, 255);
    cx.cv.text_box(body, R::new(inner.l + p(12), y, inner.r, y + lh), "Clean quote with balanced contrast", mix(fg, bg, 90), LEFT_VC | ELLIPSIS);
}

/// Live typography preview for Editor Font and UI Font pickers.
fn font_preview(cx: &mut Ctx, pane: R, sample_face: &str, is_editor: bool, base: i32) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    let bg = th.editor_bg;
    let fg = th.editor_fg;
    let ac = th.accent;

    let f_head = cx.font(sample_face, base + 4, 700, false);
    let f_reg = cx.font(sample_face, base + 1, 400, false);
    let f_bold = cx.font(sample_face, base + 1, 700, false);
    let f_ital = cx.font(sample_face, base + 1, 400, true);
    let f_small = cx.font(sample_face, (base - 1).max(7), 400, false);
    let lh = p(24);

    cx.cv.round(pane, p(10), bg);
    cx.cv.round_frame(pane, p(10), th.line);
    let inner = pane.inset(p(16), p(14));
    let mut y = inner.t;

    cx.cv.text_box(f_head, R::new(inner.l, y, inner.r, y + lh + p(4)), sample_face, ac, LEFT_VC | ELLIPSIS);
    y += lh + p(6);
    cx.cv.text_box(f_small, R::new(inner.l, y, inner.r, y + p(18)), if is_editor { "Editor font preview" } else { "Interface font preview" }, th.muted, LEFT_VC);
    y += p(26);

    cx.cv.text_box(f_reg, R::new(inner.l, y, inner.r, y + lh), "AaBbCcDdEeFfGg 0123456789", fg, LEFT_VC | ELLIPSIS);
    y += lh + p(6);
    cx.cv.text_box(f_bold, R::new(inner.l, y, inner.r, y + lh), "Bold heading & strong emphasis", fg, LEFT_VC | ELLIPSIS);
    y += lh + p(6);
    cx.cv.text_box(f_ital, R::new(inner.l, y, inner.r, y + lh), "Italic notes and subtle emphasis", mix(fg, th.muted, 90), LEFT_VC | ELLIPSIS);
    y += lh + p(12);

    let box_r = R::new(inner.l, y, inner.r, (y + lh * 2 + p(14)).min(inner.b));
    if box_r.h() >= lh {
        cx.cv.round_aa(box_r, p(7) as f32, th.code_bg, if th.dark { 220 } else { 235 });
        let cl = box_r.inset(p(10), p(6));
        let half = cl.h() / 2;
        if is_editor {
            cx.cv.text_box(f_reg, R::new(cl.l, cl.t, cl.r, cl.t + half), "0O 1lI != => -> <= >= {}", th.code, LEFT_VC | ELLIPSIS);
            cx.cv.text_box(f_reg, R::new(cl.l, cl.t + half, cl.r, cl.b), "- [x] Hanging indent & `code`", fg, LEFT_VC | ELLIPSIS);
        } else {
            cx.cv.text_box(f_reg, R::new(cl.l, cl.t, cl.r, cl.t + half), "File  Edit  View  Insert  |  Settings", fg, LEFT_VC | ELLIPSIS);
            cx.cv.text_box(f_small, R::new(cl.l, cl.t + half, cl.r, cl.b), "128 words · Ln 12, Col 4 · 100% · UTF-8", th.muted, LEFT_VC | ELLIPSIS);
        }
    }
}

fn file_label(p: &std::path::Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}
