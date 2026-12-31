//! How the cards and the display look, and where they stand. Nothing is borrowed while it draws: reading an icon can
//! deliver messages.

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use crate::drawing::{
    TF_BS, TF_GLYPH, TF_GLYPH_MD, TF_GLYPH_SM, TF_S, TF_XS, fill_rr, glyph, measure_text, measure_text_wrap_h, rgba,
    text, text_wrap,
};
use aether_core::uia::{Item, Role};
use crate::mica::surface;
use crate::notch::{NtNotif, nt_app_icon};
use crate::theme::PALETTE;
use crate::volume::{MUTE, VOL, vol_glyph};
use crate::win::{s, sf};
use super::with;
use super::state::*;

/// Room around a card for its shadow, and between two cards.
const EDGE: f32 = 14.0;
const GAP: f32 = 10.0;
const WIDE: f32 = 360.0;
/// The row of buttons of a reminder, with the room below it.
const BUTTONS: f32 = 42.0;

/// The screen without the taskbars.
fn room() -> RECT {
    let m = crate::monitors::target_monitor().monitor;
    let ((top, bottom), (left, right)) = (crate::hooks::reserved(), crate::hooks::reserved_sides());
    RECT { left: m.left + left, top: m.top + top, right: m.right - right, bottom: m.bottom - bottom }
}

pub(super) fn hud_rect() -> RECT {
    let (what, hud) = with(|s| (s.what.clone(), s.set.hud));
    let (r, e) = (room(), s(EDGE));
    let cx = (r.left + r.right) / 2;
    let boxed = |x: i32, y: i32, w: i32, h: i32| RECT { left: x - e, top: y - e, right: x + w + e, bottom: y + h + e };
    if let Some(What::Message(t, ..)) = &what {
        let w = ((measure_text(t, TF_S.borrow().as_ref()) + sf(70.0)) as i32).clamp(s(140.0), s(560.0));
        return boxed(cx - w / 2, r.bottom - s(24.0) - s(46.0), w, s(46.0));
    }
    match hud {
        2 => boxed(r.right - s(24.0) - s(54.0), (r.top + r.bottom) / 2 - s(104.0), s(54.0), s(208.0)),
        3 => boxed(cx - s(84.0), r.top + (r.bottom - r.top) * 72 / 100 - s(84.0), s(168.0), s(168.0)),
        _ => boxed(cx - s(120.0), r.bottom - s(24.0) - s(48.0), s(240.0), s(48.0)),
    }
}

fn body_high(n: &NtNotif) -> f32 {
    if n.body.is_empty() {
        return 0.0;
    }
    let line = measure_text_wrap_h("Ag", TF_XS.borrow().as_ref(), sf(200.0));
    measure_text_wrap_h(&n.body, TF_XS.borrow().as_ref(), sf(WIDE - 62.0 - 40.0)).min(line * 3.0 + 1.0)
}

fn card_high(n: &NtNotif) -> f32 {
    (sf(58.0) + body_high(n)).max(sf(66.0)) + if n.reminder.is_some() { sf(BUTTONS) } else { 0.0 }
}

/// Top and height of every card inside the window; the newest is next to the edge of the screen.
fn rows(list: &[Card], place: i32) -> (Vec<(f32, f32)>, f32) {
    let below = matches!(place, 0 | 2);
    let mut at = vec![(0.0, 0.0); list.len()];
    let mut y = sf(EDGE);
    let order: Vec<usize> = if below { (0..list.len()).collect() } else { (0..list.len()).rev().collect() };
    for i in order {
        let h = card_high(&list[i].n);
        at[i] = (y, h);
        y += h + sf(GAP);
    }
    (at, y - sf(GAP) + sf(EDGE))
}

/// Where the window of the cards belongs.
pub(super) fn cards_rect() -> RECT {
    let (list, place) = with(|s| (s.list.clone(), s.set.place));
    let (r, e, high) = (room(), s(EDGE), rows(&list, place).1.ceil() as i32);
    let (w, m) = (s(WIDE) + 2 * e, s(14.0) - e);
    let x = if place >= 2 { r.left + m } else { r.right - w - m };
    let y = if place % 2 == 1 { r.top + m } else { r.bottom - high - m };
    RECT { left: x, top: y, right: x + w, bottom: y + high }
}

/// Text, quieter text, sign, and what a bar is filled with, on the chosen background.
fn inks(look: i32) -> (D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F) {
    let p = *PALETTE.borrow();
    if look != 2 {
        return (p.text, p.sub, p.accent_ink, p.accent);
    }
    let c = crate::hooks::on_accent(p.accent);
    (c, D2D1_COLOR_F { a: 0.78, ..c }, c, c)
}

fn back(look: i32, l: f32, t: f32, r: f32, b: f32, rad: f32) {
    let p = *PALETTE.borrow();
    for i in 0..5 {
        let e = sf((i * 2) as f32);
        fill_rr(l - e, t - e + sf(2.0), r + e, b + e + sf(2.0), rad + e, p.shadow, 0.07);
    }
    match look {
        1 => fill_rr(l, t, r, b, rad, D2D1_COLOR_F { a: 1.0, ..p.panel }, 1.0),
        2 => fill_rr(l, t, r, b, rad, D2D1_COLOR_F { a: 1.0, ..p.accent }, 1.0),
        _ => surface(l, t, r, b, rad, p.panel),
    }
}

pub(super) fn draw_hud(w: f32, h: f32) {
    let e = sf(EDGE);
    let (l, t, r, b) = (e, e, w - e, h - e);
    let (what, set) = with(|s| (s.what.clone(), s.set));
    let Some(what) = what else { return };
    let (ink, sub, sign, fill) = inks(set.look);
    let track = D2D1_COLOR_F { a: 0.20, ..ink };
    if let What::Message(m, g, red) = &what {
        back(set.look, l, t, r, b, (b - t) * 0.5);
        let c = if *red { rgba(232, 72, 85, 1.0) } else { sign };
        glyph(if *g != 0 { *g } else { 0xE946 }, TF_GLYPH.borrow().as_ref(), l + sf(26.0), (t + b) * 0.5, sf(10.0), c, 1.0);
        return text(m, TF_S.borrow().as_ref(), l + sf(46.0), t, r - sf(16.0), b, ink, 1.0);
    }
    let (g, v, off) = match what {
        What::Brightness(v) => (0xE706u16, v, false),
        _ => (vol_glyph(), VOL.get(), MUTE.get()),
    };
    let v = v.clamp(0, 100);
    let level = if off { 0.0 } else { v as f32 / 100.0 };
    let fill = if off { sub } else { fill };
    let number = if off { "\u{2013}".to_string() } else { v.to_string() };
    match set.hud {
        2 => {
            back(set.look, l, t, r, b, (r - l) * 0.5);
            let (cx, top, end) = ((l + r) * 0.5, t + sf(42.0), b - sf(46.0));
            text_mid(&number, cx, t + sf(12.0), t + sf(34.0), if off { sub } else { ink });
            fill_rr(cx - sf(4.0), top, cx + sf(4.0), end, sf(4.0), track, 1.0);
            if level > 0.0 {
                fill_rr(cx - sf(4.0), (end - (end - top) * level).min(end - sf(8.0)), cx + sf(4.0), end, sf(4.0), fill, 1.0);
            }
            glyph(g, TF_GLYPH.borrow().as_ref(), cx, b - sf(25.0), sf(10.0), ink, 1.0);
        }
        3 => {
            back(set.look, l, t, r, b, sf(24.0));
            let cx = (l + r) * 0.5;
            glyph(g, TF_GLYPH_MD.borrow().as_ref(), cx, t + sf(62.0), sf(16.0), ink, 1.0);
            text_mid(&number, cx, t + sf(92.0), t + sf(116.0), if off { sub } else { ink });
            // Sixteen steps, as many as the keys make.
            let (n, gap) = (16, sf(2.0));
            let one = (r - l - sf(36.0) - gap * (n - 1) as f32) / n as f32;
            for i in 0..n {
                let x = l + sf(18.0) + i as f32 * (one + gap);
                let on = level * n as f32 > i as f32 + 0.001;
                fill_rr(x, b - sf(32.0), x + one, b - sf(24.0), sf(1.5), if on { fill } else { track }, 1.0);
            }
        }
        _ => {
            back(set.look, l, t, r, b, (b - t) * 0.5);
            let cy = (t + b) * 0.5;
            glyph(g, TF_GLYPH.borrow().as_ref(), l + sf(26.0), cy, sf(10.0), ink, 1.0);
            let (x0, x1) = (l + sf(48.0), r - sf(52.0));
            fill_rr(x0, cy - sf(2.5), x1, cy + sf(2.5), sf(2.5), track, 1.0);
            if level > 0.0 {
                fill_rr(x0, cy - sf(2.5), x0 + ((x1 - x0) * level).max(sf(5.0)), cy + sf(2.5), sf(2.5), fill, 1.0);
            }
            text_mid(&number, r - sf(27.0), t, b, if off { sub } else { ink });
        }
    }
}

fn text_mid(t: &str, cx: f32, top: f32, bottom: f32, c: D2D1_COLOR_F) {
    let w = measure_text(t, TF_BS.borrow().as_ref());
    text(t, TF_BS.borrow().as_ref(), cx - w * 0.5, top, cx + w * 0.5 + sf(2.0), bottom, c, 1.0);
}

fn cross(top: f32, w: f32) -> (f32, f32, f32) {
    let size = sf(24.0);
    (w - sf(EDGE) - sf(8.0) - size, top + sf(8.0), size)
}

/// Left, top, right and bottom of the two buttons of a reminder whose card ends at `b`.
fn buttons(b: f32, w: f32) -> [(Part, &'static str, (f32, f32, f32, f32)); 2] {
    let (l, r, gap) = (sf(EDGE) + sf(14.0), w - sf(EDGE) - sf(14.0), sf(8.0));
    let half = (r - l - gap) * 0.5;
    let (top, end) = (b - sf(BUTTONS), b - sf(12.0));
    [(Part::Snooze, "Snooze 10 min", (l, top, l + half, end)), (Part::Done, "Done", (r - half, top, r, end))]
}

pub(super) fn draw_cards(w: f32) {
    let (list, hot, set) = with(|s| (s.list.clone(), s.hot, s.set));
    let (ink, sub, sign, _) = inks(set.look);
    let e = sf(EDGE);
    let (at, _) = rows(&list, set.place);
    for (i, (c, (t, h))) in list.iter().zip(at).enumerate() {
        let (l, r) = (e, w - e);
        back(set.look, l, t, r, t + h, sf(14.0));
        let here = hot.0 == i as i32;
        if here && hot.1 == Part::Open {
            fill_rr(l, t, r, t + h, sf(14.0), PALETTE.borrow().hover, 0.6);
        }
        if !nt_app_icon(&c.n.aumid, l + sf(14.0), t + sf(16.0), sf(32.0)) {
            fill_rr(l + sf(14.0), t + sf(16.0), l + sf(46.0), t + sf(48.0), sf(10.0), D2D1_COLOR_F { a: 0.16, ..sign }, 1.0);
            glyph(if c.n.reminder.is_some() { 0xE787 } else { 0xEA8F }, TF_GLYPH.borrow().as_ref(), l + sf(30.0), t + sf(32.0), sf(10.0), sign, 1.0);
        }
        let (x, end) = (l + sf(60.0), r - sf(40.0));
        let from = crate::notifications::clean_source_label(&c.n.app, &c.n.aumid, &c.n.source);
        let app = if c.n.app.is_empty() { from } else { c.n.app.clone() };
        // What programs write is not translated.
        text(crate::lang::keep(&app), TF_XS.borrow().as_ref(), x, t + sf(9.0), end, t + sf(26.0), sub, 1.0);
        let title = if c.n.title.is_empty() { &app } else { &c.n.title };
        text(crate::lang::keep(title), TF_BS.borrow().as_ref(), x, t + sf(26.0), end, t + sf(46.0), ink, 1.0);
        if !c.n.body.is_empty() {
            let high = body_high(&c.n);
            text_wrap(crate::lang::keep(&c.n.body), TF_XS.borrow().as_ref(), x, t + sf(47.0), end, t + sf(47.0) + high, sub, 1.0);
        }
        if c.n.reminder.is_some() {
            for (part, label, (bl, bt, br, bb)) in buttons(t + h, w) {
                let a = if hot == (i as i32, part) { 0.18 } else { 0.09 };
                fill_rr(bl, bt, br, bb, sf(8.0), D2D1_COLOR_F { a, ..ink }, 1.0);
                text_mid(&crate::lang::tr(label), (bl + br) * 0.5, bt, bb, ink);
            }
        }
        if here {
            let (cx, cy, size) = cross(t, w);
            if hot.1 == Part::Cross {
                fill_rr(cx, cy, cx + size, cy + size, sf(7.0), D2D1_COLOR_F { a: 0.14, ..ink }, 1.0);
            }
            glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), cx + size * 0.5, cy + size * 0.5, sf(7.0), ink, 1.0);
        }
    }
}

/// What a screen reader hears of the window: the value, or the cards with their buttons.
pub(super) fn places(which: Which, w: f32, h: f32) -> Vec<Item> {
    if which == Which::Hud {
        let (name, v) = match with(|s| s.what.clone()) {
            Some(What::Volume) => ("Volume", if MUTE.get() { 0 } else { VOL.get() }),
            Some(What::Brightness(v)) => ("Brightness", v),
            _ => return Vec::new(),
        };
        return vec![Item::new(1, Role::Slider(v.clamp(0, 100).into(), 0.0, 100.0), [0.0, 0.0, w, h]).called(name)];
    }
    let (list, place) = with(|s| (s.list.clone(), s.set.place));
    let mut out = Vec::new();
    for (i, (c, (t, h))) in list.iter().zip(rows(&list, place).0).enumerate() {
        let id = i as i32 * 4 + 1;
        out.push(Item::new(id, Role::Button, [sf(EDGE), t, w - sf(EDGE), t + h]));
        let (x, y, size) = cross(t, w);
        out.push(Item::new(id + 1, Role::Button, [x, y, x + size, y + size]).called("Close"));
        if c.n.reminder.is_some() {
            for (k, (_, label, (l, t, r, b))) in buttons(t + h, w).into_iter().enumerate() {
                out.push(Item::new(id + 2 + k as i32, Role::Button, [l, t, r, b]).called(label));
            }
        }
    }
    out
}

/// The card under the mouse, in a window of this width.
pub(super) fn under(lp: LPARAM, w: f32) -> Hit {
    let (list, place) = with(|s| (s.list.clone(), s.set.place));
    let (x, y) = ((lp.0 & 0xFFFF) as u16 as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
    for (i, (t, h)) in rows(&list, place).0.into_iter().enumerate() {
        if x >= sf(EDGE) && x < w - sf(EDGE) && y >= t && y < t + h {
            let (cx, cy, size) = cross(t, w);
            let inside = |(l, t, r, b): (f32, f32, f32, f32)| x >= l && x < r && y >= t && y < b;
            if inside((cx, cy, cx + size, cy + size)) {
                return (i as i32, Part::Cross);
            }
            let button = list[i].n.reminder.as_ref().and_then(|_| buttons(t + h, w).into_iter().find(|b| inside(b.2)));
            return (i as i32, button.map_or(Part::Open, |b| b.0));
        }
    }
    NO_HIT
}

/// How far the window still is from its place: it comes in from the edge it stands at.
pub(super) fn offset(which: Which, part: f32) -> (i32, i32) {
    let set = with(|s| s.set);
    let far = ((1.0 - part) * sf(18.0)) as i32;
    match (which, set.hud, set.place) {
        (Which::Hud, 2, _) | (Which::Cards, _, 0 | 1) => (far, 0),
        (Which::Cards, ..) => (-far, 0),
        _ => (0, far),
    }
}
