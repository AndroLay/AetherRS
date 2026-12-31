//! Its size, what it starts with, and the lists of pinned and recent programs.

use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::core::PWSTR;
use aether_shell_rt::prefs::{ini_int, ini_string};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::win::s;
use crate::start_lists::w12_start_build_pin_indices;
use super::all_apps::st_all_apps_invalidate;
use super::file_icons::fs_icon_free_all;
use super::folders::load_pin_folders;
use super::icons::start_icons_slim;
use super::index::st_idx_refresh;
use super::notes::load_notes_cache;
use super::phone::start_nl_check;
use super::quick_links::load_quick_links;
use super::results::st_search;
use super::scroll::all_scroll_reset;
use super::state::{START, ST_ALL_APPS_MODE, ST_Q_LEN};

// Size of the panel and limits of its lists.
const START_W: i32 = 860;
/// 680, so unified Pinned + Recommended + All + Right Hub fit comfortably.
const START_H: i32 = 680;
const START_PINS: i32 = 24;
/// Pinned and recent programs, as numbers in the index.
pub(super) struct ListState {
    pub(super) pinned: RefCell<Vec<i32>>,
    pub(super) recent: RefCell<Vec<i32>>,
    pub(super) ready: Cell<bool>,
}

impl ListState {
    pub(super) const fn new() -> Self {
        Self {
            pinned: RefCell::new(Vec::new()),
            recent: RefCell::new(Vec::new()),
            ready: Cell::new(false),
        }
    }
}

/// Marks Start's list to be built again. Called from the dock (relayout) and start_draw.rs.
pub(super) fn start_lists_invalidate() {
    START.lists.ready.set(false);
    START.found.round.set(-1);
}

/// Pins, running programs or the language changed. `true` = the list of all programs is made again too.
pub fn lists_changed(all: bool) {
    start_lists_invalidate();
    if all {
        st_all_apps_invalidate();
    }
}

/// The number of pinned programs last time.
static START_LAST_N: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// The panel uses this to measure PN_START (supports `start_size` presets and custom `startW`/`startH`, `71-20`).
pub fn start_measure(cw: &mut i32, ch: &mut i32) {
    let preset = ini_string("shell", "start_size", "default", 16);
    let (def_w, def_h) = if preset.eq_ignore_ascii_case("compact") {
        (680, 580)
    } else if preset.eq_ignore_ascii_case("wide") {
        (960, 740)
    } else {
        (START_W, START_H)
    };
    let w = ini_int("shell", "startW", def_w).clamp(560, 1120);
    let h = ini_int("shell", "startH", def_h).clamp(480, 900);
    *cw = s(w as f32);
    *ch = s(h as f32);
    if !START.user_known.get() {
        let mut buf = START.user.borrow_mut();
        let mut n: u32 = buf.len() as u32;
        let ok = unsafe { GetUserNameW(Some(PWSTR(buf.as_mut_ptr())), &mut n) }.is_ok();
        START.user_known.set(ok);
    }
    st_all_apps_invalidate();
    start_lists_invalidate();
    load_quick_links();
    load_notes_cache();
    start_nl_check();
    if crate::nl_json::is_installed() {
        crate::features::nectarlink::open();
    }
    st_idx_refresh();
    load_pin_folders();
}

/// Clears the query, power menu, selection, open folder, and scroll state.
pub fn start_reset() {
    START.found.query.borrow_mut()[0] = 0;
    ST_Q_LEN.set(0);
    START.power.menu.set(0);
    START.folders.open.set(-1);
    START.found.selected.set(0);
    START.found.more.take();
    START.home_selected.set(-1);
    ST_ALL_APPS_MODE.set(false);
    all_scroll_reset();
    START.all_selected.set(-1);
    start_icons_slim();
    fs_icon_free_all();
    super::usage::let_go();
}

/// Fills Pinned, Recent and the search results.
pub(super) fn start_build_lists() {
    let napps = crate::features::dock::parts::apps_count();
    if START_LAST_N.get() != napps {
        START_LAST_N.set(napps);
        start_lists_invalidate();
    }
    if START.lists.ready.get() {
        st_search();
        return;
    }
    {
        let apps = APPS.borrow();
        let mut pin = vec![0i32; START_PINS.max(0) as usize];
        let n = w12_start_build_pin_indices(&apps[..], napps, START_PINS, &mut pin[..]);
        pin.truncate(n.max(0) as usize);
        let mut rec: Vec<i32> = Vec::new();
        let lim = (napps.max(0) as usize).min(apps.len());
        for pass in 0..2 {
            for i in 0..lim {
                if !apps[i].wins.is_empty() && apps[i].fg == (pass == 0) {
                    rec.push(i as i32);
                }
            }
        }
        *START.lists.pinned.borrow_mut() = pin;
        *START.lists.recent.borrow_mut() = rec;
    }
    START.lists.ready.set(true);
    st_search();
}
