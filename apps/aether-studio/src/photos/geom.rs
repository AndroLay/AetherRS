//! Picture geometry: EXIF orientation as quarter turns, fit zoom, and zoom about a point.
//! Kept free of window state so the math can be tested on its own.

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::CropHandle;

/// Quarter turns clockwise and whether to mirror, for EXIF orientation `o` (1..=8) plus `rot` user turns.
/// The mirror is applied first, then the rotation.
pub fn orient_turns(o: u32, rot: u32) -> (u32, bool) {
    let (q, flip) = match o {
        2 => (0, true),
        3 => (2, false),
        4 => (2, true),
        5 => (3, true),
        6 => (1, false),
        7 => (1, true),
        8 => (3, false),
        _ => (0, false),
    };
    ((q + rot) % 4, flip)
}

/// Zoom that shows a `dw` x `dh` picture inside a `view_w` x `view_h` viewport. Never enlarges.
pub fn fit_zoom(dw: f32, dh: f32, view_w: f32, view_h: f32) -> f32 {
    (view_w / dw).min(view_h / dh).min(1.0).max(0.0001)
}

/// Largest pan that keeps a picture of `size` inside a `view` in one axis; 0 when it fits.
pub fn clamp_pan(size: f32, view: f32, pan: f32) -> f32 {
    let over = (size - view) / 2.0;
    if over <= 0.0 { 0.0 } else { pan.clamp(-over, over) }
}

/// New pan after zooming from `old` to `new` so the picture point under `at` stays put.
/// `mid` is the viewport centre and `pan` the current pan (the picture centre is `mid + pan`).
pub fn zoom_about(old: f32, new: f32, pan: (f32, f32), mid: (f32, f32), at: (f32, f32)) -> (f32, f32) {
    let (qx, qy) = ((at.0 - (mid.0 + pan.0)) / old, (at.1 - (mid.1 + pan.1)) / old);
    (at.0 - qx * new - mid.0, at.1 - qy * new - mid.1)
}

/// Turns a part given as fractions (left, top, right, bottom) into x, y, width and height in pixels: at least one
/// pixel, never outside the picture.
pub fn crop_pixels(w: u32, h: u32, part: [f64; 4]) -> (u32, u32, u32, u32) {
    let along = |len: u32, a: f64, b: f64| {
        let (a, b) = (a.min(b).clamp(0.0, 1.0), a.max(b).clamp(0.0, 1.0));
        let start = ((a * len as f64).round() as u32).min(len.saturating_sub(1));
        let end = ((b * len as f64).round() as u32).clamp(start + 1, len.max(start + 1));
        (start, end - start)
    };
    let ((x, cw), (y, ch)) = (along(w, part[0], part[2]), along(h, part[1], part[3]));
    (x, y, cw, ch)
}

/// What a crop frame becomes when it is dragged by `handle`: `orig` are left, top, right and bottom as parts of the
/// picture, `dx` and `dy` how far the mouse went. It never leaves the picture and never gets narrower than 5 %.
pub fn drag_crop(handle: CropHandle, orig: [f32; 4], dx: f32, dy: f32) -> [f32; 4] {
    let min_s = 0.05f32;
    let [mut l, mut t, mut r, mut b] = orig;
    match handle {
        CropHandle::Left => {
            l = (orig[0] + dx).clamp(0.0, orig[2] - min_s);
        }
        CropHandle::Right => {
            r = (orig[2] + dx).clamp(orig[0] + min_s, 1.0);
        }
        CropHandle::Top => {
            t = (orig[1] + dy).clamp(0.0, orig[3] - min_s);
        }
        CropHandle::Bottom => {
            b = (orig[3] + dy).clamp(orig[1] + min_s, 1.0);
        }
        CropHandle::TopLeft => {
            l = (orig[0] + dx).clamp(0.0, orig[2] - min_s);
            t = (orig[1] + dy).clamp(0.0, orig[3] - min_s);
        }
        CropHandle::TopRight => {
            r = (orig[2] + dx).clamp(orig[0] + min_s, 1.0);
            t = (orig[1] + dy).clamp(0.0, orig[3] - min_s);
        }
        CropHandle::BottomLeft => {
            l = (orig[0] + dx).clamp(0.0, orig[2] - min_s);
            b = (orig[3] + dy).clamp(orig[1] + min_s, 1.0);
        }
        CropHandle::BottomRight => {
            r = (orig[2] + dx).clamp(orig[0] + min_s, 1.0);
            b = (orig[3] + dy).clamp(orig[1] + min_s, 1.0);
        }
        CropHandle::Move => {
            let w_box = orig[2] - orig[0];
            let h_box = orig[3] - orig[1];
            l = (orig[0] + dx).clamp(0.0, (1.0 - w_box).max(0.0));
            t = (orig[1] + dy).clamp(0.0, (1.0 - h_box).max(0.0));
            r = l + w_box;
            b = t + h_box;
        }
    }
    [l, t, r, b]
}

/// The value of a slider drawn in `r` when the mouse is at `x`.
pub(crate) fn slider_at(r: &D2D_RECT_F, scale: f32, x: f32, min: i32, max: i32) -> i32 {
    let tw = (r.right - r.left - 8.0 * scale).max(1.0);
    let frac = ((x - (r.left + 4.0 * scale)) / tw).clamp(0.0, 1.0);
    (min as f32 + frac * (max - min) as f32).round() as i32
}

/// How far a list is scrolled when the mouse is at `y` on its scroll track.
pub(crate) fn scroll_at(track: &D2D_RECT_F, y: f32, most: f32) -> f32 {
    ((y - track.top) / (track.bottom - track.top).max(1.0)).clamp(0.0, 1.0) * most
}
