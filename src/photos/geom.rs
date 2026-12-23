//! Picture geometry: EXIF orientation as quarter turns, fit zoom, and zoom about a point.
//! Kept free of window state so the math can be tested on its own.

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
