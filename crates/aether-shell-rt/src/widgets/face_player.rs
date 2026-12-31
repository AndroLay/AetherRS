//! What plays, in four shapes: a card, one line, and two that stand in the card of another widget.

use crate::drawing::{TF_GLYPH, fill_rr, glyph, rf};
use crate::media::{draw_art, media_has_art};
use crate::win::sf;
use super::face_controls::{Song, shown_song, wg_fmt_dur};
use super::face_meters::level;
use super::kit::{Al, Cx, REG, SEMI, col, disc, fade, path};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Player {
    /// Cover, title, artist, buttons, and the line below.
    Card,
    /// Buttons and the title.
    Line,
    /// Cover, title, buttons, and the line under the title.
    Bar,
    /// Buttons, title and time, the cover at the end.
    Time,
}

pub(super) const CARD: (f32, f32) = (273.0, 83.0);
pub(super) const LINE: (f32, f32) = (338.0, 35.0);

/// The three buttons with their middles at `x`; the second may stand on a disc.
fn buttons(c: &mut Cx, song: &Song, x: [f32; 3], y: f32, on_disc: bool) {
    let has = !song.title.is_empty();
    let ink = fade(c.pal.text, if has { 0.85 } else { 0.40 });
    for (i, (act, x)) in ["cmd:media_prev", "cmd:media_toggle", "cmd:media_next"].into_iter().zip(x).enumerate() {
        let raised = on_disc && i == 1;
        if raised {
            disc(sf(x), sf(y), sf(12.7), ink);
        }
        let ink = if raised { if c.pal.text.g > 0.5 { col(0x23232F) } else { col(0xFFFFFF) } } else { ink };
        let k = if raised { 0.85 } else { 1.0 };
        let post = |at: f32, wide: f32| fill_rr(sf(x + at * k), sf(y - 5.8 * k), sf(x + (at + wide) * k), sf(y + 5.8 * k), sf(0.7), ink, 1.0);
        // A triangle from `at` to its tip.
        let wedge = |at: f32, tip: f32| path(&[(sf(x + at * k), sf(y - 5.8 * k)), (sf(x + tip * k), sf(y)), (sf(x + at * k), sf(y + 5.8 * k))], 0.0, ink, true);
        match i {
            0 => (post(-5.5, 1.8), wedge(5.2, -3.4)).0,
            1 if song.status == 4 => (post(-4.4, 3.2), post(1.2, 3.2)).0,
            1 => wedge(-3.6, 6.2),
            _ => (wedge(-5.2, 3.4), post(3.7, 1.8)).0,
        }
        if has {
            c.hit(rf(sf(x - 14.0), sf(y - 15.0), sf(x + 14.0), sf(y + 15.0)), act);
        }
    }
}

/// The cover, or a sign for music where there is none.
fn cover(c: &Cx, x: f32, y: f32, size: f32) {
    if !c.preview && media_has_art() {
        return draw_art(sf(x), sf(y), sf(size));
    }
    fill_rr(sf(x), sf(y), sf(x + size), sf(y + size), sf(size * 0.18), if c.preview { col(0x3E6E9E) } else { fade(c.pal.text, 0.12) }, 1.0);
    glyph(0xE8D6, TF_GLYPH.borrow().as_ref(), sf(x + size / 2.0), sf(y + size / 2.0), sf(11.0), fade(c.pal.text, 0.8), 1.0);
}

pub(super) fn x_player(c: &mut Cx, how: Player) {
    let song = shown_song(c);
    let has = !song.title.is_empty();
    let (w, h) = (c.wd(), c.h / sf(1.0));
    let ink = if has { c.pal.text } else { c.pal.sub };
    let part = if song.dur_s > 0 { song.pos_ms as f32 / 1000.0 / song.dur_s as f32 } else { 0.0 };
    let fill = fade(c.pal.text, 0.72);
    let title = if has { crate::lang::keep(&song.title) } else { "Not playing" };
    match how {
        Player::Card => {
            cover(c, 16.0, 15.0, 36.0);
            let r = w - 103.0;
            c.mid(title, 13.0, SEMI, Al::L, [62.0, r], if song.artist.is_empty() { 33.0 } else { 25.0 }, ink);
            c.mid(crate::lang::keep(&song.artist), 12.0, REG, Al::L, [62.0, r], 41.5, c.pal.sub);
            buttons(c, &song, [w - 85.0, w - 56.0, w - 26.5], 33.0, false);
            level(c, [16.0, w - 16.0], 65.0, 4.0, part, fill);
        }
        Player::Bar => {
            let size = h - 21.0;
            cover(c, 10.5, 10.5, size);
            let x = size + 22.0;
            c.mid(title, 13.0, SEMI, Al::L, [x, w - 92.0], 23.5, ink);
            buttons(c, &song, [w - 76.0, w - 48.0, w - 20.0], 23.5, false);
            level(c, [x, w - 11.0], h - 17.0, 4.0, part, fill);
        }
        Player::Line => {
            let y = h / 2.0;
            buttons(c, &song, [21.7, 48.8, 76.0], y, false);
            let line = if has { format!("{} \u{2022} {}", crate::lang::tr("Now Playing"), song.title) } else { crate::lang::tr(title).into_owned() };
            c.mid(crate::lang::keep(&line), 13.0, REG, Al::L, [97.0, w - 14.0], y, if has { fade(c.pal.text, 0.80) } else { c.pal.sub });
        }
        Player::Time => {
            let y = h / 2.0;
            buttons(c, &song, [20.0, 50.6, 80.6], y, true);
            let r = w - 48.0;
            let time = has && song.dur_s > 0;
            c.mid(title, 13.0, SEMI, Al::L, [102.0, r], if time { y - 7.0 } else { y }, ink);
            if time {
                let line = format!("{} / {}", wg_fmt_dur((song.pos_ms / 1000) as i32), wg_fmt_dur(song.dur_s));
                c.mid(&line, 11.0, REG, Al::L, [102.0, r], y + 9.0, c.pal.sub);
            }
            cover(c, w - 41.0, y - 15.5, 31.0);
        }
    }
    c.bg = Some("app:media".into());
}
