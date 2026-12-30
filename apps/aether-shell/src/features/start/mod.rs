//! The Start menu. See `README.md`.

pub mod query;
mod all_apps;
mod app_menu;
mod commands;
mod context_menu;
mod draw;
mod draw_results;
mod file_icons;
mod file_rows;
mod file_search;
mod folders;
mod home;
mod home_keys;
mod hub;
mod icons;
mod index;
mod keys;
mod notes;
mod open;
mod phone;
mod pin_drag;
mod pins_watch;
mod power;
mod quick_links;
mod results;
mod run_mode;
mod scroll;
mod settings_pages;
mod state;
mod usage;

pub use context_menu::{start_context_menu, start_context_menu_message};
pub use draw::start_draw;
pub use file_icons::{fs_icon, fs_icon_free_all};
pub use file_rows::FileKind;
pub use file_search::{FS_ANSWERS, accept as accept_files, stop as stop_file_search};
pub use home::{lists_changed, start_measure, start_reset};
pub use icons::{start_icon_arrived, start_icons_invalidate, start_trim_icons};
pub use index::{
    APPIDX_POLL_MS, is_hidden_start_entry, st_idx_install, st_idx_notify_changed, st_idx_refresh_now,
    st_idx_register_notify,
};
pub use keys::{start_char, start_key};
pub use open::start_activate;
pub use phone::start_nl_icon_load;
pub use pin_drag::{start_pin_drag_active, start_pin_drag_cancel, start_pin_drag_down, start_pin_drag_move, start_pin_drag_up};
pub use pins_watch::watch_programs;
pub use power::{power_entries, start_power_do};
pub use results::st_search;
pub use state::{ST_ALL_APPS_MODE, ST_HITS_Q, ST_NL_ICON_TRIED, ST_Q_LEN};
pub use scroll::{all_apps_tick, start_wheel};

/// For actions that close the panel and then open something else (Settings, a program, a shortcut).
fn pan_uri(uri: &str) {
    aether_shell_rt::hooks::panel_close();
    // shell mode: Store apps and Settings without Explorer when possible
    crate::shell::open::shell_open(uri);
}
