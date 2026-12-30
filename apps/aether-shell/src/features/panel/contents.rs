//! Which content is in the panel. The window asks here instead of knowing each of them.

use crate::shell::prelude::*;

pub(super) fn draw(w: f32, h: f32) {
    match PANEL_OPEN.get() {
        PN_START => start_draw(w, h),
        PN_QS => qs_draw(w, h),
        PN_WIFI => wifi_draw(w, h),
        PN_BATT => batt_draw(w, h),
        PN_CAL => cal_draw(w, h),
        _ => {}
    }
}

pub(super) fn measure(id: i32, cw: &mut i32, ch: &mut i32) {
    *cw = 0;
    *ch = 0;
    match id {
        PN_START => start_measure(cw, ch),
        PN_QS => qs_measure(cw, ch),
        PN_WIFI => wifi_measure(cw, ch),
        PN_BATT => batt_measure(cw, ch),
        PN_CAL => cal_measure(cw, ch),
        _ => {}
    }
}

pub(super) fn activate(id: i32) {
    match PANEL_OPEN.get() {
        PN_START => start_activate(id),
        PN_QS => qs_activate(id),
        PN_WIFI => wifi_activate(id),
        PN_BATT => batt_activate(id),
        PN_CAL => cal_activate(id),
        _ => {}
    }
}
