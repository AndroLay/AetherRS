//! Minimized windows leave no small title bar on the desktop: Windows is told to hide them, and the few that programs keep
//! are moved away.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use aether_shell_rt::prelude::*;

/// Saved user `MINIMIZEDMETRICS.iArrange` value before AetherRS adds `ARW_HIDE`.
static ORIG_MIN_ARRANGE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Hide Windows 3.1-style minimized titlebar stubs in the bottom-left corner (`ARW_HIDE`)
/// whenever AetherRS owns the taskbar (both full-shell and Explorer side-by-side modes).
pub fn arrange_hide_minimized() {
    use windows::Win32::UI::WindowsAndMessaging::SPIF_SENDCHANGE;
    let mut mm: MINIMIZEDMETRICS = unsafe { zeroed() };
    mm.cbSize = size_of::<MINIMIZEDMETRICS>() as u32;
    // SAFETY: mm lives during the call; its size is passed in cbSize.
    let got = unsafe {
        SystemParametersInfoW(
            SPI_GETMINIMIZEDMETRICS,
            mm.cbSize,
            Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if got.is_ok() {
        let _ = ORIG_MIN_ARRANGE.compare_exchange(
            -1,
            mm.iArrange.0 as i32,
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
        );
        if (mm.iArrange.0 & ARW_HIDE) == 0 {
            mm.iArrange = MINIMIZEDMETRICS_ARRANGE(mm.iArrange.0 | ARW_HIDE);
            // SAFETY: as for GET above; SPIF_SENDCHANGE immediately hides existing minimized stubs.
            let _ = unsafe {
                SystemParametersInfoW(
                    SPI_SETMINIMIZEDMETRICS,
                    mm.cbSize,
                    Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
                    SPIF_SENDCHANGE,
                )
            };
        }
    }
    sweep_minimized_stubs_only();
}

/// If Windows placed a minimized window as a classic bottom-left desktop titlebar stub
/// (common on Windows 10/11 whenever Explorer's `Shell_TrayWnd` is hidden), park its
/// minimized stub at the standard off-screen iconic coordinate `(-32000, -32000)`.
/// Does NOT touch `WS_VISIBLE` or `rcNormalPosition`, so taskbar, Alt+Tab, and restore work normally.
pub fn hide_minimized_stub(h: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };
    if h.0.is_null() {
        return;
    }
    unsafe {
        if !IsWindow(Some(h)).as_bool() || !IsIconic(h).as_bool() || !IsWindowVisible(h).as_bool() {
            return;
        }
        // Never out of sight: without an answer it gives up after two minutes.
        if aether_core::proc::is_admin_question(h) {
            return;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return;
        }
        // Standard hidden minimized coordinates are (-32000, -32000). Any iconic window
        // still on or near the desktop monitor is a stray Windows 3.1/95 minimized stub.
        if r.left > -10_000 && r.top > -10_000 {
            let _ = SetWindowPos(
                h,
                None,
                -32000,
                -32000,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            );
        }
    }
}

fn sweep_minimized_stubs_only() {
    unsafe extern "system" fn cb(h: HWND, _lp: LPARAM) -> BOOL {
        hide_minimized_stub(h);
        BOOL(1)
    }
    // SAFETY: EnumWindows invokes cb synchronously on every top-level window.
    let _ = unsafe { EnumWindows(Some(cb), LPARAM(0)) };
}

/// Re-assert `ARW_HIDE` and sweep any minimized windows thrown onto the desktop corner
/// (e.g. after theme switch, display change, or Explorer hiding/restarting).
pub fn sweep_minimized_stubs() {
    arrange_hide_minimized();
}

/// Restore the user's original `MINIMIZEDMETRICS.iArrange` when AetherRS releases the taskbar.
pub fn restore_minimized_metrics() {
    use windows::Win32::UI::WindowsAndMessaging::SPIF_SENDCHANGE;
    let orig = ORIG_MIN_ARRANGE.swap(-1, std::sync::atomic::Ordering::Relaxed);
    if orig < 0 {
        return;
    }
    let mut mm: MINIMIZEDMETRICS = unsafe { zeroed() };
    mm.cbSize = size_of::<MINIMIZEDMETRICS>() as u32;
    let got = unsafe {
        SystemParametersInfoW(
            SPI_GETMINIMIZEDMETRICS,
            mm.cbSize,
            Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if got.is_ok() && mm.iArrange.0 != orig {
        mm.iArrange = MINIMIZEDMETRICS_ARRANGE(orig);
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_SETMINIMIZEDMETRICS,
                mm.cbSize,
                Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
                SPIF_SENDCHANGE,
            )
        };
    }
}
