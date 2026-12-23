//! Photos drawing: Direct2D window target, DirectWrite text, and the painter for the viewer.
//! Everything is drawn in physical pixels (the target runs at 96 DPI); layout sizes are DIP * scale.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows_numerics::{Matrix3x2, Vector2};

use super::{Hit, View};

pub const BAR: f32 = 48.0;
pub const INFO_W: f32 = 320.0;
const BTN: f32 = 40.0;
const D2DERR_RECREATE_TARGET: i32 = 0x8899_000Cu32 as i32;

#[derive(Clone)]
pub struct Fmts {
    text: IDWriteTextFormat,
    dim: IDWriteTextFormat,
    center: IDWriteTextFormat,
    title: IDWriteTextFormat,
    wrap: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    big: IDWriteTextFormat,
}

pub struct Gfx {
    factory: ID2D1Factory,
    dw: IDWriteFactory,
    pub rt: Option<ID2D1DCRenderTarget>,
    mem_dc: HDC,
    dib: HBITMAP,
    old_bmp: HGDIOBJ,
    buf_w: i32,
    buf_h: i32,
    fmts: Option<Fmts>,
    fmt_scale: f32,
}

impl Drop for Gfx {
    fn drop(&mut self) {
        self.free_dib();
    }
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn gray(v: f32) -> D2D1_COLOR_F {
    rgba(v, v, v, 1.0)
}

pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

pub fn inside(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

struct Pal {
    bar: D2D1_COLOR_F,
    canvas: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    dim: D2D1_COLOR_F,
    hover: D2D1_COLOR_F,
    press: D2D1_COLOR_F,
    line: D2D1_COLOR_F,
    float: D2D1_COLOR_F,
}

fn pal(dark: bool) -> Pal {
    if dark {
        Pal {
            bar: gray(0.125),
            canvas: gray(0.098),
            text: gray(1.0),
            dim: gray(0.72),
            hover: rgba(1.0, 1.0, 1.0, 0.08),
            press: rgba(1.0, 1.0, 1.0, 0.05),
            line: rgba(1.0, 1.0, 1.0, 0.09),
            float: rgba(0.17, 0.17, 0.17, 0.92),
        }
    } else {
        Pal {
            bar: gray(0.953),
            canvas: gray(0.976),
            text: gray(0.1),
            dim: gray(0.38),
            hover: rgba(0.0, 0.0, 0.0, 0.06),
            press: rgba(0.0, 0.0, 0.0, 0.04),
            line: rgba(0.0, 0.0, 0.0, 0.08),
            float: rgba(0.99, 0.99, 0.99, 0.94),
        }
    }
}

fn format(dw: &IDWriteFactory, face: PCWSTR, size: f32, weight: DWRITE_FONT_WEIGHT, center: bool, wrap: bool) -> windows::core::Result<IDWriteTextFormat> {
    // SAFETY: plain DirectWrite factory calls with static strings.
    unsafe {
        let f = dw.CreateTextFormat(face, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
        f.SetTextAlignment(if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING })?;
        if !wrap {
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let sign = dw.CreateEllipsisTrimmingSign(&f)?;
            let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            f.SetTrimming(&t, &sign)?;
        } else {
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
        }
        Ok(f)
    }
}

impl Gfx {
    pub fn new() -> Option<Gfx> {
        // SAFETY: single-threaded factories used on the UI thread.
        unsafe {
            let factory = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let dw = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            Some(Gfx {
                factory,
                dw,
                rt: None,
                mem_dc: HDC::default(),
                dib: HBITMAP::default(),
                old_bmp: HGDIOBJ::default(),
                buf_w: 0,
                buf_h: 0,
                fmts: None,
                fmt_scale: 0.0,
            })
        }
    }

    fn free_dib(&mut self) {
        // SAFETY: GDI handles owned by this struct on the UI thread.
        unsafe {
            if !self.mem_dc.0.is_null() {
                if !self.old_bmp.0.is_null() {
                    SelectObject(self.mem_dc, self.old_bmp);
                    self.old_bmp = HGDIOBJ::default();
                }
                if !self.dib.0.is_null() {
                    let _ = DeleteObject(self.dib.into());
                    self.dib = HBITMAP::default();
                }
                let _ = DeleteDC(self.mem_dc);
                self.mem_dc = HDC::default();
            }
            self.buf_w = 0;
            self.buf_h = 0;
        }
    }

    fn ensure_dib(&mut self, w: i32, h: i32) -> bool {
        let (w, h) = (w.max(1), h.max(1));
        if !self.mem_dc.0.is_null() && self.buf_w == w && self.buf_h == h {
            return true;
        }
        self.free_dib();
        // SAFETY: standard 32-bit top-down DIBSection for zero-DXGI Direct2D software rendering.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.0.is_null() {
                return false;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(dib) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return false;
            };
            let old = SelectObject(dc, dib.into());
            self.mem_dc = dc;
            self.dib = dib;
            self.old_bmp = old;
            self.buf_w = w;
            self.buf_h = h;
            true
        }
    }

    fn make_fmts(&self, s: f32) -> windows::core::Result<Fmts> {
        let ui = w!("Segoe UI Variable Text");
        let icons = w!("Segoe Fluent Icons");
        Ok(Fmts {
            text: format(&self.dw, ui, 14.0 * s, DWRITE_FONT_WEIGHT_NORMAL, false, false)?,
            dim: format(&self.dw, ui, 12.0 * s, DWRITE_FONT_WEIGHT_NORMAL, false, false)?,
            center: format(&self.dw, ui, 14.0 * s, DWRITE_FONT_WEIGHT_NORMAL, true, false)?,
            title: format(&self.dw, w!("Segoe UI Variable Display"), 20.0 * s, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, false)?,
            wrap: format(&self.dw, ui, 14.0 * s, DWRITE_FONT_WEIGHT_NORMAL, false, true)?,
            icon: format(&self.dw, icons, 16.0 * s, DWRITE_FONT_WEIGHT_NORMAL, true, false)?,
            big: format(&self.dw, icons, 48.0 * s, DWRITE_FONT_WEIGHT_NORMAL, true, false)?,
        })
    }

    /// Create the lightweight software DCRenderTarget + DIB backbuffer (0 MB DXGI/D3D overhead, 100% crisp).
    pub fn ensure(&mut self, h: HWND, scale: f32) -> bool {
        if self.fmts.is_none() || self.fmt_scale != scale {
            self.fmts = self.make_fmts(scale).ok();
            self.fmt_scale = scale;
        }
        let mut rc = RECT::default();
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = GetClientRect(h, &mut rc);
        }
        if rc.right <= 1 || rc.bottom <= 1 {
            return false;
        }
        if !self.ensure_dib(rc.right, rc.bottom) {
            return false;
        }
        if self.rt.is_none() {
            // SAFETY: single-threaded software DCRenderTarget avoids ~110 MB GPU driver commit.
            unsafe {
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
                };
                if let Ok(rt) = self.factory.CreateDCRenderTarget(&props) {
                    self.rt = Some(rt);
                }
            }
        }
        self.rt.is_some() && self.fmts.is_some()
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w > 1 && h > 1 {
            let _ = self.ensure_dib(w as i32, h as i32);
        }
    }

    pub fn lost(&mut self) {
        self.rt = None;
        self.free_dib();
    }

    /// Text width in pixels for the given format kind (0 = body, 1 = small).
    pub fn text_w(&self, s: &str, small: bool) -> f32 {
        let Some(f) = &self.fmts else { return 0.0 };
        let u: Vec<u16> = crate::lang::tr(s).encode_utf16().collect();
        // SAFETY: local text layout; metrics written to a local struct.
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&u, if small { &f.dim } else { &f.text }, 10_000.0, 100.0) else { return 0.0 };
            let mut m = DWRITE_TEXT_METRICS::default();
            if l.GetMetrics(&mut m).is_ok() { m.widthIncludingTrailingWhitespace } else { 0.0 }
        }
    }

    /// Upload decoded pixels to the GPU.
    pub fn bitmap(&self, px: &[u8], w: u32, h: u32) -> Option<ID2D1Bitmap> {
        let rt = self.rt.as_ref()?;
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        // SAFETY: `px` holds h rows of w*4 bytes and lives for the call (the bitmap copies it).
        unsafe { rt.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as *const _), w * 4, &props) }.ok()
    }
}

/// Painter for one frame: one brush, recolored per call.
struct P<'a> {
    rt: &'a ID2D1RenderTarget,
    f: &'a Fmts,
    br: ID2D1SolidColorBrush,
}

impl P<'_> {
    fn fill(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F) {
        // SAFETY: valid target during BeginDraw/EndDraw.
        unsafe {
            self.br.SetColor(&c);
            if rad > 0.0 {
                self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &self.br);
            } else {
                self.rt.FillRectangle(&r, &self.br);
            }
        }
    }

    fn text(&self, s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        if s.is_empty() || r.right <= r.left {
            return;
        }
        let u: Vec<u16> = crate::lang::tr(s).encode_utf16().collect();
        // SAFETY: valid target during drawing; local text buffer.
        unsafe {
            self.br.SetColor(&c);
            self.rt.DrawText(&u, f, &r, &self.br, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    fn glyph(&self, g: char, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        self.text(&g.to_string(), &self.f.icon, r, c);
    }
}

pub const FILM_H: f32 = 66.0;

/// Paint the whole window into the software DIB backbuffer and blit to `hdc`. Records hit rectangles in `v.hits`.
pub fn paint(v: &mut View, hdc: HDC) {
    if !v.gfx.ensure(v.h, v.scale) {
        return;
    }
    let s = v.scale;
    let (cw, ch) = v.client();
    let (bw, bh) = (v.gfx.buf_w, v.gfx.buf_h);
    let mem_dc = v.gfx.mem_dc;
    let pl = pal(v.dark);
    let shell = v.full;
    v.hits.clear();
    if v.bmp.is_none() {
        if let Some(d) = v.cur.clone() {
            let src_px = if d.anim.len() > 1 {
                &d.anim[v.anim_idx % d.anim.len()].0
            } else {
                &d.px
            };
            if !src_px.is_empty() {
                v.bmp = v.gfx.bitmap(src_px, d.w, d.h);
            }
        }
    }
    let Some(rtw) = v.gfx.rt.clone() else { return };
    let bind_rc = RECT { left: 0, top: 0, right: bw, bottom: bh };
    // SAFETY: mem_dc holds our valid 32-bit DIB section of size bw x bh.
    if unsafe { rtw.BindDC(mem_dc, &bind_rc) }.is_err() {
        return;
    }
    let rt: &ID2D1RenderTarget = &rtw;
    let Some(fm) = v.gfx.fmts.clone() else { return };
    let f = &fm;
    // SAFETY: drawing on the UI thread between BeginDraw and EndDraw.
    let Ok(br) = (unsafe { rt.CreateSolidColorBrush(&pl.text, None) }) else { return };
    let p = P { rt, f, br };
    unsafe {
        rt.BeginDraw();
        rt.SetTransform(&Matrix3x2::identity());
        rt.Clear(Some(&if shell { gray(0.0) } else { pl.canvas }));
    }
    let area = v.area();
    v.layout_zoom();

    // Picture.
    if let (Some(bmp), Some(d)) = (v.bmp.clone(), v.cur.clone()) {
        let (q, flip) = v.turns();
        let fl = if flip { -1.0 } else { 1.0 };
        let z = v.zoom * d.src_w as f32 / d.w.max(1) as f32;
        let (a, b, c, e) = match q {
            0 => (fl, 0.0, 0.0, 1.0),
            1 => (0.0, -1.0, fl, 0.0),
            2 => (-fl, 0.0, 0.0, -1.0),
            _ => (0.0, 1.0, -fl, 0.0),
        };
        let cx = (area.left + area.right) / 2.0 + v.pan.0;
        let cy = (area.top + area.bottom) / 2.0 + v.pan.1;
        let m = Matrix3x2 { M11: a * z, M12: c * z, M21: b * z, M22: e * z, M31: cx.round(), M32: cy.round() };
        let (hw, hh) = (d.w as f32 / 2.0, d.h as f32 / 2.0);
        let dest = rect(-hw, -hh, hw, hh);
        let eff = v.zoom * d.src_w as f32 / d.w.max(1) as f32;
        let mode = if eff >= 3.0 {
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        } else {
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
        };
        // SAFETY: drawing between BeginDraw/EndDraw; clip popped below.
        unsafe {
            rt.PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
            rt.SetTransform(&m);
            rt.DrawBitmap(&bmp, Some(&dest), v.fade, mode, None);
            rt.SetTransform(&Matrix3x2::identity());
            rt.PopAxisAlignedClip();
        }
    } else if let Some(err) = v.cur.as_ref().and_then(|d| d.err.clone()) {
        let cy = (area.top + area.bottom) / 2.0;
        p.text("\u{E783}", &f.big, rect(area.left, cy - 90.0 * s, area.right, cy - 20.0 * s), pl.dim);
        p.text("This file can't be shown", &f.center, rect(area.left, cy - 10.0 * s, area.right, cy + 14.0 * s), pl.text);
        p.text(&err, &f.center, rect(area.left + 24.0 * s, cy + 16.0 * s, area.right - 24.0 * s, cy + 40.0 * s), pl.dim);
    } else if v.list.is_empty() {
        let cy = (area.top + area.bottom) / 2.0;
        p.text("\u{E91B}", &f.big, rect(area.left, cy - 100.0 * s, area.right, cy - 30.0 * s), pl.dim);
        p.text("Open a picture to see it here", &f.center, rect(area.left, cy - 20.0 * s, area.right, cy + 4.0 * s), pl.text);
        let bw = 120.0 * s;
        let mx = (area.left + area.right) / 2.0;
        let b = rect(mx - bw / 2.0, cy + 20.0 * s, mx + bw / 2.0, cy + 52.0 * s);
        let acc = crate::aether_settings::ui::accent(v.dark);
        let hot = v.hot == Some(Hit::Open);
        p.fill(b, 4.0 * s, if hot { rgba(acc.r * 0.9, acc.g * 0.9, acc.b * 0.9, 1.0) } else { acc });
        p.text("Open file", &f.center, b, if v.dark { gray(0.0) } else { gray(1.0) });
        v.hits.push((b, Hit::Open));
    } else if v.loading_shown() {
        let cy = (area.top + area.bottom) / 2.0;
        p.text("Loading\u{2026}", &f.center, rect(area.left, cy - 12.0 * s, area.right, cy + 12.0 * s), pl.dim);
    }

    // Interactive crop overlay when crop mode is active.
    if v.crop_mode {
        let active_r = v.crop_drag.map(|(a, b)| rect(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))).or(v.crop_rect);
        if let Some(cr) = active_r {
            let dim = rgba(0.0, 0.0, 0.0, 0.48);
            p.fill(rect(area.left, area.top, area.right, cr.top.max(area.top)), 0.0, dim);
            p.fill(rect(area.left, cr.bottom.min(area.bottom), area.right, area.bottom), 0.0, dim);
            p.fill(rect(area.left, cr.top.max(area.top), cr.left.max(area.left), cr.bottom.min(area.bottom)), 0.0, dim);
            p.fill(rect(cr.right.min(area.right), cr.top.max(area.top), area.right, cr.bottom.min(area.bottom)), 0.0, dim);
            unsafe {
                p.br.SetColor(&rgba(1.0, 1.0, 1.0, 0.95));
                p.rt.DrawRectangle(&cr, &p.br, 2.0 * s, None);
            }
        }
        let hint = if active_r.is_some() {
            "Enter to save crop  \u{2022}  Drag to adjust  \u{2022}  Esc to cancel"
        } else {
            "Drag on the picture to select crop area  \u{2022}  Esc to cancel"
        };
        let hw = v.gfx.text_w(hint, true) + 28.0 * s;
        let mx = (area.left + area.right) * 0.5;
        let hr = rect(mx - hw * 0.5, area.top + 12.0 * s, mx + hw * 0.5, area.top + 40.0 * s);
        p.fill(hr, 6.0 * s, pl.float);
        p.text(hint, &f.dim, rect(hr.left + 14.0 * s, hr.top, hr.right - 14.0 * s, hr.bottom), pl.text);
    }

    // Previous / next arrows while the pointer is over the picture.
    let (mx, my) = (v.mouse.0 as f32, v.mouse.1 as f32);
    if v.list.len() > 1 && !v.slideshow && inside(&area, mx, my) && v.drag.is_none() {
        let bw = 40.0 * s;
        let bh = 40.0 * s;
        let cy = (area.top + area.bottom) / 2.0;
        if v.idx > 0 {
            let r = rect(area.left + 12.0 * s, cy - bh / 2.0, area.left + 12.0 * s + bw, cy + bh / 2.0);
            arrow(&p, &pl, v, r, Hit::Prev, '\u{E76B}', s);
        }
        if v.idx + 1 < v.list.len() {
            let r = rect(area.right - 12.0 * s - bw, cy - bh / 2.0, area.right - 12.0 * s, cy + bh / 2.0);
            arrow(&p, &pl, v, r, Hit::Next, '\u{E76C}', s);
        }
    }

    // Toolbar (hidden in full screen until the pointer moves).
    if v.bar_visible() {
        let bar = rect(0.0, 0.0, cw, BAR * s);
        p.fill(bar, 0.0, if shell { pl.float } else { pl.bar });
        if !shell {
            p.fill(rect(0.0, BAR * s - 1.0, cw, BAR * s), 0.0, pl.line);
        }
        toolbar(&p, &pl, v, cw);
    }

    // Bottom filmstrip thumbnail bar.
    if v.filmstrip_shown() {
        filmstrip(&p, &pl, v, area.right, ch);
    }

    // File information panel.
    if v.info && !v.slideshow {
        info_panel(&p, &pl, v, cw, ch);
    }

    // Short notice ("Copied") near the bottom.
    if let Some(t) = v.toast_text() {
        let tw = v.gfx.text_w(&t, false) + 32.0 * s;
        let mx = (area.left + area.right) / 2.0;
        let r = rect(mx - tw / 2.0, area.bottom - 64.0 * s, mx + tw / 2.0, area.bottom - 28.0 * s);
        p.fill(r, 6.0 * s, pl.float);
        p.text(&t, &f.center, r, pl.text);
    }

    // Tooltip for the hovered button.
    if let Some((hit, at)) = v.tip_target() {
        let t = v.tip_label(hit);
        if !t.is_empty() {
            let tw = v.gfx.text_w(&t, true) + 18.0 * s;
            let th = 28.0 * s;
            let mut l = (at.left + at.right) / 2.0 - tw / 2.0;
            l = l.clamp(4.0 * s, (cw - tw - 4.0 * s).max(4.0 * s));
            let top = if at.bottom + th + 6.0 * s < ch { at.bottom + 6.0 * s } else { at.top - th - 6.0 * s };
            let r = rect(l, top, l + tw, top + th);
            p.fill(r, 4.0 * s, pl.float);
            p.text(&t, &f.dim, rect(r.left + 9.0 * s, r.top, r.right, r.bottom), pl.text);
        }
    }

    // SAFETY: end of the frame begun above, then blit crisp DIB to window DC.
    let res = unsafe { rt.EndDraw(None, None) };
    if let Err(e) = res {
        if e.code().0 == D2DERR_RECREATE_TARGET {
            v.gfx.lost();
            v.bmp = None;
            v.thumb_bmps.clear();
        }
    } else if !hdc.0.is_null() {
        // SAFETY: hdc is valid from BeginPaint and mem_dc holds our DIB section.
        unsafe {
            let _ = BitBlt(hdc, 0, 0, bw, bh, Some(mem_dc), 0, 0, SRCCOPY);
        }
    }
}

fn filmstrip(p: &P, pl: &Pal, v: &mut View, width: f32, ch: f32) {
    let s = v.scale;
    let top = ch - FILM_H * s;
    p.fill(rect(0.0, top, width, ch), 0.0, pl.bar);
    p.fill(rect(0.0, top, width, top + 1.0), 0.0, pl.line);

    let tw = 68.0 * s;
    let th = 48.0 * s;
    let gap = 8.0 * s;
    let step = tw + gap;
    let max_vis = ((width - 24.0 * s) / step).floor().max(1.0) as usize;
    let n = v.list.len();
    let vis = max_vis.min(n).min(15);
    let half = vis / 2;
    let start = if v.idx <= half {
        0
    } else if v.idx + (vis - half) > n {
        n.saturating_sub(vis)
    } else {
        v.idx - half
    };
    let end = (start + vis).min(n);
    let total_w = (end - start) as f32 * step - gap;
    let mut x = ((width - total_w) * 0.5).max(12.0 * s);
    let y = top + (FILM_H * s - th) * 0.5;
    let acc = crate::aether_settings::ui::accent(v.dark);

    for i in start..end {
        let r = rect(x, y, x + tw, y + th);
        let active = i == v.idx;
        let hot = v.hot == Some(Hit::Film(i));
        if active {
            p.fill(rect(r.left - 2.0 * s, r.top - 2.0 * s, r.right + 2.0 * s, r.bottom + 2.0 * s), 5.0 * s, acc);
        } else if hot {
            p.fill(rect(r.left - 1.0 * s, r.top - 1.0 * s, r.right + 1.0 * s, r.bottom + 1.0 * s), 4.0 * s, pl.hover);
        }
        p.fill(r, 4.0 * s, pl.canvas);

        let path = v.list[i].clone();
        if !v.thumb_bmps.contains_key(&path) {
            if let Some(d) = v.cache.iter().find(|c| c.path == path && !c.thumb.is_empty()).cloned() {
                if let Some(b) = v.gfx.bitmap(&d.thumb, d.tw, d.th) {
                    v.thumb_bmps.insert(path.clone(), b);
                }
            }
        }
        if let Some(tb) = v.thumb_bmps.get(&path) {
            // SAFETY: valid D2D bitmap drawn between BeginDraw and EndDraw.
            let sz = unsafe { tb.GetSize() };
            let k = (tw / sz.width.max(1.0)).min(th / sz.height.max(1.0));
            let dw = sz.width * k;
            let dh = sz.height * k;
            let dr = rect(r.left + (tw - dw) * 0.5, r.top + (th - dh) * 0.5, r.left + (tw + dw) * 0.5, r.top + (th + dh) * 0.5);
            unsafe {
                p.rt.DrawBitmap(tb, Some(&dr), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        } else {
            p.glyph('\u{E91B}', r, pl.dim);
        }
        v.hits.push((r, Hit::Film(i)));
        x += step;
    }
}

fn arrow(p: &P, pl: &Pal, v: &mut View, r: D2D_RECT_F, hit: Hit, g: char, s: f32) {
    let hot = v.hot == Some(hit);
    p.fill(r, 6.0 * s, pl.float);
    if hot {
        p.fill(r, 6.0 * s, pl.hover);
    }
    p.glyph(g, r, pl.text);
    v.hits.push((r, hit));
}

fn button(p: &P, pl: &Pal, v: &mut View, r: D2D_RECT_F, hit: Hit, g: char, on: bool) {
    let s = v.scale;
    if v.pressed == Some(hit) && v.hot == Some(hit) {
        p.fill(r, 4.0 * s, pl.press);
    } else if v.hot == Some(hit) || on {
        p.fill(r, 4.0 * s, pl.hover);
    }
    let enabled = v.enabled(hit);
    p.glyph(g, r, if enabled { pl.text } else { pl.dim });
    if enabled {
        v.hits.push((r, hit));
    }
}

fn toolbar(p: &P, pl: &Pal, v: &mut View, cw: f32) {
    let s = v.scale;
    let (top, bot) = (4.0 * s, (BAR - 4.0) * s);
    let bw = BTN * s;
    let gap = 2.0 * s;
    let zw = 60.0 * s;
    let sep = 13.0 * s;
    let center_w = bw * 8.0 + zw + gap * 9.0 + sep;
    let right_w = bw * 2.0 + gap;
    let mut x = ((cw - center_w) / 2.0).max(16.0 * s + 160.0 * s);
    if x + center_w > cw - right_w - 16.0 * s {
        x = (cw - right_w - 16.0 * s - center_w).max(8.0 * s);
    }
    let left_end = x - 16.0 * s;

    // File name and position in the folder.
    if !v.list.is_empty() {
        let name = super::img::name_of(&v.list[v.idx]).to_string();
        let count = format!("{} of {}", v.idx + 1, v.list.len());
        let cnt_w = v.gfx.text_w(&count, true) + 12.0 * s;
        let room = left_end - 16.0 * s;
        let name_w = v.gfx.text_w(&name, false).min((room - cnt_w).max(0.0));
        p.text(&name, &p.f.text, rect(16.0 * s, 0.0, 16.0 * s + name_w, BAR * s), pl.text);
        if room - name_w > cnt_w * 0.6 {
            p.text(&count, &p.f.dim, rect(16.0 * s + name_w + 12.0 * s, 0.0, left_end, BAR * s), pl.dim);
        }
    }

    let slot = |x: &mut f32, w: f32| {
        let r = rect(*x, top, *x + w, bot);
        *x += w + gap;
        r
    };
    button(p, pl, v, slot(&mut x, bw), Hit::ZoomOut, '\u{E71F}', false);
    // Zoom percentage (click: fit to window).
    let r = slot(&mut x, zw);
    if v.hot == Some(Hit::ZoomPct) && v.enabled(Hit::ZoomPct) {
        p.fill(r, 4.0 * s, pl.hover);
    }
    let pct = if v.shown().is_some() { format!("{}%", (v.zoom * 100.0).round() as i32) } else { String::new() };
    p.text(&pct, &p.f.center, r, pl.text);
    if v.enabled(Hit::ZoomPct) {
        v.hits.push((r, Hit::ZoomPct));
    }
    button(p, pl, v, slot(&mut x, bw), Hit::ZoomIn, '\u{E8A3}', false);
    p.fill(rect(x + sep / 2.0 - 0.5 * s, 14.0 * s, x + sep / 2.0 + 0.5 * s, (BAR - 14.0) * s), 0.0, pl.line);
    x += sep;
    button(p, pl, v, slot(&mut x, bw), Hit::Fit, '\u{E9A6}', false);
    button(p, pl, v, slot(&mut x, bw), Hit::Rotate, '\u{E7AD}', false);
    let crop_on = v.crop_mode;
    button(p, pl, v, slot(&mut x, bw), Hit::Crop, '\u{E7A8}', crop_on);
    button(p, pl, v, slot(&mut x, bw), Hit::Delete, '\u{E74D}', false);
    let info_on = v.info;
    button(p, pl, v, slot(&mut x, bw), Hit::Info, '\u{E946}', info_on);
    button(p, pl, v, slot(&mut x, bw), Hit::More, '\u{E712}', false);

    x = cw - right_w - 8.0 * s;
    let (slide_on, full_on) = (v.slideshow, v.full);
    button(p, pl, v, slot(&mut x, bw), Hit::Slideshow, '\u{E786}', slide_on);
    button(p, pl, v, slot(&mut x, bw), Hit::Full, if full_on { '\u{E73F}' } else { '\u{E740}' }, false);
}

fn info_panel(p: &P, pl: &Pal, v: &mut View, cw: f32, ch: f32) {
    let s = v.scale;
    let top = if v.full { 0.0 } else { BAR * s };
    let l = cw - INFO_W * s;
    p.fill(rect(l, top, cw, ch), 0.0, if v.full { pl.float } else { pl.bar });
    p.fill(rect(l, top, l + 1.0, ch), 0.0, pl.line);
    p.text("File information", &p.f.title, rect(l + 20.0 * s, top + 12.0 * s, cw - 56.0 * s, top + 52.0 * s), pl.text);
    let close = rect(cw - 48.0 * s, top + 12.0 * s, cw - 8.0 * s, top + 52.0 * s);
    button(p, pl, v, close, Hit::InfoClose, '\u{E711}', false);
    let mut y = top + 68.0 * s;
    let tw = (INFO_W - 40.0) * s;
    let rows = v.info_rows.clone();
    for (label, val) in rows {
        if y > ch - 20.0 * s {
            break;
        }
        p.text(&label, &p.f.dim, rect(l + 20.0 * s, y, l + 20.0 * s + tw, y + 18.0 * s), pl.dim);
        y += 20.0 * s;
        let u: Vec<u16> = val.encode_utf16().collect();
        // SAFETY: local text layout drawn during the frame.
        let hgt = unsafe {
            match v.gfx_dw().CreateTextLayout(&u, &p.f.wrap, tw, 200.0 * s) {
                Ok(layout) => {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    let _ = layout.GetMetrics(&mut m);
                    p.br.SetColor(&pl.text);
                    p.rt.DrawTextLayout(Vector2 { X: l + 20.0 * s, Y: y }, &layout, &p.br, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                    m.height.min(200.0 * s)
                }
                Err(_) => 20.0 * s,
            }
        };
        y += hgt + 14.0 * s;
    }
}

impl Gfx {
    pub fn dw(&self) -> &IDWriteFactory {
        &self.dw
    }
}
