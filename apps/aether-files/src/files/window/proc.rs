//! Window procedures of the file manager's windows and of its hidden message window.
//! Pattern: each branch returns Option<LRESULT>; None means DefWindowProcW. The fn bodies are already unsafe (edition 2021).

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::zeroed;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DeleteObject, EndPaint, InvalidateRect, SetBkColor, SetTextColor, HDC,
    HGDIOBJ, PAINTSTRUCT,
};
use windows::Win32::Graphics::Dwm::DwmDefWindowProc;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::Shell::SetWindowSubclass;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, IsChild, IsWindowVisible, WM_KILLFOCUS, ShowWindow, EN_KILLFOCUS,
    EN_SETFOCUS, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, WM_ACTIVATE, WM_ACTIVATEAPP, WM_COMMAND, SetTimer, WM_NCCALCSIZE, WM_NCHITTEST, DestroyIcon, KillTimer, PostQuitMessage,
    SendMessageW, SetWindowPos, CREATESTRUCTW, HICON, ICON_SMALL, SWP_NOACTIVATE, SWP_NOZORDER, WM_COPYDATA, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_NCCREATE, WM_NCDESTROY,
    WM_PAINT, WM_SETFONT, WM_SETICON, WM_SIZE, WM_TIMER,
};

use crate::fm_logic::W12FM_MAXTABS;
use crate::files::layout::fm_layout;
use crate::files::nav::events::{fm_tab_navigated, fm_tab_navigation_failed, Folder, FOLDERS};
use crate::files::nav::tabs::fm_tab_destroy;
use crate::files::win::{dpi_of, fm_count, fm_hinstance, fm_rgb, fm_win_rc, fm_with_win};
use crate::files::bar::{fm_mouse, fm_paint};
use crate::files::window::theme::fm_init_bar;
use crate::files::nav::refresh::fm_refresh_selection;
use crate::files::window::run::fm_open_from_command_line;
use crate::files::frames::open::{fm_bind_hwnd, fm_take_by_hwnd};
use crate::files::state::{
    COPY_TAG, FM_TIMER_SEL, MSG_NAV_COMPLETE, MSG_NAV_FAILED,
};
use crate::files::edits::{
    EDIT_SUBCLASS_ID, enable_path_autocomplete, focus_is_autosuggest_dropdown, make_edit, path_edit_subclass,
};
use crate::files::status::MSG_NOTE;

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
    crate::files::win::fm_flush_paint(h);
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

thread_local! {
    /// Which part of a window had the keyboard when another program came to the front.
    static HAD_FOCUS: RefCell<HashMap<isize, isize>> = RefCell::default();
}

fn keep_focus(h: HWND) {
    // SAFETY: plain window questions.
    let (f, child) = unsafe {
        let f = GetFocus();
        (f, IsChild(h, f).as_bool())
    };
    if child || f == h && aether_core::walk::walking(h) {
        HAD_FOCUS.with(|m| m.borrow_mut().insert(h.0 as isize, f.0 as isize));
    }
}

fn give_focus_back(h: HWND) {
    let Some(f) = HAD_FOCUS.with(|m| m.borrow_mut().remove(&(h.0 as isize))) else { return };
    let f = HWND(f as *mut c_void);
    if f == h {
        return;
    }
    // SAFETY: plain window questions; a window that is gone is no child any more.
    if unsafe { IsChild(h, f).as_bool() && IsWindowVisible(f).as_bool() } {
        // SAFETY: a window of this thread.
        let _ = unsafe { SetFocus(Some(f)) };
        return;
    }
    // The address box closes when it loses the keyboard.
    fm_with_win(h, |w| {
        if let Some(t) = crate::files::win::fm_active(w) {
            crate::files::layout::fm_focus_view(t);
        }
    });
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
    /// Finished navigations (window, tab id, folder) that arrived while the window state was in use.
    static NAV_WAITING: RefCell<Vec<(isize, i32, Folder)>> = const { RefCell::new(Vec::new()) };
}

/// Update a tab after its navigation finished. False when the window state is in use.
fn nav_complete(h: HWND, id: i32, folder: &Folder) -> bool {
    fm_with_win(h, |w| {
        let pos = (0..w.tabs.n.max(0) as usize).find(|&i| i < W12FM_MAXTABS && w.tabs.id[i] == id);
        let flat = pos.is_some_and(|p| crate::files::search::flat::on_navigated(&w.tab[p]));
        fm_tab_navigated(w, id, folder.0 as *const _);
        if flat {
            let s = pos.map(|p| crate::files::search::flat::banner(&w.tab[p])).unwrap_or_default();
            crate::files::win::fm_status(w, &s, false);
        }
    })
    .is_some()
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
    crate::files::places::drop::revoke(h);
    // SAFETY: h is the frame window being destroyed.
    unsafe {
        let _ = KillTimer(Some(h), FM_TIMER_SEL);
    }
    crate::files::quick_look::quick_look_close();
    fm_with_win(h, |w| {
        let n = w.tabs.n.clamp(0, W12FM_MAXTABS as i32) as usize;
        let paths: Vec<String> = w.tab.iter().take(n).filter_map(|t| {
            if t.cur.is_null() {
                return None;
            }
            crate::files::state::pidl_to_path(t.cur as *const _).filter(|s| !s.is_empty())
        }).collect();
        // Choosing a file for another app must not replace the tabs of the real File Explorer.
        if crate::files::win::is_dialog() {
            crate::files::picker::frame_closed();
        } else if !crate::files::frames::open::SEPARATE.load(std::sync::atomic::Ordering::Relaxed) {
            crate::files::nav::session::save_session(&paths);
            crate::app_frame::save_window(h, crate::files::frames::open::PLACE_KEY, w.ops.full);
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
    HAD_FOCUS.with(|m| m.borrow_mut().remove(&(h.0 as isize)));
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
    if wp.0 == crate::files::view::memory::FM_TIMER_FILL {
        let _ = unsafe { KillTimer(Some(h), crate::files::view::memory::FM_TIMER_FILL) };
        fm_with_win(h, |w| {
            if let Some(t) = crate::files::win::fm_active(w) {
                crate::files::view::memory::fill_columns(t);
            }
        });
        return LRESULT(0);
    }
    if wp.0 == crate::files::view::filter::FM_TIMER_FILTER {
        if fm_with_win(h, |w| crate::files::view::filter::on_timer(w)).is_none() && fm_win_rc(h).is_none() {
            let _ = unsafe { KillTimer(Some(h), crate::files::view::filter::FM_TIMER_FILTER) };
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
        crate::files::view::filter::on_edit_change(h);
        return;
    }
    fm_with_win(h, |w| {
        if id == 101 && code == EN_KILLFOCUS {
            if !focus_is_autosuggest_dropdown() {
                crate::files::ops::rename::rename_cancel(w);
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
    crate::files::win::guard_wndproc(
        "fm_wnd_proc",
        || unsafe { fm_wnd_proc_inner(h, msg, wp, lp) },
        || unsafe { DefWindowProcW(h, msg, wp, lp) },
    )
}

unsafe fn fm_wnd_proc_inner(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
            if wp.0 & 0xFFFF == 0 {
                keep_focus(h);
                None
            } else {
                // Windows gives the keyboard to the frame, where nobody uses it.
                let r = DefWindowProcW(h, msg, wp, lp);
                if wp.0 >> 16 == 0 {
                    give_focus_back(h);
                }
                Some(r)
            }
        }
        WM_KILLFOCUS => {
            crate::files::win::focus_left(h, wp);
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
                crate::files::places::sidebar::refresh_drives(side);
            }
            crate::files::places::this_pc::refresh(h);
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
                crate::files::nav::tabs::fm_cancel_tab_drag(w);
            });
            Some(LRESULT(0))
        }
        0x0232 /* WM_EXITSIZEMOVE */ => {
            crate::files::win::fm_flush_paint(h);
            crate::files::win::fm_refresh_active_view(h);
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == crate::files::state::FM_TIMER_TAB_ANIM => {
            fm_with_win(h, |w| crate::files::nav::tabs::fm_tick_tab_anim(w));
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
                for (_, id, folder) in mine {
                    nav_complete(h, id, &folder);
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
                    crate::files::frames::tabs::fm_live_detach_tab(h, idx, grab_x, grab_y, sx, sy);
                }
                crate::files::state::FmMouseAction::LiveAttach { idx, target, grab_x, grab_y, sx, sy } => {
                    crate::files::frames::tabs::fm_live_attach_tab(h, idx, target, grab_x, grab_y, sx, sy);
                }
            }
            Some(LRESULT(0))
        }
        MSG_NOTE => {
            if let Some((text, error)) = crate::files::status::take_note(h, lp) {
                fm_with_win(h, |w| crate::files::win::fm_status(w, &text, error));
            }
            Some(LRESULT(0))
        }
        MSG_NAV_COMPLETE => {
            if let Some(folder) = FOLDERS.take(h, lp) {
                if !nav_complete(h, wp.0 as i32, &folder) {
                    // Still in use: keep it, or the tab would stay named "New tab".
                    NAV_WAITING.with(|v| v.borrow_mut().push((h.0 as isize, wp.0 as i32, folder)));
                    SetTimer(Some(h), crate::files::state::FM_TIMER_REPAINT, 30, None);
                }
            }
            Some(LRESULT(0))
        }
        crate::files::state::MSG_ENTER_FOLDER => {
            crate::files::nav::browse::enter_folder(h);
            Some(LRESULT(0))
        }
        MSG_NAV_FAILED => {
            fm_with_win(h, |w| fm_tab_navigation_failed(w, wp.0 as i32));
            Some(LRESULT(0))
        }
        crate::files::state::MSG_SEARCH_DONE => {
            crate::files::search::content::on_read(h, lp);
            Some(LRESULT(0))
        }
        crate::files::status::MSG_SELSIZE => {
            crate::files::status::on_msg(h, wp, lp);
            Some(LRESULT(0))
        }
        // Native "New" menu: icons and submenu contents from IContextMenu3 while the menu is open.
        0x0117 | 0x002B | 0x002C | 0x0120 => crate::files::menus::new::menu_msg(msg, wp, lp),
        crate::files::term::WM_FM_TERM_CWD => {
            if let Some(path) = crate::files::term::FOLDERS.take(h, lp) {
                fm_with_win(h, |w| crate::files::nav::terminal::term_cwd(w, &path));
            }
            Some(LRESULT(0))
        }
        crate::files::term::WM_FM_TERM_CLOSED => {
            if wp.0 == 2 {
                // F4 or close button [x]: hide terminal panel cleanly.
                fm_with_win(h, crate::files::nav::terminal::term_toggle);
            } else if wp.0 == 1 {
                // Shell switcher pill clicked: recreate terminal with newly chosen shell in current folder.
                fm_with_win(h, |w| {
                    crate::files::nav::terminal::term_closed(w, HWND(lp.0 as *mut c_void));
                    crate::files::nav::terminal::term_toggle(w);
                });
            } else {
                fm_with_win(h, |w| crate::files::nav::terminal::term_closed(w, HWND(lp.0 as *mut c_void)));
            }
            Some(LRESULT(0))
        }
        // Keyboard/mouse browser buttons (WM_APPCOMMAND): Back, Forward, Refresh, Search, Home.
        0x0319 => {
            let cmd = ((lp.0 as usize >> 16) & 0x0FFF) as u32;
            fm_with_win(h, |w| match cmd {
                1 => {
                    crate::files::nav::browse::fm_hist_go(w, -1);
                    Some(LRESULT(1))
                }
                2 => {
                    crate::files::nav::browse::fm_hist_go(w, 1);
                    Some(LRESULT(1))
                }
                3 => {
                    crate::files::window::keys::fm_command(w, crate::fm_logic::W12FA_REFRESH, -1);
                    Some(LRESULT(1))
                }
                5 => {
                    crate::files::window::keys::fm_command(w, crate::fm_logic::W12FA_FOCUS_SEARCH, -1);
                    Some(LRESULT(1))
                }
                7 => {
                    crate::files::nav::browse::fm_navigate_home(w);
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
        0x0015 | 0x001A | 0x031A | 0x0320 => {
            // Programs opened from here get the new variables.
            if msg == 0x001A {
                // SAFETY: Windows copies the text of WM_SETTINGCHANGE into this process; it has a zero at its end.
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
                crate::files::window::theme::fm_refresh_theme(w);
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
                fm_with_win(h, |w| {
                    crate::files::window::theme::fm_refresh_theme(w);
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
    // SAFETY: called while WM_COPYDATA is handled.
    let Some(line) = (unsafe { aether_core::copydata::text(lp, COPY_TAG) }).filter(|l| !l.is_empty()) else { return LRESULT(0) };
    fm_open_from_command_line(&line);
    LRESULT(1)
}

/// Window procedure of the hidden message window.
pub unsafe extern "system" fn fm_msg_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::files::win::guard_wndproc(
        "fm_msg_proc",
        || unsafe { fm_msg_proc_inner(h, msg, wp, lp) },
        || unsafe { DefWindowProcW(h, msg, wp, lp) },
    )
}

unsafe fn fm_msg_proc_inner(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA {
        // requests from AI agents and scripts (crate::agent), else a second instance
        if crate::files::control::take(h, wp, lp) {
            return LRESULT(1);
        }
        return on_copy_data(lp);
    }
    if msg == crate::files::control::MSG_ASK {
        crate::files::control::run(h, lp);
        return LRESULT(0);
    }
    DefWindowProcW(h, msg, wp, lp)
}
