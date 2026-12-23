//! Pure helpers for Paint: save targets and undo history limits. No Win32 calls here,
//! so they can be unit-tested from tests/paint_logic.rs.

use std::path::{Path, PathBuf};

/// Undo snapshots kept at most (the newest one is always kept).
pub const UNDO_MAX_ENTRIES: usize = 28;
/// Total pixel bytes kept across undo snapshots. Large pictures hit this first.
pub const UNDO_MAX_BYTES: usize = 192 << 20;

/// Temporary file used while saving. It sits in the same folder as the target so the
/// final rename stays on one volume and can replace the old file atomically.
pub fn save_temp_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".into());
    let tmp_name = format!(".{name}.{}.tmp", std::process::id());
    match target.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    }
}

/// How many of the oldest undo entries to drop so that the count and the total bytes
/// fit the limits. `sizes` is ordered oldest to newest; the newest entry is never dropped.
pub fn undo_drop_count(sizes: &[usize], max_entries: usize, max_bytes: usize) -> usize {
    let n = sizes.len();
    if n <= 1 {
        return 0;
    }
    let mut total: usize = sizes.iter().sum();
    let mut drop = 0;
    while drop < n - 1 && (n - drop > max_entries || total > max_bytes) {
        total -= sizes[drop];
        drop += 1;
    }
    drop
}

/// The window must not end the Windows session while there are unsaved changes.
pub fn blocks_session_end(dirty: bool) -> bool {
    dirty
}

/// Longest side and total size of a picture Paint works with (100 million pixels are 400 MB in memory).
pub const MAX_SIDE: i32 = 32_000;
pub const MAX_PIXELS: i64 = 100_000_000;

/// `w` x `h` can be opened or made.
pub fn size_ok(w: i64, h: i64) -> bool {
    w >= 1 && h >= 1 && w <= MAX_SIDE as i64 && h <= MAX_SIDE as i64 && w * h <= MAX_PIXELS
}

/// The nearest size that is allowed; a picture that is too large shrinks on both sides alike.
pub fn fit_size(w: i32, h: i32) -> (i32, i32) {
    let (w, h) = (w.clamp(1, MAX_SIDE), h.clamp(1, MAX_SIDE));
    if size_ok(w as i64, h as i64) {
        return (w, h);
    }
    let k = (MAX_PIXELS as f64 / (w as f64 * h as f64)).sqrt();
    (((w as f64 * k) as i32).max(1), ((h as f64 * k) as i32).max(1))
}

/// Formats Paint can write; a GIF or WebP that was opened has to be saved as one of these.
pub fn can_write(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg", "jpe", "bmp"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The part of a `w` x `h` picture that shows in a window: `scale` screen pixels per picture pixel, the picture's
/// left top corner at (`x`, `y`), the window from 0,0 to `vw` x `vh`. Left, top, width, height; None = nothing shows.
pub fn visible_part(w: i32, h: i32, scale: f32, x: f32, y: f32, vw: f32, vh: f32) -> Option<(i32, i32, i32, i32)> {
    if scale <= 0.0 {
        return None;
    }
    let side = |n: i32, at: f32, view: f32| {
        let a = ((-at / scale).floor() as i64).clamp(0, n as i64);
        let b = (((view - at) / scale).ceil() as i64).clamp(0, n as i64);
        (a as i32, (b - a) as i32)
    };
    let ((l, pw), (t, ph)) = (side(w, x, vw), side(h, y, vh));
    (pw > 0 && ph > 0).then_some((l, t, pw, ph))
}

/// The part (`l`, `t`, `pw`, `ph`) of a picture, drawn at `ow` x `oh`: exact pixels when nothing shrinks, an average
/// of up to 3 x 3 samples when it does.
#[allow(clippy::too_many_arguments)]
pub fn view_pixels(px: &[u32], w: i32, l: i32, t: i32, pw: i32, ph: i32, ow: i32, oh: i32) -> Vec<u32> {
    let (w, l, t) = (w as usize, l as usize, t as usize);
    let mut out = Vec::with_capacity((ow * oh) as usize);
    if (ow, oh) == (pw, ph) {
        for y in 0..ph as usize {
            let at = (t + y) * w + l;
            out.extend_from_slice(&px[at..at + pw as usize]);
        }
        return out;
    }
    let (kx, ky) = (pw as f32 / ow as f32, ph as f32 / oh as f32);
    let n = |k: f32| (k.ceil() as usize).clamp(1, 3);
    let (nx, ny) = (n(kx), n(ky));
    let col = |i: usize, k: f32, n: usize, j: usize, max: i32| (((i as f32 + (j as f32 + 0.5) / n as f32) * k) as usize).min(max as usize - 1);
    // Column positions are the same for every row.
    let cols: Vec<usize> = (0..ow as usize).flat_map(|x| (0..nx).map(move |j| (x, j))).map(|(x, j)| l + col(x, kx, nx, j, pw)).collect();
    for y in 0..oh as usize {
        let rows: Vec<usize> = (0..ny).map(|j| (t + col(y, ky, ny, j, ph)) * w).collect();
        for x in 0..ow as usize {
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for row in &rows {
                for c in &cols[x * nx..(x + 1) * nx] {
                    let p = px[row + c];
                    r += (p >> 16) & 0xFF;
                    g += (p >> 8) & 0xFF;
                    b += p & 0xFF;
                }
            }
            let k = (nx * ny) as u32;
            out.push(0xFF00_0000 | (r / k) << 16 | (g / k) << 8 | (b / k));
        }
    }
    out
}
