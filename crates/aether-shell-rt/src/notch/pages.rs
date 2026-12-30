//! Which pages and cards there are, in which order, and how wide.

use crate::notch::state::{NTT_HOME, NTT_NOTES, NTT_TIMER, NT_HUD, NT_OPEN, NT_PEEK};
use super::home::{nt_home_clock, nt_home_media, nt_home_sys, nt_home_timer};
use super::hud::{nt_draw_hud, nt_draw_peek};
use super::ids::{NTT_CAL, NTT_CUSTOM, NTT_DOWN, NTT_NOTIF, NTT_SHELF};
use super::place::{nt_go, nt_target};
use super::render::nt_draw_open;
use super::state::{NOTCH, NT_STATE};

/// Custom Notch page rendering the user-selected cards (`[shell] notchcustom_cards`).
pub(super) fn nt_custom_tab(w: f32, pad: f32, gap: f32, b0: f32, b1: f32) {
    let cards = crate::prefs::NOTCH_CUSTOM_CARDS.borrow().clone();
    let cards = if cards.is_empty() { vec![0, 3] } else { cards };
    let cols = nt_columns(&cards, w, pad, gap);
    for (card, (l, r)) in cards.iter().zip(&cols) {
        match card {
            0 => nt_home_clock(*l, b0, *r, b1),
            1 => nt_home_media(*l, b0, *r, b1),
            2 => nt_home_timer(*l, b0, *r, b1),
            _ => nt_home_sys(*l, b0, *r, b1),
        }
    }
}

// Card content per state; NT_IDLE is not drawn (hidden).
pub(super) fn nt_content(st: i32, w: f32, h: f32) {
    match st {
        NT_PEEK => nt_draw_peek(w, h),
        NT_HUD => nt_draw_hud(w, h),
        NT_OPEN => nt_draw_open(w, h),
        _ => {} // NT_IDLE: hidden, no content
    }
}

// ---------------------------------------------------------------- geometry and animation
/// Home tab columns (media, timer, system) as [left, right) pairs inside a panel `w` wide.
/// Pure so the layout can be unit-tested; render.rs uses the same split.
pub fn home_columns(w: f32, pad: f32, gap: f32) -> [(f32, f32); 3] {
    let avail = w - 2.0 * pad - 2.0 * gap;
    let w1 = avail * 1.42 / 3.42;
    let w2 = avail / 3.42;
    let r0 = pad + w1;
    let l1 = r0 + gap;
    let r1 = l1 + w2;
    [(pad, r0), (l1, r1), (r1 + gap, w - pad)]
}

/// Pages of the open notch: name in settings.ini (`[shell] npage_<name>`, order in `notchpages`) and page number.
pub const PAGES: [(&str, i32); 8] = [
    ("home", 0),
    ("downloads", NTT_DOWN),
    ("shelf", NTT_SHELF),
    ("timer", NTT_TIMER),
    ("notes", NTT_NOTES),
    ("notifications", NTT_NOTIF),
    ("calendar", NTT_CAL),
    ("custom", NTT_CUSTOM),
];

/// Cards of the main page (`[shell] ncard_<name>`, order in `notchcards`), and how wide they are compared to each other.
pub(super) const CARDS: [(&str, f32); 4] = [("clock", 1.05), ("media", 1.42), ("timer", 0.95), ("system", 0.95)];
/// Width of a card of width 1.
pub(super) const CARD_W: f32 = 189.0;
/// The other pages and the row of icons need this much.
pub(super) const LEAST_W: f32 = 620.0;

/// The chosen order without what is switched off. Names that are not known are left out, new ones come at the end.
pub fn chosen(order: &str, names: &[&str], on: impl Fn(&str) -> bool) -> Vec<usize> {
    let mut v: Vec<usize> = Vec::new();
    for n in order.split(',').map(str::trim) {
        if let Some(i) = names.iter().position(|x| *x == n).filter(|i| !v.contains(i)) {
            v.push(i);
        }
    }
    v.extend((0..names.len()).filter(|i| !v.contains(i)).collect::<Vec<_>>());
    v.retain(|i| on(names[*i]));
    if v.is_empty() {
        v.push(0); // an empty notch could not be opened to put something back
    }
    v
}

pub(super) fn pages_load() {
    use crate::prefs::{ini_int, ini_string};
    let names_p = PAGES.map(|p| p.0);
    let names_c = CARDS.map(|c| c.0);
    // Custom page defaults to off (0) for a clean beginner layout until the user adds it.
    *crate::prefs::NOTCH_PAGES.borrow_mut() = chosen(&ini_string("shell", "notchpages", "", 200), &names_p, |n| {
        let def = if n == "custom" { 0 } else { 1 };
        ini_int("shell", &format!("npage_{n}"), def) != 0
    });
    *crate::prefs::NOTCH_CARDS.borrow_mut() = chosen(&ini_string("shell", "notchcards", "", 200), &names_c, |n| {
        ini_int("shell", &format!("ncard_{n}"), 1) != 0
    });
    let raw_cc = ini_string("shell", "notchcustom_cards", "clock,system", 120);
    let mut cc: Vec<usize> = raw_cc
        .split(',')
        .filter_map(|s| {
            let t = s.trim();
            names_c.iter().position(|&c| c == t)
        })
        .collect();
    if cc.is_empty() {
        cc = vec![0, 3];
    }
    *crate::prefs::NOTCH_CUSTOM_CARDS.borrow_mut() = cc;
    super::choices::flags_load();
}

/// Resolve which page opens first when the user opens the Notch (honors `[shell] notchmain`).
pub(super) fn nt_main_tab() -> i32 {
    let want = crate::prefs::NOTCH_MAIN_PAGE.borrow().clone();
    let pages = crate::prefs::NOTCH_PAGES.borrow();
    if !want.is_empty() {
        if let Some(idx) = PAGES.iter().position(|(name, _)| *name == want) {
            if pages.contains(&idx) {
                return PAGES[idx].1;
            }
        }
    }
    pages.first().map_or(NTT_HOME, |i| PAGES[*i].1)
}

/// Human label for a page tab, honoring custom renamed labels in `[shell] notchpage_names`.
pub(super) fn nt_page_label(tid: i32, default_label: &str) -> String {
    if let Some((key, _)) = PAGES.iter().find(|(_, id)| *id == tid) {
        if let Some(custom) = crate::prefs::NOTCH_PAGE_NAMES.borrow().get(*key) {
            if !custom.trim().is_empty() {
                return custom.clone();
            }
        }
    }
    crate::lang::tr(default_label).into_owned()
}

/// Move an item inside `list` from `from_pos` to `to_pos` (used by Notch Edit Mode drag-and-drop).
pub fn reorder_slot(list: &mut Vec<usize>, from_pos: usize, to_pos: usize) -> bool {
    if from_pos >= list.len() || to_pos >= list.len() || from_pos == to_pos {
        return false;
    }
    let item = list.remove(from_pos);
    list.insert(to_pos, item);
    true
}

/// Page numbers in their order. A hidden page that was opened by something else (a click on a notification) is there as
/// long as it is open.
pub(super) fn nt_pages() -> Vec<i32> {
    let mut v: Vec<i32> = crate::prefs::NOTCH_PAGES.borrow().iter().map(|i| PAGES[*i].1).collect();
    if v.is_empty() {
        v = PAGES.map(|p| p.1).to_vec();
    }
    let now = NOTCH.tab.get();
    if !v.contains(&now) {
        v.push(now);
    }
    v
}

pub(super) fn nt_cards() -> Vec<usize> {
    let v = crate::prefs::NOTCH_CARDS.borrow().clone();
    if v.is_empty() { (0..CARDS.len()).collect() } else { v }
}

/// How large everything in the notch is drawn; 1 = as designed.
pub(super) fn nt_k() -> f32 {
    crate::prefs::NOTCH_SIZE.get() as f32 / 100.0
}

/// Cards side by side inside a panel `w` wide.
pub(super) fn nt_columns(cards: &[usize], w: f32, pad: f32, gap: f32) -> Vec<(f32, f32)> {
    let all: f32 = cards.iter().map(|c| CARDS[*c].1).sum();
    let one = (w - 2.0 * pad - gap * cards.len().saturating_sub(1) as f32) / all.max(0.1);
    let mut x = pad;
    cards
        .iter()
        .map(|c| {
            let r = (x, x + CARDS[*c].1 * one);
            x = r.1 + gap;
            r
        })
        .collect()
}

/// The page was changed: another one may need another size.
pub(super) fn nt_refit() {
    if NT_STATE.get() == NT_OPEN {
        let (a, b) = (nt_target(NT_OPEN), NOTCH.target.get());
        let other = |x: f32, y: f32| (x - y).abs() > 0.5;
        if other(a.h, b.h) || other(a.w, b.w) || other(a.y, b.y) || other(a.rad, b.rad) || a.loose != b.loose {
            nt_go(NT_OPEN);
        }
    }
}
