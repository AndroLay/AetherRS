//! Windows of other programs: going to one, closing, minimizing and hiding it. Windows refuses this for programs that
//! run as administrator, and then the person is told instead of nothing happening.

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
    crate::shell::toast::hk_toast("Windows does not allow this: the app runs as administrator", 0xE7BA);
}

/// Windows that were maximized when they were minimized from the dock. They come back with `SW_MAXIMIZE` instead of
/// their normal size. An entry goes away when `activate_window` restores the window or on `EVENT_SYSTEM_MINIMIZEEND`.
static DOCK_MIN_ZOOMED: SyncCell<RefCell<Vec<HWND>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Minimizes a window from the dock. A maximized one is remembered first, so that it comes back maximized.
pub fn minimize_dock_window(h: HWND) {
    if !show(h, SW_MINIMIZE) {
        return;
    }
    unsafe {
        if IsZoomed(h).as_bool() {
            let mut v = DOCK_MIN_ZOOMED.borrow_mut();
            v.retain(|&w| w != h && IsWindow(Some(w)).as_bool());
            if v.len() >= 32 {
                v.remove(0);
            }
            v.push(h);
        }
    }
}

/// Drops the note that `h` was maximized; true when there was one.
pub fn take_dock_zoomed(h: HWND) -> bool {
    let mut v = DOCK_MIN_ZOOMED.borrow_mut();
    let before = v.len();
    v.retain(|&w| w != h);
    v.len() != before
}

/// Restores a minimized window and gives it the focus.
pub fn activate_window(h: HWND) {
    unsafe {
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let has_wp = GetWindowPlacement(h, &mut wp).is_ok();
        let restore_max = take_dock_zoomed(h)
            || (has_wp && (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0);
        if IsIconic(h).as_bool() {
            // Keep it maximized when it was, no matter if it was minimized from the dock, its title bar or with
            // Win+D.
            let cmd = if restore_max { SW_SHOWMAXIMIZED } else { SW_RESTORE };
            let _ = ShowWindowAsync(h, cmd);
            let _ = SetForegroundWindow(h);
            raise_async(h);
            if !restore_max && GetForegroundWindow() != h {
                SwitchToThisWindow(h, true);
            }
            return;
        }
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            if IsZoomed(h).as_bool() {
                raise_async(h);
                let _ = SetForegroundWindow(h);
            } else {
                SwitchToThisWindow(h, true);
            }
        }
    }
}

/// BringWindowToTop for another app's window without waiting for that app.
fn raise_async(h: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOP, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };
    // SAFETY: only changes the z-order; a dead window just fails.
    let _ = unsafe {
        SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS)
    };
}
