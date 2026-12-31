//! What happens to the preview, and what has to be done because of it. The functions change the state and give back
//! effects; `window.rs` carries them out once the state is free again.

use windows::Win32::Foundation::HWND;

use super::state::{Anchor, Card, Hit, Open, Preview};

pub enum Effect {
    /// Give the pictures back and destroy the window.
    Close { window: HWND, cards: Vec<Card> },
    /// Show the windows of this program, the first card being the window number `offset`.
    Show { anchor: Anchor, offset: usize },
    /// Bring a window to the front.
    Activate(HWND),
    /// Bring a snap group to the front.
    Raise(Vec<HWND>),
    /// Ask a window to close. When Windows delivered that, `asked` takes its card out.
    AskToClose(HWND),
}

/// What a movement of the pointer needs. No list, because this happens all the time.
#[derive(Default, PartialEq, Debug)]
pub struct Moved {
    /// Windows has to tell when the pointer leaves.
    pub track: bool,
    pub draw: bool,
}

impl Preview {
    /// Is exactly this on the screen already?
    pub fn shows(&self, app: i32, offset: usize, windows: usize) -> bool {
        self.open.as_ref().is_some_and(|o| o.anchor.app == app && o.offset == offset && o.count() == windows)
    }

    pub fn close(&mut self) -> Vec<Effect> {
        match self.open.take() {
            Some(Open { window, cards, .. }) => vec![Effect::Close { window, cards }],
            None => Vec::new(),
        }
    }

    pub fn moved(&mut self, x: i32, y: i32) -> Moved {
        let Some(o) = &mut self.open else { return Moved::default() };
        let hot = o.hit(x, y);
        Moved { track: !std::mem::replace(&mut o.tracking, true), draw: std::mem::replace(&mut o.hot, hot) != hot }
    }

    /// The pointer left the window.
    pub fn left(&mut self) {
        if let Some(o) = &mut self.open {
            (o.tracking, o.hot) = (false, None);
        }
    }

    /// The timer that looks whether the pointer is still here. `inside`: in the window or on the way to it; `button`: on
    /// the button of a program with windows, whose preview comes next.
    pub fn leave_tick(&mut self, inside: bool, button: bool) -> Vec<Effect> {
        if inside || button { Vec::new() } else { self.close() }
    }

    pub fn wheel(&mut self, forward: bool) -> Vec<Effect> {
        match &self.open {
            Some(o) if o.scrolls() && o.next(forward) != o.offset => vec![Effect::Show { anchor: o.anchor, offset: o.next(forward) }],
            _ => Vec::new(),
        }
    }

    pub fn click(&mut self, x: i32, y: i32) -> Vec<Effect> {
        let Some(o) = &self.open else { return Vec::new() };
        match o.hit(x, y) {
            Some(hit @ (Hit::Back | Hit::Forward)) => vec![Effect::Show { anchor: o.anchor, offset: o.next(hit == Hit::Forward) }],
            Some(Hit::Close(i)) => vec![Effect::AskToClose(o.cards[i].src)],
            Some(Hit::Card(i)) => {
                let c = &o.cards[i];
                let then = if c.more.is_empty() {
                    Effect::Activate(c.src)
                } else {
                    Effect::Raise(std::iter::once(c.src).chain(c.more.iter().map(|m| m.0)).collect())
                };
                let mut todo = self.close();
                todo.push(then);
                todo
            }
            None => self.close(),
        }
    }

    /// Middle click closes the window, as on a tab.
    pub fn middle_click(&mut self, x: i32, y: i32) -> Vec<Effect> {
        match self.open.as_ref().and_then(|o| Some((o, o.hit(x, y)?))) {
            Some((o, Hit::Card(i) | Hit::Close(i))) if o.cards[i].more.is_empty() => vec![Effect::AskToClose(o.cards[i].src)],
            _ => Vec::new(),
        }
    }

    /// The window `target` was asked to close: its card goes at once.
    pub fn asked(&mut self, target: HWND) -> Option<Card> {
        let cards = &mut self.open.as_mut()?.cards;
        let i = cards.iter().position(|c| c.src == target)?;
        Some(cards.remove(i))
    }

    /// A moment after a window was asked to close: lay out again what is left.
    pub fn fit(&mut self, inside: bool) -> Vec<Effect> {
        let at = self.open.as_ref().map(|o| o.anchor);
        let mut todo = self.close();
        todo.extend(at.filter(|_| inside).map(|anchor| Effect::Show { anchor, offset: 0 }));
        todo
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::{POINT, RECT};

    use super::super::state::{front_first, preview_layout, Sizes, MAX_VISIBLE};
    use super::*;

    const AT: Anchor = Anchor { app: 3, x: 500, y: 1000, below: false };

    fn win(k: usize) -> HWND {
        HWND(k as *mut _)
    }

    /// Cards are 8 apart and 10 from the edge.
    fn sizes(scale: f32) -> Sizes {
        let s = |v: f32| (v * scale).round() as i32;
        Sizes::new(s(200.0), s)
    }

    /// A preview of `count` windows with the numbers 1, 2, ...
    fn shown(count: usize, offset: usize) -> Preview {
        let all_wins: Vec<HWND> = (1..=count).map(win).collect();
        let (w, h, rects) = preview_layout(count, &sizes(1.0));
        let cards = all_wins.iter().skip(offset).zip(rects);
        let cards = cards.map(|(&src, (card_r, close_r))| Card { src, thumb: 7, title: String::new(), card_r, close_r, picture: RECT::default(), more: Vec::new() }).collect();
        let nav = |l| if count > MAX_VISIBLE { RECT { left: l, top: h, right: l + 44, bottom: h + 20 } } else { RECT::default() };
        let (nav_l, nav_r) = (nav(10), nav(w - 54));
        Preview { open: Some(Open { window: win(99), anchor: AT, all_wins, groups: 0, offset, nav_l, nav_r, cards, hot: None, tracking: false }) }
    }

    #[test]
    fn a_click_on_a_card_closes_before_the_window_comes_to_the_front() {
        let mut p = shown(2, 0);
        let todo = p.click(300, 100);
        assert!(matches!(&todo[..], [Effect::Close { cards, .. }, Effect::Activate(w)] if cards.len() == 2 && *w == win(2)));
        // What Windows still sends to the window finds nothing.
        assert!(p.click(300, 100).is_empty() && p.close().is_empty() && p.moved(1, 1) == Moved::default());
    }

    #[test]
    fn the_x_is_in_the_middle_of_the_head_at_every_scale() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            let z = sizes(scale);
            let (_, _, rects) = preview_layout(1, &z);
            let (card, x) = rects[0];
            let (above, below) = (x.top - card.top, card.top + z.head - x.bottom);
            assert!((above - below).abs() <= 1 && x.right - x.left == x.bottom - x.top, "{scale}");
            assert_eq!(card.right - x.right, z.edge);
            let p = z.picture(&card);
            assert_eq!((p.left - card.left, card.right - p.right, card.bottom - p.bottom), (z.edge, z.edge, z.edge));
            assert!(p.top >= x.bottom, "{scale}");
        }
    }

    #[test]
    fn asking_to_close_takes_one_card_out_and_fits_the_others_later() {
        let mut p = shown(3, 0);
        let x = p.open.as_ref().unwrap().cards[1].close_r;
        assert!(matches!(p.click(x.left, x.top)[..], [Effect::AskToClose(w)] if w == win(2)));
        assert!(matches!(p.middle_click(300, 100)[..], [Effect::AskToClose(w)] if w == win(2)));
        // Not delivered: nothing changed so far.
        assert_eq!(p.open.as_ref().unwrap().cards.len(), 3);
        assert_eq!(p.asked(win(2)).map(|c| c.thumb), Some(7));
        assert!(p.asked(win(2)).is_none());
        assert!(matches!(&p.fit(true)[..], [Effect::Close { cards, .. }, Effect::Show { anchor: AT, offset: 0 }] if cards.len() == 2));
        assert!(p.fit(true).is_empty());
    }

    #[test]
    fn it_goes_when_the_pointer_is_neither_inside_nor_on_a_button() {
        let mut p = shown(1, 0);
        assert!(p.leave_tick(true, false).is_empty() && p.leave_tick(false, true).is_empty());
        assert!(matches!(p.leave_tick(false, false)[..], [Effect::Close { .. }]));
        let mut p = shown(1, 0);
        assert!(matches!(p.fit(false)[..], [Effect::Close { .. }]));
    }

    #[test]
    fn the_pointer_draws_only_when_something_else_is_under_it() {
        let mut p = shown(2, 0);
        assert_eq!(p.moved(20, 100), Moved { track: true, draw: true });
        assert_eq!(p.moved(30, 100), Moved::default());
        assert_eq!(p.moved(230, 100), Moved { track: false, draw: true });
        p.left();
        assert_eq!(p.moved(1, 1), Moved { track: true, draw: false });
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        let mut p = shown(6, 0);
        assert!(p.wheel(false).is_empty());
        assert!(matches!(p.wheel(true)[..], [Effect::Show { offset: 1, .. }]));
        assert!(matches!(shown(6, 1).wheel(false)[..], [Effect::Show { offset: 0, .. }]));
        assert!(shown(6, 2).wheel(true).is_empty() && shown(4, 0).wheel(true).is_empty());
        let nav = p.open.as_ref().unwrap().nav_r;
        assert!(matches!(p.click(nav.left, nav.top)[..], [Effect::Show { offset: 1, .. }]));
        assert!(p.shows(3, 0, 6) && !p.shows(3, 1, 6) && !p.shows(3, 0, 5) && !p.shows(2, 0, 6));
    }

    #[test]
    fn the_way_from_the_button_counts_as_inside() {
        let rc = RECT { left: 400, top: 800, right: 600, bottom: 960 };
        let at = |x, y| AT.holds(&rc, POINT { x, y }, 32, 24);
        assert!(at(500, 900) && at(500, 980) && at(500, 1024));
        assert!(!at(500, 1025) && !at(700, 980) && !at(500, 780));
        let top = Anchor { y: 40, below: true, ..AT };
        let rc = RECT { left: 400, top: 60, right: 600, bottom: 200 };
        assert!(top.holds(&rc, POINT { x: 500, y: 20 }, 32, 24) && !top.holds(&rc, POINT { x: 500, y: 10 }, 32, 24));
    }

    #[test]
    fn the_window_in_front_gets_the_first_card() {
        let mut w = [win(1), win(2), win(3)];
        front_first(&mut w, win(3));
        assert_eq!(w, [win(3), win(1), win(2)]);
        front_first(&mut w, win(9));
        assert_eq!(w, [win(3), win(1), win(2)]);
    }
}
