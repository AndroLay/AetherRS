//! The windows that are open, matched to the programs on the taskbar.

use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow};
use windows::core::BOOL;
use aether_shell_rt::icons::icon_free;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::{APPS, add_running_app, match_app};
use aether_shell_rt::window_identity::{WC, is_task_window, window_identity};
use crate::features::dock::state::MAXW;
use crate::sync::SyncCell;

/// Set when the programs or items changed and `relayout` is needed.
static LAYOUT_DIRTY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// `EnumWindows` callback: links task windows to programs. `lp` holds the foreground window.
unsafe extern "system" fn enum_win(h: HWND, lp: LPARAM) -> BOOL {
    if !is_task_window(h) {
        return BOOL(1);
    }
    if IsIconic(h).as_bool() {
        crate::features::desktop::minimized::hide_minimized_stub(h);
    }
    let Some(w) = window_identity(h) else {
        return BOOL(1);
    };
    // APPS isn't borrowed while match/add run: both use it themselves.
    let i = match match_app(&w) {
        Some(i) => i,
        None => match add_running_app(&w, h) {
            Some(i) => {
                LAYOUT_DIRTY.set(true);
                i
            }
            None => return BOOL(1),
        },
    };
    let mut apps = APPS.borrow_mut();
    if let Some(a) = apps.get_mut(i) {
        if (a.wins.len() as i32) < MAXW {
            a.wins.push(h);
        }
        if h.0 as isize == lp.0 {
            a.fg = true;
        }
    }
    BOOL(1)
}

/// A fingerprint of the programs, to notice changes.
fn apps_signature() -> u32 {
    let apps = APPS.borrow();
    let mut h: u32 = 2166136261u32 ^ (apps.len() as u32);
    for a in apps.iter() {
        let bits = ((a.wins.len() as u32) << 2) | (a.fg as u32) | ((a.flash as u32) << 1);
        h = (h ^ bits).wrapping_mul(16777619u32);
    }
    h
}

/// Looks for task windows, rebuilds the programs and updates the screen.
pub fn refresh_windows() {
    let sig0 = apps_signature();
    {
        let mut wc = WC.borrow_mut();
        for e in wc.iter_mut() {
            e.seen = false;
        }
    }
    // Remember which ones were running and empty their window lists; `enum_win` fills them again.
    let was_running: Vec<bool> = {
        let mut apps = APPS.borrow_mut();
        let v: Vec<bool> = apps.iter().map(|a| !a.wins.is_empty()).collect();
        for a in apps.iter_mut() {
            a.wins.clear();
            a.fg = false;
        }
        v
    };
    let before = was_running.len();
    let fg = unsafe { GetForegroundWindow() };
    let _ = unsafe { EnumWindows(Some(enum_win), LPARAM(fg.0 as isize)) };
    {
        let apps = APPS.borrow();
        let come_and_go = aether_shell_rt::prefs::look(crate::bar_fields::Look::Pinned) != 0; // pinned ones, too
        for i in 0..before.min(apps.len()) {
            if (apps[i].pin < 0 || come_and_go) && was_running[i] != !apps[i].wins.is_empty() {
                LAYOUT_DIRTY.set(true);
            }
        }
    }
    // Drop programs that aren't running, except pinned ones (pin >= 0 or spin != 0). The index stays when one is
    // removed.
    let mut i = 0usize;
    loop {
        if i >= APPS.borrow().len() {
            break;
        }
        let remove = {
            let mut apps = APPS.borrow_mut();
            let a = &mut apps[i];
            if a.fg || a.wins.is_empty() {
                a.flash = false;
            }
            a.pin < 0 && a.spin == 0 && a.wins.is_empty()
        };
        if remove {
            let mut gone = APPS.borrow_mut().remove(i);
            icon_free(&mut gone.icon);
            LAYOUT_DIRTY.set(true);
        } else {
            i += 1;
        }
    }
    WC.borrow_mut().retain(|e| e.seen);
    crate::features::windows_compat::taskbar_api::buttons_sync();
    let sig_changed = apps_signature() != sig0;
    if LAYOUT_DIRTY.get() {
        LAYOUT_DIRTY.set(false);
        super::place::relayout();
    } else if sig_changed {
        super::pills::invalidate_pills(true, false); // only draw when something changed
    }
    if sig_changed {
        crate::shell::hooks::start_lists_changed(false);
        super::anim::start_anim(); // the active mark is animated too
        crate::shell::widgets::bar_app_tick();
    }
}
