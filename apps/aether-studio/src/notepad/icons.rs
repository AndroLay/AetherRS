//! Vector line icons on a 16x16 grid, scaled to `R`, with crisp anti-aliased circles where needed.

use std::f32::consts::FRAC_PI_4;

use crate::notepad::gfx::{Canvas, R};

/// All vector icons used across Notepad's chrome, toolbar, find bar, and settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Doc,
    Pencil,
    Eye,
    Split,
    Lines,
    Outline,
    Gear,
    Search,
    Min,
    Max,
    Restore,
    Close,
    Plus,
    Up,
    Down,
    Left,
    Right,
    Folder,
    // Uniform vector format toolbar icons
    Bold,
    Italic,
    Heading,
    Code,
    Checklist,
    Strike,
    BulletList,
}

/// A point on the 16-unit grid, mapped to pixels in `r`.
fn p(r: R, x: f32, y: f32) -> (i32, i32) {
    let fx = r.l as f32 + x * r.w() as f32 / 16.0;
    let fy = r.t as f32 + y * r.h() as f32 / 16.0;
    (fx.round() as i32, fy.round() as i32)
}

/// Pen width: 1px per 12px of the box, at least 1.
fn pen(r: R) -> i32 {
    (r.w() / 12).max(1)
}

/// Draws icon `k` in box `r` with color `c` (0xRRGGBB).
pub fn draw(cv: &Canvas, k: Kind, r: R, c: u32) {
    let w = pen(r);
    let kscale = r.w() as f32 / 16.0;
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
            let cx = r.l as f32 + 8.0 * kscale;
            let cy = r.t as f32 + 8.0 * kscale;
            cv.circle_aa(cx, cy, (2.0 * kscale).max(1.8), c, 255);
        }
        Kind::Lines => {
            cv.poly(&[p(r, 2.0, 2.0), p(r, 2.0, 14.0)], c, w);
            for y in [4.0f32, 8.0, 12.0] {
                cv.poly(&[p(r, 5.0, y), p(r, 14.0, y)], c, w);
            }
        }
        Kind::Outline => {
            // Hierarchical heading outline icon: top bar + two indented sub-bars.
            cv.poly(&[p(r, 2.0, 3.5), p(r, 14.0, 3.5)], c, (w + 1).min(2));
            cv.poly(&[p(r, 4.5, 7.5), p(r, 13.5, 7.5)], c, w);
            cv.poly(&[p(r, 4.5, 11.5), p(r, 11.5, 11.5)], c, w);
            cv.poly(&[p(r, 2.5, 7.5), p(r, 2.5, 11.5)], c, w);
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
            // Crisp recognizable Settings cogwheel: solid 8-tooth gear outline + AA center axle hole.
            let cx = r.l as f32 + 8.0 * kscale;
            let cy = r.t as f32 + 8.0 * kscale;
            let ring_w = (1.65 * kscale).max(1.5);
            // Outer cog body ring
            cv.ring_aa(cx, cy, 4.5 * kscale, ring_w, c, 255);
            // Inner center hub ring
            cv.ring_aa(cx, cy, 1.9 * kscale, (1.15 * kscale).max(1.0), c, 255);
            // 8 stout trapezoidal/square-ended gear teeth
            let tooth_w = (2.1 * kscale).round().max(2.0) as i32;
            for i in 0..8 {
                let a = i as f32 * FRAC_PI_4;
                let (s, co) = (a.sin(), a.cos());
                let t0 = p(r, 8.0 + 4.9 * co, 8.0 + 4.9 * s);
                let t1 = p(r, 8.0 + 6.9 * co, 8.0 + 6.9 * s);
                cv.poly(&[t0, t1], c, tooth_w);
            }
        }
        Kind::Search => {
            let cx = r.l as f32 + 6.8 * kscale;
            let cy = r.t as f32 + 6.8 * kscale;
            cv.ring_aa(cx, cy, 4.2 * kscale, (1.3 * kscale).max(1.2), c, 255);
            cv.poly(&[p(r, 10.0, 10.0), p(r, 14.0, 14.0)], c, (w + 1).min(2));
        }
        Kind::Bold => {
            let bw = (w + 1).min(2);
            cv.poly(&[p(r, 4.5, 2.5), p(r, 4.5, 13.5)], c, bw);
            cv.poly(&[p(r, 4.5, 2.5), p(r, 9.5, 2.5), p(r, 11.2, 4.0), p(r, 11.2, 6.2), p(r, 9.5, 7.8), p(r, 4.5, 7.8)], c, bw);
            cv.poly(&[p(r, 4.5, 7.8), p(r, 10.2, 7.8), p(r, 12.0, 9.4), p(r, 12.0, 11.8), p(r, 10.2, 13.5), p(r, 4.5, 13.5)], c, bw);
        }
        Kind::Italic => {
            cv.poly(&[p(r, 6.8, 2.8), p(r, 12.2, 2.8)], c, w);
            cv.poly(&[p(r, 9.6, 2.8), p(r, 6.4, 13.2)], c, w);
            cv.poly(&[p(r, 3.8, 13.2), p(r, 9.2, 13.2)], c, w);
        }
        Kind::Heading => {
            let bw = (w + 1).min(2);
            cv.poly(&[p(r, 3.5, 2.8), p(r, 3.5, 13.2)], c, bw);
            cv.poly(&[p(r, 12.5, 2.8), p(r, 12.5, 13.2)], c, bw);
            cv.poly(&[p(r, 3.5, 8.0), p(r, 12.5, 8.0)], c, w);
        }
        Kind::Code => {
            // < / >
            cv.poly(&[p(r, 5.2, 4.2), p(r, 1.8, 8.0), p(r, 5.2, 11.8)], c, w);
            cv.poly(&[p(r, 10.8, 4.2), p(r, 14.2, 8.0), p(r, 10.8, 11.8)], c, w);
            cv.poly(&[p(r, 9.2, 3.2), p(r, 6.8, 12.8)], c, w);
        }
        Kind::Checklist => {
            // Rounded square box with crisp checkmark inside
            let box_pts = [
                p(r, 2.5, 2.5),
                p(r, 13.5, 2.5),
                p(r, 13.5, 13.5),
                p(r, 2.5, 13.5),
                p(r, 2.5, 2.5),
            ];
            cv.poly(&box_pts, c, w);
            cv.poly(&[p(r, 5.0, 8.2), p(r, 7.2, 10.6), p(r, 11.4, 5.6)], c, w);
        }
        Kind::Strike => {
            // S with crisp horizontal strikethrough bar
            cv.poly(
                &[
                    p(r, 11.2, 4.2),
                    p(r, 9.5, 2.8),
                    p(r, 6.5, 2.8),
                    p(r, 5.0, 4.4),
                    p(r, 5.4, 6.5),
                    p(r, 10.6, 9.5),
                    p(r, 11.0, 11.6),
                    p(r, 9.5, 13.2),
                    p(r, 6.5, 13.2),
                    p(r, 4.8, 11.8),
                ],
                c,
                w,
            );
            cv.poly(&[p(r, 2.0, 8.0), p(r, 14.0, 8.0)], c, w);
        }
        Kind::BulletList => {
            for y in [4.0f32, 8.0, 12.0] {
                let cx = r.l as f32 + 3.2 * kscale;
                let cy = r.t as f32 + y * kscale;
                cv.circle_aa(cx, cy, (1.25 * kscale).max(1.2), c, 255);
                cv.poly(&[p(r, 6.2, y), p(r, 14.0, y)], c, w);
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
    }
}
