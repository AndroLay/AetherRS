//! Windows' own popup with window layouts, over the maximize button.
//!
//! Where AetherRS runs without Explorer it shows its own there (`features/snap` of the shell). The hidden Explorer that
//! Store apps need would show a second one on top of it, so that one is off for as long.

use crate::reg;

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const VALUE: &str = "EnableSnapAssistFlyout";

/// What the account had before: 1 = nothing, 2 = on. 0 = AetherRS changed nothing, also when the user has it off.
const LENT: &str = "SnapPopupLent";

/// `desktop` = AetherRS runs without Explorer.
pub(super) fn sync(desktop: bool) {
    let now = reg::get_dword(KEY, VALUE);
    if desktop {
        // The marker first: a crash in between must not leave the account changed for good.
        if now != Some(0) && reg::set_our_dword(LENT, if now.is_none() { 1 } else { 2 }) {
            reg::set_dword(KEY, VALUE, 0);
        }
        return;
    }
    let before = reg::our_dword(LENT);
    if before == 0 {
        return;
    }
    // Switched on again by the user in the meantime: that stays.
    if now == Some(0) {
        if before == 1 {
            reg::delete_value(KEY, VALUE);
        } else {
            reg::set_dword(KEY, VALUE, 1);
        }
    }
    reg::set_our_dword(LENT, 0);
}
