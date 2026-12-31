//! The battery panel: charge, battery saver, power mode and the last 24 hours.
//! `README.md` in this folder says what it owns.

mod icons;
mod plan;
mod state;
mod view;
pub mod ways;

use std::cell::RefCell;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use aether_shell_rt::bar::PAN;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::DIR;
use aether_shell_rt::win::{s, w12_invalidate};
use crate::features::panel_area;
use crate::features::quick_settings::pages;
use crate::sync::SyncCell;
use crate::wide::{pcw, to_wide_z};
use state::{History, Modes, State};

pub use plan::set_mode;
pub use view::draw;

const WIDTH: i32 = 400;
const HEIGHT: i32 = 432;

const ID_SAVER: i32 = 400;
const ID_SET: i32 = 401;
const ID_MORE: i32 = 402;
const ID_MODE: i32 = 403; // 403..405
const ID_THRESH: i32 = 406;
const ID_HOUR: i32 = 470; // 470..493: one bar per hour, only for the hint

static POWER: SyncCell<RefCell<State>> =
    SyncCell::new(RefCell::new(State { history: None, modes: Modes { mode: -1, custom: false, saver_from: -1 } }));

/// Read or change the state. `f` calls nothing in Windows: Windows is asked before, and the answer put in.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut POWER.borrow_mut())
}

/// Asks Windows for the plan, the mode and the saver's level: when the panel opens and after a change.
fn read_modes() -> Modes {
    let m = plan::read();
    with(|s| s.modes = m);
    m
}

/// Power mode for Quick Settings: 0 = efficient, 1 = balanced, 2 = fast; -1 = can't be read. `true` = a plan of its own is
/// active, in which Windows has no such modes.
pub fn mode() -> (i32, bool) {
    let m = read_modes();
    (m.mode, m.custom)
}

/// UTC hours since 1601: they follow each other and don't change with the time zone.
fn hour_now() -> u32 {
    let ft = unsafe { GetSystemTimeAsFileTime() };
    let t = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    (t / 36_000_000_000u64) as u32
}

/// Adds the battery's state to the hourly history; the file is written once per hour.
pub fn note(pct: i32, charging: bool) {
    let path = std::path::PathBuf::from(DIR.borrow().as_str()).join("battery-history.dat");
    if with(|s| s.history.is_none()) {
        let old = std::fs::read(&path).ok().and_then(|b| History::decode(&b)).unwrap_or(History::EMPTY);
        with(|s| s.history = Some(old));
    }
    let hour = hour_now();
    let bytes = with(|s| s.history.as_mut().and_then(|h| h.note(hour, pct, charging).then(|| h.encode())));
    if let Some(bytes) = bytes {
        aether_core::save::keep(&path, bytes);
    }
}

/// Size of the panel.
pub fn measure(cw: &mut i32, ch: &mut i32) {
    *cw = s(WIDTH as f32);
    *ch = s(HEIGHT as f32);
    read_modes();
}

/// The battery's "more" menu.
fn more_menu() {
    let Ok(mn) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let t1 = to_wide_z("Power && battery settings");
    let t2 = to_wide_z("Battery usage per app");
    let _ = unsafe { crate::lang::AppendMenuW(mn, MF_STRING, 1, pcw(&t1)) };
    let _ = unsafe { crate::lang::AppendMenuW(mn, MF_STRING, 2, pcw(&t2)) };
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let cmd = crate::shell::menu::track_menu_ex(
        mn,
        PAN.get(),
        pt,
        (TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_NONOTIFY).0,
    );
    let _ = unsafe { DestroyMenu(mn) };
    if cmd == 1 {
        panel_area::leave_for("ms-settings:powersleep");
    } else if cmd == 2 {
        panel_area::leave_for("ms-settings:batterysaver-usagedetails");
    }
}

/// Handles clicks on the Battery flyout.
pub fn activate(id: i32) {
    if id == ID_THRESH {
        let Ok(mn) = (unsafe { CreatePopupMenu() }) else { return };
        let cur = with(|s| s.modes.saver_from);
        for &(val, lbl) in &[(10i32, "10%"), (20, "20%"), (30, "30%"), (50, "50%"), (100, "Always"), (0, "Never")] {
            let w = to_wide_z(lbl);
            let fl = if cur == val { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = unsafe { crate::lang::AppendMenuW(mn, fl, (val + 1) as usize, pcw(&w)) };
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let cmd = crate::shell::menu::track_menu_ex(mn, PAN.get(), pt, (TPM_RETURNCMD | TPM_LEFTALIGN | TPM_NONOTIFY).0);
        let _ = unsafe { DestroyMenu(mn) };
        if cmd > 0 {
            plan::set_saver_from((cmd - 1) as u32);
            read_modes();
            if !PAN.get().0.is_null() {
                w12_invalidate(PAN.get(), None, false);
            }
        }
        return;
    }
    if id == ID_SAVER {
        plan::set_saver_from(if read_modes().saver_from >= 100 { 20 } else { 100 });
        read_modes();
        w12_invalidate(PAN.get(), None, false);
    } else if id == ID_SET {
        panel_area::quick_settings(pages::SUB_POWER);
    } else if id == ID_MORE {
        more_menu();
    } else if id >= ID_MODE && id < ID_MODE + 3 {
        // a custom plan: not changed from here
        if with(|s| s.modes.custom) || !plan::can_set_mode() {
            return panel_area::quick_settings(pages::SUB_POWER); // it says why there is nothing to choose
        }
        if plan::set_mode(id - ID_MODE) {
            read_modes();
        }
        let pan = PAN.get();
        if !pan.0.is_null() {
            w12_invalidate(pan, None, false);
        }
    }
}
