//! Global shortcuts. See `README.md`.

mod actions;
mod bar_keys;
mod off;
mod peek;
mod table;

pub(crate) use table::action_run;
pub use off::is_off;
pub use table::{hotkey_run, hotkeys_reload, hotkeys_start, hotkeys_stop};
