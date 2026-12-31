//! What the user makes their own: shortcuts, screen corners, and dimming the windows in the background. Everything is off
//! until it is chosen, and what is off has no window, hook, or timer.

mod actions;
pub mod workspaces;
pub mod corners;
pub mod dim;
pub mod shortcuts;

pub use actions::{is_on_top, set_on_top};

use aether_shell_rt::win::MSG;
use crate::features::{altdrag, kbd, quiet, rules, snap};

/// Read the settings again. Also the start.
pub fn reload() {
    if MSG.get().0.is_null() {
        return;
    }
    // First: what is given up here can be one of the user's own shortcuts.
    crate::features::hotkeys::hotkeys_reload();
    aether_shell_rt::notch::notch_shortcut();
    shortcuts::keys_start();
    corners::corners_start();
    snap::rules::reload();
    altdrag::reload();
    quiet::look();
    rules::reload();
    kbd::look();
    snap::tiling::reload();
    dim::reload();
}

pub fn stop() {
    shortcuts::keys_stop();
    corners::stop();
    dim::stop();
}
