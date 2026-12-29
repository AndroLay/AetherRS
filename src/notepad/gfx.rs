//! GDI wrappers: geometry (R), DPI scaling, font cache, canvas, paint context, and the Hit enum for hit testing.
#![allow(dead_code)]

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen, CreateRectRgn,
    DeleteDC, DeleteObject, DrawTextW, Ellipse, GetDC, GetStockObject, GetTextExtentPoint32W,
    GetTextFaceW, GetTextMetricsW, PatBlt, Polyline, ReleaseDC, RoundRect, SelectClipRgn,
    SelectObject, SetBkMode, SetDCBrushColor, SetTextColor, TextOutW, AC_SRC_OVER, BLACKNESS,
    BLENDFUNCTION, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DC_BRUSH, DEFAULT_CHARSET,
    DRAW_TEXT_FORMAT, HDC, HFONT, NULL_BRUSH, NULL_PEN, OUT_DEFAULT_PRECIS, PATCOPY, PS_SOLID,
    TEXTMETRICW, TRANSPARENT,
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
    NewTab,
    Menu(u8),
    Fmt(u8),
    Split,
    Lines,
    Settings,
    /// Close button and background of the Settings pop-up (a click outside the card closes it).
    SettingsClose,
    /// The Settings card itself: a click here doesn't close it, it only keeps the focus.
    SettingsBody,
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

/// Is the font `name` installed? GDI silently uses another one when it isn't.
pub fn has_face(name: &str) -> bool {
    unsafe {
        let dc = GetDC(None);
        let w = wide(name);
        let f = CreateFontW(
            -16,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            PCWSTR(w.as_ptr()),
        );
        let old = SelectObject(dc, f.into());
        let mut buf = [0u16; 80];
        let n = GetTextFaceW(dc, Some(&mut buf));
        SelectObject(dc, old);
        let _ = DeleteObject(f.into());
        ReleaseDC(None, dc);
        let len = (n.max(1) - 1) as usize;
        String::from_utf16_lossy(&buf[..len]).eq_ignore_ascii_case(name)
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

    /// 1px border drawn with fill (four thin rectangles).
    pub fn frame(&self, r: R, c: u32) {
        self.fill(R::new(r.l, r.t, r.r, r.t + 1), c);
        self.fill(R::new(r.l, r.b - 1, r.r, r.b), c);
        self.fill(R::new(r.l, r.t, r.l + 1, r.b), c);
        self.fill(R::new(r.r - 1, r.t, r.r, r.b), c);
    }

    pub fn circle(&self, cx: i32, cy: i32, rad: i32, c: u32) {
        unsafe {
            SetDCBrushColor(self.dc, COLORREF(cr(c)));
            let _ = Ellipse(self.dc, cx - rad, cy - rad, cx + rad, cy + rad);
        }
    }

    /// Circle without a fill, with a pen of width `w`.
    pub fn ring(&self, cx: i32, cy: i32, rad: i32, c: u32, w: i32) {
        unsafe {
            let pen = CreatePen(PS_SOLID, w, COLORREF(cr(c)));
            let op = SelectObject(self.dc, pen.into());
            let ob = SelectObject(self.dc, GetStockObject(NULL_BRUSH));
            let _ = Ellipse(self.dc, cx - rad, cy - rad, cx + rad, cy + rad);
            SelectObject(self.dc, ob);
            SelectObject(self.dc, op);
            let _ = DeleteObject(pen.into());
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
        with_units(&crate::lang::tr(s), |w| unsafe {
            SelectObject(self.dc, font.into());
            SetTextColor(self.dc, COLORREF(cr(c)));
            let _ = TextOutW(self.dc, x, y, w);
        });
    }

    /// Text in a box with DrawTextW. `flags` holds DT_* (e.g. DT_CENTER | DT_VCENTER | DT_SINGLELINE).
    pub fn text_box(&self, font: HFONT, r: R, s: &str, c: u32, flags: u32) {
        let mut rc = r.rc();
        with_units(&crate::lang::tr(s), |w| unsafe {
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
