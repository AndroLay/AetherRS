//! What the user makes their own: shortcuts, screen corners, and dimming the windows in the background. Everything is off
//! until it is chosen, and what is off has no window, hook, or timer.

mod actions;
pub mod workspaces;
pub mod corners;
pub mod dim;
pub mod shortcuts;

pub use actions::{is_on_top, set_on_top};

use crate::features::{altdrag, kbd, quiet, snap};
use crate::shell::prelude::MSG;

/// Read the settings again. Also the start.
pub fn reload() {
    if MSG.get().0.is_null() {
        return;
    }
    shortcuts::keys_start();
    corners::corners_start();
    snap::rules::reload();
    altdrag::reload();
    quiet::look();
    kbd::look();
    snap::tiling::reload();
    dim::reload();
}

pub fn stop() {
    shortcuts::keys_stop();
    corners::stop();
    dim::stop();
}
