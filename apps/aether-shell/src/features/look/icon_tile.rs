//! Icons of programs in one shape: on a tile when that is chosen, scaled well, and fading from one to another.

use crate::shell::core_c1::{d2d_bitmap_bgra, fill_rr, glyph, rf, src_px, tile_margin, Icon, PALETTE};
use crate::shell::state::{RT, RT_GEN, TF_GLYPH, WIC};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};
// `Vec2` and `Mat32` have the same fields and order as `windows_numerics::Vector2` and `Matrix3x2`. Vectors are
// converted for the Direct2D API with `nv2!` (transmute; the compiler checks the size), matrices with a pointer cast.
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR};

/// draws a bitmap in (x, y)-(x+size, y+size), fully opaque.
fn draw_bitmap_at(b: &ID2D1Bitmap, x: f32, y: f32, size: f32) {
    let rc = rf(x, y, x + size, y + size);
    let rt_g = RT.borrow();
    if let Some(rt) = rt_g.as_ref() {
        unsafe {
            rt.DrawBitmap(
                b,
                Some(&rc as *const D2D_RECT_F),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            )
        };
    }
}

/// Fills `buf` (= `px[start..]`) scaled with Fant to `b` px and converted to PBGRA. False when a WIC step fails;
/// `icon_tile` remembers that too.
unsafe fn icon_tile_fill(
    wic: &IWICImagingFactory,
    src: &IWICBitmapSource,
    b: i32,
    n: i32,
    buf: &mut [u8],
) -> bool {
    let Ok(sc) = wic.CreateBitmapScaler() else {
        return false;
    };
    if sc.Initialize(src, b as u32, b as u32, WICBitmapInterpolationModeFant).is_err() {
        return false;
    }
    let Ok(cv) = wic.CreateFormatConverter() else {
        return false;
    };
    let init = cv.Initialize(
        &*sc,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapDitherTypeNone,
        None::<&IWICPalette>,
        0.0,
        WICBitmapPaletteTypeCustom,
    );
    if init.is_err() {
        return false;
    }
    cv.CopyPixels(std::ptr::null(), (n * 4) as u32, buf).is_ok()
}

/// Drawn from the picture of the icon, `b` px large, with a frame of `tile_margin()` around it.
fn tile_of(src: &IWICBitmapSource, b: i32) -> Option<ID2D1Bitmap> {
    let wic_g = WIC.borrow();
    let rt_g = RT.borrow();
    let m = tile_margin();
    let n = b + 2 * m;
    let start = ((m as usize) * (n as usize) + m as usize) * 4;
    let mut px = vec![0u8; (n as usize) * (n as usize) * 4];
    // SAFETY: the buffer holds n x n pixels; b x b of them are written from `start` on.
    if !unsafe { icon_tile_fill(wic_g.as_ref()?, src, b, n, &mut px[start..]) } {
        return None;
    }
    d2d_bitmap_bgra(rt_g.as_ref()?, n as u32, n as u32, &px, (n * 4) as u32)
}

/// The tile of `b` px. Kept only when it could be made, so that a failure while the theme or the scale changes doesn't
/// hide an icon for good.
pub fn icon_tile(ic: &mut Icon, b: i32) -> Option<ID2D1Bitmap> {
    if b < 8 {
        return None;
    }
    if ic.tile.is_none() || ic.tile_gen != RT_GEN.get() || ic.tile_sz != b {
        ic.tile = tile_of(ic.src.as_ref()?, b);
        ic.tile_gen = RT_GEN.get();
        ic.tile_sz = b;
    }
    ic.tile.clone()
}

/// An icon in the magnified dock: any size and place, not only whole pixels, or it would tremble. One large tile is
/// scaled down for it; making a new one for every size would be the most expensive part of every picture.
pub(crate) fn draw_icon_between(ic: &mut Icon, cx: f32, cy: f32, size: f32) {
    let b = src_px();
    if ic.big.is_none() || ic.big_gen != RT_GEN.get() || ic.big_sz != b {
        ic.big = ic.src.as_ref().and_then(|s| tile_of(s, b));
        ic.big_gen = RT_GEN.get();
        ic.big_sz = b;
    }
    let Some(t) = ic.big.clone() else { return draw_icon_tile(ic, cx, cy, size.round() as i32) };
    let whole = size * (b + 2 * tile_margin()) as f32 / b as f32;
    draw_bitmap_at(&t, cx - whole * 0.5, cy - whole * 0.5, whole);
}

/// the original Windows icon, a body of `B` px centered at (cx, cy). Drawn 1:1 with its `TileMargin` when there is a
/// tile, otherwise through `draw_icon_at`, and falls back to a neutral app glyph if no icon bitmap is available.
pub fn draw_icon_tile(ic: &mut Icon, cx: f32, cy: f32, bb: i32) {
    let mut b = bb;
    if b < 8 {
        b = 8;
    }
    if b > src_px() {
        b = src_px();
    }
    let m = tile_margin();
    let bx = (cx - b as f32 / 2.0).round();
    let by = (cy - b as f32 / 2.0).round();
    match icon_tile(ic, b) {
        Some(tb) => draw_bitmap_at(&tb, bx - m as f32, by - m as f32, (b + 2 * m) as f32),
        None => {
            if !crate::shell::core_c1::draw_icon_at_ok(ic, bx, by, b as f32, 1.0) {
                let pal = PALETTE.borrow();
                let rad = (b as f32 * 0.24).max(4.0);
                fill_rr(bx, by, bx + b as f32, by + b as f32, rad, pal.chip_hover, 0.95);
                glyph(0xE71D, TF_GLYPH.borrow().as_ref(), cx, cy, (b as f32 * 0.55).max(8.0), pal.glyph, 0.9);
            }
        }
    }
}
