//! The clipboard history (Win+V): texts, links, code and pictures that were copied, in memory only.
//! `README.md` in this folder says what it owns and how a message travels through it.

mod effects;
mod pack;
mod panel;
mod reader;
mod state;
mod update;
mod view;

use std::cell::RefCell;
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use aether_shell_rt::prelude::*;

pub use effects::{paste_plain, paste_text};
pub use panel::{register_class, toggle};

static CLIPBOARD: SyncCell<RefCell<state::Clipboard>> = SyncCell::new(RefCell::new(state::Clipboard::new()));

/// Read or change the history. `f` calls nothing in Windows that can send a message: this window would answer it while
/// the state is still in use, and the shell would crash.
fn with<R>(f: impl FnOnce(&mut state::Clipboard) -> R) -> R {
    f(&mut CLIPBOARD.borrow_mut())
}

/// Starts keeping what is copied. `h` is the window that gets `WM_CLIPBOARDUPDATE`.
pub fn start(h: HWND) {
    // SAFETY: our own window; `stop` takes it off the list.
    if let Err(e) = unsafe { AddClipboardFormatListener(h) } {
        log(&format!("clipboard history: Windows doesn't report copies ({e})"));
        return;
    }
    with(|c| c.start());
}

/// Stops, and forgets everything.
pub fn stop(h: HWND) {
    // SAFETY: pairs with `start`.
    let _ = unsafe { RemoveClipboardFormatListener(h) };
    let todo = with(|c| c.stop());
    effects::run(todo);
    drop(reader::answers());
}

/// `WM_CLIPBOARDUPDATE`: something was copied.
pub fn changed() {
    let todo = with(|c| c.changed());
    effects::run(todo);
}

/// `WM_W12_CLIP`: a thread has read it.
pub fn arrived() {
    for (round, found) in reader::answers() {
        effects::arrived(round, found);
    }
}
