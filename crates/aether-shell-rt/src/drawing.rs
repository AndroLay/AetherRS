//! Direct2D: the shared target, brushes and text formats, and drawing boxes and text with them.

use aether_core::contrast::Shape;
use crate::contrast;
use std::ffi::c_void;
use windows::Win32::Graphics::Imaging::{IWICBitmapSource, IWICImagingFactory};
use windows_numerics::Vector2;
use crate::prelude::*;
use crate::wide::to_wide;
use crate::win::sf;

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

/// text format for one line, vertically centered, cut with an ellipsis.
pub fn make_format(family: &str, size: f32, weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT, center: bool) -> Option<IDWriteTextFormat> {
    make_wide_format(family, size, weight, center, false)
}

/// `narrow` = the condensed letters of the family, where it has them.
pub fn make_wide_format(family: &str, size: f32, weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT, center: bool, narrow: bool) -> Option<IDWriteTextFormat> {
    use windows::Win32::Graphics::DirectWrite::*;
    let dw = DW.borrow().as_ref().cloned()?;
    let stretch = if narrow { DWRITE_FONT_STRETCH_CONDENSED } else { DWRITE_FONT_STRETCH_NORMAL };
    let fam = to_wide_z(family);
    let loc = to_wide_z("en-us");
    let f = unsafe {
        dw.CreateTextFormat(pcw(&fam), None, weight, DWRITE_FONT_STYLE_NORMAL, stretch, size, pcw(&loc))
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
    use crate::drawing::{TF_B, TF_BIG, TF_BS, TF_CLOCK, TF_DATE, TF_GLYPH, TF_GLYPH_LG, TF_GLYPH_MD, TF_GLYPH_SM, TF_H, TF_HUGE, TF_MED, TF_MEDC, TF_PCT, TF_S, TF_SC, TF_SS, TF_SSC, TF_SUB, TF_T2, TF_TITLE, TF_TRAY, TF_TZ, TF_XS, TF_XSC};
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
    use crate::drawing::{D2D, START_BRUSH, START_STOPS};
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

/// `win::tell` for a window that has the keyboard and is also used with the Tab key. Called before `EndDraw`, without a
/// transform: it draws the frame around what the keyboard would use.
pub fn offer(h: HWND, items: impl Fn() -> Vec<aether_core::uia::Item>) {
    crate::win::say_how_to_redraw();
    let Some(at) = aether_core::uia::offer(h, 0.0, 1.0, items) else { return };
    let (rt, br) = (RT.borrow().clone(), BR.borrow().clone());
    if let (Some(rt), Some(br)) = (rt, br) {
        aether_ui::focus::draw_focus_frame_d2d(&rt, &br, at, sf(1.0));
    }
}

/// The shared 32-bit DIB of at least `w` x `h`, selected into `MEMDC`.
pub fn ensure_mem(w: i32, h: i32) {
    aether_core::uia::begin();
    contrast::begin();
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
pub(super) fn draw_text_units(units: &[u16], f: &IDWriteTextFormat, rc: &D2D_RECT_F, options: D2D1_DRAW_TEXT_OPTIONS) {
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
pub fn fill_rr(l: f32, t: f32, r: f32, b: f32, rad: f32, mut c: D2D1_COLOR_F, mul: f32) {
    if let Some(h) = contrast::now() {
        match contrast::shape(&h, placed([l, t, r, b]), c, sf(3.0)) {
            Shape::Nothing => return,
            Shape::AsItIs => {}
            Shape::Ring(line) => return stroke_rr(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rad, line, mul, sf(1.0)),
            Shape::Plain(own) => c = own,
            Shape::Framed(own, line) => {
                fill_plain(l, t, r, b, rad, own, mul);
                return stroke_rr(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rad, line, mul, sf(1.0));
            }
        }
    }
    fill_plain(l, t, r, b, rad, c, mul);
}

#[allow(clippy::too_many_arguments)]
fn fill_plain(l: f32, t: f32, r: f32, b: f32, rad: f32, c: D2D1_COLOR_F, mul: f32) {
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
    set_color(contrast::edge(c), mul);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawRoundedRectangle(&rr, brush, w, None::<&ID2D1StrokeStyle>) };
    }
}

/// Lines with round ends and corners. Made once: it belongs to `D2D`, not to a target.
pub fn round_ends() -> Option<ID2D1StrokeStyle> {
    thread_local! {
        static STYLE: RefCell<Option<ID2D1StrokeStyle>> = const { RefCell::new(None) };
    }
    STYLE.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.is_none() {
            let look = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            // SAFETY: `look` lives during the call.
            *kept = D2D.borrow().as_ref().and_then(|f| unsafe { f.CreateStrokeStyle(&look, None) }.ok());
        }
        kept.clone()
    })
}

/// A line with round ends.
pub fn line_round(x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: D2D1_COLOR_F) {
    set_color(contrast::edge(c), 1.0);
    let style = round_ends();
    let (rt_g, br_g) = (RT.borrow(), BR.borrow());
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        // SAFETY: drawing into the current target, between BeginDraw and EndDraw.
        unsafe { rt.DrawLine(v2(x0, y0), v2(x1, y1), br, w, style.as_ref()) };
    }
}

/// Tells screen readers about a text that was just drawn: where it lies in the window, whatever moves or scales it.
pub fn note_text(s: &str, l: f32, t: f32, r: f32, b: f32) {
    if !aether_core::uia::asked() {
        return;
    }
    aether_core::uia::wrote(s, placed([l, t, r, b]));
}

/// Where something lies on the picture, whatever moves or scales it.
fn placed([l, t, r, b]: [f32; 4]) -> [f32; 4] {
    let mut m = Matrix3x2 { M11: 1.0, M22: 1.0, ..Default::default() };
    // SAFETY: fills the local matrix.
    let _ = RT.borrow().as_ref().map(|rt| unsafe { rt.GetTransform(&mut m) });
    [l * m.M11 + m.M31, t * m.M22 + m.M32, r * m.M11 + m.M31, b * m.M22 + m.M32]
}

/// The color for a word or a sign that is drawn here: `c`, or in a contrast theme the one that can be read on what lies
/// below it.
pub fn ink(c: D2D1_COLOR_F, at: [f32; 4]) -> D2D1_COLOR_F {
    if contrast::now().is_some() { contrast::ink(c, placed(at)) } else { c }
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
    note_text(s, l, t, r, b);
    set_color(ink(c, [l, t, r, b]), mul);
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

/// The OpenType feature for digits of one width ("tnum"). Made once: it belongs to `DW`, not to a target.
fn even_digits() -> Option<IDWriteTypography> {
    thread_local! {
        static EVEN: RefCell<Option<IDWriteTypography>> = const { RefCell::new(None) };
    }
    EVEN.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.is_none() {
            *kept = DW.borrow().as_ref().and_then(|dw| {
                // SAFETY: an object made here; the feature is copied by the call.
                unsafe {
                    let t = dw.CreateTypography().ok()?;
                    t.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 }).ok()?;
                    Some(t)
                }
            });
        }
        kept.clone()
    })
}

/// The layout of a short number: its digits all have the same width, so what stands beside a changing one keeps still.
/// "Numbers: Monospace" takes the font of a terminal for it.
fn number_layout(s: &str, f: &IDWriteTextFormat, w: f32, h: f32) -> Option<IDWriteTextLayout> {
    let mut buf = [0u16; 64];
    let mut n = 0;
    for u in s.encode_utf16() {
        *buf.get_mut(n)? = u;
        n += 1;
    }
    let dw = DW.borrow().as_ref().cloned()?;
    // SAFETY: the text is copied by the call; the range is that of the text.
    unsafe {
        let l = dw.CreateTextLayout(&buf[..n], f, w.max(0.0), h.max(0.0)).ok()?;
        let all = DWRITE_TEXT_RANGE { startPosition: 0, length: n as u32 };
        if crate::prefs::look_on(crate::bar_fields::Look::Digits) {
            let _ = l.SetFontFamilyName(aether_core::glyphs::mono_font(), all);
        } else if let Some(t) = even_digits() {
            let _ = l.SetTypography(&t, all);
        }
        Some(l)
    }
}

/// Like [`text`], for a time, a percentage or a speed.
#[allow(clippy::too_many_arguments)]
pub fn text_number(s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F) {
    let Some(f) = f else { return };
    let Some(layout) = number_layout(&crate::lang::tr(s), f, r - l, b - t) else { return text(s, Some(f), l, t, r, b, c, 1.0) };
    note_text(s, l, t, r, b);
    set_color(ink(c, [l, t, r, b]), 1.0);
    let (rt, br) = (RT.borrow().as_ref().cloned(), BR.borrow().as_ref().cloned());
    if let (Some(rt), Some(br)) = (rt, br) {
        // SAFETY: a valid render target between BeginDraw and EndDraw.
        unsafe { rt.DrawTextLayout(v2(l, t), &layout, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP) };
    }
}

/// The width of [`text_number`], rounded up.
pub fn measure_number(s: &str, f: Option<&IDWriteTextFormat>) -> f32 {
    let Some(layout) = f.and_then(|f| number_layout(&crate::lang::tr(s), f, 4096.0, 512.0)) else { return measure_text(s, f) };
    let mut m = DWRITE_TEXT_METRICS::default();
    // SAFETY: fills the local structure.
    if unsafe { layout.GetMetrics(&mut m) }.is_ok() { m.widthIncludingTrailingWhitespace.ceil() } else { 0.0 }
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
    note_text(s, l, t, r, b);
    unsafe {
        let _ = layout.SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
        let _ = layout.SetParagraphAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    }
    set_color(ink(c, [l, t, r, b]), mul);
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
    set_color(ink(c, [cx - bx, cy - bx, cx + bx, cy + bx]), mul);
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

/// Components 0–255 divided by 255.
pub fn rgba(r: i32, g: i32, b: i32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[inline]
pub fn gstop(position: f32, color: D2D1_COLOR_F) -> D2D1_GRADIENT_STOP {
    D2D1_GRADIENT_STOP { position, color }
}

#[inline]
pub fn rrect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
    shaped(D2D1_ROUNDED_RECT {
        rect: rf(l, t, r, b),
        radiusX: rad,
        radiusY: rad,
    })
}

/// Mixes two colors linearly by `t`.
pub fn mix_c(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Filled rounded card with a 1px crisp outline.
pub fn bt_card(l: f32, t: f32, r: f32, b: f32, rad: f32, fill: &D2D1_COLOR_F, line: &D2D1_COLOR_F, lw: f32) {
    fill_rr(l, t, r, b, rad, *fill, 1.0);
    let rr = shaped(D2D1_ROUNDED_RECT {
        rect: rf(l + 0.5, t + 0.5, r - 0.5, b - 0.5),
        radiusX: rad,
        radiusY: rad,
    });
    set_color(contrast::edge(*line), 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawRoundedRectangle(&rr, brush, lw, None::<&ID2D1StrokeStyle>) };
    }
}

/// The frame of something that is only there while things are arranged. Too rare to keep its style.
pub fn dashed_rr(l: f32, t: f32, r: f32, b: f32, rad: f32, line: D2D1_COLOR_F, lw: f32) {
    let look = D2D1_STROKE_STYLE_PROPERTIES { dashStyle: D2D1_DASH_STYLE_DASH, miterLimit: 10.0, ..Default::default() };
    // SAFETY: `look` lives during the call.
    let style = D2D.borrow().as_ref().and_then(|f| unsafe { f.CreateStrokeStyle(&look, None) }.ok());
    let rr = shaped(D2D1_ROUNDED_RECT { rect: rf(l + 0.5, t + 0.5, r - 0.5, b - 0.5), radiusX: rad, radiusY: rad });
    set_color(contrast::edge(line), 1.0);
    let (rt_g, br_g) = (RT.borrow(), BR.borrow());
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        // SAFETY: drawing into the current target, between BeginDraw and EndDraw.
        unsafe { rt.DrawRoundedRectangle(&rr, br, lw, style.as_ref()) };
    }
}

/// Centered single-line text at horizontal midpoint `cx`.
pub fn wf_text_c(s: &str, f: Option<&IDWriteTextFormat>, cx: f32, t: f32, b: f32, c: &D2D1_COLOR_F) {
    let hw = (measure_text(s, f) + sf(2.0)) * 0.5;
    text(s, f, cx - hw, t, cx + hw, b, *c, 1.0);
}

// ---- Global C1: Direct2D, DirectWrite, WIC, GDI (COM: RefCell<Option<T>>) ----
pub static D2D: SyncCell<RefCell<Option<ID2D1Factory>>> = SyncCell::new(RefCell::new(None));
pub static DW: SyncCell<RefCell<Option<IDWriteFactory>>> = SyncCell::new(RefCell::new(None));
pub static WIC: SyncCell<RefCell<Option<IWICImagingFactory>>> = SyncCell::new(RefCell::new(None));
pub static RT: SyncCell<RefCell<Option<ID2D1DCRenderTarget>>> = SyncCell::new(RefCell::new(None));
pub static BR: SyncCell<RefCell<Option<ID2D1SolidColorBrush>>> = SyncCell::new(RefCell::new(None));
pub static BR2: SyncCell<RefCell<Option<ID2D1SolidColorBrush>>> = SyncCell::new(RefCell::new(None));
pub static START_BRUSH: SyncCell<RefCell<Option<ID2D1LinearGradientBrush>>> = SyncCell::new(RefCell::new(None));
pub static RT_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
pub static TF_TITLE: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_SUB: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_TRAY: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_GLYPH: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_GLYPH_SM: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_GLYPH_MD: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_BIG: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_GLYPH_LG: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_HUGE: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_TZ: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_H: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_B: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_BS: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_S: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_SS: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_XS: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_PCT: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_SSC: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_SC: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_XSC: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_MEDC: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_T2: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
// Text formats and gradient stops.
pub static TF_CLOCK: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_DATE: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));
pub static TF_MED: SyncCell<RefCell<Option<IDWriteTextFormat>>> = SyncCell::new(RefCell::new(None));

pub static START_STOPS: SyncCell<RefCell<Option<windows::Win32::Graphics::Direct2D::ID2D1GradientStopCollection>>> =
    SyncCell::new(RefCell::new(None));

pub static MEMDC: SyncCell<Cell<HDC>> = SyncCell::new(Cell::new(HDC(std::ptr::null_mut())));

#[inline]
pub fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
