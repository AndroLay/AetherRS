//! What the preview shows and where its parts are. Nothing here calls Windows.

use windows::Win32::Foundation::{HWND, POINT, RECT};

/// Cards side by side.
pub const MAX_VISIBLE: usize = 4;
/// Windows of one program that can be scrolled to.
pub const MAX_TRACKED: usize = 20;

pub struct Preview {
    pub open: Option<Open>,
}

/// The button on the taskbar that the preview belongs to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Anchor {
    /// Index in `APPS`.
    pub app: i32,
    pub x: i32,
    pub y: i32,
    /// The preview hangs below the button (taskbar at the top).
    pub below: bool,
}

pub struct Open {
    pub window: HWND,
    pub anchor: Anchor,
    pub all_wins: Vec<HWND>,
    /// Snap groups with a window of this program; they have the last cards.
    pub groups: usize,
    /// The first window that has a card.
    pub offset: usize,
    pub nav_l: RECT,
    pub nav_r: RECT,
    pub cards: Vec<Card>,
    pub hot: Option<Hit>,
    /// Windows tells when the pointer leaves.
    pub tracking: bool,
}

pub struct Card {
    pub src: HWND,
    /// The live picture (`HTHUMBNAIL`), 0 = none. Whoever takes the card out gives it back.
    pub thumb: isize,
    pub title: String,
    pub card_r: RECT,
    pub close_r: RECT,
    /// Where the live picture is, empty without one.
    pub picture: RECT,
    /// The card of a snap group: the other windows and their pictures.
    pub more: Vec<(HWND, isize)>,
}

/// What is under the pointer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Back,
    Forward,
    Card(usize),
    /// The X of a card.
    Close(usize),
}

impl Open {
    pub fn scrolls(&self) -> bool {
        self.count() > MAX_VISIBLE
    }

    /// Cards there are, also those that aren't in view.
    pub fn count(&self) -> usize {
        self.all_wins.len() + self.groups
    }

    /// The offset one window further back or forward, as far as it goes.
    pub fn next(&self, forward: bool) -> usize {
        if forward {
            (self.offset + 1).min(self.count().saturating_sub(MAX_VISIBLE))
        } else {
            self.offset.saturating_sub(1)
        }
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        if self.scrolls() {
            if pt_in(&self.nav_l, x, y) {
                return Some(Hit::Back);
            }
            if pt_in(&self.nav_r, x, y) {
                return Some(Hit::Forward);
            }
        }
        self.cards.iter().enumerate().find_map(|(i, c)| {
            if c.more.is_empty() && pt_in(&c.close_r, x, y) {
                Some(Hit::Close(i))
            } else {
                pt_in(&c.card_r, x, y).then_some(Hit::Card(i))
            }
        })
    }
}

impl Anchor {
    /// Is the pointer in the window `rc`, or on the way there from the button? `reach` is how far the way goes past the
    /// button to both sides, `back` how far it goes back over the button.
    pub fn holds(&self, rc: &RECT, pt: POINT, reach: i32, back: i32) -> bool {
        // Inside the preview popup itself (with generous 8px forgiveness margin).
        if pt.x >= rc.left - 8 && pt.x <= rc.right + 8 && pt.y >= rc.top - 8 && pt.y <= rc.bottom + 8 {
            return true;
        }
        // Bridge corridor between the hovered taskbar icon and the preview popup so moving the mouse
        // upward (or downward for a top taskbar) never drops the preview across the gap!
        let bridge_l = rc.left.min(self.x - reach) - 8;
        let bridge_r = rc.right.max(self.x + reach) + 8;
        let (bridge_t, bridge_b) = if self.below {
            (self.y - back, rc.top + 8)
        } else {
            (rc.bottom - 8, self.y + back)
        };
        pt.x >= bridge_l && pt.x <= bridge_r && pt.y >= bridge_t && pt.y <= bridge_b
    }
}

/// The window in front comes first; the others keep their order.
pub fn front_first(wins: &mut [HWND], front: HWND) {
    if let Some(pos) = wins.iter().position(|&w| w == front) {
        wins[..=pos].rotate_right(1);
    }
}

/// Sizes of the parts, in pixels.
#[derive(Clone, Copy)]
pub struct Sizes {
    pub card_w: i32,
    pub card_h: i32,
    /// Around all cards, and between two of them.
    pub pad: i32,
    pub gap: i32,
    /// The strip with the title and the X.
    pub head: i32,
    pub close: i32,
    /// From the edge of a card to the X, and to the picture on three sides.
    pub edge: i32,
}

impl Sizes {
    /// `s` turns DIP into pixels.
    pub fn new(card_w: i32, s: impl Fn(f32) -> i32) -> Self {
        Self { card_w, card_h: s(150.0), pad: s(10.0), gap: s(8.0), head: s(32.0), close: s(24.0), edge: s(8.0) }
    }

    /// The place for the picture in a card.
    pub fn picture(&self, card: &RECT) -> RECT {
        RECT { left: card.left + self.edge, top: card.top + self.head, right: card.right - self.edge, bottom: card.bottom - self.edge }
    }
}

/// The whole width and height, and the card and the X of every window that has a card.
pub fn preview_layout(count: usize, z: &Sizes) -> (i32, i32, Vec<(RECT, RECT)>) {
    let Sizes { card_w, card_h, pad, gap, head, close, edge } = *z;
    let n = count.clamp(1, MAX_VISIBLE) as i32;
    let total_w = pad * 2 + n * card_w + (n - 1) * gap;
    let total_h = pad * 2 + card_h;
    let mut rects = Vec::with_capacity(n as usize);
    for i in 0..n {
        let l = pad + i * (card_w + gap);
        let t = pad;
        let card_r = RECT { left: l, top: t, right: l + card_w, bottom: t + card_h };
        let close_r = RECT {
            left: card_r.right - edge - close,
            top: card_r.top + (head - close) / 2,
            right: card_r.right - edge,
            bottom: card_r.top + (head - close) / 2 + close,
        };
        rects.push((card_r, close_r));
    }
    (total_w, total_h, rects)
}

fn pt_in(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
