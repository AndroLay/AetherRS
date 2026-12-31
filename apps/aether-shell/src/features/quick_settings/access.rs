//! The pages for accessibility, sharing with devices nearby, and what is connected.

use aether_shell_rt::drawing::{TF_BS, TF_GLYPH, TF_GLYPH_SM, TF_S, TF_SUB, glyph, text};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::pan_hover;
use super::with;
use super::pages::*;
use super::parts::*;
use aether_shell_core::quick::access::{
    acc_color_filter_on, acc_high_contrast_on, acc_magnifier_on, acc_mono_audio_on, acc_narrator_on, acc_sticky_keys_on,
    acc_toggle_color_filter, acc_toggle_high_contrast, acc_toggle_magnifier, acc_toggle_mono_audio, acc_toggle_narrator,
    acc_toggle_sticky_keys, live_captions_on, toggle_live_captions,
};
use aether_shell_core::quick::bluetooth::bt_devices;
use aether_shell_core::quick::printer_list::list_printers;
use aether_shell_core::quick::switches::{nearby_level, nearby_set_level};

/// Asks Windows for the printers; not while the state is borrowed.
pub fn read_printers() {
    let now = list_printers();
    with(|s| s.printers = now);
}

pub fn draw(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let items: [(i32, u16, &str, bool); 7] = [
        (0, 0xE71E, "Magnifier", acc_magnifier_on()),
        (1, 0xE790, "Color filters", acc_color_filter_on()),
        (2, 0xE793, "High contrast", acc_high_contrast_on()),
        (3, 0xE720, "Narrator", acc_narrator_on()),
        (4, 0xE765, "Sticky keys", acc_sticky_keys_on()),
        (5, 0xE767, "Mono audio", acc_mono_audio_on()),
        (6, 0xE7F0, "Live captions", live_captions_on()),
    ];
    for (idx, ic, label, on) in items {
        let id = SUB_ID_ACC_BASE + idx;
        let r1 = *y + sf(44.0);
        let cy = (*y + r1) * 0.5;
        draw_card(lx, *y, rx, r1, sf(11.0), pal.chip, pal.line);
        glyph(ic, TF_GLYPH.borrow().as_ref(), lx + sf(24.0), cy, sf(11.0), if on { pal.accent_ink } else { pal.glyph }, 1.0);
        text(label, TF_S.borrow().as_ref(), lx + sf(46.0), *y, rx - sf(64.0), r1, pal.text, 1.0);
        draw_toggle(rx - sf(28.0), cy, on, id);
        *y = r1 + sf(6.0);
    }
}

pub fn draw_nearby(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let cur = nearby_level();
    let items = [
        (0u32, "Off", "Disable nearby sharing"),
        (1, "My devices only", "Share with devices signed in with your account"),
        (2, "Everyone nearby", "Share and receive content with anyone nearby"),
    ];
    for (lvl, title, sub) in items {
        let id = SUB_ID_NEARBY_BASE + lvl as i32;
        let r1 = *y + sf(56.0);
        let cy = (*y + r1) * 0.5;
        let active = cur == lvl;
        draw_card(lx, *y, rx, r1, sf(12.0), pal.chip, if active { pal.accent } else { pal.line });
        pan_hover(lx, *y, rx, r1, sf(12.0), id);
        let fmt = if active { TF_BS.borrow() } else { TF_S.borrow() };
        text(title, fmt.as_ref(), lx + sf(14.0), *y + sf(8.0), rx - sf(28.0), *y + sf(28.0), pal.text, 1.0);
        text(sub, TF_SUB.borrow().as_ref(), lx + sf(14.0), *y + sf(28.0), rx - sf(28.0), r1 - sf(6.0), pal.sub, 1.0);
        if active {
            glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), rx - sf(16.0), cy, sf(9.0), pal.accent_ink, 1.0);
        }
        *y = r1 + sf(8.0);
    }
}

pub fn draw_devices(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();

    text("Connected Bluetooth", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);
    let bts: Vec<_> = bt_devices().into_iter().filter(|d| d.connected).collect();
    if bts.is_empty() {
        draw_card(lx, *y, rx, *y + sf(38.0), sf(10.0), pal.chip, pal.line);
        text("No active Bluetooth devices", TF_S.borrow().as_ref(), lx + sf(14.0), *y, rx - sf(14.0), *y + sf(38.0), pal.sub, 1.0);
        *y += sf(46.0);
    } else {
        for d in bts.iter().take(3) {
            let r1 = *y + sf(40.0);
            draw_card(lx, *y, rx, r1, sf(10.0), pal.chip, pal.line);
            glyph(d.glyph, TF_GLYPH.borrow().as_ref(), lx + sf(22.0), (*y + r1) * 0.5, sf(10.5), pal.accent_ink, 1.0);
            text(crate::lang::keep(&d.name), TF_S.borrow().as_ref(), lx + sf(42.0), *y, rx - sf(12.0), r1, pal.text, 1.0);
            *y = r1 + sf(6.0);
        }
        *y += sf(4.0);
    }

    text("Printers", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);
    let printers = with(|s| s.printers.clone());
    if printers.is_empty() {
        draw_card(lx, *y, rx, *y + sf(38.0), sf(10.0), pal.chip, pal.line);
        text("No printers installed", TF_S.borrow().as_ref(), lx + sf(14.0), *y, rx - sf(14.0), *y + sf(38.0), pal.sub, 1.0);
    } else {
        for p in printers.iter().take(5) {
            let r1 = *y + sf(40.0);
            draw_card(lx, *y, rx, r1, sf(10.0), pal.chip, pal.line);
            glyph(0xE749, TF_GLYPH.borrow().as_ref(), lx + sf(22.0), (*y + r1) * 0.5, sf(10.5), pal.glyph, 1.0);
            text(p, TF_S.borrow().as_ref(), lx + sf(42.0), *y, rx - sf(12.0), r1, pal.text, 1.0);
            *y = r1 + sf(6.0);
        }
    }
}

/// A click on something of these pages.
pub fn activate(id: i32) {
    match id - SUB_ID_ACC_BASE {
        0 => acc_toggle_magnifier(),
        1 => acc_toggle_color_filter(),
        2 => acc_toggle_high_contrast(),
        3 => acc_toggle_narrator(),
        4 => acc_toggle_sticky_keys(),
        5 => acc_toggle_mono_audio(),
        6 => drop(toggle_live_captions()),
        _ if (SUB_ID_NEARBY_BASE..SUB_ID_NEARBY_BASE + 3).contains(&id) => nearby_set_level((id - SUB_ID_NEARBY_BASE) as u32),
        _ => {}
    }
}
