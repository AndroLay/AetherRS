//! Where the windows of an input method go: the letters being put together and the list to choose from, for
//! Chinese, Japanese, Korean and others.
//!
//! Windows places them at its own text cursor. A box AetherRS draws itself has none, so they would open in a
//! corner of the window, or of the screen. Such a box says with `here` where its cursor is while it draws it, and
//! `place` tells the input method just before it takes a key. Nothing is asked or sent while drawing, because the
//! answer comes back as a message and the program may still hold its own data then. Without an input method, none
//! of this runs.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::LOGFONTW;
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, ImmGetContext, ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionFontW,
    ImmSetCompositionWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;

/// The key code of a key the input method keeps for itself.
pub(crate) const PROCESS_KEY: u16 = 0xE5;

/// The window that had the keyboard while its cursor was drawn, and the cursor in pixels: left, top, bottom.
#[derive(Clone, Copy)]
struct Spot {
    window: isize,
    left: i32,
    top: i32,
    bottom: i32,
}

thread_local! {
    static SPOT: Cell<Option<Spot>> = const { Cell::new(None) };
}

/// Notes where the text cursor is, in pixels of the window. For a box that is drawn, also while it is empty.
pub fn here(left: f32, top: f32, bottom: f32) {
    // SAFETY: plain query for this thread; no window is a valid answer.
    let window = unsafe { GetFocus() }.0 as isize;
    SPOT.set(Some(Spot { window, left: left.round() as i32, top: top.round() as i32, bottom: bottom.round() as i32 }));
}

/// Puts the windows of the input method at the noted cursor, if it belongs to this window.
pub(crate) fn place(h: HWND) {
    let Some(s) = SPOT.get() else { return };
    // Drawn before the window had the keyboard: it is this one, unless Windows' own box is typed in.
    if s.window != h.0 as isize && (s.window != 0 || own_box(h)) {
        return;
    }
    let at = POINT { x: s.left, y: s.top };
    let line = RECT { left: s.left, top: s.top, right: s.left + 1, bottom: s.bottom };
    // SAFETY: a window of this thread; its input context is given back, and the structures live until the calls end.
    unsafe {
        let ctx = ImmGetContext(h);
        if ctx.is_invalid() {
            return;
        }
        let letters = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: at, ..Default::default() };
        let _ = ImmSetCompositionWindow(ctx, &letters);
        // The list may stand below or above the line, never on it.
        let list = CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_EXCLUDE, ptCurrentPos: at, rcArea: line };
        let _ = ImmSetCandidateWindow(ctx, &list);
        let font = LOGFONTW { lfHeight: -((s.bottom - s.top) * 7 / 10).max(12), ..Default::default() };
        let _ = ImmSetCompositionFontW(ctx, &font);
        let _ = ImmReleaseContext(h, ctx);
    }
}

/// Whether this is one of Windows' edit boxes, which places these windows itself.
fn own_box(h: HWND) -> bool {
    let mut name = [0u16; 16];
    // SAFETY: the buffer outlives the call.
    let n = unsafe { GetClassNameW(h, &mut name) } as usize;
    let name = String::from_utf16_lossy(&name[..n.min(name.len())]).to_ascii_lowercase();
    name == "edit" || name.starts_with("richedit")
}
