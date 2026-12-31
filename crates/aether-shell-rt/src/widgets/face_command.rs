//! What one reaches for: the search with its keys, programs as a row of buttons, and switches with two sliders.

use crate::drawing::{TF_GLYPH, TF_GLYPH_SM, fill_rr, glyph, rf, stroke_rr};
use crate::volume::{MUTE, VOL, vol_glyph};
use crate::win::sf;
use super::face_controls::calm_switches;
use super::face_meters::level;
use super::kit::{Al, Cx, REG, SEMI, disc, fade};

pub(super) const COMMAND: (f32, f32) = (456.0, 40.0);
pub(super) const BUTTONS: (f32, f32) = (462.0, 30.0);
pub(super) const SLIDERS: (f32, f32) = (301.0, 222.0);

/// The search as a line one types a command into; the keys that open it stand at the end.
pub(super) fn x_command(c: &mut Cx) {
    let (r, y) = (c.wd() - 12.0, c.h / sf(1.0) / 2.0);
    glyph(0xE721, TF_GLYPH_SM.borrow().as_ref(), sf(22.0), sf(y), sf(9.0), c.accent(), 1.0);
    c.mid("Search apps, files, settings...", 13.0, REG, Al::L, [36.0, r - 60.0], y, c.pal.sub);
    let long = c.width("Win+S", 11.0, REG) + 14.0;
    stroke_rr(sf(r - long), sf(y - 10.0), sf(r), sf(y + 10.0), sf(5.0), fade(c.pal.text, 0.30), 1.0, 1.0);
    c.mid("Win+S", 11.0, REG, Al::C, [r - long, r], y, c.pal.sub);
    c.bg = Some("app:search".into());
}

/// Programs of AetherRS, each a button with its name.
pub(super) fn x_buttons(c: &mut Cx) {
    const A: [(&str, u16, &str); 5] = [
        ("Terminal", 0xE756, "app:terminal"),
        ("Files", 0xE8B7, "app:files"),
        ("Calendar", 0xE787, "wx:calendar"),
        ("Notepad", 0xE70F, "app:notepad"),
        ("Settings", 0xE713, "app:settings"),
    ];
    // As wide as the names need, and what is left over is shared.
    let long = A.map(|(name, ..)| c.width(&crate::lang::tr(name), 12.0, REG) + 38.0);
    let gap = 8.0;
    let left = (c.wd() - long.iter().sum::<f32>() - gap * 4.0) / 5.0;
    let mut x = 0.0;
    for ((name, sign, act), long) in A.into_iter().zip(long) {
        let to = x + (long + left).max(24.0);
        let y = c.h / sf(1.0) / 2.0;
        let r = [sf(x), 0.5, sf(to), c.h - 0.5];
        fill_rr(r[0], r[1], r[2], r[3], sf(8.0), fade(c.pal.text, 0.07), 1.0);
        stroke_rr(r[0], r[1], r[2], r[3], sf(8.0), fade(c.accent(), 0.45), 1.0, 1.0);
        glyph(sign, TF_GLYPH_SM.borrow().as_ref(), sf(x + 15.0 + left.max(0.0) / 2.0), sf(y), sf(8.0), c.accent(), 1.0);
        c.mid(name, 12.0, REG, Al::L, [x + 27.0 + left.max(0.0) / 2.0, to], y, c.pal.text);
        c.hit(rf(r[0], 0.0, r[2], c.h), act);
        x = to + gap;
    }
}

/// Four switches, the volume and the brightness.
pub(super) fn x_sliders(c: &mut Cx) {
    c.mid(&crate::lang::tr("Quick Controls").to_uppercase(), 12.0, REG, Al::L, [15.0, c.wd() - 15.0], 22.0, c.pal.sub);
    let wide = (c.wd() - 29.2 - 9.4) / 2.0;
    for (i, s) in calm_switches(c).into_iter().enumerate() {
        let (l, t) = (14.6 + (wide + 9.4) * (i % 2) as f32, 41.6 + 51.8 * (i / 2) as f32);
        let (r, y) = (rf(sf(l), sf(t), sf(l + wide), sf(t + 42.0)), t + 21.0);
        let (mark, on) = c.mark();
        fill_rr(r.left, r.top, r.right, r.bottom, sf(9.0), if s.on { mark } else { fade(c.pal.text, 0.10) }, 1.0);
        let ink = if s.on { on } else { c.pal.text };
        glyph(s.sign, TF_GLYPH.borrow().as_ref(), sf(l + 21.0), sf(y), sf(11.0), ink, 1.0);
        c.mid(s.name, 12.0, SEMI, Al::L, [l + 37.0, l + wide - 3.0], y - 7.5, ink);
        c.mid(&s.state, 11.0, REG, Al::L, [l + 37.0, l + wide - 3.0], y + 8.0, fade(ink, 0.75));
        c.hit(r, s.act);
    }
    let volume = if c.preview { 65 } else if MUTE.get() { 0 } else { VOL.get() };
    let light = if c.preview { 80 } else { crate::hooks::light(None) };
    let rows = [(0xE706, light, "light"), (vol_glyph(), volume, "vol")];
    // A screen that can't be dimmed has no slider.
    for (y, (sign, v, what)) in [163.4, 196.6].into_iter().zip(rows.into_iter().filter(|r| r.1 >= 0)) {
        slider(c, y, sign, v, what);
    }
}

fn slider(c: &mut Cx, y: f32, sign: u16, v: i32, what: &str) {
    const PIECES: i32 = 20;
    let (l, r) = (45.0, c.wd() - 57.0);
    glyph(sign, TF_GLYPH.borrow().as_ref(), sf(26.0), sf(y), sf(11.0), c.pal.text, 1.0);
    let part = v as f32 / 100.0;
    level(c, [l, r], y, 5.0, part, c.accent());
    disc(sf(l + (r - l) * part), sf(y), sf(6.5), c.pal.text);
    c.mid(&format!("{v}%"), 12.0, REG, Al::R, [r, c.wd() - 17.0], y, c.pal.text);
    // One more than there are steps, so that both ends can be reached.
    let step = (r - l) / PIECES as f32;
    for i in 0..=PIECES {
        let x = l + step * i as f32;
        c.hit(rf(sf(x - step / 2.0), sf(y - 12.0), sf(x + step / 2.0), sf(y + 12.0)), format!("wx:{what}:to:{}", i * 100 / PIECES));
    }
}
