//! Which content is in the panel. The window asks here instead of knowing each of them.
//! After everything that the person did, `serve` does what the content asked for.

use aether_shell_rt::bar::{PANEL_OPEN, PN_BATT, PN_CAL, PN_QS, PN_START, PN_WIFI};
use aether_shell_rt::ids::{T_NL, T_NL_ICON};
use aether_shell_rt::prelude::{LPARAM, WPARAM};
use aether_shell_rt::session::FULLSCREEN_START_PEEK;
use aether_shell_rt::win::kill_timer;
use crate::features::{calendar, power, wifi};
use crate::features::quick_settings::{self, pages};
use crate::features::start::{start_activate, start_draw, start_measure, start_reset, start_wheel};
use super::serve;

pub(super) fn draw(w: f32, h: f32) {
    match PANEL_OPEN.get() {
        PN_START => start_draw(w, h),
        PN_QS => quick_settings::draw(w, h),
        PN_WIFI => wifi::draw(w, h),
        PN_BATT => power::draw(w, h),
        PN_CAL => calendar::draw(w, h),
        _ => {}
    }
}

/// The panel opens with this content.
pub(super) fn opened(id: i32) {
    if id == PN_QS {
        quick_settings::opened();
    }
}

pub(super) fn measure(id: i32, cw: &mut i32, ch: &mut i32) {
    *cw = 0;
    *ch = 0;
    match id {
        PN_START => start_measure(cw, ch),
        PN_QS => quick_settings::measure(cw, ch),
        PN_WIFI => wifi::measure(cw, ch),
        PN_BATT => power::measure(cw, ch),
        PN_CAL => calendar::measure(cw, ch),
        _ => {}
    }
}

pub(super) fn activate(id: i32) {
    match PANEL_OPEN.get() {
        PN_START => start_activate(id),
        PN_QS => quick_settings::activate(id),
        PN_WIFI => wifi::activate(id),
        PN_BATT => power::activate(id),
        PN_CAL => calendar::activate(id),
        _ => {}
    }
    serve();
}

/// The content lets go of everything it holds: the panel closes, or another content takes its place.
pub(super) fn leave(id: i32) {
    match id {
        PN_START => {
            FULLSCREEN_START_PEEK.set(false);
            kill_timer(T_NL);
            kill_timer(T_NL_ICON);
            crate::features::nectarlink::close();
            start_reset();
        }
        PN_QS => {
            quick_settings::leave();
        }
        PN_CAL => calendar::reset(),
        _ => {}
    }
}

/// The brightness of the screen has been read.
pub(super) fn brightness(wp: WPARAM, lp: LPARAM) {
    quick_settings::brightness_arrived(wp, lp);
    serve();
}

/// A tile of Quick Settings was held down.
pub(super) fn hold(id: i32) {
    quick_settings::hold(id);
    serve();
}

/// A key for a page of Quick Settings. `false`: the page has no use for it.
pub(super) fn page_key(key: u16) -> bool {
    let used = PANEL_OPEN.get() == PN_QS && pages::on_key(key);
    serve();
    used
}

pub(super) fn page_char(c: u16) -> bool {
    let used = PANEL_OPEN.get() == PN_QS && pages::on_char(c);
    serve();
    used
}

/// The wheel, with the pointer `y` below the top of the content. `true`: draw again.
pub(super) fn wheel(delta: i32, y: i32) -> bool {
    match PANEL_OPEN.get() {
        PN_QS => {
            if !pages::on_wheel(delta) {
                // above a slider: change its value; otherwise scroll the tiles
                quick_settings::wheel(delta, y);
            }
        }
        // scroll the list of networks
        PN_WIFI => wifi::wheel(delta),
        PN_START => {
            start_wheel(delta);
            return false; // it asks for its picture itself
        }
        PN_CAL => calendar::wheel(delta),
        _ => return false,
    }
    serve();
    true
}
