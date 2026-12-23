//! Reading the text in a picture, with the recognizer that comes with Windows. Everything stays on this PC.

use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// One word, in picture pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Words on one line belong together; the numbers go up in reading order.
    pub line: u32,
}

/// Small pictures are enlarged first: letters under about 20 pixels are often misread.
fn zoom_for(w: u32, h: u32, max: u32) -> f32 {
    let long = w.max(h).max(1) as f32;
    if long > max as f32 {
        max as f32 / long
    } else if long * 2.0 <= (max as f32).min(5200.0) {
        2.0
    } else {
        1.0
    }
}

/// Resize with averaging between neighbours. `px` is `0xAARRGGBB`.
fn resize(px: &[u32], w: u32, h: u32, z: f32) -> (Vec<u32>, u32, u32) {
    if z == 1.0 {
        return (px.to_vec(), w, h);
    }
    let (nw, nh) = (((w as f32 * z) as u32).max(1), ((h as f32 * z) as u32).max(1));
    // Source column, next column and share for every new column: the same for all rows.
    let map = |n: u32, old: u32| -> Vec<(usize, usize, u32)> {
        (0..n)
            .map(|i| {
                let p = ((i as f32 + 0.5) / z - 0.5).clamp(0.0, (old - 1) as f32);
                let a = p as usize;
                (a, (a + 1).min(old as usize - 1), ((p - a as f32) * 256.0) as u32)
            })
            .collect()
    };
    let (cols, rows) = (map(nw, w), map(nh, h));
    let mix = |a: u32, b: u32, t: u32| -> u32 {
        let rb = ((a & 0xFF00FF) * (256 - t) + (b & 0xFF00FF) * t) >> 8;
        let g = ((a & 0x00FF00) * (256 - t) + (b & 0x00FF00) * t) >> 8;
        (rb & 0xFF00FF) | (g & 0x00FF00)
    };
    let mut out = Vec::with_capacity((nw * nh) as usize);
    for &(y0, y1, ty) in &rows {
        let (r0, r1) = (&px[y0 * w as usize..][..w as usize], &px[y1 * w as usize..][..w as usize]);
        out.extend(cols.iter().map(|&(x0, x1, tx)| 0xFF00_0000 | mix(mix(r0[x0], r0[x1], tx), mix(r1[x0], r1[x1], tx), ty)));
    }
    (out, nw, nh)
}

fn engine() -> Result<OcrEngine, String> {
    if let Ok(e) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(e);
    }
    let first = OcrEngine::AvailableRecognizerLanguages().ok().and_then(|l| l.GetAt(0).ok());
    first
        .or_else(|| Language::CreateLanguage(&HSTRING::from("en-US")).ok())
        .and_then(|l| OcrEngine::TryCreateFromLanguage(&l).ok())
        .ok_or_else(|| "Windows has no text recognition installed. Add it in Windows Settings, Language & region, Language options.".into())
}

/// All words in the picture in reading order. Takes up to a few seconds, so don't call it from a window's thread.
pub fn read(px: &[u32], w: u32, h: u32) -> Result<Vec<Word>, String> {
    if w == 0 || h == 0 || px.len() < (w * h) as usize {
        return Err("The picture is empty".into());
    }
    let eng = engine()?;
    let z = zoom_for(w, h, OcrEngine::MaxImageDimension().unwrap_or(2600));
    let (big, bw, bh) = resize(px, w, h, z);
    let run = || -> windows::core::Result<Vec<Word>> {
        // SAFETY: a u32 slice read as its own bytes.
        let bytes = unsafe { std::slice::from_raw_parts(big.as_ptr() as *const u8, big.len() * 4) };
        let wr = DataWriter::new()?;
        wr.WriteBytes(bytes)?;
        let bmp = SoftwareBitmap::CreateCopyFromBuffer(&wr.DetachBuffer()?, BitmapPixelFormat::Bgra8, bw as i32, bh as i32)?;
        let res = eng.RecognizeAsync(&bmp)?.get()?;
        let mut out = Vec::new();
        for (n, line) in res.Lines()?.into_iter().enumerate() {
            for word in line.Words()? {
                let r = word.BoundingRect()?;
                out.push(Word {
                    text: word.Text()?.to_string(),
                    x: r.X / z,
                    y: r.Y / z,
                    w: r.Width / z,
                    h: r.Height / z,
                    line: n as u32,
                });
            }
        }
        Ok(out)
    };
    run().map_err(|e| format!("Windows could not read the text (0x{:08X})", e.code().0))
}

/// Chinese and Japanese are written without spaces, and the recognizer returns every character on its own.
fn no_space(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// The words as text, one line per line of the picture.
pub fn join(words: &[Word]) -> String {
    let mut out = String::new();
    let mut prev: Option<&Word> = None;
    for w in words {
        if let Some(p) = prev {
            if p.line != w.line {
                out.push_str("\r\n");
            } else if !(p.text.ends_with(no_space) && w.text.starts_with(no_space)) {
                out.push(' ');
            }
        }
        out.push_str(&w.text);
        prev = Some(w);
    }
    out
}

/// The word at a point, or the nearest one: first the line by height, then the word in it.
pub fn nearest(words: &[Word], x: f32, y: f32) -> Option<usize> {
    let far = |v: f32, a: f32, len: f32| (a - v).max(v - (a + len)).max(0.0);
    let score = |w: &Word| far(y, w.y, w.h) * 4.0 + far(x, w.x, w.w);
    (0..words.len()).min_by(|&a, &b| score(&words[a]).total_cmp(&score(&words[b])))
}

/// Is the point on a word, with a little room around it?
pub fn on_word(words: &[Word], x: f32, y: f32) -> bool {
    words.iter().any(|w| {
        let m = w.h * 0.3;
        x >= w.x - m && x <= w.x + w.w + m && y >= w.y - m && y <= w.y + w.h + m
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(t: &str, x: f32, y: f32, line: u32) -> Word {
        Word { text: t.into(), x, y, w: 40.0, h: 20.0, line }
    }

    #[test]
    fn lines_and_spaces() {
        let w = [word("Hello", 0., 0., 0), word("world", 50., 0., 0), word("你", 0., 40., 1), word("好", 50., 40., 1), word("ok", 90., 40., 1)];
        assert_eq!(join(&w), "Hello world\r\n你好 ok");
        assert_eq!(join(&[]), "");
    }

    #[test]
    fn picks_the_right_word() {
        let w = [word("a", 0., 0., 0), word("b", 50., 0., 0), word("c", 0., 40., 1)];
        assert_eq!(nearest(&w, 55.0, 10.0), Some(1));
        assert_eq!(nearest(&w, 400.0, 12.0), Some(1), "right of the line: its last word");
        assert_eq!(nearest(&w, 10.0, 300.0), Some(2));
        assert_eq!(nearest(&[], 0.0, 0.0), None);
        assert!(on_word(&w, 42.0, 5.0) && !on_word(&w, 200.0, 5.0));
    }

    #[test]
    fn resizing_keeps_flat_colors_and_size() {
        let (p, w, h) = resize(&[0xFF10_80F0; 12], 4, 3, 2.0);
        assert_eq!((w, h, p.len()), (8, 6, 48));
        for v in p {
            for s in [0, 8, 16] {
                let d = ((v >> s) & 255) as i32 - ((0x1080F0u32 >> s) & 255) as i32;
                assert!(d.abs() <= 2, "{v:08X}");
            }
        }
        assert_eq!(zoom_for(1920, 1200, 10000), 2.0);
        assert_eq!(zoom_for(3840, 2160, 10000), 1.0);
        assert!(zoom_for(20000, 10, 10000) <= 0.5);
    }

    fn pixels(c: &crate::aether_settings::canvas::Canvas, w: i32, h: i32) -> Vec<u32> {
        use windows::Win32::Graphics::Gdi::*;
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        // SAFETY: a memory bitmap of w x h, copied out before it is freed.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(dc, bmp.into());
            c.blit(dc);
            let _ = GdiFlush();
            let out = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize).iter().map(|p| p | 0xFF00_0000).collect();
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            out
        }
    }

    /// Draws a sentence with a normal font and reads it back. Skipped where Windows has no recognizer.
    #[test]
    fn reads_real_text() {
        if engine().is_err() {
            eprintln!("no recognizer on this PC");
            return;
        }
        use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
        let c = Canvas::new(700, 120, 1.0).unwrap();
        let (white, ink) = (Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, Color { r: 0.1, g: 0.1, b: 0.1, a: 1.0 });
        c.fill(Rect { left: 0.0, top: 0.0, right: 700.0, bottom: 120.0 }, 0.0, white);
        let f = Font::new("Segoe UI", 16.0, 400, false, 1.0);
        c.text("Invoice number 20481 for March", &f, Rect { left: 20.0, top: 15.0, right: 690.0, bottom: 45.0 }, ink);
        c.text("Please pay before Friday", &f, Rect { left: 20.0, top: 60.0, right: 690.0, bottom: 90.0 }, ink);
        let px = pixels(&c, 700, 120);
        let words = read(&px, 700, 120).unwrap();
        assert_eq!(join(&words), "Invoice number 20481 for March\r\nPlease pay before Friday");
        assert!(words[0].x > 10.0 && words[0].x < 30.0 && words[0].y > 10.0 && words[0].y < 45.0, "{:?}", words[0]);
    }
}
