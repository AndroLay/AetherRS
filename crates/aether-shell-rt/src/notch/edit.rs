//! Arranging pages and cards in the notch itself. The panel below it, with its look, is in `studio`.

use crate::drawing::{
    TF_GLYPH_SM, TF_S, TF_XS, bt_card, dashed_rr, fill_rr, glyph, text, wf_text_c,
};
use crate::notch::state::{NTT_HOME, NT_OPEN};
use crate::prefs::{NOTCH_ON, ini_write};
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE};
use crate::win::sf;
use super::ids::{
    NI_EDIT, NI_EDIT_CARD, NI_EDIT_HIDE_CARD, NI_EDIT_MAIN,
    NI_EDIT_NOTE, NI_EDIT_PAGE, NI_EDIT_RENAME, NI_TAB, NTT_CUSTOM,
};
use super::open::{nt_close, nt_open};
use super::pages::{CARDS, PAGES, nt_cards, nt_main_tab, nt_pages, nt_refit, pages_load, reorder_slot};
use super::parts::{nt_hover, nt_inval, nt_local};
use super::state::{NOTCH, NT_STATE, NT_WND, nt_alive};
use super::studio;
use super::window::notch_create;

/// Above each card while arranging: the grip and the button that hides it, clear of the card's own title.
pub(super) const NT_EDIT_LANE: f32 = 22.0;
/// Arranging, dragging and renaming.
pub(super) struct EditState {
    /// The panel of `studio` is open below the notch, and pages and cards can be dragged.
    pub(super) on: Cell<bool>,
    pub(super) tab: Cell<i32>,
    /// Drag-and-drop state in Edit Mode: kind (0=none, 1=tab, 2=card), item index in PAGES/CARDS, start x, cur x, active.
    pub(super) drag_kind: Cell<i32>,
    pub(super) drag_x: Cell<f32>,
    pub(super) dragging: Cell<bool>,
    /// Rendered tab positions (PAGES index, (left, right)) in logical notch coords for drag-and-drop.
    pub(super) tab_rects: RefCell<Vec<(usize, (f32, f32))>>,
    /// Inline page rename state: PAGES index being renamed (-1 = none) + typed text.
    pub(super) rename: Cell<i32>,
    pub(super) rename_text: RefCell<String>,
    /// The sliders are shown.
    pub(super) fine: Cell<bool>,
    /// Which of `notch_look::PRESETS` it looks like, -1 for none.
    pub(super) preset: Cell<i32>,
    /// The card the arrow keys move, -1 for none.
    pub(super) card: Cell<i32>,
    /// How it was before each change, the oldest first.
    pub(super) steps: RefCell<Vec<super::studio::Kept>>,
}

impl EditState {
    pub(super) const fn new() -> Self {
        Self {
            on: Cell::new(false),
            tab: Cell::new(0),
            drag_kind: Cell::new(0),
            drag_x: Cell::new(0.0),
            dragging: Cell::new(false),
            tab_rects: RefCell::new(Vec::new()),
            rename: Cell::new(-1),
            rename_text: RefCell::new(String::new()),
            fine: Cell::new(false),
            preset: Cell::new(-1),
            card: Cell::new(-1),
            steps: RefCell::new(Vec::new()),
        }
    }
}

/// The strip above a card while arranging.
pub(super) fn nt_draw_lane(card: usize, l: f32, t: f32, r: f32, can_hide: bool) {
    let p = *PALETTE.borrow();
    let cy = t + sf(NT_EDIT_LANE) * 0.5;
    for i in 0..6 {
        let x = l + sf(12.0) + (i % 3) as f32 * sf(3.5);
        let y = cy - sf(2.6) + (i / 3) as f32 * sf(3.5);
        fill_rr(x, y, x + sf(1.8), y + sf(1.8), sf(0.9), p.sub, 0.85);
    }
    if can_hide {
        nt_draw_off(r - sf(15.0), cy, NI_EDIT_HIDE_CARD + card as i32);
    }
}

/// A small button that puts something away.
fn nt_draw_off(cx: f32, cy: f32, id: i32) {
    let p = *PALETTE.borrow();
    let r = sf(9.0);
    bt_card(cx - r, cy - r, cx + r, cy + r, r, &p.panel, &p.line, 1.0);
    nt_hover(cx - r, cy - r, cx + r, cy + r, r, id);
    wf_text_c("\u{00D7}", TF_XS.borrow().as_ref(), cx, cy - r, cy + r, &p.text);
}

/// The line for a quick note while arranging: in a dashed frame, to put away or to bring back.
pub(super) fn nt_draw_note_edit(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    let on = crate::prefs::NOTCH_NOTE_ROW.get();
    let cy = (t + b) * 0.5;
    dashed_rr(l, t, r, b, sf(12.0), if on { p.accent_line } else { p.line }, 1.2);
    glyph(if on { 0xE70F } else { 0xE710 }, TF_GLYPH_SM.borrow().as_ref(), l + sf(18.0), cy, sf(8.0), p.sub, 1.0);
    text("Quick note", TF_S.borrow().as_ref(), l + sf(34.0), t, r - sf(40.0), b, if on { p.text } else { p.sub }, 1.0);
    if on {
        nt_draw_off(r - sf(18.0), cy, NI_EDIT_NOTE);
    } else {
        nt_hover(l, t, r, b, sf(12.0), NI_EDIT_NOTE);
    }
}

/// Right mouse button on a page or a card: move it, or put it away. true = there was one.
pub(super) fn nt_arrange_menu(hit: i32, x: i32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, CreatePopupMenu, DestroyMenu, TrackPopupMenu, MF_GRAYED, MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_RIGHTBUTTON};
    if NT_STATE.get() != NT_OPEN || NOTCH.settings_open.get() || hit >= NI_EDIT {
        return false;
    }
    let page = (NI_TAB..NI_TAB + 8).contains(&hit).then(|| PAGES.iter().position(|p| p.1 == hit - NI_TAB)).flatten();
    let lx = nt_local(x as f32);
    let card = || (NOTCH.tab.get() == NTT_HOME).then(|| NOTCH.columns.borrow().iter().find(|(_, (l, r))| lx >= *l && lx < *r).map(|c| c.0)).flatten();
    let (is_page, what) = match page {
        Some(p) => (true, p),
        None => match card() {
            Some(c) => (false, c),
            None => return false,
        },
    };
    let mut v = if is_page { crate::prefs::NOTCH_PAGES.borrow().clone() } else { nt_cards() };
    let Some(at) = v.iter().position(|i| *i == what) else { return false };
    let mut pt = POINT::default();
    // SAFETY: a menu of our own that is taken away again; the notch stays the window in front.
    let cmd = unsafe {
        let _ = GetCursorPos(&mut pt);
        let Ok(m) = CreatePopupMenu() else { return false };
        crate::app_frame::menu_theme(!LIGHT.get());
        let add = |id: usize, t: &str, can: bool| {
            let w = crate::wide::to_wide_z(&crate::lang::tr(t));
            let _ = AppendMenuW(m, if can { MF_STRING } else { MF_STRING | MF_GRAYED }, id, windows::core::PCWSTR(w.as_ptr()));
        };
        add(1, "Move to the left", at > 0);
        add(2, "Move to the right", at + 1 < v.len());
        add(3, if is_page { "Hide this page" } else { "Hide this card" }, v.len() > 1);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        add(5, "Edit Notch", true);
        add(4, "Choose what is shown", true);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), NT_WND.get(), None).0;
        let _ = DestroyMenu(m);
        cmd
    };
    let (order, first) = if is_page { ("notchpages", "npage_") } else { ("notchcards", "ncard_") };
    let name = |i: usize| if is_page { PAGES[i].0 } else { CARDS[i].0 };
    if matches!(cmd, 1..=3) {
        studio::step_begin();
    }
    match cmd {
        1 | 2 => {
            v.swap(at, if cmd == 1 { at - 1 } else { at + 1 });
            let all: Vec<&str> = v.iter().map(|i| name(*i)).collect();
            let _ = ini_write("shell", order, &all.join(","));
        }
        3 => {
            let _ = ini_write("shell", &format!("{first}{}", name(what)), "0");
        }
        4 => {
            nt_close(false);
            crate::hooks::open_aether_settings(Some("--page=notch"));
            return true;
        }
        5 => {
            if !NOTCH.edit.on.get() {
                studio::enter();
            }
            nt_refit();
            nt_inval();
            return true;
        }
        _ => return true,
    }
    pages_load();
    let pages = nt_pages();
    if cmd == 3 && is_page && NOTCH.tab.get() == PAGES[what].1 {
        NOTCH.tab.set(pages[0]);
    }
    studio::step_end();
    nt_refit();
    nt_inval();
    true
}

/// Open the Notch directly in inline Edit Mode (no desktop zoom-out; triggered from Settings or shortcut).
pub fn notch_enter_edit() {
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if !nt_alive() || !NOTCH.shown.get() {
        return;
    }
    if !NOTCH.edit.on.get() {
        studio::enter();
    }
    nt_open(nt_main_tab());
    nt_refit();
    nt_inval();
}

/// A click while arranging. False: it was something else.
pub(super) fn act(id: i32) -> bool {
    if id == NI_EDIT {
        if NOTCH.edit.on.get() {
            studio::leave();
        } else {
            studio::enter();
        }
        nt_refit();
        nt_inval();
        return true;
    }
    studio::act(id) || studio::undoable(|| arrange(id))
}

/// Puts a page at another place in the row.
pub(super) fn page_to(page: usize, to: usize) {
    let mut v = crate::prefs::NOTCH_PAGES.borrow().clone();
    let Some(from) = v.iter().position(|&x| x == page) else { return };
    if reorder_slot(&mut v, from, to) {
        let all: Vec<&str> = v.iter().map(|&i| PAGES[i].0).collect();
        let _ = ini_write("shell", "notchpages", &all.join(","));
        pages_load();
    }
}

/// Puts a card of the first page at another place.
pub(super) fn card_to(card: usize, to: usize) {
    let mut v = nt_cards();
    let Some(from) = v.iter().position(|&x| x == card) else { return };
    if reorder_slot(&mut v, from, to) {
        let all: Vec<&str> = v.iter().map(|&i| CARDS[i].0).collect();
        let _ = ini_write("shell", "notchcards", &all.join(","));
        pages_load();
    }
}

/// Arranging without a mouse: Up and Down choose a card, Left and Right move it, or the page when no card is chosen, and
/// Delete puts the card away. False: the key means something else.
pub(super) fn key(vk: VIRTUAL_KEY) -> bool {
    let home = NOTCH.tab.get() == NTT_HOME;
    let cards = if home { nt_cards() } else { Vec::new() };
    let at = cards.iter().position(|&c| c as i32 == NOTCH.edit.card.get());
    match vk {
        VK_UP | VK_DOWN if !cards.is_empty() => {
            let last = cards.len() - 1;
            let next = match at {
                Some(n) if vk == VK_UP => n.checked_sub(1).unwrap_or(last),
                Some(n) => if n == last { 0 } else { n + 1 },
                None => 0,
            };
            NOTCH.edit.card.set(cards[next] as i32);
        }
        VK_UP | VK_DOWN => {}
        VK_ESCAPE if at.is_some() => NOTCH.edit.card.set(-1),
        VK_LEFT | VK_RIGHT => {
            let by = if vk == VK_LEFT { -1 } else { 1 };
            if let Some(n) = at {
                if let Some(to) = n.checked_add_signed(by) {
                    studio::undoable(|| card_to(cards[n], to));
                }
            } else {
                let pages = crate::prefs::NOTCH_PAGES.borrow().clone();
                let now = pages.iter().position(|&p| PAGES[p].1 == NOTCH.tab.get());
                if let Some((n, to)) = now.and_then(|n| Some((n, n.checked_add_signed(by)?))) {
                    studio::undoable(|| page_to(pages[n], to));
                }
            }
            nt_refit();
        }
        VK_DELETE if at.is_some() => {
            act(NI_EDIT_HIDE_CARD + NOTCH.edit.card.get());
            NOTCH.edit.card.set(-1);
        }
        _ => return false,
    }
    nt_inval();
    true
}

/// Pages, cards, their names and the line for notes.
fn arrange(id: i32) -> bool {
    if id == NI_EDIT_MAIN {
        if NOTCH.edit.rename.get() >= 0 {
            NOTCH.edit.rename.set(-1);
            nt_inval();
            return true;
        }
        if let Some((key, _)) = PAGES.iter().find(|(_, tid)| *tid == NOTCH.tab.get()) {
            *crate::prefs::NOTCH_MAIN_PAGE.borrow_mut() = (*key).to_string();
            let _ = ini_write("shell", "notchmain", key);
        }
        nt_inval();
        return true;
    }
    if id == NI_EDIT_RENAME {
        if NOTCH.edit.rename.get() >= 0 {
            let pidx = NOTCH.edit.rename.get() as usize;
            let txt = NOTCH.edit.rename_text.borrow().trim().replace(['|', '='], " ");
            if pidx < PAGES.len() {
                let key = PAGES[pidx].0.to_string();
                let mut names = crate::prefs::NOTCH_PAGE_NAMES.borrow_mut();
                if txt.is_empty() {
                    names.remove(&key);
                } else {
                    names.insert(key, txt);
                }
                let ser = names.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("|");
                let _ = ini_write("shell", "notchpage_names", &ser);
            }
            NOTCH.edit.rename.set(-1);
        } else if let Some(pidx) = PAGES.iter().position(|(_, tid)| *tid == NOTCH.tab.get()) {
            let cur = crate::prefs::NOTCH_PAGE_NAMES
                .borrow()
                .get(PAGES[pidx].0)
                .cloned()
                .unwrap_or_default();
            *NOTCH.edit.rename_text.borrow_mut() = cur;
            NOTCH.edit.rename.set(pidx as i32);
        }
        nt_inval();
        return true;
    }
    if (NI_EDIT_PAGE..NI_EDIT_PAGE + 8).contains(&id) {
        let pidx = (id - NI_EDIT_PAGE) as usize;
        if pidx < PAGES.len() {
            let active = crate::prefs::NOTCH_PAGES.borrow().clone();
            let is_on = active.contains(&pidx);
            if !is_on || active.len() > 1 {
                let next_on = !is_on;
                let _ = ini_write("shell", &format!("npage_{}", PAGES[pidx].0), if next_on { "1" } else { "0" });
                pages_load();
                if next_on && pidx == 7 {
                    NOTCH.tab.set(NTT_CUSTOM);
                } else if !next_on && NOTCH.tab.get() == PAGES[pidx].1 {
                    NOTCH.tab.set(nt_main_tab());
                }
                nt_refit();
            }
        }
        nt_inval();
        return true;
    }
    if id == NI_EDIT_NOTE {
        let on = !crate::prefs::NOTCH_NOTE_ROW.get();
        crate::prefs::NOTCH_NOTE_ROW.set(on);
        let _ = ini_write("shell", "notchnote", if on { "1" } else { "0" });
        nt_inval();
        return true;
    }
    if (NI_EDIT_CARD..NI_EDIT_CARD + 4).contains(&id) || (NI_EDIT_HIDE_CARD..NI_EDIT_HIDE_CARD + 4).contains(&id) {
        let hide_only = id >= NI_EDIT_HIDE_CARD;
        let ci = (if hide_only { id - NI_EDIT_HIDE_CARD } else { id - NI_EDIT_CARD }) as usize;
        if ci < CARDS.len() {
            if NOTCH.tab.get() == NTT_CUSTOM && !hide_only {
                let mut cc = crate::prefs::NOTCH_CUSTOM_CARDS.borrow().clone();
                if let Some(pos) = cc.iter().position(|&x| x == ci) {
                    if cc.len() > 1 {
                        cc.remove(pos);
                    }
                } else {
                    cc.push(ci);
                }
                let s = cc.iter().map(|&i| CARDS[i].0).collect::<Vec<_>>().join(",");
                let _ = ini_write("shell", "notchcustom_cards", &s);
                *crate::prefs::NOTCH_CUSTOM_CARDS.borrow_mut() = cc;
            } else {
                let active = nt_cards();
                let is_on = active.contains(&ci);
                let next_on = if hide_only { false } else { !is_on };
                if next_on || active.len() > 1 {
                    let _ = ini_write("shell", &format!("ncard_{}", CARDS[ci].0), if next_on { "1" } else { "0" });
                    pages_load();
                }
            }
            nt_refit();
        }
        nt_inval();
        return true;
    }
    false
}
