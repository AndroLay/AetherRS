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

/// GDI font; `center` = horizontally centered.
pub struct Font {
    h: HFONT,
    center: bool,
}

impl Font {
    pub fn new(face: &str, size: f32, weight: i32, center: bool, scale: f32) -> Font {
        let f = to_wide_z(face);
        // SAFETY: NUL-terminated font name lives for the duration of the call.
        let h = unsafe {
            CreateFontW(
                -((size * scale).round() as i32),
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
            )
        };
        Font { h, center }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: the font belongs to this struct and is not selected into any DC after use.
        unsafe {
            let _ = DeleteObject(self.h.into());
        }
    }
}

pub struct Canvas {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
    scale: f32,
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
        let a = c.a * cov;
        if a <= 0.0 {
            return;
        }
        if a >= 1.0 {
            // Fast path: fully covered opaque pixel, no destination read.
            // SAFETY: index already limited by the clip.
            unsafe { *self.bits.add(i) = (0xFFu32 << 24) | (c8(c.r) << 16) | (c8(c.g) << 8) | c8(c.b) };
            return;
        }
        // SAFETY: index already limited by the clip (inside w*h).
        unsafe {
            let p = self.bits.add(i);
            let d = *p;
            let inv = 1.0 - a;
            if self.mica.get() {
                // Porter-Duff source-over in premultiplied BGRA so alpha stays exact for DWM Mica.
                let da = ((d >> 24) & 0xFF) as f32 / 255.0;
                let dr = ((d >> 16) & 0xFF) as f32 / 255.0;
                let dg = ((d >> 8) & 0xFF) as f32 / 255.0;
                let db = (d & 0xFF) as f32 / 255.0;
                let oa = a + da * inv;
                let or = c.r * a + dr * inv;
                let og = c.g * a + dg * inv;
                let ob = c.b * a + db * inv;
                *p = (c8(oa) << 24) | (c8(or) << 16) | (c8(og) << 8) | c8(ob);
            } else {
                let mix = |s: f32, sh: u32| {
                    let dv = ((d >> sh) & 0xFF) as f32 / 255.0;
                    c8(s * a + dv * inv) << sh
                };
                *p = (0xFFu32 << 24) | mix(c.r, 16) | mix(c.g, 8) | mix(c.b, 0);
            }
        }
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
        let solid = (0xFFu32 << 24) | (c8(c.r) << 16) | (c8(c.g) << 8) | c8(c.b);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let band = py > t + inner && py < b - inner;
            let row = (y * self.w) as usize;
            let mut skip_to = x0;
            for x in x0..x1 {
                if x < skip_to {
                    continue;
                }
                let pxx = x as f32 + 0.5;
                if band && pxx > l + inner && pxx < rr - inner {
                    if sw.is_none() {
                        if c.a >= 1.0 {
                            // Fill the row's middle span at once.
                            let end = ((rr - inner).ceil() as i32).min(x1);
                            // SAFETY: span [x, end) lies inside the clip and this row.
                            let span = unsafe { std::slice::from_raw_parts_mut(self.bits.add(row + x as usize), (end - x) as usize) };
                            span.fill(solid);
                            skip_to = end;
                        } else {
                            self.blend(row + x as usize, c, 1.0);
                        }
                    }
                    continue;
                }
                let qx = (pxx - cx).abs() - hx;
                let qy = (py - cy).abs() - hy;
                let (ox, oy) = (qx.max(0.0), qy.max(0.0));
                let sd = (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - rad;
                let cov = match sw {
                    None => (0.5 - sd).clamp(0.0, 1.0),
                    Some(w) => (w / 2.0 + 0.5 - sd.abs()).clamp(0.0, 1.0).min(w),
                };
                if cov > 0.0 {
                    self.blend(row + x as usize, c, cov);
                }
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

    /// Straight horizontal/vertical line (the only kind the UI uses).
    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, w: f32) {
        let h = w / 2.0;
        let r = Rect { left: x0.min(x1) - if x0 == x1 { h } else { 0.0 }, top: y0.min(y1) - if y0 == y1 { h } else { 0.0 }, right: x0.max(x1) + if x0 == x1 { h } else { 0.0 }, bottom: y0.max(y1) + if y0 == y1 { h } else { 0.0 } };
        self.rrect(r, 0.0, c, None);
    }

    /// Single-line text, vertically centered, truncated with "…" when it does not fit.
    /// In Mica mode, preserves alpha on opaque surfaces and renders anti-aliased premultiplied text over transparent Mica.
    pub fn text(&self, s: &str, f: &Font, r: Rect, c: Color) {
        let mut u: Vec<u16> = s.encode_utf16().collect();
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
                let old = SelectObject(self.dc, f.h.into());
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
                let old = SelectObject(self.dc, f.h.into());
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
        // Translucent/Mica backdrop: save pixels, render white mask on black via GDI, restore and premultiplied-blend.
        let rw = (x1 - x0) as usize;
        let rh = (y1 - y0) as usize;
        let mut saved = self.scratch.borrow_mut();
        saved.clear();
        saved.reserve(rw * rh);
        // SAFETY: x0..x1, y0..y1 lie inside [0..w, 0..h).
        unsafe {
            for y in y0..y1 {
                let row = (y * self.w) as usize;
                let sl = std::slice::from_raw_parts_mut(self.bits.add(row + x0 as usize), rw);
                saved.extend_from_slice(sl);
                sl.fill(0);
            }
            let old = SelectObject(self.dc, f.h.into());
            SetTextColor(self.dc, COLORREF(0x00FF_FFFF));
            DrawTextW(self.dc, &mut u, &mut rc, fmt);
            SelectObject(self.dc, old);
            for (dy, y) in (y0..y1).enumerate() {
                let row = (y * self.w) as usize;
                for (dx, x) in (x0..x1).enumerate() {
                    let idx = row + x as usize;
                    let mask = *self.bits.add(idx);
                    *self.bits.add(idx) = saved[dy * rw + dx];
                    if (mask & 0x00FF_FFFF) != 0 {
                        let mr = ((mask >> 16) & 0xFF) as u32;
                        let mg = ((mask >> 8) & 0xFF) as u32;
                        let mb = (mask & 0xFF) as u32;
                        let cov = ((mr + mg + mb) as f32 / (3.0 * 255.0)).powf(0.85);
                        if cov > 0.004 {
                            self.blend(idx, c, cov);
                        }
                    }
                }
            }
        }
    }

    /// Text width in DIP.
    pub fn text_w(&self, s: &str, f: &Font) -> f32 {
        let u: Vec<u16> = s.encode_utf16().collect();
        let mut sz = SIZE::default();
        // SAFETY: valid DC and font.
        unsafe {
            let old = SelectObject(self.dc, f.h.into());
            let _ = GetTextExtentPoint32W(self.dc, &u, &mut sz);
            SelectObject(self.dc, old);
        }
        sz.cx as f32 / self.scale
    }

    /// Icon (HICON) of `size` DIP at (x, y); icon alpha is blended by GDI.
    pub fn icon(&self, h: windows::Win32::UI::WindowsAndMessaging::HICON, x: f32, y: f32, size: f32) {
        let s = self.px(size).round() as i32;
        let ix = self.px(x).round() as i32;
        let iy = self.px(y).round() as i32;
        // SAFETY: DC owned by the canvas; the icon belongs to the caller and is only read.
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
            if self.mica.get() {
                let (cl, ct, cr, cb) = self.clip.get();
                let x0 = ix.max(cl).max(0);
                let y0 = iy.max(ct).max(0);
                let x1 = (ix + s).min(cr).min(self.w);
                let y1 = (iy + s).min(cb).min(self.h);
                for yy in y0..y1 {
                    let row = (yy * self.w) as usize;
                    for xx in x0..x1 {
                        let p = self.bits.add(row + xx as usize);
                        let v = *p;
                        if (v >> 24) == 0 && (v & 0x00FF_FFFF) != 0 {
                            *p = v | 0xFF00_0000;
                        }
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
            let _ = SetBrushOrgEx(self.dc, 0, 0, None);
            StretchDIBits(self.dc, x, t, ww, dh, sx, sy, sw, sh, Some(px.as_ptr() as *const _), &bi, DIB_RGB_COLORS, SRCCOPY);
            let _ = GdiFlush();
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
