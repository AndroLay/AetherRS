//! The Windows key: opens or closes Start, also above a game.

use std::ffi::c_void;
use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::bar::{ITEMS, IT_START, PAN, PANEL_OPEN, PN_START};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{FULLSCREEN, FULLSCREEN_START_PEEK, QUITTING, WIN_KEY, WIN_KEY_TICK};
use aether_shell_rt::theme::MICA_FULLSCREEN_SNAPSHOT;
use aether_shell_rt::win::{MSG, w12_invalidate};
use crate::features::panel::{panel_close, panel_toggle};
use crate::features::start::start_reset;
use crate::ui_logic::{W12_STARTKEY_NONE, W12_STARTKEY_SEARCH, w12_start_shortcut_action};

/// Redraws the panel when there is one.
pub(super) fn invalidate_pan() {
    let p = PAN.get();
    if !p.0.is_null() {
        let _ = w12_invalidate(p, None, false);
    }
}

/// Opens or closes AetherRS's Start above the dock's Start icon, or at the bottom center of the screen. `shortcut` =
/// W12_STARTKEY_TOGGLE or W12_STARTKEY_SEARCH (ui_logic.rs).
pub fn start_from_key(shortcut: i32) {
    let search = shortcut == W12_STARTKEY_SEARCH;
    if PANEL_OPEN.get() == PN_START {
        if !search {
            panel_close();
            return;
        }
        start_reset();
        invalidate_pan();
        return;
    }
    if FULLSCREEN.get() {
        if MICA_FULLSCREEN_SNAPSHOT.get() {
            crate::features::glass::mica_restore_wallpaper();
        }
        let _ = crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(false, false); // when the game can't be captured, the current wallpaper is used
        MICA_FULLSCREEN_SNAPSHOT.set(crate::features::glass::mica_capture_fullscreen()); // one sample before AetherRS appears above a game
        FULLSCREEN_START_PEEK.set(true);
        crate::features::dock::pills::apply_pills(true);
    }
    let start_idx = ITEMS.borrow().iter().position(|it| it.ty == IT_START);
    if let Some(i) = start_idx {
        crate::features::dock::clicks::activate_item(i as i32, false);
        if search && PANEL_OPEN.get() == PN_START {
            start_reset();
            invalidate_pan();
        }
        if FULLSCREEN_START_PEEK.get() && PANEL_OPEN.get() != PN_START {
            FULLSCREEN_START_PEEK.set(false);
            crate::features::glass::mica_restore_wallpaper();
            crate::features::dock::pills::apply_pills(false);
        }
        return;
    }
    let (left, right, bottom) = {
        let mut work: RECT = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work as *mut RECT as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok();
        if ok {
            (work.left, work.right, work.bottom)
        } else {
            let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
            (0, w, h)
        }
    };
    panel_toggle(PN_START, (left + right) / 2, bottom);
    if search && PANEL_OPEN.get() == PN_START {
        start_reset();
        invalidate_pan();
    }
}

/// A lone Windows key press that did not reach the hook (source HkTaskList, 546–554).
/// Ignored when the hook just handled it (less than 600 ms ago).
pub fn hk_task_list() {
    // SAFETY: GetTickCount has no preconditions.
    let now = unsafe { GetTickCount64() };
    if now.saturating_sub(WIN_KEY_TICK.get()) < 600 {
        return;
    }
    let a = w12_start_shortcut_action(
        true,
        false,
        false,
        WIN_KEY.get(),
        QUITTING.get(),
        !MSG.get().0.is_null(),
    );
    if a != W12_STARTKEY_NONE {
        start_from_key(a as i32);
    }
}
