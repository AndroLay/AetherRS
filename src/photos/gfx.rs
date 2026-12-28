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
pub const EDIT_PANEL_W: f32 = 284.0;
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
    if v.edit_mode {
        v.rebuild_edit_bmp();
    } else if v.bmp.is_none() {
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
    if v.gallery_mode {
        paint_gallery(&p, &pl, v, cw, ch);
        // Short notice ("Added to Favorites") near the bottom.
        if let Some(t) = v.toast_text() {
            let tw = v.gfx.text_w(&t, false) + 32.0 * s;
            let mx = cw * 0.5;
            let r = rect(mx - tw / 2.0, ch - 60.0 * s, mx + tw / 2.0, ch - 24.0 * s);
            p.fill(r, 6.0 * s, pl.float);
            p.text(&t, &f.center, r, pl.text);
        }
        let res = unsafe { rt.EndDraw(None, None) };
        if let Err(e) = res {
            if e.code().0 == D2DERR_RECREATE_TARGET {
                v.gfx.lost();
                v.bmp = None;
                v.thumb_bmps.clear();
            }
        } else if !hdc.0.is_null() {
            unsafe {
                let _ = BitBlt(hdc, 0, 0, bw, bh, Some(mem_dc), 0, 0, SRCCOPY);
            }
        }
        return;
    }
    let area = v.area();
    v.layout_zoom();

    // Picture.
    let active_bmp = if v.edit_mode { v.edit_bmp.clone().or_else(|| v.bmp.clone()) } else { v.bmp.clone() };
    if let (Some(bmp), Some(d)) = (active_bmp, v.cur.clone()) {
        let (q, flip) = v.turns();
        let fl = if flip { -1.0 } else { 1.0 };
        let z = v.zoom * d.src_w as f32 / d.w.max(1) as f32;
        let (mut a, mut b, mut c, mut e) = match q {
            0 => (fl, 0.0, 0.0, 1.0),
            1 => (0.0, -1.0, fl, 0.0),
            2 => (-fl, 0.0, 0.0, -1.0),
            _ => (0.0, 1.0, -fl, 0.0),
        };
        if v.edit_mode {
            if v.edit_params.flip_h {
                a = -a;
                b = -b;
            }
            if v.edit_params.flip_v {
                c = -c;
                e = -e;
            }
        }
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

    // Interactive Windows 11 Editor crop frame with 8 draggable handles (4 corners + 4 edges) & rule-of-thirds overlay.
    if v.edit_mode && v.edit_tab == super::edit::EditTab::Crop {
        if let Some(ir) = v.img_screen_rect() {
            let iw = (ir.right - ir.left).max(1.0);
            let ih = (ir.bottom - ir.top).max(1.0);
            let c = v.edit_params.crop_norm;
            let cr = rect(ir.left + c[0] * iw, ir.top + c[1] * ih, ir.left + c[2] * iw, ir.top + c[3] * ih);
            let dim = rgba(0.0, 0.0, 0.0, 0.52);
            p.fill(rect(ir.left, ir.top, ir.right, cr.top.max(ir.top)), 0.0, dim);
            p.fill(rect(ir.left, cr.bottom.min(ir.bottom), ir.right, ir.bottom), 0.0, dim);
            p.fill(rect(ir.left, cr.top.max(ir.top), cr.left.max(ir.left), cr.bottom.min(ir.bottom)), 0.0, dim);
            p.fill(rect(cr.right.min(ir.right), cr.top.max(ir.top), ir.right, cr.bottom.min(ir.bottom)), 0.0, dim);
            unsafe {
                // Rule-of-thirds grid lines
                p.br.SetColor(&rgba(1.0, 1.0, 1.0, 0.35));
                let cw_c = cr.right - cr.left;
                let ch_c = cr.bottom - cr.top;
                for k in 1..=2 {
                    let fk = k as f32 / 3.0;
                    let gx = cr.left + cw_c * fk;
                    let gy = cr.top + ch_c * fk;
                    p.rt.DrawLine(Vector2 { X: gx, Y: cr.top }, Vector2 { X: gx, Y: cr.bottom }, &p.br, 1.0, None);
                    p.rt.DrawLine(Vector2 { X: cr.left, Y: gy }, Vector2 { X: cr.right, Y: gy }, &p.br, 1.0, None);
                }
                p.br.SetColor(&rgba(1.0, 1.0, 1.0, 0.96));
                p.rt.DrawRectangle(&cr, &p.br, 2.0 * s, None);
            }
            // Crisp 4 corner L-handles (diagonal) + 4 side edge pill handles (horizontal/vertical)
            let hs = 14.0 * s;
            let th = 3.5 * s;
            let mx_c = (cr.left + cr.right) * 0.5;
            let my_c = (cr.top + cr.bottom) * 0.5;
            let side_len = 18.0 * s;
            let handles = [
                // 4 corners
                rect(cr.left - 2.0, cr.top - 2.0, cr.left + hs, cr.top + th),
                rect(cr.left - 2.0, cr.top - 2.0, cr.left + th, cr.top + hs),
                rect(cr.right - hs, cr.top - 2.0, cr.right + 2.0, cr.top + th),
                rect(cr.right - th, cr.top - 2.0, cr.right + 2.0, cr.top + hs),
                rect(cr.left - 2.0, cr.bottom - th, cr.left + hs, cr.bottom + 2.0),
                rect(cr.left - 2.0, cr.bottom - hs, cr.left + th, cr.bottom + 2.0),
                rect(cr.right - hs, cr.bottom - th, cr.right + 2.0, cr.bottom + 2.0),
                rect(cr.right - th, cr.bottom - hs, cr.right + 2.0, cr.bottom + 2.0),
                // 4 side edges (top, bottom, left, right)
                rect(mx_c - side_len * 0.5, cr.top - 2.5 * s, mx_c + side_len * 0.5, cr.top + 2.5 * s),
                rect(mx_c - side_len * 0.5, cr.bottom - 2.5 * s, mx_c + side_len * 0.5, cr.bottom + 2.5 * s),
                rect(cr.left - 2.5 * s, my_c - side_len * 0.5, cr.left + 2.5 * s, my_c + side_len * 0.5),
                rect(cr.right - 2.5 * s, my_c - side_len * 0.5, cr.right + 2.5 * s, my_c + side_len * 0.5),
            ];
            for hr in handles {
                p.fill(hr, 1.5 * s, gray(1.0));
            }
        }
    }

    // Previous / next arrows while the pointer is over the picture.
    let (mx, my) = (v.mouse.0 as f32, v.mouse.1 as f32);
    if !v.edit_mode && v.list.len() > 1 && !v.slideshow && inside(&area, mx, my) && v.drag.is_none() {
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
    if v.edit_mode {
        let bar = rect(0.0, 0.0, cw, BAR * s);
        p.fill(bar, 0.0, pl.bar);
        p.fill(rect(0.0, BAR * s - 1.0, cw, BAR * s), 0.0, pl.line);
        paint_editor_toolbar(&p, &pl, v, cw);
        paint_editor_panel(&p, &pl, v, cw, ch);
    } else if v.bar_visible() {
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
    if !v.edit_mode && v.info && !v.slideshow {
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
    let center_w = bw * 9.0 + zw + gap * 10.0 + sep;
    let right_w = bw * 2.0 + gap;
    let mut x = ((cw - center_w) / 2.0).max(16.0 * s + 160.0 * s);
    if x + center_w > cw - right_w - 16.0 * s {
        x = (cw - right_w - 16.0 * s - center_w).max(8.0 * s);
    }
    let left_end = x - 16.0 * s;

    // Back to Gallery button + File name and position in the folder.
    let mut name_x = 12.0 * s;
    let back_w = 88.0 * s;
    let back_r = rect(name_x, top, name_x + back_w, bot);
    if v.pressed == Some(Hit::BackToGallery) && v.hot == Some(Hit::BackToGallery) {
        p.fill(back_r, 5.0 * s, pl.press);
    } else if v.hot == Some(Hit::BackToGallery) {
        p.fill(back_r, 5.0 * s, pl.hover);
    }
    p.glyph('\u{E72B}', rect(back_r.left + 4.0 * s, back_r.top, back_r.left + 26.0 * s, back_r.bottom), pl.text);
    p.text("Gallery", &p.f.text, rect(back_r.left + 28.0 * s, back_r.top, back_r.right - 4.0 * s, back_r.bottom), pl.text);
    v.hits.push((back_r, Hit::BackToGallery));
    name_x = back_r.right + 10.0 * s;

    if !v.list.is_empty() && left_end > name_x + 40.0 * s {
        let name = super::img::name_of(&v.list[v.idx]).to_string();
        let count = format!("{} of {}", v.idx + 1, v.list.len());
        let cnt_w = v.gfx.text_w(&count, true) + 12.0 * s;
        let room = left_end - name_x;
        let name_w = v.gfx.text_w(&name, false).min((room - cnt_w).max(0.0));
        p.text(&name, &p.f.text, rect(name_x, 0.0, name_x + name_w, BAR * s), pl.text);
        if room - name_w > cnt_w * 0.6 {
            p.text(&count, &p.f.dim, rect(name_x + name_w + 10.0 * s, 0.0, left_end, BAR * s), pl.dim);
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
    button(p, pl, v, slot(&mut x, bw), Hit::EditBtn, '\u{E70F}', false);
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

fn paint_gallery(p: &P, pl: &Pal, v: &mut View, cw: f32, ch: f32) {
    let s = v.scale;
    let bar_h = BAR * s;
    let acc = crate::aether_settings::ui::accent(v.dark);
    let on_acc = if v.dark { gray(0.0) } else { gray(1.0) };
    let filtered = v.filtered_gallery_indices();

    // Top bar.
    p.fill(rect(0.0, 0.0, cw, bar_h), 0.0, pl.bar);
    p.fill(rect(0.0, bar_h - 1.0, cw, bar_h), 0.0, pl.line);

    let tab_title = match v.gallery_tab {
        super::GalleryTab::All => "All photos".to_string(),
        super::GalleryTab::Favorites => "Favorites".to_string(),
        super::GalleryTab::Screenshots => "Screenshots".to_string(),
        super::GalleryTab::CameraRoll => "Camera Roll".to_string(),
        super::GalleryTab::Folder(fi) => v
            .gallery_folders
            .get(fi)
            .map(|(n, _, _)| n.clone())
            .unwrap_or_else(|| "Folder".to_string()),
    };
    let count_lbl = if v.gallery_loading {
        "Scanning\u{2026}".to_string()
    } else if filtered.len() == 1 {
        "1 photo".to_string()
    } else {
        format!("{} photos", filtered.len())
    };
    p.text(&tab_title, &p.f.title, rect(18.0 * s, 0.0, 260.0 * s, bar_h), pl.text);
    // Measure title with bold title font so count pill never crowds the heading.
    let tw = {
        let u: Vec<u16> = crate::lang::tr(&tab_title).encode_utf16().collect();
        unsafe {
            v.gfx_dw()
                .CreateTextLayout(&u, &p.f.title, 1000.0, 100.0)
                .ok()
                .and_then(|l| {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    l.GetMetrics(&mut m).ok().map(|_| m.widthIncludingTrailingWhitespace)
                })
                .unwrap_or_else(|| v.gfx.text_w(&tab_title, false) * 1.35)
        }
        .min(220.0 * s)
    };
    p.text(&count_lbl, &p.f.dim, rect(18.0 * s + tw + 14.0 * s, 2.0 * s, cw - 340.0 * s, bar_h), pl.dim);

    // Top-right action pills: Sort | + Folder | Open file | Refresh.
    let top_y = 7.0 * s;
    let bot_y = bar_h - 7.0 * s;
    let mut rx = cw - 14.0 * s;

    let ref_r = rect(rx - 34.0 * s, top_y, rx, bot_y);
    if v.hot == Some(Hit::GalRefresh) {
        p.fill(ref_r, 6.0 * s, pl.hover);
    }
    p.glyph('\u{E72C}', ref_r, pl.text);
    v.hits.push((ref_r, Hit::GalRefresh));
    rx = ref_r.left - 8.0 * s;

    let open_w = 88.0 * s;
    let open_r = rect(rx - open_w, top_y, rx, bot_y);
    p.fill(
        open_r,
        6.0 * s,
        if v.hot == Some(Hit::Open) { rgba(acc.r * 0.9, acc.g * 0.9, acc.b * 0.9, 1.0) } else { acc },
    );
    p.text("Open file", &p.f.center, open_r, on_acc);
    v.hits.push((open_r, Hit::Open));
    rx = open_r.left - 8.0 * s;

    let add_w = 96.0 * s;
    let add_r = rect(rx - add_w, top_y, rx, bot_y);
    p.fill(add_r, 6.0 * s, if v.hot == Some(Hit::GalAddFolder) { pl.hover } else { pl.canvas });
    p.text("+ Folder", &p.f.center, add_r, pl.text);
    v.hits.push((add_r, Hit::GalAddFolder));
    rx = add_r.left - 8.0 * s;

    let sort_lbl = match v.sort_mode {
        super::SortMode::DateDesc => "Sort: Newest",
        super::SortMode::Name => "Sort: Name",
        super::SortMode::SizeDesc => "Sort: Size",
    };
    let sort_w = 104.0 * s;
    let sort_r = rect(rx - sort_w, top_y, rx, bot_y);
    p.fill(sort_r, 6.0 * s, if v.hot == Some(Hit::GalSort) { pl.hover } else { pl.canvas });
    p.text(sort_lbl, &p.f.center, sort_r, pl.text);
    v.hits.push((sort_r, Hit::GalSort));
    rx = sort_r.left - 8.0 * s;

    let sz_lbl = match v.gallery_tile_sz {
        0 => "Size: S",
        2 => "Size: L",
        _ => "Size: M",
    };
    let sz_w = 72.0 * s;
    if rx - sz_w > 180.0 * s {
        let sz_r = rect(rx - sz_w, top_y, rx, bot_y);
        p.fill(sz_r, 6.0 * s, if v.hot == Some(Hit::GalTileSize) { pl.hover } else { pl.canvas });
        p.text(sz_lbl, &p.f.center, sz_r, pl.text);
        v.hits.push((sz_r, Hit::GalTileSize));
        rx = sz_r.left - 8.0 * s;
    }

    let fit_lbl = if v.gallery_fit { "View: Fit" } else { "View: Crop" };
    let fit_w = 82.0 * s;
    if rx - fit_w > 180.0 * s {
        let fit_r = rect(rx - fit_w, top_y, rx, bot_y);
        p.fill(fit_r, 6.0 * s, if v.hot == Some(Hit::GalFit) { pl.hover } else { pl.canvas });
        p.text(fit_lbl, &p.f.center, fit_r, pl.text);
        v.hits.push((fit_r, Hit::GalFit));
    }

    // Left sidebar (responsive & scrollable: shown when window width >= 620 DIPs).
    let side_w = if cw >= 620.0 * s { 202.0 * s } else { 0.0 };
    if side_w > 0.0 {
        let side_vp = rect(0.0, bar_h, side_w - 1.0, ch);
        p.fill(rect(0.0, bar_h, side_w, ch), 0.0, pl.bar);
        p.fill(rect(side_w - 1.0, bar_h, side_w, ch), 0.0, pl.line);

        let all_n = v.gallery_items.len();
        let fav_n = v
            .gallery_items
            .iter()
            .filter(|it| v.favorites.contains(&it.path.trim().to_ascii_lowercase()))
            .count();
        let shot_n = v.gallery_items.iter().filter(|it| it.is_screenshot).count();
        let cam_n = v.gallery_items.iter().filter(|it| it.is_camera).count();

        let row_h = 34.0 * s;
        let static_tabs = [
            (super::GalleryTab::All, '\u{E91B}', "All photos", all_n),
            (super::GalleryTab::Favorites, '\u{EB51}', "Favorites", fav_n),
            (super::GalleryTab::Screenshots, '\u{E722}', "Screenshots", shot_n),
            (super::GalleryTab::CameraRoll, '\u{E8B9}', "Camera Roll", cam_n),
        ];
        let folders_cnt = v.gallery_folders.len();
        let mut total_side_h = 12.0 * s + static_tabs.len() as f32 * (row_h + 3.0 * s) + 14.0 * s;
        if folders_cnt > 0 {
            total_side_h += 38.0 * s + folders_cnt as f32 * (row_h + 2.0 * s);
        }
        let side_vp_h = (ch - bar_h).max(1.0);
        v.gallery_side_max_scroll = (total_side_h - side_vp_h).max(0.0);
        v.gallery_side_scroll = v.gallery_side_scroll.clamp(0.0, v.gallery_side_max_scroll);

        unsafe {
            p.rt.PushAxisAlignedClip(&side_vp, D2D1_ANTIALIAS_MODE_ALIASED);
        }

        let mut sy = bar_h + 12.0 * s - v.gallery_side_scroll;
        for (tab, g, lbl, cnt) in static_tabs {
            let r = rect(10.0 * s, sy, side_w - 12.0 * s, sy + row_h);
            if r.bottom > bar_h && r.top < ch {
                let active = v.gallery_tab == tab;
                let hit = Hit::GalTab(tab);
                if active {
                    p.fill(r, 7.0 * s, rgba(acc.r, acc.g, acc.b, 0.18));
                    p.fill(rect(r.left, r.top + 7.0 * s, r.left + 3.0 * s, r.bottom - 7.0 * s), 1.5 * s, acc);
                } else if v.hot == Some(hit) {
                    p.fill(r, 7.0 * s, pl.hover);
                }
                p.glyph(g, rect(r.left + 8.0 * s, r.top, r.left + 32.0 * s, r.bottom), if active { acc } else { pl.text });
                p.text(lbl, &p.f.text, rect(r.left + 36.0 * s, r.top, r.right - 36.0 * s, r.bottom), if active { acc } else { pl.text });
                let cs = cnt.to_string();
                p.text(&cs, &p.f.dim, rect(r.right - 36.0 * s, r.top, r.right - 8.0 * s, r.bottom), pl.dim);
                let vr = rect(r.left, r.top.max(bar_h), r.right, r.bottom.min(ch));
                if vr.bottom > vr.top {
                    v.hits.push((vr, hit));
                }
            }
            sy += row_h + 3.0 * s;
        }

        if !v.gallery_folders.is_empty() {
            sy += 6.0 * s;
            p.fill(rect(16.0 * s, sy, side_w - 16.0 * s, sy + 1.0), 0.0, pl.line);
            sy += 10.0 * s;
            p.text("Folders", &p.f.dim, rect(16.0 * s, sy, side_w - 12.0 * s, sy + 18.0 * s), pl.dim);
            sy += 22.0 * s;
            let folders = v.gallery_folders.clone();
            for (fi, (fname, _, cnt)) in folders.iter().enumerate() {
                let r = rect(10.0 * s, sy, side_w - 12.0 * s, sy + row_h);
                if r.bottom > bar_h && r.top < ch {
                    let tab = super::GalleryTab::Folder(fi);
                    let hit = Hit::GalTab(tab);
                    let active = v.gallery_tab == tab;
                    if active {
                        p.fill(r, 7.0 * s, rgba(acc.r, acc.g, acc.b, 0.18));
                        p.fill(rect(r.left, r.top + 7.0 * s, r.left + 3.0 * s, r.bottom - 7.0 * s), 1.5 * s, acc);
                    } else if v.hot == Some(hit) {
                        p.fill(r, 7.0 * s, pl.hover);
                    }
                    p.glyph('\u{E8B7}', rect(r.left + 8.0 * s, r.top, r.left + 32.0 * s, r.bottom), if active { acc } else { pl.dim });
                    p.text(fname, &p.f.text, rect(r.left + 36.0 * s, r.top, r.right - 36.0 * s, r.bottom), if active { acc } else { pl.text });
                    let cs = cnt.to_string();
                    p.text(&cs, &p.f.dim, rect(r.right - 36.0 * s, r.top, r.right - 8.0 * s, r.bottom), pl.dim);
                    let vr = rect(r.left, r.top.max(bar_h), r.right, r.bottom.min(ch));
                    if vr.bottom > vr.top {
                        v.hits.push((vr, hit));
                    }
                }
                sy += row_h + 2.0 * s;
            }
        }

        unsafe {
            p.rt.PopAxisAlignedClip();
        }

        if v.gallery_side_max_scroll > 1.0 {
            let track_h = (side_vp_h - 12.0 * s).max(20.0);
            let thumb_h = (track_h * side_vp_h / total_side_h.max(side_vp_h)).clamp(24.0 * s, track_h);
            let thumb_y = bar_h + 6.0 * s + (track_h - thumb_h) * (v.gallery_side_scroll / v.gallery_side_max_scroll);
            p.fill(rect(side_w - 6.0 * s, thumb_y, side_w - 2.0 * s, thumb_y + thumb_h), 2.0 * s, pl.dim);
        }
    }

    // Main Gallery grid viewport.
    let vp = rect(side_w, bar_h, cw, ch);
    let pad = 18.0 * s;
    let grid_w = (vp.right - vp.left - pad * 2.0 - 10.0 * s).max(160.0 * s);

    if v.gallery_loading && filtered.is_empty() {
        let cy = (vp.top + vp.bottom) * 0.5;
        p.text("\u{E91B}", &p.f.big, rect(vp.left, cy - 82.0 * s, vp.right, cy - 16.0 * s), pl.dim);
        p.text("Scanning Pictures, Screenshots & Camera Roll\u{2026}", &p.f.center, rect(vp.left, cy - 10.0 * s, vp.right, cy + 16.0 * s), pl.dim);
        return;
    }

    if filtered.is_empty() {
        let cy = (vp.top + vp.bottom) * 0.5;
        let msg = if v.gallery_tab == super::GalleryTab::Favorites {
            "No favorite photos yet. Hover any photo and click the heart icon."
        } else {
            "No photos found here yet. Open a picture or add a folder."
        };
        p.text("\u{E91B}", &p.f.big, rect(vp.left, cy - 94.0 * s, vp.right, cy - 28.0 * s), pl.dim);
        p.text(msg, &p.f.center, rect(vp.left + 20.0 * s, cy - 18.0 * s, vp.right - 20.0 * s, cy + 8.0 * s), pl.text);
        let mx = (vp.left + vp.right) * 0.5;
        let b1 = rect(mx - 122.0 * s, cy + 20.0 * s, mx - 6.0 * s, cy + 52.0 * s);
        p.fill(b1, 6.0 * s, acc);
        p.text("Open file", &p.f.center, b1, on_acc);
        v.hits.push((b1, Hit::Open));
        let b2 = rect(mx + 6.0 * s, cy + 20.0 * s, mx + 122.0 * s, cy + 52.0 * s);
        p.fill(b2, 6.0 * s, pl.bar);
        p.text("+ Add folder", &p.f.center, b2, pl.text);
        v.hits.push((b2, Hit::GalAddFolder));
        v.gallery_max_scroll = 0.0;
        return;
    }

    // Group by Month/Year when sorted by DateDesc (mobile + Windows 11 gallery feel).
    let mut sections: Vec<(String, Vec<usize>)> = Vec::new();
    if v.sort_mode == super::SortMode::DateDesc {
        for gi in filtered {
            let lbl = v.gallery_items[gi].month_label.clone();
            if sections.last().is_some_and(|(k, _)| k == &lbl) {
                if let Some((_, list)) = sections.last_mut() {
                    list.push(gi);
                }
            } else {
                sections.push((lbl, vec![gi]));
            }
        }
    } else {
        sections.push((String::new(), filtered));
    }

    let gap = 10.0 * s;
    let tile_target = v.gallery_tile_dip() * s;
    let cols = ((grid_w + gap) / tile_target).floor().clamp(2.0, 9.0) as usize;
    let cell = ((grid_w - gap * (cols - 1) as f32) / cols as f32).floor().max(80.0 * s);
    let hdr_h = 30.0 * s;

    // First pass: total height for scroll bounds.
    let mut total_h = pad;
    for (hdr, items) in &sections {
        if !hdr.is_empty() {
            total_h += hdr_h;
        }
        let rows = (items.len() + cols - 1) / cols;
        total_h += rows as f32 * (cell + gap) + 10.0 * s;
    }
    let vp_h = (vp.bottom - vp.top).max(1.0);
    v.gallery_max_scroll = (total_h - vp_h).max(0.0);
    v.gallery_scroll = v.gallery_scroll.clamp(0.0, v.gallery_max_scroll);

    let mut need_thumbs: Vec<String> = Vec::new();
    let (mx, my) = (v.mouse.0 as f32, v.mouse.1 as f32);

    // SAFETY: clipped inside viewport, popped immediately after grid loop.
    unsafe {
        p.rt.PushAxisAlignedClip(&vp, D2D1_ANTIALIAS_MODE_ALIASED);
    }

    let mut y = vp.top + pad - v.gallery_scroll;
    for (hdr, items) in &sections {
        if !hdr.is_empty() {
            if y + hdr_h >= vp.top - 10.0 * s && y <= vp.bottom + 10.0 * s {
                let title_hdr = format!("{hdr}  \u{00B7}  {}", items.len());
                p.text(&title_hdr, &p.f.title, rect(vp.left + pad, y, vp.right - pad, y + hdr_h - 4.0 * s), pl.text);
            }
            y += hdr_h;
        }
        for (slot, &gi) in items.iter().enumerate() {
            let r_idx = slot / cols;
            let c_idx = slot % cols;
            let tx = vp.left + pad + c_idx as f32 * (cell + gap);
            let ty = y + r_idx as f32 * (cell + gap);
            let tr = rect(tx, ty, tx + cell, ty + cell);

            let in_prefetch = tr.bottom >= vp.top - cell * 1.5 && tr.top <= vp.bottom + cell * 1.5;
            if in_prefetch && need_thumbs.len() < 40 {
                let path = &v.gallery_items[gi].path;
                if !v.thumb_bmps.contains_key(path)
                    && !v.gallery_thumbs_requested.contains(path)
                    && !v.gallery_thumbs_failed.contains(path)
                {
                    v.gallery_thumbs_requested.insert(path.clone());
                    need_thumbs.push(path.clone());
                }
            }

            if tr.bottom < vp.top || tr.top > vp.bottom {
                continue;
            }

            let path = v.gallery_items[gi].path.clone();
            let is_fav = v.favorites.contains(&path.trim().to_ascii_lowercase());
            let hovered_card = inside(&tr, mx, my) && my >= vp.top && my <= vp.bottom;

            // Card container.
            p.fill(tr, 8.0 * s, pl.bar);
            if let Some(tb) = v.thumb_bmps.get(&path) {
                let sz = unsafe { tb.GetSize() };
                let (sw, sh) = (sz.width.max(1.0), sz.height.max(1.0));
                if v.gallery_fit {
                    // Aspect-preserving Fit mode (uncropped preview inside tile).
                    let aw = (tr.right - tr.left - 8.0 * s).max(1.0);
                    let ah = (tr.bottom - tr.top - 8.0 * s).max(1.0);
                    let scale_fit = (aw / sw).min(ah / sh);
                    let dw = sw * scale_fit;
                    let dh = sh * scale_fit;
                    let dl = tr.left + ((tr.right - tr.left) - dw) * 0.5;
                    let dt = tr.top + ((tr.bottom - tr.top) - dh) * 0.5;
                    let dst = rect(dl, dt, dl + dw, dt + dh);
                    unsafe {
                        p.rt.DrawBitmap(tb, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                    }
                } else {
                    // Center-crop square (aspect fill) with sharp DPI-matched Fant thumbnail.
                    let side = sw.min(sh);
                    let sx = (sw - side) * 0.5;
                    let sy_c = (sh - side) * 0.5;
                    let src = rect(sx, sy_c, sx + side, sy_c + side);
                    let clip_r = rect(tr.left + 1.0, tr.top + 1.0, tr.right - 1.0, tr.bottom - 1.0);
                    unsafe {
                        p.rt.DrawBitmap(tb, Some(&clip_r), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, Some(&src));
                    }
                }
            } else {
                p.glyph('\u{E91B}', tr, pl.dim);
            }

            // Crisp hover border & bottom filename scrim.
            if hovered_card {
                unsafe {
                    p.br.SetColor(&acc);
                    p.rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: tr, radiusX: 8.0 * s, radiusY: 8.0 * s },
                        &p.br,
                        2.0 * s,
                        None,
                    );
                }
                let scrim = rect(tr.left, tr.bottom - 30.0 * s, tr.right, tr.bottom);
                p.fill(scrim, 0.0, rgba(0.0, 0.0, 0.0, 0.58));
                let fname = super::img::name_of(&path);
                p.text(
                    fname,
                    &p.f.dim,
                    rect(tr.left + 8.0 * s, scrim.top, tr.right - 34.0 * s, scrim.bottom),
                    gray(1.0),
                );
            }

            // Card click area (clipped to viewport).
            let vis_r = rect(tr.left, tr.top.max(vp.top), tr.right, tr.bottom.min(vp.bottom));
            if vis_r.bottom > vis_r.top {
                v.hits.push((vis_r, Hit::GalItem(gi)));
            }

            // Quick Favorite heart pill (always visible if favorited, or on card hover).
            if is_fav || hovered_card {
                let btn_s = 26.0 * s;
                let fav_r = rect(tr.right - btn_s - 6.0 * s, tr.top + 6.0 * s, tr.right - 6.0 * s, tr.top + 6.0 * s + btn_s);
                let fav_hot = v.hot == Some(Hit::GalFav(gi));
                p.fill(fav_r, btn_s * 0.5, rgba(0.0, 0.0, 0.0, if fav_hot { 0.72 } else { 0.52 }));
                p.glyph(
                    if is_fav { '\u{EB52}' } else { '\u{EB51}' },
                    fav_r,
                    if is_fav { rgba(0.96, 0.30, 0.38, 1.0) } else { gray(1.0) },
                );
                if fav_r.bottom > vp.top && fav_r.top < vp.bottom {
                    v.hits.push((fav_r, Hit::GalFav(gi)));
                }
            }

            // Quick Delete pill on hover (bottom-right).
            if hovered_card {
                let btn_s = 26.0 * s;
                let del_r = rect(tr.right - btn_s - 4.0 * s, tr.bottom - btn_s - 2.0 * s, tr.right - 4.0 * s, tr.bottom - 2.0 * s);
                let del_hot = v.hot == Some(Hit::GalDel(gi));
                if del_hot {
                    p.fill(del_r, 5.0 * s, rgba(0.85, 0.22, 0.26, 0.90));
                }
                p.glyph('\u{E74D}', del_r, gray(1.0));
                if del_r.bottom > vp.top && del_r.top < vp.bottom {
                    v.hits.push((del_r, Hit::GalDel(gi)));
                }
            }
        }
        let rows = (items.len() + cols - 1) / cols;
        y += rows as f32 * (cell + gap) + 10.0 * s;
    }

    unsafe {
        p.rt.PopAxisAlignedClip();
    }

    // Scrollbar thumb when content overflows.
    if v.gallery_max_scroll > 1.0 {
        let track_h = (vp_h - 12.0 * s).max(20.0);
        let thumb_h = (track_h * vp_h / total_h.max(vp_h)).clamp(28.0 * s, track_h);
        let thumb_y = vp.top + 6.0 * s + (track_h - thumb_h) * (v.gallery_scroll / v.gallery_max_scroll);
        p.fill(rect(cw - 8.0 * s, thumb_y, cw - 3.0 * s, thumb_y + thumb_h), 2.5 * s, pl.dim);
    }

    if !need_thumbs.is_empty() {
        super::img::enqueue_thumbs(v.h, need_thumbs);
    }
}

/// Top toolbar for built-in Windows 11 Photos-style Image Editor.
fn paint_editor_toolbar(p: &P, pl: &Pal, v: &mut View, cw: f32) {
    let s = v.scale;
    let acc = crate::aether_settings::ui::accent(v.dark);
    let on_acc = if v.dark { gray(0.05) } else { gray(1.0) };
    let top = 7.0 * s;
    let bot = (BAR - 7.0) * s;

    let cancel_r = rect(12.0 * s, top, 102.0 * s, bot);
    p.fill(cancel_r, 6.0 * s, if v.hot == Some(Hit::EditCancel) { pl.hover } else { pl.canvas });
    p.glyph('\u{E72B}', rect(cancel_r.left + 6.0 * s, cancel_r.top, cancel_r.left + 28.0 * s, cancel_r.bottom), pl.text);
    p.text("Cancel", &p.f.text, rect(cancel_r.left + 30.0 * s, cancel_r.top, cancel_r.right - 6.0 * s, cancel_r.bottom), pl.text);
    v.hits.push((cancel_r, Hit::EditCancel));

    let tabs = [
        (super::edit::EditTab::Crop, '\u{E7A8}', "Crop & Rotate", 124.0 * s),
        (super::edit::EditTab::Adjust, '\u{E9E9}', "Adjustment", 112.0 * s),
        (super::edit::EditTab::Filter, '\u{E790}', "Filter", 86.0 * s),
    ];
    let total_tw: f32 = tabs.iter().map(|t| t.3).sum::<f32>() + 12.0 * s;
    let mut tx = ((cw - total_tw) * 0.5).max(114.0 * s);
    for (tab, g, lbl, tw) in tabs {
        let r = rect(tx, top, tx + tw, bot);
        let active = v.edit_tab == tab;
        let hit = Hit::EditTab(tab);
        if active {
            p.fill(r, 6.0 * s, rgba(acc.r, acc.g, acc.b, 0.20));
            p.fill(rect(r.left + 12.0 * s, r.bottom - 2.5 * s, r.right - 12.0 * s, r.bottom), 1.0, acc);
        } else if v.hot == Some(hit) {
            p.fill(r, 6.0 * s, pl.hover);
        }
        p.glyph(g, rect(r.left + 6.0 * s, r.top, r.left + 26.0 * s, r.bottom), if active { acc } else { pl.text });
        p.text(lbl, &p.f.text, rect(r.left + 28.0 * s, r.top, r.right - 6.0 * s, r.bottom), if active { acc } else { pl.text });
        v.hits.push((r, hit));
        tx += tw + 6.0 * s;
    }

    let mut rx = cw - 12.0 * s;
    let save_w = 78.0 * s;
    let save_r = rect(rx - save_w, top, rx, bot);
    p.fill(save_r, 6.0 * s, acc);
    p.text("Save", &p.f.center, save_r, on_acc);
    v.hits.push((save_r, Hit::EditSave));
    rx = save_r.left - 8.0 * s;

    let copy_w = 104.0 * s;
    let copy_r = rect(rx - copy_w, top, rx, bot);
    p.fill(copy_r, 6.0 * s, if v.hot == Some(Hit::EditSaveCopy) { pl.hover } else { pl.canvas });
    p.text("Save a copy", &p.f.center, copy_r, pl.text);
    v.hits.push((copy_r, Hit::EditSaveCopy));
    rx = copy_r.left - 8.0 * s;

    let reset_w = 68.0 * s;
    if rx - reset_w > tx + 8.0 * s {
        let reset_r = rect(rx - reset_w, top, rx, bot);
        p.fill(reset_r, 6.0 * s, if v.hot == Some(Hit::EditReset) { pl.hover } else { pl.canvas });
        p.text("Reset", &p.f.center, reset_r, if v.edit_params.is_dirty() { pl.text } else { pl.dim });
        v.hits.push((reset_r, Hit::EditReset));
    }
}

/// Right inspector sidebar for Windows 11 Photos-style Image Editor.
fn paint_editor_panel(p: &P, pl: &Pal, v: &mut View, cw: f32, ch: f32) {
    let s = v.scale;
    let top = BAR * s;
    let l = cw - EDIT_PANEL_W * s;
    let acc = crate::aether_settings::ui::accent(v.dark);
    let panel_vp = rect(l + 1.0, top, cw, ch);

    p.fill(rect(l, top, cw, ch), 0.0, pl.bar);
    p.fill(rect(l, top, l + 1.0, ch), 0.0, pl.line);

    let vp_h = (ch - top).max(1.0);
    let total_h = match v.edit_tab {
        super::edit::EditTab::Crop => 360.0 * s,
        super::edit::EditTab::Adjust => 56.0 * s + super::edit::ADJUST_ROWS.len() as f32 * 58.0 * s + 24.0 * s,
        super::edit::EditTab::Filter => 56.0 * s + 5.0 * 66.0 * s + 84.0 * s,
    };
    v.edit_panel_max_scroll = (total_h - vp_h).max(0.0);
    v.edit_panel_scroll = v.edit_panel_scroll.clamp(0.0, v.edit_panel_max_scroll);

    unsafe {
        p.rt.PushAxisAlignedClip(&panel_vp, D2D1_ANTIALIAS_MODE_ALIASED);
    }

    let pad = 16.0 * s;
    let x0 = l + pad;
    let x1 = cw - pad - 4.0 * s;
    let mut y = top + 14.0 * s - v.edit_panel_scroll;

    match v.edit_tab {
        super::edit::EditTab::Crop => {
            p.text("Transform", &p.f.title, rect(x0, y, x1, y + 24.0 * s), pl.text);
            y += 32.0 * s;
            let bw = ((x1 - x0) - 12.0 * s) / 3.0;
            let bh = 44.0 * s;
            let btns = [
                (Hit::EditRotate, '\u{E7AD}', "Rotate"),
                (Hit::EditFlipH, '\u{E8AC}', "Flip H"),
                (Hit::EditFlipV, '\u{E8AB}', "Flip V"),
            ];
            for (i, (hit, g, lbl)) in btns.iter().enumerate() {
                let bx = x0 + i as f32 * (bw + 6.0 * s);
                let br = rect(bx, y, bx + bw, y + bh);
                let on = (*hit == Hit::EditFlipH && v.edit_params.flip_h) || (*hit == Hit::EditFlipV && v.edit_params.flip_v);
                p.fill(br, 7.0 * s, if on { rgba(acc.r, acc.g, acc.b, 0.22) } else if v.hot == Some(*hit) { pl.hover } else { pl.canvas });
                p.glyph(*g, rect(br.left, br.top + 3.0 * s, br.right, br.top + 24.0 * s), if on { acc } else { pl.text });
                p.text(lbl, &p.f.center, rect(br.left, br.top + 22.0 * s, br.right, br.bottom - 2.0 * s), if on { acc } else { pl.dim });
                v.hits.push((br, *hit));
            }
            y += bh + 20.0 * s;

            p.text("Aspect ratio", &p.f.title, rect(x0, y, x1, y + 24.0 * s), pl.text);
            y += 30.0 * s;
            let pw = ((x1 - x0) - 8.0 * s) * 0.5;
            let ph = 34.0 * s;
            for (idx, (name, _)) in super::edit::CROP_PRESETS.iter().enumerate() {
                let col = idx % 2;
                let row = idx / 2;
                let px = x0 + col as f32 * (pw + 8.0 * s);
                let py = y + row as f32 * (ph + 8.0 * s);
                let pr = rect(px, py, px + pw, py + ph);
                let hit = Hit::EditCropPreset(idx);
                let active = v.edit_params.crop_preset == idx;
                p.fill(pr, 6.0 * s, if active { rgba(acc.r, acc.g, acc.b, 0.22) } else if v.hot == Some(hit) { pl.hover } else { pl.canvas });
                if active {
                    unsafe {
                        p.br.SetColor(&acc);
                        p.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pr, radiusX: 6.0 * s, radiusY: 6.0 * s }, &p.br, 1.5 * s, None);
                    }
                }
                p.text(name, &p.f.center, pr, if active { acc } else { pl.text });
                v.hits.push((pr, hit));
            }
            let rows = (super::edit::CROP_PRESETS.len() + 1) / 2;
            y += rows as f32 * (ph + 8.0 * s) + 14.0 * s;
            p.text(
                "Tip: Drag any white edge or corner handle to crop vertically, horizontally, or diagonally, or drag inside to move.",
                &p.f.wrap,
                rect(x0, y, x1, y + 60.0 * s),
                pl.dim,
            );
        }
        super::edit::EditTab::Adjust => {
            p.text("Light & Color", &p.f.title, rect(x0, y, x1, y + 24.0 * s), pl.text);
            y += 34.0 * s;
            for &(key, name, min_v, max_v) in super::edit::ADJUST_ROWS {
                draw_editor_slider(p, pl, v, acc, x0, x1, y, top, ch, key, name, min_v, max_v);
                y += 58.0 * s;
            }
        }
        super::edit::EditTab::Filter => {
            p.text("Filters", &p.f.title, rect(x0, y, x1, y + 24.0 * s), pl.text);
            y += 32.0 * s;
            let cw_f = ((x1 - x0) - 8.0 * s) * 0.5;
            let ch_f = 56.0 * s;
            let swatches = [
                rgba(0.45, 0.52, 0.62, 1.0),
                rgba(0.28, 0.62, 0.92, 1.0),
                rgba(0.95, 0.36, 0.44, 1.0),
                rgba(0.92, 0.62, 0.24, 1.0),
                rgba(0.24, 0.64, 0.86, 1.0),
                rgba(0.56, 0.58, 0.62, 1.0),
                rgba(0.68, 0.52, 0.36, 1.0),
                rgba(0.50, 0.50, 0.50, 1.0),
                rgba(0.22, 0.22, 0.24, 1.0),
                rgba(0.32, 0.34, 0.48, 1.0),
            ];
            for (idx, &name) in super::edit::FILTER_NAMES.iter().enumerate() {
                let col = idx % 2;
                let row = idx / 2;
                let fx = x0 + col as f32 * (cw_f + 8.0 * s);
                let fy = y + row as f32 * (ch_f + 8.0 * s);
                let fr = rect(fx, fy, fx + cw_f, fy + ch_f);
                let hit = Hit::EditFilter(idx);
                let active = v.edit_params.filter == idx;
                p.fill(fr, 7.0 * s, if active { rgba(acc.r, acc.g, acc.b, 0.20) } else if v.hot == Some(hit) { pl.hover } else { pl.canvas });
                let sw = rect(fr.left + 8.0 * s, fr.top + 8.0 * s, fr.right - 8.0 * s, fr.top + 26.0 * s);
                p.fill(sw, 4.0 * s, swatches[idx % swatches.len()]);
                if active {
                    unsafe {
                        p.br.SetColor(&acc);
                        p.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fr, radiusX: 7.0 * s, radiusY: 7.0 * s }, &p.br, 1.8 * s, None);
                    }
                }
                p.text(name, &p.f.center, rect(fr.left + 4.0 * s, fr.top + 28.0 * s, fr.right - 4.0 * s, fr.bottom - 4.0 * s), if active { acc } else { pl.text });
                let vr = rect(fr.left, fr.top.max(top), fr.right, fr.bottom.min(ch));
                if vr.bottom > vr.top {
                    v.hits.push((vr, hit));
                }
            }
            let rows = (super::edit::FILTER_NAMES.len() + 1) / 2;
            y += rows as f32 * (ch_f + 8.0 * s) + 14.0 * s;
            draw_editor_slider(
                p,
                pl,
                v,
                acc,
                x0,
                x1,
                y,
                top,
                ch,
                super::edit::AdjustKey::FilterIntensity,
                "Filter intensity",
                0,
                100,
            );
        }
    }

    unsafe {
        p.rt.PopAxisAlignedClip();
    }

    if v.edit_panel_max_scroll > 1.0 {
        let track_h = (vp_h - 12.0 * s).max(20.0);
        let thumb_h = (track_h * vp_h / total_h.max(vp_h)).clamp(24.0 * s, track_h);
        let thumb_y = top + 6.0 * s + (track_h - thumb_h) * (v.edit_panel_scroll / v.edit_panel_max_scroll);
        p.fill(rect(cw - 6.0 * s, thumb_y, cw - 2.0 * s, thumb_y + thumb_h), 2.0 * s, pl.dim);
    }
}

fn draw_editor_slider(
    p: &P,
    pl: &Pal,
    v: &mut View,
    acc: D2D1_COLOR_F,
    x0: f32,
    x1: f32,
    y: f32,
    clip_top: f32,
    clip_bot: f32,
    key: super::edit::AdjustKey,
    name: &str,
    min_v: i32,
    max_v: i32,
) {
    let s = v.scale;
    if y + 52.0 * s < clip_top || y > clip_bot {
        return;
    }
    let val = v.edit_params.get(key);
    p.text(name, &p.f.text, rect(x0, y, x1 - 46.0 * s, y + 20.0 * s), pl.text);

    let val_r = rect(x1 - 46.0 * s, y, x1, y + 20.0 * s);
    let val_hit = Hit::EditSliderReset(key);
    if v.hot == Some(val_hit) {
        p.fill(val_r, 4.0 * s, pl.hover);
    }
    let vs = format!("{val}");
    p.text(&vs, &p.f.center, val_r, if val != 0 { acc } else { pl.dim });
    if val_r.bottom > clip_top && val_r.top < clip_bot {
        v.hits.push((val_r, val_hit));
    }

    let track_r = rect(x0 + 4.0 * s, y + 30.0 * s, x1 - 4.0 * s, y + 34.0 * s);
    let hit_r = rect(x0, y + 21.0 * s, x1, y + 45.0 * s);
    p.fill(track_r, 2.0 * s, pl.line);

    let span = (max_v - min_v).max(1) as f32;
    let frac = ((val - min_v) as f32 / span).clamp(0.0, 1.0);
    let tw = (track_r.right - track_r.left).max(1.0);
    let kx = track_r.left + tw * frac;
    let zero_x = if min_v < 0 {
        track_r.left + tw * ((-min_v) as f32 / span)
    } else {
        track_r.left
    };
    p.fill(rect(zero_x.min(kx), track_r.top, zero_x.max(kx), track_r.bottom), 2.0 * s, acc);

    let kr = if v.hot == Some(Hit::EditSlider(key)) || v.edit_drag_slider.is_some_and(|(k, ..)| k == key) {
        8.0 * s
    } else {
        6.5 * s
    };
    let ky = (track_r.top + track_r.bottom) * 0.5;
    p.fill(rect(kx - kr, ky - kr, kx + kr, ky + kr), kr, acc);
    p.fill(rect(kx - kr * 0.45, ky - kr * 0.45, kx + kr * 0.45, ky + kr * 0.45), kr * 0.45, gray(1.0));

    let vr = rect(hit_r.left, hit_r.top.max(clip_top), hit_r.right, hit_r.bottom.min(clip_bot));
    if vr.bottom > vr.top {
        v.hits.push((vr, Hit::EditSlider(key)));
    }
}
