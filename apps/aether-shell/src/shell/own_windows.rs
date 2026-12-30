//! The shell's own windows: made at the start, destroyed at the end.

use windows::Win32::UI::Controls::{
    TOOLTIPS_CLASSW, TTF_ABSOLUTE, TTF_TRACK, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH, TTS_ALWAYSTIP, TTS_NOPREFIX,
    TTTOOLINFOW,
};
use aether_shell_rt::bar::{ANIM_WND, GLOW, NBOTTOM, PILLS, P_CAL, P_CLOCK, P_MEDIA, P_SYS, pills_ensure};
use aether_shell_rt::ids::{WM_PEEK, WM_SETMODE, WM_W12_OPEN};
use aether_shell_rt::prefs::NOTCH_ON;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::WM_AETHER_SETTINGS;
use aether_shell_rt::win::{MSG, TIP, reg_class, s};
use super::messages::msg_proc;

/// The classes of all windows of the shell but the notch.
pub(super) fn register_classes() {
    // The message window has no cursor, the others have the arrow. "AetherRSShellPill" is registered
    // in create_pill.
    reg_class(w!("AetherRSShellMsg"), Some(msg_proc), WNDCLASS_STYLES(0), false);
    crate::features::tray::register_classes();
    crate::features::clipboard::register_class();
    crate::features::taskbar_preview::register_class();
    reg_class(w!("AetherRSShellAnim"), Some(crate::features::dock::minimize::anim_wnd_proc), WNDCLASS_STYLES(0), true);
    reg_class(w!("AetherRSShellGlow"), Some(glow_proc), WNDCLASS_STYLES(0), true);
    crate::features::panel::register_class();
}

/// The window that gets every message for the shell. Commands from a program without administrator rights are let in.
pub(super) fn make_message_window(hi: HINSTANCE) -> Option<HWND> {
    let msg_hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("AetherRSShellMsg"),
            w!("AetherRS"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hi),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return None,
    };
    MSG.set(msg_hwnd);
    aether_core::sync::bind_ui_thread();
    aether_core::trace::start();
    // Start kernel-authenticated Named Pipe for open requests (`\\.\pipe\aether-open`).
    aether_shell_core::links::shell_ipc::start_open_pipe_server(msg_hwnd, WM_W12_OPEN);
    // Old `.prev` cleanup is deferred to T_START_TRIM (5 s post-boot) so logon paint stays instant.
    let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_CLOSE, MSGFLT_ALLOW, None) };
    let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_SETMODE, MSGFLT_ALLOW, None) };
    let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_PEEK, MSGFLT_ALLOW, None) };
    if WM_AETHER_SETTINGS.get() != 0 {
        let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_AETHER_SETTINGS.get(), MSGFLT_ALLOW, None) };
    }
    Some(msg_hwnd)
}

/// The taskbar's tooltip, at most 360 px wide.
pub(super) fn make_tooltip(hi: HINSTANCE, msg_hwnd: HWND) {
    let tip = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            TOOLTIPS_CLASSW,
            PCWSTR::null(),
            WINDOW_STYLE(WS_POPUP.0 | TTS_NOPREFIX | TTS_ALWAYSTIP),
            0,
            0,
            0,
            0,
            Some(msg_hwnd),
            None,
            Some(hi),
            None,
        )
    }
    .ok();
    if let Some(tip_hwnd) = tip {
        TIP.set(tip_hwnd);
        let mut empty = [0u16; 1];
        let ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_TRACK | TTF_ABSOLUTE,
            hwnd: msg_hwnd,
            uId: 1,
            lpszText: PWSTR(empty.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            SendMessageW(tip_hwnd, TTM_ADDTOOLW, None, Some(LPARAM(&ti as *const TTTOOLINFOW as isize)));
            SendMessageW(tip_hwnd, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(s(360.0) as isize)));
        }
    }
}

/// The windows the bar is made of.
pub(super) fn make_pills() {
    // the pills. PILLS[i].h is set here, not in create_pill.
    pills_ensure();
    let set_pill = |idx: i32| {
        let h = crate::features::dock::pills::create_pill(idx);
        PILLS.borrow_mut()[idx as usize].h = h;
    };
    for i in 0..NBOTTOM {
        set_pill(i);
    }
    if !NOTCH_ON.get() {
        set_pill(P_CLOCK);
        set_pill(P_MEDIA);
    }
    set_pill(P_SYS);
    set_pill(P_CAL);
}

/// The light behind the dock.
pub(super) fn make_glow(hi: HINSTANCE) {
    GLOW.set(hwnd_or_null(unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("AetherRSShellGlow"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hi),
            None,
        )
    }));
}

/// The window in which a program flies into its icon.
pub(super) fn make_anim_window(hi: HINSTANCE) {
    ANIM_WND.set(hwnd_or_null(unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("AetherRSShellAnim"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hi),
            None,
        )
    }));
}

/// Default window procedure of the glow class.
pub unsafe extern "system" fn glow_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, wp, lp)
}

/// The HWND of a window that was just made; null on failure.
fn hwnd_or_null(r: windows::core::Result<HWND>) -> HWND {
    r.unwrap_or(HWND(std::ptr::null_mut()))
}

/// Destroys a window when there is one and clears its handle.
pub(super) fn destroy_win(cell: &SyncCell<Cell<HWND>>) {
    let h = cell.get();
    if !h.0.is_null() {
        let _ = unsafe { DestroyWindow(h) };
        cell.set(HWND(std::ptr::null_mut()));
    }
}
