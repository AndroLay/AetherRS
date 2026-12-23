//! Overlay mengambang di atas editor: menu slash (/table, /note, /code, /todo), palet perintah (Ctrl+K),
//! pengalih cepat (Ctrl+P), dan popover ekspor (Ctrl+Shift+E). Hanya satu yang terbuka.
//! Ditutup oleh Esc, klik di luar, atau jendela kehilangan fokus.
//! Hit: `Hit::Ov(i)` untuk baris ke-i (indeks `shown`); `usize::MAX` untuk latar panel.
#![allow(dead_code)]

use std::path::PathBuf;

use aether_text::buffer::Pos;
use aether_text::{html, md};

use crate::notepad::app::{App, Next};
use crate::notepad::config::Config;
use crate::notepad::gfx::{mix, px, Ctx, Hit, R};
use crate::notepad::settings;
use crate::notepad::win;

/// Flag DrawText: kiri, tengah vertikal, satu baris.
const LEFT_VC: u32 = 4 | 32 | 2048;
/// Flag DrawText: kanan, tengah vertikal, satu baris.
const RIGHT_VC: u32 = 2 | 4 | 32 | 2048;
/// Flag DrawText: tengah horizontal dan vertikal, satu baris.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;
/// Jumlah baris yang tampil sekaligus. Baris di luar jendela ini digulir mengikuti pilihan.
const MAX_ROWS: usize = 10;

/// Indeks baris pertama yang digambar agar baris `sel` tetap terlihat.
fn scroll_start(sel: usize) -> usize {
    if sel < MAX_ROWS {
        0
    } else {
        sel + 1 - MAX_ROWS
    }
}
/// Batas jumlah berkas dari folder yang masuk pengalih cepat.
const MAX_FILES: usize = 300;

/// Jenis overlay.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Slash,
    Palette,
    Switch,
    Export,
    /// Pemilih tema dengan pratinjau langsung.
    Theme,
    /// Ctrl+G: a line number.
    Line,
}

/// Aksi satu baris.
#[derive(Clone, Debug)]
pub enum Act {
    /// Perintah lewat jalur `Next::Cmd` (sama seperti menu).
    Cmd(u32),
    /// Sisipkan potongan Markdown menggantikan teks slash di baris aktif.
    Snippet(&'static str),
    /// Buka berkas.
    Open(PathBuf),
    /// Aksi ekspor: 0 salin HTML, 1 ekspor HTML bersih (dialog), 2 salin Markdown mentah.
    Export(u8),
    Line(usize),
    /// Pilih tema ke-i (lihat `settings::choice_label`).
    Theme(usize),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub hint: String,
    pub act: Act,
}

pub struct Overlay {
    pub kind: Kind,
    /// Kueri (Palette, Switch) atau teks setelah '/' (Slash).
    pub query: String,
    /// Baris terpilih (indeks ke `shown`).
    pub sel: usize,
    pub all: Vec<Item>,
    /// Indeks ke `all` yang cocok dengan kueri.
    pub shown: Vec<usize>,
    /// Baris buffer tempat menu slash dibuka.
    pub line: usize,
    /// Konfigurasi sebelum pratinjau tema. Dipulihkan bila overlay ditutup tanpa memilih.
    pub orig: Option<Config>,
}

/// Slash: (nama, keterangan, potongan Markdown).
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

/// Palet: (label, pintasan, id perintah).
const PALETTE: [(&str, &str, u32); 47] = [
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
    ("Toggle line numbers", "", 1026),
    ("Toggle word wrap", "", 1027),
    ("Focus mode", "Ctrl+Shift+F", 1019),
    ("Next tab", "Ctrl+Tab", 1014),
    ("Quick switcher", "Ctrl+P", 1021),
    ("Export…", "Ctrl+Shift+E", 1022),
    ("Diff against disk", "Ctrl+D", 1025),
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

/// Pencocokan subsekuens tidak peka huruf besar: setiap karakter kueri harus muncul berurutan.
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
        return;
    }
    ov.shown = (0..ov.all.len()).filter(|&i| fuzzy(&q, &ov.all[i].label)).collect();
    ov.sel = 0;
}

fn placeholder(kind: Kind) -> &'static str {
    match kind {
        Kind::Palette => "Type a command…",
        Kind::Switch => "Open a note…",
        Kind::Export => "Export",
        Kind::Theme => "Choose theme…",
        Kind::Line => "Line number…",
        Kind::Slash => "",
    }
}

impl App {
    /// Buka overlay. Slash dibuka dari `apply` lewat `slash_sync`, bukan langsung.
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
            Kind::Export => vec![
                Item { label: "Copy as HTML".into(), hint: "clipboard".into(), act: Act::Export(0) },
                Item { label: "Export clean HTML…".into(), hint: ".html".into(), act: Act::Export(1) },
                Item { label: "Markdown (raw)".into(), hint: "clipboard".into(), act: Act::Export(2) },
            ],
        };
        let line = self.doc().map(|d| d.buf.cur.line).unwrap_or(0);
        let orig = (kind == Kind::Theme).then(|| self.cfg.clone());
        let mut ov = Overlay { kind, query: String::new(), sel: 0, all, shown: Vec::new(), line, orig };
        refilter(&mut ov);
        if kind == Kind::Theme {
            // Mulai dari tema yang sedang aktif.
            ov.sel = settings::current_choice(&self.cfg);
        }
        self.overlay = Some(ov);
        self.pill_focus = false;
        self.inval();
    }

    pub fn close_overlay(&mut self) {
        let Some(ov) = self.overlay.take() else { return };
        // Pratinjau tema dibatalkan bila overlay ditutup tanpa memilih.
        if let Some(orig) = ov.orig {
            self.apply_cfg(orig);
        }
        self.inval();
    }

    /// Terapkan pratinjau untuk baris terpilih di pemilih tema. Tidak menulis berkas.
    fn theme_preview(&mut self) {
        let target = self.overlay.as_ref().and_then(|ov| {
            let base = ov.orig.as_ref()?;
            let &idx = ov.shown.get(ov.sel)?;
            match ov.all[idx].act {
                Act::Theme(i) => Some(settings::choice_cfg(base, i)),
                _ => None,
            }
        });
        if let Some(c) = target {
            self.apply_cfg(c);
        }
    }

    /// Berkas terbaru dan berkas .md/.txt di folder dokumen aktif.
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

    /// Dipanggil setelah buffer berubah: menyalakan, memperbarui, atau menutup menu slash.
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

    /// Tombol di overlay. Mengembalikan `Some` bila tombol ditangani.
    pub fn overlay_key(&mut self, vk: u32) -> Option<Next> {
        let kind = self.overlay.as_ref()?.kind;
        // Text keys for the query, such as Backspace, Ctrl+A and Ctrl+V.
        if kind != Kind::Slash && !matches!(vk, 0x1B | 0x26 | 0x28 | 0x0D | 0x09) {
            let ov = self.overlay.as_mut()?;
            let old = ov.query.clone();
            if crate::text_edit::key("notepad-query", &mut ov.query, vk as u16, 200) {
                if ov.query != old {
                    refilter(ov);
                    self.theme_preview();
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
            0x26 | 0x28 => {
                if let Some(ov) = self.overlay.as_mut() {
                    let n = ov.shown.len();
                    if n > 0 {
                        ov.sel = if vk == 0x26 { (ov.sel + n - 1) % n } else { (ov.sel + 1) % n };
                    }
                }
                self.theme_preview();
                self.inval();
                Some(Next::None)
            }
            0x0D | 0x09 => {
                let i = self.overlay.as_ref()?.sel;
                Some(self.overlay_pick(i))
            }
            // Menu slash ikut mengetik di editor; tombol lain diteruskan.
            _ if kind == Kind::Slash => None,
            // Overlay lain menahan tombol agar tidak mengetik di belakangnya.
            _ => Some(Next::None),
        }
    }

    /// Karakter diketik saat overlay terbuka. Mengembalikan true bila dipakai untuk kueri.
    pub fn overlay_chr(&mut self, s: &str) -> bool {
        match self.overlay.as_mut() {
            Some(ov) if ov.kind != Kind::Slash => {
                ov.query.push_str(s);
                refilter(ov);
                self.theme_preview();
                self.inval();
                true
            }
            _ => false,
        }
    }

    /// Klik atau Enter pada baris `i` (indeks ke `shown`). Overlay ditutup dulu.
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
                // Overlay sudah diambil, jadi pratinjau tidak dipulihkan; pilihan ditulis ke berkas.
                settings::commit_choice(self, i);
                Next::None
            }
        }
    }

    /// Ganti teks slash (dari kolom 0 sampai akhir baris `line`) dengan potongan Markdown.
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

    /// Gambar overlay. `anchor` = kotak garis caret (dipakai menu slash). `bounds` = area editor.
    pub fn overlay_paint(ov: &Overlay, cx: &mut Ctx, bounds: R, anchor: Option<R>, face: &str, base: i32, hover: Option<Hit>) {
        let dpi = cx.dpi;
        let th = cx.th;
        let f = cx.font(face, base, 400, false);
        let fh = cx.font(face, base - 1, 400, false);
        let gap = px(dpi, 6);
        let pad = px(dpi, 6);
        let row_h = px(dpi, 28);
        let slash = ov.kind == Kind::Slash;
        let theme = ov.kind == Kind::Theme;
        let input_h = if slash { 0 } else { px(dpi, 38) };
        let rows = ov.shown.len().min(MAX_ROWS).max(1);
        let h = input_h + rows as i32 * row_h + pad * 2;
        let w_want = if slash {
            px(dpi, 260)
        } else if theme {
            px(dpi, 660)
        } else {
            px(dpi, 480)
        };
        // Pemilih tema: daftar di kiri (`list_w`), pratinjau di kanan.
        let list_w = px(dpi, 230);
        let w = w_want.min(bounds.w() - gap * 2).max(px(dpi, 160));
        let (x, y) = match (slash, anchor) {
            (true, Some(a)) => {
                let mut y = a.b + gap;
                if y + h > bounds.b {
                    y = a.t - h - gap;
                }
                (a.l.clamp(bounds.l + gap, (bounds.r - gap - w).max(bounds.l + gap)), y)
            }
            _ => (bounds.l + (bounds.w() - w) / 2, bounds.t + px(dpi, 48)),
        };
        let panel = R::new(x, y, x + w, y + h);
        let split = panel.l + pad + list_w;
        cx.cv.round(panel, px(dpi, 10), th.find_bg);
        cx.cv.round_frame(panel, px(dpi, 10), th.line);
        cx.hit(panel, Hit::Ov(usize::MAX));

        if !slash {
            let ir = R::new(panel.l + pad, panel.t + pad, panel.r - pad, panel.t + pad + input_h - px(dpi, 6));
            let (txt, col) = if ov.query.is_empty() { (placeholder(ov.kind), th.muted) } else { (ov.query.as_str(), th.text) };
            cx.cv.text_box(f, ir, txt, col, LEFT_VC);
        }

        let top = panel.t + pad + input_h;
        if ov.shown.is_empty() {
            let r = R::new(panel.l + pad, top, panel.r - pad, top + row_h);
            cx.cv.text_box(f, r, "No matches", th.muted, LEFT_VC);
        }
        // `i` = indeks di `shown` (dipakai Hit dan sel); `row` = posisi baris di panel.
        let start = scroll_start(ov.sel);
        for (row, (i, &idx)) in ov.shown.iter().enumerate().skip(start).take(MAX_ROWS).enumerate() {
            let item = &ov.all[idx];
            let row_r = if theme { split - pad } else { panel.r - pad };
            let r = R::new(panel.l + pad, top + row as i32 * row_h, row_r, top + (row as i32 + 1) * row_h);
            let h_here = Hit::Ov(i);
            if i == ov.sel {
                cx.cv.round(r, px(dpi, 6), th.current);
            } else if hover == Some(h_here) {
                cx.cv.round(r, px(dpi, 6), th.hover);
            }
            let mut lab_l = r.l + px(dpi, 8);
            let mut hint_w = px(dpi, 108);
            if let Act::Theme(c) = &item.act {
                // Daftar tema: titik aksen saja; contoh lengkap ada di panel pratinjau.
                let (_, _, ac) = settings::choice_swatch(*c);
                let dot = px(dpi, 8);
                cx.cv.round(R::at(lab_l, r.t + (r.h() - dot) / 2, dot, dot), dot / 2, ac);
                lab_l += dot + px(dpi, 10);
                hint_w = px(dpi, 56);
            }
            let lab = R::new(lab_l, r.t, r.r - hint_w - px(dpi, 12), r.b);
            cx.cv.text_box(f, lab, &item.label, th.text, LEFT_VC);
            if !item.hint.is_empty() {
                let hr = R::new(r.r - hint_w - px(dpi, 8), r.t, r.r - px(dpi, 8), r.b);
                cx.cv.text_box(fh, hr, &item.hint, th.muted, RIGHT_VC);
            }
            cx.hit(r, h_here);
        }
        if theme {
            cx.cv.fill(R::new(split, top, split + 1, panel.b - pad), th.line);
            let pane = R::new(split + pad, top, panel.r - pad, panel.b - pad);
            let sel_c = ov.shown.get(ov.sel).and_then(|&idx| match &ov.all[idx].act {
                Act::Theme(c) => Some(*c),
                _ => None,
            });
            if let Some(c) = sel_c {
                theme_preview(cx, pane, c, face, base);
            }
        }
    }
}

/// Pratinjau tema di panel kanan: judul, paragraf, blok kode, tautan, dan kutipan.
/// Warnanya dari `choice_swatch` (latar, teks, aksen), jadi tampak seperti hasil di editor.
fn theme_preview(cx: &mut Ctx, pane: R, c: usize, face: &str, base: i32) {
    let dpi = cx.dpi;
    let line = cx.th.line;
    let (bg, fg, ac) = settings::choice_swatch(c);
    let body = cx.font(face, base, 400, false);
    let head = cx.font(face, base + 3, 700, false);
    let mono = cx.font("Consolas", base, 400, false);
    let lh = px(dpi, 22);

    cx.cv.round(pane, px(dpi, 8), bg);
    cx.cv.round_frame(pane, px(dpi, 8), line);
    let inner = pane.inset(px(dpi, 16), px(dpi, 14));

    let mut y = inner.t;
    cx.cv.text_box(head, R::new(inner.l, y, inner.r, y + lh + px(dpi, 6)), "Heading", ac, LEFT_VC);
    y += lh + px(dpi, 12);
    cx.cv.text_box(body, R::new(inner.l, y, inner.r, y + lh), "A paragraph of plain text.", fg, LEFT_VC);
    y += lh + px(dpi, 10);

    let code = R::new(inner.l, y, inner.r, y + lh * 2 + px(dpi, 12));
    cx.cv.round(code, px(dpi, 6), mix(bg, fg, 28));
    let cl = code.inset(px(dpi, 10), px(dpi, 6));
    let half = cl.h() / 2;
    cx.cv.text_box(mono, R::new(cl.l, cl.t, cl.r, cl.t + half), "let nilai = 42;", fg, LEFT_VC);
    cx.cv.text_box(mono, R::new(cl.l, cl.t + half, cl.r, cl.b), "print(nilai);", mix(fg, ac, 120), LEFT_VC);
    y = code.b + px(dpi, 10);

    cx.cv.text_box(body, R::new(inner.l, y, inner.r, y + lh), "A sample link", ac, LEFT_VC);
    y += lh + px(dpi, 8);
    cx.cv.fill(R::new(inner.l, y, inner.l + px(dpi, 3), y + lh), ac);
    cx.cv.text_box(body, R::new(inner.l + px(dpi, 12), y, inner.r, y + lh), "A quote", mix(fg, bg, 90), LEFT_VC);
}

fn file_label(p: &std::path::Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}
