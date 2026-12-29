//! Title bar (icon, tabs, window buttons), command bar with icons, and status bar. `layout` divides the client area.
//! Every part registers its own hits.
#![allow(dead_code)]

use windows::Win32::Graphics::Gdi::HFONT;

use crate::notepad::gfx::{mix, px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind};

/// DrawText flags: left, vertically centered, one line, no '&' prefix.
const LEFT_VC: u32 = 4 | 32 | 2048;
/// DrawText flags: centered both ways, one line.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;
/// DrawText flags: right, vertically centered, one line.
const RIGHT_VC: u32 = 2 | 4 | 32 | 2048;
/// Flag DT_END_ELLIPSIS.
const ELLIPSIS: u32 = 32768;
/// Color of the window's close button under the pointer.
const CLOSE_HOT: u32 = 0xC42B1C;

/// The window's main areas. Worked out again on every paint and resize.
#[derive(Clone, Copy, Debug, Default)]
pub struct Geo {
    pub title: R,
    pub cmd: R,
    pub content: R,
    pub status: R,
    /// Editor pane. Without a preview this is the centered text column.
    pub editor: R,
    /// Preview pane. Empty when the preview is off.
    pub preview: R,
    /// The 1 px line between editor and preview. Empty when the preview is off.
    pub divider: R,
}

/// Works out the areas for a client of `w` x `h`. `bars` = the command bar is shown (not in Settings). `split` = the
/// editor's width in percent with a preview (20..=80). `compact` = a 38 px title bar that also holds the menus and
/// format buttons; there is no separate command bar.
pub fn layout(w: i32, h: i32, dpi: u32, bars: bool, status: bool, preview: bool, split: i32, compact: bool) -> Geo {
    let p = |v: i32| px(dpi, v);
    // Classic mode: a taller tab bar, so that tabs are easy to see, and a lower menu bar below it.
    let tb = if compact { p(38) } else { p(44) };
    let cb = if bars && !compact { p(30) } else { 0 };
    let sb = if bars && status { p(24) } else { 0 };
    let content = R::new(0, tb + cb, w, (h - sb).max(tb + cb));
    let (editor, pv, div) = if preview {
        let sx = content.l + content.w() * split.clamp(20, 80) / 100;
        (
            R::new(content.l, content.t, sx, content.b),
            R::new(sx + 1, content.t, content.r, content.b),
            R::new(sx, content.t, sx + 1, content.b),
        )
    } else {
        let cw = content.w().min(p(980));
        let l = content.l + (content.w() - cw) / 2;
        (R::new(l, content.t, l + cw, content.b), R::default(), R::default())
    };
    Geo {
        title: R::new(0, 0, w, tb),
        cmd: R::new(0, tb, w, tb + cb),
        content,
        status: R::new(0, h - sb, w, h),
        editor,
        preview: pv,
        divider: div,
    }
}

/// A square with side `s`, centered in `r`.
fn sq(r: R, s: i32) -> R {
    let cx = (r.l + r.r) / 2;
    let cy = (r.t + r.b) / 2;
    R::at(cx - s / 2, cy - s / 2, s, s)
}

/// Rounded background of the button under the pointer.
fn hover_fill(cx: &Ctx, r: R, on: bool, c: u32) {
    if on {
        cx.cv.round(r, px(cx.dpi, 6), c);
    }
}

/// Title bar: icon, app name, tabs, the "+" button and the window buttons. `tabs` holds the label of each tab (with
/// its unsaved mark). `active` = index of the active tab. `cmd` = `Some(mode)` when the commands (menus, format,
/// mode) are shown inside this bar (compact mode).
/// `drag_float`: `Some((tab_idx, float_left_x))` when a tab is being dragged 1:1 in Phase 1 Reorder (drawn last on top).
/// `slide_off`: per-tab horizontal smooth slide offsets in px for neighboring tabs.
/// Returns `(tx0, tx1, tw)` so live tab drag math stays 100% aligned with the rendered strip.
pub fn paint_title(
    cx: &mut Ctx,
    t: R,
    face: &str,
    mono: &str,
    base: i32,
    tabs: &[String],
    active: usize,
    hover: Option<Hit>,
    zoomed: bool,
    cmd: Option<u8>,
    numbers: bool,
    drag_float: Option<(usize, i32)>,
    slide_off: &[f32],
) -> (i32, i32, i32) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    cx.cv.fill(t, th.title);
    cx.hit(t, Hit::Caption);

    let logo = R::at(p(12), (t.h() - p(20)) / 2, p(20), p(20));
    cx.cv.app_icon(logo);
    let f_name = cx.font(face, base, 600, false);
    let name_w = cx.cv.width(f_name, "Notepad");
    cx.cv.text_box(f_name, R::new(p(40), t.t, p(40) + name_w + p(8), t.b), "Notepad", th.text, LEFT_VC);

    let cap = p(46);
    let mut tx0 = p(128);
    if let Some(mode) = cmd {
        let x0 = p(40) + name_w + p(16);
        let end = paint_cmd(cx, t, x0, face, mono, base, mode, hover, true, numbers);
        tx0 = end + p(12);
    }
    let tx1 = (t.r - cap * 3 - p(40)).max(tx0 + p(64));
    let n = tabs.len().max(1) as i32;
    let tw = ((tx1 - tx0) / n).clamp(p(64), p(180));
    let f_tab = cx.font(face, base, 400, false);

    let draw_one_tab = |cx: &mut Ctx, i: usize, x: i32, lifted: bool| {
        let label = &tabs[i];
        let top_y = if lifted { p(4) } else { p(6) };
        let r = R::at(x, top_y, tw - p(2), t.h() - top_y);
        let on = i == active;
        let fill = if on || lifted {
            th.tab_on
        } else if hover == Some(Hit::Tab(i)) {
            th.hover
        } else {
            th.tab_off
        };
        if lifted {
            // Subtle elevated outline so the floating 1:1 dragged tab pops cleanly over neighbors.
            cx.cv.round(R::new(r.l - 1, r.t - 1, r.r + 1, r.b), p(9), th.accent);
        }
        cx.cv.round(r, p(8), fill);
        cx.cv.fill(R::new(r.l, r.b - p(8), r.r, r.b), fill);
        cx.hit(r, Hit::Tab(i));
        let fg = if on || lifted { th.text } else { th.muted };
        cx.cv.text_box(f_tab, R::new(r.l + p(12), r.t, r.r - p(28), r.b), label, fg, LEFT_VC | ELLIPSIS);
        let xb = sq(R::at(r.r - p(24), r.t, p(24), r.h()), p(10));
        if hover == Some(Hit::TabClose(i)) && !lifted {
            cx.cv.round(sq(xb, p(18)), p(4), th.hover);
        }
        icons::draw(&cx.cv, Kind::Close, xb, fg);
        cx.hit(R::at(r.r - p(26), r.t, p(26), r.h()), Hit::TabClose(i));
    };

    // Pass 1: draw non-dragged tabs at their animated slot positions.
    for i in 0..tabs.len() {
        if drag_float.is_some_and(|(di, _)| di == i) {
            continue;
        }
        let off = slide_off.get(i).copied().unwrap_or(0.0).round() as i32;
        draw_one_tab(cx, i, tx0 + i as i32 * tw + off, false);
    }

    let plus_x = tx0 + tabs.len() as i32 * tw;
    let plus = R::new(plus_x + p(4), p(8), plus_x + p(40), t.h() - p(8));
    hover_fill(cx, plus, hover == Some(Hit::NewTab), th.hover);
    icons::draw(&cx.cv, Kind::Plus, sq(plus, p(12)), th.text);
    cx.hit(plus, Hit::NewTab);

    // Pass 2: draw the actively dragged tab LAST on top of Z-order following the cursor 1:1.
    if let Some((di, fx)) = drag_float {
        if di < tabs.len() {
            let clamped = fx.clamp(tx0, (tx1 - tw).max(tx0));
            draw_one_tab(cx, di, clamped, true);
        }
    }

    // Unified caption buttons: Minimize turns amber-orange (`#FEBC2E`) and Maximize/Restore turns
    // green (`#28C840`) over a classic translucent Windows hover box; Close uses `#C42B1C` + white `×`.
    let mn = R::new(t.r - cap * 3, t.t, t.r - cap * 2, t.b);
    let mx = R::new(t.r - cap * 2, t.t, t.r - cap, t.b);
    let cl = R::new(t.r - cap, t.t, t.r, t.b);
    let ic = p(10);
    let is_dark = ((th.title >> 16) & 0xFF) < 128;
    let soft_hot = if is_dark { mix(th.title, 0xFFFFFF, 26) } else { mix(th.title, 0x000000, 15) };
    let pack = |(r, g, b): (u8, u8, u8)| ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    let min_hot = hover == Some(Hit::Min);
    let max_hot = hover == Some(Hit::Max);
    let cls_hot = hover == Some(Hit::Close);
    if min_hot {
        cx.cv.fill(mn, soft_hot);
    }
    if max_hot {
        cx.cv.fill(mx, soft_hot);
    }
    if cls_hot {
        cx.cv.fill(cl, CLOSE_HOT);
    }
    let min_col = if min_hot { pack(aether_ui::caption::MIN_HOVER_RGB) } else { th.text };
    let max_col = if max_hot { pack(aether_ui::caption::MAX_HOVER_RGB) } else { th.text };
    let cls_col = if cls_hot { 0xFFFFFF } else { th.text };
    icons::draw(&cx.cv, Kind::Min, sq(mn, ic), min_col);
    icons::draw(&cx.cv, if zoomed { Kind::Restore } else { Kind::Max }, sq(mx, ic), max_col);
    icons::draw(&cx.cv, Kind::Close, sq(cl, ic), cls_col);
    cx.hit(mn, Hit::Min);
    cx.hit(mx, Hit::Max);
    cx.hit(cl, Hit::Close);
    (tx0, tx1, tw)
}

/// The commands: menus with icons (File, Edit, View), format buttons, mode button and gear. The caller draws the
/// background. `r` gives height and vertical position. Starts at `x0`. `inline_gear` = the gear follows right after
/// the mode button (compact mode); otherwise it is at the right edge of `r`. Gives the x after the last element.
/// `mono` = font of the `</>` button. `mode`: 0 editor, 1 preview, 2 split. The mode button shows the current mode; a
/// click goes to the next.
pub fn paint_cmd(
    cx: &mut Ctx,
    r: R,
    x0: i32,
    face: &str,
    mono: &str,
    base: i32,
    mode: u8,
    hover: Option<Hit>,
    inline_gear: bool,
    numbers: bool,
) -> i32 {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    let f = cx.font(face, base, 400, false);
    let by = r.t + p(4);
    let bh = r.h() - p(8);

    let items = ["File", "Edit", "View", "Insert"];
    let mut x = x0;
    for (i, label) in items.iter().enumerate() {
        let b = R::at(x, by, p(20) + cx.cv.width(f, label), bh);
        hover_fill(cx, b, hover == Some(Hit::Menu(i as u8)), th.hover);
        cx.cv.text_box(f, b, label, th.text, CENTER_VC);
        cx.hit(b, Hit::Menu(i as u8));
        x = b.r + p(2);
    }

    x += p(8);
    cx.cv.fill(R::at(x, r.t + p(9), 1, r.h() - p(18)), th.line);
    x += p(9);
    let f_b = cx.font(face, base, 700, false);
    let f_i = cx.font(face, base, 400, true);
    let f_h = cx.font(face, base, 600, false);
    let f_c = cx.font(mono, base - 1, 400, false);
    let fmts: [(&str, HFONT); 7] = [("B", f_b), ("I", f_i), ("H", f_h), ("</>", f_c), ("[]", f_c), ("~~", f_c), ("\u{2022}", f_b)];
    for (i, (label, font)) in fmts.iter().enumerate() {
        let b = R::at(x, by, p(32), bh);
        hover_fill(cx, b, hover == Some(Hit::Fmt(i as u8)), th.hover);
        cx.cv.text_box(*font, b, label, th.text, CENTER_VC);
        cx.hit(b, Hit::Fmt(i as u8));
        x = b.r + p(2);
    }

    // The view mode button: icon and name of the current mode, right after the format buttons.
    x += p(6);
    cx.cv.fill(R::at(x, r.t + p(9), 1, r.h() - p(18)), th.line);
    x += p(8);
    let (kind, label) = match mode {
        1 => (Kind::Eye, "Preview"),
        2 => (Kind::Split, "Split View"),
        _ => (Kind::Pencil, "Editor"),
    };
    let on = mode != 0;
    let split = R::at(x, by, p(40) + cx.cv.width(f, label), bh);
    if on {
        cx.cv.round(split, p(6), mix(th.bar, th.accent, 80));
    } else {
        hover_fill(cx, split, hover == Some(Hit::Split), th.hover);
    }
    let fg = if on { th.accent } else { th.text };
    icons::draw(&cx.cv, kind, sq(R::at(split.l + p(8), by, p(18), bh), p(16)), fg);
    cx.cv.text_box(f, R::new(split.l + p(32), by, split.r, by + bh), label, fg, LEFT_VC);
    cx.hit(split, Hit::Split);
    // The line number button: only an icon, in the accent color while line numbers are on.
    let lines = R::at(split.r + p(4), by, p(32), bh);
    hover_fill(cx, lines, hover == Some(Hit::Lines), th.hover);
    let lc = if numbers { th.accent } else { th.muted };
    icons::draw(&cx.cv, Kind::Lines, sq(R::at(lines.l + p(8), by, p(18), bh), p(16)), lc);
    cx.hit(lines, Hit::Lines);
    let gear = if inline_gear {
        R::at(lines.r + p(4), by, p(32), bh)
    } else {
        R::new(r.r - p(44), by, r.r - p(8), by + bh)
    };
    hover_fill(cx, gear, hover == Some(Hit::Settings), th.hover);
    icons::draw(&cx.cv, Kind::Gear, sq(gear, p(16)), th.muted);
    cx.hit(gear, Hit::Settings);
    if inline_gear {
        gear.r
    } else {
        split.r
    }
}

/// Status bar: text aligned to the right.
pub fn paint_status(cx: &mut Ctx, r: R, face: &str, base: i32, text: &str) {
    let th = cx.th;
    cx.cv.fill(r, th.status);
    let f = cx.font(face, base - 1, 400, false);
    cx.cv.text_box(f, R::new(r.l, r.t, r.r - px(cx.dpi, 14), r.b), text, th.muted, RIGHT_VC);
}

/// Number of words in the document: runs of characters without spaces.
pub fn word_count(lines: &[String]) -> usize {
    lines.iter().map(|l| l.split_whitespace().count()).sum()
}

/// Status bar: `N words · Ln Y, Col Z · 100% · UTF-8 · CRLF · Markdown`. `ln` and `col` start at 0.
pub fn status_text(words: usize, ln: usize, col: usize, d: &crate::notepad::doc::Doc, zoom: u32) -> String {
    format!(
        "{} {} \u{b7} Ln {}, Col {} \u{b7} {}% \u{b7} {} \u{b7} {} \u{b7} {}",
        words,
        if words == 1 { "word" } else { "words" },
        ln + 1,
        col + 1,
        zoom,
        d.enc.label(),
        d.eol.label(),
        if d.is_markdown() { "Markdown" } else { "Text" }
    )
}
