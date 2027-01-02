//! GDI wrappers: geometry (R), DPI scaling, font cache, canvas, paint context, and the Hit enum for hit testing.

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    CreatePen, CreateRectRgn, DeleteDC, DeleteObject, DrawTextW, Ellipse, GetStockObject,
    GetTextExtentPoint32W, GetTextMetricsW, PatBlt, Polyline, RoundRect, SelectClipRgn,
    SelectObject, SetBkMode, SetDCBrushColor, SetTextColor, TextOutW, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLACKNESS, BLENDFUNCTION, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DC_BRUSH, DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, HDC, HFONT,
    NULL_BRUSH, NULL_PEN, OUT_DEFAULT_PRECIS, PATCOPY, PS_SOLID, TEXTMETRICW, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{DrawIconEx, LoadImageW, DI_NORMAL, HICON, IMAGE_ICON, LR_SHARED};

use crate::notepad::theme::Theme;
use crate::notepad::win::wide;

thread_local! {
    /// Shared UTF-16 buffer: reused by every text call, so drawing doesn't allocate.
    static SCRATCH: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
}

/// Client rectangle: left, top, right (exclusive), bottom (exclusive).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct R {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl R {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> R {
        R { l, t, r, b }
    }
    pub const fn at(x: i32, y: i32, w: i32, h: i32) -> R {
        R { l: x, t: y, r: x + w, b: y + h }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn inset(&self, dx: i32, dy: i32) -> R {
        R::new(self.l + dx, self.t + dy, self.r - dx, self.b - dy)
    }
    pub fn meets(&self, o: &R) -> bool {
        self.l < o.r && o.l < self.r && self.t < o.b && o.t < self.b
    }
    pub fn rc(&self) -> RECT {
        RECT { left: self.l, top: self.t, right: self.r, bottom: self.b }
    }
}

/// Click and hover targets. Their rectangles go into `hits` while painting.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Min,
    Max,
    Close,
    Caption,
    Tab(usize),
    TabClose(usize),
    TabScrollLeft,
    TabScrollRight,
    NewTab,
    Menu(u8),
    Fmt(u8),
    /// Segmented mode control: 0 Edit, 1 Split, 2 Preview.
    ViewMode(u8),
    /// Outline / Table of contents button.
    Outline,
    Lines,
    Settings,
    /// Close button and background of the Settings pop-up (a click outside the card closes it).
    SettingsClose,
    /// The Settings card itself: a click here doesn't close it, it only keeps the focus.
    SettingsBody,
    /// Interactive status bar items: 0 zoom, 1 encoding, 2 eol, 3 syntax mode.
    Status(u8),
    Editor,
    Divider,
    Preview,
    /// Editor vertical scrollbar track and thumb.
    VScroll,
    /// Preview vertical scrollbar track and thumb.
    PScroll,
    /// A checkbox in the preview; holds the task's index in the document.
    Task(usize),
    Welcome(u8),
    Recent(usize),
    Nav(u8),
    Ctl(u8),
    Find(u8),
    /// Row i of the overlay (index on screen). `usize::MAX` = the panel's background.
    Ov(usize),
    /// The comparison (Ctrl+D): 0 restore, 1 save, 2 close, 9 background.
    Diff(u8),
}

/// The last matching hit (the one drawn on top).
pub fn hit_at(hits: &[(R, Hit)], x: i32, y: i32) -> Option<Hit> {
    hits.iter().rev().find(|(r, _)| r.has(x, y)).map(|(_, h)| *h)
}

/// Pixels from a 96-DPI value.
pub fn px(dpi: u32, v: i32) -> i32 {
    (v * dpi as i32 + 48) / 96
}

/// Pixels from points (1/72 inch), rounded.
pub fn pt(dpi: u32, p: i32) -> i32 {
    (p * dpi as i32 + 36) / 72
}

/// 0xRRGGBB to COLORREF (0x00BBGGRR).
pub fn cr(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

/// Mixes two colors. `t` = weight of b (0..=255).
pub fn mix(a: u32, b: u32, t: u32) -> u32 {
    let ch = |s: u32| {
        let x = (a >> s) & 0xFF;
        let y = (b >> s) & 0xFF;
        (x * (255 - t) + y * t + 127) / 255
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Approximate luminance 0..=255.
pub fn lum(c: u32) -> u32 {
    (((c >> 16) & 0xFF) * 299 + ((c >> 8) & 0xFF) * 587 + (c & 0xFF) * 114) / 1000
}

/// Turns `s` into UTF-16 in the shared buffer and calls `f` with it. Must not be nested (RefCell).
fn with_units<T>(s: &str, f: impl FnOnce(&mut [u16]) -> T) -> T {
    SCRATCH.with(|b| {
        let mut buf = b.borrow_mut();
        buf.clear();
        buf.extend(s.encode_utf16());
        f(&mut buf)
    })
}

/// Font cache. Every combination (face, height, weight, italic) is made once.
pub struct Fonts {
    list: Vec<(String, i32, i32, bool, HFONT)>,
}

impl Fonts {
    pub fn new() -> Fonts {
        Fonts { list: Vec::new() }
    }

    /// `h` in pixels; a negative value is the character height.
    pub fn get(&mut self, face: &str, h: i32, weight: i32, italic: bool) -> HFONT {
        for (f, fh, fw, fi, hf) in &self.list {
            if *fh == h && *fw == weight && *fi == italic && f == face {
                return *hf;
            }
        }
        let w = wide(face);
        let hf = unsafe {
            CreateFontW(
                h,
                0,
                0,
                0,
                weight,
                italic as u32,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                PCWSTR(w.as_ptr()),
            )
        };
        self.list.push((face.to_string(), h, weight, italic, hf));
        hf
    }

    pub fn clear(&mut self) {
        for (_, _, _, _, hf) in self.list.drain(..) {
            unsafe {
                let _ = DeleteObject(hf.into());
            }
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        self.clear();
    }
}

/// A canvas on the paint HDC. Brush and pen go back to DC_BRUSH and NULL_PEN after every operation, so `fill` and
/// `round` always use the DC brush.
pub struct Canvas {
    pub dc: HDC,
}

impl Canvas {
    pub fn new(dc: HDC) -> Canvas {
        unsafe {
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SelectObject(dc, GetStockObject(NULL_PEN));
            SetBkMode(dc, TRANSPARENT);
        }
        Canvas { dc }
    }

    pub fn fill(&self, r: R, c: u32) {
        if r.w() <= 0 || r.h() <= 0 {
            return;
        }
        unsafe {
            SetDCBrushColor(self.dc, COLORREF(cr(c)));
            let _ = PatBlt(self.dc, r.l, r.t, r.w(), r.h(), PATCOPY);
        }
    }

    /// Filled rounded box.
    pub fn round(&self, r: R, rad: i32, c: u32) {
        if r.w() <= 0 || r.h() <= 0 {
            return;
        }
        if rad <= 0 {
            return self.fill(r, c);
        }
        unsafe {
            SetDCBrushColor(self.dc, COLORREF(cr(c)));
            let _ = RoundRect(self.dc, r.l, r.t, r.r, r.b, rad * 2, rad * 2);
        }
    }

    /// A transparent black layer of `alpha` (0..=255) over `r`, used behind a pop-up: a black 1×1 source stretched
    /// with AlphaBlend and SourceConstantAlpha.
    pub fn scrim(&self, r: R, alpha: u8) {
        if r.w() <= 0 || r.h() <= 0 || alpha == 0 {
            return;
        }
        unsafe {
            let mem = CreateCompatibleDC(Some(self.dc));
            let bmp = CreateCompatibleBitmap(self.dc, 1, 1);
            let old = SelectObject(mem, bmp.into());
            let _ = PatBlt(mem, 0, 0, 1, 1, BLACKNESS);
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: 0,
            };
            let _ = AlphaBlend(self.dc, r.l, r.t, r.w(), r.h(), mem, 0, 0, 1, 1, bf);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
        }
    }

    /// 1px outline of a rounded box.
    pub fn round_frame(&self, r: R, rad: i32, c: u32) {
        unsafe {
            let pen = CreatePen(PS_SOLID, 1, COLORREF(cr(c)));
            let op = SelectObject(self.dc, pen.into());
            let ob = SelectObject(self.dc, GetStockObject(NULL_BRUSH));
            let _ = RoundRect(self.dc, r.l, r.t, r.r - 1, r.b - 1, rad * 2, rad * 2);
            SelectObject(self.dc, ob);
            SelectObject(self.dc, op);
            let _ = DeleteObject(pen.into());
        }
    }

    /// The app icon (resource 1, the same as the window's) drawn as a square in `r`.
    pub fn app_icon(&self, r: R) {
        let s = r.w().min(r.h());
        if s <= 0 {
            return;
        }
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            // LR_SHARED: Windows keeps the handle per size, so no DestroyIcon is needed.
            if let Ok(icon) = LoadImageW(Some(hinst.into()), PCWSTR(1 as *const u16), IMAGE_ICON, s, s, LR_SHARED) {
                let _ = DrawIconEx(self.dc, r.l, r.t, HICON(icon.0), s, s, 0, None, DI_NORMAL);
            }
        }
    }

    /// Anti-aliased filled circle with custom opacity `alpha` (0..=255).
    pub fn circle_aa(&self, cx: f32, cy: f32, rad: f32, c: u32, alpha: u8) {
        if rad <= 0.25 || alpha == 0 {
            return;
        }
        let x0 = (cx - rad - 1.5).floor() as i32;
        let y0 = (cy - rad - 1.5).floor() as i32;
        let x1 = (cx + rad + 1.5).ceil() as i32;
        let y1 = (cy + rad + 1.5).ceil() as i32;
        let w = (x1 - x0).max(1);
        let h = (y1 - y0).max(1);
        let cr_ = ((c >> 16) & 0xFF) as f32;
        let cg_ = ((c >> 8) & 0xFF) as f32;
        let cb_ = (c & 0xFF) as f32;
        let a_mul = alpha as f32 / 255.0;
        self.blend_pixels(x0, y0, w, h, |px, py| {
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (rad + 0.5 - dist).clamp(0.0, 1.0) * a_mul;
            premul_rgba(cr_, cg_, cb_, cov)
        });
    }

    /// Anti-aliased ring (circle outline) with crisp smooth edges.
    pub fn ring_aa(&self, cx: f32, cy: f32, rad: f32, stroke: f32, c: u32, alpha: u8) {
        if rad <= 0.25 || stroke <= 0.25 || alpha == 0 {
            return;
        }
        let half = stroke * 0.5;
        let outer = rad + half;
        let x0 = (cx - outer - 1.5).floor() as i32;
        let y0 = (cy - outer - 1.5).floor() as i32;
        let x1 = (cx + outer + 1.5).ceil() as i32;
        let y1 = (cy + outer + 1.5).ceil() as i32;
        let w = (x1 - x0).max(1);
        let h = (y1 - y0).max(1);
        let cr_ = ((c >> 16) & 0xFF) as f32;
        let cg_ = ((c >> 8) & 0xFF) as f32;
        let cb_ = (c & 0xFF) as f32;
        let a_mul = alpha as f32 / 255.0;
        self.blend_pixels(x0, y0, w, h, |px, py| {
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let edge = (dist - rad).abs();
            let cov = (half + 0.5 - edge).clamp(0.0, 1.0) * a_mul;
            premul_rgba(cr_, cg_, cb_, cov)
        });
    }

    /// Anti-aliased rounded pill/box with custom opacity (crisp for inline code pills, slider tracks, switches).
    pub fn round_aa(&self, r: R, rad: f32, c: u32, alpha: u8) {
        if r.w() <= 0 || r.h() <= 0 || alpha == 0 {
            return;
        }
        let rad = rad.min(r.w() as f32 * 0.5).min(r.h() as f32 * 0.5).max(0.0);
        let cr_ = ((c >> 16) & 0xFF) as f32;
        let cg_ = ((c >> 8) & 0xFF) as f32;
        let cb_ = (c & 0xFF) as f32;
        let a_mul = alpha as f32 / 255.0;
        let cx = (r.l + r.r) as f32 * 0.5;
        let cy = (r.t + r.b) as f32 * 0.5;
        let hx = r.w() as f32 * 0.5 - rad;
        let hy = r.h() as f32 * 0.5 - rad;
        self.blend_pixels(r.l, r.t, r.w(), r.h(), |px, py| {
            let dx = ((px as f32 + 0.5 - cx).abs() - hx).max(0.0);
            let dy = ((py as f32 + 0.5 - cy).abs() - hy).max(0.0);
            let dist = (dx * dx + dy * dy).sqrt() - rad;
            let cov = (0.5 - dist).clamp(0.0, 1.0) * a_mul;
            premul_rgba(cr_, cg_, cb_, cov)
        });
    }

    /// Blends a small procedural top-down 32-bit premultiplied BGRA sprite onto `self.dc`.
    fn blend_pixels(&self, x0: i32, y0: i32, w: i32, h: i32, mut f: impl FnMut(i32, i32) -> u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let bi = BITMAPINFO {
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
        unsafe {
            let mem = CreateCompatibleDC(Some(self.dc));
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(mem);
                return;
            };
            if bits.is_null() {
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(mem);
                return;
            }
            let slice = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
            for row in 0..h {
                let base = (row * w) as usize;
                let py = y0 + row;
                for col in 0..w {
                    slice[base + col as usize] = f(x0 + col, py);
                }
            }
            let old = SelectObject(mem, bmp.into());
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = AlphaBlend(self.dc, x0, y0, w, h, mem, 0, 0, w, h, bf);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
        }
    }

    /// Unused fallback kept private for compatibility if needed.
    #[allow(dead_code)]
    fn _gdi_ellipse(&self, cx: i32, cy: i32, rad: i32, c: u32) {
        unsafe {
            SetDCBrushColor(self.dc, COLORREF(cr(c)));
            let _ = Ellipse(self.dc, cx - rad, cy - rad, cx + rad, cy + rad);
        }
    }

    /// Connected lines with a pen of width `w`.
    pub fn poly(&self, pts: &[(i32, i32)], c: u32, w: i32) {
        if pts.len() < 2 {
            return;
        }
        let ps: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x, y }).collect();
        unsafe {
            let pen = CreatePen(PS_SOLID, w, COLORREF(cr(c)));
            let op = SelectObject(self.dc, pen.into());
            let _ = Polyline(self.dc, &ps);
            SelectObject(self.dc, op);
            let _ = DeleteObject(pen.into());
        }
    }

    pub fn text(&self, font: HFONT, x: i32, y: i32, s: &str, c: u32) {
        if s.is_empty() {
            return;
        }
        let said = crate::lang::tr(s);
        if aether_core::uia::asked() {
            aether_core::uia::wrote(&said, [x, y, x + self.width(font, s), y + self.line_h(font)].map(|v| v as f32));
        }
        with_units(&said, |w| unsafe {
            SelectObject(self.dc, font.into());
            SetTextColor(self.dc, COLORREF(cr(c)));
            let _ = TextOutW(self.dc, x, y, w);
        });
    }

    /// Text in a box with DrawTextW. `flags` holds DT_* (e.g. DT_CENTER | DT_VCENTER | DT_SINGLELINE).
    pub fn text_box(&self, font: HFONT, r: R, s: &str, c: u32, flags: u32) {
        let mut rc = r.rc();
        let said = crate::lang::tr(s);
        aether_core::uia::wrote(&said, [r.l, r.t, r.r, r.b].map(|v| v as f32));
        with_units(&said, |w| unsafe {
            SelectObject(self.dc, font.into());
            SetTextColor(self.dc, COLORREF(cr(c)));
            let _ = DrawTextW(self.dc, w, &mut rc, DRAW_TEXT_FORMAT(flags));
        });
    }

    /// Width of text without tabs.
    pub fn width(&self, font: HFONT, s: &str) -> i32 {
        if s.is_empty() {
            return 0;
        }
        let mut sz: SIZE = unsafe { std::mem::zeroed() };
        with_units(&crate::lang::tr(s), |w| unsafe {
            SelectObject(self.dc, font.into());
            let _ = GetTextExtentPoint32W(self.dc, w, &mut sz);
        });
        sz.cx
    }

    /// Height of the font in pixels (tmHeight).
    pub fn line_h(&self, font: HFONT) -> i32 {
        let mut tm: TEXTMETRICW = unsafe { std::mem::zeroed() };
        unsafe {
            SelectObject(self.dc, font.into());
            let _ = GetTextMetricsW(self.dc, &mut tm);
        }
        tm.tmHeight
    }

    /// Limits drawing to `r`. Call `unclip` when done.
    pub fn clip(&self, r: R) {
        unsafe {
            let rg = CreateRectRgn(r.l, r.t, r.r, r.b);
            SelectClipRgn(self.dc, Some(rg));
            let _ = DeleteObject(rg.into());
        }
    }

    pub fn unclip(&self) {
        unsafe {
            SelectClipRgn(self.dc, None);
        }
    }
}

/// Premultiplied BGRA pixel for `AlphaBlend(AC_SRC_ALPHA)`.
#[inline]
fn premul_rgba(r: f32, g: f32, b: f32, cov: f32) -> u32 {
    let a = (cov * 255.0 + 0.5) as u32;
    if a == 0 {
        return 0;
    }
    let pr = (r * cov + 0.5) as u32;
    let pg = (g * cov + 0.5) as u32;
    let pb = (b * cov + 0.5) as u32;
    (a.min(255) << 24) | (pr.min(255) << 16) | (pg.min(255) << 8) | pb.min(255)
}

/// Paint context: canvas, theme, DPI, font cache and the hits found by the layout.
pub struct Ctx<'a> {
    pub cv: Canvas,
    pub th: &'a Theme,
    pub dpi: u32,
    pub fonts: &'a mut Fonts,
    pub hits: Vec<(R, Hit)>,
}

impl<'a> Ctx<'a> {
    pub fn px(&self, v: i32) -> i32 {
        px(self.dpi, v)
    }

    /// A font with a size in pt (converted for the DPI).
    pub fn font(&mut self, face: &str, pt_size: i32, weight: i32, italic: bool) -> HFONT {
        let h = -pt(self.dpi, pt_size);
        self.fonts.get(face, h, weight, italic)
    }

    pub fn hit(&mut self, r: R, h: Hit) {
        self.hits.push((r, h));
    }
}
