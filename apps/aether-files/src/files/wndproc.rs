//! Window procedures of the file manager's windows and of its hidden message window.
//! Pattern: each branch returns Option<LRESULT>; None means DefWindowProcW. The fn bodies are already unsafe (edition 2021).

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::zeroed;
use std::slice::from_raw_parts;

use windows::core::{w, PCSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DeleteObject, EndPaint, GetStockObject, InvalidateRect, SetBkColor, SetTextColor, DEFAULT_GUI_FONT, HDC,
    HGDIOBJ, PAINTSTRUCT,
};
use windows::Win32::Graphics::Dwm::DwmDefWindowProc;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, VK_BACK, VK_CONTROL, VK_DELETE, VK_LEFT, VK_MENU, VK_RIGHT, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClassNameW, GetWindowTextLengthW, GetWindowTextW, ShowWindow, EN_KILLFOCUS,
    EN_SETFOCUS, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, WINDOW_EX_STYLE, WM_ACTIVATE, WM_ACTIVATEAPP,
    WM_CHAR, WM_COMMAND, WM_KEYDOWN, SetTimer, WM_NCCALCSIZE, WM_NCHITTEST, DestroyIcon, KillTimer, PostQuitMessage,
    SendMessageW, SetWindowPos, CREATESTRUCTW, ES_AUTOHSCROLL, HICON, HMENU, ICON_SMALL, SWP_NOACTIVATE, SWP_NOZORDER,
    WINDOW_STYLE, WM_COPYDATA, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_NCCREATE, WM_NCDESTROY,
    WM_PAINT, WM_SETFONT, WM_SETICON, WM_SIZE, WM_TIMER, WS_CHILD, WS_EX_CLIENTEDGE, WS_VISIBLE,
};

use crate::fm_logic::{w12_edit_next_word, w12_edit_prev_word, W12FM_MAXTABS};
use crate::files::app::{
    dpi_of, fm_layout, fm_tab_destroy, fm_tab_navigated, fm_tab_navigation_failed, fm_win_rc, fm_with_win, free_pidl, px,
};
use crate::files::bar::{fm_init_bar, fm_mouse, fm_paint, fm_refresh_selection, fm_rgb};
use crate::files::frame::{fm_bind_hwnd, fm_count, fm_hinstance, fm_open_from_command_line, fm_take_by_hwnd};
use crate::files::state::{
    COPY_TAG, FM_CMDH_DIP, FM_NAVH_DIP, FM_TABH_DIP, FM_TIMER_SEL, MSG_NAV_COMPLETE, MSG_NAV_FAILED,
};
use crate::wide::{from_wide, pcw, to_wide_z};

const EDIT_SUBCLASS_ID: usize = 0x5731_4544;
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
fn enable_path_autocomplete(edit: HWND) {
    const SHACF_FILESYSTEM: u32 = 0x0000_0001;
    const SHACF_AUTOSUGGEST_FORCE_ON: u32 = 0x1000_0000;
    const SHACF_AUTOAPPEND_FORCE_ON: u32 = 0x4000_0000;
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
unsafe extern "system" fn path_edit_subclass(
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
fn focus_is_autosuggest_dropdown() -> bool {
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
fn make_edit(parent: HWND, id: usize, inst: HINSTANCE) -> Option<HWND> {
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

/// WM_CREATE: two EDITs, the default font, then fill the bar.
fn on_create(h: HWND) -> LRESULT {
    if fm_win_rc(h).is_none() {
        return LRESULT(-1);
    }
    let inst = fm_hinstance();
    let addr = make_edit(h, 101, inst);
    let search = make_edit(h, 102, inst);
    let (addr, search) = match (addr, search) {
        (Some(a), Some(s)) => (a, s),
        _ => return LRESULT(-1),
    };
    fm_with_win(h, |w| {
        w.addr = addr;
        w.search = search;
    });
    // Segoe UI 9 pt like Explorer; deleted in WM_NCDESTROY.
    let font = crate::files::chrome::ui_font(dpi_of(h));
    fm_with_win(h, |w| {
        w.font = font;
    });
    // SAFETY: addr and search were just created above and are still valid.
    unsafe {
        let _ = SendMessageW(addr, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(0)));
        let _ = SendMessageW(search, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(0)));
        let _ = SetWindowSubclass(addr, Some(path_edit_subclass), EDIT_SUBCLASS_ID, 0);
        let _ = SetWindowSubclass(search, Some(path_edit_subclass), EDIT_SUBCLASS_ID, 0);
    }
    enable_path_autocomplete(addr);
    // The address box starts as a breadcrumb; the EDIT appears on click or Ctrl+L.
    unsafe {
        let _ = ShowWindow(addr, SW_HIDE);
    }
    fm_with_win(h, |w| {
        fm_init_bar(w);
    });
    // Tabs in the title bar: recompute the non-client area, then extend the DWM frame.
    unsafe {
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    crate::files::chrome::extend_frame(h);
    LRESULT(0)
}

/// WM_SIZE: redo the layout and flush frame chrome without tearing down DWM frame on every pixel.
fn on_size(h: HWND, lp: LPARAM) -> LRESULT {
    if fm_with_win(h, |w| fm_layout(w)).is_none() {
        // Resized while the state is in use: lay out as soon as it is free, or the panes stay misplaced.
        unsafe { SetTimer(Some(h), crate::files::state::FM_TIMER_REPAINT, 30, None) };
        return LRESULT(0);
    }
    let _ = lp;
    crate::files::app::fm_flush_paint(h);
    LRESULT(0)
}

/// WM_DPICHANGED: use the rectangle suggested by the system (lParam).
fn on_dpi_changed(h: HWND, lp: LPARAM) -> LRESULT {
    if lp.0 != 0 {
        // SAFETY: the system passes a valid RECT in lParam of WM_DPICHANGED.
        let sr = unsafe { *(lp.0 as *const RECT) };
        // SAFETY: h is the frame window being processed.
        unsafe {
            let _ = SetWindowPos(
                h,
                None,
                sr.left,
                sr.top,
                sr.right - sr.left,
                sr.bottom - sr.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    fm_with_win(h, |w| {
        let font = crate::files::chrome::ui_font(dpi_of(h));
        unsafe {
            let _ = SendMessageW(w.addr, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            let _ = SendMessageW(w.search, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            if !w.font.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(w.font.0));
            }
        }
        w.font = font;
        fm_layout(w);
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
        if !w.sidebar.0.is_null() {
            let _ = unsafe { InvalidateRect(Some(w.sidebar), None, false) };
        }
        if !w.details_pane.0.is_null() {
            let _ = unsafe { InvalidateRect(Some(w.details_pane), None, false) };
        }
    });
    LRESULT(0)
}

/// WM_PAINT: BeginPaint, FmPaint when the window exists, then EndPaint.
fn on_paint(h: HWND) -> LRESULT {
    let mut ps: PAINTSTRUCT = unsafe { zeroed() };
    // SAFETY: ps lives for the call; h is the frame window.
    let dc = unsafe { BeginPaint(h, &mut ps) };
    if fm_with_win(h, |w| fm_paint(w, dc)).is_none() {
        // The state is in use (a paint during a nested message loop). EndPaint would mark the window as
        // painted and leave white strips behind, so try again shortly.
        unsafe { SetTimer(Some(h), crate::files::state::FM_TIMER_REPAINT, 30, None) };
    }
    // SAFETY: BeginPaint/EndPaint pair for h.
    unsafe {
        let _ = EndPaint(h, &ps);
    }
    LRESULT(0)
}

thread_local! {
    /// Finished navigations (window, tab id, owned PIDL) that arrived while the window state was in use.
    static NAV_WAITING: RefCell<Vec<(isize, i32, isize)>> = const { RefCell::new(Vec::new()) };
}

/// Update a tab after its navigation finished. False when the window state is in use.
fn nav_complete(h: HWND, id: i32, pidl: *const windows::Win32::UI::Shell::Common::ITEMIDLIST) -> bool {
    fm_with_win(h, |w| {
        let pos = (0..w.tabs.n.max(0) as usize).find(|&i| i < W12FM_MAXTABS && w.tabs.id[i] == id);
        let flat = pos.is_some_and(|p| crate::files::flat::on_navigated(&w.tab[p]));
        fm_tab_navigated(w, id, pidl);
        if flat {
            let s = pos.map(|p| crate::files::flat::banner(&w.tab[p])).unwrap_or_default();
            crate::files::app::fm_status(w, &s, false);
        }
    })
    .is_some()
}

/// Status text from a background job: lParam = Box<(text, is an error)>.
const MSG_NOTE: u32 = 0x8000 + 0x35;

pub(crate) fn post_note(frame: isize, text: String, error: bool) {
    let raw = Box::into_raw(Box::new((text, error)));
    // SAFETY: the window takes ownership; if it is gone the box is freed here.
    unsafe {
        let h = HWND(frame as *mut c_void);
        if windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(h), MSG_NOTE, WPARAM(0), LPARAM(raw as isize)).is_err() {
            drop(Box::from_raw(raw));
        }
    }
}

/// WM_CTLCOLOREDIT: edit box text and background colors. None when the brush does not exist yet.
fn on_ctl_color_edit(h: HWND, wp: WPARAM) -> Option<LRESULT> {
    fm_with_win(h, |w| {
        if w.edit_brush.0.is_null() {
            return None;
        }
        let hdc = HDC(wp.0 as *mut c_void);
        let text = fm_rgb(w.pal.text);
        let panel = fm_rgb(crate::files::chrome::box_color(w.dark));
        // SAFETY: wp holds the HDC given by the system for WM_CTLCOLOREDIT.
        unsafe {
            let _ = SetTextColor(hdc, text);
            let _ = SetBkColor(hdc, panel);
        }
        Some(LRESULT(w.edit_brush.0 as isize))
    })
    .flatten()
}

/// WM_DESTROY: stop timers, release all tabs, then release the small icon that was set.
fn apply_files_surface(h: HWND) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE};
    let st = crate::ini::IniStore::new();
    let surf = st.get("files", "surface").unwrap_or_else(|| "mica".into()).to_ascii_lowercase();
    let backdrop: u32 = match surf.as_str() {
        "glass" | "acrylic" => 3, // DWMSBT_TRANSIENTWINDOW (Acrylic glassmorphism)
        "solid" => 1,             // DWMSBT_NONE
        _ => 2,                   // DWMSBT_MAINWINDOW (Mica)
    };
    let opacity: i32 = st
        .get("files", "opacity")
        .and_then(|v| v.trim().parse::<i32>().ok())
        .unwrap_or(100)
        .clamp(20, 100);
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, GWL_EXSTYLE, LWA_ALPHA, WS_EX_LAYERED,
    };
    unsafe {
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        if opacity < 100 {
            let _ = SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
            let alpha = ((opacity as f32 / 100.0) * 255.0).round().clamp(51.0, 255.0) as u8;
            let _ = SetLayeredWindowAttributes(h, windows::Win32::Foundation::COLORREF(0), alpha, LWA_ALPHA);
        } else if (ex & WS_EX_LAYERED.0 as isize) != 0 {
            let _ = SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
        }
    }
}

fn on_destroy(h: HWND) -> LRESULT {
    crate::files::navdrop::revoke(h);
    // SAFETY: h is the frame window being destroyed.
    unsafe {
        let _ = KillTimer(Some(h), FM_TIMER_SEL);
    }
    crate::files::tags::quick_look_close();
    fm_with_win(h, |w| {
        let n = w.tabs.n.clamp(0, W12FM_MAXTABS as i32) as usize;
        let paths: Vec<String> = w.tab.iter().take(n).filter_map(|t| {
            if t.cur.is_null() {
                return None;
            }
            let mut buf = [0u16; 260];
            if unsafe { windows::Win32::UI::Shell::SHGetPathFromIDListW(t.cur as *const _, &mut buf).as_bool() } {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                let s = String::from_utf16_lossy(&buf[..len]);
                if !s.is_empty() { return Some(s); }
            }
            None
        }).collect();
        // Choosing a file for another app must not replace the tabs of the real File Explorer.
        if crate::files::picker::active() {
            crate::files::picker::frame_closed();
        } else if !crate::files::frame::SEPARATE.load(std::sync::atomic::Ordering::Relaxed) {
            crate::files::tags::save_session(&paths);
            crate::app_frame::save_window(h, crate::files::frame::PLACE_KEY, w.ops.full);
        }
        for t in w.tab.iter_mut().take(n) {
            fm_tab_destroy(t);
        }
    });
    // SAFETY: WM_SETICON with ICON_SMALL only returns the old icon.
    let icon = unsafe { SendMessageW(h, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(0))) };
    if icon.0 != 0 {
        // SAFETY: this icon was created by the caller and not released yet.
        unsafe {
            let _ = DestroyIcon(HICON(icon.0 as *mut c_void));
        }
    }
    LRESULT(0)
}

/// WM_NCDESTROY: release FmWin and the edit brush. If this is the last window, exit the message loop.
fn on_nc_destroy(h: HWND) -> Option<LRESULT> {
    if let Some(rc) = fm_take_by_hwnd(h) {
        if let Ok(mut w) = rc.try_borrow_mut() {
            if !w.font.0.is_null() {
                // SAFETY: the font is created in on_create/on_dpi_changed and only released here.
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(w.font.0));
                }
                w.font = windows::Win32::Graphics::Gdi::HFONT(std::ptr::null_mut());
            }
            if !w.edit_brush.0.is_null() {
                // SAFETY: the brush is created by FmInitBar and only released here.
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(w.edit_brush.0));
                }
                w.edit_brush = windows::Win32::Graphics::Gdi::HBRUSH(std::ptr::null_mut());
            }
        }
        drop(rc);
    }
    if fm_count() == 0 {
        // SAFETY: PostQuitMessage is safe to call from a window proc.
        unsafe {
            PostQuitMessage(0);
        }
    }
    None
}

/// WM_TIMER: refresh the selection when the selection timer (FM_TIMER_SEL) fires.
fn on_timer(h: HWND, wp: WPARAM) -> LRESULT {
    if wp.0 == FM_TIMER_TRIM {
        let _ = unsafe { KillTimer(Some(h), FM_TIMER_TRIM) };
        fm_trim();
        return LRESULT(0);
    }
    if wp.0 == crate::files::watch::FM_TIMER_WATCH {
        if fm_with_win(h, |w| crate::files::watch::on_timer(w)).is_none() && fm_win_rc(h).is_none() {
            let _ = unsafe { KillTimer(Some(h), crate::files::watch::FM_TIMER_WATCH) };
        }
        return LRESULT(0);
    }
    if wp.0 == crate::files::viewstate::FM_TIMER_FILL {
        let _ = unsafe { KillTimer(Some(h), crate::files::viewstate::FM_TIMER_FILL) };
        fm_with_win(h, |w| {
            if let Some(t) = crate::files::app::fm_active(w) {
                crate::files::viewstate::fill_columns(t);
            }
        });
        return LRESULT(0);
    }
    if wp.0 == crate::files::filter::FM_TIMER_FILTER {
        if fm_with_win(h, |w| crate::files::filter::on_timer(w)).is_none() && fm_win_rc(h).is_none() {
            let _ = unsafe { KillTimer(Some(h), crate::files::filter::FM_TIMER_FILTER) };
        }
        return LRESULT(0);
    }
    if wp.0 == FM_TIMER_SEL {
        fm_with_win(h, |w| fm_refresh_selection(w));
    }
    LRESULT(0)
}

const FM_TIMER_TRIM: usize = 7;

/// Release unused COM DLLs and compact freed heap blocks without forcing active pages into Memory Compression.
fn fm_trim() {
    use windows::Win32::System::Com::CoFreeUnusedLibraries;
    crate::files::chrome::clear_cache();
    unsafe { CoFreeUnusedLibraries() };
    crate::log::trim_heaps();
}

/// WM_COMMAND from the EDIT boxes: address loses focus = back to the breadcrumb; search focus = accent line.
fn on_command(h: HWND, wp: WPARAM) {
    let id = (wp.0 & 0xFFFF) as u32;
    let code = ((wp.0 >> 16) & 0xFFFF) as u32;
    if id == 102 && code == 0x0300 {
        // Search box EN_CHANGE: Dolphin-style instant filter.
        crate::files::filter::on_edit_change(h);
        return;
    }
    fm_with_win(h, |w| {
        if id == 101 && code == EN_KILLFOCUS {
            if !focus_is_autosuggest_dropdown() {
                crate::files::ops::rename_cancel(w);
                crate::files::chrome::addr_edit(w, false);
            }
        } else if id == 102 && (code == EN_SETFOCUS || code == EN_KILLFOCUS) {
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    });
}

/// Window procedure of a file manager window.
pub unsafe extern "system" fn fm_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Window buttons (min/max/close) are drawn and hit-tested by DWM in the extended frame area.
    // Window button clicks are handled here (DwmDefWindowProc does not always recognize them, see caption_button_at).
    if matches!(msg, 0x00A1..=0x00A3) {
        // WM_NCLBUTTONDOWN / WM_NCLBUTTONUP / WM_NCLBUTTONDBLCLK
        if let Some(r) = crate::files::chrome::nc_caption_button(h, msg, wp) {
            return r;
        }
    }
    match msg {
        // WM_NCMOUSEMOVE: highlight the button under the cursor; WM_NCMOUSELEAVE is tracked (TME_NONCLIENT).
        0x00A0 => {
            crate::files::chrome::cap_set_hot(h, wp.0 as u32);
            let mut tme = windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                cbSize: size_of::<windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32,
                dwFlags: windows::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE
                    | windows::Win32::UI::Input::KeyboardAndMouse::TME_NONCLIENT,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut tme);
        }
        // WM_NCMOUSELEAVE, or the cursor entered the client area.
        0x02A2 | 0x0200 => crate::files::chrome::cap_set_hot(h, 0),
        WM_TIMER if wp.0 == crate::files::chrome::FM_TIMER_CAP => {
            crate::files::chrome::cap_tick(h);
            return LRESULT(0);
        }
        // WM_ACTIVATE / WM_NCACTIVATE: glyphs dim while the window is inactive.
        0x0006 | 0x0086 => crate::files::chrome::cap_refresh(h),
        WM_NCDESTROY => crate::files::chrome::cap_forget(h),
        _ => {}
    }
    let mut dwm = LRESULT(0);
    if DwmDefWindowProc(h, msg, wp, lp, &mut dwm).as_bool() {
        return dwm;
    }
    let handled: Option<LRESULT> = match msg {
        WM_NCCALCSIZE => crate::files::chrome::nc_calcsize(h, wp, lp),
        WM_NCHITTEST => Some(crate::files::chrome::nc_hittest(h, wp, lp)),
        WM_ACTIVATE => {
            crate::files::chrome::extend_frame(h);
            None
        }
        WM_COMMAND => {
            on_command(h, wp);
            None
        }
        WM_NCCREATE => {
            // lpCreateParams = Rc::as_ptr(&rc) set by FmOpen before CreateWindowExW.
            let cs = lp.0 as *const CREATESTRUCTW;
            if !cs.is_null() && !(*cs).lpCreateParams.is_null() {
                fm_bind_hwnd((*cs).lpCreateParams, h);
            }
            None
        }
        WM_CREATE => {
            let r = on_create(h);
            apply_files_surface(h);
            Some(r)
        }
        WM_NCDESTROY => on_nc_destroy(h),
        WM_DESTROY => Some(on_destroy(h)),
        WM_SIZE => {
            if wp.0 == 1 {
                // SIZE_MINIMIZED: release the working set (pages load again when used).
                fm_trim();
            }
            Some(on_size(h, lp))
        }
        WM_ACTIVATEAPP => {
            // Inactive for 30 s -> working set released; active again -> cancel.
            if wp.0 == 0 {
                let _ = SetTimer(Some(h), FM_TIMER_TRIM, 30_000, None);
            } else {
                let _ = KillTimer(Some(h), FM_TIMER_TRIM);
            }
            None
        }
        WM_DPICHANGED => Some(on_dpi_changed(h, lp)),
        0x0219 /* WM_DEVICECHANGE */ => {
            // Found by class, not through the window state: that may be in use (an open menu), and a drive that
            // was plugged in would stay missing.
            let side = windows::Win32::UI::WindowsAndMessaging::FindWindowExW(
                Some(h), None, windows::core::w!("AetherRSFilesSidebar"), windows::core::PCWSTR::null(),
            );
            if let Ok(side) = side {
                crate::files::sidebar::refresh_drives(side);
            }
            crate::files::thispc::refresh(h);
            None
        }
        WM_ERASEBKGND => {
            // Frame chrome (top bar DIB, status bar DIB, body margins) paints opaquely in WM_PAINT.
            // Filling directly on WM_ERASEBKGND writes alpha=0 into the DWM extended top frame and
            // causes the title/tab/address chrome to vanish or flash black during resize/drag.
            Some(LRESULT(1))
        }
        0x0215 /* WM_CAPTURECHANGED */ => {
            fm_with_win(h, |w| {
                crate::files::bar::fm_cancel_tab_drag(w);
            });
            Some(LRESULT(0))
        }
        0x0232 /* WM_EXITSIZEMOVE */ => {
            crate::files::app::fm_flush_paint(h);
            crate::files::app::fm_refresh_active_view(h);
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == crate::files::state::FM_TIMER_TAB_ANIM => {
            fm_with_win(h, |w| crate::files::bar::fm_tick_tab_anim(w));
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == crate::files::state::FM_TIMER_REPAINT => {
            if fm_with_win(h, |w| fm_layout(w)).is_some() {
                let _ = KillTimer(Some(h), wp.0);
                let _ = InvalidateRect(Some(h), None, false);
                let mine = NAV_WAITING.with(|v| {
                    let (mine, rest): (Vec<_>, Vec<_>) = v.borrow_mut().drain(..).partition(|n| n.0 == h.0 as isize);
                    *v.borrow_mut() = rest;
                    mine
                });
                for (_, id, pidl) in mine {
                    let pidl = pidl as *mut windows::Win32::UI::Shell::Common::ITEMIDLIST;
                    nav_complete(h, id, pidl);
                    free_pidl(pidl);
                }
            }
            Some(LRESULT(0))
        }
        WM_PAINT => Some(on_paint(h)),
        WM_CTLCOLOREDIT | 0x0138 /* WM_CTLCOLORSTATIC */ => on_ctl_color_edit(h, wp),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_MOUSEMOVE | WM_MOUSELEAVE | 0x0205 => {
            let action = fm_with_win(h, |w| fm_mouse(w, msg, lp))
                .unwrap_or(crate::files::state::FmMouseAction::None);
            match action {
                crate::files::state::FmMouseAction::None => {}
                crate::files::state::FmMouseAction::LiveDetach { idx, grab_x, grab_y, sx, sy } => {
                    crate::files::frame::fm_live_detach_tab(h, idx, grab_x, grab_y, sx, sy);
                }
                crate::files::state::FmMouseAction::LiveAttach { idx, target, grab_x, grab_y, sx, sy } => {
                    crate::files::frame::fm_live_attach_tab(h, idx, target, grab_x, grab_y, sx, sy);
                }
            }
            Some(LRESULT(0))
        }
        MSG_NOTE => {
            // SAFETY: the pointer comes from Box::into_raw in `post_note`.
            let note = Box::from_raw(lp.0 as *mut (String, bool));
            fm_with_win(h, |w| crate::files::app::fm_status(w, &note.0, note.1));
            Some(LRESULT(0))
        }
        MSG_NAV_COMPLETE => {
            let pidl = lp.0 as *mut windows::Win32::UI::Shell::Common::ITEMIDLIST;
            if !pidl.is_null() {
                if nav_complete(h, wp.0 as i32, pidl) {
                    free_pidl(pidl);
                } else {
                    // Still in use: keep it, or the tab would stay named "New tab".
                    NAV_WAITING.with(|v| v.borrow_mut().push((h.0 as isize, wp.0 as i32, pidl as isize)));
                    SetTimer(Some(h), crate::files::state::FM_TIMER_REPAINT, 30, None);
                }
            }
            Some(LRESULT(0))
        }
        crate::files::state::MSG_ENTER_FOLDER => {
            crate::files::ctxmenu::enter_folder(h);
            Some(LRESULT(0))
        }
        MSG_NAV_FAILED => {
            fm_with_win(h, |w| fm_tab_navigation_failed(w, wp.0 as i32));
            Some(LRESULT(0))
        }
        crate::files::state::MSG_SEARCH_DONE => {
            if fm_with_win(h, |w| crate::files::search_ui::on_read(w, lp)).is_none() {
                crate::files::search_ui::drop_read(lp);
            }
            Some(LRESULT(0))
        }
        crate::files::ops::MSG_SELSIZE => {
            if fm_with_win(h, |w| crate::files::ops::on_msg(w, wp, lp)).is_none() {
                // The window is gone: free the message payload.
                crate::files::ops::drop_msg(lp);
            }
            Some(LRESULT(0))
        }
        // Native "New" menu: icons and submenu contents from IContextMenu3 while the menu is open.
        0x0117 | 0x002B | 0x002C | 0x0120 => crate::files::extras::menu_msg(msg, wp, lp),
        crate::files::term::WM_FM_TERM_CWD => {
            if lp.0 != 0 {
                // SAFETY: the sender (term.rs osc_done) hands over a Box<String> via LPARAM.
                let path: String = *unsafe { Box::from_raw(lp.0 as *mut String) };
                fm_with_win(h, |w| crate::files::extras::term_cwd(w, &path));
            }
            Some(LRESULT(0))
        }
        crate::files::term::WM_FM_TERM_CLOSED => {
            if wp.0 == 2 {
                // F4 or close button [x]: hide terminal panel cleanly.
                fm_with_win(h, crate::files::extras::term_toggle);
            } else if wp.0 == 1 {
                // Shell switcher pill clicked: recreate terminal with newly chosen shell in current folder.
                fm_with_win(h, |w| {
                    crate::files::extras::term_closed(w, HWND(lp.0 as *mut c_void));
                    crate::files::extras::term_toggle(w);
                });
            } else {
                fm_with_win(h, |w| crate::files::extras::term_closed(w, HWND(lp.0 as *mut c_void)));
            }
            Some(LRESULT(0))
        }
        // Keyboard/mouse browser buttons (WM_APPCOMMAND): Back, Forward, Refresh, Search, Home.
        0x0319 => {
            let cmd = ((lp.0 as usize >> 16) & 0x0FFF) as u32;
            fm_with_win(h, |w| match cmd {
                1 => {
                    crate::files::bar::fm_hist_go(w, -1);
                    Some(LRESULT(1))
                }
                2 => {
                    crate::files::bar::fm_hist_go(w, 1);
                    Some(LRESULT(1))
                }
                3 => {
                    crate::files::frame::fm_command(w, crate::fm_logic::W12FA_REFRESH, -1);
                    Some(LRESULT(1))
                }
                5 => {
                    crate::files::frame::fm_command(w, crate::fm_logic::W12FA_FOCUS_SEARCH, -1);
                    Some(LRESULT(1))
                }
                7 => {
                    crate::files::bar::fm_navigate_home(w);
                    Some(LRESULT(1))
                }
                _ => None,
            })
            .flatten()
        }
        // Resize cursor over the terminal panel splitter.
        0x0020 => {
            let hit_client = (lp.0 & 0xFFFF) as u32 == 1;
            fm_with_win(h, |w| {
                if hit_client && wp.0 as isize == h.0 as isize {
                    let mut pt = windows::Win32::Foundation::POINT::default();
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut pt);
                    let hit = crate::files::chrome::hit_test(w, pt.x, pt.y);
                    if hit.kind == crate::files::state::FM_HIT_SPLIT
                        || w.press.kind == crate::files::state::FM_HIT_SPLIT
                    {
                        if let Ok(c) = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(
                            None,
                            windows::Win32::UI::WindowsAndMessaging::IDC_SIZENS,
                        ) {
                            windows::Win32::UI::WindowsAndMessaging::SetCursor(Some(c));
                        }
                        return Some(LRESULT(1));
                    }
                }
                None
            })
            .flatten()
        }
        WM_TIMER => Some(on_timer(h, wp)),
        // Live wallpaper / Windows theme / AetherRS Settings accent changes: re-sync adaptive accent immediately.
        0x001A | 0x031A | 0x0320 => {
            // Programs opened from here get the new variables.
            if msg == 0x001A {
                let is_env = lp.0 != 0 && unsafe {
                    let p = lp.0 as *const u16;
                    let mut n = 0usize;
                    while n < 64 && *p.add(n) != 0 { n += 1; }
                    String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) == "Environment"
                };
                if is_env {
                    crate::envs::refresh();
                }
            }
            fm_with_win(h, |w| {
                crate::files::bar::fm_refresh_theme(w);
                let _ = InvalidateRect(Some(h), None, false);
            });
            None
        }
        _ => {
            let settings_msg = {
                static MSG_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let cached = MSG_ID.load(std::sync::atomic::Ordering::Relaxed);
                if cached != 0 {
                    cached
                } else {
                    let id = windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(
                        windows::core::w!("AetherRS.SettingsChanged"),
                    );
                    MSG_ID.store(id, std::sync::atomic::Ordering::Relaxed);
                    id
                }
            };
            if settings_msg != 0 && msg == settings_msg {
                crate::files::tags::reload_highlight_setting();
                fm_with_win(h, |w| {
                    crate::files::bar::fm_refresh_theme(w);
                    let _ = InvalidateRect(Some(h), None, false);
                });
                Some(LRESULT(0))
            } else {
                None
            }
        }
    };
    match handled {
        Some(r) => r,
        None => DefWindowProcW(h, msg, wp, lp),
    }
}

/// WM_COPYDATA contents from a second instance.
fn on_copy_data(lp: LPARAM) -> LRESULT {
    let cds = lp.0 as *const COPYDATASTRUCT;
    if cds.is_null() {
        return LRESULT(0);
    }
    // SAFETY: the system passes a valid COPYDATASTRUCT for the duration of this WM_COPYDATA.
    let c = unsafe { &*cds };
    if c.dwData != COPY_TAG || c.lpData.is_null() || (c.cbData as usize) < 2 {
        return LRESULT(0);
    }
    let chars = (c.cbData as usize) / 2;
    // SAFETY: lpData holds cbData bytes; chars = cbData/2 UTF-16 units inside it.
    let units = unsafe { from_raw_parts(c.lpData as *const u16, chars) };
    if units[chars - 1] == 0 {
        let text = from_wide(units);
        fm_open_from_command_line(&text);
    }
    LRESULT(1)
}

/// Window procedure of the hidden message window.
pub unsafe extern "system" fn fm_msg_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA {
        // requests from AI agents and scripts (crate::agent), else a second instance
        if crate::files::control::take(h, wp, lp) {
            return LRESULT(1);
        }
        return on_copy_data(lp);
    }
    if msg == crate::files::control::MSG_ASK {
        crate::files::control::run(lp);
        return LRESULT(0);
    }
    DefWindowProcW(h, msg, wp, lp)
}
