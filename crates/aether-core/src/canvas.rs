//! Lightweight canvas for AetherRS Settings: one 32-bit DIB + a custom anti-aliased rasterizer for
//! rounded rectangles/circles, text via GDI ClearType. Deliberately without Direct2D/WARP so process
//! RAM stays small (software D2D creates worker threads + per-core buffers).
//! All input coordinates are in DIP; multiplied by `scale` here.

use crate::wide::to_wide_z;
use std::cell::{Cell, RefCell};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Gdi::*;

pub type Color = D2D1_COLOR_F;
pub type Rect = D2D_RECT_F;

struct HFontOwner(HFONT);

impl Drop for HFontOwner {
    fn drop(&mut self) {
        // SAFETY: the font belongs to this owner and is not selected into any DC after use.
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

thread_local! {
    /// Per-UI-thread cache of recently created GDI fonts (ClearType + grayscale AA pair; avoids CreateFontW every WM_PAINT).
    static FONT_CACHE: RefCell<Vec<(String, i32, i32, std::rc::Rc<HFontOwner>, std::rc::Rc<HFontOwner>)>> = const { RefCell::new(Vec::new()) };
    /// Per-UI-thread cached DIB backbuffer for single-window apps.
    static CANVAS_CACHE: RefCell<Option<Canvas>> = const { RefCell::new(None) };
}

/// GDI font; `center` = horizontally centered. Holds both ClearType (opaque) and grayscale AA (translucent/Mica) handles.
pub struct Font {
    h: std::rc::Rc<HFontOwner>,
    h_aa: std::rc::Rc<HFontOwner>,
    center: bool,
}

impl Font {
    pub fn new(face: &str, size: f32, weight: i32, center: bool, scale: f32) -> Font {
        let height = -((size * scale).round() as i32);
        let cached = FONT_CACHE.with(|c| {
            let cache = c.borrow();
            cache
                .iter()
                .find(|(f, h, w, _, _)| *h == height && *w == weight && f == face)
                .map(|(_, _, _, rc, rc_aa)| (rc.clone(), rc_aa.clone()))
        });
        if let Some((h, h_aa)) = cached {
            return Font { h, h_aa, center };
        }
        let f = to_wide_z(face);
        // SAFETY: NUL-terminated font name lives for the duration of the call.
        let (raw, raw_aa) = unsafe {
            let ct = CreateFontW(
                height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_TT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                PCWSTR(f.as_ptr()),
            );
            let aa = CreateFontW(
                height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_TT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                PCWSTR(f.as_ptr()),
            );
            (ct, aa)
        };
        let rc = std::rc::Rc::new(HFontOwner(raw));
        let rc_aa = std::rc::Rc::new(HFontOwner(raw_aa));
        FONT_CACHE.with(|c| {
            let mut cache = c.borrow_mut();
            if cache.len() >= 64 {
                cache.remove(0);
            }
            cache.push((face.to_string(), height, weight, rc.clone(), rc_aa.clone()));
        });
        Font { h: rc, h_aa: rc_aa, center }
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
    /// Reusable scratch buffer for anti-aliased text over transparent Mica regions.
    scratch: RefCell<Vec<u32>>,
}

fn c8(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32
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
                scratch: RefCell::new(Vec::new()),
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
            Some(f(cv))
        })
    }

    /// Release the thread-local cached DIB backbuffer and compact freed heap segments
    /// (avoids `SetProcessWorkingSetSize(-1, -1)` which spikes Windows Memory Compression).
    pub fn release_cached_and_trim() {
        CANVAS_CACHE.with(|slot| {
            *slot.borrow_mut() = None;
        });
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

    /// Clear the entire canvas to fully transparent (`0x00000000`) so DWM Mica shows through.
    pub fn clear_transparent(&self) {
        // SAFETY: bits points to the DIB's w*h pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) };
        px.fill(0);
    }

    /// Clear the entire canvas to a single premultiplied color in one fast `slice::fill` (ideal for Mica tints).
    pub fn fill_clear(&self, c: Color) {
        let a = c8(c.a);
        let packed = if a == 0 {
            0
        } else if a >= 255 {
            (0xFFu32 << 24) | (c8(c.r) << 16) | (c8(c.g) << 8) | c8(c.b)
        } else if self.mica.get() {
            let sr = (c8(c.r) * a + 128) >> 8;
            let sg = (c8(c.g) * a + 128) >> 8;
            let sb = (c8(c.b) * a + 128) >> 8;
            (a << 24) | (sr << 16) | (sg << 8) | sb
        } else {
            let sr = (c8(c.r) * a + 128) >> 8;
            let sg = (c8(c.g) * a + 128) >> 8;
            let sb = (c8(c.b) * a + 128) >> 8;
            (0xFFu32 << 24) | (sr << 16) | (sg << 8) | sb
        };
        // SAFETY: bits points to the DIB's w*h pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) };
        px.fill(packed);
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
        let v = (0xFFu32 << 24) | (c8(c.r) << 16) | (c8(c.g) << 8) | c8(c.b);
        // SAFETY: bits points to the DIB's w*h pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) };
        px.fill(v);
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
        let rad = self.px(rad).min((rr - l) / 2.0).min((b - t) / 2.0).max(0.0);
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

    pub fn fill(&self, r: Rect, rad: f32, c: Color) {
        self.rrect(r, rad, c, None);
    }

    pub fn stroke(&self, r: Rect, rad: f32, c: Color, w: f32) {
        self.rrect(r, rad, c, Some(w));
    }

    pub fn circle(&self, cx: f32, cy: f32, rad: f32, c: Color) {
        self.rrect(Rect { left: cx - rad, top: cy - rad, right: cx + rad, bottom: cy + rad }, rad, c, None);
    }

    /// Straight line. Horizontal and vertical lines are crisp rectangles; slanted ones are anti-aliased
    /// with round ends.
    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, w: f32) {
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

    /// Single-line text, vertically centered, truncated with "…" when it does not fit.
    /// In Mica mode, preserves alpha on opaque surfaces and renders anti-aliased premultiplied text over transparent Mica.
    pub fn text(&self, s: &str, f: &Font, r: Rect, c: Color) {
        let mut u: Vec<u16> = crate::lang::tr(s).encode_utf16().collect();
        if u.is_empty() {
            return;
        }
        let mut rc = RECT {
            left: self.px(r.left).round() as i32,
            top: self.px(r.top).round() as i32,
            right: self.px(r.right).round() as i32,
            bottom: self.px(r.bottom).round() as i32,
        };
        let mut fmt = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
        if f.center {
            fmt |= DT_CENTER;
        }
        if !self.mica.get() {
            // SAFETY: valid DC and font; local text buffer.
            unsafe {
                let old = SelectObject(self.dc, f.h.0.into());
                SetTextColor(self.dc, COLORREF(c8(c.r) | (c8(c.g) << 8) | (c8(c.b) << 16)));
                DrawTextW(self.dc, &mut u, &mut rc, fmt);
                SelectObject(self.dc, old);
            }
            return;
        }
        let (cl, ct, cr, cb) = self.clip.get();
        let x0 = rc.left.max(cl).max(0);
        let y0 = rc.top.max(ct).max(0);
        let x1 = rc.right.min(cr).min(self.w);
        let y1 = rc.bottom.min(cb).min(self.h);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        // Check whether the destination rect is fully opaque (cards/tables) or translucent/transparent (Mica rail/title bar).
        let opaque = {
            let mut ok = true;
            let mid_x = (x0 + x1) / 2;
            let mid_y = (y0 + y1) / 2;
            for (sx, sy) in [(x0, y0), (x1 - 1, y0), (x0, y1 - 1), (x1 - 1, y1 - 1), (mid_x, mid_y)] {
                // SAFETY: sample coordinates lie inside [0..w, 0..h).
                let px = unsafe { *self.bits.add((sy * self.w + sx) as usize) };
                if (px >> 24) < 0xFA {
                    ok = false;
                    break;
                }
            }
            ok
        };
        if opaque {
            // SAFETY: valid DC and font; restore opaque alpha after GDI ClearType DrawTextW.
            unsafe {
                let old = SelectObject(self.dc, f.h.0.into());
                SetTextColor(self.dc, COLORREF(c8(c.r) | (c8(c.g) << 8) | (c8(c.b) << 16)));
                DrawTextW(self.dc, &mut u, &mut rc, fmt);
                SelectObject(self.dc, old);
                for y in y0..y1 {
                    let row = (y * self.w) as usize;
                    for x in x0..x1 {
                        *self.bits.add(row + x as usize) |= 0xFF00_0000;
                    }
                }
            }
            return;
        }
        // Translucent/Mica backdrop: tighten horizontal bounds to actual text extent so we don't
        // save/zero/restore 650px of empty space for an 80px label, then blend with pure integer math.
        let (tx0, tx1) = unsafe {
            let old = SelectObject(self.dc, f.h_aa.0.into());
            let mut sz = SIZE::default();
            let ok = GetTextExtentPoint32W(self.dc, &u, &mut sz).as_bool();
            SelectObject(self.dc, old);
            if ok && sz.cx > 0 {
                let tw = sz.cx + 6;
                if f.center {
                    let mid = (rc.left + rc.right) / 2;
                    ((mid - tw / 2 - 2).max(x0), (mid + tw / 2 + 4).min(x1))
                } else {
                    (x0, (rc.left + tw).min(x1))
                }
            } else {
                (x0, x1)
            }
        };
        if tx1 <= tx0 {
            return;
        }
        let rw = (tx1 - tx0) as usize;
        let rh = (y1 - y0) as usize;
        let mut saved = self.scratch.borrow_mut();
        saved.clear();
        saved.reserve(rw * rh);
        let sr = c8(c.r);
        let sg = c8(c.g);
        let sb = c8(c.b);
        let base_a = c8(c.a);
        if base_a == 0 {
            return;
        }
        // SAFETY: tx0..tx1, y0..y1 lie inside [0..w, 0..h).
        unsafe {
            for y in y0..y1 {
                let row = (y * self.w) as usize;
                let sl = std::slice::from_raw_parts_mut(self.bits.add(row + tx0 as usize), rw);
                saved.extend_from_slice(sl);
                sl.fill(0);
            }
            // Use pure grayscale ANTIALIASED_QUALITY for alpha-mask compositing so ClearType LCD
            // subpixel fringes never blur into fuzzy gray halos when converted to coverage.
            let old = SelectObject(self.dc, f.h_aa.0.into());
            SetTextColor(self.dc, COLORREF(0x00FF_FFFF));
            DrawTextW(self.dc, &mut u, &mut rc, fmt);
            SelectObject(self.dc, old);
            static GAMMA_U8: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
            let lut = GAMMA_U8.get_or_init(|| {
                let mut t = [0u32; 256];
                for (i, slot) in t.iter_mut().enumerate() {
                    *slot = ((i as f32 / 255.0).powf(0.94) * 255.0 + 0.5) as u32;
                }
                t
            });
            for (dy, y) in (y0..y1).enumerate() {
                let row = (y * self.w) as usize;
                let srow = dy * rw;
                for dx in 0..rw {
                    let idx = row + tx0 as usize + dx;
                    let mask = *self.bits.add(idx);
                    let d = saved[srow + dx];
                    if (mask & 0x00FF_FFFF) == 0 {
                        *self.bits.add(idx) = d;
                    } else {
                        let cov = lut[((mask >> 8) & 0xFF) as usize];
                        let a = (cov * base_a + 128) >> 8;
                        if a == 0 {
                            *self.bits.add(idx) = d;
                        } else if a >= 255 {
                            *self.bits.add(idx) = (0xFFu32 << 24) | (sr << 16) | (sg << 8) | sb;
                        } else {
                            let inv = 255 - a;
                            let da = (d >> 24) & 0xFF;
                            let dr = (d >> 16) & 0xFF;
                            let dg = (d >> 8) & 0xFF;
                            let db = d & 0xFF;
                            let oa = (a + ((da * inv + 128) >> 8)).min(255);
                            let or = ((sr * a + dr * inv + 128) >> 8).min(255);
                            let og = ((sg * a + dg * inv + 128) >> 8).min(255);
                            let ob = ((sb * a + db * inv + 128) >> 8).min(255);
                            *self.bits.add(idx) = (oa << 24) | (or << 16) | (og << 8) | ob;
                        }
                    }
                }
            }
        }
    }

    /// Text width in DIP.
    pub fn text_w(&self, s: &str, f: &Font) -> f32 {
        let u: Vec<u16> = crate::lang::tr(s).encode_utf16().collect();
        let mut sz = SIZE::default();
        // SAFETY: valid DC and font.
        unsafe {
            let old = SelectObject(self.dc, f.h.0.into());
            let _ = GetTextExtentPoint32W(self.dc, &u, &mut sz);
            SelectObject(self.dc, old);
        }
        sz.cx as f32 / self.scale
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
        if unsafe { GetIconInfo(h, &mut ii) }.is_err() {
            return false;
        }
        let color_bmp = ii.hbmColor;
        let mask_bmp = ii.hbmMask;
        let mut ok = false;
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
        let rad = self.px(rad).min((rr - l) / 2.0).min((b - t) / 2.0).max(0.0);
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
        let rad = self.px(rad).min((rr - l) / 2.0).min((b - t) / 2.0).max(0.0);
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

    /// Copy the canvas to the window DC.
    pub fn blit(&self, to: HDC) {
        // SAFETY: both DCs are valid during WM_PAINT.
        unsafe {
            let _ = BitBlt(to, 0, 0, self.w, self.h, Some(self.dc), 0, 0, SRCCOPY);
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
