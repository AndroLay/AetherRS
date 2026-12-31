//! The widgets on the desktop and the taskbar, and arranging them. See `README.md`.
#![deny(dead_code, unused_imports, unused_variables)]

mod act;
mod backdrop;
mod bar;
mod bar_desks;
mod bar_edit;
mod bar_shelf;
mod board;
mod busy;
mod calls;
mod change;
mod cover;
mod designs;
mod desktop_menu;
mod draw;
mod face_big;
mod face_calendar;
mod face_clock;
mod face_command;
mod face_controls;
mod face_cores;
mod face_duties;
mod face_files;
mod face_lines;
mod face_meters;
mod face_notes;
mod face_online;
mod face_pc;
mod face_player;
mod face_poster;
mod feeds;
mod files;
mod guides;
mod history;
mod ink;
mod kit;
mod menu;
mod moving;
mod nodes;
mod online;
mod place;
#[cfg(debug_assertions)]
mod preview;
mod programs;
mod refresh;
mod samples;
mod shelf;
mod shelf_layout;
mod spoken;
mod stage;
mod state;
mod studio_actions;
mod studio_keys;
mod studio_layout;
mod studio_library;
mod studio_paint;
mod studio_props;
mod studio_shots;
mod texts;

pub use aether_schema::widget_catalog::{BuiltinWidgetDef, Cat, BUILTIN_IDS, BUILTIN_WIDGETS};
pub use act::widget_click;
pub use backdrop::widget_draw_backdrop;
pub use bar::{
    bar_app_tick, bar_app_w, bar_live, bar_live_part, bar_widget_click, bar_widget_draw,
    bar_widget_draw_standing, bar_widget_tip,
};
pub use bar_desks::{DeskHit, bar_desks_hit, bar_desks_len, bar_desks_now, bar_desks_wheel};
pub use bar_edit::{bar_edit_down, bar_edit_menu, bar_edit_overlay, bar_edit_tip, wg_edit_taskbar};
pub use board::{wg_slot_idx, wg_style, widgets_load, widgets_on_settings_reload};
pub use change::wg_tool_rects;
pub use desktop_menu::{CMD_DESK_BAR, WG_DESK_CMD_BASE, wg_append_desktop_menu, wg_handle_desktop_cmd};
pub use draw::widget_draw;
pub use menu::wg_menu;
pub use moving::{wg_down, wg_drag, wg_in_grip, wg_is_edit_mode, wg_step, wg_toggle_edit_mode, wg_up};
pub use cover::widgets_cover;
pub(crate) use place::widgets_want;
pub use place::{widgets_area_changed, widgets_place, widgets_visibility};
#[cfg(debug_assertions)]
pub use preview::{widgets_preview, widgets_selftest};
pub use programs::{widgets_drop_switched_off, widgets_handle_ipc};
pub(crate) use refresh::widgets_on_media;
pub use refresh::{
    WIDGET_CALLS, widgets_on_calsync, widgets_on_clock_tick, widgets_on_radio, widgets_on_sample,
    widgets_on_second, widgets_on_status_tick, widgets_on_volume,
};
pub use ink::on_accent;
pub use spoken::widget_tell;
pub use stage::{edit_capture, edit_cursor, stage_on, stage_watch};
pub use studio_layout::{studio_compute_layout, studio_stage_pose};
