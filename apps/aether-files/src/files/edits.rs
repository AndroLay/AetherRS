//! The address box and the search box: text boxes of Windows with our keys, colors, and hint.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, VK_BACK, VK_CONTROL, VK_DELETE, VK_LEFT, VK_MENU, VK_RIGHT, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, ES_AUTOHSCROLL, GetClassNameW, GetWindowTextLengthW, GetWindowTextW, HMENU, SendMessageW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_NCDESTROY, WM_PAINT, WS_CHILD, WS_VISIBLE,
};
use windows::core::{PCSTR, w};

use crate::fm_logic::{w12_edit_next_word, w12_edit_prev_word};
use crate::wide::{from_wide, pcw, to_wide_z};

pub(crate) const EDIT_SUBCLASS_ID: usize = 0x5731_4544;
const EM_GETSEL_MSG: u32 = 0x00B0;
const EM_SETSEL_MSG: u32 = 0x00B1;
const EM_SCROLLCARET_MSG: u32 = 0x00B7;
const EM_REPLACESEL_MSG: u32 = 0x00C2;

thread_local! {
    /// Tracks `(anchor, caret)` for `Ctrl+Shift+Left`/`Right` selection in subclassed EDIT controls.
    static EDIT_SEL: RefCell<HashMap<isize, (usize, usize)>> = RefCell::new(HashMap::new());
}

fn edit_text_utf16(h: HWND) -> Vec<u16> {
    let len = unsafe { GetWindowTextLengthW(h) }.max(0) as usize;
    let mut buf = vec![0u16; len + 1];
    let n = unsafe { GetWindowTextW(h, &mut buf) }.max(0) as usize;
    buf.truncate(n.min(len));
    buf
}

fn edit_get_sel(h: HWND) -> (usize, usize) {
    let mut start: u32 = 0;
    let mut end: u32 = 0;
    unsafe {
        let _ = SendMessageW(
            h,
            EM_GETSEL_MSG,
            Some(WPARAM(&mut start as *mut u32 as usize)),
            Some(LPARAM(&mut end as *mut u32 as isize)),
        );
    }
    (start as usize, end as usize)
}

fn edit_set_sel(h: HWND, anchor: usize, caret: usize) {
    unsafe {
        let _ = SendMessageW(h, EM_SETSEL_MSG, Some(WPARAM(anchor)), Some(LPARAM(caret as isize)));
        let _ = SendMessageW(h, EM_SCROLLCARET_MSG, Some(WPARAM(0)), Some(LPARAM(0)));
    }
}

/// Enable native Windows Explorer filesystem path autocomplete (`SHAutoComplete`) on the address EDIT.
pub(crate) fn enable_path_autocomplete(edit: HWND) {
    const SHACF_FILESYSTEM: u32 = 0x0000_0001;
    const SHACF_AUTOSUGGEST_FORCE_ON: u32 = 0x1000_0000;
    const SHACF_AUTOAPPEND_FORCE_ON: u32 = 0x4000_0000;
    // SAFETY: the documented type of SHAutoComplete.
    unsafe {
        let Ok(dll) = LoadLibraryW(w!("shlwapi.dll")) else { return };
        if let Some(p) = GetProcAddress(dll, PCSTR(b"SHAutoComplete\0".as_ptr())) {
            let f: unsafe extern "system" fn(HWND, u32) -> i32 = std::mem::transmute(p);
            let _ = f(edit, SHACF_FILESYSTEM | SHACF_AUTOSUGGEST_FORCE_ON | SHACF_AUTOAPPEND_FORCE_ON);
        }
    }
}

/// Subclass for File Explorer address & search EDIT boxes: adds standard Windows Explorer editing
/// (`Ctrl+Backspace`, `Ctrl+Delete`, `Ctrl+Left`/`Ctrl+Right`, `Ctrl+Shift+Left`/`Right`, `Ctrl+A`)
/// with path-segment word boundaries and Undo support (`EM_REPLACESEL`).
pub(crate) unsafe extern "system" fn path_edit_subclass(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    ref_data: usize,
) -> LRESULT {
    crate::files::win::guard_wndproc(
        "edits::path_edit_subclass",
        || unsafe { path_edit_subclass_inner(h, msg, wp, lp, uid, ref_data) },
        || unsafe { DefSubclassProc(h, msg, wp, lp) },
    )
}

unsafe fn path_edit_subclass_inner(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _uid: usize,
    _ref_data: usize,
) -> LRESULT {
    match msg {
        WM_CHAR => {
            // Suppress control characters emitted by Ctrl+Backspace (0x7F DEL box) and Ctrl+A (0x01 beep).
            if wp.0 == 0x7F || wp.0 == 0x01 {
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            EDIT_SEL.with(|m| {
                m.borrow_mut().remove(&(h.0 as isize));
            });
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            let alt = GetKeyState(VK_MENU.0 as i32) < 0;

            if ctrl && !alt {
                if vk == b'A' as u16 && !shift {
                    EDIT_SEL.with(|m| { m.borrow_mut().remove(&(h.0 as isize)); });
                    let _ = SendMessageW(h, EM_SETSEL_MSG, Some(WPARAM(0)), Some(LPARAM(-1)));
                    return LRESULT(0);
                }
                if vk == VK_BACK.0 && !shift {
                    EDIT_SEL.with(|m| { m.borrow_mut().remove(&(h.0 as isize)); });
                    let (s, e) = edit_get_sel(h);
                    if s == e {
                        let units = edit_text_utf16(h);
                        let prev = w12_edit_prev_word(&units, s);
                        if prev < s {
                            edit_set_sel(h, prev, s);
                            let empty = [0u16; 1];
                            let _ = SendMessageW(h, EM_REPLACESEL_MSG, Some(WPARAM(1)), Some(LPARAM(empty.as_ptr() as isize)));
                        }
                    } else {
                        let empty = [0u16; 1];
                        let _ = SendMessageW(h, EM_REPLACESEL_MSG, Some(WPARAM(1)), Some(LPARAM(empty.as_ptr() as isize)));
                    }
                    return LRESULT(0);
                }
                if vk == VK_DELETE.0 && !shift {
                    EDIT_SEL.with(|m| { m.borrow_mut().remove(&(h.0 as isize)); });
                    let (s, e) = edit_get_sel(h);
                    if s == e {
                        let units = edit_text_utf16(h);
                        let next = w12_edit_next_word(&units, e);
                        if next > e {
                            edit_set_sel(h, e, next);
                            let empty = [0u16; 1];
                            let _ = SendMessageW(h, EM_REPLACESEL_MSG, Some(WPARAM(1)), Some(LPARAM(empty.as_ptr() as isize)));
                        }
                    } else {
                        let empty = [0u16; 1];
                        let _ = SendMessageW(h, EM_REPLACESEL_MSG, Some(WPARAM(1)), Some(LPARAM(empty.as_ptr() as isize)));
                    }
                    return LRESULT(0);
                }
                if vk == VK_LEFT.0 || vk == VK_RIGHT.0 {
                    let left = vk == VK_LEFT.0;
                    let units = edit_text_utf16(h);
                    let (s, e) = edit_get_sel(h);
                    let (anchor, caret) = EDIT_SEL.with(|m| {
                        let map = m.borrow();
                        if let Some(&(a, c)) = map.get(&(h.0 as isize)) {
                            if (a.min(c), a.max(c)) == (s, e) {
                                return (a, c);
                            }
                        }
                        if left { (e, s) } else { (s, e) }
                    });
                    let target = if left {
                        w12_edit_prev_word(&units, caret)
                    } else {
                        w12_edit_next_word(&units, caret)
                    };
                    if shift {
                        EDIT_SEL.with(|m| {
                            m.borrow_mut().insert(h.0 as isize, (anchor, target));
                        });
                        edit_set_sel(h, anchor, target);
                    } else {
                        EDIT_SEL.with(|m| {
                            m.borrow_mut().remove(&(h.0 as isize));
                        });
                        edit_set_sel(h, target, target);
                    }
                    return LRESULT(0);
                }
            }
            if !shift && vk != VK_SHIFT.0 && vk != VK_CONTROL.0 && vk != VK_MENU.0 {
                EDIT_SEL.with(|m| {
                    m.borrow_mut().remove(&(h.0 as isize));
                });
            }
        }
        WM_NCDESTROY => {
            EDIT_SEL.with(|m| {
                m.borrow_mut().remove(&(h.0 as isize));
            });
            HINTS.with(|m| {
                m.borrow_mut().remove(&(h.0 as isize));
            });
            let _ = RemoveWindowSubclass(h, Some(path_edit_subclass), EDIT_SUBCLASS_ID);
        }
        WM_PAINT => {
            let r = DefSubclassProc(h, msg, wp, lp);
            paint_hint(h);
            return r;
        }
        _ => {}
    }
    // Only messages that can change the text (asking for its length is itself a message to this proc).
    const TEXT_MSGS: [u32; 8] = [WM_CHAR, WM_KEYDOWN, 0x000C /* WM_SETTEXT */, 0x0300 /* CUT */, 0x0302 /* PASTE */, 0x0303 /* CLEAR */, 0x0304 /* UNDO */, 0x00C2 /* EM_REPLACESEL */];
    if !TEXT_MSGS.contains(&msg) {
        return DefSubclassProc(h, msg, wp, lp);
    }
    let was_empty = GetWindowTextLengthW(h) == 0;
    let r = DefSubclassProc(h, msg, wp, lp);
    if was_empty != (GetWindowTextLengthW(h) == 0) {
        // The hint appears or goes away.
        let _ = InvalidateRect(Some(h), None, true);
    }
    r
}

thread_local! {
    /// Hint text of our edit boxes. Windows' own cue banner is too faint to read on a dark box.
    static HINTS: RefCell<HashMap<isize, String>> = RefCell::new(HashMap::new());
}

pub(crate) fn set_hint(h: HWND, s: &str) {
    let changed = HINTS.with(|m| m.borrow_mut().insert(h.0 as isize, s.to_string()).as_deref() != Some(s));
    if changed {
        let _ = unsafe { InvalidateRect(Some(h), None, true) };
    }
}

fn paint_hint(h: HWND) {
    use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC, DT_END_ELLIPSIS, DT_LEFT, DT_VCENTER, HFONT};
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, WM_GETFONT};
    if unsafe { GetWindowTextLengthW(h) } != 0 {
        return;
    }
    let Some(s) = HINTS.with(|m| m.borrow().get(&(h.0 as isize)).cloned()) else { return };
    let sub = crate::files::chrome::pal(crate::files::chrome::DARK.load(std::sync::atomic::Ordering::Relaxed)).sub;
    // SAFETY: the DC is released here; the font belongs to the edit box.
    unsafe {
        let mut rc = RECT::default();
        let _ = GetClientRect(h, &mut rc);
        let f = HFONT(SendMessageW(h, WM_GETFONT, None, None).0 as *mut c_void);
        let dc = GetDC(Some(h));
        crate::files::chrome::text(dc, &rc, &s, sub, f, DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS);
        ReleaseDC(Some(h), dc);
    }
}

/// True when focus moved to Windows' `SHAutoComplete` dropdown popup so we don't hide the address bar.
pub(crate) fn focus_is_autosuggest_dropdown() -> bool {
    let f = unsafe { GetFocus() };
    if f.0.is_null() {
        return false;
    }
    let mut cls = [0u16; 64];
    let n = unsafe { GetClassNameW(f, &mut cls) }.max(0) as usize;
    let name = from_wide(&cls[..n.min(cls.len())]);
    name.eq_ignore_ascii_case("Auto-Suggest Dropdown")
}

/// Create a child EDIT (id 101 = address, 102 = search). None on failure.
pub(crate) fn make_edit(parent: HWND, id: usize, inst: HINSTANCE) -> Option<HWND> {
    let cls = to_wide_z("EDIT");
    let empty = to_wide_z("");
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
    // SAFETY: the local UTF-16 buffer lives for the call; parent comes from the system.
    let created = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls),
            pcw(&empty),
            style,
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(id as *mut c_void)),
            Some(inst),
            None,
        )
    };
    match created {
        Ok(x) if !x.0.is_null() => Some(x),
        _ => None,
    }
}
