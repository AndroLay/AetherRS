//! The numbers and choices of `aether_schema::notch_look` as things to click, for the Edit panel and the gear.
//!
//! A click writes settings.ini and reads the notch's settings again, the same way as a change made in the Settings app.
//! So a control only has to know what it is about; names, limits and first values are in that list.

use aether_schema::notch_look::{self as look, Flag, Num, Pick};
use crate::drawing::{TF_XS, bt_card, fill_rr, measure_text, rgba, text, wf_text_c};
use crate::prefs::{ini_int, ini_write, notch_flag, notch_num};
use crate::theme::PALETTE;
use crate::win::sf;
use super::ids::{NI_FLAG, NI_NUM, NI_PICK};
use super::pages::nt_refit;
use super::parts::{nt_button, nt_hit, nt_hover, nt_inval, nt_segment, nt_switch};
use super::place::nt_idle_apply;
use super::song::{nt_live_sync, nt_lyr_want};
use super::state::NOTCH;

static NUMS: [&Num; 10] = [
    &look::SIZE, &look::WIDTH, &look::HEIGHT, &look::TOP, &look::CORNERS, &look::PAD, &look::GAP, &look::OPACITY,
    &look::SHADOW, &look::TEXT,
];
static PICKS: [&Pick; 11] = [
    &look::SHAPE, &look::ALIGN, &look::STYLE, &look::BORDER, &look::MOTION, &look::ICONS, &look::BACKS, &look::ACCENTS,
    &look::HOLD, &look::VIDEO, &look::GAME,
];
static FLAGS: [&Flag; 9] = [
    &look::ALWAYS, &look::HUD, &look::LIVE, &look::BRIEF, &look::LYRICS, &look::ALERTS, &look::ONLY, &look::SOUND,
    &look::NOTE,
];
/// Numbers for the things of one `Num`: less, more, and the places along its slider.
const PER_NUM: i32 = 32;
const PLACES: i32 = 24;
const PER_PICK: i32 = 16;

fn num_id(n: &'static Num) -> i32 {
    NI_NUM + NUMS.iter().position(|x| x.key == n.key).unwrap_or(0) as i32 * PER_NUM
}

fn pick_id(p: &'static Pick) -> i32 {
    NI_PICK + PICKS.iter().position(|x| x.key == p.key).unwrap_or(0) as i32 * PER_PICK
}

fn flag_at(f: &'static Flag) -> usize {
    FLAGS.iter().position(|x| x.key == f.key).unwrap_or(0)
}

/// Reads what is switched on, so that drawing doesn't have to ask settings.ini.
pub(super) fn flags_load() {
    NOTCH.settings.flags.set(FLAGS.iter().enumerate().fold(0, |all, (i, f)| all | (notch_flag(f) as u16) << i));
}

pub(super) fn is_on(f: &'static Flag) -> bool {
    NOTCH.settings.flags.get() >> flag_at(f) & 1 != 0
}

/// The switch of `f`, its right edge at `r`. Without `can` it is drawn as off and does nothing.
pub(super) fn nt_flag(r: f32, cy: f32, f: &'static Flag, can: bool) {
    nt_switch(r, cy, can && is_on(f), if can { NI_FLAG + flag_at(f) as i32 } else { -1 });
}

/// What a click at place `i` along the slider stands for: whole steps, and the ends exactly.
fn at_place(n: &Num, i: i32) -> i32 {
    if i >= PLACES - 1 {
        return n.max;
    }
    let v = (n.max - n.min) * i.max(0) / (PLACES - 1);
    n.fit(n.min + (v + n.step / 2) / n.step * n.step)
}

/// All choices next to each other.
pub(super) fn nt_choice(l: f32, t: f32, r: f32, b: f32, p: &'static Pick, now: i32) {
    let mut names = [""; PER_PICK as usize];
    let n = p.opts.len().min(names.len());
    for (to, o) in names.iter_mut().zip(p.opts) {
        *to = o.1;
    }
    nt_segment(l, t, r, b, &names[..n], p.at(now), pick_id(p));
}

/// The shapes as small pictures of the top of the screen. Gives how high they are.
pub(super) fn nt_shapes(l: f32, t: f32, r: f32, now: i32) -> f32 {
    let p = *PALETTE.borrow();
    let (gap, h) = (sf(6.0), sf(42.0));
    let n = look::SHAPE.opts.len();
    let w = (r - l - gap * (n - 1) as f32) / n as f32;
    for (i, (_, name)) in look::SHAPE.opts.iter().enumerate() {
        let on = look::SHAPE.at(now) == i;
        let x = l + i as f32 * (w + gap);
        let (back, line) = if on { (&p.accent_soft, &p.accent) } else { (&p.chip, &p.line) };
        bt_card(x, t, x + w, t + h, sf(9.0), back, line, if on { 1.4 } else { 1.0 });
        nt_hover(x, t, x + w, t + h, sf(9.0), pick_id(&look::SHAPE) + i as i32);
        let (m, y) = (x + w * 0.5, t + sf(6.0));
        let c = if on { p.accent } else { p.sub };
        let half = sf(13.0);
        fill_rr(x + sf(10.0), y, x + w - sf(10.0), y + sf(1.0), 0.0, p.line, 1.0);
        match look::SHAPE.value(i) {
            0 => fill_rr(m - half, y + sf(4.0), m + half, y + sf(12.0), sf(4.0), c, 0.9),
            1 => fill_rr(m - half, y, m + half, y + sf(9.0), sf(3.0), c, 0.9),
            _ => fill_rr(m - half, y, m + half, y + sf(8.0), sf(1.0), c, 0.9),
        }
        wf_text_c(name, TF_XS.borrow().as_ref(), m, t + sf(22.0), t + h - sf(3.0), if on { &p.text } else { &p.sub });
    }
    h
}

/// Round samples of `p` from `x` on; one that is empty is a button with `none` on it. `now` is `u32::MAX` for the empty one.
pub(super) fn nt_colors(x: f32, t: f32, r: f32, d: f32, p: &'static Pick, now: u32, none: &str) {
    let pal = *PALETTE.borrow();
    let clear = rgba(0, 0, 0, 0.0);
    let mut x = x;
    for (i, (hex, _)) in p.opts.iter().enumerate() {
        let id = pick_id(p) + i as i32;
        let Some(c) = look::rgb(hex) else {
            let w = measure_text(none, TF_XS.borrow().as_ref()) + sf(18.0);
            nt_button(x, t, x + w, t + d, none, id, now == u32::MAX);
            x += w + sf(7.0);
            continue;
        };
        if x + d > r {
            break;
        }
        let col = rgba((c >> 16 & 0xFF) as i32, (c >> 8 & 0xFF) as i32, (c & 0xFF) as i32, 1.0);
        fill_rr(x, t, x + d, t + d, d * 0.5, col, 1.0);
        let on = now == c;
        let o = if on { sf(1.5) } else { 0.0 };
        bt_card(x - o, t - o, x + d + o, t + d + o, d * 0.5 + o, &clear, if on { &pal.text } else { &pal.line }, if on { 1.6 } else { 1.0 });
        nt_hit(x - sf(3.0), t - sf(3.0), x + d + sf(3.0), t + d + sf(3.0), id);
        x += d + sf(7.0);
    }
}

/// Minus, the number, plus. Moves `x` behind it.
pub(super) fn nt_stepper(x: &mut f32, t: f32, b: f32, name: &str, n: &'static Num, now: i32) {
    let s = format!("{} {now}", crate::lang::tr(name));
    let w = measure_text(&s, TF_XS.borrow().as_ref()) + sf(8.0);
    let bw = sf(22.0);
    nt_button(*x, t, *x + bw, b, "-", num_id(n), false);
    *x += bw + sf(2.0);
    wf_text_c(crate::lang::keep(&s), TF_XS.borrow().as_ref(), *x + w * 0.5, t, b, &PALETTE.borrow().text);
    *x += w + sf(2.0);
    nt_button(*x, t, *x + bw, b, "+", num_id(n) + 1, false);
    *x += bw + sf(10.0);
}

/// Its name, the value, and a track below them that can be clicked anywhere.
pub(super) fn nt_slider(l: f32, t: f32, r: f32, n: &'static Num, now: i32) {
    let p = *PALETTE.borrow();
    text(n.name, TF_XS.borrow().as_ref(), l, t, r - sf(44.0), t + sf(15.0), p.sub, 1.0);
    let s = format!("{now}{}", n.unit);
    wf_text_c(&s, TF_XS.borrow().as_ref(), r - sf(18.0), t, t + sf(15.0), &p.accent);
    let y = t + sf(22.0);
    let part = (now - n.min) as f32 / (n.max - n.min).max(1) as f32;
    let k = l + (r - l) * part.clamp(0.0, 1.0);
    fill_rr(l, y - sf(2.0), r, y + sf(2.0), sf(2.0), p.track, 1.0);
    fill_rr(l, y - sf(2.0), k.max(l + sf(6.0)), y + sf(2.0), sf(2.0), p.accent, 0.95);
    fill_rr(k - sf(6.0), y - sf(6.0), k + sf(6.0), y + sf(6.0), sf(6.0), p.accent, 1.0);
    fill_rr(k - sf(3.0), y - sf(3.0), k + sf(3.0), y + sf(3.0), sf(3.0), rgba(255, 255, 255, 0.95), 1.0);
    let w = (r - l) / PLACES as f32;
    for i in 0..PLACES {
        nt_hit(l + i as f32 * w, t + sf(12.0), l + (i + 1) as f32 * w, t + sf(30.0), num_id(n) + 2 + i);
    }
}

/// A click on one of them. False: it was something else.
pub(super) fn act(id: i32) -> bool {
    if let Some(n) = usize::try_from((id - NI_NUM).div_euclid(PER_NUM)).ok().and_then(|i| NUMS.get(i)) {
        let v = match (id - NI_NUM) % PER_NUM {
            0 => n.next(notch_num(n), false),
            1 => n.next(notch_num(n), true),
            i => at_place(n, i - 2),
        };
        if v != ini_int("shell", n.key, n.first) {
            let _ = ini_write("shell", n.key, &v.to_string());
        }
    } else if let Some(p) = usize::try_from((id - NI_PICK).div_euclid(PER_PICK)).ok().and_then(|i| PICKS.get(i)) {
        let Some((v, _)) = p.opts.get(((id - NI_PICK) % PER_PICK) as usize) else { return false };
        let _ = ini_write("shell", p.key, v);
    } else if let Some(f) = usize::try_from(id - NI_FLAG).ok().and_then(|i| FLAGS.get(i)) {
        let _ = ini_write("shell", f.key, if is_on(f) { "0" } else { "1" });
    } else {
        return false;
    }
    crate::settings::notch_load();
    if id == NI_FLAG + flag_at(&look::ALERTS) as i32 || id == NI_FLAG + flag_at(&look::ONLY) as i32 {
        crate::notifications::apply_settings();
    } else if id == NI_FLAG + flag_at(&look::LYRICS) as i32 && is_on(&look::LYRICS) {
        nt_lyr_want();
    } else if id == NI_FLAG + flag_at(&look::ALWAYS) as i32 {
        nt_idle_apply();
    } else if id >= NI_FLAG {
        nt_live_sync();
    }
    nt_refit();
    nt_inval();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_reaches_both_ends_in_whole_steps() {
        for n in NUMS {
            assert_eq!(at_place(n, 0), n.min, "{}", n.key);
            assert_eq!(at_place(n, PLACES - 1), n.max, "{}", n.key);
            for i in 0..PLACES - 1 {
                assert_eq!((at_place(n, i) - n.min) % n.step, 0, "{} {i}", n.key);
            }
        }
    }

    #[test]
    fn every_choice_has_a_number_of_its_own() {
        assert!(PICKS.iter().all(|p| p.opts.len() <= PER_PICK as usize));
        const { assert!(PLACES + 2 <= PER_NUM) };
        assert_eq!(pick_id(&look::GAME), NI_PICK + 10 * PER_PICK);
    }
}
