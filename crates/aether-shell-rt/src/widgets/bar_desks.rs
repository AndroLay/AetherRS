//! The virtual desktops on the taskbar: one number (or dot) for each, and a button for a new one. The shell says how many
//! there are whenever that changes (`bar_desks_now`); nothing here asks.

use crate::bar::{IT_DESKS, ITEMS, NITEMS, PILLS};
use crate::bar_fields::Look;
use crate::drawing::{TF_GLYPH_SM, TF_XS, fill_rr, glyph, measure_text, stroke_rr, text};
use crate::prefs::{look, look_on};
use crate::prelude::*;
use crate::theme::PALETTE;
use crate::win::sf;
use super::bar::bar_widget_repaint;
use super::calls::{along, relayout, side_of};
use super::kit::disc;
use super::ink::on_accent;
use super::state::WG;

/// Room at both ends (DIP).
const PAD: f32 = 5.0;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Desks {
    now: i32,
    /// 0 = Windows has the virtual desktops, not this shell.
    count: i32,
    /// One more can be added.
    room: bool,
}

pub(super) struct DesksState {
    known: Cell<Desks>,
    /// What a finely stepping wheel has turned since the last whole step.
    wheel: Cell<i32>,
}

impl DesksState {
    pub(super) const fn new() -> Self {
        Self { known: Cell::new(Desks { now: 0, count: 0, room: false }), wheel: Cell::new(0) }
    }
}

/// What was clicked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeskHit {
    Go(i32),
    New,
}

impl Desks {
    /// Length of the place of desktop `i`.
    fn cell(self, i: i32) -> f32 {
        sf(match look(Look::DeskForm) {
            0 => 22.0,
            1 if i == self.now => 22.0,
            1 => 14.0,
            _ => 32.0,
        })
    }

    fn plus(self) -> f32 {
        if self.room && look_on(Look::DeskAdd) { sf(20.0) } else { 0.0 }
    }

    fn len(self) -> f32 {
        (0..self.count).map(|i| self.cell(i)).sum::<f32>() + self.plus() + 2.0 * sf(PAD)
    }

    /// What is `at` pixels from the beginning.
    fn at(self, at: f32) -> Option<DeskHit> {
        let mut end = sf(PAD);
        for i in 0..self.count {
            end += self.cell(i);
            if at < end {
                return Some(DeskHit::Go(i));
            }
        }
        // The rest of the length belongs to the button, or else to the last desktop.
        Some(if self.plus() > 0.0 { DeskHit::New } else { DeskHit::Go(self.count - 1) })
    }
}

/// The active desktop, how many there are (0 = they are not ours), and whether one more is possible.
pub fn bar_desks_now(now: i32, count: i32, room: bool) {
    let new = Desks { now, count, room };
    let old = WG.desks.known.replace(new);
    if old == new || !super::bar::bar_live(crate::bar_plan::Part::Desks) {
        return;
    }
    if (old.count, old.room) == (count, room) {
        bar_widget_repaint(IT_DESKS);
    } else {
        relayout();
    }
}

/// How long the part is; `None` = there is nothing to choose from.
pub fn bar_desks_len() -> Option<f32> {
    let d = WG.desks.known.get();
    (d.count > 0).then(|| d.len().ceil())
}

/// `from` = where it begins along the taskbar, `mid` = its middle across it.
pub(super) fn bar_desks_draw(from: f32, mid: f32, stands: bool) {
    let d = WG.desks.known.get();
    let pal = *PALETTE.borrow();
    let _own = crate::lang::raw(); // only numbers
    let put = |along: f32| if stands { (mid, along) } else { (along, mid) };
    let mut at = from + sf(PAD);
    for i in 0..d.count {
        let len = d.cell(i);
        let (x, y) = put((at + len / 2.0).round());
        let on = i == d.now;
        if look(Look::DeskForm) == 1 {
            if on {
                let (a, b) = if stands { (sf(3.0), sf(8.0)) } else { (sf(8.0), sf(3.0)) };
                fill_rr(x - a, y - b, x + a, y + b, sf(3.0), pal.accent, 1.0);
            } else {
                disc(x, y, sf(3.0), pal.sub);
            }
        } else {
            let half = sf(10.0);
            // The forms with room: a pane in the accent color instead of a full patch.
            let wide = look(Look::DeskForm) >= 2;
            if on && wide {
                let (a, b) = (sf(14.0), sf(11.0));
                fill_rr(x - a, y - b, x + a, y + b, sf(7.0), pal.accent, 0.26);
                stroke_rr(x - a, y - b, x + a, y + b, sf(7.0), pal.accent, 0.9, 1.0);
            } else if on {
                fill_rr(x - half, y - half, x + half, y + half, sf(6.0), pal.accent, 1.0);
            }
            let t = if look(Look::DeskForm) == 2 { roman(i + 1) } else { (i + 1).to_string() };
            let f = TF_XS.borrow();
            let w = measure_text(&t, f.as_ref());
            text(&t, f.as_ref(), x - w / 2.0, y - half, x + half, y + half, if on && !wide { on_accent(pal.accent) } else { pal.text }, 1.0);
        }
        at += len;
    }
    if d.plus() > 0.0 {
        let (x, y) = put((at + d.plus() / 2.0).round());
        glyph(0xE710, TF_GLYPH_SM.borrow().as_ref(), x, y, sf(5.0), pal.sub, 1.0);
    }
}

/// 1 to 39; Windows itself has more desktops only in theory.
fn roman(n: i32) -> String {
    let (tens, ones) = ((n / 10).clamp(0, 3) as usize, (n % 10) as usize);
    "X".repeat(tens) + ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"][ones]
}

pub(super) fn bar_desks_tip() -> String {
    let d = WG.desks.known.get();
    format!("Desktop {} of {}. Click a number or scroll to change it", d.now + 1, d.count)
}

/// What is under the mouse; `ax`, `ay` = the middle of the part on the screen, at the edge of the taskbar.
pub fn bar_desks_hit(ax: i32, ay: i32) -> Option<DeskHit> {
    let it = ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).find(|i| i.ty == IT_DESKS).copied()?;
    let mut c = POINT::default();
    // SAFETY: a local value.
    unsafe { GetCursorPos(&mut c) }.ok()?;
    let from_mid = (along(it.pill, c.x, c.y) - along(it.pill, ax, ay)) as f32;
    let known = PILLS.borrow().get(usize::try_from(it.pill).ok()?).is_some_and(|p| p.want);
    let at = from_mid + it.w / 2.0;
    (known && side_of(it.pill) >= 0 && (0.0..it.w).contains(&at)).then(|| WG.desks.known.get().at(at))?
}

/// The wheel was turned over it: how many desktops to go on, at most one at a time.
pub fn bar_desks_wheel(delta: i32) -> i32 {
    const STEP: i32 = 120; // WHEEL_DELTA
    let sum = WG.desks.wheel.get() + delta;
    if sum.abs() < STEP {
        WG.desks.wheel.set(sum);
        return 0;
    }
    WG.desks.wheel.set(0);
    -sum.signum() // down = the next one
}
