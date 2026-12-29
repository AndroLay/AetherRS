//! Shell Core C2 (modular domain split: dock_layout, dock_draw; mica re-exported from mica_base).

pub use super::mica_base::*;
use windows::Win32::Graphics::Imaging::IWICBitmap;
include!("dock_layout.rs");
include!("dock_draw.rs");

