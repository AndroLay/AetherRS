//! Global shortcuts. See `README.md`.

mod actions;
mod bar_keys;
mod peek;
mod table;

pub(crate) use table::action_run;
pub use table::{hotkey_run, hotkeys_start, hotkeys_stop};
