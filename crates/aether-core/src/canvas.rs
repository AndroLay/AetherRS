//! Lightweight canvas for AetherRS Settings: one 32-bit DIB + a custom anti-aliased rasterizer for
//! rounded rectangles/circles, text from glyphs.rs. Deliberately without Direct2D/WARP so process
//! RAM stays small (software D2D creates worker threads + per-core buffers).
//! All input coordinates are in DIP; multiplied by `scale` here.

use std::cell::{Cell, RefCell};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Gdi::*;

use crate::contrast::{Contrast, Shape};
use crate::uia::Role;

pub type Color = D2D1_COLOR_F;
pub type Rect = D2D_RECT_F;

#[inline]
pub fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
}

thread_local! {
    /// Per-UI-thread cached DIB backbuffer for single-window apps.
    static CANVAS_CACHE: RefCell<Option<Canvas>> = const { RefCell::new(None) };
}

/// A typeface in one size; `center` = in the middle of its place.
pub struct Font {
    face: crate::glyphs::Face,
    center: bool,
}

impl Font {
    pub fn new(face: &str, size: f32, weight: i32, center: bool, scale: f32) -> Font {
        let resolved = crate::glyphs::resolve_font_family(face);
        Font { face: crate::glyphs::Face { name: resolved.into(), size: (size * scale * 100.0).round().max(100.0) as u32, weight }, center }
    }
}

thread_local! {
    /// Off only in the test that compares the shortcut for the middle of a row with the full calculation.
    static FAST: Cell<bool> = const { Cell::new(true) };
}

pub struct Canvas {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    /// Pixel clip (l, t, r, b).
    clip: Cell<(i32, i32, i32, i32)>,
    /// Premultiplied-alpha mode for DWM Mica backdrop (`DwmExtendFrameIntoClientArea`).
    mica: Cell<bool>,
    /// The contrast theme of Windows for this picture, and the ground the window believes to have.
    contrast: Cell<Option<(Contrast, Color)>>,
}

/// Colors of the window that is being drawn, once it has a `backdrop`.
#[derive(Clone, Copy)]
struct Look {
    accent: Color,
    partner: Color,
    /// As Windows wants it for the title bar.
    caption: u32,
}

thread_local! {
    static LOOK: Cell<Option<Look>> = const { Cell::new(None) };
    /// The window whose title bar has which color.
    static CAPTION: Cell<(isize, u32)> = const { Cell::new((0, 0)) };
}

fn near(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() < 0.02
}

fn lerp(a: Color, b: Color, t: f32) -> Color {
    let f = |x: f32, y: f32| x + (y - x) * t;
    Color { r: f(a.r, b.r), g: f(a.g, b.g), b: f(a.b, b.b), a: f(a.a, b.a) }
}

/// What moves in the window of this thread.
#[derive(Default)]
struct Motion {
    gliding: bool,
    painted: Option<std::time::Instant>,
    /// Seconds since the last picture.
    step: f32,
    places: std::collections::HashMap<usize, f32>,
}

thread_local! {
    static MOTION: RefCell<Motion> = RefCell::default();
}

pub fn accent(dark: bool) -> Color {
    thread_local! {
        static KEPT: Cell<Option<(bool, std::time::Instant, (u8, u8, u8))>> = const { Cell::new(None) };
    }
    // Asked for many times while one picture is drawn, and it takes several looks into the registry.
    let now = std::time::Instant::now();
    let (r, g, b) = match KEPT.with(Cell::get) {
        Some((d, t, c)) if d == dark && now.duration_since(t).as_millis() < 120 => c,
        _ => {
            let c = crate::app_frame::adaptive_accent(dark);
            KEPT.with(|k| k.set(Some((dark, now, c))));
            c
        }
    };
    Color { r: f32::from(r) / 255.0, g: f32::from(g) / 255.0, b: f32::from(b) / 255.0, a: 1.0 }
}

/// A calm surface in the colors of the AetherRS sign: black with its purple, or white with its blue. `lift` 0 = the ground of a window; more = closer to the eye: cards
/// about 0.05, menus and dialogs 0.09.
pub fn tint(dark: bool, lift: f32) -> Color {
    let white = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    if dark {
        // #0C0B19, the same as `GROUND` of Settings and the tokens of aether-ui.
        lerp(rgb(0x0C, 0x0B, 0x19), white, lift)
    } else {
        lerp(rgb(0xEE, 0xF3, 0xFD), white, (lift * 9.0).min(1.0))
    }
}

fn ground_top(dark: bool) -> Color {
    lerp(tint(dark, 0.0), if dark { rgb(0x7F, 0x52, 0xF7) } else { rgb(0x3B, 0x7B, 0xFF) }, if dark { 0.07 } else { 0.05 })
}

/// The second tone of an accent color: its neighbor on the color wheel, equally bright, so text on it stays readable.
fn partner(c: Color) -> Color {
    // Turning the wheel by 28 degrees, with the brightness kept.
    let (s, k) = ((-28f32).to_radians().sin(), 28f32.to_radians().cos());
    let y = 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
    let (i, q) = (0.596 * c.r - 0.274 * c.g - 0.322 * c.b, 0.211 * c.r - 0.523 * c.g + 0.312 * c.b);
    let (i, q) = (i * k - q * s, i * s + q * k);
    let f = |v: f32| v.clamp(0.0, 1.0);
    Color { r: f(y + 0.956 * i + 0.621 * q), g: f(y - 0.272 * i - 0.647 * q), b: f(y - 1.106 * i + 1.703 * q), a: 1.0 }
}

fn c8(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32
}

/// The picture of a window is as large as the window: 8 MB for one that fills the screen. It is only needed while
/// drawing, so it goes when nothing was drawn for this long. The next drawing makes it anew in about a millisecond.
const REST_MS: u32 = 1500;

/// Note that something was drawn. One timer for each thread looks now and then whether it has become quiet.
fn rest_soon() {
    DRAWN.set(Some(std::time::Instant::now()));
    if REST.get() == 0 {
        // SAFETY: a timer of this thread without a window; it runs in the thread's own message loop.
        REST.set(unsafe { windows::Win32::UI::WindowsAndMessaging::SetTimer(None, 0, REST_MS, Some(rest)) });
    }
}

unsafe extern "system" fn rest(_: windows::Win32::Foundation::HWND, _: u32, id: usize, _: u32) {
    if DRAWN.get().is_some_and(|t| t.elapsed().as_millis() < u128::from(REST_MS)) {
        return;
    }
    let free = CANVAS_CACHE.with(|slot| slot.try_borrow_mut().map(|mut c| *c = None).is_ok());
    if free {
        // SAFETY: the timer that called us.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::KillTimer(None, id) };
        REST.set(0);
    }
}

thread_local! {
    static DRAWN: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    static REST: Cell<usize> = const { Cell::new(0) };
}

impl Canvas {
    pub fn new(w: i32, h: i32, scale: f32) -> Option<Canvas> {
        let (w, h) = (w.max(1), h.max(1));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: memory DC + DIB section owned by the canvas; released in Drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bmp.into());
            SetBkMode(dc, TRANSPARENT);
            Some(Canvas {
                dc,
                bmp,
                old,
                bits: bits as *mut u32,
                w,
                h,
                scale,
                clip: Cell::new((0, 0, w, h)),
                mica: Cell::new(false),
                contrast: Cell::new(None),
            })
        }
    }

    /// Reuse the thread-local DIB backbuffer when `(w, h, scale)` matches, avoiding 4-8 MB DIB
    /// reallocation on every `WM_PAINT`.
    pub fn with_cached<R>(w: i32, h: i32, scale: f32, f: impl FnOnce(&Canvas) -> R) -> Option<R> {
        CANVAS_CACHE.with(|slot| {
            let mut guard = slot.borrow_mut();
            let rebuild = match guard.as_ref() {
                Some(cv) => cv.w != w || cv.h != h || (cv.scale - scale).abs() > 0.001,
                None => true,
            };
            if rebuild {
                *guard = Canvas::new(w, h, scale);
            }
            let cv = guard.as_ref()?;
            cv.set_clip(None);
            let r = f(cv);
            rest_soon();
            Some(r)
        })
    }

    /// The same picture for a program that draws with it over several functions. Give it back with `keep`.
    pub fn lend(w: i32, h: i32, scale: f32) -> Option<Canvas> {
        let kept = CANVAS_CACHE.with(|slot| slot.try_borrow_mut().ok().and_then(|mut c| c.take()));
        let c = kept.filter(|c| c.w == w && c.h == h && (c.scale - scale).abs() <= 0.001).or_else(|| Canvas::new(w, h, scale))?;
        c.set_clip(None);
        Some(c)
    }

    /// Drawing is done: keep the picture for the next time, until it is quiet for a while.
    pub fn keep(self) {
        CANVAS_CACHE.with(|slot| {
            if let Ok(mut c) = slot.try_borrow_mut() {
                *c = Some(self);
            }
        });
        rest_soon();
    }

    /// Release the thread-local cached DIB backbuffer and compact freed heap segments
    /// (avoids `SetProcessWorkingSetSize(-1, -1)` which spikes Windows Memory Compression).
    pub fn release_cached_and_trim() {
        CANVAS_CACHE.with(|slot| {
            *slot.borrow_mut() = None;
        });
        crate::glyphs::release();
        // SAFETY: only asks Windows to tidy the heap of this program.
        unsafe {
            if let Ok(heap) = windows::Win32::System::Memory::GetProcessHeap() {
                let _ = windows::Win32::System::Memory::HeapCompact(
                    heap,
                    windows::Win32::System::Memory::HEAP_FLAGS(0),
                );
            }
        }
    }

    /// Enable premultiplied-alpha rendering so `clear_transparent()` reveals DWM Mica behind the client area.
    pub fn set_mica(&self, on: bool) {
        self.mica.set(on);
    }

    /// The ground of an AetherRS window: soft, a little stronger at the top. The title bar
    /// gets the same color (see `blit`), so window and content are one piece.
    pub fn backdrop(&self, dark: bool) {
        self.step();
        if let Some(h) = self.begin(Some(tint(dark, 0.0))) {
            let g = h.ground;
            LOOK.with(|l| l.set(Some(Look { accent: h.mark, partner: h.mark, caption: c8(g.r) | c8(g.g) << 8 | c8(g.b) << 16 })));
            return;
        }
        let (accent, ground, top) = (accent(dark), tint(dark, 0.0), ground_top(dark));
        let deep = (self.px(360.0) as i32).max(1);
        // SAFETY: bits points to the DIB's w*h pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) };
        for (y, row) in px.chunks_exact_mut(self.w as usize).enumerate() {
            let t = 1.0 - (y as f32 / deep as f32).min(1.0);
            let c = lerp(ground, top, t * t * (3.0 - 2.0 * t));
            row.fill(0xFF00_0000 | c8(c.r) << 16 | c8(c.g) << 8 | c8(c.b));
        }
        LOOK.with(|l| l.set(Some(Look { accent, partner: partner(accent), caption: c8(top.r) | c8(top.g) << 8 | c8(top.b) << 16 })));
    }

    /// A new picture on `base`. The answer is the contrast theme, if there is one; the ground is painted then.
    fn begin(&self, base: Option<Color>) -> Option<Contrast> {
        crate::uia::begin();
        let h = crate::contrast::now();
        self.contrast.set(h.map(|h| (h, base.unwrap_or(h.ground))));
        if let Some(h) = h {
            self.flood(h.ground);
        }
        h
    }

    fn flood(&self, c: Color) {
        let v = (0xFFu32 << 24) | (c8(c.r) << 16) | (c8(c.g) << 8) | c8(c.b);
        // SAFETY: bits points to the DIB's w*h pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) };
        px.fill(v);
    }

    /// What is on the picture at a pixel now.
    fn at(&self, x: f32, y: f32) -> Color {
        let (x, y) = ((x as i32).clamp(0, self.w - 1), (y as i32).clamp(0, self.h - 1));
        // SAFETY: inside the picture.
        let p = unsafe { *self.bits.add((y * self.w + x) as usize) };
        rgb((p >> 16) as u8, (p >> 8) as u8, p as u8)
    }

    /// A shape in the colors of the contrast theme.
    fn contrast_shape(&self, r: Rect, rad: f32, c: Color, (h, base): (Contrast, Color)) {
        let (w, ht) = (r.right - r.left, r.bottom - r.top);
        let all = self.px(w) >= self.w as f32 * 0.98 && self.px(ht) >= self.h as f32 * 0.98;
        let under = self.at(self.px((r.left + r.right) / 2.0), self.px((r.top + r.bottom) / 2.0));
        let is = h.shape(c, base, under, w.min(ht) <= 3.0);
        match is {
            Shape::Nothing => {}
            Shape::AsItIs | Shape::Ring(_) if all => {}
            Shape::AsItIs => self.rrect(r, rad, c, None),
            Shape::Plain(c) => self.rrect(r, rad, c, None),
            Shape::Framed(c, _) if all => self.rrect(r, rad, c, None),
            Shape::Ring(line) | Shape::Framed(_, line) => {
                if let Shape::Framed(c, _) = is {
                    self.rrect(r, rad, c, None);
                }
                // Inside its place, so that the line isn't cut off by the next one.
                let i = 0.5;
                self.rrect(Rect { left: r.left + i, top: r.top + i, right: r.right - i, bottom: r.bottom - i }, rad, line, Some(1.0));
            }
        }
    }

    /// Where something that scrolls is right now: it glides to `to` and keeps the window drawing until it is there.
    pub fn glide(&self, id: usize, to: f32) -> f32 {
        if !crate::anim::is_enabled() {
            return to;
        }
        MOTION.with(|m| {
            let mut m = m.borrow_mut();
            let dt = m.step;
            let v = m.places.entry(id).or_insert(to);
            // Another page or a very long way: be there at once.
            if (*v - to).abs() < 0.4 || (*v - to).abs() > 4000.0 {
                *v = to;
                return to;
            }
            *v = crate::anim::exp_smooth(*v, to, 20.0, dt);
            let at = *v;
            m.gliding = true;
            at
        })
    }

    /// A new picture begins: how long the last one was shown decides how far something that scrolls goes on.
    fn step(&self) {
        MOTION.with(|m| {
            let mut m = m.borrow_mut();
            let now = std::time::Instant::now();
            let pause = m.painted.map_or(1.0, |t| now.duration_since(t).as_secs_f32());
            // After a rest the first step is a small one.
            m.step = if pause > 0.06 { 0.008 } else { pause.max(0.002) };
            m.painted = Some(now);
            m.gliding = false;
        });
    }

    /// A shape whose color changes from left to right.
    pub fn fill_across(&self, r: Rect, rad: f32, a: Color, b: Color) {
        let clip = self.clip.get();
        let (l, w) = (self.px(r.left).floor() as i32, (self.px(r.right - r.left)).max(1.0));
        let step = 3;
        let mut x = l.max(clip.0);
        while x < clip.2 && (x as f32) < self.px(r.right) + 1.0 {
            self.clip.set((x, clip.1, (x + step).min(clip.2), clip.3));
            self.rrect(r, rad, lerp(a, b, ((x - l) as f32 / w).clamp(0.0, 1.0)), None);
            x += step;
        }
        self.clip.set(clip);
    }

    /// Clear the entire canvas to fully transparent (`0x00000000`) so DWM Mica shows through.
    pub fn clear_transparent(&self) {
        if self.begin(None).is_some() {
            return;
        }
        // SAFETY: bits points to the DIB's w*h pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) };
        px.fill(0);
    }

    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// Clip subsequent drawing to `r` (DIP); `None` = whole canvas.
    pub fn set_clip(&self, r: Option<Rect>) {
        let c = match r {
            Some(r) => (
                (self.px(r.left).floor() as i32).max(0),
                (self.px(r.top).floor() as i32).max(0),
                (self.px(r.right).ceil() as i32).min(self.w),
                (self.px(r.bottom).ceil() as i32).min(self.h),
            ),
            None => (0, 0, self.w, self.h),
        };
        self.clip.set(c);
        // SAFETY: DC owned by the canvas.
        unsafe {
            SelectClipRgn(self.dc, None);
            if r.is_some() {
                IntersectClipRect(self.dc, c.0, c.1, c.2, c.3);
            }
        }
    }

    pub fn clear(&self, c: Color) {
        if self.begin(Some(c)).is_none() {
            self.flood(c);
        }
    }

    #[inline]
    fn blend(&self, i: usize, c: Color, cov: f32) {
        let a_f = (c.a * cov).clamp(0.0, 1.0);
        let a = (a_f * 255.0 + 0.5) as u32;
        if a == 0 {
            return;
        }
        let sr = c8(c.r);
        let sg = c8(c.g);
        let sb = c8(c.b);
        if a >= 255 {
            // Fast path: fully covered opaque pixel, no destination read.
            // SAFETY: index already limited by the clip.
            unsafe { *self.bits.add(i) = (0xFFu32 << 24) | (sr << 16) | (sg << 8) | sb };
            return;
        }
        // SAFETY: index already limited by the clip (inside w*h).
        unsafe {
            let p = self.bits.add(i);
            let d = *p;
            let inv = 255 - a;
            let dr = (d >> 16) & 0xFF;
            let dg = (d >> 8) & 0xFF;
            let db = d & 0xFF;
            if self.mica.get() {
                // Porter-Duff source-over in premultiplied BGRA using integer fixed-point arithmetic.
                let da = (d >> 24) & 0xFF;
                let oa = (a + ((da * inv + 128) >> 8)).min(255);
                let or = ((sr * a + dr * inv + 128) >> 8).min(255);
                let og = ((sg * a + dg * inv + 128) >> 8).min(255);
                let ob = ((sb * a + db * inv + 128) >> 8).min(255);
                *p = (oa << 24) | (or << 16) | (og << 8) | ob;
            } else {
                let or = ((sr * a + dr * inv + 128) >> 8).min(255);
                let og = ((sg * a + dg * inv + 128) >> 8).min(255);
                let ob = ((sb * a + db * inv + 128) >> 8).min(255);
                *p = (0xFFu32 << 24) | (or << 16) | (og << 8) | ob;
            }
        }
    }

    /// Cached quarter-corner coverage table for integer pixel radii `1..=24` (avoids per-pixel `.sqrt()`).
    fn corner_mask(rad_px: usize) -> &'static [f32] {
        use std::sync::OnceLock;
        static MASKS: OnceLock<Vec<Vec<f32>>> = OnceLock::new();
        let table = MASKS.get_or_init(|| {
            let mut v = Vec::with_capacity(25);
            v.push(Vec::new());
            for r in 1..=24usize {
                let rf = r as f32;
                let side = r + 2;
                let mut m = vec![0.0f32; side * side];
                for dy in 0..side {
                    for dx in 0..side {
                        let ox = dx as f32 + 0.5;
                        let oy = dy as f32 + 0.5;
                        let sd = (ox * ox + oy * oy).sqrt() - rf;
                        m[dy * side + dx] = (0.5 - sd).clamp(0.0, 1.0);
                    }
                }
                v.push(m);
            }
            v
        });
        &table[rad_px]
    }

    /// Fill (stroke = None) or outline (stroke = Some(width)) an anti-aliased rounded rectangle.
    fn rrect(&self, r: Rect, rad: f32, c: Color, stroke: Option<f32>) {
        let (l, t, rr, b) = (self.px(r.left), self.px(r.top), self.px(r.right), self.px(r.bottom));
        if rr <= l || b <= t {
            return;
        }
        let rad = crate::corners::round(rr - l, b - t, self.px(rad), self.scale).min((rr - l) / 2.0).min((b - t) / 2.0).max(0.0);
        let sw = stroke.map(|w| self.px(w).max(1.0));
        let (cx, cy) = ((l + rr) / 2.0, (t + b) / 2.0);
        let (hx, hy) = ((rr - l) / 2.0 - rad, (b - t) / 2.0 - rad);
        let pad = sw.unwrap_or(0.0) / 2.0 + 1.0;
        let (cl, ct, cr, cb) = self.clip.get();
        let x0 = ((l - pad).floor() as i32).max(cl);
        let x1 = ((rr + pad).ceil() as i32).min(cr);
        let y0 = ((t - pad).floor() as i32).max(ct);
        let y1 = ((b + pad).ceil() as i32).min(cb);
        // Middle band without corners: pixels inside are fully filled (fill) or empty (outline).
        let inner = rad.max(sw.unwrap_or(0.0)) + 1.0;
        let sr = c8(c.r);
        let sg = c8(c.g);
        let sb = c8(c.b);
        let base_a = c8(c.a);
        if base_a == 0 {
            return;
        }
        let inv_base = 255 - base_a;
        let sr_a = sr * base_a;
        let sg_a = sg * base_a;
        let sb_a = sb * base_a;
        let mica = self.mica.get();
        let solid = (0xFFu32 << 24) | (sr << 16) | (sg << 8) | sb;
        // Use precomputed quarter-corner alpha mask for filled rounded rects with common integer radii.
        let cached_rad = if sw.is_none() {
            let rounded = rad.round();
            if (rad - rounded).abs() < 0.08 && rounded >= 1.0 && rounded <= 24.0 {
                Some(rounded as usize)
            } else {
                None
            }
        } else {
            None
        };
        let mask_opt = cached_rad.map(|r| (r + 2, Self::corner_mask(r)));
        let mid_end = ((rr - inner).ceil() as i32).min(x1);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let band = py > t + inner && py < b - inner;
            let row = (y * self.w) as usize;
            let mut x = x0;
            while x < x1 {
                let pxx = x as f32 + 0.5;
                if band && pxx > l + inner && x < mid_end {
                    if sw.is_none() {
                        // SAFETY: span [x, mid_end) lies inside the clip and this row.
                        let span = unsafe { std::slice::from_raw_parts_mut(self.bits.add(row + x as usize), (mid_end - x) as usize) };
                        if base_a >= 255 {
                            span.fill(solid);
                        } else if mica {
                            for p in span.iter_mut() {
                                let d = *p;
                                let da = (d >> 24) & 0xFF;
                                let dr = (d >> 16) & 0xFF;
                                let dg = (d >> 8) & 0xFF;
                                let db = d & 0xFF;
                                let oa = (base_a + ((da * inv_base + 128) >> 8)).min(255);
                                let or = ((sr_a + dr * inv_base + 128) >> 8).min(255);
                                let og = ((sg_a + dg * inv_base + 128) >> 8).min(255);
                                let ob = ((sb_a + db * inv_base + 128) >> 8).min(255);
                                *p = (oa << 24) | (or << 16) | (og << 8) | ob;
                            }
                        } else {
                            for p in span.iter_mut() {
                                let d = *p;
                                let dr = (d >> 16) & 0xFF;
                                let dg = (d >> 8) & 0xFF;
                                let db = d & 0xFF;
                                let or = ((sr_a + dr * inv_base + 128) >> 8).min(255);
                                let og = ((sg_a + dg * inv_base + 128) >> 8).min(255);
                                let ob = ((sb_a + db * inv_base + 128) >> 8).min(255);
                                *p = (0xFFu32 << 24) | (or << 16) | (og << 8) | ob;
                            }
                        }
                    }
                    x = mid_end;
                    continue;
                }
                if FAST.get() && pxx > l + inner && x < mid_end {
                    // Between the corners every pixel of a row is covered alike.
                    let sd = (py - cy).abs() - hy - rad;
                    let cov = match sw {
                        None => (0.5 - sd).clamp(0.0, 1.0),
                        Some(w) => (w / 2.0 + 0.5 - sd.abs()).clamp(0.0, 1.0).min(w),
                    };
                    if cov > 0.0 {
                        for i in x..mid_end {
                            self.blend(row + i as usize, c, cov);
                        }
                    }
                    x = mid_end;
                    continue;
                }
                let qx = (pxx - cx).abs() - hx;
                let qy = (py - cy).abs() - hy;
                let cov = if let Some((side, mask)) = mask_opt {
                    if qx > 0.0 && qy > 0.0 {
                        let ix = qx.floor() as usize;
                        let iy = qy.floor() as usize;
                        if ix < side && iy < side {
                            mask[iy * side + ix]
                        } else {
                            0.0
                        }
                    } else {
                        let sd = qx.max(qy) - rad;
                        (0.5 - sd).clamp(0.0, 1.0)
                    }
                } else {
                    let (ox, oy) = (qx.max(0.0), qy.max(0.0));
                    let sd = (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - rad;
                    match sw {
                        None => (0.5 - sd).clamp(0.0, 1.0),
                        Some(w) => (w / 2.0 + 0.5 - sd.abs()).clamp(0.0, 1.0).min(w),
                    }
                };
                if cov > 0.0 {
                    self.blend(row + x as usize, c, cov);
                }
                x += 1;
            }
        }
    }

    /// Buttons and marks in the accent color get its two tones, as in Settings, once a window has a `backdrop`.
    pub fn fill(&self, r: Rect, rad: f32, c: Color) {
        if let Some(h) = self.contrast.get() {
            return self.contrast_shape(r, rad, c, h);
        }
        if let Some(l) = LOOK.with(|l| l.get()).filter(|l| rad >= 4.0 && r.right - r.left >= 24.0 && r.bottom - r.top >= 18.0 && c.a > 0.98 && near(c, l.accent)) {
            return self.fill_across(r, rad, l.partner, l.accent);
        }
        self.rrect(r, rad, c, None);
    }

    pub fn stroke(&self, r: Rect, rad: f32, c: Color, w: f32) {
        // A line that can hardly be seen is a shadow.
        let c = match self.contrast.get() {
            Some(_) if c.a < 0.02 || c.a < 0.5 && c.r + c.g + c.b < 0.1 => return,
            Some((h, _)) => h.line(c),
            None => c,
        };
        self.rrect(r, rad, c, Some(w));
    }

    pub fn circle(&self, cx: f32, cy: f32, rad: f32, c: Color) {
        let r = Rect { left: cx - rad, top: cy - rad, right: cx + rad, bottom: cy + rad };
        match self.contrast.get() {
            Some(h) => self.contrast_shape(r, rad, c, h),
            None => self.rrect(r, rad, c, None),
        }
    }

    /// A ring that is `part` full (0 to 1), clockwise from the top. `w` is its thickness.
    #[allow(clippy::too_many_arguments)]
    pub fn ring(&self, cx: f32, cy: f32, rad: f32, w: f32, part: f32, track: Color, fill: Color) {
        let (track, fill) = self.contrast.get().map_or((track, fill), |(h, _)| (h.faint, h.mark));
        let (x0, y0, r, half) = (self.px(cx), self.px(cy), self.px(rad), self.px(w) / 2.0);
        let (cl, ct, cr, cb) = self.clip.get();
        let out = r + half + 1.0;
        let end = part.clamp(0.0, 1.0) * std::f32::consts::TAU;
        for y in ((y0 - out).floor() as i32).max(ct)..((y0 + out).ceil() as i32).min(cb) {
            for x in ((x0 - out).floor() as i32).max(cl)..((x0 + out).ceil() as i32).min(cr) {
                let (dx, dy) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                let d = (dx * dx + dy * dy).sqrt();
                let cov = (half + 0.5 - (d - r).abs()).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                // How far this pixel is before the end of the filled part, in pixels along the ring.
                let at = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
                let lit = if part >= 1.0 { 1.0 } else { ((end - at) * d + 0.5).clamp(0.0, 1.0) };
                let i = (y * self.w + x) as usize;
                if lit < 1.0 {
                    self.blend(i, track, cov);
                }
                if lit > 0.0 {
                    self.blend(i, fill, cov * lit);
                }
            }
        }
    }

    /// Straight line. Horizontal and vertical lines are crisp rectangles; slanted ones are anti-aliased
    /// with round ends.
    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, w: f32) {
        let c = self.contrast.get().map_or(c, |(h, _)| {
            if near(c, h.mark) { h.mark } else { h.ink_on(self.at(self.px(x0), self.px(y0))) }
        });
        if x0 != x1 && y0 != y1 {
            return self.slanted_line(x0, y0, x1, y1, c, w);
        }
        let h = w / 2.0;
        let r = Rect { left: x0.min(x1) - if x0 == x1 { h } else { 0.0 }, top: y0.min(y1) - if y0 == y1 { h } else { 0.0 }, right: x0.max(x1) + if x0 == x1 { h } else { 0.0 }, bottom: y0.max(y1) + if y0 == y1 { h } else { 0.0 } };
        self.rrect(r, 0.0, c, None);
    }

    fn slanted_line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, w: f32) {
        let (ax, ay, bx, by) = (self.px(x0), self.px(y0), self.px(x1), self.px(y1));
        let half = (self.px(w) / 2.0).max(0.5);
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        let (cl, ct, cr, cb) = self.clip.get();
        let pad = half + 1.0;
        for y in ((ay.min(by) - pad).floor() as i32).max(ct)..((ay.max(by) + pad).ceil() as i32).min(cb) {
            for x in ((ax.min(bx) - pad).floor() as i32).max(cl)..((ax.max(bx) + pad).ceil() as i32).min(cr) {
                let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                // Distance from the pixel center to the segment.
                let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                let d = ((px - dx * t).powi(2) + (py - dy * t).powi(2)).sqrt();
                let cov = (half + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend((y * self.w + x) as usize, c, cov);
                }
            }
        }
    }

    /// Single-line text, vertically centered, cut with "…" when it does not fit.
    pub fn text(&self, s: &str, f: &Font, r: Rect, c: Color) {
        let s = crate::lang::tr(s);
        let (left, right) = (self.px(r.left).round(), self.px(r.right).round());
        if s.is_empty() || right <= left || c.a <= 0.0 {
            return;
        }
        let Some(m) = crate::glyphs::line(&f.face, &s, right - left) else { return };
        let x = if f.center { left + ((right - left - m.wide) / 2.0).max(0.0) } else { left };
        let y = (self.px(r.top) + self.px(r.bottom) - m.high) / 2.0;
        crate::uia::wrote(&s, [x / self.scale, r.top, (x + m.wide) / self.scale, r.bottom]);
        // Beside the first letter there is only what lies below the writing.
        let c = self.contrast.get().map_or(c, |(h, _)| h.ink_on(self.at(x - 1.0, y + m.high / 2.0)));
        let (x, y) = (x.round() as i32 + m.x, y.round() as i32 + m.y);
        // Dark letters on a light ground look thinner than they are; light ones on a dark ground don't.
        let light = c.r * 0.30 + c.g * 0.59 + c.b * 0.11;
        let more = 0.5 * (3.0 - 4.0 * light).clamp(0.0, 1.0);
        let strong: [f32; 256] = std::array::from_fn(|i| {
            let a = i as f32 / 255.0;
            a * (more + 1.0) / (a * more + 1.0)
        });
        let (cl, ct, cr, cb) = self.clip.get();
        let (x0, x1) = (x.max(cl).max(left as i32 - 2), (x + m.w).min(cr).min(right as i32 + 2));
        for row in y.max(ct)..(y + m.h).min(cb) {
            let from = ((row - y) * m.w) as usize;
            for col in x0..x1 {
                let a = m.px[from + (col - x) as usize];
                if a != 0 {
                    self.blend((row * self.w + col) as usize, c, strong[a as usize]);
                }
            }
        }
    }

    /// Says where the text cursor of the box being drawn is, for an input method (`ime`). In DIP.
    pub fn text_cursor(&self, x: f32, top: f32, bottom: f32) {
        crate::ime::here(x * self.scale, top * self.scale, bottom * self.scale);
    }

    /// Text width in DIP.
    pub fn text_w(&self, s: &str, f: &Font) -> f32 {
        crate::glyphs::width(&f.face, &crate::lang::tr(s)).unwrap_or(0.0) / self.scale
    }

    /// Draw a crisp 32-bit HICON at `(x, y)` sized to `size` DIP using direct DIB extraction,
    /// high-quality premultiplied bilinear resampling, and clean Porter-Duff alpha compositing
    /// (zero GDI Stretch/DrawIconEx blur and zero black/jagged halos on Mica).
    pub fn icon(&self, h: windows::Win32::UI::WindowsAndMessaging::HICON, x: f32, y: f32, size: f32) {
        let s = self.px(size).round().max(1.0) as i32;
        let ix = self.px(x).round() as i32;
        let iy = self.px(y).round() as i32;
        if self.icon_crisp(h, ix, iy, s) {
            return;
        }
        // Fallback: DrawIconEx if icon has an unusual format without readable DIBs.
        // SAFETY: the canvas has its picture selected while it lives.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DrawIconEx(
                self.dc,
                ix,
                iy,
                h,
                s,
                s,
                0,
                None,
                windows::Win32::UI::WindowsAndMessaging::DI_NORMAL,
            );
        }
    }

    fn icon_crisp(&self, h: windows::Win32::UI::WindowsAndMessaging::HICON, ix: i32, iy: i32, dst_s: i32) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};
        let mut ii = ICONINFO::default();
        // SAFETY: the output is ours; its two bitmaps are deleted below.
        if unsafe { GetIconInfo(h, &mut ii) }.is_err() {
            return false;
        }
        let color_bmp = ii.hbmColor;
        let mask_bmp = ii.hbmMask;
        let mut ok = false;
        // SAFETY: the bitmap is ours, and each buffer is as long as the call was told.
        unsafe {
            if !color_bmp.0.is_null() {
                let mut bm = BITMAP::default();
                if GetObjectW(color_bmp.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) > 0
                    && bm.bmWidth > 0
                    && bm.bmHeight > 0
                {
                    let sw = bm.bmWidth;
                    let sh = bm.bmHeight;
                    let n = (sw * sh) as usize;
                    let mut px = vec![0u32; n];
                    let mut bi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: sw,
                            biHeight: -sh, // top-down
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    if GetDIBits(self.dc, color_bmp, 0, sh as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS) > 0 {
                        // Detect if alpha channel is populated; if all zeros, synthesize alpha from hbmMask.
                        let has_alpha = px.iter().any(|&p| (p >> 24) != 0);
                        if !has_alpha && !mask_bmp.0.is_null() {
                            let mut mpx = vec![0u32; n];
                            if GetDIBits(self.dc, mask_bmp, 0, sh as u32, Some(mpx.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS) > 0 {
                                for (p, &m) in px.iter_mut().zip(mpx.iter()) {
                                    // Mask white (0xFFFFFF) = transparent; black (0x000000) = opaque.
                                    if (m & 0x00FF_FFFF) == 0 {
                                        *p |= 0xFF00_0000;
                                    } else {
                                        *p = 0;
                                    }
                                }
                            }
                        } else if !has_alpha {
                            for p in px.iter_mut() {
                                if (*p & 0x00FF_FFFF) != 0 {
                                    *p |= 0xFF00_0000;
                                }
                            }
                        }
                        // Convert straight BGRA -> premultiplied BGRA for artifact-free bilinear filtering.
                        let mut premul = vec![0u32; n];
                        for (dst, &src) in premul.iter_mut().zip(px.iter()) {
                            let a = (src >> 24) & 0xFF;
                            if a == 0 {
                                *dst = 0;
                            } else if a == 255 {
                                *dst = src;
                            } else {
                                let r = (((src >> 16) & 0xFF) * a + 127) / 255;
                                let g = (((src >> 8) & 0xFF) * a + 127) / 255;
                                let b = ((src & 0xFF) * a + 127) / 255;
                                *dst = (a << 24) | (r << 16) | (g << 8) | b;
                            }
                        }
                        self.blit_premul_bgra(&premul, sw, sh, ix, iy, dst_s, dst_s);
                        ok = true;
                    }
                }
            }
            if !color_bmp.0.is_null() {
                let _ = DeleteObject(color_bmp.into());
            }
            if !mask_bmp.0.is_null() {
                let _ = DeleteObject(mask_bmp.into());
            }
        }
        ok
    }

    /// Composite a premultiplied top-down BGRA buffer `(sw x sh)` into `(ix, iy, dw, dh)` with
    /// crisp 1:1 copy or area/bilinear resampling and exact alpha blending.
    pub fn blit_premul_bgra(&self, src: &[u32], sw: i32, sh: i32, ix: i32, iy: i32, dw: i32, dh: i32) {
        if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 || src.len() < (sw * sh) as usize {
            return;
        }
        let (cl, ct, cr, cb) = self.clip.get();
        let x0 = ix.max(cl).max(0);
        let y0 = iy.max(ct).max(0);
        let x1 = (ix + dw).min(cr).min(self.w);
        let y1 = (iy + dh).min(cb).min(self.h);
        let mica = self.mica.get();
        let exact = sw == dw && sh == dh;
        let sx_scale = sw as f32 / dw as f32;
        let sy_scale = sh as f32 / dh as f32;
        let downscale = sx_scale > 1.25 || sy_scale > 1.25;

        // SAFETY: `s` and `d` are pixels of two pictures with known sizes, and x0..x1, y0..y1 lie inside both.
        unsafe {
            for yy in y0..y1 {
                let drow = (yy * self.w) as usize;
                let dy = yy - iy;
                for xx in x0..x1 {
                    let dx = xx - ix;
                    let (sa, sr, sg, sb) = if exact {
                        let p = src[(dy * sw + dx) as usize];
                        ((p >> 24) & 0xFF, (p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF)
                    } else if downscale {
                        // Box-area average over source footprint for razor-sharp mip-free downscaling.
                        let fx0 = (dx as f32 * sx_scale).clamp(0.0, sw as f32);
                        let fx1 = ((dx + 1) as f32 * sx_scale).clamp(0.0, sw as f32);
                        let fy0 = (dy as f32 * sy_scale).clamp(0.0, sh as f32);
                        let fy1 = ((dy + 1) as f32 * sy_scale).clamp(0.0, sh as f32);
                        let ix0 = (fx0.floor() as i32).clamp(0, sw - 1);
                        let ix1 = (fx1.ceil() as i32).clamp(ix0 + 1, sw);
                        let iy0 = (fy0.floor() as i32).clamp(0, sh - 1);
                        let iy1 = (fy1.ceil() as i32).clamp(iy0 + 1, sh);
                        let (mut aa, mut rr, mut gg, mut bb, mut wsum) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                        for sy in iy0..iy1 {
                            let wy = (fy1.min((sy + 1) as f32) - fy0.max(sy as f32)).max(0.0);
                            let srow = (sy * sw) as usize;
                            for sx in ix0..ix1 {
                                let wx = (fx1.min((sx + 1) as f32) - fx0.max(sx as f32)).max(0.0);
                                let wt = wx * wy;
                                let p = src[srow + sx as usize];
                                aa += ((p >> 24) & 0xFF) as f32 * wt;
                                rr += ((p >> 16) & 0xFF) as f32 * wt;
                                gg += ((p >> 8) & 0xFF) as f32 * wt;
                                bb += (p & 0xFF) as f32 * wt;
                                wsum += wt;
                            }
                        }
                        let inv = if wsum > 1e-6 { 1.0 / wsum } else { 0.0 };
                        (
                            (aa * inv + 0.5).clamp(0.0, 255.0) as u32,
                            (rr * inv + 0.5).clamp(0.0, 255.0) as u32,
                            (gg * inv + 0.5).clamp(0.0, 255.0) as u32,
                            (bb * inv + 0.5).clamp(0.0, 255.0) as u32,
                        )
                    } else {
                        // Bilinear sample in premultiplied space
                        let u = ((dx as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, (sw - 1) as f32);
                        let v = ((dy as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, (sh - 1) as f32);
                        let x_a = u.floor() as i32;
                        let y_a = v.floor() as i32;
                        let x_b = (x_a + 1).min(sw - 1);
                        let y_b = (y_a + 1).min(sh - 1);
                        let tx = u - x_a as f32;
                        let ty = v - y_a as f32;
                        let p00 = src[(y_a * sw + x_a) as usize];
                        let p10 = src[(y_a * sw + x_b) as usize];
                        let p01 = src[(y_b * sw + x_a) as usize];
                        let p11 = src[(y_b * sw + x_b) as usize];
                        let w00 = (1.0 - tx) * (1.0 - ty);
                        let w10 = tx * (1.0 - ty);
                        let w01 = (1.0 - tx) * ty;
                        let w11 = tx * ty;
                        let ch = |shf: u32| -> u32 {
                            let val = ((p00 >> shf) & 0xFF) as f32 * w00
                                + ((p10 >> shf) & 0xFF) as f32 * w10
                                + ((p01 >> shf) & 0xFF) as f32 * w01
                                + ((p11 >> shf) & 0xFF) as f32 * w11;
                            (val + 0.5).clamp(0.0, 255.0) as u32
                        };
                        (ch(24), ch(16), ch(8), ch(0))
                    };
                    if sa == 0 {
                        continue;
                    }
                    let p = self.bits.add(drow + xx as usize);
                    if sa >= 255 {
                        *p = (0xFFu32 << 24) | (sr << 16) | (sg << 8) | sb;
                    } else {
                        let d = *p;
                        let inv = 255 - sa;
                        let dr = (d >> 16) & 0xFF;
                        let dg = (d >> 8) & 0xFF;
                        let db = d & 0xFF;
                        let or = (sr + ((dr * inv + 127) / 255)).min(255);
                        let og = (sg + ((dg * inv + 127) / 255)).min(255);
                        let ob = (sb + ((db * inv + 127) / 255)).min(255);
                        let oa = if mica {
                            let da = (d >> 24) & 0xFF;
                            (sa + ((da * inv + 127) / 255)).min(255)
                        } else {
                            255
                        };
                        *p = (oa << 24) | (or << 16) | (og << 8) | ob;
                    }
                }
            }
        }
    }

    /// Area chart: `vals` in 0..1 spread evenly from left to right across `r` (DIP), filled with `fill`, then
    /// a top line `w` DIP thick in color `line`. Computed per pixel column (linear interpolation).
    pub fn area(&self, r: Rect, vals: &[f32], fill: Color, line: Color, w: f32) {
        self.area_grad(r, 0.0, vals, fill, fill, line, w);
    }

    /// Corner mask coverage (0..1) for rounded-rectangle clipping at pixel center `(pxx, py)`.
    #[inline]
    fn rrect_cov(pxx: f32, py: f32, l: f32, t: f32, rr: f32, b: f32, rad: f32) -> f32 {
        if rad <= 0.0 {
            return 1.0;
        }
        let cx = if pxx < l + rad {
            l + rad
        } else if pxx > rr - rad {
            rr - rad
        } else {
            return 1.0;
        };
        let cy = if py < t + rad {
            t + rad
        } else if py > b - rad {
            b - rad
        } else {
            return 1.0;
        };
        let dx = pxx - cx;
        let dy = py - cy;
        (rad + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0)
    }

    /// Area chart with a vertical linear gradient from `top_fill` (under the curve) to `bot_fill` (bottom),
    /// clipped anti-aliased to rounded corners `rad` (DIP), plus a `w`-DIP anti-aliased curve stroke.
    pub fn area_grad(&self, r: Rect, rad: f32, vals: &[f32], top_fill: Color, bot_fill: Color, line: Color, w: f32) {
        if vals.len() < 2 {
            return;
        }
        let (l, t, rr, b) = (self.px(r.left), self.px(r.top), self.px(r.right), self.px(r.bottom));
        if rr <= l || b <= t {
            return;
        }
        let rad = crate::corners::round(rr - l, b - t, self.px(rad), self.scale).min((rr - l) / 2.0).min((b - t) / 2.0).max(0.0);
        let (cl, ct, cr, cb) = self.clip.get();
        let x0 = (l.floor() as i32).max(cl);
        let x1 = (rr.ceil() as i32).min(cr);
        let lw = self.px(w).max(1.0);
        let n = (vals.len() - 1) as f32;
        let inv_w = 1.0 / (rr - l);
        let mut prev_y: Option<f32> = None;
        for x in x0..x1 {
            let pxx = x as f32 + 0.5;
            let fx = ((pxx - l) * inv_w).clamp(0.0, 1.0) * n;
            let i = (fx.floor() as usize).min(vals.len() - 2);
            let f = fx - i as f32;
            let v = (vals[i] * (1.0 - f) + vals[i + 1] * f).clamp(0.0, 1.0);
            let y = b - v * (b - t);
            let span_h = (b - y).max(1.0);
            let ys = (y.floor() as i32).max(ct);
            let ye = (b.ceil() as i32).min(cb);
            for yy in ys..ye {
                let py = yy as f32 + 0.5;
                let mut cov = ((yy as f32 + 1.0) - y).clamp(0.0, 1.0);
                if rad > 0.0 {
                    cov *= Self::rrect_cov(pxx, py, l, t, rr, b, rad);
                }
                if cov <= 0.0 {
                    continue;
                }
                let gt = ((py - y) / span_h).clamp(0.0, 1.0);
                let fill = Color {
                    r: top_fill.r + (bot_fill.r - top_fill.r) * gt,
                    g: top_fill.g + (bot_fill.g - top_fill.g) * gt,
                    b: top_fill.b + (bot_fill.b - top_fill.b) * gt,
                    a: top_fill.a + (bot_fill.a - top_fill.a) * gt,
                };
                self.blend((yy * self.w + x) as usize, fill, cov);
            }
            let (top_y, bot_y) = match prev_y {
                Some(p) => (p.min(y) - lw / 2.0, p.max(y) + lw / 2.0),
                None => (y - lw / 2.0, y + lw / 2.0),
            };
            prev_y = Some(y);
            let ls = (top_y.floor() as i32).max(ct);
            let le = (bot_y.ceil() as i32).min(cb);
            for yy in ls..le {
                let mut cov = ((yy as f32 + 1.0).min(bot_y) - (yy as f32).max(top_y)).clamp(0.0, 1.0);
                if rad > 0.0 {
                    cov *= Self::rrect_cov(pxx, yy as f32 + 0.5, l, t, rr, b, rad);
                }
                if cov > 0.0 {
                    self.blend((yy * self.w + x) as usize, line, cov);
                }
            }
        }
    }

    /// Line-only chart curve (`vals` in 0..1) with optional dashed pattern, clipped to rounded corners `rad`.
    pub fn curve(&self, r: Rect, rad: f32, vals: &[f32], line: Color, w: f32, dashed: bool) {
        if vals.len() < 2 {
            return;
        }
        let (l, t, rr, b) = (self.px(r.left), self.px(r.top), self.px(r.right), self.px(r.bottom));
        if rr <= l || b <= t {
            return;
        }
        let rad = crate::corners::round(rr - l, b - t, self.px(rad), self.scale).min((rr - l) / 2.0).min((b - t) / 2.0).max(0.0);
        let (cl, ct, cr, cb) = self.clip.get();
        let x0 = (l.floor() as i32).max(cl);
        let x1 = (rr.ceil() as i32).min(cr);
        let lw = self.px(w).max(1.0);
        let n = (vals.len() - 1) as f32;
        let inv_w = 1.0 / (rr - l);
        let mut prev_y: Option<f32> = None;
        for x in x0..x1 {
            let pxx = x as f32 + 0.5;
            let fx = ((pxx - l) * inv_w).clamp(0.0, 1.0) * n;
            let i = (fx.floor() as usize).min(vals.len() - 2);
            let f = fx - i as f32;
            let v = (vals[i] * (1.0 - f) + vals[i + 1] * f).clamp(0.0, 1.0);
            let y = b - v * (b - t);
            let (top_y, bot_y) = match prev_y {
                Some(p) => (p.min(y) - lw / 2.0, p.max(y) + lw / 2.0),
                None => (y - lw / 2.0, y + lw / 2.0),
            };
            prev_y = Some(y);
            if dashed {
                let dip_x = ((x - x0) as f32 / self.scale) as i32;
                if (dip_x % 10) >= 6 {
                    continue;
                }
            }
            let ls = (top_y.floor() as i32).max(ct);
            let le = (bot_y.ceil() as i32).min(cb);
            for yy in ls..le {
                let mut cov = ((yy as f32 + 1.0).min(bot_y) - (yy as f32).max(top_y)).clamp(0.0, 1.0);
                if rad > 0.0 {
                    cov *= Self::rrect_cov(pxx, yy as f32 + 0.5, l, t, rr, b, rad);
                }
                if cov > 0.0 {
                    self.blend((yy * self.w + x) as usize, line, cov);
                }
            }
        }
    }

    /// Draw a top-down 32-bit BGRX image (`w` x `h` pixels) stretched into `r` (DIP). `mirror` flips it
    /// horizontally; `smooth` uses HALFTONE (slower, for small images), else COLORONCOLOR (live video).
    pub fn image(&self, px: &[u32], w: i32, h: i32, r: Rect, mirror: bool, smooth: bool) {
        self.image_fill(px, w, h, r, mirror, smooth, false, 0.0, 1.0);
    }

    /// Like `image`; `fill` crops the image to cover `r` without distortion (uniform-to-fill) instead of
    /// stretching, `rad` > 0 clips it to a rounded rectangle, and `zoom` > 1 shows only the center (digital zoom).
    #[allow(clippy::too_many_arguments)]
    pub fn image_fill(&self, px: &[u32], w: i32, h: i32, r: Rect, mirror: bool, smooth: bool, fill: bool, rad: f32, zoom: f32) {
        if w <= 0 || h <= 0 || px.len() < (w * h) as usize {
            return;
        }
        let (mut sx, mut sy, mut sw, mut sh) = (0, 0, w, h);
        if fill {
            let (rw, rh) = ((r.right - r.left).max(1.0), (r.bottom - r.top).max(1.0));
            if w as f32 / h as f32 > rw / rh {
                sw = ((h as f32 * rw / rh).round() as i32).clamp(1, w);
                sx = (w - sw) / 2;
            } else {
                sh = ((w as f32 * rh / rw).round() as i32).clamp(1, h);
                sy = (h - sh) / 2;
            }
        }
        if zoom > 1.0 {
            let (zw, zh) = (((sw as f32 / zoom).round() as i32).max(1), ((sh as f32 / zoom).round() as i32).max(1));
            sx += (sw - zw) / 2;
            sy += (sh - zh) / 2;
            sw = zw;
            sh = zh;
        }
        let l = self.px(r.left).round() as i32;
        let t = self.px(r.top).round() as i32;
        let dw = (self.px(r.right).round() as i32 - l).max(1);
        let dh = (self.px(r.bottom).round() as i32 - t).max(1);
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
        let (x, ww) = if mirror { (l + dw, -dw) } else { (l, dw) };
        // SAFETY: `px` holds w*h pixels; the DC and DIB belong to the canvas.
        unsafe {
            let rgn = if rad > 0.0 {
                let d = (self.px(rad) * 2.0).round() as i32;
                let g = CreateRoundRectRgn(l, t, l + dw + 1, t + dh + 1, d, d);
                let c = self.clip.get();
                let cr = CreateRectRgn(c.0, c.1, c.2, c.3);
                let _ = CombineRgn(Some(g), Some(g), Some(cr), RGN_AND);
                let _ = DeleteObject(cr.into());
                SelectClipRgn(self.dc, Some(g));
                Some(g)
            } else {
                None
            };
            SetStretchBltMode(self.dc, if smooth { HALFTONE } else { COLORONCOLOR });
            let _ = SetBrushOrgEx(self.dc, l, t, None);
            StretchDIBits(self.dc, x, t, ww, dh, sx, sy, sw, sh, Some(px.as_ptr() as *const _), &bi, DIB_RGB_COLORS, SRCCOPY);
            let _ = GdiFlush();
            if self.mica.get() {
                let (cl, ct, cr, cb) = self.clip.get();
                let x0 = l.max(cl).max(0);
                let y0 = t.max(ct).max(0);
                let x1 = (l + dw).min(cr).min(self.w);
                let y1 = (t + dh).min(cb).min(self.h);
                for yy in y0..y1 {
                    let row = (yy * self.w) as usize;
                    for xx in x0..x1 {
                        *self.bits.add(row + xx as usize) |= 0xFF00_0000;
                    }
                }
            }
            if let Some(g) = rgn {
                let c = self.clip.get();
                SelectClipRgn(self.dc, None);
                if c != (0, 0, self.w, self.h) {
                    IntersectClipRect(self.dc, c.0, c.1, c.2, c.3);
                }
                let _ = DeleteObject(g.into());
            }
        }
    }

    /// The same as `blit`, for a window with places that can be used: screen readers hear about them, and the Tab key
    /// goes through them.
    pub fn blit_with<T: std::fmt::Debug>(&self, to: HDC, hits: &[(Rect, T)]) {
        self.blit_told(to, hits, |_| Some(Role::Button));
    }

    /// The same, for a window that also says what its places are. `None` = only for the mouse.
    pub fn blit_told<T: std::fmt::Debug>(&self, to: HDC, hits: &[(Rect, T)], role: impl Fn(&T) -> Option<Role>) {
        // SAFETY: a plain question about the DC of our own window.
        let h = unsafe { WindowFromDC(to) };
        let area = |r: &Rect| [r.left, r.top, r.right, r.bottom];
        let here = crate::walk::shown(h, self.scale, || {
            hits.iter().map(|(r, t)| crate::walk::Place { id: crate::uia::id_of(t), role: role(t), at: area(r) }).collect()
        });
        crate::uia::present(h, false, 0.0, self.scale, || {
            let one = |(r, t): &(Rect, T)| {
                let i = crate::uia::Item::new(crate::uia::id_of(t), role(t)?, area(r)).named(&crate::uia::plain(&format!("{t:?}")));
                Some(crate::uia::Item { focused: here == Some((i.id, i.at)), ..i })
            };
            hits.iter().filter_map(one).collect()
        });
        if let Some((_, at)) = here {
            self.focus_frame(at);
        }
        self.blit(to);
    }

    /// The same, for a window that has a name of its own for everything. What ends left of `split` is read first.
    pub fn blit_items(&self, to: HDC, split: f32, items: impl Fn() -> Vec<crate::uia::Item>) {
        // SAFETY: a plain question about the DC of our own window.
        let h = unsafe { WindowFromDC(to) };
        if let Some(at) = crate::uia::offer(h, split, self.scale, items) {
            self.focus_frame(at);
        }
        self.blit(to);
    }

    /// The frame around what the keyboard would use, light or dark after what is behind it.
    fn focus_frame(&self, [l, t, r, b]: [f32; 4]) {
        let (w, h) = (self.w as f32 / self.scale, self.h as f32 / self.scale);
        let at = Rect { left: (l - 2.0).max(1.0), top: (t - 2.0).max(1.0), right: (r + 2.0).min(w - 1.0), bottom: (b + 2.0).min(h - 1.0) };
        if at.right <= at.left || at.bottom <= at.top {
            return;
        }
        let x = ((at.left * self.scale) as i32).clamp(0, self.w - 1);
        let y = ((at.top + at.bottom) / 2.0 * self.scale) as i32;
        // SAFETY: bits points to the DIB's w*h pixels, and the point is inside.
        let [b, g, r, _] = unsafe { *self.bits.add((y.clamp(0, self.h - 1) * self.w + x) as usize) }.to_le_bytes();
        let light = u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) > 1280;
        self.set_clip(None);
        self.stroke(at, 7.0, if light { rgb(16, 16, 20) } else { rgb(255, 255, 255) }, 2.0);
    }

    /// The picture as a file, for looking at pages without a window.
    pub fn save_bmp(&self, to: &std::path::Path) -> std::io::Result<()> {
        // SAFETY: bits points to the DIB's w*h pixels.
        let px = unsafe { std::slice::from_raw_parts(self.bits, (self.w * self.h) as usize) };
        let mut b = Vec::with_capacity(54 + px.len() * 4);
        b.extend(b"BM");
        for n in [54 + px.len() as i32 * 4, 0, 54, 40, self.w, -self.h, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            b.extend(n.to_le_bytes());
        }
        b.extend(px.iter().flat_map(|p| (p | 0xFF00_0000).to_le_bytes()));
        std::fs::write(to, b)
    }

    /// Snapshot raw premultiplied pixels of `(x, y, w, h)` for fast partial-region redraws.
    pub fn copy_rect(&self, x: i32, y: i32, w: i32, h: i32) -> Vec<u32> {
        let x0 = x.clamp(0, self.w);
        let y0 = y.clamp(0, self.h);
        let x1 = (x + w).clamp(x0, self.w);
        let y1 = (y + h).clamp(y0, self.h);
        let rw = (x1 - x0) as usize;
        let rh = (y1 - y0) as usize;
        if rw == 0 || rh == 0 {
            return Vec::new();
        }
        let mut out = vec![0u32; rw * rh];
        let stride = self.w as usize;
        // SAFETY: `bits` holds `self.w * self.h` pixels and `(x0..x1, y0..y1)` is clamped within bounds.
        unsafe {
            let src = std::slice::from_raw_parts(self.bits, stride * self.h as usize);
            for row in 0..rh {
                let s0 = (y0 as usize + row) * stride + x0 as usize;
                out[row * rw..(row + 1) * rw].copy_from_slice(&src[s0..s0 + rw]);
            }
        }
        out
    }

    /// Restore raw premultiplied pixels previously captured by `copy_rect`.
    pub fn paste_rect(&self, x: i32, y: i32, w: i32, h: i32, pixels: &[u32]) {
        let x0 = x.clamp(0, self.w);
        let y0 = y.clamp(0, self.h);
        let x1 = (x + w).clamp(x0, self.w);
        let y1 = (y + h).clamp(y0, self.h);
        let rw = (x1 - x0) as usize;
        let rh = (y1 - y0) as usize;
        if rw == 0 || rh == 0 || pixels.len() < rw * rh {
            return;
        }
        let stride = self.w as usize;
        // SAFETY: `bits` holds `self.w * self.h` pixels and `(x0..x1, y0..y1)` is clamped within bounds.
        unsafe {
            let dst = std::slice::from_raw_parts_mut(self.bits, stride * self.h as usize);
            for row in 0..rh {
                let d0 = (y0 as usize + row) * stride + x0 as usize;
                dst[d0..d0 + rw].copy_from_slice(&pixels[row * rw..(row + 1) * rw]);
            }
        }
    }

    /// Copy only the `(x, y, w, h)` pixel region to the window DC (zero full-window overhead).
    pub fn blit_rect(&self, to: HDC, x: i32, y: i32, w: i32, h: i32) {
        let x0 = x.clamp(0, self.w);
        let y0 = y.clamp(0, self.h);
        let x1 = (x + w).clamp(x0, self.w);
        let y1 = (y + h).clamp(y0, self.h);
        if x1 > x0 && y1 > y0 {
            // SAFETY: both DCs are valid for the call and coordinates are clamped to `self`.
            unsafe {
                let _ = BitBlt(to, x0, y0, x1 - x0, y1 - y0, Some(self.dc), x0, y0, SRCCOPY);
            }
        }
    }

    /// Copy the canvas to the window DC.
    pub fn blit(&self, to: HDC) {
        if let Some(l) = LOOK.with(|l| l.get()) {
            // SAFETY: a plain question about our own window, and a color for its title bar.
            unsafe {
                let h = WindowFromDC(to);
                if !h.0.is_null() && CAPTION.with(|c| c.replace((h.0 as isize, l.caption))) != (h.0 as isize, l.caption) {
                    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR};
                    let _ = DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, std::ptr::from_ref(&l.caption).cast(), 4);
                }
            }
        }
        let more = LOOK.with(|l| l.get()).is_some() && MOTION.with(|m| m.borrow().gliding);
        // SAFETY: both DCs are valid during WM_PAINT.
        unsafe {
            let _ = BitBlt(to, 0, 0, self.w, self.h, Some(self.dc), 0, 0, SRCCOPY);
            if more {
                // The next picture comes with the next one of the screen, however many it shows in a second.
                let h = WindowFromDC(to);
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: objects owned by the canvas; the bitmap is deselected from the DC before deletion.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rounded shapes of many sizes look exactly the same with and without the shortcut.
    #[test]
    fn row_shortcut_changes_no_pixel() {
        let c = Canvas::new(180, 120, 1.5).unwrap();
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for i in 0..600 {
            let mut num = |n: u32| next(n * 4) as f32 / 4.0;
            let (l, t, w, h) = (num(70) - 4.0, num(50) - 4.0, num(90) + 0.25, num(60) + 0.25);
            let (rad, line, a) = (num(20), num(4) + 0.25, 0.1 + num(9) / 10.0);
            let r = Rect { left: l, top: t, right: l + w, bottom: t + h };
            let col = Color { r: 0.9, g: 0.4, b: 0.1, a };
            let shoot = |fast: bool| {
                FAST.set(fast);
                c.set_mica(i % 2 == 0);
                c.clear(Color { r: 0.1, g: 0.2, b: 0.3, a: 1.0 });
                if i % 3 == 0 { c.stroke(r, rad, col, line) } else { c.fill(r, if i % 5 == 0 { 0.0 } else { rad }, col) }
                FAST.set(true);
                // SAFETY: the bitmap holds w * h pixels.
                unsafe { std::slice::from_raw_parts(c.bits, (c.w * c.h) as usize) }.to_vec()
            };
            let (a, b) = (shoot(false), shoot(true));
            assert_eq!(a.iter().zip(&b).filter(|(a, b)| a != b).count(), 0, "shape {i}: {l} {t} {w} {h} radius {rad} line {line}");
        }
    }
}

#[cfg(test)]
mod look_tests {
    use super::*;

    #[test]
    fn colors_fit_every_accent() {
        let light = |c: Color| 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
        for c in [(0.29, 0.45, 0.92), (0.10, 0.65, 0.35), (0.95, 0.55, 0.15), (0.85, 0.20, 0.35), (0.5, 0.5, 0.5)] {
            let a = Color { r: c.0, g: c.1, b: c.2, a: 1.0 };
            let p = partner(a);
            assert!((light(p) - light(a)).abs() < 0.12, "{c:?}: as bright as before");
        }
        let (dark, bright) = (tint(true, 0.0), tint(false, 0.0));
        assert!(light(dark) > 0.04 && dark.b > dark.r && dark.r >= dark.g, "black with some purple, not plain black");
        assert!(light(bright) > 0.90 && bright.b > bright.g && bright.g > bright.r, "white with some blue");
        assert!(light(tint(true, 0.09)) > light(tint(true, 0.0)) && light(tint(false, 0.09)) > light(tint(false, 0.0)));
    }
}
