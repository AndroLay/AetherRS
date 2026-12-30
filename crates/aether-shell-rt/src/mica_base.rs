//! Standalone-safe wallpaper Mica sampling and glass backdrop generator.
//!
//! Hosted outside the dock so `notch`, `popups`, and `widgets` get live blurred-wallpaper
//! glass without statically importing its code.

use super::base_prelude::*;
use windows::Win32::Graphics::Imaging::{
    IWICImagingFactory, IWICPalette, GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};

include!("mica_impl.rs");
