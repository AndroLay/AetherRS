//! The taskbar of Windows itself: finding it, keeping it hidden while AetherRS runs, giving it back, and talking to it
//! although our tray host has the same window class.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{ABM_SETSTATE, ABS_ALWAYSONTOP, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
use aether_shell_rt::prefs::ini_delete;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{ORIG_AUTO_HIDE, TRAY_PID, TRAY_WND};
use aether_shell_rt::window_identity::is_our_window;
use crate::wide::to_wide_z;

/// WinEvent hook that notices the Windows taskbar appearing (EVENT_OBJECT_SHOW).
static TRAY_HK_SHOW: SyncCell<Cell<HWINEVENTHOOK>> =
    SyncCell::new(Cell::new(HWINEVENTHOOK(std::ptr::null_mut())));

/// Every top-level window of `class`, in the order in which `FindWindowExW(NULL, w, class, NULL)` finds them.
fn find_top_windows(class: &str) -> Vec<HWND> {
    let cls = to_wide_z(class);
    let mut out = Vec::new();
    let mut after: Option<HWND> = None;
    while let Ok(h) = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) } {
        if h.0.is_null() {
            break;
        }
        out.push(h);
        after = Some(h);
    }
    out
}

/// Explorer's taskbar (not ours), kept in `TRAY_WND`.
pub fn tray_wnd() -> HWND {
    let cur = TRAY_WND.get();
    let alive = !cur.0.is_null() && unsafe { IsWindow(Some(cur)) }.as_bool();
    if !alive || is_our_window(cur) {
        TRAY_WND.set(HWND(std::ptr::null_mut()));
        if let Some(w) = find_top_windows("Shell_TrayWnd").into_iter().find(|&w| !is_our_window(w)) {
            TRAY_WND.set(w);
        }
    }
    TRAY_WND.get()
}

fn new_appbar(tray: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: tray,
        ..Default::default()
    }
}

/// Shows or hides the Windows taskbar.
fn show_tray_windows(show: bool) {
    let tray = tray_wnd();
    let cmd = if show { SW_SHOWNA } else { SW_HIDE };
    if !tray.0.is_null() {
        let _ = unsafe { ShowWindowAsync(tray, cmd) };
    }
    for s in find_top_windows("Shell_SecondaryTrayWnd") {
        let _ = unsafe { ShowWindowAsync(s, cmd) };
    }
}

/// The taskbars of Windows stay hidden, on every screen.
pub fn keep_windows_bars_hidden() {
    let tray = tray_wnd();
    if !tray.0.is_null() {
        hide_windows_bar(tray);
    }
    let mut after: Option<HWND> = None;
    // SAFETY: only looks for windows by class name.
    while let Ok(w) = unsafe { FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) } {
        hide_windows_bar(w);
        after = Some(w);
    }
}

fn hide_windows_bar(h: HWND) {
    disable_async(h);
    // SAFETY: doesn't wait for Explorer.
    unsafe {
        if IsWindowVisible(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_HIDE);
        }
    }
}

/// Disable a window of Explorer. EnableWindow waits for Explorer to answer, which can take seconds while it is
/// starting, so it runs on a thread of its own, one at a time.
pub fn disable_async(h: HWND) {
    use std::sync::atomic::AtomicBool;
    static BUSY: AtomicBool = AtomicBool::new(false);
    if !unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(h) }.as_bool()
        || BUSY.swap(true, Ordering::AcqRel)
    {
        return; // disabled already, or tried again by the next check
    }
    let raw = h.0 as isize;
    let started = aether_core::background::aside("disable-explorer-bar", move || {
        let _ = unsafe { EnableWindow(HWND(raw as *mut c_void), false) };
        BUSY.store(false, Ordering::Release);
    });
    if !started {
        BUSY.store(false, Ordering::Release);
    }
}

/// Hide the native Windows taskbar strictly in-memory (`EnableWindow(false)` + `SW_HIDE` + show hook)
/// WITHOUT modifying the user's Windows taskbar auto-hide setting (`StuckRects3` / `ABS_AUTOHIDE`).
/// Works seamlessly with stock Windows defaults and leaves zero modified OS personalization if stopped
/// or interrupted unexpectedly.
pub fn hide_native_taskbar() {
    // Ensure Windows never draws floating minimized window stubs in the bottom-left corner
    // while the native taskbar is hidden (both full-shell and side-by-side Explorer modes).
    crate::features::desktop::minimized::arrange_hide_minimized();
    let tray = tray_wnd();
    if tray.0.is_null() {
        return;
    }
    disable_async(tray);
    show_tray_windows(false);
    for s in find_top_windows("Shell_SecondaryTrayWnd") {
        disable_async(s);
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(tray, Some(&mut pid as *mut u32)) };
    if pid != TRAY_PID.get() {
        // Immediately re-hide if Explorer re-shows the tray window while AetherRS shell is active.
        let old = TRAY_HK_SHOW.get();
        if !old.0.is_null() {
            let _ = unsafe { UnhookWinEvent(old) };
        }
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                None,
                Some(crate::shell::window_events::win_event_proc),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        TRAY_HK_SHOW.set(hook);
        TRAY_PID.set(pid);
    }
}

/// Gives the Windows taskbar back when AetherRS ends normally.
pub fn restore_native_taskbar() {
    let hook = TRAY_HK_SHOW.get();
    if !hook.0.is_null() {
        let _ = unsafe { UnhookWinEvent(hook) };
        TRAY_HK_SHOW.set(HWINEVENTHOOK(std::ptr::null_mut()));
        TRAY_PID.set(0);
    }
    let tray = tray_wnd();
    if !tray.0.is_null() {
        let _ = unsafe { EnableWindow(tray, true) };
    }
    for s in find_top_windows("Shell_SecondaryTrayWnd") {
        let _ = unsafe { EnableWindow(s, true) };
    }
    show_tray_windows(true);
    give_auto_hide_back(tray);
    crate::features::desktop::minimized::restore_minimized_metrics();
}

/// Explorer's own setting for hiding its taskbar, as it was before AetherRS changed it.
pub fn give_auto_hide_back(tray: HWND) {
    let orig = ORIG_AUTO_HIDE.get();
    if orig < 0 {
        return;
    }
    // The original value is only deleted once the taskbar has it. Without a taskbar (Explorer isn't running yet) it
    // stays, for the next restore.
    if tray.0.is_null() {
        return;
    }
    let mut ab = new_appbar(tray);
    let flag: u32 = if orig != 0 { ABS_AUTOHIDE } else { ABS_ALWAYSONTOP };
    ab.lParam = LPARAM(flag as isize);
    explorer_appbar_msg(ABM_SETSTATE, &mut ab);
    ORIG_AUTO_HIDE.set(-1);
    let _ = ini_delete("state", "OrigAutoHide");
}

/// Our own window of the class `Shell_TrayWnd` (the tray host), 0 while there is none.
static OUR_HOST: AtomicIsize = AtomicIsize::new(0);

pub fn our_host() -> HWND {
    HWND(OUR_HOST.load(Ordering::Relaxed) as *mut _)
}

/// The tray host was made, or closed (null). Gives the one before.
pub fn set_our_host(h: HWND) -> HWND {
    HWND(OUR_HOST.swap(h.0 as isize, Ordering::Relaxed) as *mut _)
}

/// Explorer has left: nothing of its taskbar is valid any more.
pub fn forget() {
    let hook = TRAY_HK_SHOW.get();
    if !hook.0.is_null() {
        // SAFETY: our own hook, removed once.
        let _ = unsafe { UnhookWinEvent(hook) };
        TRAY_HK_SHOW.set(HWINEVENTHOOK(std::ptr::null_mut()));
    }
    TRAY_PID.set(0);
    TRAY_WND.set(HWND(std::ptr::null_mut()));
}

/// Send `SHAppBarMessage` directly to Windows Explorer's `Shell_TrayWnd`, temporarily lowering
/// AetherRS's topmost `Shell_TrayWnd` below Explorer so `shell32.dll` resolves
/// Explorer's real HWND & PID for `SHAllocShared` instead of routing back into our own window.
pub(crate) fn explorer_appbar_msg(msg: u32, ab: &mut APPBARDATA) -> usize {
    let host = our_host();
    let lowered = !host.0.is_null() && !tray_wnd().0.is_null();
    if lowered {
        let _ = unsafe {
            SetWindowPos(
                host,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
    }
    let res = unsafe { SHAppBarMessage(msg, ab) };
    if lowered {
        let _ = unsafe {
            SetWindowPos(
                host,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
    }
    res
}
