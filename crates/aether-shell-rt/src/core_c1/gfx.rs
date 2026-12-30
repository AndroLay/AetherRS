// ---------------------------------------------------------------- back buffer, drawing primitives, icons

/// The back buffer DIB for `MEMDC`. Emptied by `release_mem`.
pub static MEMBMP: SyncCell<Cell<HBITMAP>> = SyncCell::new(Cell::new(HBITMAP(std::ptr::null_mut())));
/// The GDI object that was in `MEMDC` before the DIB.
pub static MEMOLD: SyncCell<Cell<HGDIOBJ>> = SyncCell::new(Cell::new(HGDIOBJ(std::ptr::null_mut())));
/// Size of the back buffer.
pub static MEMW: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static MEMH: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// Frees the shared DIB; `ensure_mem` makes it again when it is needed.
pub fn release_mem() {
    let memdc = MEMDC.get();
    let membmp = MEMBMP.get();
    if memdc.0.is_null() || membmp.0.is_null() {
        return;
    }
    unsafe {
        SelectObject(memdc, MEMOLD.get());
        let _ = DeleteObject(HGDIOBJ(membmp.0));
    }
    MEMBMP.set(HBITMAP(std::ptr::null_mut()));
    MEMW.set(0);
    MEMH.set(0);
}

// ---- text formats, render target and back buffer ----

/// text format for one line, vertically centered, cut with an ellipsis.
pub fn make_format(family: &str, size: f32, weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT, center: bool) -> Option<IDWriteTextFormat> {
    use windows::Win32::Graphics::DirectWrite::*;
    let dw = DW.borrow().as_ref().cloned()?;
    let fam = to_wide_z(family);
    let loc = to_wide_z("en-us");
    let f = unsafe {
        dw.CreateTextFormat(pcw(&fam), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, pcw(&loc))
    }
    .ok()?;
    unsafe {
        let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = f.SetTextAlignment(if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING });
        let tr = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
        let ell = dw.CreateEllipsisTrimmingSign(&f).ok();
        let _ = f.SetTrimming(&tr, ell.as_ref());
    }
    Some(f)
}

/// makes every text format again for the current DPI.
pub fn create_formats() {
    use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT_NORMAL as N, DWRITE_FONT_WEIGHT_SEMI_BOLD as SB};
    use super::state::{
        TF_B, TF_BIG, TF_BS, TF_CLOCK, TF_DATE, TF_GLYPH, TF_GLYPH_LG, TF_GLYPH_MD, TF_GLYPH_SM, TF_H, TF_HUGE,
        TF_MED, TF_MEDC, TF_PCT, TF_S, TF_SC, TF_SS, TF_SSC, TF_SUB, TF_T2, TF_TITLE, TF_TRAY, TF_TZ, TF_XS,
        TF_XSC,
    };
    const T: &str = "Segoe UI Variable Text";
    const D: &str = "Segoe UI Variable Display";
    const SM: &str = "Segoe UI Variable Small";
    let fi = aether_core::glyphs::icon_font_family();
    TF_TITLE.replace(make_format(T, sf(12.5), SB, false));
    TF_SUB.replace(make_format(SM, sf(11.0), N, false));
    TF_CLOCK.replace(make_format(T, sf(13.0), SB, false));
    TF_BIG.replace(make_format(D, sf(19.0), SB, false));
    TF_DATE.replace(make_format(T, sf(12.5), N, false));
    TF_GLYPH_LG.replace(make_format(fi, sf(20.0), N, true));
    TF_TRAY.replace(make_format(T, sf(12.0), N, true));
    TF_GLYPH.replace(make_format(fi, sf(16.0), N, true));
    TF_GLYPH_MD.replace(make_format(fi, sf(14.0), N, true));
    TF_GLYPH_SM.replace(make_format(fi, sf(11.0), N, true));
    TF_HUGE.replace(make_format(D, sf(36.0), SB, false));
    TF_TZ.replace(make_format(T, sf(14.0), SB, false));
    TF_H.replace(make_format(T, sf(14.0), SB, false));
    TF_T2.replace(make_format(T, sf(14.5), SB, false));
    TF_B.replace(make_format(T, sf(13.0), N, false));
    TF_BS.replace(make_format(T, sf(13.0), SB, false));
    TF_S.replace(make_format(T, sf(12.0), N, false));
    TF_SS.replace(make_format(T, sf(12.0), SB, false));
    TF_XS.replace(make_format(T, sf(11.5), N, false));
    TF_PCT.replace(make_format(D, sf(30.0), SB, false));
    TF_MED.replace(make_format(T, sf(15.0), SB, false));
    TF_SSC.replace(make_format(T, sf(12.0), SB, true));
    TF_SC.replace(make_format(T, sf(12.0), N, true));
    TF_XSC.replace(make_format(T, sf(11.0), N, true));
    TF_MEDC.replace(make_format(T, sf(15.0), SB, true));
}

/// software DC render target, color brush, and the gradients of the Start logo.
pub fn create_target() -> bool {
    use windows::Win32::Graphics::Direct2D::Common::*;
    use windows::Win32::Graphics::Direct2D::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use super::state::{D2D, START_BRUSH, START_STOPS};
    START_BRUSH.replace(None);
    START_STOPS.replace(None);
    BR.replace(None);
    BR2.replace(None);
    RT.replace(None);
    let Some(d2d) = D2D.borrow().as_ref().cloned() else { return false };
    let p = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, // no GPU driver: little memory
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let Ok(rt) = (unsafe { d2d.CreateDCRenderTarget(&p) }) else { return false };
    unsafe {
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let c = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
        BR.replace(rt.CreateSolidColorBrush(&c, None).ok());
        BR2.replace(rt.CreateSolidColorBrush(&c, None).ok());
        let st = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(64, 196, 255, 1.0) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(0, 92, 204, 1.0) },
        ];
        if let Ok(stops) = rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let lp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: windows_numerics::Vector2 { X: 0.0, Y: 0.0 },
                endPoint: windows_numerics::Vector2 { X: 1.0, Y: 1.0 },
            };
            START_BRUSH.replace(rt.CreateLinearGradientBrush(&lp, None, &stops).ok());
            START_STOPS.replace(Some(stops));
        }
    }
    RT.replace(Some(rt));
    RT_GEN.set(RT_GEN.get() + 1);
    true
}

/// The shared 32-bit DIB of at least `w` x `h`, selected into `MEMDC`.
pub fn ensure_mem(w: i32, h: i32) {
    use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, CreateDIBSection};
    let mut memdc = MEMDC.get();
    if !memdc.0.is_null() && w <= MEMW.get() && h <= MEMH.get() {
        return;
    }
    unsafe {
        if memdc.0.is_null() {
            memdc = CreateCompatibleDC(None);
            MEMDC.set(memdc);
        }
        let old_bmp = MEMBMP.get();
        if !old_bmp.0.is_null() {
            SelectObject(memdc, MEMOLD.get());
            let _ = DeleteObject(HGDIOBJ(old_bmp.0));
            MEMBMP.set(HBITMAP(std::ptr::null_mut()));
        }
        let nw = w.max(MEMW.get()).max(1);
        let nh = h.max(MEMH.get()).max(1);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = nw;
        bi.bmiHeader.biHeight = -nh;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            if !bmp.0.is_null() {
                MEMW.set(nw);
                MEMH.set(nh);
                MEMBMP.set(bmp);
                MEMOLD.set(SelectObject(memdc, HGDIOBJ(bmp.0)));
            }
        }
    }
}

/// A Direct2D rectangle from left, top, right, bottom.
pub fn rf(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

/// Sets the brush `BR` to a color with its alpha times `mul`.
pub fn set_color(c: D2D1_COLOR_F, mul: f32) {
    let mut t = c;
    t.a *= mul;
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { br.SetColor(&t) };
    }
}

/// Calls `DrawText` on `RT` with the brush `BR`. Does nothing without a target or brush.
fn draw_text_units(units: &[u16], f: &IDWriteTextFormat, rc: &D2D_RECT_F, options: D2D1_DRAW_TEXT_OPTIONS) {
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe {
            rt.DrawText(units, f, rc as *const D2D_RECT_F, brush, options, DWRITE_MEASURING_MODE_NATURAL)
        };
    }
}

/// The rounded rectangle as round as `[shell] corners` wants it.
pub fn shaped(mut r: D2D1_ROUNDED_RECT) -> D2D1_ROUNDED_RECT {
    let (w, h) = (r.rect.right - r.rect.left, r.rect.bottom - r.rect.top);
    let rad = aether_core::corners::round(w, h, r.radiusX, sf(1.0));
    (r.radiusX, r.radiusY) = (rad, rad);
    r
}

/// filled rounded rectangle in color `c` (times `mul`).
pub fn fill_rr(l: f32, t: f32, r: f32, b: f32, rad: f32, c: D2D1_COLOR_F, mul: f32) {
    let rr = shaped(D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad });
    set_color(c, mul);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.FillRoundedRectangle(&rr, brush) };
    }
}

/// stroked rounded rectangle outline in color `c` (times `mul`) with stroke width `w`.
#[allow(clippy::too_many_arguments)]
pub fn stroke_rr(l: f32, t: f32, r: f32, b: f32, rad: f32, c: D2D1_COLOR_F, mul: f32, w: f32) {
    let rr = shaped(D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad });
    set_color(c, mul);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawRoundedRectangle(&rr, brush, w, None::<&ID2D1StrokeStyle>) };
    }
}

/// text with `DrawText` (CLIP, NATURAL). Skipped when the string or format is empty.
#[allow(clippy::too_many_arguments)]
pub fn text(s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, mul: f32) {
    let Some(f) = f else { return };
    let s = &*crate::lang::tr(s);
    if s.is_empty() {
        return;
    }
    let rc = rf(l, t, r, b);
    set_color(c, mul);
    if s.len() <= 256 {
        let mut buf = [0u16; 256];
        let mut n = 0usize;
        let mut overflow = false;
        for u in s.encode_utf16() {
            if n < buf.len() {
                buf[n] = u;
                n += 1;
            } else {
                overflow = true;
                break;
            }
        }
        if !overflow {
            draw_text_units(&buf[..n], f, &rc, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            return;
        }
    }
    let units = to_wide(s);
    draw_text_units(&units, f, &rc, D2D1_DRAW_TEXT_OPTIONS_CLIP);
}

/// Multi-line word-wrapped text inside `(l, t, r, b)` using DirectWrite `IDWriteTextLayout`, top-aligned & clipped.
#[allow(clippy::too_many_arguments)]
pub fn text_wrap(s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, mul: f32) {
    let Some(f) = f else { return };
    let s = &*crate::lang::tr(s);
    if s.is_empty() || r <= l || b <= t {
        return;
    }
    let dw_g = DW.borrow();
    let Some(dw) = dw_g.as_ref() else { return };
    let units = to_wide(s);
    let Ok(layout) = (unsafe { dw.CreateTextLayout(&units, f, (r - l).max(1.0), (b - t).max(1.0)) }) else {
        text(s, Some(f), l, t, r, b, c, mul);
        return;
    };
    unsafe {
        let _ = layout.SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
        let _ = layout.SetParagraphAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    }
    set_color(c, mul);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe {
            rt.PushAxisAlignedClip(&rf(l, t, r, b), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED);
            rt.DrawTextLayout(
                windows_numerics::Vector2 { X: l, Y: t },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
            rt.PopAxisAlignedClip();
        }
    }
}

/// Measure the height needed to render word-wrapped text `s` within width `max_w`.
pub fn measure_text_wrap_h(s: &str, f: Option<&IDWriteTextFormat>, max_w: f32) -> f32 {
    let Some(f) = f else { return 0.0 };
    let s = &*crate::lang::tr(s);
    if s.is_empty() || max_w <= 1.0 {
        return 0.0;
    }
    let dw_g = DW.borrow();
    let Some(dw) = dw_g.as_ref() else { return 0.0 };
    let units = to_wide(s);
    let Ok(layout) = (unsafe { dw.CreateTextLayout(&units, f, max_w, 4096.0) }) else {
        return 0.0;
    };
    unsafe {
        let _ = layout.SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
        let _ = layout.SetParagraphAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let mut tm = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
        if layout.GetMetrics(&mut tm).is_ok() {
            tm.height.ceil()
        } else {
            0.0
        }
    }
}

/// one glyph (e.g. 0xE72C) in a box around (cx, cy) with half side `bx`.
#[allow(clippy::too_many_arguments)]
pub fn glyph(g: u16, f: Option<&IDWriteTextFormat>, cx: f32, cy: f32, bx: f32, c: D2D1_COLOR_F, mul: f32) {
    let Some(f) = f else { return };
    let units = [g];
    let rc = rf(cx - bx, cy - bx, cx + bx, cy + bx);
    set_color(c, mul);
    draw_text_units(&units, f, &rc, D2D1_DRAW_TEXT_OPTIONS_NONE);
}

/// width of the text with trailing spaces, rounded up. 0 on failure.
pub fn measure_text(s: &str, f: Option<&IDWriteTextFormat>) -> f32 {
    let Some(f) = f else { return 0.0 };
    let s = &*crate::lang::tr(s);
    if s.is_empty() {
        return 0.0;
    }
    let dw_g = DW.borrow();
    let Some(dw) = dw_g.as_ref() else { return 0.0 };
    let layout = if s.len() <= 256 {
        let mut buf = [0u16; 256];
        let mut n = 0usize;
        let mut overflow = false;
        for u in s.encode_utf16() {
            if n < buf.len() {
                buf[n] = u;
                n += 1;
            } else {
                overflow = true;
                break;
            }
        }
        if !overflow {
            unsafe { dw.CreateTextLayout(&buf[..n], f, 4096.0, 512.0) }.ok()
        } else {
            let units = to_wide(s);
            unsafe { dw.CreateTextLayout(&units, f, 4096.0, 512.0) }.ok()
        }
    } else {
        let units = to_wide(s);
        unsafe { dw.CreateTextLayout(&units, f, 4096.0, 512.0) }.ok()
    };
    let Some(layout) = layout else { return 0.0 };
    let mut m = DWRITE_TEXT_METRICS::default();
    let ok = unsafe { layout.GetMetrics(&mut m) }.is_ok();
    let w = if ok { m.widthIncludingTrailingWhitespace } else { 0.0 };
    w.ceil()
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
fn normalize_icon_wic(wic: &windows::Win32::Graphics::Imaging::IWICImagingFactory, src: IWICBitmapSource, size: i32) -> Option<IWICBitmapSource> {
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
    if let Some(own) = super::hooks::pack_icon(path, size) {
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
    let out = icon_from_hicon(hi[0], size).map(|s| super::hooks::pack_frame_fallback(s, size));
    // SAFETY: HICON was created by PrivateExtractIconsW above and is owned by us.
    let _ = unsafe { DestroyIcon(hi[0]) };
    out
}

/// Icon from a shell parsing name (e.g. `shell:AppsFolder\...`) or.exe path.
pub fn icon_from_parsing_name(name: &str, size: i32) -> Option<IWICBitmapSource> {
    if let Some(own) = super::hooks::pack_icon(name, size) {
        return Some(own);
    }
    if name.len().checked_sub(4).and_then(|at| name.get(at..)).is_some_and(|e| e.eq_ignore_ascii_case(".exe")) {
        if let Some(src) = icon_from_exe_file(name, size) {
            return Some(src);
        }
    }
    let w = to_wide_z(name);
    let si: IShellItem = unsafe { SHCreateItemFromParsingName(pcw(&w), None::<&IBindCtx>) }.ok()?;
    icon_from_shell_item(&si, size).map(|s| super::hooks::pack_frame_fallback(s, size))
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

// ---------------------------------------------------------------- Direct2D calls through the vtable
// `ID2D1RenderTarget::CreateBitmap` is called through its vtable slot. Slots: ID2D1Resource = IUnknown (0-2) +
// GetFactory (3); ID2D1RenderTarget: CreateBitmap (4), CreateBitmapFromWicBitmap (5). The structs below have the C
// layout of D2D1_PIXEL_FORMAT, D2D1_BITMAP_PROPERTIES and D2D_SIZE_U.

/// Makes a bitmap from pixels: B8G8R8A8 PREMULTIPLIED, 96 dpi.
pub fn d2d_bitmap_bgra(rt: &ID2D1DCRenderTarget, w: u32, h: u32, px: &[u8], pitch: u32) -> Option<ID2D1Bitmap> {
    let bp = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let size = D2D_SIZE_U { width: w, height: h };
    unsafe { rt.CreateBitmap(size, Some(px.as_ptr() as *const c_void), pitch, &bp) }.ok()
}

/// Makes a bitmap from a WIC source.
pub fn d2d_bitmap_from_wic(rt: &ID2D1DCRenderTarget, wic: &IWICBitmapSource) -> Option<ID2D1Bitmap> {
    unsafe { rt.CreateBitmapFromWicBitmap(wic, None) }.ok()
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


