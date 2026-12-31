//! Shortcuts for the taskbar: programs by number, the next program, and the calendar.

use std::ffi::c_void;
use aether_shell_rt::bar::{ITEMS, IT_APP, IT_BELL, IT_CLOCK, IT_TCLOCK, NBOTTOM, NITEMS, PILLS, PN_CAL};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::win::s;
use crate::features::panel::panel_toggle;

/// Index of the n-th (1-based) dock item of type IT_APP (HkDockItem). None when there is none.
fn hk_dock_item(n: i32) -> Option<usize> {
    let count = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    let mut seen = 0;
    for (i, it) in items.iter().take(count).enumerate() {
        if it.ty == IT_APP {
            seen += 1;
            if seen == n {
                return Some(i);
            }
        }
    }
    None
}

/// Win+Shift+n (how 0): new instance. Win+Ctrl+n (how 1): last window, cycling when the app is already active.
/// Win+Alt+n (how 2): app menu (jump list) from the dock pill. Win+Ctrl+Shift+n (how 3): once more, as administrator.
pub(super) fn hk_dock(n: i32, how: i32) {
    let Some(i) = hk_dock_item(n) else {
        return;
    };
    let (ai, pill_i, item_x, item_w) = {
        let items = ITEMS.borrow();
        let Some(it) = items.get(i) else {
            return;
        };
        (it.app, it.pill, it.x, it.w)
    };
    if ai < 0 || ai >= crate::features::dock::parts::apps_count() {
        return;
    }
    if how == 0 {
        crate::features::dock::clicks::click_app(ai, true);
        return;
    }
    if how == 3 {
        crate::features::dock::clicks::app_as_admin(ai);
        return;
    }
    if how == 1 {
        let wins: Vec<HWND> = match APPS.borrow().get(ai as usize) {
            Some(a) => a.wins.clone(),
            None => return,
        };
        if wins.is_empty() {
            crate::features::dock::clicks::click_app(ai, false);
            return;
        }
        // SAFETY: GetForegroundWindow does not read our memory.
        let fg = unsafe { GetForegroundWindow() };
        let cur = wins.iter().rposition(|&w| w == fg).map_or(-1i64, |c| c as i64);
        let next = if cur < 0 { 0 } else { (cur as usize + 1) % wins.len() };
        crate::features::dock::clicks::quiet_start(1000);
        crate::shell::other_windows::activate_window(wins[next]);
        return;
    }
    if !(0..NBOTTOM).contains(&pill_i) {
        return;
    }
    let pill = {
        let pills = PILLS.borrow();
        match pills.get(pill_i as usize) {
            Some(p) if !p.h.0.is_null() && p.shown => *p,
            _ => return,
        }
    };
    let (mid, side) = ((item_x + item_w / 2.0) as i32, crate::features::bar_place::side_of(pill_i));
    let pt = if side == 0 {
        POINT { x: pill.x + mid, y: pill.y }
    } else {
        POINT { x: if side == 1 { pill.x + pill.w } else { pill.x }, y: pill.y + mid }
    };
    crate::features::dock::menus::app_menu(pill.h, pt, ai);
}

/// Win+T / Win+Shift+T (dir +1 / -1): move between dock apps that have windows, in dock order (HkCycleDock).
pub(super) fn hk_cycle_dock(dir: i32) {
    // SAFETY: GetForegroundWindow does not read our memory.
    let fg = unsafe { GetForegroundWindow() };
    let count = NITEMS.get().max(0) as usize;
    // Window list per app that has windows, in dock order; cur = position of the active app.
    let mut list: Vec<Vec<HWND>> = Vec::new();
    let mut cur: Option<usize> = None;
    {
        let items = ITEMS.borrow();
        let apps = APPS.borrow();
        for it in items.iter().take(count) {
            if it.ty != IT_APP || it.app < 0 || it.app >= crate::features::dock::parts::apps_count() {
                continue;
            }
            let Some(a) = apps.get(it.app as usize) else {
                continue;
            };
            if a.wins.is_empty() {
                continue;
            }
            if a.wins.contains(&fg) {
                cur = Some(list.len());
            }
            list.push(a.wins.clone());
        }
    }
    let n = list.len();
    if n == 0 {
        return;
    }
    let next = match cur {
        None => {
            if dir > 0 {
                0
            } else {
                n - 1
            }
        }
        Some(c) => ((c as i64 + dir as i64 + n as i64) % n as i64) as usize,
    };
    crate::features::dock::clicks::quiet_start(1000);
    crate::shell::other_windows::activate_window(list[next][0]);
}

/// Activate the first dock item of type `ty` whose pill is visible (HkItem). true when found and activated.
pub(super) fn hk_item(ty: i32) -> bool {
    let count = NITEMS.get().max(0) as usize;
    let found = {
        let items = ITEMS.borrow();
        let pills = PILLS.borrow();
        items.iter().take(count).enumerate().find_map(|(i, it)| {
            let shown = it.pill >= 0 && it.pill < NBOTTOM && pills.get(it.pill as usize).map_or(false, |p| p.shown);
            (it.ty == ty && shown).then_some(i)
        })
    };
    match found {
        Some(i) => {
            crate::features::dock::clicks::activate_item(i as i32, false);
            true
        }
        None => false,
    }
}

/// Win+N / Win+Alt+D: calendar + notifications (PN_CAL), from the dock clock when visible (HkCalendar).
pub(super) fn hk_calendar() {
    if hk_item(IT_BELL) || hk_item(IT_CLOCK) || hk_item(IT_TCLOCK) {
        return;
    }
    let mut work = RECT::default();
    // SAFETY: work is a RECT that lives for the call; SPI_GETWORKAREA fills the RECT.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    panel_toggle(PN_CAL, work.right - s(170.0), work.bottom);
}
