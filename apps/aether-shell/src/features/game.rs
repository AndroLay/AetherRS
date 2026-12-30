//! While a game has the screen, work of the shell that can wait does wait, and is done once afterwards. What the shell
//! draws and the priorities of other programs are looked after elsewhere (`shell::foreground`, `aethergov`).

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use aether_shell_rt::prefs::ini_int;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::FULLSCREEN;

pub const CALENDAR: u8 = 1;
pub const FILE_NAMES: u8 = 2;

static WAITING: AtomicU8 = AtomicU8::new(0);
static PLAYING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A game has the screen. Any thread.
pub fn playing() -> bool {
    PLAYING.load(Relaxed)
}

/// true = not now: `what` is done when the game is over or in the background.
pub fn later(what: u8) -> bool {
    if playing() {
        WAITING.fetch_or(what, Relaxed);
    }
    playing()
}

/// The full screen changed. Called often; does something only on a change.
pub fn look() {
    let on = FULLSCREEN.get() && aether_shell_rt::session::FS_KIND.get() == 2 && ini_int("shell", "gamequiet", 1) != 0;
    if PLAYING.swap(on, Relaxed) == on {
        return;
    }
    log(if on { "game: background work of the shell waits" } else { "game: background work goes on" });
    if on {
        return;
    }
    let w = WAITING.swap(0, Relaxed);
    if w & CALENDAR != 0 {
        crate::shell::calendar_sync::sync_async();
    }
    if w & FILE_NAMES != 0 {
        index_file_names();
    }
}

/// Bring the list of file names up to date in a program of its own. Start's own index opens with the first search.
pub fn index_file_names() {
    if !later(FILE_NAMES) {
        let _ = std::thread::Builder::new().name("launch".into()).spawn(crate::pcindex::build_aside);
    }
}
