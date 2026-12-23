//! Tata letak preview: blok Markdown menjadi daftar operasi gambar (teks dan persegi isi) dengan word-wrap.
//! Ukuran diukur dengan GDI. Hasil di-cache oleh App sampai teks, lebar, atau tema berubah.
#![allow(dead_code)]

use std::collections::HashMap;

use windows_sys::Win32::Graphics::Gdi::HFONT;

use crate::notepad::gfx::{mix, Canvas, Ctx, R};
use aether_text::md::{Callout, Cell, Block, Marker, Span, BOLD, CODE, ITALIC, LINK, STRIKE};

const W_NORMAL: i32 = 400;
const W_BOLD: i32 = 700;
/// Warna aksen callout: Note, Tip, Warning.
const CALL_NOTE: u32 = 0x4CA3FF;
const CALL_TIP: u32 = 0x4CC38A;
const CALL_WARN: u32 = 0xE5A23B;

/// Operasi gambar. Koordinat relatif ke kiri atas konten preview (sebelum digeser).
pub enum Op {
    Text {
        x: i32,
        y: i32,
        font: HFONT,
        color: u32,
        text: String,
    },
    Fill {
        r: R,
        color: u32,
    },
}

/// Hasil tata letak: operasi gambar, tinggi total konten, dan kotak checkbox (rect, indeks tugas).
pub struct Layout {
    pub ops: Vec<Op>,
    pub h: i32,
    pub boxes: Vec<(R, usize)>,
}

/// Cache lebar teks dengan kunci hash FNV-1a 64-bit dari (alamat HFONT, teks).
pub type Widths = HashMap<u64, i32>;

/// FNV-1a 64-bit atas alamat font lalu teks. Kunci `u64` lebih murah dari `String` per entri.
fn width_key(font: HFONT, text: &str) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h = OFFSET;
    for b in (font as usize as u64).to_le_bytes().iter().chain(text.as_bytes()) {
        h ^= *b as u64;
        h = h.wrapping_mul(PRIME);
    }
    h
}

/// Warna dan font preview, diturunkan dari tema dan `notepad.ini`. Ukuran font dalam pt.
pub struct Style<'a> {
    pub body: &'a str,
    pub code: &'a str,
    pub pt: i32,
    pub code_pt: i32,
    pub fg: u32,
    pub muted: u32,
    pub heading: u32,
    pub link: u32,
    pub code_fg: u32,
    pub code_bg: u32,
    pub quote: u32,
    pub rule: u32,
    pub accent: u32,
    /// Warna latar preview; dasar tint callout.
    pub bg: u32,
    /// Tambahan lebar chip kode di kiri dan kanan (piksel, sudah dikali DPI).
    pub chip: i32,
}

/// Token gaya tetap: kata atau deretan spasi.
struct Tok {
    text: String,
    flags: u8,
    font: HFONT,
    w: i32,
    space: bool,
}

/// Tata letak semua blok untuk area selebar `width` piksel.
pub fn layout(cx: &mut Ctx, blocks: &[Block], width: i32, st: &Style, widths: &mut Widths) -> Layout {
    let _raw = crate::lang::raw();
    let mut ops: Vec<Op> = Vec::new();
    let pad = cx.px(24);
    let x0 = pad;
    let max = (width - pad * 2).max(40);
    let mut y = pad;
    let body = font_of(cx, st, 0, 0);
    let lh = cx.cv.line_h(body);
    let mut boxes: Vec<(R, usize)> = Vec::new();
    let mut task_n = 0usize;
    for b in blocks {
        match b {
            Block::H { level, spans } => {
                y += cx.px(6);
                let hf = font_of(cx, st, BOLD, *level);
                let hh = cx.cv.line_h(hf);
                let toks = tokens(cx, st, spans, *level, widths);
                y = wrap(&mut ops, st, toks, x0, y, max, hh, st.heading);
                y += cx.px(4);
            }
            Block::P(spans) => {
                let toks = tokens(cx, st, spans, 0, widths);
                y = wrap(&mut ops, st, toks, x0, y, max, lh, st.fg);
            }
            Block::Li { depth, marker, spans } => {
                let ix = x0 + cx.px(22) * i32::from(*depth);
                let (mtext, mfont, mcolor) = marker_of(cx, st, *marker);
                if matches!(marker, Marker::Task(_)) {
                    // Kotak tugas bisa diklik: rect penanda dicatat dengan indeks tugas dalam dokumen.
                    boxes.push((R::new(ix, y, ix + cx.px(20), y + lh), task_n));
                    task_n += 1;
                }
                ops.push(Op::Text { x: ix, y, font: mfont, color: mcolor, text: mtext });
                let tx = ix + cx.px(24);
                let tc = if matches!(marker, Marker::Task(true)) { st.muted } else { st.fg };
                let toks = tokens(cx, st, spans, 0, widths);
                y = wrap(&mut ops, st, toks, tx, y, (x0 + max - tx).max(40), lh, tc);
                y += cx.px(4);
            }
            Block::Quote(spans) => {
                let top = y;
                let qx = x0 + cx.px(16);
                let toks = tokens(cx, st, spans, 0, widths);
                y = wrap(&mut ops, st, toks, qx, y, (x0 + max - qx).max(40), lh, st.muted);
                ops.push(Op::Fill {
                    r: R::new(x0, top, x0 + cx.px(3), y.max(top + lh)),
                    color: st.quote,
                });
                y += cx.px(2);
            }
            Block::Callout { kind, spans } => {
                let (label, col) = match kind {
                    Callout::Note => ("Note", CALL_NOTE),
                    Callout::Tip => ("Tip", CALL_TIP),
                    Callout::Warning => ("Warning", CALL_WARN),
                };
                let top = y;
                let bg_idx = ops.len();
                let qx = x0 + cx.px(16);
                let bf = font_of(cx, st, BOLD, 0);
                let blh = cx.cv.line_h(bf);
                ops.push(Op::Text { x: qx, y: y + cx.px(8), font: bf, color: col, text: label.to_string() });
                let toks = tokens(cx, st, spans, 0, widths);
                let end = wrap(&mut ops, st, toks, qx, y + cx.px(8) + blh, (x0 + max - qx - cx.px(12)).max(40), lh, st.fg);
                let h = end - top + cx.px(8);
                // Latar tint di belakang teks, bilah aksen di tepi kiri.
                ops.insert(bg_idx, Op::Fill { r: R::new(x0, top, x0 + max, top + h), color: mix(st.bg, col, 10) });
                ops.push(Op::Fill { r: R::new(x0, top, x0 + cx.px(3), top + h), color: col });
                y = top + h + cx.px(8);
            }
            Block::Code { lang, lines } => {
                let cf = font_of(cx, st, CODE, 0);
                let clh = cx.cv.line_h(cf);
                let inner = cx.px(10);
                if !lang.is_empty() {
                    // Lencana bahasa di atas blok, rata kanan, ukuran font satu tingkat lebih kecil.
                    let lf = cx.font(st.body, (st.pt - 1).max(6), W_NORMAL, false);
                    let llh = cx.cv.line_h(lf);
                    let lw = cx.cv.width(lf, lang);
                    ops.push(Op::Text { x: x0 + max - lw - inner / 2, y, font: lf, color: st.muted, text: lang.clone() });
                    y += llh;
                }
                let h = lines.len().max(1) as i32 * clh + inner * 2;
                ops.push(Op::Fill { r: R::new(x0, y, x0 + max, y + h), color: st.code_bg });
                let mut ly = y + inner;
                for l in lines {
                    if !l.is_empty() {
                        let text = l.replace('\t', "    ");
                        ops.push(Op::Text { x: x0 + inner, y: ly, font: cf, color: st.code_fg, text });
                    }
                    ly += clh;
                }
                y += h + cx.px(4);
            }
            Block::Table { head, rows } => {
                let cpad = cx.px(8);
                let all: Vec<(bool, &Vec<Cell>)> =
                    std::iter::once((true, head)).chain(rows.iter().map(|r| (false, r))).collect();
                let ncol = all.iter().map(|(_, r)| r.len()).max().unwrap_or(1).max(1);
                // Lebar kolom: sel terlebar (ditambah padding), lalu diperkecil proporsional bila melebihi `max`.
                let mut cw = vec![cpad * 2; ncol];
                for (is_head, row) in &all {
                    for (c, cell) in row.iter().enumerate() {
                        let toks = cell_tokens(cx, st, cell, *is_head, widths);
                        let w: i32 = toks.iter().map(|t| t.w).sum();
                        cw[c] = cw[c].max(w + cpad * 2);
                    }
                }
                let total: i32 = cw.iter().sum();
                if total > max {
                    for w in cw.iter_mut() {
                        *w = (*w * max / total).max(cpad * 3);
                    }
                }
                let table_w: i32 = cw.iter().sum::<i32>().min(max);
                let mut offs = vec![0i32; ncol];
                for c in 1..ncol {
                    offs[c] = offs[c - 1] + cw[c - 1];
                }
                let top = y;
                let mut ry = y;
                let empty: Cell = Vec::new();
                for (is_head, row) in &all {
                    let mut row_ops: Vec<Op> = Vec::new();
                    let mut rh = lh;
                    for c in 0..ncol {
                        let cell = row.get(c).unwrap_or(&empty);
                        let toks = cell_tokens(cx, st, cell, *is_head, widths);
                        let x = x0 + offs[c] + cpad;
                        let iw = (cw[c] - cpad * 2).max(20);
                        let end = wrap(&mut row_ops, st, toks, x, ry + cpad, iw, lh, st.fg);
                        rh = rh.max(end - ry - cpad);
                    }
                    let h = rh + cpad * 2;
                    if *is_head {
                        row_ops.insert(0, Op::Fill { r: R::new(x0, ry, x0 + table_w, ry + h), color: st.code_bg });
                    }
                    ops.extend(row_ops);
                    ry += h;
                    ops.push(Op::Fill { r: R::new(x0, ry - 1, x0 + table_w, ry), color: st.rule });
                }
                // Garis vertikal antarkolom dan garis atas tabel.
                for c in 1..ncol {
                    let gx = x0 + offs[c];
                    ops.push(Op::Fill { r: R::new(gx, top, gx + 1, ry), color: st.rule });
                }
                ops.push(Op::Fill { r: R::new(x0, top, x0 + table_w, top + 1), color: st.rule });
                y = ry + cx.px(8);
            }
            Block::Rule => {
                let ly = y + cx.px(8);
                ops.push(Op::Fill { r: R::new(x0, ly, x0 + max, ly + 1), color: st.rule });
                y = ly + cx.px(9);
            }
            Block::Gap => y += cx.px(12),
        }
    }
    Layout { ops, h: y + pad, boxes }
}

/// Token satu sel tabel. Bila `bold`, semua span dibuat tebal (baris judul).
fn cell_tokens(cx: &mut Ctx, st: &Style, cell: &Cell, bold: bool, widths: &mut Widths) -> Vec<Tok> {
    let spans: Vec<Span> = cell
        .iter()
        .map(|s| Span { text: s.text.clone(), flags: if bold { s.flags | BOLD } else { s.flags } })
        .collect();
    tokens(cx, st, &spans, 0, widths)
}

/// Font untuk gaya `flags` pada judul level `lvl` (0 = paragraf). Font di-cache oleh `Fonts`.
fn font_of(cx: &mut Ctx, st: &Style, flags: u8, lvl: u8) -> HFONT {
    let italic = flags & ITALIC != 0;
    if flags & CODE != 0 {
        return cx.font(st.code, st.code_pt, W_NORMAL, italic);
    }
    let scale = match lvl {
        1 => 2.0,
        2 => 1.5,
        3 => 1.25,
        _ => 1.0,
    };
    let pt = (st.pt as f32 * scale).round() as i32;
    let bold = flags & BOLD != 0 || lvl > 0;
    cx.font(st.body, pt, if bold { W_BOLD } else { W_NORMAL }, italic)
}

/// Teks, font, dan warna penanda item (bullet, nomor, kotak tugas).
fn marker_of(cx: &mut Ctx, st: &Style, m: Marker) -> (String, HFONT, u32) {
    let body = font_of(cx, st, 0, 0);
    match m {
        Marker::Bullet => ("•".to_string(), body, st.muted),
        Marker::Num(n) => (format!("{n}."), body, st.muted),
        Marker::Task(done) => {
            let sym = cx.font("Segoe UI Symbol", st.pt, W_NORMAL, false);
            let (mark, color) = if done { ("☑", st.accent) } else { ("☐", st.muted) };
            (mark.to_string(), sym, color)
        }
    }
}

/// Pecah span menjadi token kata dan spasi yang sudah diukur.
fn tokens(cx: &mut Ctx, st: &Style, spans: &[Span], lvl: u8, widths: &mut Widths) -> Vec<Tok> {
    let mut out = Vec::new();
    for sp in spans {
        let font = font_of(cx, st, sp.flags, lvl);
        let text = sp.text.replace('\t', "    ");
        let mut buf = String::new();
        let mut is_space = false;
        for c in text.chars() {
            let s = c == ' ';
            if !buf.is_empty() && s != is_space {
                let word = std::mem::take(&mut buf);
                out.push(tok(&cx.cv, widths, font, sp.flags, word, is_space));
            }
            is_space = s;
            buf.push(c);
        }
        if !buf.is_empty() {
            out.push(tok(&cx.cv, widths, font, sp.flags, buf, is_space));
        }
    }
    out
}

/// Token dengan lebar dari cache, atau diukur sekali lalu disimpan.
fn tok(cv: &Canvas, widths: &mut Widths, font: HFONT, flags: u8, text: String, space: bool) -> Tok {
    let key = width_key(font, &text);
    let w = match widths.get(&key) {
        Some(&w) => w,
        None => {
            let w = cv.width(font, &text);
            widths.insert(key, w);
            w
        }
    };
    Tok {
        text,
        flags,
        font,
        w,
        space,
    }
}

/// Susun token menjadi baris berlebar `max` mulai di (x0, y), lalu tulis operasinya. Mengembalikan y berikutnya.
fn wrap(
    ops: &mut Vec<Op>,
    st: &Style,
    toks: Vec<Tok>,
    x0: i32,
    y: i32,
    max: i32,
    lh: i32,
    base: u32,
) -> i32 {
    let mut lines: Vec<Vec<Tok>> = Vec::new();
    let mut cur: Vec<Tok> = Vec::new();
    let mut w = 0;
    for t in toks {
        if t.space {
            if !cur.is_empty() {
                w += t.w;
                cur.push(t);
            }
            continue;
        }
        // Awal deretan kode menambah padding chip di kedua sisi (lihat `emit`).
        let pad = if t.flags & CODE != 0 && cur.last().is_none_or(|p| p.flags & CODE == 0) { st.chip * 2 } else { 0 };
        if !cur.is_empty() && w + t.w + pad > max {
            trim_tail(&mut cur);
            lines.push(std::mem::take(&mut cur));
            w = 0;
        }
        w += t.w + pad;
        cur.push(t);
    }
    trim_tail(&mut cur);
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        return y + lh;
    }
    let mut y = y;
    for line in &lines {
        emit(ops, st, line, x0, y, lh, base);
        y += lh;
    }
    y
}

/// Buang spasi di ujung baris.
fn trim_tail(line: &mut Vec<Tok>) {
    while line.last().is_some_and(|t| t.space) {
        line.pop();
    }
}

/// Tulis satu baris. Token berurutan dengan gaya dan font sama digabung menjadi satu operasi teks.
fn emit(ops: &mut Vec<Op>, st: &Style, line: &[Tok], x0: i32, y: i32, lh: i32, base: u32) {
    let mut x = x0;
    let mut i = 0;
    while i < line.len() {
        let (flags, font) = (line[i].flags, line[i].font);
        let mut text = String::new();
        let mut w = 0;
        let mut j = i;
        while j < line.len() && line[j].flags == flags && line[j].font == font {
            text.push_str(&line[j].text);
            w += line[j].w;
            j += 1;
        }
        let color = if flags & LINK != 0 {
            st.link
        } else if flags & CODE != 0 {
            st.code_fg
        } else {
            base
        };
        // Chip kode diberi ruang sendiri agar latarnya tidak menutupi teks di sebelahnya.
        let c = if flags & CODE != 0 { st.chip } else { 0 };
        if c > 0 {
            ops.push(Op::Fill {
                r: R::new(x, y + 2, x + w + c * 2, y + lh - 2),
                color: st.code_bg,
            });
            x += c;
        }
        ops.push(Op::Text {
            x,
            y,
            font,
            color,
            text,
        });
        if flags & STRIKE != 0 {
            // Garis coret di tengah tinggi baris, sewarna teks.
            let my = y + lh / 2;
            ops.push(Op::Fill {
                r: R::new(x, my, x + w, my + 1),
                color,
            });
        }
        x += w + c;
        i = j;
    }
}
