//! Standalone-safe wallpaper Mica sampling and glass backdrop generator.
//!
//! Hosted outside `core_c2` so `notch`, `popups`, and `widgets` get live blurred-wallpaper
//! glass without statically importing Taskbar (`core_c2`) code.

use super::base_prelude::*;
use windows::Win32::Graphics::Imaging::{
    IWICImagingFactory, IWICPalette, GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};

include!("core_c2/mica.rs");
