//! AetherRS Settings (`aethersettings.exe`): the settings app dedicated to the AetherRS shell.
//! Separate from Windows Settings; it only reads/writes AetherRS configuration and then asks the shell
//! to reload through the registered message `AetherRS.SettingsChanged`.

pub use aether_core::canvas;
pub mod model;
pub mod rpc_handlers;
mod gpu;
mod scene;
pub mod ui;

pub use ui::run;
