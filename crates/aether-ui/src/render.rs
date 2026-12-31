//! Unified Direct2D `ID2D1RenderTarget` rendering engine for `aether-ui`.
//!
//! Supports three surfaces through one identical [`DrawCtx`] API:
//! 1. `HwndTarget` (`ID2D1HwndRenderTarget`, Hardware GPU) — default for Store v2, Photos v2, Settings.
//! 2. `ExternalTarget` (`ID2D1RenderTarget`, e.g. Media Player's `ID2D1DeviceContext` over D3D11 video).
//! 3. `MemoryTarget` (`ID2D1DCRenderTarget`, Software) — headless unit & layout verification tests.
//!
//! Handles both `SIZE_MINIMIZED` lazy teardown and `D2DERR_RECREATE_TARGET` GPU recovery through
//! one safe `drop_gpu_resources()` path (never calling `SetProcessWorkingSetSize(-1, -1)`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use windows::core::{w, Interface};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1LinearGradientBrush, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_BITMAP_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LAYER_PARAMETERS, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1_WINDOW_STATE_OCCLUDED,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::System::Com::CoFreeUnusedLibraries;
use windows_numerics::{Matrix3x2, Vector2};

use crate::icons::{draw_icon, IconId};
use crate::layout::Rect;
use crate::theme::ThemeTokens;

/// Direct2D target-loss HRESULT (`D2DERR_RECREATE_TARGET`).
pub const D2DERR_RECREATE_TARGET: i32 = 0x8899_000Cu32 as i32;

/// Normalized RGBA color (`0.0..=1.0`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: 1.0,
        }
    }

    pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: a.clamp(0.0, 1.0),
        }
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a: a.clamp(0.0, 1.0), ..self }
    }

    /// This color on top of another one that is not transparent.
    pub fn over(self, under: Self) -> Self {
        let mix = |t: f32, u: f32| t * self.a + u * (1.0 - self.a);
        Self::new(mix(self.r, under.r), mix(self.g, under.g), mix(self.b, under.b), 1.0)
    }

    pub fn to_d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.r, g: self.g, b: self.b, a: self.a }
    }

    fn quantize(self) -> [u8; 4] {
        [
            (self.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// Compact font specification used as cache key inside [`DrawCtx`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontSpec {
    /// Size in tenths of a DIP (e.g. `135` = `13.5` DIP).
    pub size_tenths: u16,
    /// DirectWrite font weight (`400` normal, `500` medium, `600` semibold, `700` bold).
    pub weight: u16,
    pub align: TextAlign,
    pub wrap: bool,
    pub vcenter: bool,
}

impl FontSpec {
    pub const fn body() -> Self {
        Self { size_tenths: 135, weight: 400, align: TextAlign::Left, wrap: false, vcenter: true }
    }

    pub const fn body_semi() -> Self {
        Self { size_tenths: 135, weight: 600, align: TextAlign::Left, wrap: false, vcenter: true }
    }

    pub const fn small() -> Self {
        Self { size_tenths: 115, weight: 400, align: TextAlign::Left, wrap: false, vcenter: true }
    }

    pub const fn caption() -> Self {
        Self { size_tenths: 110, weight: 600, align: TextAlign::Left, wrap: false, vcenter: true }
    }

    pub const fn heading() -> Self {
        Self { size_tenths: 185, weight: 600, align: TextAlign::Left, wrap: false, vcenter: true }
    }

    pub const fn hero() -> Self {
        Self { size_tenths: 240, weight: 700, align: TextAlign::Left, wrap: false, vcenter: true }
    }

    pub const fn aligned(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    pub const fn wrapped(mut self) -> Self {
        self.wrap = true;
        self.vcenter = false;
        self
    }
}

struct CachedLayout {
    layout: IDWriteTextLayout,
    last_frame: u32,
}

struct CachedBitmap {
    bmp: ID2D1Bitmap,
    last_frame: u32,
}

/// Per-frame Direct2D drawing context operating in DIP coordinates.
pub struct DrawCtx {
    rt: ID2D1RenderTarget,
    dw: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    pub scale: f32,
    pub target_id: u32,
    frame: Cell<u32>,
    formats: RefCell<HashMap<FontSpec, IDWriteTextFormat>>,
    layouts: RefCell<HashMap<(String, FontSpec, i32, i32), CachedLayout>>,
    gradients: RefCell<HashMap<[u8; 8], ID2D1LinearGradientBrush>>,
    bitmaps: RefCell<HashMap<u64, CachedBitmap>>,
}

impl DrawCtx {
    fn from_target(rt: ID2D1RenderTarget, dw: IDWriteFactory, scale: f32, target_id: u32) -> Option<Self> {
        let scale = scale.clamp(1.0, 4.0);
        // SAFETY: `rt` is a live Direct2D render target owned on the UI thread.
        let brush = unsafe {
            rt.SetDpi(96.0 * scale, 96.0 * scale);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.CreateSolidColorBrush(&Color::TRANSPARENT.to_d2d(), None).ok()?
        };
        Some(Self {
            rt,
            dw,
            brush,
            scale,
            target_id,
            frame: Cell::new(0),
            formats: RefCell::new(HashMap::new()),
            layouts: RefCell::new(HashMap::new()),
            gradients: RefCell::new(HashMap::new()),
            bitmaps: RefCell::new(HashMap::new()),
        })
    }

    /// Access the underlying `ID2D1RenderTarget` for advanced custom drawing (e.g. video frame).
    pub fn raw_target(&self) -> &ID2D1RenderTarget {
        &self.rt
    }

    /// Wrap an external `ID2D1RenderTarget` (e.g. Media Player's `ID2D1DeviceContext`) so it
    /// can render all `aether-ui` widgets seamlessly on top of hardware video.
    pub fn wrap_external(rt: ID2D1RenderTarget, scale: f32, target_id: u32) -> Option<Self> {
        // SAFETY: shared DirectWrite factory.
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
        Self::from_target(rt, dw, scale, target_id)
    }

    pub fn set_scale(&mut self, scale: f32) {
        let scale = scale.clamp(1.0, 4.0);
        if (self.scale - scale).abs() > 0.001 {
            self.scale = scale;
            // SAFETY: live UI-thread render target.
            unsafe { self.rt.SetDpi(96.0 * scale, 96.0 * scale) };
        }
    }

    pub fn begin_frame(&self) {
        self.frame.set(self.frame.get().wrapping_add(1));
        // SAFETY: balanced with `end_frame`.
        unsafe {
            self.rt.BeginDraw();
            self.rt.SetTransform(&Matrix3x2::identity());
        }
    }

    /// End frame and return `Ok(())` or `Err(hresult)` (`D2DERR_RECREATE_TARGET` triggers rebuild).
    pub fn end_frame(&self) -> Result<(), i32> {
        let now = self.frame.get();
        if now.is_multiple_of(240) {
            self.layouts
                .borrow_mut()
                .retain(|_, v| now.wrapping_sub(v.last_frame) < 240);
            self.bitmaps
                .borrow_mut()
                .retain(|_, v| now.wrapping_sub(v.last_frame) < 240);
            let mut g = self.gradients.borrow_mut();
            if g.len() > 64 {
                g.clear();
            }
        }
        // SAFETY: paired with `begin_frame`.
        unsafe { self.rt.EndDraw(None, None) }.map_err(|e| e.code().0)
    }

    fn brush_color(&self, c: Color) -> &ID2D1SolidColorBrush {
        // SAFETY: single-threaded solid color brush owned by self.
        unsafe { self.brush.SetColor(&c.to_d2d()) };
        &self.brush
    }

    pub fn draw_indigo_mica_bg(&self, bounds: Rect, theme: &ThemeTokens) {
        self.fill_gradient_v(bounds, 0.0, theme.bg_top, theme.bg_bottom);
        // Subtle radial-like top-right indigo ambient wash matching Settings & all 4 mockups.
        let glow = if theme.dark {
            theme.accent.with_alpha(0.08)
        } else {
            theme.accent.with_alpha(0.05)
        };
        let top_band = Rect::new(bounds.x, bounds.y, bounds.w, (bounds.h * 0.42).max(160.0));
        self.fill_gradient_v(top_band, 0.0, glow, Color::TRANSPARENT);
    }

    pub fn fill_rect(&self, r: Rect, c: Color) {
        if c.a <= 0.0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        // SAFETY: live render target & brush.
        unsafe { self.rt.FillRectangle(&r.to_d2d(), self.brush_color(c)) };
    }

    pub fn fill_rounded(&self, r: Rect, radius: f32, c: Color) {
        if c.a <= 0.0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let rad = radius.min(r.w * 0.5).min(r.h * 0.5);
        // SAFETY: live render target & brush.
        unsafe {
            if rad <= 0.0 {
                self.rt.FillRectangle(&r.to_d2d(), self.brush_color(c));
            } else {
                let rr = D2D1_ROUNDED_RECT { rect: r.to_d2d(), radiusX: rad, radiusY: rad };
                self.rt.FillRoundedRectangle(&rr, self.brush_color(c));
            }
        }
    }

    pub fn stroke_rounded(&self, r: Rect, radius: f32, c: Color, width: f32) {
        if c.a <= 0.0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let rad = radius.min(r.w * 0.5).min(r.h * 0.5);
        let w = width.max(1.0 / self.scale);
        let rr = D2D1_ROUNDED_RECT { rect: r.to_d2d(), radiusX: rad, radiusY: rad };
        // SAFETY: live render target & brush.
        unsafe { self.rt.DrawRoundedRectangle(&rr, self.brush_color(c), w, None) };
    }

    pub fn fill_gradient_h(&self, r: Rect, radius: f32, a: Color, b: Color) {
        self.fill_gradient(r, radius, a, b, true);
    }

    pub fn fill_gradient_v(&self, r: Rect, radius: f32, a: Color, b: Color) {
        self.fill_gradient(r, radius, a, b, false);
    }

    fn fill_gradient(&self, r: Rect, radius: f32, a: Color, b: Color, horizontal: bool) {
        if (a.a <= 0.0 && b.a <= 0.0) || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let qa = a.quantize();
        let qb = b.quantize();
        let key = [qa[0], qa[1], qa[2], qa[3], qb[0], qb[1], qb[2], qb[3]];
        let mut cache = self.gradients.borrow_mut();
        if cache.len() > 256 {
            cache.clear();
        }
        if let std::collections::hash_map::Entry::Vacant(slot) = cache.entry(key) {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: a.to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: b.to_d2d() },
            ];
            // SAFETY: target-owned gradient brush; fall back cleanly on device-lost without panicking.
            let created = unsafe {
                self.rt
                    .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .ok()
                    .and_then(|col| {
                        self.rt
                            .CreateLinearGradientBrush(
                                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default(),
                                None,
                                &col,
                            )
                            .ok()
                    })
            };
            match created {
                Some(b) => {
                    slot.insert(b);
                }
                None => {
                    drop(cache);
                    self.fill_rounded(r, radius, a);
                    return;
                }
            }
        }
        let Some(brush) = cache.get(&key) else {
            return;
        };
        let rad = radius.min(r.w * 0.5).min(r.h * 0.5);
        // SAFETY: `brush` is borrowed from `cache` for the duration of the draw call.
        unsafe {
            if horizontal {
                brush.SetStartPoint(Vector2 { X: r.x, Y: r.y });
                brush.SetEndPoint(Vector2 { X: r.right(), Y: r.y });
            } else {
                brush.SetStartPoint(Vector2 { X: r.x, Y: r.y });
                brush.SetEndPoint(Vector2 { X: r.x, Y: r.bottom() });
            }
            if rad <= 0.0 {
                self.rt.FillRectangle(&r.to_d2d(), brush);
            } else {
                let rr = D2D1_ROUNDED_RECT { rect: r.to_d2d(), radiusX: rad, radiusY: rad };
                self.rt.FillRoundedRectangle(&rr, brush);
            }
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, radius: f32, c: Color) {
        if c.a <= 0.0 || radius <= 0.0 {
            return;
        }
        let el = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: radius, radiusY: radius };
        // SAFETY: live render target & brush.
        unsafe { self.rt.FillEllipse(&el, self.brush_color(c)) };
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, radius: f32, c: Color, width: f32) {
        if c.a <= 0.0 || radius <= 0.0 {
            return;
        }
        let el = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: radius, radiusY: radius };
        // SAFETY: live render target & brush.
        unsafe { self.rt.DrawEllipse(&el, self.brush_color(c), width.max(1.0 / self.scale), None) };
    }

    pub fn draw_line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, width: f32) {
        if c.a <= 0.0 {
            return;
        }
        // SAFETY: live render target & brush.
        unsafe {
            self.rt.DrawLine(
                Vector2 { X: x0, Y: y0 },
                Vector2 { X: x1, Y: y1 },
                self.brush_color(c),
                width.max(1.0 / self.scale),
                None,
            );
        }
    }

    pub fn draw_icon(&self, icon: IconId, r: Rect, c: Color) {
        draw_icon(self, icon, r, c);
    }

    /// The frame around what the keyboard would use, after everything else. `at` is what `uia::offer` answered.
    pub fn focus_ring(&self, at: aether_core::uia::Area) {
        crate::focus::draw_focus_frame_d2d(&self.rt, &self.brush, at, 1.0);
    }

    pub fn clipped(&self, r: Rect, draw: impl FnOnce()) {
        // SAFETY: push/pop balanced unconditionally.
        unsafe {
            self.rt
                .PushAxisAlignedClip(&r.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            draw();
            self.rt.PopAxisAlignedClip();
        }
    }

    pub fn faded(&self, r: Rect, opacity: f32, draw: impl FnOnce()) {
        if opacity >= 0.995 {
            draw();
            return;
        }
        let params = D2D1_LAYER_PARAMETERS {
            contentBounds: r.to_d2d(),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: opacity.clamp(0.0, 1.0),
            ..Default::default()
        };
        // SAFETY: push/pop balanced unconditionally.
        unsafe {
            self.rt.PushLayer(&params, None);
            draw();
            self.rt.PopLayer();
        }
    }

    fn format(&self, spec: FontSpec) -> Option<IDWriteTextFormat> {
        if let Some(f) = self.formats.borrow().get(&spec) {
            return Some(f.clone());
        }
        // SAFETY: DirectWrite factory call with static font family name.
        let fmt = unsafe {
            let f = self
                .dw
                .CreateTextFormat(
                    w!("Segoe UI Variable Text"),
                    None,
                    DWRITE_FONT_WEIGHT(i32::from(spec.weight)),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    f32::from(spec.size_tenths) * 0.1,
                    w!(""),
                )
                .ok()?;
            f.SetTextAlignment(match spec.align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })
            .ok()?;
            f.SetParagraphAlignment(if spec.vcenter {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            })
            .ok()?;
            f.SetWordWrapping(if spec.wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })
            .ok()?;
            if !spec.wrap {
                if let Ok(sign) = self.dw.CreateEllipsisTrimmingSign(&f) {
                    let trim = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    };
                    let _ = f.SetTrimming(&trim, &sign);
                }
            }
            f
        };
        self.formats.borrow_mut().insert(spec, fmt.clone());
        Some(fmt)
    }

    pub fn draw_text(&self, text: &str, r: Rect, spec: FontSpec, c: Color) {
        if text.is_empty() || c.a <= 0.0 || r.w <= 1.0 || r.h <= 1.0 {
            return;
        }
        aether_core::uia::wrote(text, [r.x, r.y, r.right(), r.bottom()]);
        let now = self.frame.get();
        let qw = r.w.round() as i32;
        let qh = r.h.round() as i32;
        let key = (text.to_string(), spec, qw, qh);
        let layout = {
            let mut cache = self.layouts.borrow_mut();
            if let Some(hit) = cache.get_mut(&key) {
                hit.last_frame = now;
                hit.layout.clone()
            } else {
                let Some(fmt) = self.format(spec) else { return };
                let utf16: Vec<u16> = text.encode_utf16().collect();
                // SAFETY: `utf16` lives for the CreateTextLayout call.
                let Ok(l) = (unsafe { self.dw.CreateTextLayout(&utf16, &fmt, r.w, r.h) }) else {
                    return;
                };
                if cache.len() > 512 {
                    cache.clear();
                }
                cache.insert(key, CachedLayout { layout: l.clone(), last_frame: now });
                l
            }
        };
        // SAFETY: live render target, cached layout, and owned brush.
        unsafe {
            self.rt.DrawTextLayout(
                Vector2 { X: r.x, Y: r.y },
                &layout,
                self.brush_color(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    /// Measure single-line width in DIP for pill/button sizing.
    pub fn measure_text_width(&self, text: &str, spec: FontSpec) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let Some(fmt) = self.format(spec) else {
            return text.len() as f32 * (f32::from(spec.size_tenths) * 0.06);
        };
        let utf16: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: DirectWrite metrics query.
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&utf16, &fmt, 4096.0, 256.0) else {
                return 0.0;
            };
            let mut m = Default::default();
            if l.GetMetrics(&mut m).is_ok() {
                m.widthIncludingTrailingWhitespace
            } else {
                0.0
            }
        }
    }

    /// Upload (cached by `cache_key`) and draw a premultiplied BGRA8 image into `dest`.
    pub fn draw_bgra_cached(
        &self,
        cache_key: u64,
        w: u32,
        h: u32,
        bgra: &[u8],
        dest: Rect,
        crisp_nearest: bool,
    ) {
        if w == 0 || h == 0 || bgra.len() < (w as usize * h as usize * 4) {
            return;
        }
        let now = self.frame.get();
        let bmp = {
            let mut cache = self.bitmaps.borrow_mut();
            if let Some(hit) = cache.get_mut(&cache_key) {
                hit.last_frame = now;
                hit.bmp.clone()
            } else {
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                // SAFETY: `bgra` length verified above for `w * h * 4` bytes.
                let Ok(b) = (unsafe {
                    self.rt.CreateBitmap(
                        D2D_SIZE_U { width: w, height: h },
                        Some(bgra.as_ptr().cast()),
                        w * 4,
                        &props,
                    )
                }) else {
                    return;
                };
                if cache.len() > 256 {
                    cache.clear();
                }
                cache.insert(cache_key, CachedBitmap { bmp: b.clone(), last_frame: now });
                b
            }
        };
        let mode = if crisp_nearest {
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        } else {
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
        };
        // SAFETY: live bitmap created on this render target.
        unsafe {
            self.rt.DrawBitmap(&bmp, Some(&dest.to_d2d()), 1.0, mode, None);
        }
    }
}

/// Owns the Direct2D factory + `ID2D1HwndRenderTarget` with automatic GPU->Software fallback
/// (on `CreateHwndRenderTarget` failure, `AETHER_SOFT=1`, or repeated startup GPU crash probe)
/// and safe lazy teardown.
pub struct UiSurface {
    factory: ID2D1Factory,
    dw: IDWriteFactory,
    hwnd_rt: Option<ID2D1HwndRenderTarget>,
    ctx: Option<DrawCtx>,
    px_size: (u32, u32),
    scale: f32,
    next_id: u32,
    force_software: bool,
    first_paint_done: bool,
    probe_path: Option<PathBuf>,
    sticky_soft_path: Option<PathBuf>,
}

fn sanitize_app_key(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(48));
    for ch in raw.chars() {
        if out.len() >= 48 {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "app".into()
    } else {
        out
    }
}

fn gpu_state_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("AetherRS").join("gpu_state");
        if std::fs::create_dir_all(&p).is_ok() {
            return p;
        }
    }
    let p = std::env::temp_dir().join("AetherRS").join("gpu_state");
    let _ = std::fs::create_dir_all(&p);
    p
}

/// Evaluate `AETHER_SOFT` and per-app startup crash-probe files inside `dir`.
/// Returns `true` when the surface should run in software Direct2D mode.
fn resolve_software_mode(dir: &Path, key: &str, env_soft: Option<&str>) -> (bool, PathBuf, PathBuf) {
    let probe = dir.join(format!("gpu_probe_{key}.flag"));
    let sticky = dir.join(format!("gpu_soft_{key}.flag"));
    if let Some(v) = env_soft {
        let v = v.trim();
        if v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("off") {
            let _ = std::fs::remove_file(&probe);
            let _ = std::fs::remove_file(&sticky);
            return (false, probe, sticky);
        }
        if v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on") {
            let _ = std::fs::remove_file(&probe);
            return (true, probe, sticky);
        }
    }
    if sticky.is_file() {
        let _ = std::fs::remove_file(&probe);
        return (true, probe, sticky);
    }
    if probe.is_file() {
        // Previous launch exited/crashed between GPU init and first successful frame!
        let _ = std::fs::remove_file(&probe);
        let _ = std::fs::write(&sticky, b"auto-fallback: previous GPU startup did not finish first paint\n");
        aether_core::log::log(&format!(
            "aether-ui: detected interrupted GPU startup for '{key}'; switching to software Direct2D fallback"
        ));
        return (true, probe, sticky);
    }
    (false, probe, sticky)
}

impl UiSurface {
    pub fn new() -> Option<Self> {
        Self::new_for_app("default")
    }

    pub fn new_for_app(app_key: &str) -> Option<Self> {
        let key = sanitize_app_key(app_key);
        let dir = gpu_state_dir();
        let env_soft = std::env::var("AETHER_SOFT").ok();
        let (force_software, probe_path, sticky_soft_path) =
            resolve_software_mode(&dir, &key, env_soft.as_deref());
        // SAFETY: single-threaded D2D factory and shared DirectWrite factory on UI thread.
        unsafe {
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            Some(Self {
                factory,
                dw,
                hwnd_rt: None,
                ctx: None,
                px_size: (0, 0),
                scale: 1.0,
                next_id: 1,
                force_software,
                first_paint_done: false,
                probe_path: Some(probe_path),
                sticky_soft_path: Some(sticky_soft_path),
            })
        }
    }

    pub fn is_software(&self) -> bool {
        self.force_software
    }

    /// Call immediately after the first `dc.end_frame().is_ok()` to clear the startup crash probe.
    pub fn mark_first_paint_ok(&mut self) {
        if !self.first_paint_done {
            self.first_paint_done = true;
            if let Some(p) = &self.probe_path {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    fn create_hwnd_target(
        &self,
        hwnd: HWND,
        w_px: u32,
        h_px: u32,
        software: bool,
    ) -> windows::core::Result<ID2D1HwndRenderTarget> {
        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: if software {
                D2D1_RENDER_TARGET_TYPE_SOFTWARE
            } else {
                D2D1_RENDER_TARGET_TYPE_DEFAULT
            },
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U { width: w_px, height: h_px },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        // SAFETY: `hwnd` is owned by the UI thread.
        unsafe { self.factory.CreateHwndRenderTarget(&rt_props, &hwnd_props) }
    }

    /// Ensure the `ID2D1HwndRenderTarget` exists and matches `(w_px, h_px)` at `scale`,
    /// automatically falling back to software Direct2D if hardware target creation fails.
    pub fn ensure_hwnd(&mut self, hwnd: HWND, w_px: u32, h_px: u32, scale: f32) -> Option<&mut DrawCtx> {
        let (w_px, h_px) = (w_px.max(1), h_px.max(1));
        if self.ctx.is_none() {
            if !self.force_software && !self.first_paint_done {
                if let Some(p) = &self.probe_path {
                    let _ = std::fs::write(p, b"gpu-init\n");
                }
            }
            let hrt = match self.create_hwnd_target(hwnd, w_px, h_px, self.force_software) {
                Ok(t) => t,
                Err(e) if !self.force_software => {
                    aether_core::log::log(&format!(
                        "aether-ui: hardware CreateHwndRenderTarget failed ({e}); falling back to software Direct2D"
                    ));
                    self.force_software = true;
                    if let Some(p) = &self.probe_path {
                        let _ = std::fs::remove_file(p);
                    }
                    if let Some(s) = &self.sticky_soft_path {
                        let _ = std::fs::write(s, b"auto-fallback: CreateHwndRenderTarget failed\n");
                    }
                    self.create_hwnd_target(hwnd, w_px, h_px, true).ok()?
                }
                Err(_) => return None,
            };
            let rt: ID2D1RenderTarget = hrt.cast().ok()?;
            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1);
            self.ctx = DrawCtx::from_target(rt, self.dw.clone(), scale, id);
            self.hwnd_rt = Some(hrt);
            self.px_size = (w_px, h_px);
            self.scale = scale;
        } else {
            if self.px_size != (w_px, h_px) {
                let sz = D2D_SIZE_U { width: w_px, height: h_px };
                // SAFETY: called outside BeginDraw/EndDraw.
                let ok = self
                    .hwnd_rt
                    .as_ref()
                    .is_some_and(|t| unsafe { t.Resize(&sz) }.is_ok());
                if ok {
                    self.px_size = (w_px, h_px);
                } else {
                    self.drop_gpu_resources();
                    return self.ensure_hwnd(hwnd, w_px, h_px, scale);
                }
            }
            if let Some(ctx) = self.ctx.as_mut() {
                ctx.set_scale(scale);
            }
            self.scale = scale;
        }
        self.ctx.as_mut()
    }

    pub fn is_occluded(&self) -> bool {
        // SAFETY: read-only window state query.
        self.hwnd_rt
            .as_ref()
            .is_some_and(|t| unsafe { t.CheckWindowState() } == D2D1_WINDOW_STATE_OCCLUDED)
    }

    /// Unified safe lazy teardown for `SIZE_MINIMIZED` and `D2DERR_RECREATE_TARGET`.
    /// Releases render target & caches, then trims CRT/COM heaps — NEVER calls `SetProcessWorkingSetSize`.
    pub fn drop_gpu_resources(&mut self) {
        self.ctx = None;
        self.hwnd_rt = None;
        self.px_size = (0, 0);
        aether_core::log::trim_heaps();
        // SAFETY: releases idle in-process COM DLLs safely on UI thread.
        unsafe { CoFreeUnusedLibraries() };
    }

    /// Create an offscreen software Direct2D target for headless unit & layout tests.
    pub fn create_memory_target(w_px: i32, h_px: i32, scale: f32) -> Option<MemorySurface> {
        let (w_px, h_px) = (w_px.max(1), h_px.max(1));
        // SAFETY: offscreen GDI compatible DC + bitmap bound to a software D2D DC render target.
        unsafe {
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                ..Default::default()
            };
            let dc_rt: ID2D1DCRenderTarget = factory.CreateDCRenderTarget(&props).ok()?;
            let mem_dc = CreateCompatibleDC(None);
            let screen = GetDC(None);
            let bmp = CreateCompatibleBitmap(screen, w_px, h_px);
            ReleaseDC(None, screen);
            let old = SelectObject(mem_dc, bmp.into());
            let rect = RECT { left: 0, top: 0, right: w_px, bottom: h_px };
            dc_rt.BindDC(mem_dc, &rect).ok()?;
            let rt: ID2D1RenderTarget = dc_rt.cast().ok()?;
            let ctx = DrawCtx::from_target(rt, dw, scale, 1)?;
            Some(MemorySurface { ctx, mem_dc, bmp, old })
        }
    }
}

/// Owned headless Direct2D surface for automated UI tests (`cargo test -p aether-ui`).
pub struct MemorySurface {
    pub ctx: DrawCtx,
    mem_dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
}

impl Drop for MemorySurface {
    fn drop(&mut self) {
        // SAFETY: GDI resources created in `create_memory_target`.
        unsafe {
            if !self.mem_dc.0.is_null() {
                SelectObject(self.mem_dc, self.old);
                let _ = DeleteObject(self.bmp.into());
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_target_draws_indigo_mica_and_icons_cleanly() {
        let surf = UiSurface::create_memory_target(640, 400, 1.5).expect("memory D2D target");
        let theme = ThemeTokens::from_mode_and_accent(true, (124, 116, 248));
        surf.ctx.begin_frame();
        surf.ctx.draw_indigo_mica_bg(Rect::new(0.0, 0.0, 426.0, 266.0), &theme);
        surf.ctx.fill_rounded(Rect::new(16.0, 16.0, 180.0, 40.0), 8.0, theme.accent);
        surf.ctx.draw_text("AetherRS UI", Rect::new(24.0, 16.0, 160.0, 40.0), FontSpec::body_semi(), theme.accent_ink);
        surf.ctx.draw_icon(IconId::Discover, Rect::new(210.0, 24.0, 20.0, 20.0), theme.text_primary);
        assert!(surf.ctx.end_frame().is_ok());
    }

    #[test]
    fn gpu_probe_auto_fallback_and_reset_works() {
        let dir = std::env::temp_dir().join(format!("aether-ui-gpu-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Clean start -> hardware
        let (soft, probe, sticky) = resolve_software_mode(&dir, "store", None);
        assert!(!soft);
        assert!(!sticky.exists());

        // Simulate crash before first paint finishes (probe flag left on disk)
        std::fs::write(&probe, b"gpu-init").unwrap();
        let (soft2, _, sticky2) = resolve_software_mode(&dir, "store", None);
        assert!(soft2, "leftover crash probe must trigger software fallback");
        assert!(sticky2.is_file(), "sticky fallback flag must be written");
        assert!(!probe.exists(), "probe flag must be cleaned up");

        // Subsequent launch stays in software mode
        let (soft3, _, _) = resolve_software_mode(&dir, "store", None);
        assert!(soft3);

        // Explicit AETHER_SOFT=0 resets sticky fallback back to hardware
        let (soft4, _, sticky4) = resolve_software_mode(&dir, "store", Some("0"));
        assert!(!soft4);
        assert!(!sticky4.exists());

        // Explicit AETHER_SOFT=1 forces software
        let (soft5, _, _) = resolve_software_mode(&dir, "store", Some("1"));
        assert!(soft5);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
