//! Text editor: measuring columns (tab stops of 4 spaces), centered reading measure inside a full-width scroll
//! viewport, hanging indent for wrapped Markdown lists, overscroll bottom padding, Markdown visual hierarchy
//! (bolder headings + rounded inline code pills), hit testing, and scrolling.

use windows::Win32::Graphics::Gdi::HFONT;

use aether_text::buffer::Pos;
use crate::notepad::config::Config;
use crate::notepad::doc::Doc;
use aether_text::find::Find;
use crate::notepad::gfx::{mix, px, Canvas, Ctx, R};
use crate::notepad::mdlive;
use crate::notepad::theme::Theme;

/// The editor's display settings from notepad.ini ([editor]) plus active view state.
#[derive(Clone, Copy, PartialEq)]
pub struct Layout {
    /// true = wrap long lines (soft wrap). false = scroll sideways up to `limit`.
    pub wrap: bool,
    /// Show line numbers.
    pub numbers: bool,
    /// Longest line (columns) when scrolling sideways. Text beyond it is broken.
    pub limit: i32,
    /// true = use full viewport width; false = centered reading measure (920 DIP).
    pub full_width: bool,
    /// Focus mode (narrow 680 DIP centered column).
    pub focus: bool,
    /// Split view (use full pane width).
    pub split: bool,
    /// Extra ~40% viewport scroll padding below the last line.
    pub overscroll: bool,
    /// Align wrapped list continuation lines under the list item text.
    pub hanging_indent: bool,
    /// Window DPI for reading-measure width calculation.
    pub dpi: u32,
}

impl Layout {
    pub fn from_app(c: &Config, focus: bool, split: bool, dpi: u32) -> Layout {
        Layout {
            wrap: c.wrap,
            numbers: c.line_numbers,
            limit: c.scroll_limit,
            full_width: c.full_width,
            focus,
            split,
            overscroll: c.overscroll,
            hanging_indent: c.hanging_indent,
            dpi: dpi.max(96),
        }
    }
}

/// Metrics of the editor font. Worked out on every paint (DPI and zoom included).
#[derive(Clone, Copy)]
pub struct Metrics {
    pub font: HFONT,
    /// Height of a line.
    pub lh: i32,
    /// Width of a space. Used to draw a line end inside a selection.
    pub sp: i32,
    /// Width of a tab stop (4 spaces).
    pub tab: i32,
    /// Text padding (pixels, DPI included).
    pub pad: i32,
    pub lay: Layout,
    /// Show Markdown while it is written.
    pub markdown: bool,
    /// Bold, italic, and both. The same as `font` until `with_styles`.
    pub styled: [HFONT; 3],
    /// Stronger heading fonts for `#` (H1) and `##` (H2).
    pub h1: HFONT,
    pub h2: HFONT,
}

impl Metrics {
    pub fn with_styles(self, cx: &mut Ctx, face: &str, pt: i32) -> Metrics {
        Metrics {
            styled: [
                cx.font(face, pt, 700, false),
                cx.font(face, pt, 400, true),
                cx.font(face, pt, 700, true),
            ],
            h1: cx.font(face, pt + 2, 800, false),
            h2: cx.font(face, pt + 1, 700, false),
            ..self
        }
    }
}

/// Works out the metrics of `font`. `pad` is in pixels already.
pub fn metrics(cv: &Canvas, font: HFONT, pad: i32, lay: Layout) -> Metrics {
    let lh = cv.line_h(font).max(1);
    let sp = cv.width(font, " ").max(1);
    Metrics {
        font,
        lh,
        sp,
        tab: sp * 4,
        pad,
        lay,
        markdown: true,
        styled: [font; 3],
        h1: font,
        h2: font,
    }
}

/// Reading column inside the full-width editor viewport `r`.
/// Keeps the vertical scrollbar flush at `r.r` (window edge) while centering the reading measure when configured.
fn col_rect(r: R, m: &Metrics) -> R {
    if m.lay.split {
        return r;
    }
    let want = if m.lay.focus {
        Some(px(m.lay.dpi, 680))
    } else if !m.lay.full_width {
        Some(px(m.lay.dpi, 920))
    } else {
        None
    };
    if let Some(mw) = want {
        let cw = r.w().min(mw);
        if cw > 0 && cw < r.w() {
            let l = r.l + (r.w() - cw) / 2;
            return R::new(l, r.t, l + cw, r.b);
        }
    }
    r
}

/// Moves `col` down to the nearest UTF-8 boundary and limits it to the line's length.
pub fn snap(line: &str, col: usize) -> usize {
    let mut c = col.min(line.len());
    while c > 0 && !line.is_char_boundary(c) {
        c -= 1;
    }
    c
}

/// The x after character `c` that starts at `x`. A tab goes to the next tab stop.
fn adv(cv: &Canvas, m: &Metrics, x: i32, c: char) -> i32 {
    if c == '\t' {
        (x / m.tab + 1) * m.tab
    } else {
        let mut b = [0u8; 4];
        x + cv.width(m.font, c.encode_utf8(&mut b))
    }
}

/// The absolute x (from the start of the logical line) of byte column `col`.
pub fn col_x(cv: &Canvas, m: &Metrics, line: &str, col: usize) -> i32 {
    let end = snap(line, col);
    let mut x = 0;
    for c in line[..end].chars() {
        x = adv(cv, m, x, c);
    }
    x
}

/// The byte column nearest to an absolute x. Right of the line it is the line's end.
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

/// One visual line: bytes [s, e) of the logical line, its absolute x, and hanging indent shift in px.
#[derive(Clone, Copy)]
pub struct Seg {
    pub s: usize,
    pub e: usize,
    pub x: i32,
    /// Visual horizontal shift for wrapped continuation segments (0 on the first segment).
    pub indent_px: i32,
}

/// Breaks a logical line into segments at most `maxw` pixels wide: before a word, and inside one only when it is wider
/// than a whole line. Applies hanging indent on continuation segments of Markdown list/quote items.
fn segs(cv: &Canvas, m: &Metrics, line: &str, maxw: i32) -> Vec<Seg> {
    let hang = if m.lay.wrap && m.lay.hanging_indent && m.markdown {
        let p = mdlive::list_indent_bytes(line);
        if p > 0 {
            col_x(cv, m, line, p).min(maxw / 3)
        } else {
            0
        }
    } else {
        0
    };
    let cont_maxw = (maxw - hang).max(m.sp * 6);
    let mut out = Vec::new();
    let mut cur = Seg { s: 0, e: 0, x: 0, indent_px: 0 };
    let mut x = 0;
    let mut word = cur;
    let mut space = false;
    for (i, c) in line.char_indices() {
        let nx = adv(cv, m, x, c);
        if space && c != ' ' {
            word = Seg { s: i, e: i, x, indent_px: cur.indent_px };
        }
        let lim = if out.is_empty() { maxw } else { cont_maxw };
        while i > cur.s && nx - cur.x > lim && (c != ' ' || space) {
            let next_base = if word.s > cur.s { word } else { Seg { s: i, e: i, x, indent_px: hang } };
            cur.e = next_base.s;
            out.push(cur);
            cur = Seg { s: next_base.s, e: next_base.s, x: next_base.x, indent_px: hang };
        }
        space = c == ' ';
        x = nx;
    }
    cur.e = line.len();
    out.push(cur);
    out
}

/// Index of the segment that contains column `col`. A boundary belongs to the next segment.
fn seg_of(v: &[Seg], col: usize) -> usize {
    v.iter().rposition(|s| s.s <= col).unwrap_or(0)
}

/// Width of the line numbers (pixels), with the space before the text. 0 when they are off.
pub fn gutter(m: &Metrics, nlines: usize) -> i32 {
    if !m.lay.numbers {
        return 0;
    }
    let digits = nlines.max(1).to_string().len().max(3) as i32;
    (digits + 2) * m.sp
}

/// The horizontal scroll that applies. Wrapped lines never scroll.
fn xs(m: &Metrics, doc: &Doc) -> i32 {
    if m.lay.wrap {
        0
    } else {
        doc.xscroll
    }
}

/// The screen x of absolute position 0 in the first segment. Other segments are shifted by `sg.indent_px - sg.x`.
fn text_x0(r: R, m: &Metrics, doc: &Doc) -> i32 {
    let col = col_rect(r, m);
    col.l + m.pad + gutter(m, doc.buf.lines.len()) - xs(m, doc)
}

/// Widest segment (pixels): the reading column width when wrapping, or `limit` columns when scrolling.
fn max_w(r: R, m: &Metrics, nlines: usize) -> i32 {
    if m.lay.wrap {
        let col = col_rect(r, m);
        // Reserve space on the right if the column edge is close to the window's scrollbar edge.
        let sb_reserve = if r.r - col.r < px(m.lay.dpi, 18) {
            m.pad.max((m.lh * 3 / 4).max(px(m.lay.dpi, 18)))
        } else {
            m.pad
        };
        (col.w() - m.pad - sb_reserve - gutter(m, nlines)).max(m.sp * 8)
    } else {
        (m.sp * m.lay.limit).max(m.sp)
    }
}

/// How many visual lines fit in `r`.
fn view_rows(r: R, m: &Metrics) -> i64 {
    ((r.h() - 2 * m.pad) / m.lh).max(1) as i64
}

/// Extra overscroll rows (~40% viewport height) below the last line once text reaches the lower half.
fn overscroll_rows(vis: i32, content_total: i32, m: &Metrics) -> i32 {
    if m.lay.overscroll && content_total > (vis * 3 / 5).max(1) {
        (vis * 2 / 5).max(1)
    } else {
        0
    }
}

/// Visits the visual lines in order from `doc.top`/`doc.top_seg`, at most `rows` of them. `f(row, li, si, segs)`
/// gives false to stop.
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

/// Draws the range [lo, hi) of a logical line within segment `sg`. `nl` = the range goes on past the line end (adds a
/// space's width in the line's last segment).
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

/// Draws one segment `sg` of the logical line `line` at `(ox + sg.x, y)`.
/// Includes translucent rounded pills behind inline code spans and stronger heading hierarchy for `#` and `##`.
fn draw_line(cv: &Canvas, m: &Metrics, th: &Theme, ox: i32, y: i32, line: &str, looks: &[u8], sg: &Seg, hlvl: u8, last: bool) {
    use crate::notepad::mdlive::{BOLD, CODE, FENCE_CODE, HEADING, ITALIC, LINK, SIGN, STRUCK};
    let text = &line[sg.s..sg.e];
    let look = |i: usize| looks.get(sg.s + i).copied().unwrap_or(0);

    // Pass 1: draw crisp rounded translucent pills behind inline code spans (not fenced code blocks).
    if m.markdown && !looks.is_empty() {
        let is_inline_code = |f: u8| (f & CODE != 0) && (f & FENCE_CODE == 0);
        let mut x = sg.x;
        let mut pill_start: Option<i32> = None;
        for (i, c) in text.char_indices() {
            let ic = is_inline_code(look(i));
            if ic && pill_start.is_none() {
                pill_start = Some(x);
            } else if !ic {
                if let Some(ps) = pill_start.take() {
                    if x > ps {
                        let pr = R::new(ox + ps - 2, y + 1, ox + x + 2, y + m.lh - 1);
                        cv.round_aa(pr, (px(m.lay.dpi, 4) as f32).max(2.0), th.code_bg, if th.dark { 215 } else { 225 });
                    }
                }
            }
            x = adv(cv, m, x, c);
        }
        if let Some(ps) = pill_start {
            if x > ps {
                let pr = R::new(ox + ps - 2, y + 1, ox + x + 2, y + m.lh - 1);
                cv.round_aa(pr, (px(m.lay.dpi, 4) as f32).max(2.0), th.code_bg, if th.dark { 215 } else { 225 });
            }
        }
    }

    // Pass 2: draw styled text runs.
    let put = |from: usize, to: usize, x0: i32, x1: i32, f: u8| {
        let part = &text[from..to];
        let ink = match f {
            f if f & HEADING != 0 => th.heading,
            f if f & CODE != 0 => th.code,
            f if f & LINK != 0 => th.link,
            _ => th.editor_fg,
        };
        let ink = if f & SIGN != 0 { mix(th.editor_bg, ink, 125) } else { ink };
        let (font, y_off) = if f & HEADING != 0 && hlvl == 1 && f & SIGN == 0 {
            (m.h1, -1)
        } else if f & HEADING != 0 && hlvl == 2 && f & SIGN == 0 {
            (m.h2, 0)
        } else {
            let fn_ = match (f & BOLD != 0, f & ITALIC != 0) {
                (true, true) => m.styled[2],
                (true, _) => m.styled[0],
                (_, true) => m.styled[1],
                _ => m.font,
            };
            (fn_, 0)
        };
        if font == m.font || cv.width(font, part) == x1 - x0 {
            cv.text(font, ox + x0, y + y_off, part, ink);
        } else {
            // Keep each glyph anchored on its monospace column so caret & selection never drift.
            let mut x = x0;
            for (i, c) in part.char_indices() {
                cv.text(font, ox + x, y + y_off, &part[i..i + c.len_utf8()], ink);
                x = adv(cv, m, x, c);
            }
        }
        if f & STRUCK != 0 && x1 > x0 {
            cv.fill(R::new(ox + x0, y + m.lh * 11 / 20, ox + x1, y + m.lh * 11 / 20 + (m.lh / 18).max(1)), ink);
        }
    };
    let mut x = sg.x;
    let (mut run, mut rx, mut now) = (0usize, sg.x, look(0));
    for (i, c) in text.char_indices() {
        let want = look(i);
        if c == '\t' || want != now {
            if i > run {
                put(run, i, rx, x, now);
            }
            (run, rx, now) = (i, x, want);
        }
        x = adv(cv, m, x, c);
        if c == '\t' {
            (run, rx) = (i + 1, x);
        }
    }
    if text.len() > run {
        put(run, text.len(), rx, x, now);
    }

    // Subtle bottom accent rule for H1 and H2 (same palette, reinforces heading hierarchy cleanly).
    if last && m.markdown && (hlvl == 1 || hlvl == 2) && x > sg.x {
        let alpha = if hlvl == 1 { 56 } else { 32 };
        let rule_c = mix(th.editor_bg, th.heading, alpha);
        cv.fill(R::new(ox + sg.x, y + m.lh - 1, ox + x, y + m.lh), rule_c);
    }
}

/// Draws the editor in `r`. `caret` = the caret is visible (blinking). `follow` = scroll the caret into view. The
/// caller must have run `find.refresh`, so that the matches belong to the buffer.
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
    let col = col_rect(r, m);
    let gw = gutter(m, nl);
    let x0 = text_x0(r, m, doc);
    let maxw = max_w(r, m, nl);
    let sel = buf.sel();
    let mut nums: Vec<(i32, usize)> = Vec::new();
    // Blocks of code begin somewhere above.
    let mut fence = None;
    if m.markdown {
        fence = buf.lines[..doc.top.min(nl)].iter().fold(None, |f, l| mdlive::step(f, l));
    }
    let mut looks: (usize, Vec<u8>, u8) = (usize::MAX, Vec::new(), 0);
    cv.clip(r);
    visit(cv, doc, m, maxw, view_rows(r, m) + 1, |row, li, si, v| {
        let y = r.t + m.pad + row as i32 * m.lh;
        if y >= r.b {
            return false;
        }
        let sg = v[si];
        let last = si + 1 == v.len();
        let line = buf.lines[li].as_str();
        let ox = x0 + sg.indent_px - sg.x;
        if li == buf.cur.line {
            cv.fill(R::new(col.l, y, col.r, y + m.lh), th.current);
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
        if m.markdown && looks.0 != li {
            let in_fence = fence.is_some();
            let after = mdlive::step(fence, line);
            let hlvl = if in_fence || mdlive::fence(line).is_some() { 0 } else { mdlive::heading_level(line) };
            looks = (li, mdlive::looks(line, in_fence), hlvl);
            fence = after;
        }
        draw_line(cv, m, th, ox, y, line, &looks.1, &sg, looks.2, last);
        if si == 0 {
            nums.push((y, li));
        }
        if caret && li == buf.cur.line && seg_of(v, buf.cur.col) == si {
            let cxp = ox + col_x(cv, m, line, buf.cur.col);
            cv.fill(R::at(cxp, y, 2, m.lh), th.accent);
            aether_core::ime::here(cxp as f32, y as f32, (y + m.lh) as f32);
        }
        true
    });
    cv.unclip();
    if gw > 0 {
        // The line numbers are drawn last, so that text scrolled to the left doesn't show below them.
        let gr = col.l + m.pad + gw;
        cv.fill(R::new(col.l, r.t, gr, r.b), th.editor_bg);
        for (y, li) in nums {
            let s = (li + 1).to_string();
            let w = cv.width(m.font, &s);
            cv.text(m.font, gr - m.sp - w, y, &s, th.muted);
        }
    }
}

/// Moves `top`/`top_seg` and `xscroll` so that the caret is inside `r`.
pub fn ensure_visible(cv: &Canvas, doc: &mut Doc, m: &Metrics, r: R) {
    let nl = doc.buf.lines.len().max(1);
    let maxw = max_w(r, m, nl);
    let rows = view_rows(r, m);
    let cl = doc.buf.cur.line.min(nl - 1);
    if doc.top >= nl {
        doc.top = nl - 1;
        doc.top_seg = 0;
    }
    let (k, cxp, found) = {
        let d = &*doc;
        let line = d.buf.lines.get(cl).map(String::as_str).unwrap_or("");
        let v = segs(cv, m, line, maxw);
        let k = seg_of(&v, d.buf.cur.col);
        let cxp = col_x(cv, m, line, d.buf.cur.col) - v[k].x + v[k].indent_px;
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
        let col = col_rect(r, m);
        let vis = (col.w() - 2 * m.pad - gutter(m, nl)).max(1);
        if cxp < doc.xscroll {
            doc.xscroll = cxp;
        } else if cxp > doc.xscroll + vis - 8 {
            doc.xscroll = cxp - vis + 8;
        }
        doc.xscroll = doc.xscroll.max(0);
    }
}

/// Screen position (x, y) of the caret at (li, col). None when that line isn't visible.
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
            let x = x0 + v[si].indent_px - v[si].x + col_x(cv, m, line, col);
            out = Some((x, r.t + m.pad + row as i32 * m.lh));
            return false;
        }
        true
    });
    out
}

/// Where the caret goes `n` visual lines up or down, and the visual x it keeps to through shorter lines.
pub fn step(cv: &Canvas, doc: &Doc, m: &Metrics, r: R, up: bool, n: usize, goal: Option<i32>) -> (Pos, i32) {
    let lines = &doc.buf.lines;
    let maxw = max_w(r, m, lines.len());
    let from = doc.buf.cur;
    let mut li = from.line;
    let mut v = segs(cv, m, &lines[li], maxw);
    let mut si = seg_of(&v, from.col);
    let x = goal.unwrap_or_else(|| col_x(cv, m, &lines[li], from.col) - v[si].x + v[si].indent_px);
    let mut moved = false;
    for _ in 0..n {
        if up && si > 0 {
            si -= 1;
        } else if up && li > 0 {
            li -= 1;
            v = segs(cv, m, &lines[li], maxw);
            si = v.len() - 1;
        } else if !up && si + 1 < v.len() {
            si += 1;
        } else if !up && li + 1 < lines.len() {
            li += 1;
            v = segs(cv, m, &lines[li], maxw);
            si = 0;
        } else {
            break;
        }
        moved = true;
    }
    if !moved {
        return (from, x);
    }
    let (line, sg) = (lines[li].as_str(), v[si]);
    let rel_x = (x - sg.indent_px).max(0);
    let mut col = col_at(cv, m, line, rel_x + sg.x).clamp(sg.s, sg.e);
    if si + 1 < v.len() && col == sg.e && col > sg.s {
        col = snap(line, col - 1);
    }
    (Pos::new(li, col), x)
}

/// The buffer position under a client point (x, y). Used for clicks and drags.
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
    let ax = x - (text_x0(r, m, doc) + sg.indent_px - sg.x);
    let col = col_at(cv, m, line, ax).clamp(sg.s, sg.e);
    Pos::new(li, col)
}

/// Geometry and range of a vertical scrollbar painted on the right edge of a pane.
#[derive(Clone, Copy, Debug)]
pub struct ScrollBar {
    pub track: R,
    pub thumb: R,
    pub max: i32,
}

impl ScrollBar {
    /// Convert a pointer Y coordinate and grab offset within the thumb into a clamped scroll position.
    pub fn pos_for_drag(&self, y: i32, grab: i32) -> i32 {
        let avail = (self.track.h() - self.thumb.h()).max(1);
        let top = (y - grab - self.track.t).clamp(0, avail);
        ((top as i64 * self.max as i64 + avail as i64 / 2) / avail as i64) as i32
    }
}

/// Compute track and thumb rectangles for a pane. Returns `None` when all content fits on screen.
pub fn scrollbar_layout(pane: R, dpi: u32, pos: i32, vis: i32, total: i32) -> Option<ScrollBar> {
    if total <= vis || vis <= 0 || pane.w() <= 0 || pane.h() <= 0 {
        return None;
    }
    let track_w = px(dpi, 14).min(pane.w());
    let margin = px(dpi, 4);
    let track = R::new(pane.r - track_w, pane.t + margin, pane.r, (pane.b - margin).max(pane.t + margin + 1));
    let track_h = track.h().max(1);
    let max = (total - vis).max(1);
    let clamped = pos.clamp(0, max);
    let min_thumb = px(dpi, 32).min(track_h);
    let thumb_h = ((track_h as i64 * vis as i64) / total as i64).clamp(min_thumb as i64, track_h as i64) as i32;
    let avail = (track_h - thumb_h).max(0);
    let thumb_y = track.t + if avail == 0 { 0 } else { (avail as i64 * clamped as i64 / max as i64) as i32 };
    let thumb = R::new(track.l, thumb_y, track.r, thumb_y + thumb_h);
    Some(ScrollBar { track, thumb, max })
}

/// Paint a minimal, theme-aware vertical scrollbar with hover and active-drag feedback.
pub fn paint_scrollbar(cv: &Canvas, sb: &ScrollBar, dpi: u32, bg: u32, fg: u32, accent: u32, hot: bool, dragging: bool) {
    let active = hot || dragging;
    if active {
        let tr = R::new(sb.track.l + px(dpi, 2), sb.track.t, sb.track.r - px(dpi, 2), sb.track.b);
        cv.round(tr, tr.w() / 2, mix(bg, fg, 18));
    }
    let bar_w = px(dpi, if active { 8 } else { 6 }).max(4);
    let right_gap = px(dpi, 3);
    let l = (sb.thumb.r - right_gap - bar_w).max(sb.thumb.l);
    let bar = R::new(l, sb.thumb.t, l + bar_w, sb.thumb.b);
    let col = if dragging {
        mix(fg, accent, 80)
    } else if hot {
        mix(bg, fg, 178)
    } else {
        mix(bg, fg, 108)
    };
    cv.round(bar, bar_w / 2, col);
}

/// Above this line count, fall back to O(1) logical-line scroll metrics so huge files stay instant while dragging.
const EXACT_WRAP_LIMIT: usize = 2000;

/// Current scroll position, visible row count, and total row count (including ~40% overscroll padding).
pub fn doc_scroll_info(cv: &Canvas, doc: &Doc, m: &Metrics, r: R) -> (i32, i32, i32) {
    let vis = view_rows(r, m) as i32;
    let nl = doc.buf.lines.len();
    if m.lay.wrap && nl <= EXACT_WRAP_LIMIT {
        let maxw = max_w(r, m, nl);
        let mut content_total = 0i32;
        let mut pos = 0i32;
        for (li, line) in doc.buf.lines.iter().enumerate() {
            let nseg = segs(cv, m, line, maxw).len() as i32;
            if li < doc.top {
                pos += nseg;
            } else if li == doc.top {
                pos += (doc.top_seg as i32).min(nseg.saturating_sub(1));
            }
            content_total += nseg;
        }
        let extra = overscroll_rows(vis, content_total, m);
        (pos, vis, (content_total + extra).max(1))
    } else {
        let content_total = (nl as i32).max(1);
        let extra = overscroll_rows(vis, content_total, m);
        let pos = (doc.top as i32).min(nl.saturating_sub(1) as i32);
        (pos, vis, (content_total + extra).max(1))
    }
}

/// Set the editor's top scroll position from a visual (or logical for huge files) row index.
pub fn set_scroll_pos(cv: &Canvas, doc: &mut Doc, m: &Metrics, r: R, target: i32) {
    let nl = doc.buf.lines.len();
    if nl == 0 {
        doc.top = 0;
        doc.top_seg = 0;
        return;
    }
    let vis = view_rows(r, m) as i32;
    if m.lay.wrap && nl <= EXACT_WRAP_LIMIT {
        let maxw = max_w(r, m, nl);
        let mut counts: Vec<usize> = Vec::with_capacity(nl);
        let mut content_total = 0i32;
        for line in &doc.buf.lines {
            let nseg = segs(cv, m, line, maxw).len();
            counts.push(nseg);
            content_total += nseg as i32;
        }
        let extra = overscroll_rows(vis, content_total, m);
        let max = ((content_total + extra) - vis).max(0).min(content_total.saturating_sub(1));
        let mut rem = target.clamp(0, max) as usize;
        for (li, nseg) in counts.into_iter().enumerate() {
            if rem < nseg {
                doc.top = li;
                doc.top_seg = rem;
                return;
            }
            rem -= nseg;
        }
        doc.top = nl - 1;
        doc.top_seg = 0;
    } else {
        let content_total = nl as i32;
        let extra = overscroll_rows(vis, content_total, m);
        let max = ((content_total + extra) - vis).max(0).min(content_total.saturating_sub(1));
        doc.top = target.clamp(0, max) as usize;
        doc.top_seg = 0;
    }
}

/// Scroll the editor by `delta_rows` visual lines (negative = up, positive = down), clamped to document bounds.
pub fn scroll_by(cv: &Canvas, doc: &mut Doc, m: &Metrics, r: R, delta_rows: i32) {
    let (pos, vis, total) = doc_scroll_info(cv, doc, m, r);
    let max = (total - vis).max(0);
    let next = (pos + delta_rows).clamp(0, max);
    if next != pos {
        set_scroll_pos(cv, doc, m, r, next);
    }
}
