//! The widgets and other windows of the shell that lie on the desktop: above the desktop and a live wallpaper, below all
//! programs.

use crate::shell::prelude::*;
use windows::Win32::Foundation::{HWND, RECT};
use crate::shell::state::MAXPILLS;
use crate::shell::state::{DESK_LAYER, DESK_Z_DIRTY, P_TOP};
use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClassNameW, GetWindow, GetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOP,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_TOPMOST,
};
// `Vec2` and `Mat32` have the same fields and order as `windows_numerics::Vector2` and `Matrix3x2`. Vectors are
// converted for the Direct2D API with `nv2!` (transmute; the compiler checks the size), matrices with a pointer cast.

/// Is `h` the window of a top pill (`P_TOP..MAXPILLS`)?
pub fn is_top_pill_wnd(h: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    let pills = PILLS.borrow();
    (P_TOP..MAXPILLS).any(|i| pills.get(i as usize).map_or(false, |p| p.h.0 == h.0))
}

/// Return the visible desktop widget pill (`P_TOP..MAXPILLS`) deepest in Z-order (closest to desktop).
pub fn lowest_visible_widget_pill() -> Option<HWND> {
    let handles: Vec<HWND> = {
        let pills = PILLS.borrow();
        (P_TOP..MAXPILLS)
            .filter_map(|i| pills.get(i as usize).map(|p| p.h))
            .filter(|h| !h.0.is_null() && unsafe { IsWindowVisible(*h) }.as_bool())
            .collect()
    };
    if handles.is_empty() {
        return None;
    }
    let mut last: Option<HWND> = None;
    let mut cur = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut guard = 0;
    while !cur.0.is_null() && guard < 512 {
        if handles.contains(&cur) {
            last = Some(cur);
        }
        cur = unsafe { GetWindow(cur, GW_HWNDNEXT) }.unwrap_or_default();
        guard += 1;
    }
    last.or_else(|| handles.last().copied())
}

/// Puts the top pills right below the lowest real program window (or on top of the normal band while on the desktop),
/// and always ABOVE the desktop and the live wallpaper.
pub fn pills_to_desk(desk: Option<HWND>) {
    if !DESK_LAYER.get() {
        return;
    }
    // Copy the handles and release PILLS: SetWindowPos can send messages to our wndproc, which uses PILLS too.
    let handles: Vec<HWND> = {
        let pills = PILLS.borrow();
        (P_TOP..MAXPILLS)
            .filter_map(|i| pills.get(i as usize).map(|p| p.h))
            .filter(|h| !h.0.is_null())
            .collect()
    };
    if handles.is_empty() {
        return; // not made yet: the mark stays for the next call
    }
    DESK_Z_DIRTY.set(false);
    let desk_h: HWND = match desk {
        Some(d) if !d.0.is_null() => d,
        // Our own desktop first: while the UWP host runs, Explorer's "Progman" sits below it.
        _ if !DESK.get().0.is_null() => DESK.get(),
        _ => unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.unwrap_or_default(),
    };
    let shell_h = unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() };
    let me = std::process::id();

    // Top-down scan across non-topmost windows: find the lowest visible, non-minimized, non-cloaked real
    // application window. This is immune to hidden windows, WorkerW reordering, or Wallpaper Engine raising its layer.
    let mut lowest_app = HWND::default();
    let mut cur = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut guard = 0;
    while !cur.0.is_null() && guard < 512 {
        guard += 1;
        let next = unsafe { GetWindow(cur, GW_HWNDNEXT) }.unwrap_or_default();
        let ex = unsafe { GetWindowLongPtrW(cur, GWL_EXSTYLE) } as u32;
        if (ex & WS_EX_TOPMOST.0) != 0 {
            cur = next;
            continue;
        }
        if cur == desk_h
            || cur == DESK.get()
            || cur == shell_h
            || is_top_pill_wnd(cur)
            || super::stack::is_wallapps_layer(cur)
        {
            cur = next;
            continue;
        }
        if !unsafe { IsWindowVisible(cur) }.as_bool() || unsafe { IsIconic(cur) }.as_bool() {
            cur = next;
            continue;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(cur, Some(&mut pid)) };
        if pid == me {
            cur = next;
            continue;
        }
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(cur, &mut rc) }.is_err() || rc.right <= rc.left || rc.bottom <= rc.top {
            cur = next;
            continue;
        }
        let mut cloaked: u32 = 0;
        let _ = unsafe {
            windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                cur,
                windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        if cloaked != 0 {
            cur = next;
            continue;
        }
        if (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0))
            == (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0)
        {
            cur = next;
            continue;
        }
        let mut cls = [0u16; 32];
        let n = unsafe { GetClassNameW(cur, &mut cls) }.clamp(0, cls.len() as i32) as usize;
        let cls_s = String::from_utf16_lossy(&cls[..n]);
        if matches!(cls_s.as_str(), "WorkerW" | "Progman" | "AetherRSDesktop") {
            cur = next;
            continue;
        }
        if super::windows::is_wallpaper_app_window(cur) {
            let st = unsafe { GetWindowLongPtrW(cur, GWL_STYLE) } as u32;
            if (st & WS_CAPTION.0) == 0 {
                cur = next;
                continue;
            }
        }
        lowest_app = cur;
        cur = next;
    }

    let after = if lowest_app.0.is_null() { HWND_TOP } else { lowest_app };
    let fl = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    let mut prev = after;
    for h in &handles {
        let _ = unsafe { SetWindowPos(*h, Some(prev), 0, 0, 0, 0, fl) };
        prev = *h;
    }
    if super::windows::wallapps_active() {
        // Keep `live` strictly below the lowest widget pill and Wallpaper Engine strictly below `live`.
        super::stack::wallapps_place_below(prev);
    }
}
