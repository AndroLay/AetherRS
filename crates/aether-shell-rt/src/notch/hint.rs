//! Once, on a new installation: where the notch is.
//!
//! Nothing on the screen says that the upper edge opens it. So the notch says it itself, one time, and notes that it did.
//! There is no timer for this: `notch_watchdog` comes by every ten seconds anyway.

use crate::notch::state::NT_IDLE;
use crate::prefs::{NOTCH_ALWAYS, NOTCH_HOLD, ini_int, ini_write};
use crate::session::FULLSCREEN;
use super::hud::notch_text;
use super::state::{NOTCH, NT_STATE};

/// `[shell] notchintro`: 1 = it was said, or the notch was found without it. An update writes it too.
const SAID: &str = "notchintro";
/// The arrow of the message. A click on it opens the first page.
pub(super) const ARROW: u16 = 0xE70E;

pub(super) fn load() {
    NOTCH.hint.set(ini_int("shell", SAID, 0) == 0);
}

/// The user opened the notch: nothing to explain any more.
pub(super) fn found() {
    if NOTCH.hint.replace(false) {
        let _ = ini_write("shell", SAID, "1");
    }
}

pub(super) fn look() {
    if !NOTCH.hint.get() {
        return;
    }
    if NOTCH_ALWAYS.get() || NOTCH_HOLD.get() == 0 {
        // It can be seen, or the edge doesn't open it.
        NOTCH.hint.set(false);
        return;
    }
    let setup = crate::reg::our_dword("SetupPending") != 0;
    if setup || !NOTCH.shown.get() || NT_STATE.get() != NT_IDLE || FULLSCREEN.get() || crate::hooks::dnd_is_on() {
        return; // the next time
    }
    found();
    notch_text("Rest the pointer on the top edge to open the notch", ARROW, false, 7000);
}
