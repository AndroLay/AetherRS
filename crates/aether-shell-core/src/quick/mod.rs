//! What Quick Settings and Settings switch and list: Bluetooth, VPN, hotspot, screens, accessibility.

pub mod access;
pub mod bluetooth;
pub mod bt_ask;
pub mod bt_le;
pub mod display;
pub mod hdr;
pub mod hotspot;
pub mod panel;
pub mod printer_list;
#[cfg(debug_assertions)]
pub mod sample;
pub mod secret;
pub mod switches;
pub mod vpn;
mod winrt;
