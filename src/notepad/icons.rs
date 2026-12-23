//! Ikon garis (pena GDI) pada grid 16×16 unit yang diskala ke kotak `R`.
//! Tanpa font ikon dan tanpa berkas aset tambahan.
#![allow(dead_code)]

use std::f32::consts::FRAC_PI_4;

use crate::notepad::gfx::{Canvas, R};

/// Jenis ikon yang tersedia.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Doc,
    Pencil,
    Eye,
    Split,
    Lines,
    Gear,
    Min,
    Max,
    Restore,
    Close,
    Plus,
    Up,
    Down,
    Left,
    Right,
    Check,
    Folder,
}

/// Titik pada grid 16 unit, dipetakan ke piksel di dalam `r`.
fn p(r: R, x: f32, y: f32) -> (i32, i32) {
    let fx = r.l as f32 + x * r.w() as f32 / 16.0;
    let fy = r.t as f32 + y * r.h() as f32 / 16.0;
    (fx.round() as i32, fy.round() as i32)
}

/// Lebar pena: 1px per 12px kotak, minimal 1.
fn pen(r: R) -> i32 {
    (r.w() / 12).max(1)
}

/// Gambar ikon `k` di dalam kotak `r` dengan warna `c` (0xRRGGBB).
pub fn draw(cv: &Canvas, k: Kind, r: R, c: u32) {
    let w = pen(r);
    match k {
        Kind::Folder => {
            let shape = [
                p(r, 1.5, 3.5),
                p(r, 6.0, 3.5),
                p(r, 7.5, 5.0),
                p(r, 14.5, 5.0),
                p(r, 14.5, 13.5),
                p(r, 1.5, 13.5),
                p(r, 1.5, 3.5),
            ];
            cv.poly(&shape, c, w);
            cv.poly(&[p(r, 1.5, 7.0), p(r, 14.5, 7.0)], c, w);
        }
        Kind::Doc => {
            let page = [
                p(r, 3.5, 1.5),
                p(r, 9.5, 1.5),
                p(r, 12.5, 4.5),
                p(r, 12.5, 14.5),
                p(r, 3.5, 14.5),
                p(r, 3.5, 1.5),
            ];
            cv.poly(&page, c, w);
            cv.poly(&[p(r, 9.5, 1.5), p(r, 9.5, 4.5), p(r, 12.5, 4.5)], c, w);
            cv.poly(&[p(r, 6.0, 8.5), p(r, 10.0, 8.5)], c, w);
            cv.poly(&[p(r, 6.0, 11.0), p(r, 10.0, 11.0)], c, w);
        }
        Kind::Pencil => {
            let body = [
                p(r, 10.5, 2.5),
                p(r, 13.5, 5.5),
                p(r, 5.5, 13.5),
                p(r, 2.5, 13.5),
                p(r, 2.5, 10.5),
                p(r, 10.5, 2.5),
            ];
            cv.poly(&body, c, w);
            cv.poly(&[p(r, 8.5, 4.5), p(r, 11.5, 7.5)], c, w);
        }
        Kind::Eye => {
            let outline = [
                (1.5, 8.0),
                (4.0, 4.6),
                (8.0, 3.0),
                (12.0, 4.6),
                (14.5, 8.0),
                (12.0, 11.4),
                (8.0, 13.0),
                (4.0, 11.4),
                (1.5, 8.0),
            ];
            let pts: Vec<(i32, i32)> = outline.iter().map(|&(x, y)| p(r, x, y)).collect();
            cv.poly(&pts, c, w);
            let (cx, cy) = p(r, 8.0, 8.0);
            cv.circle(cx, cy, (r.w() * 2 / 16).max(2), c);
        }
        Kind::Lines => {
            // Nomor baris: garis gutter vertikal dan tiga baris teks.
            cv.poly(&[p(r, 2.0, 2.0), p(r, 2.0, 14.0)], c, w);
            for y in [4.0f32, 8.0, 12.0] {
                cv.poly(&[p(r, 5.0, y), p(r, 14.0, y)], c, w);
            }
        }
        Kind::Split => {
            let frame = [
                p(r, 2.5, 2.5),
                p(r, 13.5, 2.5),
                p(r, 13.5, 13.5),
                p(r, 2.5, 13.5),
                p(r, 2.5, 2.5),
            ];
            cv.poly(&frame, c, w);
            cv.poly(&[p(r, 8.0, 2.5), p(r, 8.0, 13.5)], c, w);
        }
        Kind::Gear => {
            let k = r.w() as f32 / 16.0;
            let (cx, cy) = p(r, 8.0, 8.0);
            cv.ring(cx, cy, ((4.4 * k).round() as i32).max(2), c, w);
            cv.ring(cx, cy, ((1.5 * k).round() as i32).max(1), c, w);
            for i in 0..8 {
                let a = i as f32 * FRAC_PI_4;
                let (s, co) = (a.sin(), a.cos());
                let t0 = p(r, 8.0 + 5.0 * co, 8.0 + 5.0 * s);
                let t1 = p(r, 8.0 + 7.0 * co, 8.0 + 7.0 * s);
                cv.poly(&[t0, t1], c, w);
            }
        }
        Kind::Min => cv.poly(&[p(r, 3.0, 8.0), p(r, 13.0, 8.0)], c, w),
        Kind::Max => {
            let sq = [
                p(r, 3.0, 3.0),
                p(r, 13.0, 3.0),
                p(r, 13.0, 13.0),
                p(r, 3.0, 13.0),
                p(r, 3.0, 3.0),
            ];
            cv.poly(&sq, c, w);
        }
        Kind::Restore => {
            cv.poly(
                &[p(r, 5.0, 3.0), p(r, 13.0, 3.0), p(r, 13.0, 11.0), p(r, 11.0, 11.0)],
                c,
                w,
            );
            let front = [
                p(r, 3.0, 5.0),
                p(r, 11.0, 5.0),
                p(r, 11.0, 13.0),
                p(r, 3.0, 13.0),
                p(r, 3.0, 5.0),
            ];
            cv.poly(&front, c, w);
        }
        Kind::Close => {
            cv.poly(&[p(r, 3.0, 3.0), p(r, 13.0, 13.0)], c, w);
            cv.poly(&[p(r, 13.0, 3.0), p(r, 3.0, 13.0)], c, w);
        }
        Kind::Plus => {
            cv.poly(&[p(r, 3.0, 8.0), p(r, 13.0, 8.0)], c, w);
            cv.poly(&[p(r, 8.0, 3.0), p(r, 8.0, 13.0)], c, w);
        }
        Kind::Up => cv.poly(&[p(r, 3.5, 10.5), p(r, 8.0, 6.0), p(r, 12.5, 10.5)], c, w),
        Kind::Down => cv.poly(&[p(r, 3.5, 5.5), p(r, 8.0, 10.0), p(r, 12.5, 5.5)], c, w),
        Kind::Left => cv.poly(&[p(r, 10.5, 3.5), p(r, 6.0, 8.0), p(r, 10.5, 12.5)], c, w),
        Kind::Right => cv.poly(&[p(r, 5.5, 3.5), p(r, 10.0, 8.0), p(r, 5.5, 12.5)], c, w),
        Kind::Check => cv.poly(&[p(r, 3.5, 8.5), p(r, 6.5, 11.5), p(r, 12.5, 4.5)], c, w),
    }
}
