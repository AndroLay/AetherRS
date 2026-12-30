//! Keeps the keyboard in the terminal: the Windows list takes it whenever a folder was opened or changed.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;

use crate::files::state::FmWin;

std::thread_local! {
    /// Per-frame temporary focus hold so ExplorerBrowser's async `OnViewCreated` / `OnNavigationComplete` /
    /// `IShellView::Refresh` cannot steal keyboard focus out of the F4 terminal after `cd` or file commands.
    /// Stored outside `FmWin` so reentrant COM callbacks can query it safely while `FmWin` is borrowed.
    static TERM_HOLD: std::cell::RefCell<std::collections::HashMap<isize, (HWND, std::time::Instant)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub(crate) fn term_hold_focus(frame: HWND, term: HWND, ms: u64) {
    if frame.0.is_null() || term.0.is_null() {
        return;
    }
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    TERM_HOLD.with(|m| {
        m.borrow_mut().insert(frame.0 as isize, (term, until));
    });
}

pub(crate) fn term_release_hold(frame: HWND) {
    TERM_HOLD.with(|m| {
        m.borrow_mut().remove(&(frame.0 as isize));
    });
}

/// Returns the terminal HWND if a focus-protection hold is currently active for `frame`.
pub(crate) fn term_held_hwnd(frame: HWND) -> Option<HWND> {
    let now = std::time::Instant::now();
    TERM_HOLD.with(|m| {
        let mut map = m.borrow_mut();
        let &(term, until) = map.get(&(frame.0 as isize))?;
        if now > until || unsafe { !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(term).as_bool() } {
            map.remove(&(frame.0 as isize));
            return None;
        }
        Some(term)
    })
}

/// True when `frame`'s built-in terminal currently owns focus OR is under an active focus-hold window.
/// Safe to call inside reentrant COM callbacks (`OnViewCreated`) without borrowing `FmWin`.
pub(crate) fn term_wants_focus(frame: HWND) -> Option<HWND> {
    if let Some(th) = term_held_hwnd(frame) {
        return Some(th);
    }
    let f = unsafe { GetFocus() };
    if f.0.is_null() {
        return None;
    }
    if unsafe { windows::Win32::UI::WindowsAndMessaging::GetAncestor(f, windows::Win32::UI::WindowsAndMessaging::GA_ROOT) } != frame {
        return None;
    }
    let mut cls = [0u16; 32];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(f, &mut cls) }.max(0) as usize;
    if String::from_utf16_lossy(&cls[..n.min(cls.len())]) == "AetherRSFilesTerm" {
        return Some(f);
    }
    None
}

/// Focus the terminal panel when visible (Ctrl+` from the folder view).
pub(crate) fn term_has_focus(w: &FmWin) -> bool {
    !w.term.0.is_null() && unsafe { GetFocus() } == w.term
}
