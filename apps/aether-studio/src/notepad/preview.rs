//! Preview layout: turns Markdown blocks into a list of drawing operations (text and filled rectangles) with word
//! wrap. Sizes are measured with GDI. App keeps the result until text, width or theme changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows::Win32::Graphics::Gdi::HFONT;

use crate::notepad::gfx::{mix, Canvas, Ctx, R};
use crate::notepad::{codecolor, pics};
use aether_text::md::{Callout, Cell, Block, Marker, Span, BOLD, CODE, ITALIC, LINK, STRIKE};

const W_NORMAL: i32 = 400;
const W_BOLD: i32 = 700;
/// Accent colors of callouts: Note, Tip, Warning.
const CALL_NOTE: u32 = 0x4CA3FF;
const CALL_TIP: u32 = 0x4CC38A;
const CALL_WARN: u32 = 0xE5A23B;

/// A drawing operation. Coordinates count from the top left of the preview's content (before scrolling).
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
    /// A picture file of this PC.
    Img {
        r: R,
        file: Rc<PathBuf>,
    },
}

/// The layout: drawing operations, total height, and checkboxes (rectangle, task index).
pub struct Layout {
    pub ops: Vec<Op>,
    pub h: i32,
    pub boxes: Vec<(R, usize)>,
    /// Where each heading begins.
    pub heads: Vec<i32>,
}

/// Cached text widths; the key is a 64-bit FNV-1a hash of (HFONT address, text).
pub type Widths = HashMap<u64, i32>;

/// 64-bit FNV-1a over the font's address and the text. A `u64` key is cheaper than a `String` per entry.
fn width_key(font: HFONT, text: &str) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h = OFFSET;
    for b in (font.0 as usize as u64).to_le_bytes().iter().chain(text.as_bytes()) {
        h ^= *b as u64;
        h = h.wrapping_mul(PRIME);
    }
    h
}

/// Colors and fonts of the preview, from the theme and `notepad.ini`. Font sizes in pt.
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
    /// The preview's background color; the base of the callout tint.
    pub bg: u32,
    /// Extra width of a code chip on the left and right (pixels, DPI included).
    pub chip: i32,
    pub dark: bool,
    /// Folder of the note, for the pictures in it.
    pub dir: Option<&'a Path>,
}

/// A token in one style: a word or a run of spaces.
struct Tok {
    text: String,
    flags: u8,
    font: HFONT,
    w: i32,
    space: bool,
}

/// Lays out every block for an area `width` pixels wide.
pub fn layout(cx: &mut Ctx, blocks: &[Block], width: i32, st: &Style, widths: &mut Widths) -> Layout {
    // Our own words, before everything counts as the user's.
    let (far_away, missing) = (crate::lang::tr("Picture on the internet, not loaded"), crate::lang::tr("Picture not found"));
    let _raw = crate::lang::raw();
    let mut ops: Vec<Op> = Vec::new();
    let pad = cx.px(24);
    let x0 = pad;
    let max = (width - pad * 2).max(40);
    let mut y = pad;
    let body = font_of(cx, st, 0, 0);
    let lh = cx.cv.line_h(body);
    let mut boxes: Vec<(R, usize)> = Vec::new();
    let mut heads = Vec::new();
    let mut task_n = 0usize;
    for b in blocks {
        match b {
            Block::H { level, spans } => {
                heads.push(y);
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
                    // Task boxes can be clicked: the rectangle of the marker is kept with the task's index in the
                    // document.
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
                // Tint behind the text, accent bar at the left edge.
                ops.insert(bg_idx, Op::Fill { r: R::new(x0, top, x0 + max, top + h), color: mix(st.bg, col, 10) });
                ops.push(Op::Fill { r: R::new(x0, top, x0 + cx.px(3), top + h), color: col });
                y = top + h + cx.px(8);
            }
            Block::Code { lang, lines } => {
                let cf = font_of(cx, st, CODE, 0);
                let clh = cx.cv.line_h(cf);
                let inner = cx.px(10);
                if !lang.is_empty() {
                    // The language above the block, aligned right, one font size smaller.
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
                        let mut x = x0 + inner;
                        for (k, s) in codecolor::split(&text, lang) {
                            ops.push(Op::Text { x, y: ly, font: cf, color: code_color(k, st), text: s.to_string() });
                            x += cx.cv.width(cf, s);
                        }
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
                // Measure natural width of each column (widest unwrapped cell + padding), then fit strictly
                // within `max` while protecting short columns and letting long cells wrap cleanly downward.
                let mut natural = vec![cpad * 2 + cx.px(24); ncol];
                for (is_head, row) in &all {
                    for (c, cell) in row.iter().enumerate() {
                        let toks = cell_tokens(cx, st, cell, *is_head, widths);
                        let w: i32 = toks.iter().map(|t| t.w).sum();
                        natural[c] = natural[c].max(w + cpad * 2);
                    }
                }
                let min_col = (cpad * 2 + cx.px(36)).min((max / ncol as i32).max(cpad * 2 + 8));
                let cw = fit_table_cols(&natural, max, min_col);
                let table_w: i32 = cw.iter().sum::<i32>().min(max);
                let mut offs = vec![0i32; ncol];
                for c in 1..ncol {
                    offs[c] = offs[c - 1] + cw[c - 1];
                }
                let top = y;
                let mut ry = y;
                let empty: Cell = Vec::new();
                for (row_idx, (is_head, row)) in all.iter().enumerate() {
                    let mut row_ops: Vec<Op> = Vec::new();
                    let mut rh = lh;
                    for c in 0..ncol {
                        let cell = row.get(c).unwrap_or(&empty);
                        let raw_toks = cell_tokens(cx, st, cell, *is_head, widths);
                        let x = x0 + offs[c] + cpad;
                        let iw = (cw[c] - cpad * 2).max(16);
                        let toks = split_overwide_tokens(&cx.cv, widths, st.chip, raw_toks, iw);
                        let end = wrap(&mut row_ops, st, toks, x, ry + cpad, iw, lh, st.fg);
                        rh = rh.max(end - ry - cpad);
                    }
                    let h = rh + cpad * 2;
                    if *is_head {
                        row_ops.insert(0, Op::Fill { r: R::new(x0, ry, x0 + table_w, ry + h), color: st.code_bg });
                    } else if row_idx % 2 == 0 {
                        // Subtle alternating tint helps track wide multi-line rows vertically.
                        row_ops.insert(0, Op::Fill { r: R::new(x0, ry, x0 + table_w, ry + h), color: blend_rgb(st.bg, st.code_bg, 45) });
                    }
                    ops.extend(row_ops);
                    ry += h;
                    ops.push(Op::Fill { r: R::new(x0, ry - 1, x0 + table_w, ry), color: st.rule });
                }
                // Outer frame + column dividers aligned strictly to `table_w`.
                ops.push(Op::Fill { r: R::new(x0, top, x0 + table_w, top + 1), color: st.rule });
                ops.push(Op::Fill { r: R::new(x0, top, x0 + 1, ry), color: st.rule });
                ops.push(Op::Fill { r: R::new(x0 + table_w - 1, top, x0 + table_w, ry), color: st.rule });
                for c in 1..ncol {
                    let gx = x0 + offs[c];
                    if gx < x0 + table_w {
                        ops.push(Op::Fill { r: R::new(gx, top, gx + 1, ry), color: st.rule });
                    }
                }
                y = ry + cx.px(8);
            }
            Block::Img { alt, src } => {
                let file = pics::local(src, st.dir);
                match file.as_deref().and_then(pics::size).zip(file) {
                    Some(((w, h), file)) => {
                        // As large as it is, at most as wide as the text.
                        let (w, h) = (cx.px(w), cx.px(h));
                        let iw = w.min(max).max(1);
                        let ih = (i64::from(h) * i64::from(iw) / i64::from(w.max(1))).clamp(1, 20_000) as i32;
                        ops.push(Op::Img { r: R::new(x0, y, x0 + iw, y + ih), file: Rc::new(file) });
                        y += ih + cx.px(6);
                    }
                    None => {
                        // Not here, or on the internet: nothing is loaded from there just because a note is opened.
                        let far = src.contains("://");
                        let why = if far { &far_away } else { &missing };
                        let name = if alt.is_empty() { src } else { alt };
                        let spans = [Span { text: format!("{name}  ({why})"), flags: ITALIC }];
                        let toks = tokens(cx, st, &spans, 0, widths);
                        y = wrap(&mut ops, st, toks, x0, y, max, lh, st.muted);
                    }
                }
            }
            Block::Rule => {
                let ly = y + cx.px(8);
                ops.push(Op::Fill { r: R::new(x0, ly, x0 + max, ly + 1), color: st.rule });
                y = ly + cx.px(9);
            }
            Block::Gap => y += cx.px(12),
        }
    }
    Layout { ops, h: y + pad, boxes, heads }
}

/// The tokens of one table cell. `bold` makes every span bold (header row).
fn cell_tokens(cx: &mut Ctx, st: &Style, cell: &Cell, bold: bool, widths: &mut Widths) -> Vec<Tok> {
    let spans: Vec<Span> = cell
        .iter()
        .map(|s| Span { text: s.text.clone(), flags: if bold { s.flags | BOLD } else { s.flags } })
        .collect();
    tokens(cx, st, &spans, 0, widths)
}

/// Blends two `0xRRGGBB` colors where `pct` (0..=100) is the weight of `b`.
fn blend_rgb(a: u32, b: u32, pct: u32) -> u32 {
    let p = pct.min(100);
    let q = 100 - p;
    let r = (((a >> 16) & 0xFF) * q + ((b >> 16) & 0xFF) * p) / 100;
    let g = (((a >> 8) & 0xFF) * q + ((b >> 8) & 0xFF) * p) / 100;
    let bl = ((a & 0xFF) * q + (b & 0xFF) * p) / 100;
    (r << 16) | (g << 8) | bl
}

/// Distributes table column widths cleanly within `max_w`:
/// - When everything fits, keep natural widths untouched.
/// - When wider than `max_w`, keep short columns (below fair share) at natural width and scale only the
///   long columns proportionally so long content wraps vertically instead of crushing short columns or
///   overflowing past the table edge. Always guarantees `sum(out) <= max_w`.
pub(crate) fn fit_table_cols(natural: &[i32], max_w: i32, min_col: i32) -> Vec<i32> {
    let ncol = natural.len();
    if ncol == 0 {
        return Vec::new();
    }
    let max_w = max_w.max(ncol as i32);
    let min_col = min_col.clamp(1, (max_w / ncol as i32).max(1));
    let total: i64 = natural.iter().map(|&w| i64::from(w.max(min_col))).sum();
    if total <= i64::from(max_w) {
        return natural.iter().map(|&w| w.max(min_col)).collect();
    }
    let mut cw: Vec<i32> = natural.iter().map(|&w| w.max(min_col)).collect();
    let mut locked = vec![false; ncol];
    loop {
        let locked_sum: i32 = cw.iter().enumerate().filter(|(i, _)| locked[*i]).map(|(_, &w)| w).sum();
        let free_cnt = locked.iter().filter(|&&l| !l).count();
        if free_cnt == 0 {
            break;
        }
        let rem = (max_w - locked_sum).max(free_cnt as i32 * min_col);
        let fair = (rem / free_cnt as i32).max(min_col);
        let mut newly_locked = false;
        for i in 0..ncol {
            if !locked[i] && cw[i] <= fair {
                locked[i] = true;
                newly_locked = true;
            }
        }
        if !newly_locked {
            // Distribute remaining budget proportionally across all wide (unlocked) columns.
            let wide_sum: i64 = cw.iter().enumerate().filter(|(i, _)| !locked[*i]).map(|(_, &w)| i64::from(w)).sum();
            let rem = (max_w - locked_sum).max(free_cnt as i32 * min_col);
            for i in 0..ncol {
                if !locked[i] {
                    cw[i] = ((i64::from(cw[i]) * i64::from(rem) / wide_sum.max(1)) as i32).max(min_col);
                }
            }
            break;
        }
    }
    // Enforce exact `sum(cw) <= max_w` so vertical dividers never exceed `table_w`.
    let mut sum: i32 = cw.iter().sum();
    while sum > max_w {
        if let Some((idx, _)) = cw.iter().enumerate().filter(|(_, &w)| w > min_col).max_by_key(|(_, &w)| w) {
            let cut = (sum - max_w).min(cw[idx] - min_col);
            cw[idx] -= cut;
            sum -= cut;
        } else {
            // Even min_col exceeded max_w due to extreme column count: shave widest > 1.
            let Some((idx, _)) = cw.iter().enumerate().max_by_key(|(_, &w)| w) else { break };
            if cw[idx] <= 1 {
                break;
            }
            cw[idx] -= 1;
            sum -= 1;
        }
    }
    cw
}

/// Splits any non-space token wider than `max_w` into vertical-wrapping chunks at natural punctuation
/// (`/`, `\`, `-`, `_`, `.`, `,`) or character boundaries so long strings never overflow into adjacent cells.
fn split_overwide_tokens(cv: &Canvas, widths: &mut Widths, chip: i32, toks: Vec<Tok>, max_w: i32) -> Vec<Tok> {
    let mut out = Vec::with_capacity(toks.len());
    for t in toks {
        let pad = if t.flags & CODE != 0 { chip * 2 } else { 0 };
        if t.space || t.w + pad <= max_w || t.text.chars().count() <= 1 {
            out.push(t);
            continue;
        }
        let budget = (max_w - pad).max(8);
        let mut rest = t.text.as_str();
        while !rest.is_empty() {
            if cv.width(t.font, rest) <= budget {
                out.push(tok(cv, widths, t.font, t.flags, rest.to_string(), false));
                break;
            }
            // Binary search longest fitting char prefix.
            let indices: Vec<usize> = rest.char_indices().map(|(i, _)| i).collect();
            let mut lo = 1usize;
            let mut hi = indices.len();
            while lo < hi {
                let mid = (lo + hi + 1) / 2;
                let end = indices.get(mid).copied().unwrap_or(rest.len());
                if cv.width(t.font, &rest[..end]) <= budget {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            let mut split_at = indices.get(lo).copied().unwrap_or(rest.len());
            // Prefer breaking right after a natural separator inside the second half of the chunk.
            let mut half = split_at / 2;
            while half > 0 && !rest.is_char_boundary(half) {
                half -= 1;
            }
            if let Some(pos) = rest[half..split_at].rfind(['/', '\\', '-', '_', '.', ',', ';', ':']) {
                let cand = half + pos + 1;
                if cand > 0 && cand < rest.len() {
                    split_at = cand;
                }
            }
            let (head, tail) = rest.split_at(split_at);
            out.push(tok(cv, widths, t.font, t.flags, head.to_string(), false));
            rest = tail;
        }
    }
    out
}

/// The font for style `flags` in a heading of level `lvl` (0 = paragraph). `Fonts` keeps the fonts.
fn code_color(k: codecolor::Kind, st: &Style) -> u32 {
    use codecolor::Kind::*;
    if aether_core::contrast::now().is_some() {
        return st.fg;
    }
    let (word, text, number) = if st.dark { (0xC58AF9, 0x8BD49C, 0xF5B971) } else { (0x7A3EC8, 0x1E7F3C, 0xB05A00) };
    match k {
        Plain => st.fg,
        Word => word,
        Text => text,
        Number => number,
        Comment => st.muted,
    }
}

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

/// Text, font and color of an item's marker (bullet, number, task box).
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

/// Splits spans into measured tokens of words and spaces.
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

/// A token with its width from the cache, or measured once and kept.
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

/// Arranges tokens into lines `max` wide from (x0, y) and writes their operations. Gives the next y.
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
        // The start of a run of code adds the chip's padding on both sides (see `emit`).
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

/// Drop the spaces at the end of the line.
fn trim_tail(line: &mut Vec<Tok>) {
    while line.last().is_some_and(|t| t.space) {
        line.pop();
    }
}

/// Writes one line. Tokens next to each other with the same style and font become one text operation.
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
        // A code chip gets room of its own, so that its background doesn't cover the text beside it.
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
            // Strikethrough at half the line height, in the text's color.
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
