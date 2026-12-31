//! The numbers and choices of `aether_schema::notch_look` as things to click, for the Edit panel and the gear.
//!
//! A click writes settings.ini and reads the notch's settings again, the same way as a change made in the Settings app.
//! So a control only has to know what it is about; names, limits and first values are in that list.

use aether_core::uia::{Item, Role};
use aether_schema::notch_look::{self as look, Flag, Num, Pick};
use crate::drawing::{TF_XS, bt_card, fill_rr, measure_text, rgba, text, wf_text_c};
use crate::prefs::{ini_write, notch_flag, notch_num};
use crate::theme::PALETTE;
use crate::win::sf;
use super::ids::{NI_FLAG, NI_NOTHING, NI_NUM, NI_PICK};
use super::pages::nt_refit;
use super::parts::{nt_button, nt_hit, nt_hit_rect, nt_inval, nt_local, nt_segment, nt_switch};
use super::place::nt_idle_apply;
use super::song::{nt_live_sync, nt_lyr_want};
use super::spoken::chosen;
use super::state::NOTCH;

static NUMS: [&Num; 10] = [
    &look::SIZE, &look::WIDTH, &look::HEIGHT, &look::TOP, &look::CORNERS, &look::PAD, &look::GAP, &look::OPACITY,
    &look::SHADOW, &look::TEXT,
];
static PICKS: [&Pick; 12] = [
    &look::SHAPE, &look::ALIGN, &look::STYLE, &look::BORDER, &look::MOTION, &look::ICONS, &look::BACKS, &look::ACCENTS,
    &look::HOLD, &look::VIDEO, &look::GAME, &look::THICK,
];
static FLAGS: [&Flag; 10] = [
    &look::ALWAYS, &look::HUD, &look::LIVE, &look::BRIEF, &look::LYRICS, &look::ALERTS, &look::ONLY, &look::SOUND,
    &look::NOTE, &look::CURVE,
];
const PER_PICK: i32 = 16;

fn num_id(n: &'static Num) -> i32 {
    NI_NUM + NUMS.iter().position(|x| x.key == n.key).unwrap_or(0) as i32
}

fn pick_id(p: &'static Pick) -> i32 {
    NI_PICK + PICKS.iter().position(|x| x.key == p.key).unwrap_or(0) as i32 * PER_PICK
}

fn flag_at(f: &'static Flag) -> usize {
    FLAGS.iter().position(|x| x.key == f.key).unwrap_or(0)
}

/// Reads what is switched on, so that drawing doesn't have to ask settings.ini.
pub(super) fn flags_load() {
    super::studio::preset_load();
    NOTCH.settings.flags.set(FLAGS.iter().enumerate().fold(0, |all, (i, f)| all | (notch_flag(f) as u16) << i));
    NOTCH.settings.thick.set(crate::prefs::notch_pick(&look::THICK));
}

pub(super) fn is_on(f: &'static Flag) -> bool {
    NOTCH.settings.flags.get() >> flag_at(f) & 1 != 0
}

pub(super) fn flag_id(f: &'static Flag) -> i32 {
    NI_FLAG + flag_at(f) as i32
}

/// The switch of `f`, its right edge at `r`. Without `can` it is drawn as off and does nothing.
pub(super) fn nt_flag(r: f32, cy: f32, f: &'static Flag, can: bool) {
    nt_switch(r, cy, can && is_on(f), if can { flag_id(f) } else { NI_NOTHING });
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
            if now == u32::MAX {
                chosen(id);
            }
            x += w + sf(7.0);
            continue;
        };
        if x + d > r {
            break;
        }
        let col = rgba((c >> 16 & 0xFF) as i32, (c >> 8 & 0xFF) as i32, (c & 0xFF) as i32, 1.0);
        fill_rr(x, t, x + d, t + d, d * 0.5, col, 1.0);
        let on = now == c;
        if on {
            chosen(id);
        }
        let o = if on { sf(1.5) } else { 0.0 };
        bt_card(x - o, t - o, x + d + o, t + d + o, d * 0.5 + o, &clear, if on { &pal.text } else { &pal.line }, if on { 1.6 } else { 1.0 });
        nt_hit(x - sf(3.0), t - sf(3.0), x + d + sf(3.0), t + d + sf(3.0), id);
        x += d + sf(7.0);
    }
}

/// Its name, the value, and a track below them to click or drag.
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
    nt_hit(l, t + sf(12.0), r, t + sf(32.0), num_id(n));
}

/// What a screen reader hears about `id`, when it is one of these.
pub(super) fn spoken(id: i32, on: bool, item: impl Fn(Role) -> Item) -> Option<Item> {
    if let Some(n) = slider(id) {
        return Some(item(Role::Slider(notch_num(n).into(), n.min.into(), n.max.into())).called(n.name));
    }
    if let Some(f) = usize::try_from(id - NI_FLAG).ok().and_then(|i| FLAGS.get(i)) {
        return Some(item(Role::Switch(on)).called(f.name));
    }
    let at = id - NI_PICK;
    let p = usize::try_from(at / PER_PICK).ok().filter(|_| at >= 0).and_then(|i| PICKS.get(i))?;
    Some(item(Role::Choice(on)).named(p.opts.get((at % PER_PICK) as usize)?.1))
}

/// The slider with this number.
fn slider(id: i32) -> Option<&'static Num> {
    usize::try_from(id - NI_NUM).ok().and_then(|i| NUMS.get(i)).copied()
}

pub(super) fn is_slider(id: i32) -> bool {
    slider(id).is_some()
}

/// The pointer is at `x` (in the window) and holds the slider `id`.
pub(super) fn slide(id: i32, x: i32) {
    let (Some(n), Some(r)) = (slider(id), nt_hit_rect(id)) else { return };
    let v = n.at((nt_local(x as f32) - r.left) / (r.right - r.left).max(1.0));
    if v != notch_num(n) {
        let _ = ini_write("shell", n.key, &v.to_string());
        changed();
    }
}

fn changed() {
    crate::settings::notch_load();
    nt_refit();
    nt_inval();
}

/// A click on one of them. False: it was something else.
pub(super) fn act(id: i32) -> bool {
    if let Some(p) = usize::try_from((id - NI_PICK).div_euclid(PER_PICK)).ok().and_then(|i| PICKS.get(i)) {
        let Some((v, _)) = p.opts.get(((id - NI_PICK) % PER_PICK) as usize) else { return false };
        let _ = ini_write("shell", p.key, v);
    } else if let Some(f) = usize::try_from(id - NI_FLAG).ok().and_then(|i| FLAGS.get(i)) {
        let _ = ini_write("shell", f.key, if is_on(f) { "0" } else { "1" });
    } else {
        return false;
    }
    changed();
    if id == flag_id(&look::ALERTS) || id == flag_id(&look::ONLY) {
        crate::notifications::apply_settings();
    } else if id == flag_id(&look::LYRICS) && is_on(&look::LYRICS) {
        nt_lyr_want();
    } else if id == flag_id(&look::ALWAYS) {
        nt_idle_apply();
    } else if id >= NI_FLAG {
        nt_live_sync();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_has_a_number_of_its_own() {
        assert!(PICKS.iter().all(|p| p.opts.len() <= PER_PICK as usize));
        assert_eq!(pick_id(&look::GAME), NI_PICK + 10 * PER_PICK);
    }
}
