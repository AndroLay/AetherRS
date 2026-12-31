//! Draws the window. All numbers are for a screen of 96 DPI; `Pen` makes them fit the real one, as the fonts do.

use windows::Win32::Graphics::Gdi::{DIB_RGB_COLORS, StretchDIBits};
use aether_core::uia::{Item, Role, id_of};
use windows_numerics::Matrix3x2;
use aether_shell_rt::drawing::{
    MEMDC, RT, TF_BS, TF_GLYPH_SM, TF_S, TF_XS, create_target, ensure_mem, fill_rr, glyph, offer, rf, rgba, stroke_rr, text,
};
use aether_shell_rt::mica::{mica_begin, surface};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::{PALETTE, Palette};
use aether_shell_rt::win::sf;
use crate::lang::{keep, tr};
use super::with;
use super::effects::now;
use super::state::{CARD, Entry, FILTERS, FOOT, Filter, Picture, STEP, TOP, WIDTH};

const GOLD: (i32, i32, i32) = (250, 204, 21);

type Font = std::cell::RefCell<Option<IDWriteTextFormat>>;

/// Draws in lengths for 96 DPI.
struct Pen(f32);

impl Pen {
    fn text(&self, s: &str, font: &Font, (l, t, r, b): (f32, f32, f32, f32), c: D2D1_COLOR_F, mul: f32) {
        let k = self.0;
        text(s, font.borrow().as_ref(), l * k, t * k, r * k, b * k, c, mul);
    }

    fn fill(&self, (l, t, r, b): (f32, f32, f32, f32), round: f32, c: D2D1_COLOR_F, mul: f32) {
        let k = self.0;
        fill_rr(l * k, t * k, r * k, b * k, round * k, c, mul);
    }

    fn frame(&self, (l, t, r, b): (f32, f32, f32, f32), round: f32, c: D2D1_COLOR_F, width: f32) {
        let k = self.0;
        stroke_rr(l * k, t * k, r * k, b * k, round * k, c, 1.0, width * k);
    }
}

/// What the window shows now, taken out so that the state is free while drawing.
struct Look {
    height: f32,
    scale: f32,
    query: String,
    filter: Filter,
    /// The cards on the screen: their place in the list, how far down they are, and what they show.
    cards: Vec<(usize, f32, Entry)>,
    selected: usize,
    hot: Option<usize>,
}

fn look() -> Look {
    with(|c| {
        let p = &c.panel;
        let cards = (0..p.shown.len()).filter_map(|k| {
            let y = k as i32 * STEP - p.scroll;
            let seen = y + CARD > 0 && y < p.view();
            seen.then(|| c.card(k).map(|e| (k, (TOP + y) as f32, e.clone()))).flatten()
        });
        Look {
            height: p.height as f32,
            scale: p.scale,
            query: p.query.clone(),
            filter: p.filter,
            cards: cards.collect(),
            selected: p.selected,
            hot: p.hot,
        }
    })
}

pub(super) fn paint(h: HWND) {
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: our own window; EndPaint follows below.
    let dc = unsafe { BeginPaint(h, &mut ps) };
    draw(h, dc);
    // SAFETY: pairs with BeginPaint.
    let _ = unsafe { EndPaint(h, &ps) };
}

fn draw(h: HWND, dc: HDC) {
    let (mut rc, mut wr) = (RECT::default(), RECT::default());
    // SAFETY: our own window; both rectangles live here.
    unsafe {
        let _ = GetClientRect(h, &mut rc);
        let _ = GetWindowRect(h, &mut wr);
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    ensure_mem(rc.right.max(1), rc.bottom.max(1));
    // SAFETY: MEMDC holds a bitmap at least this large.
    if unsafe { rt.BindDC(MEMDC.get(), &rc) }.is_err() {
        return;
    }
    let look = look();
    let p = *PALETTE.borrow();
    let pen = Pen(sf(1.0));
    // The fonts are those of the taskbar's screen; on a screen with another scale everything is drawn that much larger.
    let k = look.scale;
    let fit = Matrix3x2 { M11: k / pen.0, M22: k / pen.0, ..Default::default() };
    let list = (TOP as f32, look.height - FOOT as f32);
    // SAFETY: drawing calls on the shell's own target, between BeginDraw and EndDraw.
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&p.panel));
    }
    mica_begin(h, &wr);
    surface(0.0, 0.0, rc.right as f32, rc.bottom as f32, 0.0, p.panel);
    unsafe {
        rt.PushAxisAlignedClip(&rf(0.0, list.0 * k, rc.right as f32, list.1 * k), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        rt.SetTransform(&fit);
    }
    if look.cards.is_empty() {
        nothing(&pen, &look, &p);
    }
    let time = now();
    for (k, y, e) in &look.cards {
        card(&pen, *y, e, *k == look.selected, Some(*k) == look.hot, time, &p);
    }
    unsafe { rt.PopAxisAlignedClip() };
    head(&pen, &look, &p);
    foot(&pen, &look, &p);
    unsafe { rt.SetTransform(&Matrix3x2::identity()) };
    offer(h, || places(&look, k));
    // SAFETY: ends what BeginDraw began.
    if let Err(e) = unsafe { rt.EndDraw(None, None) } {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
        }
    }
    for (_, y, e) in &look.cards {
        if let Some(pic) = &e.clip.picture {
            thumbnail(pic, *y, list, k);
        }
    }
    // SAFETY: copies our bitmap to the window that is being painted.
    let _ = unsafe { BitBlt(dc, 0, 0, rc.right, rc.bottom, Some(MEMDC.get()), 0, 0, SRCCOPY) };
}

/// What can be used here, in pixels: `k` of them are one length for 96 DPI.
fn places(look: &Look, k: f32) -> Vec<Item> {
    let (w, end) = (WIDTH as f32, look.height - FOOT as f32);
    let item = |what: (u8, u64), role, l: f32, t: f32, r: f32, b: f32| Item::new(id_of(&what), role, [l * k, t * k, r * k, b * k]);
    let mut out = vec![
        item((0, 0), Role::Button, w - 122.0, 8.0, w - 42.0, 32.0),
        item((0, 1), Role::Button, w - 36.0, 8.0, w - 12.0, 32.0).called("Close"),
    ];
    for (i, (f, _, l, r)) in FILTERS.into_iter().enumerate() {
        out.push(item((1, i as u64), Role::Choice(look.filter == f), l as f32, 78.0, r as f32, 104.0));
    }
    for (n, y, e) in &look.cards {
        // Only what is seen of a card can be clicked.
        let (top, low) = (y.max(TOP as f32), (y + CARD as f32).min(end));
        let id = e.clip.id;
        out.push(Item { focused: *n == look.selected, ..item((2, id), Role::Button, 12.0, top, w - 12.0, low) });
        let (t, b) = (y + CARD as f32 - 26.0, y + CARD as f32 - 4.0);
        if t >= top && b <= low + 4.0 {
            out.push(item((3, id), Role::Switch(e.pinned), w - 66.0, t, w - 42.0, b).called("Pinned"));
            out.push(item((4, id), Role::Button, w - 36.0, t, w - 14.0, b).called("Delete"));
        }
    }
    out
}

fn head(pen: &Pen, look: &Look, p: &Palette) {
    let w = WIDTH as f32;
    pen.text("Clipboard", &TF_BS, (14.0, 8.0, w - 130.0, 34.0), p.text, 1.0);
    pen.fill((w - 122.0, 8.0, w - 42.0, 32.0), 7.0, p.chip, 0.9);
    pen.text("Clear all", &TF_XS, (w - 114.0, 8.0, w - 44.0, 32.0), p.text, 0.9);
    pen.fill((w - 36.0, 8.0, w - 12.0, 32.0), 7.0, p.chip, 0.75);
    pen.text("\u{00D7}", &TF_S, (w - 30.0, 8.0, w - 14.0, 32.0), p.sub, 1.0);

    let (search, typing) = ((12.0, 40.0, w - 12.0, 70.0), !look.query.is_empty());
    pen.fill(search, 9.0, p.chip, 0.95);
    pen.frame(search, 9.0, if typing { p.accent } else { p.line }, 1.0);
    let k = pen.0;
    glyph(0xE721, TF_GLYPH_SM.borrow().as_ref(), 26.0 * k, 55.0 * k, 8.0 * k, p.sub, 0.85);
    let inside = (40.0, 40.0, w - 18.0, 70.0);
    let typed = if typing { aether_shell_rt::drawing::measure_text(&look.query, TF_S.borrow().as_ref()) } else { 0.0 };
    aether_core::ime::here((inside.0 * k + typed).min(inside.2 * k), 45.0 * k, 65.0 * k);
    if typing {
        pen.text(keep(&format!("{}|", look.query)), &TF_S, inside, p.text, 1.0);
    } else {
        pen.text("Type to search clips, links, or notes...", &TF_XS, inside, p.sub, 0.85);
    }

    for (f, label, l, r) in FILTERS {
        let (on, l, r) = (look.filter == f, l as f32, r as f32);
        let (back, front) = if on { (p.accent, rgba(255, 255, 255, 1.0)) } else { (p.chip, p.sub) };
        pen.fill((l, 78.0, r, 104.0), 13.0, back, if on { 0.96 } else { 0.85 });
        pen.text(label, &TF_XS, (l + 10.0, 78.0, r - 4.0, 104.0), front, 1.0);
    }
}

fn nothing(pen: &Pen, look: &Look, p: &Palette) {
    let (w, top) = (WIDTH as f32, TOP as f32);
    pen.fill((12.0, top + 12.0, w - 12.0, top + 88.0), 11.0, p.chip, 0.65);
    let why = if look.query.is_empty() && look.filter == Filter::All {
        "Clipboard is empty. Copy text, links, or screenshots to see them here."
    } else {
        "No clips match your filter."
    };
    pen.text(why, &TF_S, (22.0, top + 20.0, w - 22.0, top + 80.0), p.sub, 1.0);
}

fn card(pen: &Pen, y: f32, e: &Entry, selected: bool, hot: bool, time: u64, p: &Palette) {
    let (w, end, clip) = (WIDTH as f32, y + CARD as f32, &*e.clip);
    let gold = rgba(GOLD.0, GOLD.1, GOLD.2, 1.0);
    let all = (12.0, y, w - 12.0, end);
    pen.fill(all, 11.0, if selected || hot { p.chip_hover } else { p.chip }, 0.92);
    pen.frame(all, 11.0, if selected { p.accent } else { p.line }, if selected { 1.4 } else { 1.0 });
    if e.pinned {
        pen.fill((14.0, y + 10.0, 17.5, end - 10.0), 2.0, gold, 0.95);
    }

    let size = if let Some(pic) = &clip.picture {
        pen.fill((22.0, y + 8.0, 112.0, end - 26.0), 6.0, p.track, 0.8);
        let name = format!("{} ({} \u{00D7} {})", tr("Image"), pic.w, pic.h);
        pen.text(keep(&name), &TF_BS, (122.0, y + 10.0, w - 22.0, y + 32.0), p.text, 1.0);
        pen.text("Click to paste", &TF_XS, (122.0, y + 30.0, w - 22.0, y + 48.0), p.sub, 0.85);
        format!("{}\u{00D7}{}", pic.w, pic.h)
    } else {
        let (first, second) = two_lines(&clip.text);
        pen.text(keep(&first), &TF_S, (24.0, y + 7.0, w - 22.0, y + 27.0), p.text, 1.0);
        pen.text(keep(&second), &TF_XS, (24.0, y + 27.0, w - 22.0, y + 46.0), p.sub, 0.9);
        pen.fill((w - 126.0, end - 24.0, w - 72.0, end - 6.0), 5.0, p.track, 0.7);
        pen.text("Plain", &TF_XS, (w - 116.0, end - 24.0, w - 74.0, end - 6.0), p.text, 0.85);
        tr(&format!("{} chars", clip.chars)).into_owned()
    };
    let since = ago(time.saturating_sub(clip.added));
    let about = format!("{} \u{00B7} {size} \u{00B7} {}", tr(clip.kind.label()), tr(&since));
    pen.text(keep(&about), &TF_XS, (24.0, end - 24.0, w - 134.0, end - 6.0), p.sub, 0.78);
    let (star, colour) = if e.pinned { ("\u{2605}", gold) } else { ("\u{2606}", p.sub) };
    pen.text(star, &TF_S, (w - 64.0, end - 26.0, w - 40.0, end - 4.0), colour, 1.0);
    pen.text("\u{00D7}", &TF_S, (w - 34.0, end - 26.0, w - 14.0, end - 4.0), p.sub, 0.85);
}

fn foot(pen: &Pen, look: &Look, p: &Palette) {
    let (w, top) = (WIDTH as f32, look.height - FOOT as f32);
    pen.fill((0.0, top, w, look.height), 0.0, p.chip, 0.55);
    let tip = "Enter: paste \u{00B7} Delete: remove \u{00B7} Kept in memory only";
    pen.text(tip, &TF_XS, (14.0, top + 4.0, w - 14.0, look.height), p.sub, 0.82);
}

/// The first two lines with text, or the first line in two parts.
fn two_lines(t: &str) -> (String, String) {
    let mut lines = t.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or("");
    let cut = |l: &str, skip| l.chars().skip(skip).take(64).collect();
    (cut(first, 0), lines.next().map_or_else(|| cut(first, 64), |l| cut(l, 0)))
}

fn ago(ms: u64) -> String {
    match ms / 1000 {
        ..45 => "Just now".into(),
        s @ 45..3600 => format!("{}m ago", s / 60),
        s => format!("{}h ago", s / 3600),
    }
}

/// Draws a picture into its card, once it is completely in the list. `Picture::check` made sure that the header doesn't
/// name more pixels than there are.
fn thumbnail(pic: &Picture, y: f32, list: (f32, f32), k: f32) {
    let (top, bottom) = (y + 8.0, y + CARD as f32 - 26.0);
    if top < list.0 || bottom > list.1 {
        return;
    }
    let px = |v: f32| (v * k) as i32;
    let (l, t) = (px(22.0), px(top));
    // SAFETY: header, colours and pixels are inside `dib`, which lives for the call.
    unsafe {
        StretchDIBits(
            MEMDC.get(),
            l,
            t,
            px(112.0) - l,
            px(bottom) - t,
            0,
            0,
            pic.dw,
            pic.dh,
            Some(pic.dib.as_ptr().add(pic.pixels).cast()),
            pic.dib.as_ptr().cast(),
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}
