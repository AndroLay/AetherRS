//! How the dock grows under the pointer. One set of rules for the taskbar, the preview in Settings, and the tests.
//!
//! The point under the pointer never moves: what is left of it is pushed to the left and what is right of it to the
//! right. That keeps the icon that was aimed at under the pointer, and a click can be looked up in the places the icons
//! have at rest.

use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    /// How much the icon right under the pointer grows: 0.6 = to 160 %. Already includes how far the wave has risen.
    pub peak: f32,
    /// How far the wave reaches to each side, in icons.
    pub reach: f32,
    /// 0 = smooth, 1 = narrow bell, 2 = straight.
    pub curve: i32,
    /// 1 = the icons beside grow as the curve says, less = they stay smaller.
    pub beside: f32,
}

/// One thing on the dock, along its length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub at: f32,
    pub len: f32,
    pub grows: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grown {
    pub at: f32,
    pub len: f32,
    /// 0 = as large as at rest, 1 = twice as large.
    pub by: f32,
}

/// Height of the curve at `t` (0 = under the pointer, 1 = where it ends).
pub fn falloff(t: f32, curve: i32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    match curve {
        1 => {
            let end = (-4.5_f32).exp();
            (((-4.5 * t * t).exp() - end) / (1.0 - end)).max(0.0)
        }
        2 => 1.0 - t,
        _ => (PI * 0.5 * t).cos().powi(2),
    }
}

impl Wave {
    /// How much an icon grows whose middle is `d` icons away from the pointer.
    pub fn at(&self, d: f32) -> f32 {
        let d = d.abs();
        if d >= self.reach || self.peak <= 0.0 {
            return 0.0;
        }
        let beside = ((d - 0.45) / 0.55).clamp(0.0, 1.0);
        self.peak * falloff(d / self.reach, self.curve) * (1.0 - beside * (1.0 - self.beside))
    }

    /// Room that has to be kept free at each end of the dock for icons of the length `slot`.
    pub fn room(&self, slot: f32) -> f32 {
        // The most is needed with the pointer between two icons, so half steps are looked at.
        let half = |from: f32| (0..=(self.reach.ceil() as i32)).map(|k| self.at(k as f32 + from)).sum::<f32>();
        half(0.5).max(half(0.0) - self.at(0.0) * 0.5) * slot
    }
}

/// The dock with the pointer at one place.
pub struct Spread {
    cells: Vec<Cell>,
    by: Vec<f32>,
    /// How far everything at the very left is pushed.
    left: f32,
}

impl Spread {
    /// `cells` from left to right, `pointer` in the same measure, `slot` = length of a usual icon with its margin.
    pub fn new(cells: Vec<Cell>, pointer: f32, slot: f32, wave: &Wave) -> Self {
        let by: Vec<f32> =
            cells.iter().map(|c| if c.grows { wave.at((c.at + c.len * 0.5 - pointer) / slot.max(1.0)) } else { 0.0 }).collect();
        let mut s = Self { cells, by, left: 0.0 };
        s.left = s.before(pointer);
        s
    }

    /// How much has been added to the left of `x`.
    fn before(&self, x: f32) -> f32 {
        self.cells.iter().zip(&self.by).map(|(c, b)| c.len * b * ((x - c.at) / c.len.max(0.01)).clamp(0.0, 1.0)).sum()
    }

    /// Where a point goes that is at `x` at rest.
    pub fn moved(&self, x: f32) -> f32 {
        x - self.left + self.before(x)
    }

    pub fn grown(&self) -> impl Iterator<Item = Grown> + '_ {
        self.cells.iter().zip(&self.by).map(|(c, b)| Grown { at: self.moved(c.at), len: c.len * (1.0 + b), by: *b })
    }
}

/// Part of the way that is gone after `dt` milliseconds by something that needs about three times `tau` for all of it.
pub fn toward(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt.max(0.0) / tau.max(1.0)).exp()
}
