//! Taking the place of Explorer, and giving it back.

pub mod apps_triggers;
pub mod diag_bundle;
pub mod explorer_takeover;
pub mod handlers;
pub mod logon_task;
pub mod restart;
mod snap_popup;
pub mod to_windows;
pub mod uwp_cleanup;
pub mod watch;
pub mod win_components;

/// From aetherboot at sign-in, while the shell runs beside Explorer. wParam: 1 = Explorer is about to go, 2 = it has
/// gone, become the desktop, 3 = it stays after all.
/// The other messages of the shell are in `aether_shell_rt::ids`.
pub const WM_W12_TAKEOVER: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 45;
