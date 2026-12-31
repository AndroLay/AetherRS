//! Updates of Windows, of installed programs, and of AetherRS itself, for Settings > Updates and the daily reminder of the
//! shell. All work happens on worker threads and needs no window; one that shows it reads `state::with` and is told by a
//! message when something changed. `README.md` in this folder says which part does what.

pub mod aetherrs;
pub mod apps;
pub mod bundle;
#[cfg(debug_assertions)]
pub mod demo;
pub mod elevated;
pub mod fetch;
pub mod installed;
pub mod kinds;
pub mod news;
pub mod pending;
pub mod programs;
pub mod reminder;
pub mod state;
pub mod system;
pub mod texts;
pub mod windows_update;
#[rustfmt::skip]
#[allow(clippy::all)]
mod winget_api;

pub use aether_core::proc::{is_elevated, run_elevated, ElevatedResult};
