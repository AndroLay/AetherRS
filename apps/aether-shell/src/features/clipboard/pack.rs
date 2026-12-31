//! Pictures that are too large to lie in memory as they are, such as a picture of the whole screen: they are kept as PNG,
//! with a small one to look at. Works on the thread that reads the clipboard; pasting unpacks on a thread, too.

use aether_shell_core::media::img;
use super::state::Picture;

/// The small picture for the card, in pixels; enough for a screen at 200 %.
const SMALL: (usize, usize) = (180, 96);

/// The pixels of a picture that `Picture::check` found whole, from the top row down.
struct Rows<'a> {
    pic: &'a Picture,
    w: usize,
    h: usize,
    /// Bytes for one pixel: 3 or 4.
    deep: usize,
    /// From one row to the next.
    step: usize,
    /// The last row comes first.
    up: bool,
}

impl<'a> Rows<'a> {
    /// None for the rare kinds with few or other colors.
    fn of(pic: &'a Picture) -> Option<Rows<'a>> {
        let long = |at: usize| Some(u32::from_le_bytes(pic.dib.get(at..at + 4)?.try_into().ok()?));
        let deep = match (long(12)? >> 16, long(16)?) {
            (24, 0) => 3,
            (32, 0) => 4,
            (32, 3) if [long(40)?, long(44)?, long(48)?] == [0xFF_0000, 0xFF00, 0xFF] => 4,
            _ => return None,
        };
        let (w, h) = (pic.w as usize, pic.h as usize);
        Some(Rows { pic, w, h, deep, step: (w * deep).div_ceil(4) * 4, up: long(8)? as i32 > 0 })
    }

    fn row(&self, y: usize) -> &'a [u8] {
        let at = self.pic.pixels + self.step * if self.up { self.h - 1 - y } else { y };
        &self.pic.dib[at..at + self.w * self.deep]
    }

    /// Whether some places are to be see-through. Most programs leave the fourth byte at 0 or at 255 everywhere.
    fn clear(&self) -> bool {
        if self.deep != 4 {
            return false;
        }
        let first = self.row(0)[3];
        !matches!(first, 0 | 255) || (0..self.h).any(|y| self.row(y).chunks_exact(4).any(|p| p[3] != first))
    }

    /// The small picture, as it would lie on the clipboard.
    fn small(&self) -> (Vec<u8>, i32, i32) {
        let (tw, th) = (self.w.min(SMALL.0), self.h.min(SMALL.1));
        let mut out = Vec::with_capacity(40 + tw * th * 4);
        for v in [40, tw as u32, (th as i32).wrapping_neg() as u32, 32 << 16 | 1, 0, 0, 0, 0, 0, 0] {
            out.extend(v.to_le_bytes());
        }
        // Up to 4 x 4 places of what one small pixel stands for are enough.
        let places = |k: usize, of: usize, from: usize| (0..4).map(move |i| (k * from + (2 * i + 1) * from / 8) / of);
        for y in 0..th {
            for x in 0..tw {
                let mut sum = [0u32; 3];
                for row in places(y, th, self.h).map(|r| self.row(r)) {
                    for px in places(x, tw, self.w).map(|c| &row[c * self.deep..]) {
                        (0..3).for_each(|i| sum[i] += px[i] as u32);
                    }
                }
                out.extend(sum.map(|v| (v / 16) as u8));
                out.push(255);
            }
        }
        (out, tw as i32, th as i32)
    }
}

/// None when it is of a rare kind, or still larger than `most` bytes afterwards.
pub(super) fn pack(pic: Picture, most: usize) -> Option<Picture> {
    let rows = Rows::of(&pic)?;
    let deep = if rows.clear() { 4 } else { 3 };
    let png = img::encode_png_rows(pic.w as u32, pic.h as u32, deep, |y, to| {
        for (to, from) in to.chunks_exact_mut(deep).zip(rows.row(y as usize).chunks_exact(rows.deep)) {
            to.copy_from_slice(&from[..deep]);
        }
    });
    let png = png.map_err(|e| crate::log::log(&format!("clipboard history: {e}"))).ok()?;
    let (dib, dw, dh) = rows.small();
    (png.len() <= most).then(|| Picture { packed: Some(png.into()), dib, pixels: 40, dw, dh, ..pic })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 24 bits for a pixel, the last row first, as most programs copy.
    fn upside_down(w: usize, h: usize) -> Vec<u8> {
        let mut d = Vec::new();
        for v in [40, w as u32, h as u32, 24 << 16 | 1, 0, 0, 0, 0, 0, 0] {
            d.extend(v.to_le_bytes());
        }
        for y in (0..h).rev() {
            let from = d.len();
            (0..w).for_each(|x| d.extend([x as u8, y as u8, 7]));
            d.resize(from + (w * 3).div_ceil(4) * 4, 0);
        }
        d
    }

    #[test]
    fn a_large_picture_comes_back_as_it_was() {
        let pic = Picture::check(upside_down(201, 150)).expect("whole");
        let p = pack(pic, usize::MAX).expect("packed");
        assert_eq!((p.w, p.h, p.dw, p.dh), (201, 150, 180, 96));
        assert_eq!(p.dib.len(), 40 + 180 * 96 * 4);
        let back = img::decode_bytes_bgra(p.packed.as_deref().expect("packed")).expect("PNG");
        assert_eq!((back.w, back.h), (201, 150));
        assert_eq!(back.px[0], 0xFF07_0000);
        assert_eq!(back.px[149 * 201 + 200], 0xFF07_95C8);
    }

    #[test]
    fn a_picture_that_stays_too_large_is_left_out() {
        assert!(pack(Picture::check(upside_down(64, 64)).expect("whole"), 10).is_none());
    }
}
