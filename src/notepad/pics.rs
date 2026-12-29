//! Pictures of the preview. Their size is read while the page is laid out; they are decoded when they come into view and
//! given back when they leave it, so a document full of photos costs no more than what is on the screen.
//!
//! Only files of this PC, never something from the internet: opening a note must not tell anybody that it was opened.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows::core::HSTRING;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::Graphics::Gdi::{StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, SRCCOPY};

use super::gfx::R;

const MOST_BYTES: u64 = 60 << 20;

/// Decoded pictures by file and width. `None` = it can't be shown.
#[derive(Default)]
pub struct Pics {
    all: HashMap<(Rc<PathBuf>, i32), (Option<Pic>, bool)>,
}

struct Pic {
    w: i32,
    h: i32,
    px: Vec<u8>,
}

/// The file `src` means in a note that lies in `dir`. `None` for the internet, other PCs, and what is no picture.
pub fn local(src: &str, dir: Option<&Path>) -> Option<PathBuf> {
    let s = src.trim().trim_matches(['<', '>']);
    let s = s.split_once(" \"").map_or(s, |(p, _)| p).trim();
    let s = s.strip_prefix("file:///").unwrap_or(s).replace("%20", " ").replace('/', "\\");
    // `\\server\share` would sign in at another PC just by being looked at.
    if s.is_empty() || s.starts_with("\\\\") || s.contains("::") || s.split_once(':').is_some_and(|(d, r)| d.len() != 1 || !r.starts_with('\\')) {
        return None;
    }
    let p = PathBuf::from(&s);
    let p = if p.is_absolute() { p } else { dir?.join(p) };
    let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "ico" | "jfif" | "avif" | "heic").then_some(p)
}

fn frame(p: &Path) -> Option<(IWICImagingFactory, IWICBitmapFrameDecode)> {
    if std::fs::metadata(p).ok().filter(|m| m.is_file())?.len() > MOST_BYTES {
        return None;
    }
    // SAFETY: COM on the window's thread; asking for it again is harmless. The decoder keeps the file open only as long
    // as it lives.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        Some((f, d.GetFrame(0).ok()?))
    }
}

/// Width and height in pixels, without decoding.
pub fn size(p: &Path) -> Option<(i32, i32)> {
    let (_, d) = frame(p)?;
    let (mut w, mut h) = (0u32, 0u32);
    // SAFETY: local values.
    unsafe { d.GetSize(&mut w, &mut h) }.ok()?;
    ((1..=30_000).contains(&w) && (1..=30_000).contains(&h)).then_some((w as i32, h as i32))
}

/// Scaled to `w` x `h`, on the color `back` (0xRRGGBB).
fn decode(p: &Path, w: i32, h: i32, back: u32) -> Option<Pic> {
    let (f, d) = frame(p)?;
    let mut px = vec![0u8; (w * h * 4) as usize];
    // SAFETY: the buffer is as large as said.
    unsafe {
        let s = f.CreateBitmapScaler().ok()?;
        s.Initialize(&d, w as u32, h as u32, WICBitmapInterpolationModeFant).ok()?;
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(&s, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        c.CopyPixels(std::ptr::null(), (w * 4) as u32, &mut px).ok()?;
    }
    let b = [back & 0xFF, back >> 8 & 0xFF, back >> 16 & 0xFF];
    for q in px.chunks_exact_mut(4) {
        let left = 255 - u32::from(q[3]);
        for i in 0..3 {
            q[i] = (u32::from(q[i]) + (b[i] * left + 127) / 255).min(255) as u8;
        }
        q[3] = 255;
    }
    Some(Pic { w, h, px })
}

impl Pics {
    pub fn draw(&mut self, dc: HDC, p: &Rc<PathBuf>, r: R, back: u32) {
        let e = self.all.entry((p.clone(), r.w())).or_insert_with(|| (decode(p, r.w().max(1), r.h().max(1), back), true));
        e.1 = true;
        if let Some(pic) = &e.0 {
            let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: pic.w,
                biHeight: -pic.h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            // SAFETY: the picture is as large as the header says.
            unsafe { StretchDIBits(dc, r.l, r.t, r.w(), r.h(), 0, 0, pic.w, pic.h, Some(pic.px.as_ptr().cast()), &bi, DIB_RGB_COLORS, SRCCOPY) };
        }
    }

    /// After painting: give back what was not on the screen.
    pub fn done(&mut self) {
        self.all.retain(|_, v| std::mem::take(&mut v.1));
    }

    pub fn clear(&mut self) {
        self.all.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_of_this_pc() {
        let dir = Path::new(r"C:\Notes");
        let l = |s: &str| local(s, Some(dir)).map(|p| p.display().to_string());
        assert_eq!(l("pic.png").as_deref(), Some(r"C:\Notes\pic.png"));
        assert_eq!(l("img/my%20cat.JPG").as_deref(), Some(r"C:\Notes\img\my cat.JPG"));
        assert_eq!(l("<a b.png>").as_deref(), Some(r"C:\Notes\a b.png"));
        assert_eq!(l("a.png \"title\"").as_deref(), Some(r"C:\Notes\a.png"));
        assert_eq!(l("file:///D:/x/y.webp").as_deref(), Some(r"D:\x\y.webp"));
        for no in ["https://example.com/a.png", "http://x/a.png", r"\\server\share\a.png", "//server/a.png", "a.exe", "", "data:image/png;base64,AAAA", "a.png::$DATA"] {
            assert_eq!(l(no), None, "{no}");
        }
        assert_eq!(local("pic.png", None), None, "a note that was never saved has no folder");
    }
}
