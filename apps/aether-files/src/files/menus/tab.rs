//! The menu of a tab.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, InvalidateRect};

use crate::files::nav::tabs::{fm_close_tab, fm_new_tab, fm_new_tab_at, fm_reopen_closed_tab};
use crate::files::state::FmWin;
use crate::files::win::{fm_status, fm_tab_path};

/// Tab context menu, like Windows 11 Explorer (plus reopen closed tab).
pub(crate) fn fm_tab_menu(w: &mut FmWin, index: i32, x: i32, y: i32) {
    use crate::files::popup::{FmMenuItem, show_animated_menu};
    let n = w.tabs.n;
    let path = fm_tab_path(w, index);
    let has_closed = crate::files::nav::tabs::can_reopen();
    let items = vec![
        FmMenuItem::action(1, "\u{E710}", "New tab", "Ctrl+T", false, true),
        FmMenuItem::action(2, "\u{E8C8}", "Duplicate tab", "", false, path.is_some()),
        FmMenuItem::action(3, "\u{E8A7}", "Move to new window", "", false, path.is_some()),
        FmMenuItem::sep(),
        FmMenuItem::action(4, "\u{E711}", "Close tab", "Ctrl+W", false, true),
        FmMenuItem::action(5, "", "Close other tabs", "", false, n > 1),
        FmMenuItem::action(6, "", "Close tabs to the right", "", false, index < n - 1),
        FmMenuItem::sep(),
        FmMenuItem::action(7, "\u{E7A7}", "Reopen closed tab", "Ctrl+Shift+T", false, has_closed),
    ];
    let mut pt = POINT { x, y };
    let _ = unsafe { ClientToScreen(w.h, &mut pt) };
    let anchor = RECT { left: pt.x, top: pt.y, right: pt.x + 1, bottom: pt.y + 1 };
    let Some(id) = show_animated_menu(w.h, w.dark, w.accent, anchor, items) else { return };
    match id {
        1 => fm_new_tab(w),
        2 => {
            if let Some(p) = path {
                fm_new_tab_at(w, &p);
            }
        }
        3 => {
            if let Some(p) = path {
                if crate::files::frames::open::fm_open(Some(&p), false).is_some() {
                    // The new window is open: the original tab is closed (this may close this window if it was the last tab).
                    fm_close_tab(w, index);
                    return;
                }
                fm_status(w, "The new window could not be opened", true);
            }
        }
        4 => {
            fm_close_tab(w, index);
            return;
        }
        5 => {
            for j in (index + 1..n).rev() {
                fm_close_tab(w, j);
            }
            for j in (0..index).rev() {
                fm_close_tab(w, j);
            }
        }
        6 => {
            for j in (index + 1..n).rev() {
                fm_close_tab(w, j);
            }
        }
        7 => fm_reopen_closed_tab(w),
        _ => {}
    }
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
}
