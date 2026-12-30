//! What the content of a panel draws with: click boxes, the pointer over them, and what is held down. It knows neither the
//! window nor any content, so both can use it. The boxes are set anew with every picture. What a content wants from the
//! window it leaves here (`Ask`).

pub mod ids;
use std::cell::RefCell;
use aether_shell_rt::bar::{PN_QS, PanHitRec};
use aether_shell_rt::drawing::{fill_rr, measure_text, rf, text};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{s, sf};
use crate::features::panel_area::ids::{PAN_HOV, PAN_MARGIN};

/// What a content wants from its window. The window does it after the content has returned, so nothing of the content is
/// in use any more.
pub enum Ask {
    /// Measure again and take the new size.
    Resize,
    /// Something moves: beats until it stands still.
    Animate,
    /// Close the panel, then do this.
    Then(Box<dyn FnOnce()>),
    /// Another panel at the same place, and for Quick Settings which of its pages.
    Open(i32, Option<i32>),
}

struct Area {
    /// At most `MAX_BOXES`; the memory stays for the next picture.
    boxes: Vec<PanHitRec>,
    /// The box the button went down on, -1 = none.
    down: i32,
    asks: Vec<Ask>,
}

const MAX_BOXES: usize = 512;

static AREA: SyncCell<RefCell<Area>> = SyncCell::new(RefCell::new(Area { boxes: Vec::new(), down: -1, asks: Vec::new() }));

/// A new picture begins.
pub fn clear() {
    AREA.borrow_mut().boxes.clear();
}

/// A click box in the content's own coordinates.
pub fn pan_hit(l: f32, t: f32, r: f32, b: f32, id: i32) {
    let boxes = &mut AREA.borrow_mut().boxes;
    if boxes.len() < MAX_BOXES {
        boxes.push(PanHitRec { r: rf(l, t, r, b), id });
    }
}

/// Registers a click box and draws its hover/pressed layer.
pub fn pan_hover(l: f32, t: f32, r: f32, b: f32, rad: f32, id: i32) {
    pan_hit(l, t, r, b, id);
    let pal = *PALETTE.borrow();
    if pan_down() == id {
        fill_rr(l, t, r, b, rad, pal.press, 1.0);
    } else if PAN_HOV.get() == id {
        fill_rr(l, t, r, b, rad, pal.hover, 1.0);
    }
}

/// The box at a point of the window, -1 = none. The last one drawn wins.
pub fn pan_hit_at(x: i32, y: i32) -> i32 {
    let m = s(PAN_MARGIN as f32);
    let (x, y) = ((x - m) as f32, (y - m) as f32);
    let area = AREA.borrow();
    let over = |b: &&PanHitRec| x >= b.r.left && x < b.r.right && y >= b.r.top && y < b.r.bottom;
    area.boxes.iter().rev().find(over).map_or(-1, |b| b.id)
}

/// Where the box with this id is.
pub fn box_of(id: i32) -> Option<D2D_RECT_F> {
    AREA.borrow().boxes.iter().rev().find(|b| b.id == id).map(|b| b.r)
}

/// All boxes, for a screen reader.
pub fn boxes() -> Vec<PanHitRec> {
    AREA.borrow().boxes.clone()
}

/// The box that is held down, -1 = none.
pub fn pan_down() -> i32 {
    AREA.borrow().down
}

pub fn press(id: i32) {
    AREA.borrow_mut().down = id;
}

/// The button came up, or the hold counts as something else. Gives what was held down.
pub fn release() -> i32 {
    std::mem::replace(&mut AREA.borrow_mut().down, -1)
}

/// Is it a click when the button went down on `down` and came up on `up`?
pub fn is_click(down: i32, up: i32) -> bool {
    up >= 0 && up == down
}

pub fn ask(what: Ask) {
    AREA.borrow_mut().asks.push(what);
}

/// Closes the panel, then does this.
pub fn close_then(f: impl FnOnce() + 'static) {
    ask(Ask::Then(Box::new(f)));
}

/// For the window: the wish that has waited longest.
pub fn next_ask() -> Option<Ask> {
    let asks = &mut AREA.borrow_mut().asks;
    (!asks.is_empty()).then(|| asks.remove(0))
}

/// For the window: what an earlier content still wanted no longer counts.
pub fn forget_asks() {
    AREA.borrow_mut().asks.clear();
}

/// A page of AetherRS Settings; the panel closes.
pub fn own_settings(page: &'static str) {
    close_then(move || crate::shell::open::open_aether_settings(Some(page)));
}

/// A page of Windows Settings; the panel closes.
pub fn leave_for(uri: &'static str) {
    close_then(move || crate::shell::open::shell_open(uri));
}

/// Quick Settings at one of its pages, where this panel is.
pub fn quick_settings(page: i32) {
    ask(Ask::Open(PN_QS, Some(page)));
}

/// Text aligned to the right at r.
pub fn text_right(s: &str, f: Option<&IDWriteTextFormat>, r: f32, t: f32, b: f32, c: D2D1_COLOR_F) {
    let w = measure_text(s, f) + sf(2.0);
    text(s, f, r - w, t, r, b, c, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test: the boxes belong to the thread that draws.
    #[test]
    fn the_last_box_wins_and_a_hold_is_no_click() {
        clear();
        pan_hit(0.0, 0.0, 100.0, 100.0, 1);
        pan_hit(50.0, 0.0, 100.0, 100.0, 2);
        let m = s(PAN_MARGIN as f32);
        assert_eq!((pan_hit_at(m + 10, m + 10), pan_hit_at(m + 50, m), pan_hit_at(m + 100, m)), (1, 2, -1));
        assert_eq!(box_of(1).map(|r| r.right), Some(100.0));
        clear();
        assert_eq!(pan_hit_at(m + 10, m + 10), -1, "old boxes don't count");

        press(7);
        assert!(is_click(release(), 7));
        press(7);
        assert_eq!(release(), 7, "held long enough: its page opens");
        assert!(!is_click(release(), 7), "and letting go does nothing more");
        assert!(!is_click(-1, -1));

        for i in 0..MAX_BOXES as i32 + 5 {
            pan_hit(0.0, 0.0, 1.0, 1.0, i);
        }
        assert_eq!(boxes().len(), MAX_BOXES);
        clear();

        ask(Ask::Resize);
        close_then(|| {});
        assert!(matches!(next_ask(), Some(Ask::Resize)));
        assert!(matches!(next_ask(), Some(Ask::Then(_))));
        ask(Ask::Animate);
        forget_asks();
        assert!(next_ask().is_none());
    }
}
