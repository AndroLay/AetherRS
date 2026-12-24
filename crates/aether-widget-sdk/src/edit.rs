//! What arranging widgets needs besides the board: guide lines, undo, and several copies of one widget.
//! Pure logic without a window, so every rule here has a test.

use crate::{Rect, WidgetBoard};

/// A line to draw while a widget lines up with something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guide {
    /// Vertical line at `at` (x), or horizontal line at `at` (y).
    pub vertical: bool,
    pub at: i32,
    /// From and to along the line: it reaches over both widgets.
    pub from: i32,
    pub to: i32,
}

/// The nearest offset within `reach` that brings an edge or the middle of `me` onto one of `others`.
/// Returns (offset, position of the line, index in `others`).
fn nearest(me: [i32; 3], others: &[[i32; 3]], reach: i32) -> Option<(i32, i32, usize)> {
    let mut best: Option<(i32, i32, usize)> = None;
    for (n, o) in others.iter().enumerate() {
        for (i, a) in me.iter().enumerate() {
            for (j, b) in o.iter().enumerate() {
                // Edges meet edges and middles meet middles; a middle on somebody's edge looks like a mistake.
                if (i == 1) != (j == 1) {
                    continue;
                }
                let d = b - a;
                if d.abs() <= reach && best.is_none_or(|(x, ..)| d.abs() < x.abs()) {
                    best = Some((d, *b, n));
                }
            }
        }
    }
    best
}

/// Pull `r` onto the edges and middles of other widgets and of the screen when it is closer than `reach`.
/// The result is the new top left corner and the lines to show, one for each direction at most.
pub fn align(r: Rect, others: &[Rect], area: Rect, reach: i32) -> (i32, i32, Vec<Guide>) {
    let xs = |r: &Rect| [r.left, (r.left + r.right) / 2, r.right];
    let ys = |r: &Rect| [r.top, (r.top + r.bottom) / 2, r.bottom];
    let mut all: Vec<Rect> = others.to_vec();
    all.push(area);
    let dx = nearest(xs(&r), &all.iter().map(xs).collect::<Vec<_>>(), reach);
    let dy = nearest(ys(&r), &all.iter().map(ys).collect::<Vec<_>>(), reach);
    let (mx, my) = (dx.map_or(0, |d| d.0), dy.map_or(0, |d| d.0));
    let at = Rect::new(r.left + mx, r.top + my, r.right + mx, r.bottom + my);
    let mut lines = Vec::new();
    if let Some((_, x, n)) = dx {
        lines.push(Guide { vertical: true, at: x, from: at.top.min(all[n].top), to: at.bottom.max(all[n].bottom) });
    }
    if let Some((_, y, n)) = dy {
        lines.push(Guide { vertical: false, at: y, from: at.left.min(all[n].left), to: at.right.max(all[n].right) });
    }
    (at.left, at.top, lines)
}

/// Something undo can go back to.
pub trait Step: Clone {
    fn same(&self, other: &Self) -> bool;
}

impl Step for WidgetBoard {
    fn same(&self, b: &Self) -> bool {
        self.config == b.config && self.items == b.items
    }
}

/// Undo and redo while arranging. Only whole arrangements are kept: they are small, and nothing can be forgotten.
pub struct History<T = WidgetBoard> {
    past: Vec<T>,
    future: Vec<T>,
    start: Option<T>,
}

const MOST_STEPS: usize = 50;

impl<T> History<T> {
    pub const fn new() -> Self {
        Self { past: Vec::new(), future: Vec::new(), start: None }
    }
}

impl<T: Step> History<T> {
    /// Arranging begins; `now` is what Cancel brings back.
    pub fn begin(now: &T) -> Self {
        Self { start: Some(now.clone()), ..Self::new() }
    }

    /// Call before a change. The same board twice counts once.
    pub fn remember(&mut self, now: &T) {
        self.future.clear(); // a new change ends the way forward
        if self.past.last().is_some_and(|p| p.same(now)) {
            return;
        }
        if self.past.len() == MOST_STEPS {
            self.past.remove(0);
        }
        self.past.push(now.clone());
    }

    /// The change that was announced last did not happen after all.
    pub fn forget(&mut self) {
        self.past.pop();
    }

    pub fn undo(&mut self, now: &T) -> Option<T> {
        // A step that changed nothing (a click without a drag) is passed over.
        while let Some(p) = self.past.pop() {
            if !p.same(now) {
                self.future.push(now.clone());
                return Some(p);
            }
        }
        None
    }

    pub fn redo(&mut self, now: &T) -> Option<T> {
        let f = self.future.pop()?;
        self.past.push(now.clone());
        Some(f)
    }

    pub fn can_undo(&self, now: &T) -> bool {
        self.past.iter().any(|p| !p.same(now))
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// The board from before arranging began.
    pub fn cancel(&self) -> Option<T> {
        self.start.clone()
    }
}

/// Most widgets of one kind on the desktop.
pub const MOST_COPIES: u32 = 9;

/// The kind of a widget: `clock-2` is a clock. An id that is a kind itself stays (`disk-2` of another app).
pub fn kind_of<'a>(id: &'a str, is_kind: impl Fn(&str) -> bool) -> &'a str {
    if is_kind(id) {
        return id;
    }
    match id.rsplit_once('-') {
        Some((base, n)) if n.len() == 1 && ("2"..="9").contains(&n) && is_kind(base) => base,
        _ => id,
    }
}

/// Id for one more widget of `kind`: the kind itself, then `kind-2` to `kind-9`. `None` = enough of them.
pub fn free_id(kind: &str, used: impl Fn(&str) -> bool) -> Option<String> {
    if !used(kind) {
        return Some(kind.to_string());
    }
    (2..=MOST_COPIES).map(|n| format!("{kind}-{n}")).find(|id| !used(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0, 0, 1920, 1140);

    #[test]
    fn edges_line_up_with_a_neighbour() {
        let other = Rect::new(100, 100, 300, 200);
        let (x, y, g) = align(Rect::new(104, 230, 304, 330), &[other], AREA, 8);
        assert_eq!((x, y), (100, 230));
        assert_eq!(g, [Guide { vertical: true, at: 100, from: 100, to: 330 }]);
    }

    #[test]
    fn the_middle_of_the_screen_pulls_the_middle_of_a_widget() {
        let (x, _, g) = align(Rect::new(865, 300, 1065, 400), &[], AREA, 8);
        assert_eq!(x, 860);
        assert_eq!(g[0].at, 960);
        // An edge near the middle of the screen is not pulled.
        assert_eq!(align(Rect::new(957, 300, 1157, 400), &[], AREA, 8).0, 957);
    }

    #[test]
    fn far_away_nothing_happens_and_the_closest_wins() {
        let far = Rect::new(500, 500, 600, 600);
        assert_eq!(align(far, &[Rect::new(100, 100, 200, 200)], AREA, 8), (500, 500, vec![]));
        let two = [Rect::new(507, 0, 580, 50), Rect::new(502, 0, 590, 50)];
        assert_eq!(align(far, &two, AREA, 8).0, 502);
    }

    #[test]
    fn undo_goes_back_step_by_step_and_forward_again() {
        let mut b = WidgetBoard::new();
        b.ensure("clock", true).x = 10;
        let mut h = History::begin(&b);
        assert!(!h.can_undo(&b));
        h.remember(&b);
        assert!(!h.can_undo(&b), "a click that moves nothing is no step");
        b.get_mut("clock").unwrap().x = 20;
        h.remember(&b);
        b.get_mut("clock").unwrap().x = 30;
        let b2 = h.undo(&b).unwrap();
        assert_eq!(b2.get("clock").unwrap().x, 20);
        let b1 = h.undo(&b2).unwrap();
        assert_eq!(b1.get("clock").unwrap().x, 10);
        assert!(h.undo(&b1).is_none());
        assert_eq!(h.redo(&b1).unwrap().get("clock").unwrap().x, 20);
        // A new change ends the way forward.
        h.remember(&b1);
        assert!(!h.can_redo());
        assert_eq!(h.cancel().unwrap().get("clock").unwrap().x, 10);
    }

    #[test]
    fn copies_know_what_they_are() {
        let kinds = |s: &str| matches!(s, "clock" | "disk-2");
        assert_eq!(kind_of("clock-2", kinds), "clock");
        assert_eq!(kind_of("clock", kinds), "clock");
        assert_eq!(kind_of("disk-2", kinds), "disk-2");
        assert_eq!(kind_of("clock-12", kinds), "clock-12");
        assert_eq!(kind_of("my-app-3", kinds), "my-app-3");
        assert_eq!(crate::sanitize_id("clock-2"), "clock-2", "the name survives the file");
        assert_eq!(free_id("clock", |_| false).as_deref(), Some("clock"));
        assert_eq!(free_id("clock", |i| i == "clock" || i == "clock-2").as_deref(), Some("clock-3"));
        assert_eq!(free_id("clock", |_| true), None);
    }
}
