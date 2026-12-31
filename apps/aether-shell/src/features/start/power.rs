//! The power menu of Start: a list, and a question before what closes programs. What there is to choose, and what it
//! does, is in `features/power/ways.rs`.

use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
use aether_shell_rt::drawing::{TF_B, TF_GLYPH_MD, TF_SSC, TF_SUB, fill_rr, glyph, stroke_rr, text};
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::mica::surface;
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::{pan_hit, pan_hover};
use crate::features::panel_area::ids::{
    PAN_ID_START_DISMISS, PAN_ID_START_NO, PAN_ID_START_PMENU, PAN_ID_START_WAY, PAN_ID_START_WINDOWS, PAN_ID_START_YES,
};
use crate::features::power::ways::{self, Can, Way};
use super::state::START;

const CLOSED: i32 = 0;
const LIST: i32 = 1;
/// + the way that is asked about.
const ASK: i32 = 2;

/// The power menu.
pub(super) struct PowerState {
    /// 0 closed, 1 the list, then the question before a way.
    pub(super) menu: Cell<i32>,
    can: Cell<Can>,
}

impl PowerState {
    pub(super) const fn new() -> Self {
        Self { menu: Cell::new(CLOSED), can: Cell::new(Can { update: false, hibernate: false, others: false, firmware: false }) }
    }
}

pub(super) fn start_power_open() {
    START.power.can.set(Can::now());
    START.power.menu.set(LIST);
}

/// A click while the menu is open.
pub(super) fn start_power_click(id: i32) {
    let menu = &START.power.menu;
    if let Some(way) = Way::of(id - PAN_ID_START_WAY) {
        // SAFETY: only reads a key.
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let way = if way == Way::Restart && shift { Way::Recovery } else { way };
        if way.question().is_some() {
            menu.set(ASK + way as i32);
        } else {
            go(way);
        }
    } else if id == PAN_ID_START_WINDOWS {
        menu.set(CLOSED);
        panel_close();
        aether_shell_core::takeover::to_windows::ask();
    } else if id == PAN_ID_START_YES {
        if let Some(way) = Way::of(menu.get() - ASK) {
            go(way);
        }
    } else if id != PAN_ID_START_PMENU {
        menu.set(CLOSED);
    }
}

fn go(way: Way) {
    panel_close();
    ways::go(way);
}

pub(super) fn start_power_menu(w: f32, h: f32, m: f32, foot_t: f32) {
    pan_hit(0.0, 0.0, w, h, PAN_ID_START_DISMISS);
    let p = PALETTE.borrow();
    let can = START.power.can.get();
    let asked = Way::of(START.power.menu.get() - ASK).and_then(|w| Some((w, w.question()?)));
    let mut rows: Vec<_> = can.list().into_iter().map(|w| (PAN_ID_START_WAY + w as i32, w.glyph(), w.label())).collect();
    if aether_shell_core::takeover::to_windows::possible() {
        rows.push((PAN_ID_START_WINDOWS, 0xE7F4, "Switch to Windows"));
    }
    let r = w - m;
    let l = r - sf(220.0);
    let b = foot_t - sf(6.0);
    // Below the question before a restart: the other places it can go to.
    let more = if matches!(asked, Some((Way::Restart, _))) { can.elsewhere() } else { Vec::new() };
    let low = more.len() as f32 * sf(34.0) + if more.is_empty() { 0.0 } else { sf(4.0) };
    let t = b - if asked.is_some() { sf(112.0) + low } else { sf(14.0) + rows.len() as f32 * sf(42.0) };
    for i in 0..4 {
        let e = sf((i * 2) as f32);
        fill_rr(l - e, t - e + sf(3.0), r + e, b + e + sf(3.0), sf(14.0) + e, p.shadow, 0.08);
    }
    surface(l, t, r, b, sf(14.0), p.panel);
    stroke_rr(l, t, r, b, sf(14.0), p.sep, 1.0, sf(1.0));
    pan_hit(l, t, r, b, PAN_ID_START_PMENU);
    let Some((_, (title, yes))) = asked else {
        for (i, &(id, gl, lb)) in rows.iter().enumerate() {
            let y0 = t + sf(8.0) + i as f32 * sf(42.0);
            let y1 = y0 + sf(40.0);
            pan_hover(l + sf(6.0), y0, r - sf(6.0), y1, sf(10.0), id);
            glyph(gl, TF_GLYPH_MD.borrow().as_ref(), l + sf(28.0), (y0 + y1) * 0.5, sf(10.0), p.glyph, 1.0);
            text(lb, TF_B.borrow().as_ref(), l + sf(48.0), y0, r - sf(12.0), y1, p.text, 1.0);
        }
        return;
    };
    text(title, TF_B.borrow().as_ref(), l + sf(16.0), t + sf(12.0), r - sf(16.0), t + sf(36.0), p.text, 1.0);
    text("Save your work first.", TF_SUB.borrow().as_ref(), l + sf(16.0), t + sf(36.0), r - sf(16.0), t + sf(56.0), p.sub, 1.0);
    let by0 = b - low - sf(48.0);
    let by1 = b - low - sf(12.0);
    let mid = (l + r) * 0.5;
    fill_rr(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), p.chip, 1.0);
    pan_hover(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), PAN_ID_START_NO);
    text("Cancel", TF_SSC.borrow().as_ref(), l + sf(12.0), by0, mid - sf(4.0), by1, p.text, 1.0);
    fill_rr(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), p.chip_hover, 1.0);
    pan_hover(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), PAN_ID_START_YES);
    text(yes, TF_SSC.borrow().as_ref(), mid + sf(4.0), by0, r - sf(12.0), by1, p.text, 1.0);
    for (i, way) in more.into_iter().enumerate() {
        let y = by1 + sf(4.0) + i as f32 * sf(34.0);
        pan_hover(l + sf(12.0), y, r - sf(12.0), y + sf(32.0), sf(9.0), PAN_ID_START_WAY + way as i32);
        text(way.label(), TF_SUB.borrow().as_ref(), l + sf(22.0), y, r - sf(16.0), y + sf(32.0), p.sub, 1.0);
    }
}
