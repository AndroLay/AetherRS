//! The parts of the taskbar and its settings, as Edit Desktop offers them.

use crate::bar_fields::Look;
use crate::bar::MODE_SPLIT;
use crate::bar_plan::{self, Part, Setup};
use crate::battery::HAS_BAT;
use crate::prefs::{BAR2, MODE};
use crate::session::USB_COUNT;
use super::bar::bar_here;
use super::bar_edit::{bar_fits, bar_note, bar_part_of, bar_remove, bar_setup, bar_use};
use super::calls::{app_bar_set_pos, bar_part};
use super::history::wg_remember;
use super::state::WG;

/// Its section on the shelf.
pub(super) const SEC_BAR: usize = 2;

/// Add a part, or take it off when it is there already.
pub(super) fn bar_card_click(p: Part) {
    let mut b = bar_setup();
    if !p.spacer() && b.on & p.bit() != 0 {
        if let Some(at) = b.order.iter().position(|o| *o == p) {
            bar_remove(at);
        }
        return;
    }
    if p.spacer() {
        if !bar_plan::room_for_spacer(&b.order) {
            return bar_note("There are enough spaces and lines already");
        }
        // Right after the apps: the place where one is missed most often.
        let at = b.order.iter().position(|o| *o == Part::Apps).map_or(0, |a| a + 1);
        b.order.insert(at, p);
    }
    b.on |= p.bit();
    let was = bar_setup();
    wg_remember();
    bar_use(&b);
    if !bar_fits() {
        bar_use(&was);
        return bar_note("No room left on the taskbar");
    }
    // The upper bar of a small screen leaves out what only informs.
    let left_out = crate::bar::ITEMS.borrow().iter().take(crate::bar::NITEMS.get().max(0) as usize).any(|i| i.pill < 0 && bar_part_of(i) == Some(p));
    bar_note(match p {
        _ if left_out => "Added. It appears when the top bar has room for it",
        Part::Battery if !HAS_BAT.get() => "Added. It appears when the PC has a battery",
        Part::Usb if USB_COUNT.get() <= 0 => "Added. It appears when a USB drive is connected",
        Part::Printer => "Added. It appears while something is printed",
        Part::Keyboard if !crate::hooks::kbd_shown() => "Added. It appears when there is more than one keyboard language",
        Part::Desks if bar_part(p, false).is_none() => "Added. It appears when AetherRS is the desktop",
        Part::Music | Part::Event => "Added. It is hidden while there is nothing to show",
        _ => "Added. Drag it on the taskbar to move it",
    });
}

/// Parts on the shelf that fit what is typed.
pub(super) fn bar_cards() -> Vec<Part> {
    const ALL: [Part; 23] = [
        Part::Title, Part::Gap, Part::Line, Part::Music, Part::Event, Part::Timer, Part::Speed, Part::Stat, Part::Weather, Part::Bin, Part::Desktop, Part::Desks, Part::Search, Part::Tasks,
        Part::Hidden, Part::Net, Part::Sound, Part::Battery, Part::Usb, Part::Printer, Part::Keyboard, Part::Bell, Part::Clock,
    ];
    let find = WG.shelf.find.borrow().trim().to_lowercase();
    ALL.into_iter()
        .filter(|p| *p != Part::Title || MODE.get() == MODE_SPLIT)
        .filter(|p| {
            let t = p.info().title;
            find.is_empty() || t.to_lowercase().contains(&find) || crate::lang::tr(t).to_lowercase().contains(&find)
        })
        .collect()
}

pub(super) fn bar_reset() {
    // The kind of taskbar and its edge stay: they say where it is, not how it was changed.
    let now = bar_setup();
    let mut b = Setup { mode: now.mode, edge: now.edge, ..Setup::usual() };
    b.looks.set(Look::DockSide, now.looks.get(Look::DockSide));
    if b == bar_setup() {
        return;
    }
    wg_remember();
    bar_use(&b);
    bar_note("The taskbar is as it was at first. Undo brings yours back");
}

/// An empty second taskbar is only there while arranging: the room for it comes and goes with edit mode.
pub(super) fn bar_room() {
    if bar_here() && BAR2.get() != 0 {
        app_bar_set_pos();
    }
}
