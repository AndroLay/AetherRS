//! The canvas of AetherRS Settings, drawn by the graphics card. A whole window takes a millisecond or two instead of
//! the fifty it took pixel by pixel, so scrolling keeps up with screens of 120 Hz and more. All sizes are in DIP.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows_numerics::{Matrix3x2, Vector2};

pub type Color = D2D1_COLOR_F;
pub type Rect = D2D_RECT_F;

thread_local! {
    static D2D: Option<ID2D1Factory> = crate::sky::factory().ok();
    // SAFETY: creates a shared factory.
    static DWRITE: Option<IDWriteFactory> = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok();
    static NEXT: Cell<u32> = const { Cell::new(1) };
}

fn next() -> u32 {
    NEXT.with(|n| n.replace(n.get() + 1))
}

/// A typeface in one size.
pub struct Font {
    format: Option<IDWriteTextFormat>,
    id: u32,
}

impl Font {
    pub fn new(face: PCWSTR, size: f32, weight: i32, center: bool) -> Font {
        let make = |dw: &IDWriteFactory| -> Result<IDWriteTextFormat> {
            // SAFETY: strings live for the call.
            unsafe {
                let f = dw.CreateTextFormat(face, None, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                if center {
                    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                }
                let dots = dw.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
                Ok(f)
            }
        };
        Font { format: DWRITE.with(|d| d.as_ref().and_then(|d| make(d).ok())), id: next() }
    }
}

/// A text laid out for one place: the same words, font and size are used again in the next picture.
struct Words {
    layout: IDWriteTextLayout,
    width: f32,
    used: u32,
}

pub struct Canvas {
    rt: ID2D1RenderTarget,
    window: Option<ID2D1HwndRenderTarget>,
    /// In pixels.
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    /// Another one after every new target: what belongs to the old target is of no use then.
    pub id: u32,
    brush: ID2D1SolidColorBrush,
    across: RefCell<HashMap<[u32; 8], ID2D1LinearGradientBrush>>,
    clip: Cell<Option<Rect>>,
    words: RefCell<HashMap<(String, u32, i32, i32), Words>>,
    icons: RefCell<HashMap<(isize, i32), ID2D1Bitmap>>,
    pictures: RefCell<HashMap<usize, (ID2D1Bitmap, ID2D1BitmapBrush, u32)>>,
    picture: Cell<u32>,
    /// What is written now belongs to a small picture and is not read aloud.
    quiet: Cell<bool>,
}

fn target() -> D2D1_RENDER_TARGET_PROPERTIES {
    // Development builds can draw without the graphics card, so that a window beside the screen can be photographed.
    #[cfg(debug_assertions)]
    if std::env::var_os("AETHER_SOFT").is_some() {
        use windows::Win32::Graphics::Direct2D::{D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE};
        return D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
            ..Default::default()
        };
    }
    D2D1_RENDER_TARGET_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
        ..Default::default()
    }
}

impl Canvas {
    pub fn new(h: HWND, wide: i32, high: i32, scale: f32) -> Option<Canvas> {
        let (wide, high) = (wide.max(1), high.max(1));
        let own = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: h,
            pixelSize: D2D_SIZE_U { width: wide as u32, height: high as u32 },
            // The waiting that is built in here misses every second or third turn of the screen. `run_window` waits for
            // the desktop itself, which puts all windows together without tearing.
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        #[cfg(debug_assertions)]
        if std::env::var_os("AETHER_SOFT").is_some() {
            // SAFETY: the window belongs to this thread and keeps its DC until the development run ends.
            let rt = D2D.with(|f| unsafe {
                let rt = f.as_ref()?.CreateDCRenderTarget(&target()).ok()?;
                let area = windows::Win32::Foundation::RECT { left: 0, top: 0, right: wide, bottom: high };
                rt.BindDC(windows::Win32::Graphics::Gdi::GetDC(Some(h)), &area).ok()?;
                Some(rt)
            })?;
            return Self::on(rt.cast().ok()?, None, wide, high, scale);
        }
        // SAFETY: the window belongs to this thread.
        let rt = D2D.with(|f| unsafe { f.as_ref()?.CreateHwndRenderTarget(&target(), &own).ok() })?;
        Self::on(rt.cast().ok()?, Some(rt), wide, high, scale)
    }

    fn on(rt: ID2D1RenderTarget, window: Option<ID2D1HwndRenderTarget>, w: i32, h: i32, scale: f32) -> Option<Canvas> {
        // SAFETY: a fresh target.
        let brush = unsafe {
            rt.SetDpi(96.0 * scale, 96.0 * scale);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.CreateSolidColorBrush(&Color::default(), None).ok()?
        };
        Some(Canvas {
            rt, window, w, h, scale, id: next(), brush,
            across: RefCell::default(), clip: Cell::new(None), words: RefCell::default(), icons: RefCell::default(),
            pictures: RefCell::default(), picture: Cell::new(0), quiet: Cell::new(false),
        })
    }

    /// A canvas in memory, for tests.
    #[cfg(test)]
    pub fn memory(w: i32, h: i32, scale: f32) -> (Canvas, windows::Win32::Graphics::Gdi::HDC) {
        use windows::Win32::Graphics::Gdi::*;
        let (dc_rt, rt) = D2D.with(|f| crate::sky::on_dc(f.as_ref().unwrap(), true)).unwrap();
        // SAFETY: the bitmap stays selected for the life of the test.
        let dc = unsafe {
            let dc = CreateCompatibleDC(None);
            let screen = GetDC(None);
            SelectObject(dc, CreateCompatibleBitmap(screen, w, h).into());
            ReleaseDC(None, screen);
            dc_rt.BindDC(dc, &windows::Win32::Foundation::RECT { left: 0, top: 0, right: w, bottom: h }).unwrap();
            dc
        };
        (Self::on(rt, None, w, h, scale).unwrap(), dc)
    }

    pub fn resize(&mut self, w: i32, h: i32) -> bool {
        let (w, h) = (w.max(1), h.max(1));
        let size = D2D_SIZE_U { width: w as u32, height: h as u32 };
        // SAFETY: not between begin and end.
        let ok = self.window.as_ref().is_some_and(|t| unsafe { t.Resize(&size) }.is_ok());
        if ok {
            (self.w, self.h) = (w, h);
        }
        ok
    }

    /// The window is covered or minimized: nobody would see the next picture.
    pub fn hidden(&self) -> bool {
        // SAFETY: only asks.
        self.window.as_ref().is_some_and(|t| unsafe { t.CheckWindowState() } == D2D1_WINDOW_STATE_OCCLUDED)
    }

    pub fn target(&self) -> (&ID2D1RenderTarget, Option<ID2D1Factory>) {
        (&self.rt, D2D.with(Clone::clone))
    }

    pub fn begin(&self) {
        self.picture.set(self.picture.get().wrapping_add(1));
        // SAFETY: ended by `end`.
        unsafe {
            self.rt.BeginDraw();
            self.rt.SetTransform(&Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 });
        }
    }

    /// Show the picture. False when the target is lost and a new canvas is needed.
    pub fn end(&self) -> bool {
        self.set_clip(None);
        let now = self.picture.get();
        // Words that were not needed for a while make room.
        if now % 240 == 0 {
            self.words.borrow_mut().retain(|_, w| now.wrapping_sub(w.used) < 240);
            self.pictures.borrow_mut().retain(|_, p| now.wrapping_sub(p.2) < 240);
            // Every place on a scrolled page makes brushes of its own.
            let mut across = self.across.borrow_mut();
            if across.len() > 64 {
                across.clear();
            }
        }
        // SAFETY: begun by `begin`.
        unsafe { self.rt.EndDraw(None, None) }.is_ok()
    }

    fn paint(&self, c: Color) -> &ID2D1SolidColorBrush {
        // SAFETY: own brush.
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    /// Only draw inside `r`; `None` = everywhere.
    pub fn set_clip(&self, r: Option<Rect>) {
        // SAFETY: pushes and pops are kept in pairs by `clip`.
        unsafe {
            if self.clip.replace(r).is_some() {
                self.rt.PopAxisAlignedClip();
            }
            if let Some(r) = r {
                self.rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
            }
        }
    }

    /// Draw something that is cut off at `r`.
    pub fn clipped(&self, r: Rect, draw: impl FnOnce()) {
        // SAFETY: a pair around the drawing, which changes no clip itself.
        unsafe {
            self.rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            draw();
            self.rt.PopAxisAlignedClip();
        }
    }

    /// Draw something smaller, with its corner at `x`, `y`. What it clips is its own matter; no clip is set afterwards.
    pub fn scaled(&self, k: f32, x: f32, y: f32, draw: impl FnOnce()) {
        let m = |k: f32, x: f32, y: f32| Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y };
        // SAFETY: own target; every other drawing is without a transform.
        unsafe { self.rt.SetTransform(&m(k, x, y)) };
        self.quiet.set(true);
        draw();
        self.quiet.set(false);
        self.set_clip(None);
        // SAFETY: as above.
        unsafe { self.rt.SetTransform(&m(1.0, 0.0, 0.0)) };
    }

    /// Draw something as one see-through layer: `a` = 1 is solid.
    pub fn faded(&self, r: Rect, a: f32, draw: impl FnOnce()) {
        if a >= 0.995 {
            return draw();
        }
        let p = D2D1_LAYER_PARAMETERS {
            contentBounds: r,
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
            maskTransform: Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 },
            opacity: a.max(0.0),
            ..Default::default()
        };
        // The clip that is set now has to be inside the layer, or the two pairs would cross.
        let clip = self.clip.get();
        self.set_clip(None);
        // SAFETY: a pair around the drawing.
        unsafe { self.rt.PushLayer(&p, None) };
        self.set_clip(clip);
        draw();
        self.set_clip(None);
        // SAFETY: see above.
        unsafe { self.rt.PopLayer() };
        self.set_clip(clip);
    }

    pub fn fill(&self, r: Rect, rad: f32, c: Color) {
        if c.a <= 0.0 || r.right <= r.left || r.bottom <= r.top {
            return;
        }
        // SAFETY: own target and brush.
        unsafe {
            if rad <= 0.0 {
                self.rt.FillRectangle(&r, self.paint(c));
            } else {
                self.rt.FillRoundedRectangle(&round(r, rad), self.paint(c));
            }
        }
    }

    /// A rounded rectangle whose colour goes from `a` at the left to `b` at the right.
    pub fn fill_across(&self, r: Rect, rad: f32, a: Color, b: Color) {
        let part = |c: Color| [c.r, c.g, c.b, c.a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u32);
        let (p, q) = (part(a), part(b));
        if (p[3] == 0 && q[3] == 0) || r.right <= r.left {
            return;
        }
        let mut all = self.across.borrow_mut();
        // Colours that fade make many brushes; they cost little, but not for ever.
        if all.len() > 300 {
            all.clear();
        }
        let key = [p[0], p[1], p[2], p[3], q[0], q[1], q[2], q[3]];
        if !all.contains_key(&key) {
            let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: a }, D2D1_GRADIENT_STOP { position: 1.0, color: b }];
            // SAFETY: own target.
            let created = unsafe {
                let s = self.rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP);
                s.and_then(|s| self.rt.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default(), None, &s))
            };
            match created {
                Ok(brush) => {
                    all.insert(key, brush);
                }
                Err(_) => {
                    drop(all);
                    // Safe fallback on device-lost (D2DERR_RECREATE_TARGET) so end() can recreate without panicking.
                    self.fill(r, rad, a);
                    return;
                }
            }
        }
        if let Some(brush) = all.get(&key) {
            // SAFETY: own target and brush.
            unsafe {
                brush.SetStartPoint(Vector2 { X: r.left, Y: 0.0 });
                brush.SetEndPoint(Vector2 { X: r.right, Y: 0.0 });
                self.rt.FillRoundedRectangle(&round(r, rad), brush);
            }
        }
    }

    pub fn stroke(&self, r: Rect, rad: f32, c: Color, thick: f32) {
        if c.a > 0.0 {
            // SAFETY: own target and brush.
            unsafe { self.rt.DrawRoundedRectangle(&round(r, rad), self.paint(c), thick.max(1.0 / self.scale), None) };
        }
    }

    pub fn circle(&self, cx: f32, cy: f32, rad: f32, c: Color) {
        if c.a > 0.0 {
            let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: rad, radiusY: rad };
            // SAFETY: own target and brush.
            unsafe { self.rt.FillEllipse(&e, self.paint(c)) };
        }
    }

    pub fn ring(&self, cx: f32, cy: f32, rad: f32, c: Color, thick: f32) {
        if c.a > 0.0 {
            let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: rad, radiusY: rad };
            // SAFETY: own target and brush.
            unsafe { self.rt.DrawEllipse(&e, self.paint(c), thick, None) };
        }
    }

    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, thick: f32) {
        // SAFETY: own target and brush.
        unsafe { self.rt.DrawLine(Vector2 { X: x0, Y: y0 }, Vector2 { X: x1, Y: y1 }, self.paint(c), thick.max(1.0 / self.scale), None) };
    }

    fn with_words<R>(&self, s: &str, f: &Font, w: f32, h: f32, go: impl FnOnce(&Words) -> R) -> Option<R> {
        let s = crate::lang::tr(s);
        if s.is_empty() {
            return None;
        }
        let mut all = self.words.borrow_mut();
        let key = (s.into_owned(), f.id, (w * 8.0).round() as i32, (h * 8.0).round() as i32);
        if !all.contains_key(&key) {
            let units: Vec<u16> = key.0.encode_utf16().collect();
            // SAFETY: the text lives for the call.
            let (layout, m) = DWRITE.with(|d| unsafe {
                let l = d.as_ref()?.CreateTextLayout(&units, f.format.as_ref()?, w.max(0.0), h.max(0.0)).ok()?;
                let mut m = DWRITE_TEXT_METRICS::default();
                l.GetMetrics(&mut m).ok()?;
                Some((l, m))
            })?;
            all.insert(key.clone(), Words { layout, width: m.widthIncludingTrailingWhitespace, used: 0 });
        }
        let words = all.get_mut(&key)?;
        words.used = self.picture.get();
        Some(go(words))
    }

    /// One line, in the middle of `r` from top to bottom, with "…" when it does not fit.
    pub fn text(&self, s: &str, f: &Font, r: Rect, c: Color) {
        if c.a <= 0.0 {
            return;
        }
        self.with_words(s, f, r.right - r.left, r.bottom - r.top, |w| {
            if !self.quiet.get() {
                aether_core::uia::wrote(&aether_core::lang::tr(s), [r.left, r.top, r.left + w.width.min(r.right - r.left), r.bottom]);
            }
            // SAFETY: own target and brush.
            unsafe { self.rt.DrawTextLayout(Vector2 { X: r.left, Y: r.top }, &w.layout, self.paint(c), D2D1_DRAW_TEXT_OPTIONS_NONE) };
        });
    }

    pub fn text_w(&self, s: &str, f: &Font) -> f32 {
        self.with_words(s, f, 1.0e4, 100.0, |w| w.width).unwrap_or(0.0).ceil()
    }

    /// An icon, `size` wide and high.
    pub fn icon(&self, h: HICON, x: f32, y: f32, size: f32, a: f32) {
        let px = (size * self.scale).round() as i32;
        let mut all = self.icons.borrow_mut();
        let key = (h.0 as isize, px);
        if !all.contains_key(&key) {
            let Some(b) = self.icon_bitmap(h) else { return };
            all.insert(key, b);
        }
        // On whole pixels, so small icons stay sharp.
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        let (x, y) = (snap(x), snap(y));
        let r = Rect { left: x, top: y, right: x + size, bottom: y + size };
        // SAFETY: own target and bitmap.
        unsafe { self.rt.DrawBitmap(&all[&key], Some(&r), a, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) };
    }

    fn icon_bitmap(&self, h: HICON) -> Option<ID2D1Bitmap> {
        use windows::Win32::Graphics::Imaging::*;
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
        // SAFETY: COM on this thread; the icon belongs to the caller and is only read.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let conv = f.CreateFormatConverter().ok()?;
            conv.Initialize(&f.CreateBitmapFromHICON(h).ok()?, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            let p = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            self.rt.CreateBitmapFromWicBitmap(&conv, Some(&p)).ok()
        }
    }

    /// Is this picture on the graphics card already?
    pub fn has(&self, id: usize) -> bool {
        self.pictures.borrow().contains_key(&id)
    }

    /// Nobody looks at the window: the graphics card gives back what it keeps for the next picture.
    pub fn rest(&self) {
        // SAFETY: between two pictures.
        unsafe {
            if let Ok(d) = self.rt.cast::<ID2D1DeviceContext>().and_then(|c| c.GetDevice()) {
                d.ClearResources(0);
            }
        }
    }

    /// An opaque picture that covers `r` without being distorted, with round corners. It is handed to the graphics card
    /// once for every `id`.
    pub fn cover(&self, id: usize, px: &[u32], w: i32, h: i32, r: Rect, rad: f32) {
        if w > 0 && h > 0 && px.len() >= (w * h) as usize {
            self.cover_kept(id, px, w, h, r, rad);
        }
    }

    /// The same; `px` may be empty when the graphics card has the picture (`has`).
    pub fn cover_kept(&self, id: usize, px: &[u32], w: i32, h: i32, r: Rect, rad: f32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let mut all = self.pictures.borrow_mut();
        if !all.contains_key(&id) {
            if px.len() < (w * h) as usize {
                return;
            }
            let size = D2D_SIZE_U { width: w as u32, height: h as u32 };
            let p = D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE }, dpiX: 96.0, dpiY: 96.0 };
            // SAFETY: `px` holds w*h pixels of four bytes.
            let made = unsafe {
                self.rt.CreateBitmap(size, Some(px.as_ptr() as _), w as u32 * 4, &p).and_then(|b| self.rt.CreateBitmapBrush(&b, None, None).map(|k| (b, k)))
            };
            let Ok((b, k)) = made else { return };
            // A window-sized picture that is not in this picture any more makes room at once: every page has a background
            // of its own, and each takes several megabytes on the graphics card.
            let now = self.picture.get();
            all.retain(|_, p| {
                // SAFETY: a plain question.
                let s = unsafe { p.0.GetPixelSize() };
                p.2 == now || s.width as u64 * u64::from(s.height) < 500_000
            });
            all.insert(id, (b, k, 0));
        }
        let Some((_, brush, used)) = all.get_mut(&id) else { return };
        *used = self.picture.get();
        let (rw, rh) = (r.right - r.left, r.bottom - r.top);
        let k = (rw / w as f32).max(rh / h as f32);
        let (x, y) = (r.left + (rw - w as f32 * k) * 0.5, r.top + (rh - h as f32 * k) * 0.5);
        // SAFETY: own target and brush.
        unsafe {
            brush.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y });
            brush.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
            self.rt.FillRoundedRectangle(&round(r, rad), &*brush);
        }
    }
}

fn round(r: Rect, rad: f32) -> D2D1_ROUNDED_RECT {
    let rad = aether_core::corners::round(r.right - r.left, r.bottom - r.top, rad, 1.0);
    let rad = rad.min((r.right - r.left) * 0.5).min((r.bottom - r.top) * 0.5).max(0.0);
    D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }
}

/// An opaque color.
pub(crate) fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
}
