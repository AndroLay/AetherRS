//! Search bar in the top right corner of the editor (Ctrl+F, Ctrl+H). Row 1: the label "Find", the query, the count,
//! up/down arrows, the replace toggle, close. Row 2 (replace): the label "With", the replacement, the "Replace" and
//! "All" buttons. Hits: 0 up, 1 down, 2 toggle replace, 3 close, 4 replace one, 5 replace all, 6 the query (and the
//! bar's background), 7 the replacement.

use windows::Win32::Graphics::Gdi::HFONT;

use aether_text::find::Find;
use crate::notepad::gfx::{px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind};

/// DrawText flags: left, vertically centered, one line, no '&' prefix.
const LEFT_VC: u32 = 4 | 32 | 2048;
/// DrawText flags: right, vertically centered, one line.
const RIGHT_VC: u32 = 2 | 4 | 32 | 2048;
/// DrawText flags: centered both ways, one line.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;
/// Also DT_END_ELLIPSIS.
const ELLIPSIS: u32 = 32768;
/// The width the bar would like (logical pixels, before DPI).
const WIDTH: i32 = 560;

/// The bar's outer rectangle in the top right corner of `editor`. `replace` adds the second row.
pub fn rect(editor: R, dpi: u32, replace: bool) -> R {
    let p = |v: i32| px(dpi, v);
    let w = (editor.w() - p(24)).min(p(WIDTH)).max(p(180));
    let x = editor.r - w - p(16);
    let y = editor.t + p(12);
    let rows = if replace { 2 } else { 1 };
    let gap = if replace { p(6) } else { 0 };
    let h = p(8) * 2 + p(32) * rows + gap;
    R::at(x, y, w, h)
}

/// A square with side `s`, centered in `r`.
fn sq(r: R, s: i32) -> R {
    let cx = (r.l + r.r) / 2;
    let cy = (r.t + r.b) / 2;
    R::at(cx - s / 2, cy - s / 2, s, s)
}

/// Square icon button with its right edge at `right`, in the row at `y`. Gives the button's rectangle.
fn icon_btn(cx: &mut Ctx, right: i32, y: i32, size: i32, k: u8, kind: Kind, hover: Option<Hit>) -> R {
    let dpi = cx.dpi;
    let b = R::at(right - size, y, size, size);
    let h = Hit::Find(k);
    if hover == Some(h) {
        cx.cv.round(b, px(dpi, 6), cx.th.hover);
    }
    icons::draw(&cx.cv, kind, sq(b, px(dpi, 12)), cx.th.text);
    cx.hit(b, h);
    b
}

/// Text button (Replace, All) in `r`, highlighted under the pointer.
fn text_btn(cx: &mut Ctx, f: HFONT, r: R, label: &str, k: u8, hover: Option<Hit>) {
    let h = Hit::Find(k);
    if hover == Some(h) {
        cx.cv.round(r, px(cx.dpi, 6), cx.th.hover);
    }
    cx.cv.text_box(f, r, label, cx.th.text, CENTER_VC);
    cx.hit(r, h);
}

/// Input field: rounded background, accent border with focus, text, and the caret when `caret` is set.
fn field(cx: &mut Ctx, f: HFONT, r: R, id: &'static str, text: &str, on: bool, caret: bool) {
    let dpi = cx.dpi;
    let th = cx.th;
    cx.cv.round(r, px(dpi, 6), th.input);
    if on {
        cx.cv.round_frame(r, px(dpi, 6), th.accent);
    }
    let inner = R::new(r.l + px(dpi, 8), r.t, r.r - px(dpi, 8), r.b);
    let x_of = |cx: &Ctx, at: usize| (inner.l + cx.cv.width(f, &text[..at])).min(inner.r - px(dpi, 2));
    let (at, sel) = if on { crate::text_edit::view(id, text) } else { (0, 0..0) };
    if !sel.is_empty() {
        let (a, b) = (x_of(cx, sel.start), x_of(cx, sel.end));
        cx.cv.fill(R::new(a, r.t + px(dpi, 5), b, r.b - px(dpi, 5)), th.sel);
    }
    cx.cv.text_box(f, inner, text, th.text, LEFT_VC | ELLIPSIS);
    if on {
        aether_core::ime::here(x_of(cx, at) as f32, (r.t + px(dpi, 4)) as f32, (r.b - px(dpi, 4)) as f32);
    }
    if on && caret && sel.is_empty() {
        let x = x_of(cx, at);
        cx.cv.fill(R::at(x, r.t + px(dpi, 6), px(dpi, 2), r.h() - px(dpi, 12)), th.accent);
    }
}

/// Draws the bar. `focus` = it takes the typing; `caret` = the blinking caret is visible now. The caller draws it
/// last, so that it covers the editor.
pub fn paint(
    cx: &mut Ctx,
    editor: R,
    find: &Find,
    face: &str,
    base: i32,
    hover: Option<Hit>,
    focus: bool,
    caret: bool,
) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    let r = rect(editor, dpi, find.replace);
    cx.cv.round(r, p(10), th.find_bg);
    cx.cv.round_frame(r, p(10), th.line);
    // The bar's background is registered first; buttons and fields come later (and win).
    cx.hit(r, Hit::Find(6));

    let f = cx.font(face, base, 400, false);
    let fs = cx.font(face, base - 1, 400, false);
    let bh = p(32);
    let bs = p(28);
    let gap = p(2);
    let y1 = r.t + p(8);

    // Row 1, from the right: close, toggle replace, down, up.
    let close = icon_btn(cx, r.r - p(8), y1, bs, 3, Kind::Close, hover);
    let tog_kind = if find.replace { Kind::Down } else { Kind::Right };
    let tog = icon_btn(cx, close.l - gap, y1, bs, 2, tog_kind, hover);
    let down = icon_btn(cx, tog.l - gap, y1, bs, 1, Kind::Down, hover);
    let up = icon_btn(cx, down.l - gap, y1, bs, 0, Kind::Up, hover);

    // Match case, whole word, and regex: a filled button is on.
    let mut left = up.l - gap;
    for (k, label, on) in [(10u8, ".*", find.regex), (9, "W", find.word), (8, "Aa", find.case)] {
        let b = R::at(left - bs, y1, bs, bs);
        if on {
            cx.cv.round(b, p(6), th.accent);
        } else if hover == Some(Hit::Find(k)) {
            cx.cv.round(b, p(6), th.hover);
        }
        let dark_text = crate::notepad::gfx::lum(th.accent) > 140;
        cx.cv.text_box(fs, b, label, if !on { th.muted } else if dark_text { 0x101010 } else { 0xFFFFFF }, CENTER_VC);
        cx.hit(b, Hit::Find(k));
        left = b.l - gap;
    }

    let count_txt = find.count_label();
    let count = cx.cv.width(fs, if count_txt.is_empty() { "99/99" } else { &count_txt });
    let up = R::new(left, y1, left, y1 + bs);
    let cl = R::new(up.l - p(8) - count.max(p(48)), y1, up.l - p(8), y1 + bh);
    let count_col = if find.regex_err { 0xE5534B } else { th.muted };
    cx.cv.text_box(fs, cl, &count_txt, count_col, RIGHT_VC);

    let lbl_w = p(40);
    let lx = r.l + p(12);
    cx.cv.text_box(f, R::new(lx, y1, lx + lbl_w, y1 + bh), "Find", th.muted, LEFT_VC);
    let qin = R::new(lx + lbl_w + p(2), y1 + p(2), cl.l - p(8), y1 + bh - p(2));
    field(cx, f, qin, "notepad-find", &find.query, focus && !find.focus_repl, caret);
    cx.hit(qin, Hit::Find(6));

    if find.replace {
        let y2 = y1 + bh + p(6);
        cx.cv.text_box(f, R::new(lx, y2, lx + lbl_w, y2 + bh), "With", th.muted, LEFT_VC);
        let all = R::new(r.r - p(8) - p(44), y2, r.r - p(8), y2 + bh);
        let rep = R::new(all.l - gap - p(76), y2, all.l - gap, y2 + bh);
        let rin = R::new(qin.l, y2 + p(2), rep.l - p(8), y2 + bh - p(2));
        field(cx, f, rin, "notepad-with", &find.repl, focus && find.focus_repl, caret);
        cx.hit(rin, Hit::Find(7));
        text_btn(cx, f, rep, "Replace", 4, hover);
        text_btn(cx, f, all, "All", 5, hover);
    }
}
