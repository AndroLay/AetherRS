//! A picture of the user for the Start button. It is made small and square once, here, so that the taskbar only opens a
//! little file; the original can be moved or deleted afterwards.

use std::path::Path;

use crate::aether_settings::model::store::{install_dir, notify_shell, Store};
use aether_shell_core::media::img::{BgraImage, decode_file_bgra, encode_png_file, open_file_dialog};

/// Beside `settings.ini`.
pub const FILE: &str = "start-button.png";
/// Larger than Start is on any screen.
const SIDE: u32 = 256;
const MOST_BYTES: u64 = 40 << 20;
const MOST_SIDE: u32 = 12_000;

/// Asks for a picture and uses it at once. What to say, also when nothing was chosen.
pub fn choose() -> String {
    let Some(p) = open_file_dialog(Default::default(), "Pictures", "*.png;*.svg;*.ico;*.jpg;*.jpeg;*.bmp;*.gif;*.webp") else { return String::new() };
    let Some(small) = read(&p) else { return "Could not open this picture. Try a PNG, SVG, or JPG".into() };
    let store = Store::new();
    let to = install_dir().join(FILE);
    let new = to.with_extension("new");
    if encode_png_file(&new, &small).is_err() || std::fs::rename(&new, &to).is_err() {
        let _ = std::fs::remove_file(&new);
        return "Could not save the picture".into();
    }
    // Another number each time: the taskbar reads the file again.
    let next = store.get("shell", "barstartpic").and_then(|n| n.parse::<u16>().ok()).unwrap_or(0).wrapping_add(1);
    if !store.set("shell", "barstartpic", Some(&next.to_string())) || !store.set("shell", "barstart", Some("2")) {
        return "Could not save the setting".into();
    }
    notify_shell();
    "The Start button shows your picture".into()
}

pub(super) fn read(p: &Path) -> Option<BgraImage> {
    let len = std::fs::metadata(p).ok()?.len();
    if len > MOST_BYTES {
        return None;
    }
    let i = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        if len == 0 || len > 2 * 1024 * 1024 {
            return None;
        }
        let svg = std::fs::read(p).ok()?;
        let png = aether_shell_core::media::icon_convert::render_svg_to_png(&svg, SIDE)?;
        let tmp = std::env::temp_dir().join(format!("aether-start-svg-{}.png", std::process::id()));
        let ok = std::fs::write(&tmp, &png).is_ok();
        let img = if ok { decode_file_bgra(&tmp).ok() } else { None };
        let _ = std::fs::remove_file(&tmp);
        img?
    } else {
        decode_file_bgra(p).ok()?
    };
    (i.w > 0 && i.h > 0 && i.w <= MOST_SIDE && i.h <= MOST_SIDE && i.px.len() >= i.w as usize * i.h as usize).then(|| square(&i))?
}

/// The picture without its empty border, in the middle of a transparent square of at most `SIDE`. Nothing is cut off, and
/// a small icon is not made larger. None when there is nothing to see.
fn square(i: &BgraImage) -> Option<BgraImage> {
    let at = |x: u32, y: u32| i.px[(y * i.w + x) as usize];
    let (mut l, mut t, mut r, mut b) = (i.w, i.h, 0, 0);
    for y in 0..i.h {
        for x in 0..i.w {
            if at(x, y) >> 24 > 8 {
                (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
            }
        }
    }
    if r <= l || b <= t {
        return None;
    }
    let (w, h) = (r - l, b - t);
    let most = w.max(h);
    let side = most.min(SIDE);
    let to = |v: u32| (v * side).div_ceil(most).max(1);
    let (dw, dh) = (to(w).min(side), to(h).min(side));
    let mut px = vec![0u32; (side * side) as usize];
    for y in 0..dh {
        for x in 0..dw {
            // The mean of all points that fall on this one, each as heavy as it is opaque.
            let part = |n: u32, of: u32, all: u32| (n * all / of, ((n + 1) * all).div_ceil(of).min(all));
            let ((x0, x1), (y0, y1)) = (part(x, dw, w), part(y, dh, h));
            let (mut sum, mut n) = ([0u64; 4], 0u64);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let c = at(l + sx, t + sy);
                    let a = u64::from(c >> 24);
                    for (k, s) in sum.iter_mut().take(3).enumerate() {
                        *s += u64::from(c >> (8 * k) & 255) * a;
                    }
                    sum[3] += a;
                    n += 1;
                }
            }
            if sum[3] > 0 {
                let color = |k: usize| ((sum[k] + sum[3] / 2) / sum[3]) as u32;
                let alpha = ((sum[3] + n / 2) / n) as u32;
                px[((y + (side - dh) / 2) * side + x + (side - dw) / 2) as usize] = alpha << 24 | color(2) << 16 | color(1) << 8 | color(0);
            }
        }
    }
    Some(BgraImage { px, w: side, h: side })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_becomes_a_small_square_and_nothing_is_cut_off() {
        // Red, twice as wide as high, with an empty border.
        let (w, h) = (1040u32, 540u32);
        let inside = |x: u32, y: u32| (20..1020).contains(&x) && (20..520).contains(&y);
        let px = (0..w * h).map(|n| if inside(n % w, n / w) { 0xFFFF_0000 } else { 0 }).collect();
        let s = square(&BgraImage { px, w, h }).unwrap();
        assert_eq!((s.w, s.h), (256, 256));
        let at = |x: u32, y: u32| s.px[(y * 256 + x) as usize];
        assert_eq!((at(0, 128), at(255, 128), at(128, 10), at(128, 250)), (0xFFFF_0000, 0xFFFF_0000, 0, 0));
        // An icon stays as small as it is; an empty picture is none.
        assert_eq!(square(&BgraImage { px: vec![0xFF00_00FF; 32 * 32], w: 32, h: 32 }).unwrap().w, 32);
        assert!(square(&BgraImage { px: vec![0; 16], w: 4, h: 4 }).is_none());
    }
}
