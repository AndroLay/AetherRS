//! Opening and closing it.

use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use crate::notch::state::{NTT_NOTES, NT_IDLE, NT_OPEN, NT_PEEK};
use crate::prefs::NOTCH_ON;
use crate::prelude::*;
use crate::sys_metrics::{SYS_TIMER, sys_release, sys_sample};
use crate::win::w12_invalidate;
use super::ids::{NTT_NOTIF, NTT_SHELF};
use super::notes::nt_notes_load;
use super::pages::nt_main_tab;
use super::place::{nt_go, nt_misplaced, nt_target};
use super::song::{nt_live_on, nt_viz_sync};
use super::state::{NOTCH, NT_STATE, NT_WND, nt_alive};
use super::window::notch_create;

static NT_PREV_FG: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));

/// Open the notch on its notification list. Without a notch: the one behind the clock.
pub fn notch_open_notifications() {
    if !NOTCH_ON.get() {
        return crate::hooks::action_run("notifications");
    }
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if nt_alive() && NOTCH.shown.get() {
        nt_open(NTT_NOTIF);
    }
}

/// Win+Alt+N: open or close the notch. Without a notch: the panel behind the clock.
pub fn notch_hotkey() {
    if !NOTCH_ON.get() {
        return crate::hooks::action_run("notifications");
    }
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if !nt_alive() || !NOTCH.shown.get() {
        return;
    }
    if NT_STATE.get() == NT_OPEN {
        nt_close(true);
    } else {
        nt_open(nt_main_tab());
    }
}

/// Forget the cached notchnotif/notchonly so they are re-read from settings.ini (AetherRS Settings).
pub fn notch_cfg_reset() {
    NOTCH.settings.notif.set(-1);
    NOTCH.settings.only.set(-1);
}

// Redraw; when the content size changes (e.g. the equalizer appears), the island animates to the new size.
pub fn notch_invalidate() {
    let wnd = NT_WND.get();
    if wnd.0.is_null() || !NOTCH.shown.get() {
        return;
    }
    if NOTCH.progress.get() >= 1.0 {
        let t = nt_target(NT_STATE.get());
        let to = NOTCH.target.get();
        if (t.w - to.w).abs() > 0.5 || (t.h - to.h).abs() > 0.5 || nt_misplaced() {
            nt_go(NT_STATE.get());
            return;
        }
    }
    // wnd is not null; w12_invalidate posts WM_W12_RENDER for layered windows.
    let _ = w12_invalidate(wnd, None, false);
}

// Temporary peek/HUD; never overrides the open state.
pub fn nt_show_temp(st: i32, ms: u32) {
    let wnd = NT_WND.get();
    if wnd.0.is_null() || !NOTCH.shown.get() || NT_STATE.get() == NT_OPEN {
        return;
    }
    NOTCH.hover_peek.set(false);
    NOTCH.full.set(st == NT_PEEK); // song peek uses the full view
    let t = nt_target(st);
    let to = NOTCH.target.get();
    if NT_STATE.get() != st || (t.w - to.w).abs() > 0.5 || (t.h - to.h).abs() > 0.5 {
        nt_go(st);
    } else {
        let _ = w12_invalidate(wnd, None, false);
    }
    unsafe { SetTimer(Some(wnd), 2, ms, None) };
}

// Open the notch to Shelf during an OLE drag-over WITHOUT stealing foreground focus from the drag source.
pub(super) fn nt_open_for_drop() {
    let wnd = NT_WND.get();
    if wnd.0.is_null() || !NOTCH.shown.get() {
        return;
    }
    NOTCH.tab.set(NTT_SHELF);
    NOTCH.settings_open.set(false);
    NOTCH.drop.peek.set(false);
    let _ = unsafe { KillTimer(Some(wnd), 2) };
    if NT_STATE.get() != NT_OPEN {
        nt_go(NT_OPEN);
    } else {
        let _ = w12_invalidate(wnd, None, false);
    }
}

// Open the panel (NTT_* tab), activate the window so typing goes in, then start per-second updates.
pub(super) fn nt_open(tab: i32) {
    let wnd = NT_WND.get();
    if wnd.0.is_null() || !NOTCH.shown.get() {
        return;
    }
    if NT_STATE.get() != NT_OPEN {
        let fg = unsafe { GetForegroundWindow() };
        NT_PREV_FG.set(if fg != wnd { fg } else { HWND(std::ptr::null_mut()) });
    }
    NOTCH.tab.set(tab);
    if tab == NTT_NOTES {
        nt_notes_load();
    }
    let _ = unsafe { KillTimer(Some(wnd), 2) };
    let ex = unsafe { GetWindowLongPtrW(wnd, GWL_EXSTYLE) };
    unsafe { SetWindowLongPtrW(wnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE.0 as isize)) };
    if !SYS_TIMER.get() {
        sys_sample(); // the System widget is not sampling: start our own while open
    }
    if NT_STATE.get() != NT_OPEN {
        nt_go(NT_OPEN);
    } else {
        let _ = w12_invalidate(wnd, None, false);
    }
    let _ = unsafe {SetForegroundWindow(wnd) }; // active: typing goes to the notes; clicking outside closes (WM_ACTIVATE)
    let fg_now = unsafe { GetForegroundWindow() };
    if fg_now != wnd {
        let fg = unsafe { GetForegroundWindow() };
        let ft = if fg.0.is_null() { 0 } else { unsafe { GetWindowThreadProcessId(fg, None) } };
        let me = unsafe { GetCurrentThreadId() };
        let attached = ft != 0 && ft != me && unsafe { AttachThreadInput(me, ft, true) }.as_bool();
        if attached {
            let _ = unsafe {SetForegroundWindow(wnd) };
            let _ = unsafe {AttachThreadInput(me, ft, false) };
        }
    }
    NOTCH.seconds.set(0);
    unsafe { SetTimer(Some(wnd), 3, 1000, None) };
}

// Close the open panel; return focus to the previous window when requested.
pub(super) fn nt_close(restore_focus: bool) {
    let wnd = NT_WND.get();
    if wnd.0.is_null() {
        return;
    }
    if NT_STATE.get() == NT_OPEN {
        NOTCH.edit.on.set(false);
        NOTCH.edit.drag_kind.set(0);
        NOTCH.edit.dragging.set(false);
        NOTCH.edit.rename.set(-1);
        NOTCH.msg.expanded.set(0);
        NOTCH.msg.scroll.set(0.0);
        let _ = unsafe { KillTimer(Some(wnd), 3) };
        let ex = unsafe { GetWindowLongPtrW(wnd, GWL_EXSTYLE) };
        unsafe { SetWindowLongPtrW(wnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize) };
        if !SYS_TIMER.get() {
            sys_release(); // the PDH query is closed again when the System widget does not use it either
        }
        let back = NT_PREV_FG.get();
        NT_PREV_FG.set(HWND(std::ptr::null_mut()));
        nt_go(if nt_live_on() { NT_PEEK } else { NT_IDLE });
        nt_viz_sync();
        let fg_now = unsafe { GetForegroundWindow() };
        let back_ok = !back.0.is_null() && unsafe { IsWindow(Some(back)) }.as_bool();
        if restore_focus && back_ok && fg_now == wnd {
            let _ = unsafe {SetForegroundWindow(back) };
        }
        return;
    }
    if NT_STATE.get() != NT_IDLE {
        nt_go(if nt_live_on() { NT_PEEK } else { NT_IDLE });
        nt_viz_sync();
    }
}
