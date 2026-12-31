//! What a part of the window asks of the window that holds it.
//!
//! The window lays out its parts, so it knows them. A part that also knew the window could only be read, moved and tested
//! together with it. The few things a part needs from above are here: `fm_main` fills the table once, before the first
//! window, and leaves out nothing, because the program wouldn't compile. The calls are direct, not messages.

use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::IShellView;

use crate::files::state::{FmTab, FmWin, Node};

pub(crate) struct Asks {
    pub layout: fn(&mut FmWin),
    pub open: fn(&mut FmWin, &str, bool) -> bool,
    pub open_place: fn(HWND, Option<String>, Option<Vec<u8>>, bool),
    pub history: fn(&mut FmWin, i32),
    pub show_tab: fn(&mut FmWin),
    pub focus_view: fn(&mut FmTab),
    pub place_menu: fn(HWND, HWND, Node, POINT),
    pub view_ready: fn(&IShellView, HWND),
    pub found: fn(HWND) -> Option<Found>,
    pub found_gone: fn(HWND),
}

/// The results of a search, while they cover the list of the folder.
pub(crate) struct Found {
    /// The one that is chosen.
    pub path: Option<String>,
    pub total: i32,
}

static ASKS: OnceLock<Asks> = OnceLock::new();

pub(crate) fn fill(a: Asks) {
    let _ = ASKS.set(a);
}

/// Something appeared, went, or changed its size.
pub(crate) fn layout(w: &mut FmWin) {
    if let Some(a) = ASKS.get() {
        (a.layout)(w);
    }
}

/// Go to an address in the active tab. `select`: stay in its folder and select it.
pub(crate) fn open(w: &mut FmWin, address: &str, select: bool) -> bool {
    ASKS.get().is_some_and(|a| (a.open)(w, address, select))
}

/// Open a place of the sidebar or of This PC. The window must not be borrowed.
pub(crate) fn open_place(frame: HWND, path: Option<String>, pidl: Option<Vec<u8>>, new_tab: bool) {
    if let Some(a) = ASKS.get() {
        (a.open_place)(frame, path, pidl, new_tab);
    }
}

/// -1 = back, 1 = forward.
pub(crate) fn history(w: &mut FmWin, dir: i32) {
    if let Some(a) = ASKS.get() {
        (a.history)(w, dir);
    }
}

/// Another tab became the active one.
pub(crate) fn show_tab(w: &mut FmWin) {
    if let Some(a) = ASKS.get() {
        (a.show_tab)(w);
    }
}

/// Give the list of files the keyboard.
pub(crate) fn focus_view(t: &mut FmTab) {
    if let Some(a) = ASKS.get() {
        (a.focus_view)(t);
    }
}

/// The menu of a place; `at` is in the client area of `h`.
pub(crate) fn place_menu(h: HWND, frame: HWND, n: Node, at: POINT) {
    if let Some(a) = ASKS.get() {
        (a.place_menu)(h, frame, n, at);
    }
}

/// Results that cover the folder now. What is selected in the list behind them can't be seen, so nothing may use it.
pub(crate) fn found(frame: HWND) -> Option<Found> {
    ASKS.get().and_then(|a| (a.found)(frame))
}

/// The chosen result was deleted: it leaves the list if its file is gone.
pub(crate) fn found_gone(frame: HWND) {
    if let Some(a) = ASKS.get() {
        (a.found_gone)(frame);
    }
}

/// The Windows list made a new view: it needs our menu and our colors.
pub(crate) fn view_ready(view: &IShellView, frame: HWND) {
    if let Some(a) = ASKS.get() {
        (a.view_ready)(view, frame);
    }
}
