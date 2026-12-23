//! Pixel buffer, brushes, shapes, WIC multi-format I/O, and clipboard DIB helpers for `aetherpaint.exe`.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::Path;

use windows::Win32::Foundation::{COLORREF, GENERIC_READ, GENERIC_WRITE, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, SelectObject,
    SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_LEFT, DT_NOPREFIX, DT_TOP, FF_SWISS, HGDIOBJ,
    OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, IWICBitmapFrameDecode, WICBitmapTransformOptions, GUID_ContainerFormatBmp, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

use crate::wide::{pcw, to_wide_z};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BrushKind {
    Round,
    Marker,
    Calligraphy,
    Spray,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShapeKind {
    Line,
    Arrow,
    Rect,
    RoundRect,
    Ellipse,
    Triangle,
    Diamond,
    Star,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShapeFill {
    Outline,
    OutlineAndFill,
    SolidFill,
}

#[derive(Clone)]
pub(crate) struct Img {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Img {
    pub fn blank(w: i32, h: i32, bg: u32) -> Self {
        let (w, h) = super::logic::fit_size(w, h);
        Self { w, h, px: vec![bg | 0xFF00_0000; w as usize * h as usize] }
    }

    #[inline]
    pub fn plot(&mut self, x: i32, y: i32, col: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = col | 0xFF00_0000;
        }
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, col: u32, cov: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || cov <= 0.002 {
            return;
        }
        if cov >= 0.996 {
            self.px[(y * self.w + x) as usize] = col | 0xFF00_0000;
            return;
        }
        let k = (y * self.w + x) as usize;
        let dst = self.px[k];
        let a = cov.clamp(0.0, 1.0);
        let inv = 1.0 - a;
        let sr = ((col >> 16) & 0xFF) as f32;
        let sg = ((col >> 8) & 0xFF) as f32;
        let sb = (col & 0xFF) as f32;
        let dr = ((dst >> 16) & 0xFF) as f32;
        let dg = ((dst >> 8) & 0xFF) as f32;
        let db = (dst & 0xFF) as f32;
        let or = (sr * a + dr * inv + 0.5).clamp(0.0, 255.0) as u32;
        let og = (sg * a + dg * inv + 0.5).clamp(0.0, 255.0) as u32;
        let ob = (sb * a + db * inv + 0.5).clamp(0.0, 255.0) as u32;
        self.px[k] = 0xFF00_0000 | (or << 16) | (og << 8) | ob;
    }

    pub fn disc_hard(&mut self, cx: i32, cy: i32, r: i32, col: u32) {
        if r <= 0 {
            self.plot(cx, cy, col);
            return;
        }
        let r2 = r * r;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r2 {
                    self.plot(cx + dx, cy + dy, col);
                }
            }
        }
    }

    fn disc_aa(&mut self, cx: f32, cy: f32, r: f32, col: u32) {
        if r <= 0.55 {
            self.plot(cx.round() as i32, cy.round() as i32, col);
            return;
        }
        let x0 = (cx - r - 1.0).floor() as i32;
        let x1 = (cx + r + 1.0).ceil() as i32;
        let y0 = (cy - r - 1.0).floor() as i32;
        let y1 = (cy + r + 1.0).ceil() as i32;
        for y in y0..=y1 {
            let dy = (y as f32 + 0.5) - cy;
            for x in x0..=x1 {
                let dx = (x as f32 + 0.5) - cx;
                let d = (dx * dx + dy * dy).sqrt();
                let cov = (r + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_px(x, y, col, cov);
                }
            }
        }
    }

    fn square_stamp(&mut self, cx: i32, cy: i32, half: i32, col: u32) {
        for dy in -half..=half {
            for dx in -half..=half {
                self.plot(cx + dx, cy + dy, col);
            }
        }
    }

    fn calligraphy_stamp(&mut self, cx: i32, cy: i32, r: i32, col: u32) {
        let half = r.max(1);
        for d in -half..=half {
            self.plot(cx + d, cy - d, col);
            self.plot(cx + d + 1, cy - d, col);
        }
    }

    fn spray_stamp(&mut self, cx: i32, cy: i32, r: i32, col: u32, seed: &mut u64) {
        let rad = (r * 2 + 4) as f32;
        let count = (r * 3 + 8).clamp(8, 72);
        for _ in 0..count {
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let a = (((*seed >> 16) & 0xFFFF) as f32 / 65535.0) * std::f32::consts::TAU;
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let rr = (((*seed >> 16) & 0xFFFF) as f32 / 65535.0).sqrt() * rad;
            let px = (cx as f32 + rr * a.cos()).round() as i32;
            let py = (cy as f32 + rr * a.sin()).round() as i32;
            self.plot(px, py, col);
        }
    }

    pub fn stroke_brush(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, size_px: i32, col: u32, kind: BrushKind, seed: &mut u64) {
        let dx = (x1 - x0) as f32;
        let dy = (y1 - y0) as f32;
        let dist = dx.hypot(dy);
        match kind {
            BrushKind::Round => {
                self.line_aa(x0 as f32 + 0.5, y0 as f32 + 0.5, x1 as f32 + 0.5, y1 as f32 + 0.5, (size_px as f32 * 0.5).max(0.6), col);
            }
            BrushKind::Marker => {
                let steps = dist.ceil().max(1.0) as i32;
                let half = (size_px / 2).max(0);
                for i in 0..=steps {
                    let t = i as f32 / steps as f32;
                    let x = (x0 as f32 + dx * t).round() as i32;
                    let y = (y0 as f32 + dy * t).round() as i32;
                    self.square_stamp(x, y, half, col);
                }
            }
            BrushKind::Calligraphy => {
                let steps = (dist * 1.5).ceil().max(1.0) as i32;
                let half = (size_px / 2).max(1);
                for i in 0..=steps {
                    let t = i as f32 / steps as f32;
                    let x = (x0 as f32 + dx * t).round() as i32;
                    let y = (y0 as f32 + dy * t).round() as i32;
                    self.calligraphy_stamp(x, y, half, col);
                }
            }
            BrushKind::Spray => {
                let steps = (dist / 4.0).ceil().max(1.0) as i32;
                for i in 0..=steps {
                    let t = i as f32 / steps as f32;
                    let x = (x0 as f32 + dx * t).round() as i32;
                    let y = (y0 as f32 + dy * t).round() as i32;
                    self.spray_stamp(x, y, size_px, col, seed);
                }
            }
        }
    }

    pub fn line_hard(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, r: i32, col: u32) {
        let dx = (x1 - x0) as f32;
        let dy = (y1 - y0) as f32;
        let steps = dx.abs().max(dy.abs()).max(1.0) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            self.disc_hard((x0 as f32 + dx * t).round() as i32, (y0 as f32 + dy * t).round() as i32, r, col);
        }
    }

    /// Continuous anti-aliased capsule segment from `(x0, y0)` to `(x1, y1)` with radius `r`.
    pub fn line_aa(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, col: u32) {
        if r <= 0.55 {
            self.line_hard(x0.floor() as i32, y0.floor() as i32, x1.floor() as i32, y1.floor() as i32, 0, col);
            return;
        }
        let min_x = (x0.min(x1) - r - 1.5).floor().max(0.0) as i32;
        let max_x = (x0.max(x1) + r + 1.5).ceil().min((self.w - 1) as f32) as i32;
        let min_y = (y0.min(y1) - r - 1.5).floor().max(0.0) as i32;
        let max_y = (y0.max(y1) + r + 1.5).ceil().min((self.h - 1) as f32) as i32;
        let vx = x1 - x0;
        let vy = y1 - y0;
        let len2 = vx * vx + vy * vy;
        for y in min_y..=max_y {
            let py = y as f32 + 0.5;
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let t = if len2 > 1e-6 {
                    (((px - x0) * vx + (py - y0) * vy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let cx = x0 + vx * t;
                let cy = y0 + vy * t;
                let d = (px - cx).hypot(py - cy);
                let cov = (r + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_px(x, y, col, cov);
                }
            }
        }
    }

    pub fn fill_rect_solid(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, col: u32) {
        let lx = x0.min(x1).max(0);
        let rx = x0.max(x1).min(self.w - 1);
        let ty = y0.min(y1).max(0);
        let by = y0.max(y1).min(self.h - 1);
        if lx > rx || ty > by {
            return;
        }
        let c = col | 0xFF00_0000;
        for y in ty..=by {
            let row = (y * self.w) as usize;
            self.px[row + lx as usize..=row + rx as usize].fill(c);
        }
    }

    fn fill_polygon(&mut self, pts: &[(f32, f32)], col: u32) {
        if pts.len() < 3 {
            return;
        }
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for &(_, y) in pts {
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let y0 = (min_y.floor() as i32).max(0);
        let y1 = (max_y.ceil() as i32).min(self.h - 1);
        let mut xs: Vec<f32> = Vec::with_capacity(pts.len());
        let n = pts.len();
        for y in y0..=y1 {
            let py = y as f32 + 0.5;
            xs.clear();
            for i in 0..n {
                let (ax, ay) = pts[i];
                let (bx, by) = pts[(i + 1) % n];
                if (ay <= py && by > py) || (by <= py && ay > py) {
                    let t = (py - ay) / (by - ay);
                    xs.push(ax + t * (bx - ax));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.chunks_exact(2) {
                let sx = (pair[0].ceil() as i32).max(0);
                let ex = (pair[1].floor() as i32).min(self.w - 1);
                if sx <= ex {
                    let row = (y * self.w) as usize;
                    self.px[row + sx as usize..=row + ex as usize].fill(col | 0xFF00_0000);
                }
            }
        }
    }

    fn stroke_polygon(&mut self, pts: &[(f32, f32)], r: f32, col: u32) {
        if pts.len() < 2 {
            return;
        }
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            self.line_aa(a.0, a.1, b.0, b.1, r, col);
        }
    }

    pub fn draw_shape(
        &mut self,
        kind: ShapeKind,
        fill_mode: ShapeFill,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        stroke_px: i32,
        fg: u32,
        bg: u32,
    ) {
        let r = (stroke_px as f32 * 0.5).max(0.75);
        let (lx, rx) = (x0.min(x1) as f32 + 0.5, x0.max(x1) as f32 + 0.5);
        let (ty, by) = (y0.min(y1) as f32 + 0.5, y0.max(y1) as f32 + 0.5);
        let fill_col = match fill_mode {
            ShapeFill::Outline => None,
            ShapeFill::OutlineAndFill => Some(bg),
            ShapeFill::SolidFill => Some(fg),
        };
        let draw_stroke = fill_mode != ShapeFill::SolidFill;

        match kind {
            ShapeKind::Line => {
                self.line_aa(x0 as f32 + 0.5, y0 as f32 + 0.5, x1 as f32 + 0.5, y1 as f32 + 0.5, r, fg);
            }
            ShapeKind::Arrow => {
                let ax0 = x0 as f32 + 0.5;
                let ay0 = y0 as f32 + 0.5;
                let ax1 = x1 as f32 + 0.5;
                let ay1 = y1 as f32 + 0.5;
                let dx = ax1 - ax0;
                let dy = ay1 - ay0;
                let len = dx.hypot(dy).max(1.0);
                let ux = dx / len;
                let uy = dy / len;
                let head = (len * 0.28).clamp(10.0, 40.0 + r * 3.0);
                let px = -uy;
                let py = ux;
                let p_left = (ax1 - ux * head + px * head * 0.58, ay1 - uy * head + py * head * 0.58);
                let p_right = (ax1 - ux * head - px * head * 0.58, ay1 - uy * head - py * head * 0.58);
                self.line_aa(ax0, ay0, ax1, ay1, r, fg);
                self.line_aa(ax1, ay1, p_left.0, p_left.1, r, fg);
                self.line_aa(ax1, ay1, p_right.0, p_right.1, r, fg);
            }
            ShapeKind::Rect => {
                if let Some(fc) = fill_col {
                    self.fill_rect_solid(x0, y0, x1, y1, fc);
                }
                if draw_stroke {
                    let pts = [(lx, ty), (rx, ty), (rx, by), (lx, by)];
                    self.stroke_polygon(&pts, r, fg);
                }
            }
            ShapeKind::RoundRect => {
                let w = (rx - lx).max(1.0);
                let h = (by - ty).max(1.0);
                let rad = (w.min(h) * 0.22).clamp(2.0, 32.0);
                let cx = (lx + rx) * 0.5;
                let cy = (ty + by) * 0.5;
                let hx = (w * 0.5 - rad).max(0.0);
                let hy = (h * 0.5 - rad).max(0.0);
                let px0 = (lx - r - 2.0).floor().max(0.0) as i32;
                let px1 = (rx + r + 2.0).ceil().min((self.w - 1) as f32) as i32;
                let py0 = (ty - r - 2.0).floor().max(0.0) as i32;
                let py1 = (by + r + 2.0).ceil().min((self.h - 1) as f32) as i32;
                for y in py0..=py1 {
                    let py = y as f32 + 0.5;
                    for x in px0..=px1 {
                        let px = x as f32 + 0.5;
                        let qx = (px - cx).abs() - hx;
                        let qy = (py - cy).abs() - hy;
                        let sd = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
                        if let Some(fc) = fill_col {
                            let fcov = (0.5 - sd).clamp(0.0, 1.0);
                            if fcov > 0.0 {
                                self.blend_px(x, y, fc, fcov);
                            }
                        }
                        if draw_stroke {
                            let scov = (r + 0.5 - sd.abs()).clamp(0.0, 1.0);
                            if scov > 0.0 {
                                self.blend_px(x, y, fg, scov);
                            }
                        }
                    }
                }
            }
            ShapeKind::Ellipse => {
                let cx = (lx + rx) * 0.5;
                let cy = (ty + by) * 0.5;
                let erx = ((rx - lx) * 0.5).max(1.0);
                let ery = ((by - ty) * 0.5).max(1.0);
                if let Some(fc) = fill_col {
                    let fy0 = (cy - ery).floor().max(0.0) as i32;
                    let fy1 = (cy + ery).ceil().min((self.h - 1) as f32) as i32;
                    for y in fy0..=fy1 {
                        let dy = ((y as f32 + 0.5) - cy) / ery;
                        let rem = 1.0 - dy * dy;
                        if rem > 0.0 {
                            let half_w = erx * rem.sqrt();
                            let sx = ((cx - half_w).round() as i32).max(0);
                            let ex = ((cx + half_w).round() as i32).min(self.w - 1);
                            if sx <= ex {
                                let row = (y * self.w) as usize;
                                self.px[row + sx as usize..=row + ex as usize].fill(fc | 0xFF00_0000);
                            }
                        }
                    }
                }
                if draw_stroke {
                    let steps = ((erx + ery) * 1.4).clamp(48.0, 360.0) as usize;
                    let mut pts = Vec::with_capacity(steps);
                    for i in 0..steps {
                        let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
                        pts.push((cx + erx * a.cos(), cy + ery * a.sin()));
                    }
                    self.stroke_polygon(&pts, r, fg);
                }
            }
            ShapeKind::Triangle => {
                let mx = (lx + rx) * 0.5;
                let pts = [(mx, ty), (rx, by), (lx, by)];
                if let Some(fc) = fill_col {
                    self.fill_polygon(&pts, fc);
                }
                if draw_stroke {
                    self.stroke_polygon(&pts, r, fg);
                }
            }
            ShapeKind::Diamond => {
                let mx = (lx + rx) * 0.5;
                let my = (ty + by) * 0.5;
                let pts = [(mx, ty), (rx, my), (mx, by), (lx, my)];
                if let Some(fc) = fill_col {
                    self.fill_polygon(&pts, fc);
                }
                if draw_stroke {
                    self.stroke_polygon(&pts, r, fg);
                }
            }
            ShapeKind::Star => {
                let cx = (lx + rx) * 0.5;
                let cy = (ty + by) * 0.5;
                let orx = ((rx - lx) * 0.5).max(2.0);
                let ory = ((by - ty) * 0.5).max(2.0);
                let irx = orx * 0.40;
                let iry = ory * 0.40;
                let mut pts = Vec::with_capacity(10);
                for i in 0..10 {
                    let a = -std::f32::consts::FRAC_PI_2 + (i as f32) * (std::f32::consts::PI / 5.0);
                    let (ax, ay) = if i % 2 == 0 { (orx, ory) } else { (irx, iry) };
                    pts.push((cx + ax * a.cos(), cy + ay * a.sin()));
                }
                if let Some(fc) = fill_col {
                    self.fill_polygon(&pts, fc);
                }
                if draw_stroke {
                    self.stroke_polygon(&pts, r, fg);
                }
            }
        }
    }

    pub fn flood_fill(&mut self, sx: i32, sy: i32, col: u32) {
        if sx < 0 || sy < 0 || sx >= self.w || sy >= self.h {
            return;
        }
        let col = col | 0xFF00_0000;
        let target = self.px[(sy * self.w + sx) as usize];
        if target == col {
            return;
        }
        let mut q = VecDeque::new();
        q.push_back((sx, sy));
        self.px[(sy * self.w + sx) as usize] = col;
        while let Some((x, y)) = q.pop_front() {
            for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if nx >= 0 && ny >= 0 && nx < self.w && ny < self.h {
                    let k = (ny * self.w + nx) as usize;
                    if self.px[k] == target {
                        self.px[k] = col;
                        q.push_back((nx, ny));
                    }
                }
            }
        }
    }

    pub fn rotate90_cw(&mut self) {
        let nw = self.h;
        let nh = self.w;
        let mut next = vec![0xFFFF_FFFFu32; (nw * nh) as usize];
        for y in 0..self.h {
            for x in 0..self.w {
                let nx = self.h - 1 - y;
                let ny = x;
                next[(ny * nw + nx) as usize] = self.px[(y * self.w + x) as usize];
            }
        }
        self.w = nw;
        self.h = nh;
        self.px = next;
    }

    pub fn rotate90_ccw(&mut self) {
        let nw = self.h;
        let nh = self.w;
        let mut next = vec![0xFFFF_FFFFu32; (nw * nh) as usize];
        for y in 0..self.h {
            for x in 0..self.w {
                let nx = y;
                let ny = self.w - 1 - x;
                next[(ny * nw + nx) as usize] = self.px[(y * self.w + x) as usize];
            }
        }
        self.w = nw;
        self.h = nh;
        self.px = next;
    }

    pub fn flip_h(&mut self) {
        for y in 0..self.h {
            let row = (y * self.w) as usize;
            self.px[row..row + self.w as usize].reverse();
        }
    }

    pub fn flip_v(&mut self) {
        let w = self.w as usize;
        for y in 0..(self.h as usize / 2) {
            let top = y * w;
            let bot = (self.h as usize - 1 - y) * w;
            for x in 0..w {
                self.px.swap(top + x, bot + x);
            }
        }
    }

    pub fn invert(&mut self) {
        for p in &mut self.px {
            let rgb = *p & 0x00FF_FFFF;
            *p = 0xFF00_0000 | ((!rgb) & 0x00FF_FFFF);
        }
    }

    pub fn expand_or_crop_canvas(&mut self, nw: i32, nh: i32, bg: u32) {
        let (nw, nh) = super::logic::fit_size(nw, nh);
        let mut next = vec![bg | 0xFF00_0000; (nw * nh) as usize];
        let cw = self.w.min(nw) as usize;
        let ch = self.h.min(nh) as usize;
        for y in 0..ch {
            let s0 = y * self.w as usize;
            let d0 = y * nw as usize;
            next[d0..d0 + cw].copy_from_slice(&self.px[s0..s0 + cw]);
        }
        self.w = nw;
        self.h = nh;
        self.px = next;
    }

    pub fn extract_rect(&self, x: i32, y: i32, w: i32, h: i32) -> Option<Img> {
        let x0 = x.clamp(0, self.w - 1);
        let y0 = y.clamp(0, self.h - 1);
        let x1 = (x + w).clamp(x0 + 1, self.w);
        let y1 = (y + h).clamp(y0 + 1, self.h);
        let rw = x1 - x0;
        let rh = y1 - y0;
        if rw <= 0 || rh <= 0 {
            return None;
        }
        let mut px = Vec::with_capacity((rw * rh) as usize);
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            px.extend_from_slice(&self.px[row + x0 as usize..row + x1 as usize]);
        }
        Some(Img { w: rw, h: rh, px })
    }

    pub fn stamp_img(&mut self, dx: i32, dy: i32, src: &Img) {
        for sy in 0..src.h {
            let py = dy + sy;
            if py < 0 || py >= self.h {
                continue;
            }
            for sx in 0..src.w {
                let px_x = dx + sx;
                if px_x < 0 || px_x >= self.w {
                    continue;
                }
                self.px[(py * self.w + px_x) as usize] = src.px[(sy * src.w + sx) as usize] | 0xFF00_0000;
            }
        }
    }

    /// Render anti-aliased text at `(x, y)` in `fg` (`0xAARRGGBB`) using a temporary GDI DIB mask.
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, font_px: i32, fg: u32) {
        if text.is_empty() || self.w <= 0 || self.h <= 0 {
            return;
        }
        let bw = (self.w - x).clamp(1, 8192);
        let bh = (self.h - y).clamp(1, 1024);
        unsafe {
            let mdc = CreateCompatibleDC(None);
            if mdc.0.is_null() {
                return;
            }
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: bw,
                    biHeight: -bh,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            if let Ok(bmp) = CreateDIBSection(Some(mdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                let old_b = SelectObject(mdc, HGDIOBJ(bmp.0));
                let face = to_wide_z("Segoe UI");
                let hfont = CreateFontW(
                    -font_px,
                    0,
                    0,
                    0,
                    500,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    ((DEFAULT_PITCH.0 as u32) | (FF_SWISS.0 as u32)) as u32,
                    pcw(&face),
                );
                let old_f = SelectObject(mdc, HGDIOBJ(hfont.0));
                let _ = SetBkMode(mdc, TRANSPARENT);
                let _ = SetTextColor(mdc, COLORREF(0x00FF_FFFF));
                let mut u: Vec<u16> = text.encode_utf16().collect();
                let mut rc = RECT { left: 0, top: 0, right: bw, bottom: bh };
                let _ = DrawTextW(mdc, &mut u, &mut rc, DT_LEFT | DT_TOP | DT_NOPREFIX);
                SelectObject(mdc, old_f);
                let _ = DeleteObject(HGDIOBJ(hfont.0));
                SelectObject(mdc, old_b);
                if !bits.is_null() {
                    let src = std::slice::from_raw_parts(bits as *const u32, (bw * bh) as usize);
                    let fr = ((fg >> 16) & 0xFF) as f32;
                    let fg_g = ((fg >> 8) & 0xFF) as f32;
                    let fb = (fg & 0xFF) as f32;
                    for dy in 0..bh {
                        let py = y + dy;
                        if py < 0 || py >= self.h {
                            continue;
                        }
                        for dx in 0..bw {
                            let px_x = x + dx;
                            if px_x < 0 || px_x >= self.w {
                                continue;
                            }
                            let m = src[(dy * bw + dx) as usize];
                            let lum = (((m >> 16) & 0xFF) + ((m >> 8) & 0xFF) + (m & 0xFF)) / 3;
                            if lum == 0 {
                                continue;
                            }
                            let a = lum as f32 / 255.0;
                            let inv = 1.0 - a;
                            let k = (py * self.w + px_x) as usize;
                            let dst = self.px[k];
                            let dr = ((dst >> 16) & 0xFF) as f32;
                            let dg = ((dst >> 8) & 0xFF) as f32;
                            let db = (dst & 0xFF) as f32;
                            let or = (fr * a + dr * inv).round().clamp(0.0, 255.0) as u32;
                            let og = (fg_g * a + dg * inv).round().clamp(0.0, 255.0) as u32;
                            let ob = (fb * a + db * inv).round().clamp(0.0, 255.0) as u32;
                            self.px[k] = 0xFF00_0000 | (or << 16) | (og << 8) | ob;
                        }
                    }
                }
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            let _ = DeleteDC(mdc);
        }
    }
}

pub(crate) fn resize_img_bilinear(img: &Img, nw: i32, nh: i32) -> Img {
    let (nw, nh) = super::logic::fit_size(nw, nh);
    let mut px = vec![0xFFFF_FFFFu32; (nw * nh) as usize];
    for y in 0..nh {
        let sy = ((y as f32 + 0.5) * (img.h as f32 / nh as f32) - 0.5).clamp(0.0, (img.h - 1) as f32);
        let y0 = sy.floor() as i32;
        let y1 = (y0 + 1).min(img.h - 1);
        let fy = sy - y0 as f32;
        for x in 0..nw {
            let sx = ((x as f32 + 0.5) * (img.w as f32 / nw as f32) - 0.5).clamp(0.0, (img.w - 1) as f32);
            let x0 = sx.floor() as i32;
            let x1 = (x0 + 1).min(img.w - 1);
            let fx = sx - x0 as f32;

            let p00 = img.px[(y0 * img.w + x0) as usize];
            let p10 = img.px[(y0 * img.w + x1) as usize];
            let p01 = img.px[(y1 * img.w + x0) as usize];
            let p11 = img.px[(y1 * img.w + x1) as usize];

            let interp = |shift: u32| -> u32 {
                let c00 = ((p00 >> shift) & 0xFF) as f32;
                let c10 = ((p10 >> shift) & 0xFF) as f32;
                let c01 = ((p01 >> shift) & 0xFF) as f32;
                let c11 = ((p11 >> shift) & 0xFF) as f32;
                let top = c00 + (c10 - c00) * fx;
                let bot = c01 + (c11 - c01) * fx;
                (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u32
            };
            px[(y * nw + x) as usize] = 0xFF00_0000 | (interp(16) << 16) | (interp(8) << 8) | interp(0);
        }
    }
    Img { w: nw, h: nh, px }
}

/// Why a picture could not be opened.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LoadError {
    Unreadable,
    TooLarge(u32, u32),
}

pub(crate) fn load_wic(path: &Path) -> Option<Img> {
    load_picture(path).ok()
}

/// How a camera held the picture (EXIF orientation), as a turn or mirror for WIC. None = as stored.
fn stored_turn(frame: &IWICBitmapFrameDecode) -> Option<WICBitmapTransformOptions> {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToUInt32};
    // SAFETY: the variant is cleared after reading.
    let n = unsafe {
        let q = frame.GetMetadataQueryReader().ok()?;
        let mut v = Default::default();
        q.GetMetadataByName(windows::core::w!("/app1/ifd/{ushort=274}"), &mut v).ok()?;
        let n = PropVariantToUInt32(&v).ok();
        let _ = PropVariantClear(&mut v);
        n?
    };
    let or = |a: WICBitmapTransformOptions, b: WICBitmapTransformOptions| WICBitmapTransformOptions(a.0 | b.0);
    Some(match n {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => or(WICBitmapTransformRotate270, WICBitmapTransformFlipHorizontal),
        6 => WICBitmapTransformRotate90,
        7 => or(WICBitmapTransformRotate90, WICBitmapTransformFlipHorizontal),
        8 => WICBitmapTransformRotate270,
        _ => return None,
    })
}

pub(crate) fn load_picture(path: &Path) -> Result<Img, LoadError> {
    let f: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.map_err(|_| LoadError::Unreadable)?;
    let pw = to_wide_z(&path.to_string_lossy());
    let frame = unsafe { f.CreateDecoderFromFilename(pcw(&pw), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).and_then(|d| d.GetFrame(0)) }
        .map_err(|_| LoadError::Unreadable)?;
    let (mut w, mut h) = (0u32, 0u32);
    unsafe { frame.GetSize(&mut w, &mut h) }.map_err(|_| LoadError::Unreadable)?;
    if !super::logic::size_ok(w as i64, h as i64) {
        return Err(if w == 0 || h == 0 { LoadError::Unreadable } else { LoadError::TooLarge(w, h) });
    }
    decode(&f, &frame).ok_or(LoadError::Unreadable)
}

fn decode(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<Img> {
    let src: &IWICBitmapSource = frame;
    let conv = unsafe { f.CreateFormatConverter() }.ok()?;
    unsafe {
        conv.Initialize(src, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)
    }
    .ok()?;
    let mut out: IWICBitmapSource = windows::core::Interface::cast(&conv).ok()?;
    if let Some(t) = stored_turn(frame) {
        // Kept in memory first: turning straight from a JPEG decodes it once per row.
        let turned = unsafe {
            f.CreateBitmapFromSource(&conv, windows::Win32::Graphics::Imaging::WICBitmapCacheOnLoad)
                .and_then(|b| f.CreateBitmapFlipRotator().and_then(|r| r.Initialize(&b, t).map(|_| r)))
        };
        if let Ok(r) = turned {
            out = windows::core::Interface::cast(&r).ok()?;
        }
    }
    let (mut w, mut h) = (0u32, 0u32);
    unsafe { out.GetSize(&mut w, &mut h) }.ok()?;
    let mut px = vec![0u32; w as usize * h as usize];
    let raw = unsafe { std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4) };
    unsafe { out.CopyPixels(std::ptr::null(), w * 4, raw) }.ok()?;
    for p in &mut px {
        let a = (*p >> 24) & 0xFF;
        if a < 255 {
            // Composite transparent PNG onto crisp white canvas background
            let inv = 255 - a;
            let r = ((((*p >> 16) & 0xFF) * a + 255 * inv + 127) / 255).min(255);
            let g = ((((*p >> 8) & 0xFF) * a + 255 * inv + 127) / 255).min(255);
            let b = ((((*p) & 0xFF) * a + 255 * inv + 127) / 255).min(255);
            *p = 0xFF00_0000 | (r << 16) | (g << 8) | b;
        }
    }
    Some(Img { w: w as i32, h: h as i32, px })
}

/// Saves the picture atomically: encode into a temporary file in the same folder, then
/// replace the target only when encoding fully succeeded. On any failure (for example a
/// full disk) the old file is left untouched and the temporary file is removed.
pub(crate) fn save_image(path: &Path, img: &Img) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "png".into());
    let container = match ext.as_str() {
        "jpg" | "jpeg" | "jpe" => GUID_ContainerFormatJpeg,
        "bmp" => GUID_ContainerFormatBmp,
        _ => GUID_ContainerFormatPng,
    };
    let tmp = super::logic::save_temp_path(path);
    if !write_encoded(&tmp, img, container) {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    // std::fs::rename replaces an existing target on Windows (MoveFileEx with replace).
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

const QUALITY_VALUE: &str = "PaintJpegQuality";

/// JPEG quality in percent (File menu); 90 until changed.
pub(crate) fn jpeg_quality() -> u32 {
    crate::reg::get_dword(crate::reg::OUR_KEY, QUALITY_VALUE).unwrap_or(90).clamp(10, 100)
}

pub(crate) fn set_quality(q: u32) {
    crate::reg::set_dword(crate::reg::OUR_KEY, QUALITY_VALUE, q);
}

fn set_jpeg_quality(bag: &windows::Win32::System::Com::StructuredStorage::IPropertyBag2, percent: u32) {
    use windows::Win32::System::Com::StructuredStorage::PROPBAG2;
    use windows::Win32::System::Variant::VARIANT;
    let set = |name: &str, v: VARIANT| {
        let mut n = to_wide_z(name);
        let p = PROPBAG2 { pstrName: windows::core::PWSTR(n.as_mut_ptr()), ..Default::default() };
        // SAFETY: name and value live until the call returns; an unknown option is refused and changes nothing.
        let _ = unsafe { bag.Write(1, &p, &v) };
    };
    set("ImageQuality", VARIANT::from(percent as f32 / 100.0));
    if percent >= 95 {
        // Full colour resolution (4:4:4): thin red lines and small text stay sharp.
        set("JpegYCrCbSubsampling", VARIANT::from(3u8));
    }
}

fn write_encoded(path: &Path, img: &Img, container: windows::core::GUID) -> bool {
    encode_with(path, img, container, jpeg_quality())
}

fn encode_with(path: &Path, img: &Img, container: windows::core::GUID, quality: u32) -> bool {
    let Ok(f) = (unsafe { CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }) else {
        return false;
    };
    let Ok(stream) = (unsafe { f.CreateStream() }) else { return false };
    let pw = to_wide_z(&path.to_string_lossy());
    if unsafe { stream.InitializeFromFilename(pcw(&pw), GENERIC_WRITE.0) }.is_err() {
        return false;
    }
    let Ok(enc) = (unsafe { f.CreateEncoder(&container, std::ptr::null()) }) else { return false };
    if unsafe { enc.Initialize(&stream, WICBitmapEncoderNoCache) }.is_err() {
        return false;
    }
    let (mut frame, mut bag) = (None, None);
    if unsafe { enc.CreateNewFrame(&mut frame, &mut bag) }.is_err() {
        return false;
    }
    let Some(frame) = frame else { return false };
    if container == GUID_ContainerFormatJpeg {
        if let Some(bag) = &bag {
            set_jpeg_quality(bag, quality);
        }
    }
    if unsafe { frame.Initialize(bag.as_ref()) }.is_err() || unsafe { frame.SetSize(img.w as u32, img.h as u32) }.is_err() {
        return false;
    }
    let mut fmt = GUID_WICPixelFormat32bppBGRA;
    if unsafe { frame.SetPixelFormat(&mut fmt) }.is_err() {
        return false;
    }
    // The encoder answers with the format it really takes (JPEG: 24-bit), so the pixels go through a converter.
    // Raw 32-bit rows handed to a 24-bit encoder come out as coloured noise.
    let raw = unsafe { std::slice::from_raw_parts(img.px.as_ptr() as *const u8, img.px.len() * 4) };
    let written = unsafe {
        f.CreateBitmapFromMemory(img.w as u32, img.h as u32, &GUID_WICPixelFormat32bppBGRA, (img.w * 4) as u32, raw).and_then(|bmp| {
            if fmt == GUID_WICPixelFormat32bppBGRA {
                return frame.WriteSource(&bmp, std::ptr::null());
            }
            let conv = f.CreateFormatConverter()?;
            conv.Initialize(&bmp, &fmt, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)?;
            frame.WriteSource(&conv, std::ptr::null())
        })
    };
    if written.is_err() {
        return false;
    }
    unsafe { frame.Commit().and_then(|_| enc.Commit()) }.is_ok()
}

pub(crate) fn copy_img_clipboard(hwnd: HWND, img: &Img) -> bool {
    let hdr_sz = std::mem::size_of::<BITMAPINFOHEADER>();
    let px_bytes = img.px.len() * 4;
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, hdr_sz + px_bytes) {
            let ptr = GlobalLock(hmem) as *mut u8;
            if !ptr.is_null() {
                let hdr = BITMAPINFOHEADER {
                    biSize: hdr_sz as u32,
                    biWidth: img.w,
                    biHeight: -img.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: px_bytes as u32,
                    ..Default::default()
                };
                std::ptr::copy_nonoverlapping(&hdr as *const _ as *const u8, ptr, hdr_sz);
                std::ptr::copy_nonoverlapping(img.px.as_ptr() as *const u8, ptr.add(hdr_sz), px_bytes);
                let _ = GlobalUnlock(hmem);
                SetClipboardData(8 /* CF_DIB */, Some(windows::Win32::Foundation::HANDLE(hmem.0))).is_ok()
            } else {
                false
            }
        } else {
            false
        };
        let _ = CloseClipboard();
        ok
    }
}

pub(crate) fn paste_img_clipboard(hwnd: HWND) -> Option<Img> {
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let out = (|| {
            let hd = GetClipboardData(8 /* CF_DIB */).ok()?;
            if hd.0.is_null() {
                return None;
            }
            let hmem = windows::Win32::Foundation::HGLOBAL(hd.0);
            let ptr = GlobalLock(hmem) as *const u8;
            if ptr.is_null() {
                return None;
            }
            let hdr = &*(ptr as *const BITMAPINFOHEADER);
            let w = hdr.biWidth;
            let top_down = hdr.biHeight < 0;
            let h = hdr.biHeight.abs();
            let bpp = hdr.biBitCount;
            let res = if w > 0 && h > 0 && super::logic::size_ok(w as i64, h as i64) && (bpp == 32 || bpp == 24) {
                let src_base = ptr.add(hdr.biSize as usize);
                let stride = (((w as usize * bpp as usize) + 31) / 32) * 4;
                let mut px = vec![0xFFFF_FFFFu32; (w * h) as usize];
                for y in 0..h as usize {
                    let sy = if top_down { y } else { (h as usize) - 1 - y };
                    let row = src_base.add(sy * stride);
                    for x in 0..w as usize {
                        let (b, g, r) = if bpp == 32 {
                            (*row.add(x * 4), *row.add(x * 4 + 1), *row.add(x * 4 + 2))
                        } else {
                            (*row.add(x * 3), *row.add(x * 3 + 1), *row.add(x * 3 + 2))
                        };
                        px[y * w as usize + x] = 0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                    }
                }
                Some(Img { w, h, px })
            } else {
                None
            };
            let _ = GlobalUnlock(hmem);
            res
        })();
        let _ = CloseClipboard();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("aether-paint-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn com() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    }

    /// Colourful noise: hard to compress, so the quality setting shows.
    fn noisy(w: i32, h: i32) -> Img {
        let mut img = Img::blank(w, h, 0);
        let mut x = 7u32;
        for p in &mut img.px {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *p = 0xFF00_0000 | (x >> 8);
        }
        img
    }

    #[test]
    fn jpeg_quality_reaches_the_file() {
        com();
        let d = scratch("quality");
        let img = noisy(160, 120);
        let len = |q: u32| {
            let p = d.join(format!("{q}.jpg"));
            assert!(encode_with(&p, &img, GUID_ContainerFormatJpeg, q));
            let back = load_wic(&p).unwrap();
            assert_eq!((back.w, back.h), (160, 120));
            std::fs::metadata(&p).unwrap().len()
        };
        let (small, good, best) = (len(75), len(90), len(100));
        assert!(small < good && good < best, "{small} {good} {best}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_wide_picture_opens_and_saves() {
        com();
        let d = scratch("wide");
        let p = d.join("wide.png");
        // Wider than the old limit of 8192.
        let mut img = Img::blank(12_000, 40, 0xFFFF_FFFF);
        img.plot(11_999, 39, 0xFF12_3456);
        assert!(save_image(&p, &img));
        let back = load_picture(&p).unwrap();
        assert_eq!((back.w, back.h, back.px[back.px.len() - 1]), (12_000, 40, 0xFF12_3456));
        std::fs::write(d.join("broken.png"), b"not a picture").unwrap();
        assert_eq!(load_picture(&d.join("broken.png")).err(), Some(LoadError::Unreadable));
        let _ = std::fs::remove_dir_all(d);
    }

    /// Four coloured quarters must come back where they were, in every format.
    #[test]
    fn colours_survive_every_format() {
        com();
        let d = scratch("colours");
        let quarters = [0xFFE0_2020u32, 0xFF20_C040, 0xFF20_40E0, 0xFFF0_F0F0];
        let mut img = Img::blank(64, 48, 0);
        for y in 0..48 {
            for x in 0..64 {
                img.px[(y * 64 + x) as usize] = quarters[(y / 24 * 2 + x / 32) as usize];
            }
        }
        for ext in ["png", "bmp", "jpg"] {
            let p = d.join(format!("a.{ext}"));
            assert!(save_image(&p, &img), "{ext}");
            let b = load_wic(&p).unwrap();
            for (i, want) in quarters.iter().enumerate() {
                let (x, y) = (16 + 32 * (i % 2), 12 + 24 * (i / 2));
                let got = b.px[y * 64 + x];
                for sh in [16, 8, 0] {
                    let diff = ((got >> sh) & 0xFF).abs_diff((want >> sh) & 0xFF);
                    assert!(diff <= 6, "{ext} quarter {i}: {got:08X} instead of {want:08X}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
