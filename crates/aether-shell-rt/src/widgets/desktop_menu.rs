//! The entries of the desktop menu and the taskbar menu that change widgets.

use aether_schema::widget_catalog::{BUILTIN_IDS, BUILTIN_WIDGETS};
use aether_widget_sdk::{LayoutPreset, NO_POS, WidgetBoard};
use crate::prefs::WIDGETS;
use crate::prelude::*;
use crate::settings::save_settings;
use super::act::open_widgets_ini_file;
use super::bar_edit::wg_edit_taskbar;
use super::board::widgets_save;
use super::change::wg_set_enabled;
use super::menu::all_widget_entries;
use super::moving::{wg_is_edit_mode, wg_set_edit_mode, wg_toggle_edit_mode};
use super::shelf::{gallery_repaint, wg_gallery_show};
use super::state::WG;

/// Command ID base for the shared "Desktop widgets" context submenu (used by `desktop/icons.rs` and `wg_menu`).
pub const WG_DESK_CMD_BASE: i32 = 4200;
const WG_DESK_CMD_LAST: i32 = 4299;
const CMD_DESK_TOGGLE_MASTER: i32 = WG_DESK_CMD_BASE;
pub(super) const CMD_DESK_SNAP: i32 = WG_DESK_CMD_BASE + 1;
pub(super) const CMD_DESK_LOCK: i32 = WG_DESK_CMD_BASE + 2;
pub(super) const CMD_DESK_AUTOARRANGE: i32 = WG_DESK_CMD_BASE + 3;
const CMD_DESK_OPEN_INI: i32 = WG_DESK_CMD_BASE + 4;
const CMD_DESK_RESET_ALL: i32 = WG_DESK_CMD_BASE + 5;
pub(super) const CMD_DESK_PRESET_MIN: i32 = WG_DESK_CMD_BASE + 6;
pub(super) const CMD_DESK_PRESET_PROD: i32 = WG_DESK_CMD_BASE + 7;
pub(super) const CMD_DESK_PRESET_POWER: i32 = WG_DESK_CMD_BASE + 8;
const CMD_DESK_ADD: i32 = WG_DESK_CMD_BASE + 9;
/// Arrange the taskbar.
pub const CMD_DESK_BAR: i32 = WG_DESK_CMD_BASE + 10;
const CMD_DESK_WIDGET_FIRST: i32 = WG_DESK_CMD_BASE + 20; // index into `all_widget_entries`

/// Append a "Desktop widgets >" popup submenu into `parent` (used by `desktop/icons.rs` and `wg_menu`).
pub fn wg_append_desktop_menu(parent: HMENU) {
    let Ok(sub) = (unsafe { CreatePopupMenu() }) else { return };
    let chk = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
    let cfg = WG.board.borrow().config;
    let entries = all_widget_entries();
    let editing = wg_is_edit_mode();
    unsafe {
        let edit_lbl = if editing { w!("Done editing") } else { w!("Edit") };
        let _ = crate::lang::AppendMenuW(sub, chk(editing), CMD_DESK_LOCK as usize, edit_lbl);
        let _ = crate::lang::AppendMenuW(sub, chk(WIDGETS.get()), CMD_DESK_TOGGLE_MASTER as usize, w!("Show desktop widgets"));
        let _ = crate::lang::AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());

        let _ = crate::lang::AppendMenuW(sub, MF_STRING, CMD_DESK_ADD as usize, w!("Add widgets..."));
        // Only what is on the desktop now; the gallery has the full list.
        for (i, (_, label, _)) in entries.iter().enumerate().filter(|(_, e)| e.2) {
            let lbl_w = to_wide_z(&label.replace('&', "&&"));
            let _ = crate::lang::AppendMenuW(sub, chk(true), (CMD_DESK_WIDGET_FIRST + i as i32) as usize, pcw(&lbl_w));
        }

        let _ = crate::lang::AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());
        if let Ok(pre) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(pre, MF_STRING, CMD_DESK_PRESET_MIN as usize, w!("Minimal (Clock + System)"));
            let _ = crate::lang::AppendMenuW(pre, MF_STRING, CMD_DESK_PRESET_PROD as usize, w!("Productivity (Clock + Calendar + Agenda + Notes)"));
            let _ = crate::lang::AppendMenuW(pre, MF_STRING, CMD_DESK_PRESET_POWER as usize, w!("Power (System + Clock + Agenda + Launch + Battery)"));
            let _ = crate::lang::AppendMenuW(sub, MF_POPUP, pre.0 as usize, w!("Layout presets"));
        }
        let _ = crate::lang::AppendMenuW(sub, chk(cfg.snap_to_grid), CMD_DESK_SNAP as usize, w!("Snap to grid (16 px)"));
        let _ = crate::lang::AppendMenuW(sub, MF_STRING, CMD_DESK_AUTOARRANGE as usize, w!("Auto-arrange active widgets"));
        let _ = crate::lang::AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(sub, MF_STRING, CMD_DESK_OPEN_INI as usize, w!("Edit widgets.ini..."));
        let _ = crate::lang::AppendMenuW(sub, MF_STRING, CMD_DESK_RESET_ALL as usize, w!("Reset all widget layouts"));
        let _ = crate::lang::AppendMenuW(parent, MF_POPUP, sub.0 as usize, w!("Desktop widgets"));
    }
}

/// Handle a command ID selected from the shared "Desktop widgets" submenu. Returns `true` if handled.
pub fn wg_handle_desktop_cmd(cmd: i32) -> bool {
    if !(WG_DESK_CMD_BASE..=WG_DESK_CMD_LAST).contains(&cmd) {
        return false;
    }
    match cmd {
        CMD_DESK_TOGGLE_MASTER => {
            WIDGETS.set(!WIDGETS.get());
            save_settings();
            crate::hooks::relayout();
        }
        CMD_DESK_SNAP => {
            let mut b = WG.board.borrow_mut();
            b.config.snap_to_grid = !b.config.snap_to_grid;
            drop(b);
            widgets_save();
        }
        CMD_DESK_LOCK => {
            wg_toggle_edit_mode();
        }
        CMD_DESK_BAR => wg_edit_taskbar(),
        CMD_DESK_AUTOARRANGE => {
            {
                let mut b = WG.board.borrow_mut();
                for p in &mut b.items {
                    p.x = NO_POS;
                    p.y = NO_POS;
                }
            }
            widgets_save();
            crate::hooks::relayout();
        }
        CMD_DESK_ADD => {
            wg_set_edit_mode(true);
            wg_gallery_show(true);
        }
        CMD_DESK_OPEN_INI => open_widgets_ini_file(),
        CMD_DESK_RESET_ALL => {
            let mut fresh = WidgetBoard::new();
            for def in BUILTIN_WIDGETS {
                fresh.ensure(def.id, def.default_enabled);
            }
            *WG.board.borrow_mut() = fresh;
            widgets_save();
            crate::hooks::relayout();
        }
        CMD_DESK_PRESET_MIN => {
            WIDGETS.set(true);
            WG.board.borrow_mut().apply_preset(LayoutPreset::Minimal, BUILTIN_IDS);
            widgets_save();
            save_settings();
            crate::hooks::relayout();
        }
        CMD_DESK_PRESET_PROD => {
            WIDGETS.set(true);
            WG.board.borrow_mut().apply_preset(LayoutPreset::Productivity, BUILTIN_IDS);
            widgets_save();
            save_settings();
            crate::hooks::relayout();
        }
        CMD_DESK_PRESET_POWER => {
            WIDGETS.set(true);
            WG.board.borrow_mut().apply_preset(LayoutPreset::Power, BUILTIN_IDS);
            widgets_save();
            save_settings();
            crate::hooks::relayout();
        }
        c if c >= CMD_DESK_WIDGET_FIRST => {
            let idx = (c - CMD_DESK_WIDGET_FIRST) as usize;
            if let Some((id, _, on)) = all_widget_entries().get(idx) {
                let _ = wg_set_enabled(id, !on);
            }
        }
        _ => return false,
    }
    // A window may have changed hands without moving, so everything is drawn again.
    crate::hooks::invalidate_pills(false, true);
    gallery_repaint();
    true
}
