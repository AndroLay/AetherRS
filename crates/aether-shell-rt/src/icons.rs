//! Icons of programs and files: getting them from Windows, cutting off empty edges, drawing them.

use std::ffi::c_void;
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICPalette, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::UI::Shell::{IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY};
use crate::bar::{ICON_PX, ICON_PX_SM, MODE_DOCK};
use crate::drawing::{RT, RT_GEN, WIC, d2d_bitmap_from_wic, rf};
use crate::prefs::{MODE, SMALL};
use crate::prelude::*;
use crate::win::s;

/// The icon size (px, scaled for DPI): small, dock (32), or normal, scaled by `BAR_SIZE` and independent `BAR_ICON_SIZE`.
pub fn icon_size() -> i32 {
    let base = if SMALL.get() {
        ICON_PX_SM
    } else if matches!(MODE.get(), MODE_DOCK | crate::bar::MODE_SPLIT) {
        32
    } else if MODE.get() == crate::bar::MODE_SEGMENTED {
        28
    } else {
        ICON_PX
    };
    let bar_k = crate::prefs::BAR_SIZE.get().clamp(80, 140) as f32 / 100.0;
    let icon_k = crate::prefs::BAR_ICON_SIZE.get().clamp(70, 150) as f32 / 100.0;
    s((base as f32 * bar_k * icon_k).clamp(16.0, 64.0))
}

/// Margin of a tile (scaled for DPI).
pub fn tile_margin() -> i32 {
    s(3.0)
}

/// How much larger an icon gets under the pointer (0.6 = to 160 %).
pub fn zoom_peak() -> f32 {
    let most = crate::prefs::BAR_ZOOM_MAX.get().clamp(110, 200);
    match crate::prefs::BAR_ZOOM.get() {
        _ if SMALL.get() => 0.0,
        0 => 0.0,
        1 => (most.min(145) - 100) as f32 / 100.0,
        _ => (most - 100) as f32 / 100.0,
    }
}

/// The size icons are loaded in: large enough for the magnified dock, or they would stay small or get blurred there.
pub fn src_px() -> i32 {
    (icon_size() as f32 * (1.0 + zoom_peak()).max(1.28)).ceil() as i32
}

/// The window's icon through `WM_GETICON`, waiting at most 100 ms; `None` on failure or 0.
pub(super) fn send_geticon(h: HWND, which: u32) -> Option<HICON> {
    let mut r: usize = 0;
    // SAFETY: r lives during the call; SMTO_ABORTIFHUNG limits the wait for a window that hangs.
    let ok = unsafe {
        SendMessageTimeoutW(
            h,
            WM_GETICON,
            WPARAM(which as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut r as *mut usize),
        )
    };
    if ok.0 != 0 && r != 0 {
        Some(HICON(r as *mut c_void))
    } else {
        None
    }
}

/// The icon of the window's class; `None` when it is 0.
pub(super) fn class_hicon(h: HWND) -> Option<HICON> {
    let v = unsafe { GetClassLongPtrW(h, GCLP_HICON) };
    if v == 0 {
        None
    } else {
        Some(HICON(v as *mut c_void))
    }
}

/// The icon of window `h` for Alt+Tab (`px` pixels): ICON_BIG, then the class icon, then ICON_SMALL2. These HICONs
/// aren't ours, so they are not destroyed. With the frame of the look, if it has one. None when all of them fail.
pub fn window_icon_src(h: HWND, px: i32) -> Option<IWICBitmapSource> {
    let hi = send_geticon(h, ICON_BIG)
        .or_else(|| class_hicon(h))
        .or_else(|| send_geticon(h, ICON_SMALL2))?;
    icon_from_hicon(hi, px).map(|s| crate::hooks::pack_frame_fallback(s, px))
}

/// The picture of an icon. `src` = WIC source; `bmp` = Direct2D bitmap, made again when `RT_GEN` changes.
#[derive(Default)]
pub struct Icon {
    pub src: Option<IWICBitmapSource>,
    pub bmp: Option<ID2D1Bitmap>,
    pub bmp_gen: i32,
    pub tile: Option<ID2D1Bitmap>,
    pub tile_gen: i32,
    pub tile_sz: i32,
    /// The same as large as it gets in the magnified dock.
    pub big: Option<ID2D1Bitmap>,
    pub big_gen: i32,
    pub big_sz: i32,
}

impl Icon {
    /// An empty icon. `const`, so that it can be used in a `static`.
    pub const fn new() -> Self {
        Self { src: None, bmp: None, bmp_gen: 0, tile: None, tile_gen: 0, tile_sz: 0, big: None, big_gen: 0, big_sz: 0 }
    }
}

/// copies the pixels of an HBITMAP to WIC 32bpp PBGRA (premultiplied). None on failure.
pub fn wic_from_hbitmap(hb: HBITMAP) -> Option<IWICBitmapSource> {
    let (w, h, px) = pixels_from_hbitmap(hb)?;
    wic_from_pixels(w, h, &px)
}

/// Width, height, and premultiplied pixels of a bitmap. Works on every thread.
pub fn pixels_from_hbitmap(hb: HBITMAP) -> Option<(i32, i32, Vec<u8>)> {
    let mut bm = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(hb.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut BITMAP as *mut c_void),
        )
    };
    if got == 0 || bm.bmWidth <= 0 {
        return None;
    }
    let w = bm.bmWidth;
    let h = bm.bmHeight.abs();
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut px = vec![0u8; (w * h * 4) as usize];
    let dc = unsafe { GetDC(None) };
    let lines = unsafe {
        GetDIBits(dc, hb, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS)
    };
    unsafe { ReleaseDC(None, dc) };
    if lines == 0 {
        return None;
    }
    // Is there any alpha > 0? Is a color larger than its alpha (then it isn't premultiplied yet)?
    let mut straight = false;
    let mut any_alpha = false;
    for p in px.chunks_exact(4) {
        let a = p[3];
        if a != 0 {
            any_alpha = true;
        }
        if p[0] > a || p[1] > a || p[2] > a {
            straight = true;
        }
    }
    for p in px.chunks_exact_mut(4) {
        if !any_alpha {
            p[3] = 255; // a bitmap without alpha counts as opaque
            continue;
        }
        if straight {
            let a = p[3] as u32;
            p[0] = (p[0] as u32 * a / 255) as u8;
            p[1] = (p[1] as u32 * a / 255) as u8;
            p[2] = (p[2] as u32 * a / 255) as u8;
        }
    }
    Some((w, h, px))
}

/// The pixels of a picture, 4 bytes each: width, height and rows without a gap. None when a side is over 1024.
pub fn wic_pixels(src: &IWICBitmapSource) -> Option<(i32, i32, Vec<u8>)> {
    let (mut w, mut h) = (0u32, 0u32);
    // SAFETY: both numbers live for the call.
    unsafe { src.GetSize(&mut w, &mut h) }.ok()?;
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return None;
    }
    let mut px = vec![0u8; (w * h * 4) as usize];
    // SAFETY: the buffer matches the length of a row and the height.
    unsafe { src.CopyPixels(std::ptr::null(), w * 4, &mut px) }.ok()?;
    Some((w as i32, h as i32, px))
}

/// A picture from premultiplied pixels. Only on the thread of the shell.
pub fn wic_from_pixels(w: i32, h: i32, px: &[u8]) -> Option<IWICBitmapSource> {
    let wic_g = WIC.borrow();
    let wic = wic_g.as_ref()?;
    let wb = unsafe {
        wic.CreateBitmapFromMemory(
            w as u32,
            h as u32,
            &GUID_WICPixelFormat32bppPBGRA,
            (w * 4) as u32,
            px,
        )
    }
    .ok()?;
    wb.cast::<IWICBitmapSource>().ok()
}

/// Compute the tight visible bounding box `(x0, y0, bw, bh)` of non-transparent pixels (`alpha > 16`)
/// in a 32-bpp BGRA/RGBA buffer. Returns `None` if the image is completely transparent or empty.
pub fn optical_crop_box(px: &[u8], w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    if w < 4 || h < 4 || px.len() < (w * h * 4) as usize {
        return None;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);
    for y in 0..h {
        let row = (y * w * 4) as usize;
        for x in 0..w {
            if px[row + (x * 4) as usize + 3] > 16 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x > max_x || min_y > max_y {
        return None;
    }
    Some((min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
}

/// Optically normalize an icon bitmap so icons with large transparent margins (e.g. AetherRS `.ico`,
/// padded UWP/Chromium icons) match the full visual weight of native Windows 11 taskbar icons.
pub(super) fn normalize_icon_wic(wic: &windows::Win32::Graphics::Imaging::IWICImagingFactory, src: IWICBitmapSource, size: i32) -> Option<IWICBitmapSource> {
    let target = size.clamp(16, 256) as u32;
    let (mut w, mut h) = (0u32, 0u32);
    unsafe { src.GetSize(&mut w, &mut h) }.ok()?;
    if w < 8 || h < 8 {
        return Some(src);
    }
    let cv = unsafe { wic.CreateFormatConverter() }.ok()?;
    unsafe {
        cv.Initialize(
            &src,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
    }
    .ok()?;
    let mut px = vec![0u8; (w * h * 4) as usize];
    unsafe { cv.CopyPixels(std::ptr::null(), w * 4, &mut px) }.ok()?;
    let Some((bx, by, bw, bh)) = optical_crop_box(&px, w, h) else {
        return Some(src);
    };
    let span = bw.max(bh) as f32;
    let side = w.max(h) as f32;
    let fill = span / side;
    // Only normalize when there is noticeably excessive transparent padding (fill < 0.85)
    // and enough real artwork (fill > 0.14) to avoid magnifying 1px artifacts.
    if !(0.14..0.85).contains(&fill) {
        if w == target && h == target {
            return Some(src);
        }
        let sc = unsafe { wic.CreateBitmapScaler() }.ok()?;
        unsafe { sc.Initialize(&src, target, target, WICBitmapInterpolationModeFant) }.ok()?;
        return sc.cast::<IWICBitmapSource>().ok();
    }
    // Check edge occupancy: solid full-bleed squares look optically larger than circles/irregular shapes,
    // so target 0.86 fill for dense square art and 0.90 for rounded/circular icons.
    let mut opaque = 0u32;
    for y in by..(by + bh) {
        let row = (y * w * 4) as usize;
        for x in bx..(bx + bw) {
            if px[row + (x * 4) as usize + 3] > 200 {
                opaque += 1;
            }
        }
    }
    let density = opaque as f32 / (bw * bh).max(1) as f32;
    let want_fill = if density > 0.88 { 0.86 } else { 0.91 };
    let draw_w = ((bw as f32 / span) * target as f32 * want_fill).round().clamp(4.0, target as f32) as u32;
    let draw_h = ((bh as f32 / span) * target as f32 * want_fill).round().clamp(4.0, target as f32) as u32;

    let clip = unsafe { wic.CreateBitmapClipper() }.ok()?;
    let rect = windows::Win32::Graphics::Imaging::WICRect {
        X: bx as i32,
        Y: by as i32,
        Width: bw as i32,
        Height: bh as i32,
    };
    let cv_src: IWICBitmapSource = cv.cast().ok()?;
    unsafe { clip.Initialize(&cv_src, &rect) }.ok()?;
    let clip_src: IWICBitmapSource = clip.cast().ok()?;
    let sc = unsafe { wic.CreateBitmapScaler() }.ok()?;
    unsafe { sc.Initialize(&clip_src, draw_w, draw_h, WICBitmapInterpolationModeFant) }.ok()?;
    let mut scaled = vec![0u8; (draw_w * draw_h * 4) as usize];
    unsafe { sc.CopyPixels(std::ptr::null(), draw_w * 4, &mut scaled) }.ok()?;

    let mut out = vec![0u8; (target * target * 4) as usize];
    let ox = (target - draw_w) / 2;
    let oy = (target - draw_h) / 2;
    for y in 0..draw_h {
        let s0 = (y * draw_w * 4) as usize;
        let d0 = (((oy + y) * target + ox) * 4) as usize;
        out[d0..d0 + (draw_w * 4) as usize].copy_from_slice(&scaled[s0..s0 + (draw_w * 4) as usize]);
    }
    let bmp = unsafe {
        wic.CreateBitmapFromMemory(target, target, &GUID_WICPixelFormat32bppPBGRA, target * 4, &out)
    }
    .ok()?;
    bmp.cast::<IWICBitmapSource>().ok()
}

/// an icon of `size` px from an `IShellItem` (IShellItemImageFactory, ICONONLY).
pub fn icon_from_shell_item(si: &IShellItem, size: i32) -> Option<IWICBitmapSource> {
    let f: IShellItemImageFactory = si.cast().ok()?;
    // Request high-res (>= 64px) before optical normalization so cropped icons stay razor-sharp.
    let req = size.max(64);
    let hb = unsafe { f.GetImage(SIZE { cx: req, cy: req }, SIIGBF_ICONONLY) }.ok()?;
    if hb.0.is_null() {
        return None;
    }
    let raw = wic_from_hbitmap(hb);
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hb.0));
    }
    let src = raw?;
    let wic_g = WIC.borrow();
    if let Some(wic) = wic_g.as_ref() {
        if let Some(norm) = normalize_icon_wic(wic, src.clone(), size) {
            return Some(norm);
        }
    }
    Some(src)
}

/// Extract an icon directly from an executable on disk (`PrivateExtractIconsW`), bypassing the
/// Windows Shell icon cache which can stay stale after an EXE is updated.
pub fn icon_from_exe_file(path: &str, size: i32) -> Option<IWICBitmapSource> {
    if path.is_empty() || path.encode_utf16().count() >= 260 {
        return None;
    }
    if let Some(own) = crate::hooks::pack_icon(path, size) {
        return Some(own);
    }
    let mut buf = [0u16; 260];
    for (i, c) in path.encode_utf16().enumerate() {
        buf[i] = c;
    }
    let mut hi = [HICON(std::ptr::null_mut())];
    // Extract at >= 64px so optical normalization never upscales a tiny 32px icon.
    let req = size.max(64);
    // SAFETY: buf is NUL-terminated and lives for the call; hi receives up to 1 icon handle.
    let n = unsafe { PrivateExtractIconsW(&buf, 0, req, req, Some(&mut hi), None, 0) };
    if n == 0 || n == u32::MAX || hi[0].0.is_null() {
        return None;
    }
    let out = icon_from_hicon(hi[0], size).map(|s| crate::hooks::pack_frame_fallback(s, size));
    // SAFETY: HICON was created by PrivateExtractIconsW above and is owned by us.
    let _ = unsafe { DestroyIcon(hi[0]) };
    out
}

/// Icon from a shell parsing name (e.g. `shell:AppsFolder\...`) or.exe path.
pub fn icon_from_parsing_name(name: &str, size: i32) -> Option<IWICBitmapSource> {
    if let Some(own) = crate::hooks::pack_icon(name, size) {
        return Some(own);
    }
    if name.len().checked_sub(4).and_then(|at| name.get(at..)).is_some_and(|e| e.eq_ignore_ascii_case(".exe")) {
        if let Some(src) = icon_from_exe_file(name, size) {
            return Some(src);
        }
    }
    let w = to_wide_z(name);
    let si: IShellItem = unsafe { SHCreateItemFromParsingName(pcw(&w), None::<&IBindCtx>) }.ok()?;
    icon_from_shell_item(&si, size).map(|s| crate::hooks::pack_frame_fallback(s, size))
}

/// HICON -> WIC, optically normalized & scaled (Fant) to `size`. None when the scaler can't start.
pub fn icon_from_hicon(hi: HICON, size: i32) -> Option<IWICBitmapSource> {
    if hi.0.is_null() {
        return None;
    }
    let wic_g = WIC.borrow();
    let wic = wic_g.as_ref()?;
    let wb = unsafe { wic.CreateBitmapFromHICON(hi) }.ok()?;
    let src: IWICBitmapSource = wb.cast().ok()?;
    normalize_icon_wic(wic, src, size)
}

/// Direct2D bitmap from a WIC source (PBGRA, no dithering), kept per `RT_GEN`. Failures are NOT cached so a
/// transient render-target rebuild or theme switch never permanently blanks an icon. None without `RT`.
pub fn icon_bitmap(ic: &mut Icon) -> Option<ID2D1Bitmap> {
    let src = ic.src.as_ref()?;
    if ic.bmp.is_some() && ic.bmp_gen == RT_GEN.get() {
        return ic.bmp.clone();
    }
    ic.bmp = None;
    let wic_g = WIC.borrow();
    if let Some(wic) = wic_g.as_ref() {
        if let Ok(cv) = unsafe { wic.CreateFormatConverter() } {
            let init = unsafe {
                cv.Initialize(
                    src,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None::<&IWICPalette>,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
            };
            if init.is_ok() {
                let rt_g = RT.borrow();
                if let Some(rt) = rt_g.as_ref() {
                    let base: &IWICBitmapSource = &cv;
                    ic.bmp = d2d_bitmap_from_wic(rt, base);
                }
            }
        }
    }
    ic.bmp_gen = if ic.bmp.is_some() { RT_GEN.get() } else { 0 };
    ic.bmp.clone()
}

/// releases bitmap, source and tile; resets both bitmap and tile cache generations/sizes.
pub fn icon_free(ic: &mut Icon) {
    ic.bmp = None;
    ic.bmp_gen = 0;
    ic.src = None;
    ic.tile = None;
    ic.tile_gen = 0;
    ic.tile_sz = 0;
    ic.big = None;
    ic.big_sz = 0;
}

/// draws an icon in (x, y)-(x+size, y+size) with `opacity`. Returns true when a bitmap was actually drawn.
pub fn draw_icon_at_ok(ic: &mut Icon, x: f32, y: f32, size: f32, opacity: f32) -> bool {
    let Some(b) = icon_bitmap(ic) else { return false };
    let rc = rf(x, y, x + size, y + size);
    let rt_g = RT.borrow();
    if let Some(rt) = rt_g.as_ref() {
        unsafe {
            rt.DrawBitmap(
                &b,
                Some(&rc as *const D2D_RECT_F),
                opacity,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            )
        };
        return true;
    }
    false
}

/// draws an icon in (x, y)-(x+size, y+size) with `opacity`.
pub fn draw_icon_at(ic: &mut Icon, x: f32, y: f32, size: f32, opacity: f32) {
    let _ = draw_icon_at_ok(ic, x, y, size, opacity);
}
