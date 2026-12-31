//! The right-click menu of a widget.

use aether_schema::widget_catalog::BUILTIN_WIDGETS;
use aether_widget_sdk::{WidgetCorners, WidgetStyle, WidgetSurface};
use crate::prelude::*;
use crate::theme::LIGHT;
use crate::win::{sync_popup_menu_theme, w12_invalidate};
use super::backdrop::ACCENT_PRESETS;
use super::board::{wg_id_for_pill, wg_slot_idx, widgets_save};
use super::change::wg_set_enabled;
use super::desktop_menu::{CMD_DESK_LOCK, wg_append_desktop_menu, wg_handle_desktop_cmd};
use super::history::{wg_kind, wg_remember};
use super::moving::{wg_is_locked, wg_step};
use super::designs::{design_size, designs_of};
use super::place::{card_size, sizes_of, wg_set_design, wg_set_size};
use super::refresh::second_timer;
use super::state::WG;

/// List all available widgets `(id, display_name, enabled)` — built-in first, then external SDK widgets.
pub(super) fn all_widget_entries() -> Vec<(String, String, bool)> {
    let board = WG.board.borrow();
    let mut out = Vec::new();
    for def in BUILTIN_WIDGETS {
        let on = board.get(def.id).map_or(def.default_enabled, |p| p.enabled);
        out.push((def.id.to_string(), def.label.to_string(), on));
    }
    for sp in WG.external.borrow().iter() {
        let on = board.get(&sp.id).map_or(true, |p| p.enabled);
        out.push((sp.id.clone(), format!("{} (SDK)", sp.title), on));
    }
    out
}

/// Per-widget right-click customization menu (surface, opacity, corners, accent, border, size, position, board).
pub fn wg_menu(h: HWND, pi: i32, pt: POINT) {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let Some(id) = wg_id_for_pill(pi) else { return };
    let (sc, has_pos, st) = {
        let b = WG.board.borrow();
        let pl = b.get(&id);
        (
            pl.map_or(1.0, |p| p.scale),
            pl.map_or(false, |p| p.is_placed()),
            pl.map_or_else(WidgetStyle::default, |p| p.style),
        )
    };
    let locked = wg_is_locked();
    let gr = |gray: bool| if gray { MF_GRAYED } else { MF_ENABLED };
    let chk = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };

    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    unsafe {
        let edit_lbl = if !locked { w!("Done editing") } else { w!("Edit") };
        let _ = crate::lang::AppendMenuW(m, chk(!locked), CMD_DESK_LOCK as usize, edit_lbl);
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let designs = designs_of(&id);
        if !designs.is_empty() {
            if let Ok(ds_m) = CreatePopupMenu() {
                for (i, name) in designs.iter().enumerate() {
                    let _ = crate::lang::AppendMenuW(ds_m, chk(st.design as usize == i), 64 + i, pcw(&to_wide_z(name)));
                }
                if wg_kind(&id) == "clock" && st.design == 1 {
                    let _ = crate::lang::AppendMenuW(ds_m, MF_SEPARATOR, 0, PCWSTR::null());
                    let _ = crate::lang::AppendMenuW(ds_m, chk(st.weather), 76, w!("Show the weather"));
                }
                if wg_kind(&id) == "mini" && st.design == 1 {
                    let _ = crate::lang::AppendMenuW(ds_m, MF_SEPARATOR, 0, PCWSTR::null());
                    let _ = crate::lang::AppendMenuW(ds_m, chk(st.hide_idle), 77, w!("Hide without music"));
                }
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, ds_m.0 as usize, w!("Design"));
            }
        }
        // Card size, for widgets that have more than one
        let sizes = sizes_of(wg_kind(&id));
        if !sizes.is_empty() && design_size(&id, st.design).is_none() {
            if let Ok(sz_m) = CreatePopupMenu() {
                let now = WG.board.borrow().get(&id).map_or(0, |p| p.size);
                let own = BUILTIN_WIDGETS.iter().find(|d| d.id == wg_kind(&id)).map(|d| d.size.base_dips()).unwrap_or_default();
                let fits = |n: u8| now == n || (now == 0 && card_size(&id, n) == Some((own.0 as f32, own.1 as f32)));
                for (n, name) in [(1u8, w!("Small")), (2, w!("Medium")), (3, w!("Large"))] {
                    if sizes.contains(&n) {
                        let _ = crate::lang::AppendMenuW(sz_m, chk(fits(n)), 60 + n as usize, name);
                    }
                }
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, sz_m.0 as usize, w!("Size"));
            }
        }
        // Visual Style submenu
        if let Ok(sf_m) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Glass), 10, w!("Glass (Mica)"));
            let _ = crate::lang::AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Tinted), 11, w!("Accent Tinted"));
            let _ = crate::lang::AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Solid), 12, w!("Solid Card"));
            let _ = crate::lang::AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Transparent), 13, w!("Transparent"));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, sf_m.0 as usize, w!("Surface style"));
        }
        // Opacity submenu
        if let Ok(op_m) = CreatePopupMenu() {
            let op = st.clamped_opacity();
            let _ = crate::lang::AppendMenuW(op_m, chk(op >= 95), 20, w!("100% (Full)"));
            let _ = crate::lang::AppendMenuW(op_m, chk((80..95).contains(&op)), 21, w!("85% (Balanced)"));
            let _ = crate::lang::AppendMenuW(op_m, chk((65..80).contains(&op)), 22, w!("70% (Translucent)"));
            let _ = crate::lang::AppendMenuW(op_m, chk(op < 65), 23, w!("55% (Subtle)"));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, op_m.0 as usize, w!("Opacity"));
        }
        // Corners submenu
        if let Ok(co_m) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(co_m, chk(st.corners == WidgetCorners::Sharp), 30, w!("Sharp (8 px)"));
            let _ = crate::lang::AppendMenuW(co_m, chk(st.corners == WidgetCorners::Rounded), 31, w!("Rounded (18 px)"));
            let _ = crate::lang::AppendMenuW(co_m, chk(st.corners == WidgetCorners::Soft), 32, w!("Soft (26 px)"));
            let _ = crate::lang::AppendMenuW(co_m, chk(st.corners == WidgetCorners::Medium), 33, w!("Medium (14 px)"));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, co_m.0 as usize, w!("Corners"));
        }
        // Accent color submenu (presets + custom Windows color picker)
        if let Ok(ac_m) = CreatePopupMenu() {
            for (i, (name, rgb)) in ACCENT_PRESETS.iter().enumerate() {
                let nw = to_wide_z(name);
                let _ = crate::lang::AppendMenuW(ac_m, chk(st.accent_rgb == *rgb), 40 + i, pcw(&nw));
            }
            let _ = crate::lang::AppendMenuW(ac_m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(ac_m, MF_STRING, 49, w!("Choose custom color..."));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, ac_m.0 as usize, w!("Accent color"));
        }
        // Background / Text / Border / Font / Shadow submenu
        if let Ok(cl_m) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(cl_m, chk(st.bg_rgb.is_none()), 70, w!("Auto background"));
            let _ = crate::lang::AppendMenuW(cl_m, MF_STRING, 71, w!("Choose background color..."));
            let _ = crate::lang::AppendMenuW(cl_m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(cl_m, chk(st.text_rgb.is_none()), 72, w!("Auto text color"));
            let _ = crate::lang::AppendMenuW(cl_m, MF_STRING, 73, w!("Choose text color..."));
            let _ = crate::lang::AppendMenuW(cl_m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(cl_m, chk(st.border_rgb.is_none()), 74, w!("Auto border color"));
            let _ = crate::lang::AppendMenuW(cl_m, MF_STRING, 75, w!("Choose border color..."));
            let _ = crate::lang::AppendMenuW(cl_m, MF_SEPARATOR, 0, PCWSTR::null());
            let fs = st.font_scale.clamp(80, 130);
            let _ = crate::lang::AppendMenuW(cl_m, chk(fs <= 90), 80, w!("Font size: Compact (85%)"));
            let _ = crate::lang::AppendMenuW(cl_m, chk((91..=108).contains(&fs)), 81, w!("Font size: Normal (100%)"));
            let _ = crate::lang::AppendMenuW(cl_m, chk((109..=120).contains(&fs)), 82, w!("Font size: Large (115%)"));
            let _ = crate::lang::AppendMenuW(cl_m, chk(fs > 120), 83, w!("Font size: Extra large (125%)"));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, cl_m.0 as usize, w!("Colors & typography"));
        }
        // Widget-specific configuration submenu (only shown for widgets that have dedicated options)
        if wg_kind(&id) == "flipclock" {
            if let Ok(fc_m) = CreatePopupMenu() {
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_24h), 90, w!("24-hour format"));
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_seconds), 91, w!("Show seconds"));
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_date), 92, w!("Show date"));
                let _ = crate::lang::AppendMenuW(fc_m, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_style == 0), 93, w!("Style: Classic Dark"));
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_style == 1), 94, w!("Style: Light Card"));
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_style == 2), 95, w!("Style: Accent Split"));
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, fc_m.0 as usize, w!("Configure Flip Clock"));
            }
        }
        let _ = crate::lang::AppendMenuW(m, chk(st.border), 50, w!("Show border"));
        let _ = crate::lang::AppendMenuW(m, chk(st.shadow), 51, w!("Show shadow"));
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(m, MF_STRING | gr(locked || sc >= 1.8), 1, w!("Bigger\tCtrl+Wheel Up"));
        let _ = crate::lang::AppendMenuW(m, MF_STRING | gr(locked || sc <= 0.7), 2, w!("Smaller\tCtrl+Wheel Down"));
        let _ = crate::lang::AppendMenuW(m, MF_STRING | gr(locked || (sc - 1.0).abs() < 0.01), 3, w!("Normal size (100%)"));
        let _ = crate::lang::AppendMenuW(m, MF_STRING | gr(locked || !has_pos), 4, w!("Reset position"));
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 6, w!("Hide this widget"));
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        wg_append_desktop_menu(m);
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 5, w!("AetherRS menu"));
    }

    let cmd = crate::hooks::track_menu(m, h, pt, true);
    let _ = unsafe { DestroyMenu(m) };

    if wg_handle_desktop_cmd(cmd) {
        return;
    }

    let mut style_changed = false;
    if cmd != 0 {
        wg_remember();
    }
    match cmd {
        1 => wg_step(pi, 0.1),
        2 => wg_step(pi, -0.1),
        3 => wg_step(pi, 1.0 - sc),
        4 => {
            if let Some(pl) = WG.board.borrow_mut().get_mut(&id) {
                pl.unplace();
            }
            widgets_save();
            crate::hooks::relayout();
        }
        5 => crate::hooks::main_menu(h, pt, true),
        6 => {
            let _ = wg_set_enabled(&id, false);
        }
        10..=13 => {
            let sf = match cmd {
                11 => WidgetSurface::Tinted,
                12 => WidgetSurface::Solid,
                13 => WidgetSurface::Transparent,
                _ => WidgetSurface::Glass,
            };
            WG.board.borrow_mut().ensure(&id, true).style.surface = sf;
            style_changed = true;
        }
        20..=23 => {
            let op = match cmd {
                21 => 85,
                22 => 70,
                23 => 55,
                _ => 100,
            };
            WG.board.borrow_mut().ensure(&id, true).style.opacity = op;
            style_changed = true;
        }
        30..=33 => {
            let co = match cmd {
                30 => WidgetCorners::Sharp,
                32 => WidgetCorners::Soft,
                33 => WidgetCorners::Medium,
                _ => WidgetCorners::Rounded,
            };
            WG.board.borrow_mut().ensure(&id, true).style.corners = co;
            style_changed = true;
        }
        40..=48 => {
            if let Some((_, rgb)) = ACCENT_PRESETS.get((cmd - 40) as usize) {
                WG.board.borrow_mut().ensure(&id, true).style.accent_rgb = *rgb;
                style_changed = true;
            }
        }
        49 => {
            if let Some(rgb) = aether_core::dialogs::pick_color(h, st.accent_rgb.unwrap_or(0x3B82F6), None) {
                WG.board.borrow_mut().ensure(&id, true).style.accent_rgb = Some(rgb & 0x00FF_FFFF);
                style_changed = true;
            }
        }
        70 => {
            WG.board.borrow_mut().ensure(&id, true).style.bg_rgb = None;
            style_changed = true;
        }
        71 => {
            if let Some(rgb) = aether_core::dialogs::pick_color(h, st.bg_rgb.unwrap_or(0x181A20), None) {
                WG.board.borrow_mut().ensure(&id, true).style.bg_rgb = Some(rgb & 0x00FF_FFFF);
                style_changed = true;
            }
        }
        72 => {
            WG.board.borrow_mut().ensure(&id, true).style.text_rgb = None;
            style_changed = true;
        }
        73 => {
            if let Some(rgb) = aether_core::dialogs::pick_color(h, st.text_rgb.unwrap_or(0xFFFFFF), None) {
                WG.board.borrow_mut().ensure(&id, true).style.text_rgb = Some(rgb & 0x00FF_FFFF);
                style_changed = true;
            }
        }
        74 => {
            WG.board.borrow_mut().ensure(&id, true).style.border_rgb = None;
            style_changed = true;
        }
        75 => {
            if let Some(rgb) = aether_core::dialogs::pick_color(h, st.border_rgb.unwrap_or(0x3B82F6), None) {
                WG.board.borrow_mut().ensure(&id, true).style.border_rgb = Some(rgb & 0x00FF_FFFF);
                style_changed = true;
            }
        }
        80..=83 => {
            let fs = [85u8, 100, 115, 125][(cmd - 80) as usize];
            WG.board.borrow_mut().ensure(&id, true).style.font_scale = fs;
            style_changed = true;
        }
        90 => {
            let mut b = WG.board.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.flip_24h = !p.style.flip_24h;
            style_changed = true;
        }
        91 => {
            let mut b = WG.board.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.flip_seconds = !p.style.flip_seconds;
            drop(b);
            second_timer();
            style_changed = true;
        }
        92 => {
            let mut b = WG.board.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.flip_date = !p.style.flip_date;
            style_changed = true;
        }
        93..=95 => {
            WG.board.borrow_mut().ensure(&id, true).style.flip_style = (cmd - 93) as u8;
            style_changed = true;
        }
        61..=63 => wg_set_size(&id, (cmd - 60) as u8),
        64..=69 => wg_set_design(&id, (cmd - 64) as u8),
        77 => {
            WG.board.borrow_mut().ensure(&id, true).style.hide_idle = !st.hide_idle;
            style_changed = true;
        }
        76 => {
            WG.board.borrow_mut().ensure(&id, true).style.weather = !st.weather;
            style_changed = true;
        }
        50 => {
            let mut b = WG.board.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.border = !p.style.border;
            style_changed = true;
        }
        51 => {
            let mut b = WG.board.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.shadow = !p.style.shadow;
            style_changed = true;
        }
        _ => {}
    }
    if style_changed {
        widgets_save();
        w12_invalidate(h, None, false);
    }
}
