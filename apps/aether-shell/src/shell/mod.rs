//! The desktop itself: taskbar, Start, panels, notch, widgets, Alt+Tab. One thread draws all of it (the message loop is in `core_c4b`).
//! Shared standalone-safe surface modules live in `aether_shell_rt` (Layer 1) and are re-exported here.
pub use aether_shell_core::{cal_oauth, qs_link, qs_ops};
pub use aether_shell_rt::{
    away,
    base_prelude, cal_sync, core_c1, defender_watch, hooks, island_host, lyrics,
    media_worker, mica_base, monitors, nightlight, notch, notif_worker, pill_state, popups,
    shell_downloads as downloads, shell_gfx_base, standalone, starting, state, sys_metrics,
    theme_fade, widgets,
};

pub mod prelude;
pub mod core_c2;
pub mod core_c3;
pub mod core_c3b;
pub mod core_c4;
pub mod core_c4b;
pub mod desk_icons;
pub mod desk_layer;
pub mod desk_menu_ui;
mod jumptasks;
pub mod look_trial;
pub mod net_watch;
pub mod start;
pub mod start_draw;
pub mod start_ctx;
pub mod flyout;
pub mod livewall_host;
pub mod qs;
pub mod qs_more;
#[cfg(debug_assertions)]
pub mod qs_preview;
pub mod qs_sub;
pub mod hotkeys;
pub mod shot_area;
pub mod screen_rec;
pub mod rec_encode;
pub mod emoji_data;
pub mod emoji_ui;
pub mod snap;
pub mod tiling;
pub mod run_mode;
pub mod winx;
pub mod elevate;
pub(crate) use aether_shell_core::foreign_menu;
pub mod other_windows;
pub mod overlay;
pub mod tasks_ui;
pub mod tb_preview;
pub mod panel;
pub mod calendar;
pub mod game;
pub mod app_watch;
pub mod daynight;
pub mod gesture_ui;
pub mod filesearch;
pub mod printer_tray;
pub mod usb;
pub mod nl_ui;
pub mod diag_ui;
pub mod stophosts_ui;
pub mod compat;
pub mod compat_desktop;
pub mod compat_immersive;
pub mod compat_vdesk;
pub mod compat_wallpaper;
pub mod crash_watch;
pub mod icon_worker;
pub mod altdrag;
pub mod kbd;
pub mod personal;
pub mod quiet;
pub mod pack;
pub mod barhide;
pub mod mirror;
pub mod uwp_host;
pub mod uwp_watch;
pub mod slideshow;
pub mod wallapps;
