//! The notch: a small window at the top that shows what is going on and opens into pages. See `README.md`.
#![deny(dead_code, unused_imports, unused_variables)]

mod act;
mod calendar;
mod choices;
mod downloads_tab;
mod edit;
mod focus;
mod hint;
mod home;
mod hud;
mod ids;
mod keys;
mod messages;
mod notes;
mod open;
mod pages;
mod parts;
mod place;
#[cfg(debug_assertions)]
mod preview;
mod render;
mod settings_tab;
mod shelf;
mod shelf_drag;
mod song;
mod spoken;
mod state;
mod studio;
mod window;

pub use crate::notifications::NtNotif;
pub use edit::notch_enter_edit;
pub use focus::{FOCUS_ID, focus_act, focus_beat, focus_end_if_due, focus_heard, focus_phase, focus_reset, focus_toggle, focus_view};
pub use home::sys_net_label_max;
pub use hud::{notch_battery_alert, notch_plug, notch_power, notch_text, notch_volume};
pub use messages::{notch_alert, notch_missing_app, notch_notify};
pub use notes::note_append;
pub use open::{notch_hotkey, notch_invalidate, notch_open_notifications, nt_show_temp};
pub use pages::{PAGES, chosen, home_columns, reorder_slot};
pub use place::{BESIDE_CLOCK, EdgeHold, EdgeSample, edge_rel, in_bar, notch_follow_bars, notch_mouse_moved, notch_mouse_recheck, step_aside};
#[cfg(debug_assertions)]
pub use preview::{notch_preview, preview_save};
pub use shelf_drag::DropHold;
pub use song::{art_tone, notch_media};
pub use state::{NT_STATE, NT_WND};
pub use window::{NOTCH_CALLS, notch_create, notch_destroy, notch_ensure, notch_shortcut, notch_sync, notch_watchdog};
pub(crate) use hud::NT_BRI_GUID;
pub(crate) use messages::nt_app_icon;
pub(crate) use window::nt_fs_policy;
