//! Opens and closes the terminal below the files; the two follow each other from folder to folder.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

use crate::files::term;
use crate::files::layout::{fm_focus_view, fm_layout};
use crate::files::state::FmWin;
use crate::files::term_focus::{term_has_focus, term_held_hwnd, term_hold_focus, term_release_hold};
use crate::files::win::{cur_path, fm_active, fm_status};

/// Ctrl+Shift+`: show/hide the terminal panel (the session stays alive while hidden, like Dolphin).
pub(crate) fn term_toggle(w: &mut FmWin) {
    if w.term.0.is_null() {
        let mut dir = cur_path(w);
        if dir.is_empty() {
            dir = std::env::var("USERPROFILE").unwrap_or_default();
        }
        match term::term_open(w.h, &dir, w.dark) {
            Some(h) => w.term = h,
            None => {
                fm_status(w, "The terminal could not be started", true);
                return;
            }
        }
        w.term_on = true;
    } else {
        w.term_on = !w.term_on;
    }
    fm_layout(w);
    if w.term_on {
        term::term_focus(w.term);
        term_follow(w);
    } else {
        term_release_hold(w.h);
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
    }
    unsafe {
        let _ = InvalidateRect(Some(w.h), None, false);
    }
}

/// The shell in the panel exited (`exit`): close the panel.
pub(crate) fn term_closed(w: &mut FmWin, h: HWND) {
    if w.term != h || w.term.0.is_null() {
        return;
    }
    term_release_hold(w.h);
    let had_focus = unsafe { GetFocus() } == w.term;
    unsafe {
        let _ = DestroyWindow(w.term);
    }
    w.term = HWND::default();
    w.term_on = false;
    fm_layout(w);
    if had_focus {
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
    }
    unsafe {
        let _ = InvalidateRect(Some(w.h), None, false);
    }
}

/// The terminal panel shell changed folders (cd, z, Set-Location): File Explorer follows.
/// Focus stays in the terminal so the user can keep typing.
pub(crate) fn term_cwd(w: &mut FmWin, path: &str) {
    if w.term.0.is_null() || !w.term_on {
        return;
    }
    let norm = |s: &str| {
        let t = s.trim_end_matches('\\');
        if t.len() == 2 && t.ends_with(':') { format!("{}\\", t) } else { t.to_string() }
    };
    let want = norm(path);
    if want.is_empty() || norm(&cur_path(w)).eq_ignore_ascii_case(&want) {
        return;
    }
    if !std::path::Path::new(&want).is_dir() {
        return;
    }
    let had_focus = term_has_focus(w) || term_held_hwnd(w.h) == Some(w.term);
    if had_focus {
        term_hold_focus(w.h, w.term, 1500);
    }
    if crate::files::nav::browse::fm_navigate(w, &want) && had_focus {
        unsafe {
            let _ = SetFocus(Some(w.term));
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(w.term),
                term::WM_TERM_REFOCUS,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            );
        }
    }
}

pub(crate) fn term_focus_toggle(w: &mut FmWin) {
    if w.term.0.is_null() || !w.term_on {
        term_toggle(w);
        return;
    }
    if term_has_focus(w) {
        term_release_hold(w.h);
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
    } else {
        unsafe {
            let _ = SetFocus(Some(w.term));
        }
    }
}

/// The active folder changed: the terminal panel follows (when the shell is idle).
pub(crate) fn term_follow(w: &mut FmWin) {
    if w.term.0.is_null() || !w.term_on {
        return;
    }
    let dir = cur_path(w);
    if !dir.is_empty() {
        term::term_sync(w.term, &dir);
    }
}
