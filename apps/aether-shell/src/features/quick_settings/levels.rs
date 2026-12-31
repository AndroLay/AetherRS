//! The two sliders of the first page: volume and brightness, by dragging and with the wheel.

use std::time::Instant;
use aether_shell_rt::bar::PAN;
use aether_shell_rt::prelude::*;
use aether_shell_rt::volume::{EP_VOL, MUTE, VOL};
use aether_shell_rt::win::w12_invalidate;
use crate::features::panel_area;
use crate::features::panel_area::{Ask, pan_down};
use crate::features::panel_area::ids::{PAN_HOV, PAN_ID_BRI_TRACK};
use super::{brightness, pages, with};
use super::layout::sd;
use super::tiles::qs_max_scroll;

/// Master mute: reads the state and flips it.
pub fn toggle_mute() {
    let ep = EP_VOL.borrow().clone();
    let Some(ep) = ep else {
        return;
    };
    let m = unsafe { ep.GetMute() }.map(|b| b.as_bool()).unwrap_or(false);
    let _ = unsafe { ep.SetMute(!m, std::ptr::null()) };
    MUTE.set(!m);
}

/// The brightness in percent; below 0 it is not known.
pub fn brightness_now() -> i32 {
    with(|s| s.bri.value)
}

/// Dragging a slider: `lx` in content coordinates (without the panel's margin); `pan_down` says which slider.
pub fn drag(lx: f32) {
    if pages::drag(lx) {
        return;
    }
    let (l, r) = with(|s| s.track);
    if r <= l {
        return;
    }
    let f = ((lx - l) / (r - l)).clamp(0.0, 1.0);
    if pan_down() == PAN_ID_BRI_TRACK {
        if with(|s| s.bri.value) < 0 {
            return;
        }
        brightness::dragged(true);
        brightness::set((f * 100.0).round() as i32);
    } else {
        let ep = EP_VOL.borrow().clone();
        let Some(ep) = ep else {
            return;
        };
        let _ = unsafe { ep.SetMasterVolumeLevelScalar(f, std::ptr::null()) };
        let v = (f * 100.0).round() as i32;
        VOL.set(v);
        if MUTE.get() && v > 0 {
            let _ = unsafe { ep.SetMute(false, std::ptr::null()) };
            MUTE.set(false);
        }
    }
    w12_invalidate(PAN.get(), None, false);
}

/// The end of a brightness drag: the worker reads the final value after a pause.
pub fn drag_end() {
    if pan_down() == PAN_ID_BRI_TRACK {
        brightness::dragged(false);
    }
    super::save();
}

/// Mouse wheel. Over Volume or Brightness it changes the value by 2% per notch (small touchpad steps are collected),
/// elsewhere it scrolls the tiles. `ly` = y in content coordinates.
pub fn wheel(delta: i32, ly: i32) {
    let y = ly as f32;
    let (bri, on_vol, on_bri) = with(|s| (s.bri.value, y >= s.vol_row.0 && y < s.vol_row.1, y >= s.bri_row.0 && y < s.bri_row.1));
    let on_bri = bri >= 0 && on_bri;
    if on_vol || on_bri {
        let unit = WHEEL_DELTA as i32 / 2;
        let d = with(|s| s.steps(delta, unit));
        if d == 0 {
            return;
        }
        if on_bri {
            brightness::set(bri + d);
            super::save_soon();
            return;
        }
        let Some(ep) = EP_VOL.borrow().clone() else {
            return;
        };
        let v = (VOL.get() + d).clamp(0, 100);
        let _ = unsafe { ep.SetMasterVolumeLevelScalar(v as f32 / 100.0, std::ptr::null()) };
        VOL.set(v);
        if MUTE.get() && v > 0 {
            let _ = unsafe { ep.SetMute(false, std::ptr::null()) };
            MUTE.set(false);
        }
        return;
    }
    // One notch = 56 dip; delta * 56 / WHEEL_DELTA, rounded to the nearest.
    let steps = (delta as f64 * sd(56) as f64 / WHEEL_DELTA as f64).round() as i32;
    let most = qs_max_scroll();
    with(|s| s.tiles.go(s.tiles.to - steps, most, Instant::now()));
    panel_area::ask(Ask::Animate);
    PAN_HOV.set(-1); // the old click boxes don't fit the new scroll position
}
