//! Makes a window of File Explorer and remembers where it stood.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, CW_USEDEFAULT, DestroyWindow, WINDOW_EX_STYLE, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
};

use crate::files::layout::fm_focus_view;
use crate::files::nav::browse::{fm_browse, fm_navigate_home, fm_navigate_to};
use crate::files::nav::tabs::{fm_tab_empty, fm_tab_init};
use crate::files::state::{CLASS_FRAME, FM_MAX_WINDOWS, FmHit, FmWin, WINS};
use crate::files::win::{fm_active, fm_count, fm_focus, fm_hinstance, fm_with_win};
use crate::fm_logic::{w12_tabs_add, W12FmPalette, W12Tabs};
use crate::wide::{pcw, to_wide_z};

/// The first state of a window. Boxed, then installed via into_raw.
/// Initial window size in pixels for the system DPI (1100x720 DIP).
fn px_sys(dip: i32) -> i32 {
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as i32;
    let dpi = if dpi > 0 { dpi } else { 96 };
    dip * dpi / 96
}

pub(crate) fn fm_win_new() -> Box<FmWin> {
    Box::new(FmWin {
        h: HWND(null_mut()),
        addr: HWND(null_mut()),
        search: HWND(null_mut()),
        tabs: W12Tabs::default(),
        tab: std::array::from_fn(|_| fm_tab_empty()),
        status: [0u16; 256],
        status_error: false,
        tip: HWND(null_mut()),
        pal: W12FmPalette::default(),
        dark: false,
        accent: COLORREF(0),
        edit_brush: HBRUSH(null_mut()),
        hot: FmHit::default(),
        press: FmHit::default(),
        dragging: false,
        drag_tab: -1,
        tab_drag: None,
        tab_slide: [0.0; crate::fm_logic::W12FM_MAXTABS],
        tab_slide_tick: std::time::Instant::now(),
        tab_anim_on: false,
        tracking: false,
        has_sel: false,
        search_gen: 0,
        font: windows::Win32::Graphics::Gdi::HFONT(null_mut()),
        himl: 0,
        editing: false,
        crumbs: Vec::new(),
        crumb_rects: Vec::new(),
        n_items: 0,
        n_sel: 0,
        details: true,
        term: HWND::default(),
        term_on: false,
        term_h: crate::files::state::FM_TERMH_DIP,
        split_drag: false,
        split: (-1, -1),
        ops: Default::default(),
        chev_rects: Vec::new(),
        sidebar: HWND::default(),
        sidebar_w: crate::files::places::sidebar::load_sidebar_width(),
        side_px: 0,
        det_px: 0,
        details_pane: HWND::default(),
        details_w: crate::files::details::load_details_width(),
        view_mode: 4, // FVM_DETAILS default
        view_icon_sz: 16,
        tags_bar: crate::ini::IniStore::new()
            .get("files", "tags_bar")
            .and_then(|v| v.trim().parse::<i32>().ok())
            .map(|n| n != 0)
            .unwrap_or(true),
    })
}

/// Bind the newly created HWND to its pending `Rc<RefCell<FmWin>>` slot during `WM_NCCREATE`.
pub(crate) fn fm_bind_hwnd(raw_rc: *const c_void, h: HWND) {
    let mut ws = WINS.borrow_mut();
    if let Some(slot) = ws.iter_mut().find(|(_, rc)| std::rc::Rc::as_ptr(rc) as *const c_void == raw_rc) {
        slot.0 = h;
        if let Ok(mut w) = slot.1.try_borrow_mut() {
            w.h = h;
        }
    }
}

/// Remove and return the `Rc<RefCell<FmWin>>` whose HWND matches (used by WM_NCDESTROY).
pub(crate) fn fm_take_by_hwnd(h: HWND) -> Option<std::rc::Rc<std::cell::RefCell<FmWin>>> {
    let mut ws = WINS.borrow_mut();
    let idx = ws.iter().position(|(hwnd, _)| *hwnd == h)?;
    Some(ws.swap_remove(idx).1)
}

/// Remove the slot if it still holds `raw_rc`. Used by the CreateWindowExW failure path.
pub(crate) fn fm_release_slot(raw_rc: *const c_void) {
    let mut ws = WINS.borrow_mut();
    if let Some(idx) = ws.iter().position(|(_, rc)| std::rc::Rc::as_ptr(rc) as *const c_void == raw_rc) {
        ws.swap_remove(idx);
    }
}

/// FmOpen. Full window: use the first window. Returns the HWND, or None on failure.
/// Registry value holding the window size and position.
pub(crate) const PLACE_KEY: &str = "FilesWindow";

pub(crate) fn fm_open(path: Option<&str>, select: bool) -> Option<HWND> {
    let empty = path.map_or(true, |s| s.is_empty());
    if WINS.borrow().len() >= FM_MAX_WINDOWS {
        let rc = WINS.borrow().first().map(|(_, rc)| rc.clone())?;
        let mut w = rc.try_borrow_mut().ok()?;
        if !empty {
            if let Some(s) = path {
                fm_navigate_to(&mut w, s, select);
            }
        }
        fm_focus(&w);
        return Some(w.h);
    }
    let rc = std::rc::Rc::new(std::cell::RefCell::new(*fm_win_new()));
    let raw_rc = std::rc::Rc::as_ptr(&rc) as *const c_void;
    WINS.borrow_mut().push((HWND(null_mut()), rc.clone()));
    let cls = to_wide_z(CLASS_FRAME);
    let title = to_wide_z("File Explorer");
    let inst = fm_hinstance();
    // Clamp initial window size to monitor work area so 1280x720 screens never clip
    // while 2K / 4K / 8K displays scale proportionally via system DPI.
    let (init_w, init_h) = {
        let mut wa = windows::Win32::Foundation::RECT::default();
        let ok = unsafe {
            windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
                windows::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA,
                0,
                Some(&mut wa as *mut windows::Win32::Foundation::RECT as *mut c_void),
                Default::default(),
            )
        }
        .is_ok();
        let want_w = px_sys(1160);
        let want_h = px_sys(720);
        if ok && wa.right > wa.left && wa.bottom > wa.top {
            let max_w = (wa.right - wa.left - 32).max(640);
            let max_h = (wa.bottom - wa.top - 32).max(480);
            (want_w.min(max_w), want_h.min(max_h))
        } else {
            (want_w, want_h)
        }
    };
    // SAFETY: local UTF-16 buffers live for the call; lpCreateParams = raw_rc (read by WM_NCCREATE).
    let created = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls),
            pcw(&title),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            init_w,
            init_h,
            None,
            None,
            Some(inst),
            Some(raw_rc),
        )
    };
    let h = match created {
        Ok(h) if !h.0.is_null() => h,
        _ => {
            fm_release_slot(raw_rc);
            return None;
        }
    };
    let init_ok = {
        let mut w = rc.borrow_mut();
        let id = w12_tabs_add(&mut w.tabs, false);
        id >= 0 && fm_tab_init(&mut w, 0)
    };
    if !init_ok {
        // DestroyWindow triggers WM_NCDESTROY, which releases the slot.
        let _ = unsafe { DestroyWindow(h) };
        return None;
    }
    {
        let mut w = rc.borrow_mut();
        if empty {
            fm_navigate_home(&mut w);
        } else if let Some(s) = path {
            fm_navigate_to(&mut w, s, select);
        }
    }
    let side = rc.borrow().sidebar;
    crate::files::places::sidebar::settle(side, 200);
    // The first window returns to where the last one was closed; further ones cascade from Windows' default.
    let own = !SEPARATE.load(std::sync::atomic::Ordering::Relaxed) && !crate::files::win::is_dialog();
    if !crate::files::win::is_dialog() {
        aether_shell_core::guide::on(h, "files");
    }
    if !(own && WINS.borrow().len() == 1 && crate::app_frame::restore_window(h, PLACE_KEY)) {
        crate::app_frame::show_first(h);
    }
    if let Ok(mut w) = rc.try_borrow_mut() {
        fm_focus(&w);
        if let Some(t) = fm_active(&mut w) {
            fm_focus_view(t);
        }
    }
    Some(h)
}

/// Open a new window, then point its first tab at the active tab's folder.
pub(crate) fn fm_new_window(w: &mut FmWin) {
    let cur = match fm_active(w) {
        Some(t) => t.cur,
        None => return,
    };
    if cur.is_null() || fm_count() >= FM_MAX_WINDOWS {
        return;
    }
    let h = match fm_open(None, false) {
        Some(h) => h,
        None => return,
    };
    fm_with_win(h, |nw| {
        if let Some(nt) = fm_active(nw) {
            let _ = fm_browse(nt, cur as *const ITEMIDLIST);
        }
    });
}

/// This process was started with `--separate`: it must not replace the saved session.
pub(crate) static SEPARATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
