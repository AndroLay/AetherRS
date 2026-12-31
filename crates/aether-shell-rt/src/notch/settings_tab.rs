//! The page behind the gear: how the notch behaves. How it looks is behind the pencil (`edit`).

use aether_schema::notch_look as look;
use crate::drawing::{TF_GLYPH_SM, TF_S, TF_SS, TF_XS, fill_rr, glyph, text};
use crate::prelude::*;
use crate::theme::PALETTE;
use crate::win::sf;
use super::choices::{is_on, nt_choice, nt_flag};
use super::ids::{NI_EDIT, NI_SET_NOTIF, NI_ST_CHIME, NI_ST_SEC, NI_ST_SOUNDS};
use super::open::nt_close;
use super::parts::{nt_button, nt_card, nt_hit, nt_hover, nt_inval, nt_set_row};
use super::state::NOTCH;

/// The page behind the gear.
pub(super) struct SettingsState {
    pub(super) section: Cell<i32>,
    /// Which switches are on, one bit each, in the order of `choices`.
    pub(super) flags: Cell<u16>,
    /// 0 to 2, how much higher the small shapes are.
    pub(super) thick: Cell<i32>,
}

impl SettingsState {
    pub(super) const fn new() -> Self {
        Self { section: Cell::new(0), flags: Cell::new(0), thick: Cell::new(0) }
    }
}

pub(super) fn nt_settings_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    // section navigation (left)
    const SL: [&str; 4] = ["Behavior", "Media", "Notifications", "Full screen"];
    const SG: [u16; 4] = [0xE713, 0xE8D6, 0xEA8F, 0xE740];
    let sec = NOTCH.settings.section.get().clamp(0, 3);
    let nl = l + sf(8.0);
    let nr = l + sf(148.0);
    let ih = sf(36.0);
    let mut y = t + sf(8.0);
    for i in 0..4usize {
        let on = sec == i as i32;
        let id = NI_ST_SEC + i as i32;
        if on {
            super::spoken::chosen(id);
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
            let f = &look::ALWAYS;
            nt_set_row(cl, y, tr, rh, f.name, "Off: it hides until something happens");
            nt_flag(sw_r, y + rh * 0.5, f, true);
            y += rh;
            row_sep(y);
            let segl = cr - sf(228.0);
            nt_set_row(cl, y, segl - sf(10.0), rh, look::HOLD.name, "Rest the pointer there");
            let hold = crate::prefs::NOTCH_HOLD.get() as i32;
            nt_choice(segl, y + rh * 0.5 - sf(14.0), cr, y + rh * 0.5 + sf(14.0), &look::HOLD, hold);
            y += rh;
            row_sep(y);
            let f = &look::HUD;
            nt_set_row(cl, y, tr, rh, f.name, "Show it for a moment when they change");
            nt_flag(sw_r, y + rh * 0.5, f, true);
        }
        1 => {
            for (f, about) in [
                (&look::LIVE, "Off: music only appears when you open the notch"),
                (&look::BRIEF, "Show media when the track changes, then hide it"),
                (&look::LYRICS, "Get lyrics from LRCLIB while music plays"),
            ] {
                if f.key != look::LIVE.key {
                    row_sep(y);
                }
                nt_set_row(cl, y, tr, rh, f.name, about);
                nt_flag(sw_r, y + rh * 0.5, f, true);
                y += rh;
            }
        }
        2 => {
            let rh = sf(43.0);
            let button = |y: f32, r: f32, name: &str, id: i32| {
                let w = crate::drawing::measure_text(name, TF_XS.borrow().as_ref()) + sf(22.0);
                nt_button(r - w, y + rh * 0.5 - sf(13.0), r, y + rh * 0.5 + sf(13.0), name, id, false);
                r - w - sf(8.0)
            };
            let f = &look::ALERTS;
            nt_set_row(cl, y, tr, rh, f.name, "What apps tell you appears for a moment");
            nt_flag(sw_r, y + rh * 0.5, f, true);
            y += rh;
            row_sep(y);
            nt_set_row(cl, y, tr, rh, look::ONLY.name, "Alarms and calls still use banners");
            nt_flag(sw_r, y + rh * 0.5, &look::ONLY, is_on(&look::ALERTS));
            y += rh;
            row_sep(y);
            let mut left = button(y, tr, "More", NI_ST_SOUNDS);
            if is_on(&look::SOUND) {
                left = button(y, left, "Try it", NI_ST_CHIME);
            }
            nt_set_row(cl, y, left, rh, look::SOUND.name, "");
            nt_flag(sw_r, y + rh * 0.5, &look::SOUND, true);
            y += rh;
            row_sep(y);
            let left = button(y, cr, "Open Settings", NI_SET_NOTIF);
            nt_set_row(cl, y, left, rh, "Per-app notifications", "Manage in Windows Settings");
        }
        _ => {
            let segl = cr - sf(276.0);
            let tr = segl - sf(10.0);
            let fs_now = crate::session::FS_KIND.get();
            let dv = if fs_now == 1 { "Browsers, YouTube, players \u{00B7} active" } else { "Browsers, YouTube, players" };
            let dg = if fs_now == 2 { "Games and other apps \u{00B7} active" } else { "Games and other apps" };
            for (p, name, about, now) in [
                (&look::VIDEO, "Full-screen video", dv, &crate::prefs::NOTCH_FS_VIDEO),
                (&look::GAME, "Full-screen games", dg, &crate::prefs::NOTCH_FS_GAME),
            ] {
                nt_set_row(cl, y, tr, rh, name, about);
                nt_choice(segl, y + rh * 0.5 - sf(14.0), cr, y + rh * 0.5 + sf(14.0), p, now.get() as i32);
                y += rh;
                row_sep(y);
            }
            let note = "With media, songs show for a moment too and the top edge opens the notch.";
            text(note, TF_XS.borrow().as_ref(), cl, y + sf(6.0), cr, b - sf(6.0), p.sub, 1.0);
        }
    }
}

/// A click on this page. False: it was something else.
pub(super) fn act(id: i32) -> bool {
    match id {
        _ if (NI_ST_SEC..NI_ST_SEC + 4).contains(&id) => {
            NOTCH.settings.section.set(id - NI_ST_SEC);
            nt_inval();
        }
        NI_ST_CHIME => super::messages::chime("calendar", "", true),
        NI_ST_SOUNDS => {
            nt_close(false);
            crate::hooks::open_aether_settings(Some("--page=notch"));
        }
        NI_SET_NOTIF => {
            nt_close(false);
            crate::hooks::shell_open("ms-settings:notifications");
        }
        _ => return false,
    }
    true
}
