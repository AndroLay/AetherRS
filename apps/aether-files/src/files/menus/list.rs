//! Our menu, colors, and keys in the list of Windows. A click with the right button, Enter, and Space arrive here.

use aether_core::contrast;
use std::ffi::c_void;
use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyState, VK_SHIFT};
use windows::Win32::UI::Shell::{
    DefSubclassProc, IFolderView2, IShellItem, IShellView, RemoveWindowSubclass, SetWindowSubclass, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface};

use crate::files::{foreign, openwith};
use crate::files::menus::context::show_selection_context_menu;
use crate::files::win::{ask_enter_folder_ex, fm_active, fm_current_view, fm_with_win};
use crate::wide::from_wide;

const SUBCLASS_ID: usize = 0x5731_434D; // "W1CM"
const SUBCLASS_ITEMS_ID: usize = 0x5731_4954; // "W1IT"
const SUBCLASS_HOST_ID: usize = 0x5731_4842; // "W1HB"

/// Paint exposed outer container areas of ExplorerBrowserControl / SHELLDLL_DefView (never DirectUIHWND)
/// with the exact ItemsView surface color so horizontal resize never exposes a solid white strip (V7)
/// while leaving DirectUIHWND's native selection highlights and blue marquee box untouched (V37).
unsafe fn paint_view_surface_bkgnd(wp: WPARAM) {
    let hdc = windows::Win32::Graphics::Gdi::HDC(wp.0 as *mut c_void);
    if !hdc.0.is_null() {
        let mut rc = RECT::default();
        if windows::Win32::Graphics::Gdi::GetClipBox(hdc, &mut rc).0 > 0 {
            let dark = crate::files::chrome::DARK.load(std::sync::atomic::Ordering::Relaxed);
            // Match Windows 11 ItemsView canvas (#191919 dark / #FFFFFF light).
            let bg = contrast::rgb(if dark { 0x191919 } else { 0xFFFFFF }, |c| c.ground);
            crate::files::chrome::fill(hdc, &rc, bg);
        }
    }
}

unsafe extern "system" fn host_bg_subclass(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    ref_data: usize,
) -> LRESULT {
    crate::files::win::guard_wndproc(
        "menus::list::host_bg_subclass",
        || unsafe { host_bg_subclass_inner(h, msg, wp, lp, uid, ref_data) },
        || unsafe { DefSubclassProc(h, msg, wp, lp) },
    )
}

unsafe fn host_bg_subclass_inner(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    _ref_data: usize,
) -> LRESULT {
    if msg == windows::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND {
        paint_view_surface_bkgnd(wp);
        return LRESULT(1);
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(h, Some(host_bg_subclass), uid);
    }
    DefSubclassProc(h, msg, wp, lp)
}

/// Attach `items_subclass` to `DirectUIHWND` / `SysListView32` children of `SHELLDLL_DefView`
/// so double-clicking or pressing Enter on a file routes through `openwith::activate_file`
/// and NEVER triggers Windows 11's broken UWP `OpenWith.exe` dialog.
fn attach_item_children(view_hwnd: HWND, frame_hwnd: HWND) {
    unsafe extern "system" fn enum_cb(child: HWND, lp: LPARAM) -> BOOL {
        let cls = class_name(child);
        if cls.eq_ignore_ascii_case("DirectUIHWND") || cls.eq_ignore_ascii_case("SysListView32") {
            let _ = SetWindowSubclass(child, Some(items_subclass), SUBCLASS_ITEMS_ID, lp.0 as usize);
        }
        BOOL(1)
    }
    let _ = unsafe { EnumChildWindows(Some(view_hwnd), Some(enum_cb), LPARAM(frame_hwnd.0 as isize)) };
}

/// Attach the context-menu & file-activation subclasses to `SHELLDLL_DefView` and its item view.
pub(crate) fn attach(sv: &IShellView, frame_hwnd: HWND) {
    let Ok(view_hwnd) = (unsafe { sv.GetWindow() }) else {
        return;
    };
    if view_hwnd.0.is_null() {
        return;
    }
    let _ = unsafe { SetWindowSubclass(view_hwnd, Some(defview_subclass), SUBCLASS_ID, frame_hwnd.0 as usize) };
    if let Ok(parent) = unsafe { windows::Win32::UI::WindowsAndMessaging::GetParent(view_hwnd) } {
        if !parent.0.is_null() && parent != frame_hwnd {
            let _ = unsafe { SetWindowSubclass(parent, Some(host_bg_subclass), SUBCLASS_HOST_ID, 0) };
        }
    }
    attach_item_children(view_hwnd, frame_hwnd);
    let dark = crate::files::chrome::DARK.load(std::sync::atomic::Ordering::Relaxed);
    crate::files::view::theme::apply_view_theme(view_hwnd, dark);
}

/// Returns `true` when `h` is `SHELLDLL_DefView` or one of its item-view descendants inside `root`
/// (excluding scrollbars, column headers, and in-place rename `Edit` boxes).
pub(crate) fn is_in_shell_item_view(h: HWND, root: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    let leaf = class_name(h);
    if leaf.eq_ignore_ascii_case("Edit")
        || leaf.eq_ignore_ascii_case("ScrollBar")
        || leaf.eq_ignore_ascii_case("SysHeader32")
        || leaf.eq_ignore_ascii_case("Button")
        || leaf.eq_ignore_ascii_case("ToolbarWindow32")
    {
        return false;
    }
    let mut cur = h;
    for _ in 0..8 {
        if cur.0.is_null() || cur == root {
            return false;
        }
        if class_name(cur).eq_ignore_ascii_case("SHELLDLL_DefView") {
            return true;
        }
        cur = unsafe { GetParent(cur) }.unwrap_or_default();
    }
    false
}

/// If a single real filesystem file is currently selected in `frame_hwnd`, activate it through
/// our unified `openwith::activate_file` pipeline. Returns `true` when handled (swallows default).
/// When `require_selected` is `true` (mouse double-click), only activates an actually selected item
/// so double-clicking empty whitespace never opens a previously focused file.
pub(crate) fn try_activate_selected_file(frame_hwnd: HWND, require_selected: bool) -> bool {
    let focused = unsafe { GetFocus() };
    if class_name(focused).eq_ignore_ascii_case("Edit") {
        return false;
    }
    if crate::files::win::is_dialog() {
        let sel = fm_with_win(frame_hwnd, crate::files::win::selected_paths).unwrap_or_default();
        if sel.len() > 1 {
            return crate::files::picker::accept(sel);
        }
    }
    let sv = fm_with_win(frame_hwnd, |w| fm_active(w).and_then(|t| fm_current_view(t))).flatten();
    let Some(sv) = sv else { return false };
    if ask_enter_folder_ex(frame_hwnd, &sv, require_selected) {
        return true;
    }
    let Ok(fv2) = sv.cast::<IFolderView2>() else { return false };
    let selected = unsafe { fv2.GetSelection(false) }
        .ok()
        .filter(|psia| unsafe { psia.GetCount() }.unwrap_or(0) == 1)
        .and_then(|psia| unsafe { psia.GetItemAt(0) }.ok());
    let item = if require_selected {
        selected
    } else {
        selected.or_else(|| {
            let idx = unsafe { fv2.GetFocusedItem() }.ok()?;
            if idx < 0 {
                return None;
            }
            unsafe { fv2.GetItem::<windows::Win32::UI::Shell::IShellItem>(idx) }.ok()
        })
    };
    let Some(it) = item else { return false };
    let Some(path) = fs_path(&it) else { return false };
    if !path.is_file() {
        return false;
    }
    openwith::activate_file(frame_hwnd, &path)
}

fn try_quick_look_selected(frame_hwnd: HWND) -> bool {
    let focused = unsafe { GetFocus() };
    if class_name(focused).eq_ignore_ascii_case("Edit") {
        return false;
    }
    let sv = fm_with_win(frame_hwnd, |w| fm_active(w).and_then(|t| fm_current_view(t))).flatten();
    let Some(sv) = sv else { return false };
    let Ok(fv2) = sv.cast::<IFolderView2>() else { return false };
    let item = unsafe { fv2.GetSelection(false) }
        .ok()
        .filter(|psia| unsafe { psia.GetCount() }.unwrap_or(0) == 1)
        .and_then(|psia| unsafe { psia.GetItemAt(0) }.ok());
    let Some(it) = item else { return false };
    let Some(path) = fs_path(&it) else { return false };
    if !path.is_file() {
        return false;
    }
    crate::files::quick_look::quick_look_toggle(frame_hwnd, &path);
    true
}

unsafe extern "system" fn items_subclass(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    ref_data: usize,
) -> LRESULT {
    crate::files::win::guard_wndproc(
        "menus::list::items_subclass",
        || unsafe { items_subclass_inner(h, msg, wp, lp, uid, ref_data) },
        || unsafe { DefSubclassProc(h, msg, wp, lp) },
    )
}

unsafe fn items_subclass_inner(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    ref_data: usize,
) -> LRESULT {
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(items_subclass), uid);
        }
        WM_LBUTTONDBLCLK => {
            let alt = GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU.0 as i32) < 0;
            let ctrl = GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            if !alt && !ctrl && !shift {
                let frame = HWND(ref_data as *mut c_void);
                if try_activate_selected_file(frame, true) {
                    return LRESULT(0);
                }
            }
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let alt = GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU.0 as i32) < 0;
            let ctrl = GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            if !alt && !ctrl && !shift {
                let frame = HWND(ref_data as *mut c_void);
                if vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN.0 {
                    if try_activate_selected_file(frame, false) {
                        return LRESULT(0);
                    }
                } else if vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_SPACE.0 {
                    if try_quick_look_selected(frame) {
                        return LRESULT(0);
                    }
                }
            }
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}

pub(crate) fn class_name(h: HWND) -> String {
    if h.0.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut buf) }.max(0) as usize;
    from_wide(&buf[..n.min(buf.len())])
}

pub(crate) fn fs_path(it: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let p = it.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

unsafe extern "system" fn defview_subclass(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    ref_data: usize,
) -> LRESULT {
    crate::files::win::guard_wndproc(
        "menus::list::defview_subclass",
        || unsafe { defview_subclass_inner(h, msg, wp, lp, uid, ref_data) },
        || unsafe { DefSubclassProc(h, msg, wp, lp) },
    )
}

unsafe fn defview_subclass_inner(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    ref_data: usize,
) -> LRESULT {
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(defview_subclass), uid);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND => {
            paint_view_surface_bkgnd(wp);
            return LRESULT(1);
        }
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => {
            if let Some(r) = foreign::menu_msg(msg, wp) {
                return r;
            }
        }
        WM_PARENTNOTIFY => {
            if (wp.0 & 0xFFFF) as u32 == WM_CREATE {
                let frame = HWND(ref_data as *mut c_void);
                attach_item_children(h, frame);
            }
        }
        WM_CONTEXTMENU => {
            let frame = HWND(ref_data as *mut c_void);
            attach_item_children(h, frame);
            if show_selection_context_menu(h, frame, wp, lp) {
                return LRESULT(0);
            }
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}
