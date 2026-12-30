//! Closing, minimizing and hiding windows of other programs. Windows refuses this for programs that run as
//! administrator, and then the person is told instead of nothing happening.

use super::prelude::*;

/// Ask a window to close. False = Windows did not deliver it.
pub fn close(h: HWND) -> bool {
    post(h, WM_CLOSE, 0)
}

/// Like the X in the title bar.
pub fn close_by_menu(h: HWND) -> bool {
    post(h, WM_SYSCOMMAND, SC_CLOSE as usize)
}

/// `ShowWindowAsync` for a click of the person.
pub fn show(h: HWND, cmd: SHOW_WINDOW_CMD) -> bool {
    // SAFETY: a window that is gone only gives false.
    let ok = unsafe { ShowWindowAsync(h, cmd) }.as_bool();
    if !ok {
        refused(h);
    }
    ok
}

fn post(h: HWND, msg: u32, wp: usize) -> bool {
    // SAFETY: a message without pointers; a window that is gone gives an error.
    let ok = unsafe { PostMessageW(Some(h), msg, WPARAM(wp), LPARAM(0)) }.is_ok();
    if !ok {
        refused(h);
    }
    ok
}

fn refused(h: HWND) {
    // SAFETY: IsWindow takes any handle.
    if !unsafe { IsWindow(Some(h)) }.as_bool() {
        return;
    }
    log("window: Windows refused a command to a window of another program");
    super::hotkeys::hk_toast("Windows does not allow this: the app runs as administrator", 0xE7BA);
}
