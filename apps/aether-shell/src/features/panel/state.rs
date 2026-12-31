//! What the panel's window knows, and its rules without Windows.

use std::time::Instant;

/// How long a panel takes to rise.
pub(super) const OPEN_MS: f32 = 180.0;

/// Edges of Start that are being dragged.
pub(super) const LEFT: u8 = 1;
pub(super) const RIGHT: u8 = 2;
pub(super) const TOP: u8 = 4;
pub(super) const BOTTOM: u8 = 8;

/// Start is made larger or smaller at its edge.
#[derive(Clone, Copy)]
pub(super) struct Resize {
    pub edges: u8,
    /// Pointer, size and upper edge when it began.
    pub at: (i32, i32),
    pub size: (i32, i32),
    pub top: i32,
}

impl Resize {
    /// Width, height and upper edge with the pointer at `now`. `least` and `most` are width and height. The edge across
    /// from the pulled one stays; at the least height Start moves along, so that it can be put lower or higher.
    pub fn size_at(&self, now: (i32, i32), least: (i32, i32), most: (i32, i32)) -> (i32, i32, i32) {
        let (dx, dy) = (now.0 - self.at.0, now.1 - self.at.1);
        let (mut w, mut h) = self.size;
        let mut top = self.top;
        // Start Menu is centered horizontally, so dragging left/right expands symmetrically by 2*dx.
        if self.edges & RIGHT != 0 { w = self.size.0 + dx * 2; }
        if self.edges & LEFT != 0 { w = self.size.0 - dx * 2; }
        if self.edges & TOP != 0 {
            h = self.size.1 - dy;
            top += if h < least.1 { dy } else { self.size.1 - h.min(most.1) };
        }
        if self.edges & BOTTOM != 0 {
            h = self.size.1 + dy;
            top += (h - least.1).min(0);
        }
        (w.clamp(least.0, most.0), h.clamp(least.1, most.1), top)
    }
}

/// Which edges a point is on. `r` is the content (left, top, right, bottom), `grip` how far from an edge still counts.
pub(super) fn edges_at(r: (i32, i32, i32, i32), x: i32, y: i32, grip: i32) -> u8 {
    let (l, t, r, b) = r;
    let mut edges = 0u8;
    if y >= t - 4 && y <= b + 4 {
        if (x - l).abs() <= grip { edges |= LEFT; }
        if (x - r).abs() <= grip { edges |= RIGHT; }
    }
    if x >= l - 4 && x <= r + 4 {
        if (y - t).abs() <= grip { edges |= TOP; }
        if (y - b).abs() <= grip { edges |= BOTTOM; }
    }
    edges
}

pub(super) struct State {
    /// Windows was asked to say when the pointer leaves.
    pub tracking: bool,
    /// How far the opening is, 0 to 1, and when it began.
    pub t: f32,
    pub t0: Option<Instant>,
    /// What it was opened from: the middle of the icon, the edge of the taskbar, and where that bar is
    /// (0 bottom, 1 top, 2 left, 3 right).
    pub anchor: i32,
    pub bar: i32,
    pub from: i32,
    /// Faster beats were asked for: while it opens, and while its content moves.
    pub boost: bool,
    pub sub_boost: bool,
    /// How far the window is below its place, in pixels, while it rises.
    pub up: i32,
    pub resize: Option<Resize>,
    /// How far the user moved Start from its place at the taskbar, in pixels; down is positive.
    pub off: i32,
}

impl State {
    pub const NEW: State = State { tracking: false, t: 1.0, t0: None, anchor: 0, bar: 0, from: 0, boost: false, sub_boost: false, up: 0, resize: None, off: 0 };

    /// A panel opens.
    pub fn open(&mut self, anchor: i32, bar: i32, from: i32, animated: bool, now: Instant) {
        (self.anchor, self.bar, self.from) = (anchor, bar, from);
        self.tracking = false;
        self.up = 0;
        (self.t, self.t0) = if animated { (0.0, Some(now)) } else { (1.0, None) };
    }

    /// One beat of the opening, which takes `ms`. `true`: it is there.
    pub fn tick(&mut self, now: Instant, ms: f32) -> bool {
        let t0 = self.t0.unwrap_or(now);
        self.t = if ms <= 0.0 { 1.0 } else { (now.duration_since(t0).as_secs_f32() * 1000.0 / ms).min(1.0) };
        self.t >= 1.0
    }
}

/// Pure placement behind `panel_place`: `wa` is the work area (left, top, right, bottom), `anchor` the
/// trigger x, `bar` the taskbar top, `size` the content size. Returns the window rect (x, y, w, h).
#[allow(clippy::too_many_arguments)]
pub fn place_panel_rect(
    wa: (i32, i32, i32, i32),
    anchor: i32,
    bar: i32,
    size: (i32, i32),
    centered: bool,
    edge: i32,
    gap: i32,
    m: i32,
) -> (i32, i32, i32, i32) {
    let (cw, ch) = size;
    let (wl, wt, wr, _wb) = wa;
    let bottom = bar - gap;
    let mut x = if centered { (wl + wr - cw) / 2 } else { anchor - cw / 2 };
    if x < wl + edge {
        x = wl + edge;
    }
    if x + cw > wr - edge {
        x = wr - edge - cw;
    }
    let mut y = bottom - ch;
    if y < wt + edge {
        y = wt + edge;
    }
    (x - m, y - m, cw + 2 * m, ch + 2 * m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn it_opens_once_and_starts_again_with_the_next_panel() {
        let now = Instant::now();
        let mut s = State::NEW;
        s.open(500, 1000, 0, true, now);
        assert!(!s.tick(now + Duration::from_millis(90), OPEN_MS));
        assert!((s.t - 0.5).abs() < 0.01);
        assert!(s.tick(now + Duration::from_millis(500), OPEN_MS));
        s.up = 3;
        s.open(700, 1000, 1, true, now);
        assert_eq!((s.t, s.up, s.anchor, s.from), (0.0, 0, 700, 1));
        s.open(700, 1000, 1, false, now);
        assert_eq!(s.t, 1.0, "without animations it is there at once");
        assert!(s.tick(now, 0.0));
    }

    #[test]
    fn edges_and_corners() {
        let r = (24, 24, 624, 724);
        assert_eq!(edges_at(r, 300, 300, 9), 0);
        assert_eq!(edges_at(r, 30, 300, 9), LEFT);
        assert_eq!(edges_at(r, 620, 720, 9), RIGHT | BOTTOM);
        assert_eq!(edges_at(r, 620, 760, 9), 0, "outside");
    }

    #[test]
    fn start_grows_to_both_sides_and_keeps_its_limits() {
        let r = Resize { edges: RIGHT | TOP, at: (100, 100), size: (700, 600), top: 50 };
        assert_eq!(r.size_at((150, 80), (560, 480), (1120, 900)), (800, 620, 30));
        assert_eq!(r.size_at((900, 900), (560, 480), (1120, 900)), (1120, 480, 850), "at the least height it moves along");
        let l = Resize { edges: LEFT, ..r };
        assert_eq!(l.size_at((150, 80), (560, 480), (1120, 900)), (600, 600, 50));
        let t = Resize { edges: TOP, ..r };
        assert_eq!(t.size_at((100, 160), (560, 480), (1120, 900)), (700, 540, 110), "the lower edge stays");
        let b = Resize { edges: BOTTOM, ..r };
        assert_eq!(b.size_at((100, 160), (560, 480), (1120, 900)), (700, 660, 50));
        assert_eq!(b.size_at((100, -40), (560, 480), (1120, 900)), (700, 480, 30));
    }
}
