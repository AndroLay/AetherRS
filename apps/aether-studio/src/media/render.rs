//! Media Player graphics: a D3D11 device shared with Media Foundation, a flip-model swap chain on the window,
//! and a Direct2D device context that draws the controls over the video frame. Units are physical pixels.

use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetForegroundWindow};
use windows_numerics::Vector2;

#[derive(Clone)]
pub struct Fmts {
    pub text: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub center: IDWriteTextFormat,
    /// Centered and wrapped (messages).
    pub wrap: IDWriteTextFormat,
    /// Centered and wrapped subtitle text (no ellipsis truncation).
    pub sub: IDWriteTextFormat,
    pub title: IDWriteTextFormat,
    pub big_title: IDWriteTextFormat,
    pub icon: IDWriteTextFormat,
    pub icon_big: IDWriteTextFormat,
    pub icon_huge: IDWriteTextFormat,
}

pub struct Gpu {
    hwnd: HWND,
    pub dev: ID3D11Device,
    chain: Option<IDXGISwapChain1>,
    pub dc: ID2D1DeviceContext,
    pub dw: IDWriteFactory,
    target: Option<ID2D1Bitmap1>,
    size: (u32, u32),
    /// The last frame of the video in its own size. Scaled from here with a good filter; the video card's own scaler
    /// is soft, and some draw garbage when they write into the window directly.
    frame: Option<(ID3D11Texture2D, ID2D1Bitmap1, (u32, u32))>,
    /// It holds a picture. An empty one is green.
    pub framed: bool,
    /// The graphics card was reset: nothing of this works any more.
    pub gone: bool,
    /// Swap chain is occluded (covered by another app / fullscreen transition).
    pub occluded: bool,
    /// The last picture was not shown, because the graphics card was still busy.
    pub missed: bool,
    pub fmts: Option<Fmts>,
    fmt_scale: f32,
    pub brush: Option<ID2D1SolidColorBrush>,
}

pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

pub fn inside(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn device(kind: D3D_DRIVER_TYPE) -> windows::core::Result<ID3D11Device> {
    let mut dev = None;
    // SAFETY: out-parameter is a local; BGRA for Direct2D, VIDEO for Media Foundation.
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )?;
    }
    dev.ok_or_else(windows::core::Error::empty)
}

fn format(dw: &IDWriteFactory, face: PCWSTR, size: f32, weight: DWRITE_FONT_WEIGHT, center: bool) -> windows::core::Result<IDWriteTextFormat> {
    // SAFETY: plain DirectWrite factory calls.
    unsafe {
        let f = dw.CreateTextFormat(face, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
        f.SetTextAlignment(if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING })?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let sign = dw.CreateEllipsisTrimmingSign(&f)?;
        let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
        f.SetTrimming(&t, &sign)?;
        Ok(f)
    }
}

impl Gpu {
    pub fn new(hwnd: HWND) -> windows::core::Result<Gpu> {
        let dev = device(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| device(D3D_DRIVER_TYPE_WARP))?;
        // SAFETY: COM objects created on the UI thread; Media Foundation shares the device (multithread protected).
        unsafe {
            if let Ok(mt) = dev.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
            let f: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2dev = f.CreateDevice(&dev.cast::<IDXGIDevice>()?)?;
            let dc = d2dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetDpi(96.0, 96.0);
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Gpu { hwnd, dev, chain: None, dc, dw, target: None, size: (0, 0), frame: None, framed: false, gone: false, occluded: false, missed: false, fmts: None, fmt_scale: 0.0, brush: None })
        }
    }

    /// The place for a video frame of this size.
    pub fn frame_target(&mut self, size: (u32, u32)) -> Option<ID3D11Texture2D> {
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        if self.frame.as_ref().is_none_or(|f| f.2 != size) {
            (self.frame, self.framed) = (None, false);
            let desc = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let mut t = None;
            // SAFETY: objects of our own device; the bitmap keeps the texture alive.
            unsafe {
                self.dev.CreateTexture2D(&desc, None, Some(&mut t)).ok()?;
                let t = t?;
                let b = self.dc.CreateBitmapFromDxgiSurface(&t.cast::<IDXGISurface>().ok()?, Some(&props)).ok()?;
                self.frame = Some((t, b, size));
            }
        }
        self.frame.as_ref().map(|f| f.0.clone())
    }

    /// The last frame, between BeginDraw and EndDraw.
    pub fn draw_frame(&self, to: RECT) {
        let Some((_, b, size)) = self.frame.as_ref().filter(|_| self.framed) else { return };
        let same = (to.right - to.left, to.bottom - to.top) == (size.0 as i32, size.1 as i32);
        let how = if same { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
        let r = rect(to.left as f32, to.top as f32, to.right as f32, to.bottom as f32);
        // SAFETY: drawing during the frame with a bitmap of the same device.
        unsafe { self.dc.DrawBitmap(b, Some(&r), 1.0, how, None, None) };
    }

    /// Read back the currently displayed video frame as tight BGRA pixels for `Copy frame`.
    pub fn read_current_frame_bgra(&self) -> Option<(Vec<u8>, u32, u32)> {
        let (tex, _, (w, h)) = self.frame.as_ref().filter(|_| self.framed)?;
        if *w == 0 || *h == 0 {
            return None;
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: *w,
            Height: *h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        // SAFETY: only the rows the texture has are read, while it is mapped.
        unsafe {
            let mut staging = None;
            self.dev.CreateTexture2D(&desc, None, Some(&mut staging)).ok()?;
            let staging = staging?;
            let ctx = self.dev.GetImmediateContext().ok()?;
            ctx.CopyResource(&staging, tex);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
            let row_bytes = (*w as usize) * 4;
            let mut out = vec![0u8; row_bytes * (*h as usize)];
            let src_ptr = mapped.pData as *const u8;
            let pitch = mapped.RowPitch as usize;
            for y in 0..(*h as usize) {
                let src = std::slice::from_raw_parts(src_ptr.add(y * pitch), row_bytes);
                out[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(src);
            }
            ctx.Unmap(&staging, 0);
            Some((out, *w, *h))
        }
    }

    pub fn ensure_fmts(&mut self, s: f32) {
        if self.fmts.is_some() && self.fmt_scale == s {
            return;
        }
        let ui = w!("Segoe UI Variable Text");
        let disp = w!("Segoe UI Variable Display");
        let ic = aether_core::glyphs::icon_font_family_pcwstr();
        let dw = &self.dw;
        let make = || -> windows::core::Result<Fmts> {
            Ok(Fmts {
                text: format(dw, ui, 14.0 * s, DWRITE_FONT_WEIGHT_NORMAL, false)?,
                small: format(dw, ui, 12.0 * s, DWRITE_FONT_WEIGHT_NORMAL, false)?,
                center: format(dw, ui, 14.0 * s, DWRITE_FONT_WEIGHT_NORMAL, true)?,
                wrap: {
                    let f = format(dw, ui, 14.0 * s, DWRITE_FONT_WEIGHT_NORMAL, true)?;
                    // SAFETY: plain setters on a fresh format.
                    unsafe {
                        f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                    }
                    f
                },
                sub: {
                    // SAFETY: plain DirectWrite format for wrapped subtitles without ellipsis truncation.
                    unsafe {
                        let f = dw.CreateTextFormat(
                            ui,
                            None,
                            DWRITE_FONT_WEIGHT_SEMI_BOLD,
                            DWRITE_FONT_STYLE_NORMAL,
                            DWRITE_FONT_STRETCH_NORMAL,
                            16.5 * s,
                            w!("en-us"),
                        )?;
                        f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                        f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                        f
                    }
                },
                title: format(dw, ui, 14.0 * s, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?,
                big_title: format(dw, disp, 28.0 * s, DWRITE_FONT_WEIGHT_SEMI_BOLD, true)?,
                icon: format(dw, ic, 16.0 * s, DWRITE_FONT_WEIGHT_NORMAL, true)?,
                icon_big: format(dw, ic, 20.0 * s, DWRITE_FONT_WEIGHT_NORMAL, true)?,
                icon_huge: format(dw, ic, 96.0 * s, DWRITE_FONT_WEIGHT_NORMAL, true)?,
            })
        };
        self.fmts = make().ok();
        self.fmt_scale = s;
    }

    fn client(&self) -> (u32, u32) {
        let mut r = RECT::default();
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        (r.right.max(1) as u32, r.bottom.max(1) as u32)
    }

    /// Swap chain and Direct2D target sized to the client area. Returns the back buffer.
    pub fn begin(&mut self) -> Option<ID3D11Texture2D> {
        let size = self.client();
        // SAFETY: DXGI/D2D objects owned by this struct and used on the UI thread.
        unsafe {
            if self.chain.is_none() {
                let dxgi: IDXGIDevice = self.dev.cast().ok()?;
                let factory: IDXGIFactory2 = dxgi.GetAdapter().ok()?.GetParent().ok()?;
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0,
                    Height: size.1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_NONE,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                    ..Default::default()
                };
                self.chain = Some(factory.CreateSwapChainForHwnd(&self.dev, self.hwnd, &desc, None, None).ok()?);
                let _ = factory.MakeWindowAssociation(self.hwnd, DXGI_MWA_NO_ALT_ENTER);
                self.size = size;
                self.target = None;
            } else if self.size != size {
                self.dc.SetTarget(None);
                self.target = None;
                let chain = self.chain.as_ref()?;
                if chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)).is_err() {
                    self.lost();
                    return None;
                }
                self.size = size;
            }
            let chain = self.chain.as_ref()?;
            let tex: ID3D11Texture2D = chain.GetBuffer(0).ok()?;
            if self.target.is_none() {
                let surface: IDXGISurface = tex.cast().ok()?;
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                };
                self.target = Some(self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props)).ok()?);
            }
            if let Some(t) = &self.target {
                self.dc.SetTarget(t);
            }
            if self.brush.is_none() {
                self.brush = self.dc.CreateSolidColorBrush(&rgba(1.0, 1.0, 1.0, 1.0), None).ok();
            }
            Some(tex)
        }
    }

    pub fn present(&mut self) {
        let Some(chain) = self.chain.as_ref() else { return };
        // SAFETY: present the frame drawn this pass; avoid blocking the UI thread when another app is in front.
        let focused = unsafe { GetForegroundWindow() == self.hwnd };
        let hr = unsafe {
            if focused {
                chain.Present(1, DXGI_PRESENT(0))
            } else {
                chain.Present(0, DXGI_PRESENT_DO_NOT_WAIT)
            }
        };
        if hr.0 == 0x087A_0001u32 as i32 {
            // DXGI_STATUS_OCCLUDED: avoid blocking while hidden behind another app.
            self.occluded = true;
            return;
        }
        if hr.0 == 0x887A_000Au32 as i32 {
            // DXGI_ERROR_WAS_STILL_DRAWING: GPU queue busy while unfocused; skip this frame without stalling.
            self.missed = true;
            return;
        }
        self.occluded = false;
        self.missed = false;
        if hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET {
            self.lost();
        }
    }

    /// Non-blocking probe to see whether an occluded swap chain became visible again.
    pub fn check_unoccluded(&mut self) -> bool {
        if !self.occluded {
            return true;
        }
        let Some(chain) = self.chain.as_ref() else { return false };
        // SAFETY: DXGI_PRESENT_TEST does not block or alter the back buffer.
        let hr = unsafe { chain.Present(0, DXGI_PRESENT_TEST) };
        if hr.0 == 0x087A_0001u32 as i32 {
            return false;
        }
        self.occluded = false;
        true
    }

    /// The screen showing the window. None when there is none or nothing can be seen on it.
    pub fn screen(&self) -> Option<IDXGIOutput> {
        if self.occluded {
            return None;
        }
        // SAFETY: a plain question to an object owned by this struct.
        unsafe { self.chain.as_ref()?.GetContainingOutput().ok() }
    }

    /// Drop the swap chain and target; the next frame recreates them.
    pub fn lost(&mut self) {
        // SAFETY: drop the target before the swap chain.
        unsafe { self.dc.SetTarget(None) };
        self.target = None;
        self.chain = None;
        self.check();
    }

    /// Ask whether the graphics card is still there.
    pub fn check(&mut self) {
        // SAFETY: a plain question to our own device.
        self.gone = unsafe { self.dev.GetDeviceRemovedReason() }.is_err();
    }

    pub fn text_w(&self, s: &str, f: &IDWriteTextFormat) -> f32 {
        let u: Vec<u16> = crate::lang::tr(s).encode_utf16().collect();
        // SAFETY: local layout; metrics written to a local.
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&u, f, 10_000.0, 100.0) else { return 0.0 };
            let mut m = DWRITE_TEXT_METRICS::default();
            if l.GetMetrics(&mut m).is_ok() { m.widthIncludingTrailingWhitespace } else { 0.0 }
        }
    }

    pub fn text_size(&self, s: &str, f: &IDWriteTextFormat, max_w: f32) -> (f32, f32) {
        let u: Vec<u16> = crate::lang::tr(s).encode_utf16().collect();
        // SAFETY: local layout; metrics written to a local.
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&u, f, max_w.max(16.0), 400.0) else {
                return (0.0, 0.0);
            };
            let mut m = DWRITE_TEXT_METRICS::default();
            if l.GetMetrics(&mut m).is_ok() {
                (m.widthIncludingTrailingWhitespace, m.height)
            } else {
                (0.0, 0.0)
            }
        }
    }

    /// Upload BGRA (premultiplied) pixels as a drawable bitmap.
    pub fn bitmap(&self, px: &[u8], w: u32, h: u32) -> Option<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: `px` holds h rows of w*4 bytes; the bitmap copies them.
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as *const _), w * 4, &props) }.ok()
    }
}

/// Small drawing helpers over the device context (between BeginDraw and EndDraw).
pub struct Pen<'a> {
    pub dc: &'a ID2D1DeviceContext,
    pub br: &'a ID2D1SolidColorBrush,
    pub f: &'a Fmts,
}

impl Pen<'_> {
    pub fn fill(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F) {
        // SAFETY: drawing during the frame.
        unsafe {
            self.br.SetColor(&c);
            if rad > 0.0 {
                self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, self.br);
            } else {
                self.dc.FillRectangle(&r, self.br);
            }
        }
    }

    pub fn stroke(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F, width: f32) {
        // SAFETY: drawing during the frame.
        unsafe {
            self.br.SetColor(&c);
            if rad > 0.0 {
                self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, self.br, width, None);
            } else {
                self.dc.DrawRectangle(&r, self.br, width, None);
            }
        }
    }

    pub fn circle(&self, cx: f32, cy: f32, rad: f32, c: D2D1_COLOR_F) {
        // SAFETY: drawing during the frame.
        unsafe {
            self.br.SetColor(&c);
            self.dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: rad, radiusY: rad }, self.br);
        }
    }

    pub fn circle_stroke(&self, cx: f32, cy: f32, rad: f32, c: D2D1_COLOR_F, width: f32) {
        // SAFETY: drawing during the frame.
        unsafe {
            self.br.SetColor(&c);
            self.dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: rad, radiusY: rad }, self.br, width, None);
        }
    }

    pub fn text(&self, s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        if s.is_empty() || r.right <= r.left {
            return;
        }
        let said = crate::lang::tr(s);
        aether_core::uia::wrote(&said, [r.left, r.top, r.right, r.bottom]);
        let u: Vec<u16> = said.encode_utf16().collect();
        // SAFETY: drawing during the frame; local text.
        unsafe {
            self.br.SetColor(&c);
            self.dc.DrawText(&u, f, &r, self.br, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// An icon. On whole pixels and without colored edges, which are made for letters and look torn on a picture.
    pub fn glyph(&self, g: char, f: &IDWriteTextFormat, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        let r = rect(r.left.round(), r.top.round(), r.right.round(), r.bottom.round());
        // SAFETY: a setting of the drawing, put back right after.
        unsafe { self.dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
        self.text(&g.to_string(), f, r, c);
        unsafe { self.dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_DEFAULT) };
    }

    /// Draw `b` filling `r`, cropped to keep its aspect ratio (`cover`) or letterboxed inside it.
    pub fn image(&self, b: &ID2D1Bitmap1, r: D2D_RECT_F, cover: bool) {
        // SAFETY: drawing during the frame.
        unsafe {
            let sz = b.GetSize();
            let (bw, bh) = (sz.width.max(1.0), sz.height.max(1.0));
            let (rw, rh) = ((r.right - r.left).max(1.0), (r.bottom - r.top).max(1.0));
            if cover {
                let k = (rw / bw).max(rh / bh);
                let (cw, ch) = (rw / k, rh / k);
                let src = rect((bw - cw) / 2.0, (bh - ch) / 2.0, (bw + cw) / 2.0, (bh + ch) / 2.0);
                self.dc.DrawBitmap(b, Some(&r), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, Some(&src), None);
            } else {
                let k = (rw / bw).min(rh / bh);
                let (dw, dh) = (bw * k, bh * k);
                let cx = (r.left + r.right) / 2.0;
                let cy = (r.top + r.bottom) / 2.0;
                let dst = rect(cx - dw / 2.0, cy - dh / 2.0, cx + dw / 2.0, cy + dh / 2.0);
                self.dc.DrawBitmap(b, Some(&dst), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
            }
        }
    }

    /// Vertical gradient from `top` to `bottom`.
    pub fn vgrad(&self, r: D2D_RECT_F, top: D2D1_COLOR_F, bottom: D2D1_COLOR_F) {
        let rt: &ID2D1RenderTarget = self.dc;
        let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: top }, D2D1_GRADIENT_STOP { position: 1.0, color: bottom }];
        // SAFETY: drawing during the frame; brush objects are local.
        unsafe {
            let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: r.left, Y: r.top },
                endPoint: Vector2 { X: r.left, Y: r.bottom },
            };
            let Ok(b) = rt.CreateLinearGradientBrush(&props, None, &col) else { return };
            rt.FillRectangle(&r, &b);
        }
    }

    pub fn clip(&self, r: D2D_RECT_F) {
        // SAFETY: drawing during the frame; paired with `unclip`.
        unsafe { self.dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED) };
    }

    pub fn unclip(&self) {
        // SAFETY: pops the clip pushed by `clip`.
        unsafe { self.dc.PopAxisAlignedClip() };
    }
}
