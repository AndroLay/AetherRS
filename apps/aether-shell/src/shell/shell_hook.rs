//! What Windows says about the windows of other programs (`WM_SHELLHOOK`).

use std::ffi::c_void;
use aether_shell_rt::bar::{ITEMS, IT_APP, NBOTTOM, NITEMS, PILLS};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::window_identity::is_task_window;

/// HSHELL_FLASH (0x8006) and HSHELL_RUDEAPPACTIVATED (0x8004) are missing in windows 0.61.3.
const HSHELL_FLASH_W12: usize = 0x8006;
const HSHELL_RUDEAPPACTIVATED_W12: usize = 0x8004;

/// SHELLHOOKINFO (wp == HSHELL_GETMINRECT): `hwnd` is the input, `rc` the output.
#[repr(C)]
pub struct ShellHookInfo {
    pub hwnd: HWND,
    pub rc: RECT,
}

/// The rectangle of the dock icon of window `hwnd` (HSHELL_GETMINRECT). Only program items in a visible pill.
fn min_rect_for(hwnd: HWND) -> Option<RECT> {
    let n = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    let pills = PILLS.borrow();
    let apps = APPS.borrow();
    for it in items.iter().take(n) {
        if it.ty != IT_APP || it.pill < 0 || it.pill >= NBOTTOM {
            continue;
        }
        let Some(p) = pills.get(it.pill as usize) else {
            continue;
        };
        if !p.shown {
            continue;
        }
        let Some(app) = apps.get(it.app as usize) else {
            continue;
        };
        if !app.wins.contains(&hwnd) {
            continue;
        }
        return Some(crate::features::bar_place::item_rect(it, p));
    }
    None
}

/// WM_SHELLHOOK, except AppCommand. Always gives an LRESULT.
pub(super) fn shell_hook_msg(wp: WPARAM, lp: LPARAM) -> LRESULT {
    if wp.0 == 5 /* HSHELL_GETMINRECT */ && lp.0 != 0 {
        let info = lp.0 as usize as *mut ShellHookInfo;
        // SAFETY: for HSHELL_GETMINRECT lp is a SHELLHOOKINFO* from the system.
        let hwnd = unsafe { (*info).hwnd };
        return match min_rect_for(hwnd) {
            Some(rc) => {
                // SAFETY: as above.
                unsafe { (*info).rc = rc };
                LRESULT(1)
            }
            None => LRESULT(0),
        };
    }
    if wp.0 == 8 /* HSHELL_LANGUAGE */ {
        crate::features::kbd::look();
    }
    if wp.0 == HSHELL_FLASH_W12 {
        let target = lp.0;
        let mut flashed = false;
        let mut known = false;
        for app in APPS.borrow_mut().iter_mut() {
            if app.wins.iter().any(|w| w.0 as isize == target) {
                known = true;
                app.flash |= !app.fg;
                flashed |= !app.fg;
            }
        }
        // A window without a button asks for attention: Windows' question for administrator rights does when it can't
        // come to the front. It gets its button now, and its next flash marks it.
        let h = HWND(target as *mut c_void);
        if !known && is_task_window(h) {
            if aether_core::proc::is_admin_question(h) {
                log("taskbar: the question for administrator rights is waiting behind other windows");
                crate::features::dock::hide::attention();
            }
            super::foreground::schedule_refresh();
        }
        // Called after the borrow_mut of APPS ended, to avoid a BorrowMutError.
        if flashed {
            crate::features::dock::hide::attention();
            crate::features::dock::pills::invalidate_pills(true, false);
        }
    } else if wp.0 == HSHELL_RUDEAPPACTIVATED_W12 {
        // Windows kernel fullscreen signal (browsers, HTML5 video, games): update dock immediately
        // instead of waiting for the 4s T_FGPOLL fallback, plus a 60ms settle check for animated transitions.
        super::foreground::update_foreground(false);
        super::window_events::look_soon();
        super::foreground::schedule_refresh();
    } else if [
        HSHELL_WINDOWCREATED as usize,
        HSHELL_WINDOWDESTROYED as usize,
        HSHELL_WINDOWACTIVATED as usize,
        HSHELL_WINDOWREPLACED as usize, // 13
        14,                             // HSHELL_WINDOWREPLACING
        16,                             // HSHELL_MONITORCHANGED
    ]
    .contains(&wp.0)
    {
        if wp.0 == HSHELL_WINDOWACTIVATED as usize {
            super::window_events::look_soon();
        }
        super::foreground::schedule_refresh();
    }
    LRESULT(0)
}
