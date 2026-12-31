//! AetherRS Settings (`aethersettings.exe`): the settings app dedicated to the AetherRS shell.
//! Separate from Windows Settings; it only reads/writes AetherRS configuration and then asks the shell
//! to reload through the registered message `AetherRS.SettingsChanged`.

pub mod model;
pub mod rpc_handlers;
mod gpu;
pub mod windows_data;
mod scene;
pub mod ui;

pub use ui::run;
