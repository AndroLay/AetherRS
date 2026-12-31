//! The bitmaps of the capture overlay: the frozen copy of the screen, its dimmed twin, and the part that is cut out.

use std::ffi::c_void;
use aether_core::few::SortFew;
use aether_shell_rt::prelude::*;
use super::area::Shot;

/// Top-down 32bpp DIB of `w`x`h`. Returns the handle and the pixel pointer.
pub(super) fn sa_dib(w: i32, h: i32) -> Option<(HBITMAP, *mut u8)> {
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: GetDC(None) is released in the same block; bi and bits live for the call.
    let made = unsafe {
        let sdc = GetDC(None);
        let made = CreateDIBSection(Some(sdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0);
        let _ = ReleaseDC(None, sdc);
        made
    };
    let b = made.ok()?;
    if bits.is_null() {
        sa_del(b);
        return None;
    }
    Some((b, bits as *mut u8))
}

/// Copy the virtual screen into `bmp` (BitBlt with CAPTUREBLT so layered windows are included).
pub(super) fn sa_capture(bmp: HBITMAP, vx: i32, vy: i32, vw: i32, vh: i32) -> bool {
    unsafe {
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let old = SelectObject(mdc, HGDIOBJ(bmp.0));
        let ok = BitBlt(mdc, 0, 0, vw, vh, Some(sdc), vx, vy, ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0)).is_ok();
        let _ = GdiFlush();
        let _ = SelectObject(mdc, old);
        let _ = DeleteDC(mdc);
        let _ = ReleaseDC(None, sdc);
        ok
    }
}

/// Fill `dst` with `src` at 55% brightness, alpha 255. Both are `n` bytes.
pub(super) fn sa_dim(src: *const u8, dst: *mut u8, n: usize) {
    // SAFETY: the caller gives two pictures of at least `n` bytes that don't overlap.
    let s = unsafe { std::slice::from_raw_parts(src, n) };
    let d = unsafe { std::slice::from_raw_parts_mut(dst, n) };
    for (dp, sp) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
        dp[0] = ((sp[0] as u16 * 140) >> 8) as u8;
        dp[1] = ((sp[1] as u16 * 140) >> 8) as u8;
        dp[2] = ((sp[2] as u16 * 140) >> 8) as u8;
        dp[3] = 255;
    }
}

pub(super) fn sa_del(b: HBITMAP) {
    if !b.0.is_null() {
        let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
    }
}

/// Copy (l, t, r, b) of the bright capture into a new top-down BGRA buffer with alpha 255.
pub(super) fn crop(s: &Shot, l: i32, t: i32, r: i32, b: i32) -> Vec<u8> {
    let (cw, ch) = ((r - l) as usize, (b - t) as usize);
    let row = cw * 4;
    let mut out = vec![0u8; row * ch];
    // SAFETY: bright_bits is the vw*vh 32bpp DIB owned by the shot; (l,t,r,b) is inside it.
    let src = unsafe { std::slice::from_raw_parts(s.bright_bits as *const u8, (s.vw as usize) * (s.vh as usize) * 4) };
    for (i, dst) in out.chunks_exact_mut(row).enumerate() {
        let o = ((t as usize + i) * s.vw as usize + l as usize) * 4;
        dst.copy_from_slice(&src[o..o + row]);
    }
    out
}

/// Freeform: make everything outside the drawn outline transparent white (scanline even-odd fill).
pub(super) fn mask_outside(px: &mut [u8], w: i32, h: i32, pts: &[(i32, i32)], ox: i32, oy: i32) {
    let poly: Vec<(f32, f32)> = pts.iter().map(|p| ((p.0 - ox) as f32, (p.1 - oy) as f32)).collect();
    let n = poly.len();
    let mut xs: Vec<f32> = Vec::new();
    for y in 0..h {
        let fy = y as f32 + 0.5;
        xs.clear();
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            if (a.1 <= fy && b.1 > fy) || (b.1 <= fy && a.1 > fy) {
                xs.push(a.0 + (fy - a.1) / (b.1 - a.1) * (b.0 - a.0));
            }
        }
        xs.sort_few_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let row = &mut px[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
        let mut inside_spans = xs.chunks_exact(2).map(|c| (c[0], c[1])).peekable();
        let mut span = inside_spans.next();
        for x in 0..w {
            let fx = x as f32 + 0.5;
            while let Some((_, e)) = span {
                if fx > e {
                    span = inside_spans.next();
                } else {
                    break;
                }
            }
            let inside = span.is_some_and(|(s, e)| fx >= s && fx <= e);
            if !inside {
                let p = &mut row[(x * 4) as usize..(x * 4 + 4) as usize];
                p.copy_from_slice(&[255, 255, 255, 0]);
            }
        }
    }
}
