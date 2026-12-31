//! AetherRS Task Manager (`aethertaskmgr.exe`): a replacement for Windows Task Manager with the Windows 11 look.
//! Pages: Processes, Performance, Startup apps, Users, Details, Services. Chosen in AetherRS Settings
//! (`[apps] taskmgr=1`); Start, Win+X, and Ctrl+Shift+Esc in the shell open this version when enabled.

pub mod sys;
pub use aether_shell_core::programs::app_icons as icons;
pub mod model;
pub mod users;
pub mod actions;
pub mod startup;
pub mod startup_store;
pub mod svc;
pub mod ui;
mod draw;
mod dump;
mod look;
mod mouse;
mod rows;
mod tray;

pub use ui::run;
