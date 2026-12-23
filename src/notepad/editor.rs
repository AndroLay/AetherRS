//! Editor teks: pengukuran kolom (tab stop 4 spasi), penggambaran baris, nomor baris,
//! hit-test, dan scroll agar karet terlihat. Baris panjang bisa dibungkus (soft wrap) atau
//! digeser horizontal sampai batas `scroll_limit`; setelah batas itu dipatahkan seperti baris baru.
//! Satu baris logis bisa tampil sebagai beberapa baris visual (`Seg`). Koordinat x sebuah
//! segmen dihitung dari awal baris logis, jadi tab stop tetap absolut.
#![allow(dead_code)]

use windows_sys::Win32::Graphics::Gdi::HFONT;

use aether_text::buffer::Pos;
use crate::notepad::config::Config;
use crate::notepad::doc::Doc;
use aether_text::find::Find;
use crate::notepad::gfx::{Canvas, Ctx, R};
use crate::notepad::theme::Theme;

/// Pengaturan tampilan editor yang dibaca dari notepad.ini ([editor]).
#[derive(Clone, Copy, PartialEq)]
pub struct Layout {
    /// true = patahkan baris panjang (soft wrap). false = geser horizontal sampai `limit`.
    pub wrap: bool,
    /// Tampilkan gutter nomor baris.
    pub numbers: bool,
    /// Batas lebar baris (kolom) untuk mode geser. Lewat dari ini, teks dipatahkan.
    pub limit: i32,
}

impl Layout {
    pub fn from_cfg(c: &Config) -> Layout {
        Layout { wrap: c.wrap, numbers: c.line_numbers, limit: c.scroll_limit }
    }
}

/// Metrik font editor. Dihitung ulang setiap paint dari font (sudah memperhitungkan DPI dan zoom).
#[derive(Clone, Copy)]
pub struct Metrics {
    pub font: HFONT,
    /// Tinggi satu baris.
    pub lh: i32,
    /// Lebar spasi. Dipakai untuk menggambar newline di seleksi.
    pub sp: i32,
    /// Lebar tab stop (4 spasi).
    pub tab: i32,
    /// Padding teks (piksel, sudah dikali DPI).
    pub pad: i32,
    pub lay: Layout,
    /// Color headings and `code`.
    pub markdown: bool,
}

/// Hitung metrik untuk `font`. `pad` sudah dalam piksel.
pub fn metrics(cv: &Canvas, font: HFONT, pad: i32, lay: Layout) -> Metrics {
    let lh = cv.line_h(font).max(1);
    let sp = cv.width(font, " ").max(1);
    Metrics { font, lh, sp, tab: sp * 4, pad, lay, markdown: true }
}

/// Potong `col` ke batas karakter UTF-8 terdekat di bawahnya, dan batasi ke panjang baris.
pub fn snap(line: &str, col: usize) -> usize {
    let mut c = col.min(line.len());
    while c > 0 && !line.is_char_boundary(c) {
        c -= 1;
    }
    c
}

/// Posisi x setelah karakter `c` yang dimulai di `x`. Tab maju ke tab stop berikutnya.
fn adv(cv: &Canvas, m: &Metrics, x: i32, c: char) -> i32 {
    if c == '\t' {
        (x / m.tab + 1) * m.tab
    } else {
        let mut b = [0u8; 4];
        x + cv.width(m.font, c.encode_utf8(&mut b))
    }
}

/// Posisi x mutlak (dari awal baris logis) untuk kolom byte `col`.
pub fn col_x(cv: &Canvas, m: &Metrics, line: &str, col: usize) -> i32 {
    let end = snap(line, col);
    let mut x = 0;
    for c in line[..end].chars() {
        x = adv(cv, m, x, c);
    }
    x
}

/// Kolom byte terdekat untuk posisi x mutlak. Di kanan baris, hasilnya ujung baris.
pub fn col_at(cv: &Canvas, m: &Metrics, line: &str, x: i32) -> usize {
    let mut cur = 0;
    for (i, c) in line.char_indices() {
        let nx = adv(cv, m, cur, c);
        if x < (cur + nx) / 2 {
            return i;
        }
        cur = nx;
    }
    line.len()
}

/// Satu baris visual: byte [s, e) dari baris logis, posisi x mutlak awal, dan status backtick di awal.
#[derive(Clone, Copy)]
pub struct Seg {
    pub s: usize,
    pub e: usize,
    pub x: i32,
    pub code: bool,
}

/// Pecah baris logis menjadi segmen selebar tak lebih dari `maxw` piksel (dipatahkan per karakter).
/// Baris kosong menghasilkan satu segmen kosong.
fn segs(cv: &Canvas, m: &Metrics, line: &str, maxw: i32) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut cur = Seg { s: 0, e: 0, x: 0, code: false };
    let mut x = 0;
    let mut code = false;
    for (i, c) in line.char_indices() {
        let nx = adv(cv, m, x, c);
        if i > cur.s && nx - cur.x > maxw {
            cur.e = i;
            out.push(cur);
            cur = Seg { s: i, e: i, x, code };
        }
        if c == '`' {
            code = !code;
        }
        x = nx;
    }
    cur.e = line.len();
    out.push(cur);
    out
}

/// Indeks segmen yang memuat kolom `col`. Batas dua segmen dimiliki segmen berikutnya.
fn seg_of(v: &[Seg], col: usize) -> usize {
    v.iter().rposition(|s| s.s <= col).unwrap_or(0)
}

/// Lebar gutter nomor baris (piksel), sudah termasuk spasi ke teks. 0 bila nomor baris mati.
pub fn gutter(m: &Metrics, nlines: usize) -> i32 {
    if !m.lay.numbers {
        return 0;
    }
    let digits = nlines.max(1).to_string().len().max(3) as i32;
    (digits + 2) * m.sp
}

/// Geser horizontal efektif. Mode wrap tidak pernah digeser.
fn xs(m: &Metrics, doc: &Doc) -> i32 {
    if m.lay.wrap {
        0
    } else {
        doc.xscroll
    }
}

/// x layar untuk posisi mutlak 0 pada segmen pertama. Segmen lain digeser dengan `Seg::x`.
fn text_x0(r: R, m: &Metrics, doc: &Doc) -> i32 {
    r.l + m.pad + gutter(m, doc.buf.lines.len()) - xs(m, doc)
}

/// Lebar maksimum satu segmen (piksel): lebar area teks untuk wrap, atau `limit` kolom untuk geser.
fn max_w(r: R, m: &Metrics, nlines: usize) -> i32 {
    if m.lay.wrap {
        (r.w() - 2 * m.pad - gutter(m, nlines)).max(m.sp * 8)
    } else {
        (m.sp * m.lay.limit).max(m.sp)
    }
}

/// Jumlah baris visual yang muat di `r`.
fn view_rows(r: R, m: &Metrics) -> i64 {
    ((r.h() - 2 * m.pad) / m.lh).max(1) as i64
}

/// Kunjungi baris visual berurutan mulai dari `doc.top`/`doc.top_seg`, paling banyak `rows` baris.
/// `f(row, li, si, segs)` mengembalikan false untuk berhenti.
fn visit(cv: &Canvas, doc: &Doc, m: &Metrics, maxw: i32, rows: i64, mut f: impl FnMut(i64, usize, usize, &[Seg]) -> bool) {
    let n = doc.buf.lines.len();
    let mut row = 0i64;
    let mut li = doc.top;
    let mut si0 = doc.top_seg;
    while li < n && row < rows {
        let v = segs(cv, m, &doc.buf.lines[li], maxw);
        for si in si0.min(v.len())..v.len() {
            if row >= rows || !f(row, li, si, &v) {
                return;
            }
            row += 1;
        }
        li += 1;
        si0 = 0;
    }
}

/// Gambar rentang [lo, hi) baris logis pada segmen `sg`. `nl` = rentang berlanjut ke newline
/// (menambah lebar spasi di segmen terakhir baris).
fn span(cv: &Canvas, m: &Metrics, line: &str, sg: &Seg, last: bool, ox: i32, y: i32, lo: usize, hi: usize, nl: bool, c: u32) {
    if hi < sg.s || lo > sg.e {
        return;
    }
    let s = lo.max(sg.s);
    let e = hi.min(sg.e);
    let sx = col_x(cv, m, line, s);
    let mut ex = col_x(cv, m, line, e);
    if nl && last {
        ex += m.sp;
    }
    if ex > sx {
        cv.fill(R::new(ox + sx, y, ox + ex, y + m.lh), c);
    }
}

/// Gambar satu segmen `sg` dari baris logis `line` mulai di (ox + sg.x, y). Warna: judul memakai
/// `heading`, kode di antara backtick memakai `code`, sisanya `editor_fg`. Tab lompat ke tab stop.
fn draw_line(cv: &Canvas, m: &Metrics, th: &Theme, ox: i32, y: i32, line: &str, sg: &Seg) {
    let heading = m.markdown && line.starts_with('#');
    let base = if heading { th.heading } else { th.editor_fg };
    let text = &line[sg.s..sg.e];
    let mut x = sg.x;
    let mut rx = sg.x;
    let mut run = 0usize;
    let mut col = base;
    let mut code = sg.code;
    for (i, c) in text.char_indices() {
        let want = if heading {
            th.heading
        } else if m.markdown && c == '`' {
            code = !code;
            th.code
        } else if m.markdown && code {
            th.code
        } else {
            th.editor_fg
        };
        if c == '\t' || want != col {
            if i > run {
                cv.text(m.font, ox + rx, y, &text[run..i], col);
            }
            run = i;
            rx = x;
            col = want;
        }
        if c == '\t' {
            x = (x / m.tab + 1) * m.tab;
            run = i + 1;
            rx = x;
        } else {
            x = adv(cv, m, x, c);
        }
    }
    if text.len() > run {
        cv.text(m.font, ox + rx, y, &text[run..], col);
    }
}

/// Gambar editor di `r`. `caret` = karet sedang tampil (kedipan). `follow` = geser scroll agar karet terlihat.
/// Pemanggil harus sudah menjalankan `find.refresh` agar kecocokan sesuai isi buffer.
pub fn paint(cx: &mut Ctx, doc: &mut Doc, find: &Find, r: R, m: &Metrics, caret: bool, follow: bool) {
    let _raw = crate::lang::raw();
    let th = cx.th;
    let cv = &cx.cv;
    cv.fill(r, th.editor_bg);
    if follow {
        ensure_visible(cv, doc, m, r);
    }
    let doc: &Doc = doc;
    let buf = &doc.buf;
    let nl = buf.lines.len();
    let gw = gutter(m, nl);
    let x0 = text_x0(r, m, doc);
    let maxw = max_w(r, m, nl);
    let sel = buf.sel();
    let mut nums: Vec<(i32, usize)> = Vec::new();
    cv.clip(r);
    visit(cv, doc, m, maxw, view_rows(r, m) + 1, |row, li, si, v| {
        let y = r.t + m.pad + row as i32 * m.lh;
        if y >= r.b {
            return false;
        }
        let sg = v[si];
        let last = si + 1 == v.len();
        let line = buf.lines[li].as_str();
        let ox = x0 - sg.x;
        if li == buf.cur.line {
            cv.fill(R::new(r.l, y, r.r, y + m.lh), th.current);
        }
        if let Some((a, b)) = sel {
            if li >= a.line && li <= b.line {
                let lo = if li == a.line { a.col } else { 0 };
                let hi = if li == b.line { b.col } else { line.len() };
                span(cv, m, line, &sg, last, ox, y, lo, hi, li != b.line, th.sel);
            }
        }
        if find.open {
            for (k, (s, e)) in find.matches.iter().enumerate() {
                if s.line != li {
                    continue;
                }
                let hi = if e.line == li { e.col } else { line.len() };
                let c = if k == find.cur { th.hit_cur } else { th.hit };
                span(cv, m, line, &sg, last, ox, y, s.col, hi, e.line != li, c);
            }
        }
        draw_line(cv, m, th, ox, y, line, &sg);
        if si == 0 {
            nums.push((y, li));
        }
        if caret && li == buf.cur.line && seg_of(v, buf.cur.col) == si {
            let cxp = ox + col_x(cv, m, line, buf.cur.col);
            cv.fill(R::at(cxp, y, 2, m.lh), th.accent);
        }
        true
    });
    cv.unclip();
    if gw > 0 {
        // Gutter digambar terakhir agar teks yang digeser ke kiri tidak tampil di bawah nomor.
        let gr = r.l + m.pad + gw;
        cv.fill(R::new(r.l, r.t, gr, r.b), th.editor_bg);
        for (y, li) in nums {
            let s = (li + 1).to_string();
            let w = cv.width(m.font, &s);
            cv.text(m.font, gr - m.sp - w, y, &s, th.muted);
        }
    }
}

/// Geser `top`/`top_seg` dan `xscroll` agar karet berada di dalam area `r`.
pub fn ensure_visible(cv: &Canvas, doc: &mut Doc, m: &Metrics, r: R) {
    let nl = doc.buf.lines.len().max(1);
    let maxw = max_w(r, m, nl);
    let rows = view_rows(r, m);
    let cl = doc.buf.cur.line.min(nl - 1);
    if doc.top >= nl {
        doc.top = nl - 1;
        doc.top_seg = 0;
    }
    // Posisi karet: segmen `k` pada baris `cl`, x relatif ke segmen, dan apakah sudah terlihat.
    let (k, cxp, found) = {
        let d = &*doc;
        let line = d.buf.lines.get(cl).map(String::as_str).unwrap_or("");
        let v = segs(cv, m, line, maxw);
        let k = seg_of(&v, d.buf.cur.col);
        let cxp = col_x(cv, m, line, d.buf.cur.col) - v[k].x;
        let mut found = false;
        visit(cv, d, m, maxw, rows, |_, li, si, _| {
            if li == cl && si == k {
                found = true;
                false
            } else {
                true
            }
        });
        (k, cxp, found)
    };
    if (cl, k) < (doc.top, doc.top_seg) {
        doc.top = cl;
        doc.top_seg = k;
    } else if !found {
        // Karet di bawah area: mundur rows-1 baris visual dari karet agar karet berada di baris terakhir.
        let (mut li, mut si) = (cl, k);
        let mut back = rows - 1;
        while back > 0 {
            if si > 0 {
                si -= 1;
            } else if li > 0 {
                li -= 1;
                si = segs(cv, m, &doc.buf.lines[li], maxw).len() - 1;
            } else {
                break;
            }
            back -= 1;
        }
        doc.top = li;
        doc.top_seg = si;
    }
    if m.lay.wrap {
        doc.xscroll = 0;
    } else {
        let vis = (r.w() - 2 * m.pad - gutter(m, nl)).max(1);
        if cxp < doc.xscroll {
            doc.xscroll = cxp;
        } else if cxp > doc.xscroll + vis - 8 {
            doc.xscroll = cxp - vis + 8;
        }
        doc.xscroll = doc.xscroll.max(0);
    }
}

/// Posisi layar (x, y) karet untuk (li, col). None bila baris itu tidak terlihat.
/// Dipakai untuk karet, pill format, dan jangkar palet.
pub fn caret_pos(cv: &Canvas, doc: &Doc, m: &Metrics, r: R, li: usize, col: usize) -> Option<(i32, i32)> {
    if li >= doc.buf.lines.len() {
        return None;
    }
    let maxw = max_w(r, m, doc.buf.lines.len());
    let line = doc.buf.lines[li].as_str();
    let x0 = text_x0(r, m, doc);
    let mut out = None;
    visit(cv, doc, m, maxw, view_rows(r, m), |row, l, si, v| {
        if l == li && si == seg_of(v, col) {
            let x = x0 - v[si].x + col_x(cv, m, line, col);
            out = Some((x, r.t + m.pad + row as i32 * m.lh));
            return false;
        }
        true
    });
    out
}

/// Posisi buffer di bawah titik klien (x, y). Dipakai untuk klik dan seret.
pub fn pos_at(cv: &Canvas, doc: &Doc, m: &Metrics, r: R, x: i32, y: i32) -> Pos {
    let maxw = max_w(r, m, doc.buf.lines.len());
    let row = (y - (r.t + m.pad)).div_euclid(m.lh).max(0) as i64;
    let mut hit: Option<(usize, Seg)> = None;
    let mut last: Option<(usize, Seg)> = None;
    visit(cv, doc, m, maxw, row + 1, |rw, li, si, v| {
        last = Some((li, v[si]));
        if rw == row {
            hit = Some((li, v[si]));
            return false;
        }
        true
    });
    let Some((li, sg)) = hit.or(last) else {
        return Pos::new(0, 0);
    };
    let line = doc.buf.lines[li].as_str();
    let ax = x - (text_x0(r, m, doc) - sg.x);
    let col = col_at(cv, m, line, ax).clamp(sg.s, sg.e);
    Pos::new(li, col)
}
