//! Title bar (icon, tabs, window buttons), command bar with icons, tooltips, and interactive status bar.
//! `layout` divides the client area. Every part registers its own hits.

use crate::notepad::gfx::{mix, px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind};

/// DrawText flags: left, vertically centered, one line, no '&' prefix.
const LEFT_VC: u32 = 4 | 32 | 2048;
/// DrawText flags: centered both ways, one line.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;
/// Flag DT_END_ELLIPSIS.
const ELLIPSIS: u32 = 32768;

/// The window's main areas. Worked out again on every paint and resize.
#[derive(Clone, Copy, Debug, Default)]
pub struct Geo {
    pub title: R,
    pub cmd: R,
    pub content: R,
    pub status: R,
    /// Editor pane. Always spans the full viewport width in single-editor mode so the vertical scrollbar
    /// stays pinned to the far-right window edge; centered reading measure is applied inside `editor.rs`.
    pub editor: R,
    /// Preview pane. Empty when the preview is off.
    pub preview: R,
    /// The 1 px line between editor and preview. Empty when the preview is off.
    pub divider: R,
}

/// Interactive status bar payload.
pub struct StatusInfo<'a> {
    pub has_doc: bool,
    pub trouble: Option<&'a str>,
    pub words: usize,
    pub sel_words: usize,
    pub sel_chars: usize,
    pub ln: usize,
    pub col: usize,
    pub zoom: u32,
    pub enc: &'static str,
    pub eol: &'static str,
    pub syntax: &'static str,
}

/// Works out the areas for a client of `w` x `h`. `bars` = the command bar is shown (not in Settings). `split` = the
/// editor's width in percent with a preview (20..=80). `compact` = a 38 px title bar that also holds the menus and
/// format buttons; there is no separate command bar.
pub fn layout(w: i32, h: i32, dpi: u32, bars: bool, status: bool, preview: bool, split: i32, compact: bool) -> Geo {
    let p = |v: i32| px(dpi, v);
    let tb = if compact { p(38) } else { p(44) };
    let cb = if bars && !compact { p(32) } else { 0 };
    let sb = if bars && status { p(26) } else { 0 };
    let content = R::new(0, tb + cb, w, (h - sb).max(tb + cb));
    let (editor, pv, div) = if preview {
        let sx = content.l + content.w() * split.clamp(20, 80) / 100;
        (
            R::new(content.l, content.t, sx, content.b),
            R::new(sx + 1, content.t, content.r, content.b),
            R::new(sx, content.t, sx + 1, content.b),
        )
    } else {
        // Full viewport width so the scrollbar sits flush at the right edge of the window.
        (content, R::default(), R::default())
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

/// Rendered tab strip geometry returned by `paint_title` for accurate scroll and drag math.
#[derive(Clone, Copy, Debug, Default)]
pub struct TabStripGeom {
    pub x0: i32,
    pub x1: i32,
    pub tw: i32,
    pub scroll: i32,
    pub max_scroll: i32,
}

fn clip_rect(a: R, b: R) -> Option<R> {
    let r = R::new(a.l.max(b.l), a.t.max(b.t), a.r.min(b.r), a.b.min(b.b));
    (r.w() > 0 && r.h() > 0).then_some(r)
}

/// Title bar: app icon (without static "Notepad" text for a roomier tab strip), horizontally scrollable tabs,
/// "+" button, and window buttons.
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
    tab_scroll: i32,
    tab_follow: bool,
) -> TabStripGeom {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    cx.cv.fill(t, th.title);
    cx.hit(t, Hit::Caption);

    let logo = R::at(p(12), (t.h() - p(20)) / 2, p(20), p(20));
    cx.cv.app_icon(logo);

    let cap = p(46);
    let mut raw_x0 = p(42);
    if let Some(mode) = cmd {
        let end = paint_cmd(cx, t, p(40), face, mono, base, mode, hover, true, numbers);
        raw_x0 = end + p(10);
    }
    let plus_w = p(34);
    let raw_x1 = (t.r - cap * 3 - plus_w - p(10)).max(raw_x0 + p(72));
    let min_tw = p(116);
    let max_tw = p(200);
    let n = tabs.len().max(1) as i32;
    let avail = (raw_x1 - raw_x0).max(p(64));
    let overflow = tabs.len() as i32 * min_tw > avail;

    let btn_w = p(24);
    let (tx0, tx1, tw) = if overflow {
        let l = raw_x0 + btn_w + p(2);
        let r = (raw_x1 - btn_w - p(2)).max(l + p(48));
        (l, r, min_tw)
    } else {
        let tw = (avail / n).clamp(min_tw.min(avail), max_tw);
        (raw_x0, raw_x1, tw)
    };
    let strip_w = (tx1 - tx0).max(1);
    let total_w = tabs.len() as i32 * tw;
    let max_scroll = (total_w - strip_w).max(0);
    let mut scroll = tab_scroll.clamp(0, max_scroll);
    if tab_follow && active < tabs.len() && max_scroll > 0 {
        let tab_l = active as i32 * tw;
        let tab_r = tab_l + tw;
        if tab_l < scroll {
            scroll = tab_l;
        } else if tab_r > scroll + strip_w {
            scroll = (tab_r - strip_w).min(max_scroll);
        }
    }

    let f_tab = cx.font(face, base, 400, false);
    let strip_clip = R::new(tx0, t.t, tx1, t.b);

    let draw_one_tab = |cx: &mut Ctx, i: usize, x: i32, lifted: bool| {
        let label = &tabs[i];
        let top_y = if lifted { p(4) } else { p(6) };
        let r = R::at(x, top_y, tw - p(2), t.h() - top_y);
        if r.r <= strip_clip.l || r.l >= strip_clip.r {
            return;
        }
        let on = i == active;
        let fill = if on || lifted {
            th.tab_on
        } else if hover == Some(Hit::Tab(i)) {
            th.hover
        } else {
            th.tab_off
        };
        if lifted {
            cx.cv.round(R::new(r.l - 1, r.t - 1, r.r + 1, r.b), p(9), th.accent);
        }
        cx.cv.round(r, p(8), fill);
        cx.cv.fill(R::new(r.l, r.b - p(8), r.r, r.b), fill);
        if let Some(hr) = clip_rect(r, strip_clip) {
            cx.hit(hr, Hit::Tab(i));
        }
        let fg = if on || lifted { th.text } else { th.muted };
        cx.cv.text_box(f_tab, R::new(r.l + p(12), r.t, r.r - p(28), r.b), label, fg, LEFT_VC | ELLIPSIS);
        let xb = sq(R::at(r.r - p(24), r.t, p(24), r.h()), p(10));
        if hover == Some(Hit::TabClose(i)) && !lifted {
            cx.cv.round(sq(xb, p(18)), p(4), th.hover);
        }
        icons::draw(&cx.cv, Kind::Close, xb, fg);
        let close_r = R::at(r.r - p(26), r.t, p(26), r.h());
        if let Some(cr) = clip_rect(close_r, strip_clip) {
            cx.hit(cr, Hit::TabClose(i));
        }
    };

    // Clip all tabs strictly inside the horizontal tab viewport so overflow never overlaps chrome controls.
    cx.cv.clip(strip_clip);

    // Pass 1: draw non-dragged tabs at their scrolled + animated slot positions.
    for i in 0..tabs.len() {
        if drag_float.is_some_and(|(di, _)| di == i) {
            continue;
        }
        let off = slide_off.get(i).copied().unwrap_or(0.0).round() as i32;
        draw_one_tab(cx, i, tx0 + i as i32 * tw - scroll + off, false);
    }

    // Pass 2: draw the actively dragged tab LAST on top of Z-order following the cursor 1:1.
    if let Some((di, fx)) = drag_float {
        if di < tabs.len() {
            let clamped = fx.clamp(tx0, (tx1 - tw).max(tx0));
            draw_one_tab(cx, di, clamped, true);
        }
    }

    cx.cv.unclip();

    // Overflow horizontal scroll buttons + subtle edge separators when tabs exceed available width.
    let plus_l = if overflow {
        let can_left = scroll > 0;
        let can_right = scroll < max_scroll;
        let lbtn = R::new(raw_x0, p(7), raw_x0 + btn_w, t.h() - p(7));
        let rbtn = R::new(raw_x1 - btn_w, p(7), raw_x1, t.h() - p(7));

        if can_left {
            hover_fill(cx, lbtn, hover == Some(Hit::TabScrollLeft), th.hover);
            cx.cv.fill(R::new(tx0, p(10), tx0 + 1, t.h() - p(10)), th.line);
        }
        let lfg = if can_left { th.text } else { mix(th.muted, th.title, 140) };
        icons::draw(&cx.cv, Kind::Left, sq(lbtn, p(11)), lfg);
        if can_left {
            cx.hit(lbtn, Hit::TabScrollLeft);
        }

        if can_right {
            hover_fill(cx, rbtn, hover == Some(Hit::TabScrollRight), th.hover);
            cx.cv.fill(R::new(tx1 - 1, p(10), tx1, t.h() - p(10)), th.line);
        }
        let rfg = if can_right { th.text } else { mix(th.muted, th.title, 140) };
        icons::draw(&cx.cv, Kind::Right, sq(rbtn, p(11)), rfg);
        if can_right {
            cx.hit(rbtn, Hit::TabScrollRight);
        }

        raw_x1 + p(4)
    } else {
        tx0 + total_w + p(4)
    };

    let plus = R::new(plus_l, p(8), plus_l + plus_w, t.h() - p(8));
    hover_fill(cx, plus, hover == Some(Hit::NewTab), th.hover);
    icons::draw(&cx.cv, Kind::Plus, sq(plus, p(12)), th.text);
    cx.hit(plus, Hit::NewTab);

    // Unified caption buttons.
    let mn = R::new(t.r - cap * 3, t.t, t.r - cap * 2, t.b);
    let mx = R::new(t.r - cap * 2, t.t, t.r - cap, t.b);
    let cl = R::new(t.r - cap, t.t, t.r, t.b);
    let ic = p(10);
    let is_dark = ((th.title >> 16) & 0xFF) < 128;
    let soft = (aether_ui::caption::soft_hover(is_dark) * 255.0).round() as u32;
    let soft_hot = mix(th.title, if is_dark { 0xFFFFFF } else { 0x000000 }, soft);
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
        cx.cv.fill(cl, pack(aether_ui::caption::CLOSE_HOVER_RGB));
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
    TabStripGeom { x0: tx0, x1: tx1, tw, scroll, max_scroll }
}

/// Command bar with 3 distinct groups separated by 1px vertical dividers:
/// Menu (File Edit View Insert) | Format (uniform vector icons) | Mode (Edit | Split | Preview) & Outline + Settings.
/// `mode`: 0 Edit, 1 Preview, 2 Split.
pub fn paint_cmd(
    cx: &mut Ctx,
    r: R,
    x0: i32,
    face: &str,
    _mono: &str,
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
    let fs = cx.font(face, (base - 1).max(7), 500, false);
    let by = r.t + p(4);
    let bh = r.h() - p(8);

    // Group 1: Menus
    let items = ["File", "Edit", "View", "Insert"];
    let mut x = x0;
    for (i, label) in items.iter().enumerate() {
        let b = R::at(x, by, p(18) + cx.cv.width(f, label), bh);
        hover_fill(cx, b, hover == Some(Hit::Menu(i as u8)), th.hover);
        cx.cv.text_box(f, b, label, th.text, CENTER_VC);
        cx.hit(b, Hit::Menu(i as u8));
        x = b.r + p(2);
    }

    // 1px vertical divider between Menu and Format
    x += p(6);
    cx.cv.fill(R::at(x, r.t + p(8), 1, r.h() - p(16)), th.line);
    x += p(7);

    // Group 2: Uniform vector Format icons
    const FMT_ICONS: [Kind; 7] = [
        Kind::Bold,
        Kind::Italic,
        Kind::Heading,
        Kind::Code,
        Kind::Checklist,
        Kind::Strike,
        Kind::BulletList,
    ];
    let ic = p(15);
    let bw = p(28);
    for (i, kind) in FMT_ICONS.iter().enumerate() {
        let b = R::at(x, by, bw, bh);
        let hot = hover == Some(Hit::Fmt(i as u8));
        hover_fill(cx, b, hot, th.hover);
        let col = if hot { th.text } else { mix(th.text, th.muted, 45) };
        icons::draw(&cx.cv, *kind, sq(b, ic), col);
        cx.hit(b, Hit::Fmt(i as u8));
        x = b.r + p(2);
    }

    // 1px vertical divider between Format and Mode/Outline
    x += p(6);
    cx.cv.fill(R::at(x, r.t + p(8), 1, r.h() - p(16)), th.line);
    x += p(7);

    // Group 3: Compact segmented control (Edit | Split | Preview)
    let active_seg: u8 = match mode {
        2 => 1, // Split
        1 => 2, // Preview
        _ => 0, // Edit
    };
    let seg_labels: [(u8, &str, Kind); 3] = [
        (0, "Edit", Kind::Pencil),
        (1, "Split", Kind::Split),
        (2, "Preview", Kind::Eye),
    ];
    let seg_pad = p(2);
    let seg_h = bh;
    let mut seg_widths = [0i32; 3];
    let mut seg_total = seg_pad * 2;
    for (i, (_, lab, _)) in seg_labels.iter().enumerate() {
        let w = if inline_gear {
            p(26)
        } else {
            p(14) + cx.cv.width(fs, lab)
        };
        seg_widths[i] = w;
        seg_total += w;
    }
    let seg_box = R::at(x, by, seg_total, seg_h);
    cx.cv.round(seg_box, p(6), mix(th.bar, th.editor_bg, 90));
    cx.cv.round_frame(seg_box, p(6), th.line);
    let mut sx = seg_box.l + seg_pad;
    for (i, (vm, lab, kind)) in seg_labels.iter().enumerate() {
        let sr = R::at(sx, seg_box.t + seg_pad, seg_widths[i], seg_h - seg_pad * 2);
        let on = *vm == active_seg;
        let hot = hover == Some(Hit::ViewMode(*vm));
        if on {
            cx.cv.round(sr, p(5), mix(th.bar, th.accent, 85));
        } else if hot {
            cx.cv.round(sr, p(5), th.hover);
        }
        let col = if on { th.accent } else if hot { th.text } else { th.muted };
        if inline_gear {
            icons::draw(&cx.cv, *kind, sq(sr, p(13)), col);
        } else {
            cx.cv.text_box(fs, sr, lab, col, CENTER_VC);
        }
        cx.hit(sr, Hit::ViewMode(*vm));
        sx = sr.r;
    }
    x = seg_box.r + p(6);

    // Outline (Table of contents) button
    let outline_r = if inline_gear {
        R::at(x, by, p(28), bh)
    } else {
        R::at(x, by, p(34) + cx.cv.width(fs, "Outline"), bh)
    };
    let out_hot = hover == Some(Hit::Outline);
    hover_fill(cx, outline_r, out_hot, th.hover);
    let out_col = if out_hot { th.text } else { th.muted };
    if inline_gear {
        icons::draw(&cx.cv, Kind::Outline, sq(outline_r, p(14)), out_col);
    } else {
        icons::draw(&cx.cv, Kind::Outline, sq(R::at(outline_r.l + p(7), by, p(16), bh), p(14)), out_col);
        cx.cv.text_box(fs, R::new(outline_r.l + p(26), by, outline_r.r - p(4), by + bh), "Outline", out_col, LEFT_VC);
    }
    cx.hit(outline_r, Hit::Outline);
    x = outline_r.r + p(3);

    // Line numbers toggle button
    let lines = R::at(x, by, p(28), bh);
    hover_fill(cx, lines, hover == Some(Hit::Lines), th.hover);
    let lc = if numbers { th.accent } else { th.muted };
    icons::draw(&cx.cv, Kind::Lines, sq(lines, p(15)), lc);
    cx.hit(lines, Hit::Lines);

    // Settings button with bold gear cogwheel + clear "Settings" pill in classic bar.
    let gear_hot = hover == Some(Hit::Settings);
    let gear = if inline_gear {
        let g = R::at(lines.r + p(4), by, p(30), bh);
        if gear_hot {
            cx.cv.round(g, p(6), th.hover);
        }
        icons::draw(&cx.cv, Kind::Gear, sq(g, p(16)), if gear_hot { th.accent } else { th.text });
        cx.hit(g, Hit::Settings);
        g
    } else {
        let gw = p(34) + cx.cv.width(fs, "Settings");
        let g = R::new(r.r - p(10) - gw, by, r.r - p(10), by + bh);
        let bg = if gear_hot { mix(th.bar, th.accent, 60) } else { mix(th.bar, th.editor_bg, 65) };
        cx.cv.round(g, p(6), bg);
        cx.cv.round_frame(g, p(6), if gear_hot { th.accent } else { th.line });
        let fg = if gear_hot { th.accent } else { th.text };
        icons::draw(&cx.cv, Kind::Gear, sq(R::at(g.l + p(7), by, p(18), bh), p(16)), fg);
        cx.cv.text_box(fs, R::new(g.l + p(27), by, g.r - p(6), by + bh), "Settings", fg, LEFT_VC);
        cx.hit(g, Hit::Settings);
        g
    };

    if inline_gear {
        gear.r
    } else {
        lines.r
    }
}

/// Interactive status bar: word/selection count & cursor position on the left;
/// clickable Zoom %, Encoding, Line Ending, and Syntax Mode buttons on the right.
pub fn paint_status(cx: &mut Ctx, r: R, face: &str, base: i32, info: &StatusInfo, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    cx.cv.fill(r, th.status);
    cx.cv.fill(R::new(r.l, r.t, r.r, r.t + 1), mix(th.status, th.line, 120));
    let f = cx.font(face, (base - 1).max(7), 400, false);

    // Right side clickable items (right to left)
    let mut right = r.r - p(8);
    if info.has_doc {
        let zoom_s = format!("{}%", info.zoom);
        let items: [(u8, &str); 4] = [
            (3, info.syntax),
            (2, info.eol),
            (1, info.enc),
            (0, &zoom_s),
        ];
        for (idx, (id, label)) in items.iter().enumerate() {
            let tw = cx.cv.width(f, label) + p(14);
            let br = R::new(right - tw, r.t + p(3), right, r.b - p(2));
            let h = Hit::Status(*id);
            let hot = hover == Some(h);
            if hot {
                cx.cv.round(br, p(4), th.hover);
            }
            cx.cv.text_box(f, br, label, if hot { th.text } else { th.muted }, CENTER_VC);
            cx.hit(br, h);
            right = br.l - p(2);
            if idx + 1 < items.len() {
                cx.cv.fill(R::at(right - p(2), r.t + p(7), 1, r.h() - p(14)), mix(th.status, th.line, 160));
                right -= p(5);
            }
        }
    }

    // Left side info: trouble notice or words + selection + cursor position
    let left_text = if let Some(why) = info.trouble {
        format!("Not saved: {}", crate::lang::keep(why))
    } else if !info.has_doc {
        "Ready".to_string()
    } else if info.sel_chars > 0 {
        format!(
            "{} {} \u{b7} {} sel ({} {}) \u{b7} Ln {}, Col {}",
            info.words,
            if info.words == 1 { "word" } else { "words" },
            info.sel_words,
            info.sel_chars,
            if info.sel_chars == 1 { "char" } else { "chars" },
            info.ln + 1,
            info.col + 1,
        )
    } else {
        format!(
            "{} {} \u{b7} Ln {}, Col {}",
            info.words,
            if info.words == 1 { "word" } else { "words" },
            info.ln + 1,
            info.col + 1,
        )
    };
    let lr = R::new(r.l + p(12), r.t, (right - p(10)).max(r.l + p(12)), r.b);
    cx.cv.text_box(f, lr, &left_text, th.muted, LEFT_VC | ELLIPSIS);
}

/// Tooltip hint text for hovered toolbar / status bar / find controls.
pub fn tooltip_text(hit: Hit) -> Option<&'static str> {
    Some(match hit {
        Hit::Fmt(0) => "Bold (Ctrl+B)",
        Hit::Fmt(1) => "Italic (Ctrl+I)",
        Hit::Fmt(2) => "Heading",
        Hit::Fmt(3) => "Inline code (Ctrl+E)",
        Hit::Fmt(4) => "Checklist (Ctrl+Shift+L)",
        Hit::Fmt(5) => "Strikethrough (Ctrl+Shift+X)",
        Hit::Fmt(6) => "Bullet list",
        Hit::ViewMode(0) => "Edit mode",
        Hit::ViewMode(1) => "Split view (Ctrl+Shift+M)",
        Hit::ViewMode(2) => "Preview mode",
        Hit::Outline => "Outline / Table of contents",
        Hit::Lines => "Toggle line numbers",
        Hit::Settings => "Settings (Ctrl+,)",
        Hit::NewTab => "New tab (Ctrl+N)",
        Hit::Status(0) => "Click to change zoom (Ctrl+0 reset)",
        Hit::Status(1) => "Click to switch encoding",
        Hit::Status(2) => "Click to toggle CRLF / LF",
        Hit::Status(3) => "Click to toggle Markdown / Text",
        Hit::Find(8) => "Match case",
        Hit::Find(9) => "Whole word",
        Hit::Find(10) => "Regular expression",
        _ => return None,
    })
}

/// Draws a crisp floating tooltip near the hovered control.
pub fn paint_tooltip(cx: &mut Ctx, bounds: R, hits: &[(R, Hit)], hover: Option<Hit>, face: &str, base: i32) {
    let Some(h) = hover else { return };
    let Some(text) = tooltip_text(h) else { return };
    let Some(&(anchor, _)) = hits.iter().rev().find(|(_, hit)| *hit == h) else { return };
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    let f = cx.font(face, (base - 1).max(7), 400, false);
    let tw = cx.cv.width(f, text) + p(16);
    let th_h = p(24);
    let gap = p(6);
    let mut x = (anchor.l + anchor.r - tw) / 2;
    x = x.clamp(bounds.l + p(8), (bounds.r - tw - p(8)).max(bounds.l + p(8)));
    let y = if anchor.b + gap + th_h <= bounds.b - p(4) {
        anchor.b + gap
    } else {
        (anchor.t - gap - th_h).max(bounds.t + p(4))
    };
    let box_r = R::at(x, y, tw, th_h);
    cx.cv.round(box_r, p(6), th.find_bg);
    cx.cv.round_frame(box_r, p(6), th.line);
    cx.cv.text_box(f, box_r, text, th.text, CENTER_VC);
}

/// Number of words in the document: runs of characters without spaces.
pub fn word_count(lines: &[String]) -> usize {
    lines.iter().map(|l| l.split_whitespace().count()).sum()
}
