//! Lightweight canvas for AetherRS Settings: one 32-bit DIB + a custom anti-aliased rasterizer for
//! rounded rectangles/circles, text via GDI ClearType. Deliberately without Direct2D/WARP so process
//! RAM stays small (software D2D creates worker threads + per-core buffers).
//! All input coordinates are in DIP; multiplied by `scale` here.

use crate::wide::to_wide_z;
use std::cell::Cell;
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
    /// Klip piksel (l, t, r, b).
    clip: Cell<(i32, i32, i32, i32)>,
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
            Some(Canvas { dc, bmp, old, bits: bits as *mut u32, w, h, scale, clip: Cell::new((0, 0, w, h)) })
        }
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
        let v = (c8(c.r) << 16) | (c8(c.g) << 8) | c8(c.b);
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
            // Fast path: fully covered pixel, no destination read.
            // SAFETY: index already limited by the clip.
            unsafe { *self.bits.add(i) = (c8(c.r) << 16) | (c8(c.g) << 8) | c8(c.b) };
            return;
        }
        // SAFETY: index already limited by the clip (inside w*h).
        unsafe {
            let p = self.bits.add(i);
            let d = *p;
            let mix = |s: f32, sh: u32| {
                let dv = ((d >> sh) & 0xFF) as f32 / 255.0;
                c8(s * a + dv * (1.0 - a)) << sh
            };
            *p = mix(c.r, 16) | mix(c.g, 8) | mix(c.b, 0);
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
        let solid = (c8(c.r) << 16) | (c8(c.g) << 8) | c8(c.b);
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

    /// Single-line text, vertically centered, truncated with "…" when it does not fit. Color alpha is ignored.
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
        // SAFETY: valid DC and font; local text buffer.
        unsafe {
            let old = SelectObject(self.dc, f.h.into());
            SetTextColor(self.dc, COLORREF(c8(c.r) | (c8(c.g) << 8) | (c8(c.b) << 16)));
            DrawTextW(self.dc, &mut u, &mut rc, fmt);
            SelectObject(self.dc, old);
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
        // SAFETY: DC owned by the canvas; the icon belongs to the caller and is only read.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DrawIconEx(
                self.dc,
                self.px(x).round() as i32,
                self.px(y).round() as i32,
                h,
                s,
                s,
                0,
                None,
                windows::Win32::UI::WindowsAndMessaging::DI_NORMAL,
            );
        }
    }

    /// Area chart: `vals` in 0..1 spread evenly from left to right across `r` (DIP), filled with `fill`, then
    /// a top line `w` DIP thick in color `line`. Computed per pixel column (linear interpolation).
    pub fn area(&self, r: Rect, vals: &[f32], fill: Color, line: Color, w: f32) {
        if vals.len() < 2 {
            return;
        }
        let (l, t, rr, b) = (self.px(r.left), self.px(r.top), self.px(r.right), self.px(r.bottom));
        let (cl, ct, cr, cb) = self.clip.get();
        let x0 = (l.floor() as i32).max(cl);
        let x1 = (rr.ceil() as i32).min(cr);
        let lw = self.px(w).max(1.0);
        let n = (vals.len() - 1) as f32;
        let mut prev_y: Option<f32> = None;
        for x in x0..x1 {
            let fx = ((x as f32 + 0.5 - l) / (rr - l)).clamp(0.0, 1.0) * n;
            let i = (fx.floor() as usize).min(vals.len() - 2);
            let f = fx - i as f32;
            let v = (vals[i] * (1.0 - f) + vals[i + 1] * f).clamp(0.0, 1.0);
            let y = b - v * (b - t);
            // Fill below the line (with an anti-aliased top edge).
            let ys = (y.floor() as i32).max(ct);
            let ye = (b.ceil() as i32).min(cb);
            for yy in ys..ye {
                let cov = ((yy as f32 + 1.0) - y).clamp(0.0, 1.0);
                self.blend((yy * self.w + x) as usize, fill, cov);
            }
            // Line: vertical span between the previous and current point so steep slopes stay connected.
            let (top_y, bot_y) = match prev_y {
                Some(p) => (p.min(y) - lw / 2.0, p.max(y) + lw / 2.0),
                None => (y - lw / 2.0, y + lw / 2.0),
            };
            prev_y = Some(y);
            let ls = (top_y.floor() as i32).max(ct);
            let le = (bot_y.ceil() as i32).min(cb);
            for yy in ls..le {
                let cov = ((yy as f32 + 1.0).min(bot_y) - (yy as f32).max(top_y)).clamp(0.0, 1.0);
                self.blend((yy * self.w + x) as usize, line, cov);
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
