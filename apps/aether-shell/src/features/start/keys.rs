//! Typing and the other keys.

use aether_shell_rt::bar::{PANEL_OPEN, PN_START};
use aether_shell_rt::prelude::*;
use super::home::{start_build_lists, start_reset};
use super::home_keys::{HOME_REC_MAX, HomeDir, home_app_at, home_nav};
use super::open::{st_open_hit, start_pick};
use super::results::START_MAXQ;
use super::run_mode::{run_mode_key, run_mode_typed};
use super::scroll::all_scroll_to;
use super::state::{START, ST_Q_LEN};

/// A typed character. `start_key` handles Enter, Backspace and Esc.
pub fn start_char(ch: u16) {
    if ch < 32 || ch == 127 {
        return;
    }
    if START.power.menu.get() != 0 {
        START.power.menu.set(0);
        return;
    }
    if START.folders.open.get() >= 0 {
        START.folders.open.set(-1);
    }
    run_mode_typed();
    st_query_edit(|q| crate::text_edit::typed("start", q, ch, START_MAXQ as usize));
}

/// The text in the search box.
pub(super) fn st_query_text() -> String {
    let q = START.found.query.borrow();
    let n = (ST_Q_LEN.get().max(0) as usize).min(q.len());
    String::from_utf16_lossy(&q[..n])
}

fn st_query_edit(edit: impl FnOnce(&mut String) -> bool) -> bool {
    let old = st_query_text();
    let mut t = old.clone();
    let used = edit(&mut t);
    if t != old {
        let units: Vec<u16> = t.encode_utf16().take(START_MAXQ as usize).collect();
        let mut q = START.found.query.borrow_mut();
        q.fill(0);
        q[..units.len()].copy_from_slice(&units);
        ST_Q_LEN.set(units.len() as i32);
        START.found.selected.set(0);
    }
    used
}

pub fn start_key(vk: i32) -> bool {
    let is = |k: VIRTUAL_KEY| vk == k.0 as i32;

    if is(VK_ESCAPE) && START.power.menu.get() != 0 {
        START.power.menu.set(0);
        return true;
    }
    if is(VK_ESCAPE) && START.folders.open.get() >= 0 {
        START.folders.open.set(-1);
        return true;
    }
    if START.power.menu.get() == 0 {
        let before = ST_Q_LEN.get();
        if st_query_edit(|q| crate::text_edit::key("start", q, vk as u16, START_MAXQ as usize)) {
            if ST_Q_LEN.get() > before {
                run_mode_typed();
            }
            return true;
        }
    }
    if is(VK_ESCAPE) {
        if ST_Q_LEN.get() == 0 {
            if START.all_scroll.get() > 0 {
                all_scroll_to(0);
                return true;
            }
            return false;
        }
        start_reset();
        return true;
    }
    if START.power.menu.get() == 0 && run_mode_key(vk) {
        return true;
    }
    if ST_Q_LEN.get() == 0 && START.power.menu.get() == 0 {
        if is(VK_PRIOR) || is(VK_NEXT) {
            let page = (START.view_height.get() * 0.85) as i32;
            let base = START.scroll.target.get().round() as i32;
            all_scroll_to(base + if is(VK_NEXT) { page } else { -page });
            return true;
        }
        let dir = if is(VK_LEFT) {
            Some(HomeDir::Left)
        } else if is(VK_RIGHT) {
            Some(HomeDir::Right)
        } else if is(VK_UP) {
            Some(HomeDir::Up)
        } else if is(VK_DOWN) {
            Some(HomeDir::Down)
        } else if is(VK_HOME) {
            Some(HomeDir::First)
        } else if is(VK_END) {
            Some(HomeDir::Last)
        } else {
            None
        };
        if let Some(dir) = dir {
            let pins = START.lists.pinned.borrow().len() as i32;
            let recs = (START.lists.recent.borrow().len() as i32).min(HOME_REC_MAX);
            START.home_selected.set(home_nav(START.home_selected.get(), pins, recs, dir));
            return true;
        }
        if is(VK_RETURN) && START.home_selected.get() >= 0 {
            if let Some(ai) = home_app_at(START.home_selected.get()) {
                start_pick(ai);
            }
            return PANEL_OPEN.get() == PN_START;
        }
    }
    if ST_Q_LEN.get() == 0 || START.power.menu.get() != 0 {
        return false;
    }
    start_build_lists();
    if is(VK_DOWN) || is(VK_UP) {
        let n = START.found.count.get() + 1;
        let delta = if is(VK_DOWN) { 1 } else { n - 1 };
        START.found.selected.set((START.found.selected.get() + delta) % n);
        return true;
    }
    if is(VK_RETURN) {
        st_open_hit(START.found.selected.get());
        return PANEL_OPEN.get() == PN_START;
    }
    false
}
