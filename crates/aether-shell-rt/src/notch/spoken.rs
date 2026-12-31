//! What a screen reader is told about the notch: what each place that can be clicked is, and its name when only a sign is
//! drawn on it. Nothing here runs until somebody asks.

use aether_core::uia::{self, Item, Role};
use aether_schema::notch_look as look;
use crate::lang::tr;
use crate::notch::state::NT_OPEN;
use crate::prelude::*;
use crate::volume::{MUTE, VOL};
use super::choices;
use super::ids::*;
use super::pages::{PAGES, nt_page_label};
use super::parts::nt_hits;
use super::song::nt_timeline;
use super::state::{NOTCH, NT_STATE};

/// The place `id` that is drawn now is switched on, or the chosen one.
pub(super) fn chosen(id: i32) {
    if uia::asked() && !NOTCH.no_hit.get() {
        NOTCH.chosen.borrow_mut().push(id);
    }
}

/// `id` counted from the first number of its kind.
fn nth(id: i32, first: i32, many: usize) -> Option<usize> {
    usize::try_from(id - first).ok().filter(|n| *n < many)
}

/// What `id` is. `None`: it can't be used, or it only lies behind other things.
fn what(item: impl Fn(Role) -> Item, id: i32, on: bool) -> Option<Item> {
    let button = |name: &str| item(Role::Button).called(name);
    let plain = |name: &str| item(Role::Button).named(name);
    let page = |i: usize| nt_page_label(PAGES[i].1, look::PAGES[i].1);
    Some(match id {
        NI_EDIT_PANEL | NI_NOTHING => return None,
        NI_BODY if NT_STATE.get() == NT_OPEN => return None,
        NI_BODY => plain("Notch"),
        NI_SET => button("Notch settings"),
        NI_EDIT => button("Edit Notch"),
        NI_PREV => button("Previous track"),
        NI_NEXT => button("Next track"),
        _ if id == NI_PREV + 1 => button("Play or pause"),
        NI_MEDIA => plain("Now Playing"),
        NI_SEEK => {
            let (mut at, mut all) = (0, 0);
            nt_timeline(&mut at, &mut all);
            item(Role::Slider(at.into(), 0.0, all.max(1).into())).called("Position")
        }
        NI_VOLTRK => item(Role::Slider(VOL.get().max(0).into(), 0.0, 100.0)).called("Volume"),
        NI_MUTE => item(Role::Switch(MUTE.get())).called("Mute volume"),
        NI_NET => plain("Network"),
        NI_BAT => plain("Battery"),
        NI_RING => plain("Focus"),
        NI_FSKIP => button("Skip"),
        NI_PMSTOP => button("Stop"),
        NI_NOTE => item(Role::Edit).named("Quick note"),
        NI_ACT_DISMISS | NI_NOTIF_HUD_X => button("Dismiss"),
        NI_CAL_PREV => button("Previous month"),
        NI_CAL_NEXT => button("Next month"),
        NI_EDIT_NOTE => item(Role::Switch(crate::prefs::NOTCH_NOTE_ROW.get())).called("Quick note"),
        _ => {
            if let Some(i) = choices::spoken(id, on, &item) {
                i
            } else if let Some(i) = PAGES.iter().position(|p| p.1 == id - NI_TAB) {
                item(Role::Tab(on)).called(crate::lang::keep(&page(i)))
            } else if let Some(i) = nth(id, NI_EDIT_PAGE, PAGES.len()) {
                item(Role::Switch(on)).called(crate::lang::keep(&page(i)))
            } else if let Some(i) = nth(id, NI_EDIT_CARD, 4) {
                item(Role::Switch(on)).called(look::CARDS[i].1)
            } else if let Some(i) = nth(id, NI_EDIT_HIDE_CARD, 4) {
                button(&format!("{}: {}", tr(look::CARDS[i].1), tr("Hide")))
            } else if let Some(i) = nth(id, NI_FDOWN, 4) {
                button(&format!("{}: {}", tr(super::focus::ROWS[i]), tr("Less")))
            } else if let Some(i) = nth(id, NI_FUP, 4) {
                button(&format!("{}: {}", tr(super::focus::ROWS[i]), tr("More")))
            } else if nth(id, NI_FVAL, 3).is_some() {
                item(Role::Edit)
            } else if nth(id, NI_EDIT_TAB, 3).or(nth(id, NI_ST_SEC, 4)).is_some() {
                item(Role::Tab(on))
            } else if nth(id, NI_EDIT_PRESET, 4).is_some() {
                item(Role::Choice(on))
            } else if nth(id, NI_NOTECOPY, 5).is_some() {
                button("Copy")
            } else if nth(id, NI_NOTEDEL, 5).or(nth(id, NI_SHELF_DEL, 64)).or(nth(id, NI_DL_DISMISS, 8)).is_some() {
                button("Remove")
            } else if nth(id, NI_NOTIF_DISMISS, 12).or(nth(id, NI_NOTIF_GROUP_X, 12)).is_some() {
                button("Dismiss")
            } else if nth(id, NI_DL_SHOW, 8).is_some() {
                button("Show in folder")
            } else {
                item(Role::Button)
            }
        }
    })
}

/// After a picture. While it moves nothing is said: the last picture stands still.
pub(super) fn tell(h: HWND) {
    if NOTCH.progress.get() < 1.0 {
        return;
    }
    crate::win::tell(h, || {
        let on = NOTCH.chosen.take();
        let mut out: Vec<Item> = Vec::new();
        for (id, at) in nt_hits() {
            // Some things are there twice, and each needs its own number.
            let more = out.iter().filter(|i| i.id % 10_000 == id).count() as i32;
            out.extend(what(|role| Item::new(id + more * 10_000, role, at), id, on.contains(&id)));
        }
        out
    });
}
