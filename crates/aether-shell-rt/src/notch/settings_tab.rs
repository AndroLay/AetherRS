//! The page with its own settings.

use crate::drawing::{TF_GLYPH_SM, TF_S, TF_SS, TF_XS, bt_card, fill_rr, glyph, rgba, text};
use crate::prefs::{NOTCH_ALWAYS, NOTCH_HUD, NOTCH_LIVE, NOTCH_LYRICS, NOTCH_MEDIA_TEMP, ini_int, ini_write};
use crate::prelude::*;
use crate::theme::PALETTE;
use crate::win::sf;
use super::ids::{
    NI_EDIT, NI_SET_NOTIF, NI_ST_COL, NI_ST_FSG, NI_ST_FSV, NI_ST_HOLD, NI_ST_HUD, NI_ST_NOTIF, NI_ST_ONLY, NI_ST_OP,
    NI_ST_SEC, NI_ST_STYLE, NI_SYS_ALWAYS, NI_SYS_LYR, NI_SYS_MEDIA, NI_SYS_MEDTEMP,
};
use super::open::nt_close;
use super::parts::{nt_button, nt_card, nt_hit, nt_hover, nt_inval, nt_segment, nt_set_row, nt_switch};
use super::song::nt_live_sync;
use super::state::NOTCH;

/// Rest time on the top edge in ms, in the order of the control; 0 = never.
pub(super) const NOTCH_HOLD_VALS: [u32; 4] = [250, 500, 1000, 0];
pub(super) const NOTCH_OP_VALS: [i32; 5] = [40, 60, 75, 84, 100];

pub(super) const NOTCH_COL_VALS: [(&str, u32); 5] = [
    ("141828", 0x141828),
    ("080A10", 0x080A10),
    ("1E293B", 0x1E293B),
    ("1E1B4B", 0x1E1B4B),
    ("F4F6FC", 0xF4F6FC),
];

/// The page with its own settings.
pub(super) struct SettingsState {
    pub(super) section: Cell<i32>,
    /// Cached notchnotif / notchonly (-1 = not read yet) so rendering does not read settings.ini every frame.
    pub(super) notif: Cell<i32>,
    pub(super) only: Cell<i32>,
}

impl SettingsState {
    pub(super) const fn new() -> Self {
        Self {
            section: Cell::new(0),
            notif: Cell::new(-1),
            only: Cell::new(-1),
        }
    }
}

pub(super) fn nt_ini_flag(c: &Cell<i32>, key: &str) -> bool {
    if c.get() < 0 {
        c.set(if ini_int("shell", key, 1) != 0 { 1 } else { 0 });
    }
    c.get() != 0
}

pub(super) fn nt_ini_toggle(c: &Cell<i32>, key: &str) {
    let on = !nt_ini_flag(c, key);
    c.set(on as i32);
    let _ = ini_write("shell", key, if on { "1" } else { "0" });
    crate::notifications::apply_settings();
}

pub(super) fn nt_settings_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    // section navigation (left)
    const SL: [&str; 4] = ["Appearance", "Media", "Notifications", "Full screen"];
    const SG: [u16; 4] = [0xE790, 0xE8D6, 0xEA8F, 0xE740];
    let sec = NOTCH.settings.section.get().clamp(0, 3);
    let nl = l + sf(8.0);
    let nr = l + sf(148.0);
    let ih = sf(36.0);
    let mut y = t + sf(8.0);
    for i in 0..4usize {
        let on = sec == i as i32;
        let id = NI_ST_SEC + i as i32;
        if on {
            fill_rr(nl, y, nr, y + ih, sf(8.0), p.chip_hover, 1.0);
            // vertical accent indicator on the left, like Windows 11 Settings navigation
            fill_rr(nl, y + sf(10.0), nl + sf(3.0), y + ih - sf(10.0), sf(1.5), p.accent, 1.0);
            nt_hit(nl, y, nr, y + ih, id);
        } else {
            nt_hover(nl, y, nr, y + ih, sf(8.0), id);
        }
        let c = if on { p.text } else { p.sub };
        glyph(SG[i], TF_GLYPH_SM.borrow().as_ref(), nl + sf(20.0), y + ih * 0.5, sf(8.0), c, 1.0);
        let f = if on { TF_SS.borrow() } else { TF_S.borrow() };
        text(SL[i], f.as_ref(), nl + sf(36.0), y, nr - sf(4.0), y + ih, c, 1.0);
        y += ih + sf(4.0);
    }
    // Direct "Edit Notch" action at the bottom of the Settings sidebar (V17)
    let eb_b = b - sf(10.0);
    let eb_t = eb_b - sf(30.0);
    if eb_t > y + sf(4.0) {
        nt_button(nl, eb_t, nr, eb_b, "Edit Notch", NI_EDIT, true);
    }
    fill_rr(nr + sf(8.0), t + sf(12.0), nr + sf(9.0), b - sf(12.0), 0.0, p.line, 1.0);
    // section content (right)
    let cl = nr + sf(22.0);
    let cr = r - sf(16.0);
    text(SL[sec as usize], TF_S.borrow().as_ref(), cl, t + sf(8.0), cr, t + sf(32.0), p.text, 1.0);
    let rh = sf(46.0);
    let mut y = t + sf(36.0);
    let sw_r = cr; // toggle right-aligned
    let tr = cr - sf(56.0);
    let row_sep = |y: f32| fill_rr(cl, y, cr, y + sf(1.0), 0.0, p.line, 1.0);
    match sec {
        0 => {
            let rh0 = sf(34.0);
            nt_set_row(cl, y, tr, rh0, "Always show notch line", "");
            nt_switch(sw_r, y + rh0 * 0.5, NOTCH_ALWAYS.get(), NI_SYS_ALWAYS);
            y += rh0;
            row_sep(y);
            nt_set_row(cl, y, tr, rh0, "Volume, brightness, and battery", "");
            nt_switch(sw_r, y + rh0 * 0.5, NOTCH_HUD.get(), NI_ST_HUD);
            y += rh0;
            row_sep(y);
            const HOLD: [&str; 4] = ["Quick", "Normal", "Slow", "Never"];
            let hold = crate::prefs::NOTCH_HOLD.get();
            let hs = NOTCH_HOLD_VALS.iter().position(|&v| v == hold).unwrap_or(1);
            nt_set_row(cl, y, cl + sf(120.0), rh0, "Open at top edge", "");
            nt_segment(cl + sf(124.0), y + sf(4.0), cr, y + rh0 - sf(4.0), &HOLD, hs, NI_ST_HOLD);
            y += rh0;
            row_sep(y);
            const STYLES: [&str; 5] = ["Default", "Transparent", "Solid", "Accent", "Custom"];
            let st_sel = crate::prefs::NOTCH_STYLE.get().clamp(0, 4) as usize;
            nt_set_row(cl, y, cl + sf(92.0), rh0, "Surface", "");
            nt_segment(cl + sf(96.0), y + sf(4.0), cr, y + rh0 - sf(4.0), &STYLES, st_sel, NI_ST_STYLE);
            y += rh0;
            row_sep(y);
            const OPS: [&str; 5] = ["40%", "60%", "75%", "84%", "100%"];
            let cur_op = crate::prefs::NOTCH_OPACITY.get();
            let op_sel = NOTCH_OP_VALS
                .iter()
                .enumerate()
                .min_by_key(|(_, &v)| (v - cur_op).abs())
                .map(|(i, _)| i)
                .unwrap_or(3);
            nt_set_row(cl, y, cl + sf(92.0), rh0, "Opacity", "");
            nt_segment(cl + sf(96.0), y + sf(4.0), cr, y + rh0 - sf(4.0), &OPS, op_sel, NI_ST_OP);
            if st_sel == 4 {
                y += rh0;
                row_sep(y);
                nt_set_row(cl, y, cl + sf(92.0), rh0, "Color", "");
                let cur_c = crate::prefs::NOTCH_COLOR.get();
                let mut sx = cl + sf(96.0);
                for (i, (_, hex)) in NOTCH_COL_VALS.iter().enumerate() {
                    let sw = sf(22.0);
                    let sy = y + (rh0 - sw) * 0.5;
                    let col = rgba(((hex >> 16) & 0xFF) as i32, ((hex >> 8) & 0xFF) as i32, (hex & 0xFF) as i32, 1.0);
                    fill_rr(sx, sy, sx + sw, sy + sw, sw * 0.5, col, 1.0);
                    let border = if *hex == cur_c { p.accent } else { p.line };
                    bt_card(sx, sy, sx + sw, sy + sw, sw * 0.5, &rgba(0, 0, 0, 0.0), &border, if *hex == cur_c { 2.0 } else { 1.0 });
                    nt_hit(sx - sf(3.0), sy - sf(3.0), sx + sw + sf(3.0), sy + sw + sf(3.0), NI_ST_COL + i as i32);
                    sx += sw + sf(10.0);
                }
            }
        }
        1 => {
            nt_set_row(cl, y, tr, rh, "Show media by itself", "Off: music only appears when you open the notch");
            nt_switch(sw_r, y + rh * 0.5, NOTCH_LIVE.get(), NI_SYS_MEDIA);
            y += rh;
            row_sep(y);
            nt_set_row(cl, y, tr, rh, "Only for a moment", "Show media when the track changes, then hide it");
            nt_switch(sw_r, y + rh * 0.5, NOTCH_MEDIA_TEMP.get(), NI_SYS_MEDTEMP);
            y += rh;
            row_sep(y);
            nt_set_row(cl, y, tr, rh, "Song lyrics", "Synced lyric lines from LRCLIB");
            nt_switch(sw_r, y + rh * 0.5, NOTCH_LYRICS.get(), NI_SYS_LYR);
        }
        2 => {
            let on = nt_ini_flag(&NOTCH.settings.notif, "notchnotif");
            nt_set_row(cl, y, tr, rh, "Notifications through the notch", "App notification cards appear in the island");
            nt_switch(sw_r, y + rh * 0.5, on, NI_ST_NOTIF);
            y += rh;
            row_sep(y);
            let only = on && nt_ini_flag(&NOTCH.settings.only, "notchonly");
            nt_set_row(cl, y, tr, rh, "Hide Windows banners", "Alarms and calls still use banners");
            nt_switch(sw_r, y + rh * 0.5, only, NI_ST_ONLY);
            y += rh;
            row_sep(y);
            nt_set_row(cl, y, cr - sf(150.0), rh, "Per-app notifications", "Manage in Windows Settings");
            nt_button(cr - sf(140.0), y + rh * 0.5 - sf(13.0), cr, y + rh * 0.5 + sf(13.0), "Open Settings", NI_SET_NOTIF, false);
        }
        _ => {
            const OPT: [&str; 3] = ["Hide", "Notifications", "+ Media"];
            let segl = cr - sf(228.0);
            let tr = segl - sf(10.0);
            let fs_now = crate::session::FS_KIND.get();
            let dv = if fs_now == 1 { "Browsers, YouTube, players \u{00B7} active" } else { "Browsers, YouTube, players" };
            nt_set_row(cl, y, tr, rh, "Full-screen video", dv);
            let sv = crate::prefs::NOTCH_FS_VIDEO.get().min(2) as usize;
            nt_segment(segl, y + rh * 0.5 - sf(14.0), cr, y + rh * 0.5 + sf(14.0), &OPT, sv, NI_ST_FSV);
            y += rh;
            row_sep(y);
            let dg = if fs_now == 2 { "Games and other apps \u{00B7} active" } else { "Games and other apps" };
            nt_set_row(cl, y, tr, rh, "Full-screen games", dg);
            let sg = crate::prefs::NOTCH_FS_GAME.get().min(2) as usize;
            nt_segment(segl, y + rh * 0.5 - sf(14.0), cr, y + rh * 0.5 + sf(14.0), &OPT, sg, NI_ST_FSG);
            y += rh;
            let note = "+ Media: also peek songs and open the notch from the top edge.";
            text(note, TF_XS.borrow().as_ref(), cl, y + sf(6.0), cr, b - sf(6.0), p.sub, 1.0);
        }
    }
}

/// A click on a setting. False: it was something else.
pub(super) fn act(id: i32) -> bool {
    if (NI_ST_HOLD..NI_ST_HOLD + 4).contains(&id) {
        let v = NOTCH_HOLD_VALS[(id - NI_ST_HOLD) as usize];
        crate::prefs::NOTCH_HOLD.set(v);
        let _ = ini_write("shell", "notchhold", &v.to_string());
        nt_inval();
        return true;
    }
    if (NI_ST_SEC..NI_ST_SEC + 4).contains(&id) {
        NOTCH.settings.section.set(id - NI_ST_SEC);
        nt_inval();
        return true;
    }
    if id == NI_ST_HUD {
        let on = !NOTCH_HUD.get();
        NOTCH_HUD.set(on);
        let _ = ini_write("shell", "notchhud", if on { "1" } else { "0" });
        nt_live_sync();
        nt_inval();
        return true;
    }
    if id == NI_ST_NOTIF {
        nt_ini_toggle(&NOTCH.settings.notif, "notchnotif");
        nt_inval();
        return true;
    }
    if id == NI_ST_ONLY {
        if nt_ini_flag(&NOTCH.settings.notif, "notchnotif") {
            nt_ini_toggle(&NOTCH.settings.only, "notchonly");
        }
        nt_inval();
        return true;
    }
    if (NI_ST_STYLE..NI_ST_STYLE + 5).contains(&id) {
        let v = id - NI_ST_STYLE;
        crate::prefs::NOTCH_STYLE.set(v);
        let _ = ini_write("shell", "notchstyle", &v.to_string());
        nt_inval();
        return true;
    }
    if (NI_ST_OP..NI_ST_OP + 5).contains(&id) {
        let v = NOTCH_OP_VALS[(id - NI_ST_OP) as usize];
        crate::prefs::NOTCH_OPACITY.set(v);
        let _ = ini_write("shell", "notchopacity", &v.to_string());
        nt_inval();
        return true;
    }
    if (NI_ST_COL..NI_ST_COL + 5).contains(&id) {
        let (hex_s, hex_v) = NOTCH_COL_VALS[(id - NI_ST_COL) as usize];
        crate::prefs::NOTCH_COLOR.set(hex_v);
        let _ = ini_write("shell", "notchcolor", hex_s);
        nt_inval();
        return true;
    }
    if (NI_ST_FSV..NI_ST_FSG + 3).contains(&id) {
        let video = id < NI_ST_FSG;
        let v = (id - if video { NI_ST_FSV } else { NI_ST_FSG }) as u8;
        let (cell, key) = if video {
            (&crate::prefs::NOTCH_FS_VIDEO, "notchfsvideo")
        } else {
            (&crate::prefs::NOTCH_FS_GAME, "notchfsgame")
        };
        cell.set(v);
        let _ = ini_write("shell", key, &v.to_string());
        nt_inval();
        return true;
    }
    if id == NI_SET_NOTIF {
        nt_close(false);
        crate::hooks::shell_open("ms-settings:notifications");
        return true;
    }
    false
}
