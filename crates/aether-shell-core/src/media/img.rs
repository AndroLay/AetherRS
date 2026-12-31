//! Shared zero-bloat WIC image decode/encode, clipboard bitmap, screen capture, and GDI printing helpers
//! for AetherRS Daily Tools (`src/tools`).

use std::path::Path;
use std::ptr::copy_nonoverlapping;

use windows::Win32::Foundation::{GENERIC_WRITE, HWND};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGRA, IWICBitmapFrameDecode, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IStream, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    STREAM_SEEK_SET,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_DIB;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::wide::{pcw, to_wide_z};

/// A decoded BGRA image (`0xAARRGGBB` little-endian `u32` pixels).
#[derive(Clone)]
pub struct BgraImage {
    pub px: Vec<u32>,
    pub w: u32,
    pub h: u32,
}

fn wic_factory() -> Result<IWICImagingFactory, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WIC unavailable: {e}"))
    }
}

unsafe fn frame_to_bgra(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Result<BgraImage, String> {
    let mut w = 0u32;
    let mut h = 0u32;
    frame.GetSize(&mut w, &mut h).map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || w > 16_000 || h > 16_000 {
        return Err("Image dimensions out of supported range".into());
    }
    let conv = f.CreateFormatConverter().map_err(|e| e.to_string())?;
    conv.Initialize(
        frame,
        &GUID_WICPixelFormat32bppBGRA,
        WICBitmapDitherTypeNone,
        None,
        0.0,
        WICBitmapPaletteTypeCustom,
    )
    .map_err(|e| e.to_string())?;
    let stride = w * 4;
    let mut buf = vec![0u8; (stride as usize) * (h as usize)];
    conv.CopyPixels(std::ptr::null(), stride, &mut buf).map_err(|e| e.to_string())?;
    let px: Vec<u32> = buf
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    Ok(BgraImage { px, w, h })
}

/// Decode any Windows-supported image file (PNG, JPG, BMP, TIFF, GIF, WebP) to BGRA.
pub fn decode_file_bgra(path: &Path) -> Result<BgraImage, String> {
    let f = wic_factory()?;
    let dec = crate::media::picfile::decoder(&f, path).map_err(|e| format!("Could not open image: {e}"))?;
    unsafe {
        // An icon file holds the same picture in several sizes, often the smallest first.
        let mut best = (0, 0);
        if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("ico")) {
            for i in 0..dec.GetFrameCount().unwrap_or(1).min(64) {
                let (mut w, mut h) = (0, 0);
                if dec.GetFrame(i).and_then(|x| x.GetSize(&mut w, &mut h)).is_ok() && w > best.0 {
                    best = (w, i);
                }
            }
        }
        let frame = dec.GetFrame(best.1).map_err(|e| e.to_string())?;
        frame_to_bgra(&f, &frame)
    }
}

/// Decode an in-memory PNG/JPEG/BMP byte buffer to BGRA.
pub fn decode_bytes_bgra(bytes: &[u8]) -> Result<BgraImage, String> {
    if bytes.is_empty() {
        return Err("Empty image buffer".into());
    }
    let f = wic_factory()?;
    unsafe {
        let Some(stream) = SHCreateMemStream(Some(bytes)) else {
            return Err("Failed to allocate memory stream".into());
        };
        let dec = f
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("Image decode failed: {e}"))?;
        let frame = dec.GetFrame(0).map_err(|e| e.to_string())?;
        frame_to_bgra(&f, &frame)
    }
}

/// Save a BGRA image to disk as PNG via WIC.
pub fn encode_png_file(path: &Path, img: &BgraImage) -> Result<(), String> {
    if img.w == 0 || img.h == 0 || img.px.len() < (img.w * img.h) as usize {
        return Err("Empty image".into());
    }
    let f = wic_factory()?;
    let pw = to_wide_z(&path.to_string_lossy());
    // SAFETY: WIC objects of this thread; the pixels live for the call.
    unsafe {
        let stream = f.CreateStream().map_err(|e| e.to_string())?;
        stream
            .InitializeFromFilename(pcw(&pw), GENERIC_WRITE.0)
            .map_err(|e| format!("Could not create output file: {e}"))?;
        let enc = f
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(|e| e.to_string())?;
        enc.Initialize(&stream, windows::Win32::Graphics::Imaging::WICBitmapEncoderNoCache)
            .map_err(|e| e.to_string())?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| e.to_string())?;
        let frame = frame.ok_or_else(|| "Failed to create PNG frame".to_string())?;
        frame.Initialize(None).map_err(|e| e.to_string())?;
        frame.SetSize(img.w, img.h).map_err(|e| e.to_string())?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt).map_err(|e| e.to_string())?;
        let bytes = std::slice::from_raw_parts(img.px.as_ptr() as *const u8, (img.w * img.h * 4) as usize);
        frame.WritePixels(img.h, img.w * 4, bytes).map_err(|e| e.to_string())?;
        frame.Commit().map_err(|e| e.to_string())?;
        enc.Commit().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Encode a BGRA image to in-memory JPEG bytes (used for compact standards-compliant PDF embedding).
pub fn encode_jpeg_bytes(img: &BgraImage) -> Result<Vec<u8>, String> {
    if img.w == 0 || img.h == 0 || img.px.len() < (img.w * img.h) as usize {
        return Err("Empty image".into());
    }
    let f = wic_factory()?;
    unsafe {
        let Some(stream): Option<IStream> = SHCreateMemStream(None) else {
            return Err("Failed to create memory stream".into());
        };
        let enc = f
            .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
            .map_err(|e| e.to_string())?;
        enc.Initialize(&stream, windows::Win32::Graphics::Imaging::WICBitmapEncoderNoCache)
            .map_err(|e| e.to_string())?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| e.to_string())?;
        let frame = frame.ok_or_else(|| "Failed to create JPEG frame".to_string())?;
        frame.Initialize(None).map_err(|e| e.to_string())?;
        frame.SetSize(img.w, img.h).map_err(|e| e.to_string())?;
        // JPEG has three bytes for a pixel; four would come out as stripes.
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut fmt).map_err(|e| e.to_string())?;
        if fmt != GUID_WICPixelFormat24bppBGR {
            return Err("Windows cannot write this picture".into());
        }
        // See-through places become white, like paper.
        let mut flat = Vec::with_capacity((img.w * img.h * 3) as usize);
        for &p in &img.px[..(img.w * img.h) as usize] {
            let b = (p & 0xFF) as u32;
            let g = ((p >> 8) & 0xFF) as u32;
            let r = ((p >> 16) & 0xFF) as u32;
            let a = ((p >> 24) & 0xFF) as u32;
            let inv = 255 - a;
            flat.push(((b * a + 255 * inv) / 255) as u8);
            flat.push(((g * a + 255 * inv) / 255) as u8);
            flat.push(((r * a + 255 * inv) / 255) as u8);
        }
        frame.WritePixels(img.h, img.w * 3, &flat).map_err(|e| e.to_string())?;
        frame.Commit().map_err(|e| e.to_string())?;
        enc.Commit().map_err(|e| e.to_string())?;

        all_of(&stream)
    }
}

/// Everything that was written into a stream in memory.
fn all_of(stream: &IStream) -> Result<Vec<u8>, String> {
    // SAFETY: a stream of this thread; `out` is as long as the reader is told.
    unsafe {
        let mut stat = std::mem::zeroed();
        stream.Stat(&mut stat, windows::Win32::System::Com::STATFLAG_NONAME).map_err(|e| e.to_string())?;
        let len = stat.cbSize as usize;
        let _ = stream.Seek(0, STREAM_SEEK_SET, None);
        let mut out = vec![0u8; len];
        let mut read = 0u32;
        let _ = stream.Read(out.as_mut_ptr().cast(), len as u32, Some(&mut read));
        out.truncate(read as usize);
        Ok(out)
    }
}

/// A PNG in memory, row by row, so that a large picture isn't copied for it. `deep`: 3 bytes for a pixel (blue, green,
/// red) or 4 (and how much covers). `row` fills one row, from the top down.
pub fn encode_png_rows(w: u32, h: u32, deep: usize, row: impl Fn(u32, &mut [u8])) -> Result<Vec<u8>, String> {
    let f = wic_factory()?;
    // SAFETY: WIC objects of this thread; `line` holds one row, as WritePixels is told.
    unsafe {
        let stream = SHCreateMemStream(None).ok_or("No memory for the picture")?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).map_err(|e| e.to_string())?;
        enc.Initialize(&stream, windows::Win32::Graphics::Imaging::WICBitmapEncoderNoCache).map_err(|e| e.to_string())?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut()).map_err(|e| e.to_string())?;
        let frame = frame.ok_or("Failed to create PNG frame")?;
        frame.Initialize(None).map_err(|e| e.to_string())?;
        frame.SetSize(w, h).map_err(|e| e.to_string())?;
        let want = if deep == 4 { GUID_WICPixelFormat32bppBGRA } else { GUID_WICPixelFormat24bppBGR };
        let mut fmt = want;
        frame.SetPixelFormat(&mut fmt).map_err(|e| e.to_string())?;
        if fmt != want {
            return Err("Windows cannot write this picture".into());
        }
        let mut line = vec![0u8; w as usize * deep];
        for y in 0..h {
            row(y, &mut line);
            frame.WritePixels(1, line.len() as u32, &line).map_err(|e| e.to_string())?;
        }
        frame.Commit().map_err(|e| e.to_string())?;
        enc.Commit().map_err(|e| e.to_string())?;
        all_of(&stream)
    }
}

/// Copy a BGRA image to the Windows clipboard as `CF_DIB`.
pub fn copy_bgra_to_clipboard(owner: HWND, img: &BgraImage) -> bool {
    if img.w == 0 || img.h == 0 || img.px.len() < (img.w * img.h) as usize {
        return false;
    }
    let hdr_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let pix_bytes = (img.w as usize) * (img.h as usize) * 4;
    let total = hdr_size + pix_bytes;
    // SAFETY: the block has `total` bytes, which is what is written; Windows owns it once SetClipboardData has
    // worked.
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, total) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        let bih = BITMAPINFOHEADER {
            biSize: hdr_size as u32,
            biWidth: img.w as i32,
            biHeight: -(img.h as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: pix_bytes as u32,
            ..Default::default()
        };
        copy_nonoverlapping(&bih as *const _ as *const u8, ptr, hdr_size);
        copy_nonoverlapping(img.px.as_ptr() as *const u8, ptr.add(hdr_size), pix_bytes);
        let _ = GlobalUnlock(hmem);
        let ok = SetClipboardData(CF_DIB.0 as u32, Some(windows::Win32::Foundation::HANDLE(hmem.0))).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

/// Read an image from the Windows clipboard (`CF_DIB`) into BGRA pixels.
pub fn paste_bgra_from_clipboard(owner: HWND) -> Option<BgraImage> {
    // SAFETY: another program made the block: every size in it is compared with the block's own before reading.
    unsafe {
        OpenClipboard(Some(owner)).ok()?;
        let h = GetClipboardData(CF_DIB.0 as u32).ok();
        let Some(handle) = h else {
            let _ = CloseClipboard();
            return None;
        };
        let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(handle.0)) as *const u8;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return None;
        }
        // What another program put there is only read as far as it reaches.
        let there = GlobalSize(windows::Win32::Foundation::HGLOBAL(handle.0));
        if there < std::mem::size_of::<BITMAPINFOHEADER>() {
            let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(handle.0));
            let _ = CloseClipboard();
            return None;
        }
        let bih = &*(ptr as *const BITMAPINFOHEADER);
        let w = bih.biWidth.unsigned_abs();
        let h_abs = bih.biHeight.unsigned_abs();
        let top_down = bih.biHeight < 0;
        let bpp = bih.biBitCount;
        let mut out = None;
        if w > 0 && h_abs > 0 && w <= 8192 && h_abs <= 8192 && (bpp == 24 || bpp == 32) {
            let mask_off = if bih.biCompression == 3 && bih.biSize == 40 { 12usize } else { 0 };
            let row_stride = (((w as usize) * (bpp as usize) + 31) / 32) * 4;
            if (bih.biSize as usize).saturating_add(mask_off + row_stride * h_abs as usize) > there {
                let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(handle.0));
                let _ = CloseClipboard();
                return None;
            }
            let src = ptr.add(bih.biSize as usize + mask_off);
            let mut px = vec![0xFF00_0000u32; (w as usize) * (h_abs as usize)];
            for y in 0..h_abs as usize {
                let sy = if top_down { y } else { (h_abs as usize - 1) - y };
                let row = src.add(sy * row_stride);
                for x in 0..w as usize {
                    let b = *row.add(x * (bpp as usize / 8)) as u32;
                    let g = *row.add(x * (bpp as usize / 8) + 1) as u32;
                    let r = *row.add(x * (bpp as usize / 8) + 2) as u32;
                    px[y * (w as usize) + x] = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                }
            }
            out = Some(BgraImage { px, w, h: h_abs });
        }
        let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(handle.0));
        let _ = CloseClipboard();
        out
    }
}

/// Capture all screens into a BGRA image (for instant QR screen scanning).
pub fn capture_screen_bgra() -> Option<BgraImage> {
    unsafe {
        let (left, top) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if w <= 0 || h <= 0 {
            return None;
        }
        let sdc = GetDC(None);
        if sdc.is_invalid() {
            return None;
        }
        let mdc = CreateCompatibleDC(Some(sdc));
        let bmp = CreateCompatibleBitmap(sdc, w, h);
        let old = SelectObject(mdc, bmp.into());
        let ok = BitBlt(mdc, 0, 0, w, h, Some(sdc), left, top, SRCCOPY).is_ok();
        let mut px = vec![0u32; (w as usize) * (h as usize)];
        if ok {
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB.0;
            GetDIBits(mdc, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
        }
        SelectObject(mdc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        ok.then_some(BgraImage { px, w: w as u32, h: h as u32 })
    }
}

/// A page that was scanned or opened as a picture. Kept packed, with a small copy to look at: twenty pages would need
/// hundreds of megabytes otherwise.
pub struct Sheet {
    pub jpeg: Vec<u8>,
    pub w: u32,
    pub h: u32,
    pub view: BgraImage,
}

impl Sheet {
    pub fn new(im: &BgraImage) -> Result<Sheet, String> {
        Ok(Sheet { jpeg: encode_jpeg_bytes(im)?, w: im.w, h: im.h, view: smaller(im, 1000) })
    }

    pub fn full(&self) -> Result<BgraImage, String> {
        decode_bytes_bgra(&self.jpeg)
    }
}

/// At most `most` pixels wide and high; every new pixel is the mean of those it stands for.
fn smaller(im: &BgraImage, most: u32) -> BgraImage {
    let k = im.w.max(im.h).div_ceil(most).max(1);
    if k == 1 {
        return im.clone();
    }
    let (w, h) = ((im.w / k).max(1), (im.h / k).max(1));
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for yy in y * k..((y + 1) * k).min(im.h) {
                for xx in x * k..((x + 1) * k).min(im.w) {
                    let p = im.px[(yy * im.w + xx) as usize];
                    b += p & 0xFF;
                    g += (p >> 8) & 0xFF;
                    r += (p >> 16) & 0xFF;
                    n += 1;
                }
            }
            let n = n.max(1);
            px.push(0xFF00_0000 | (r / n) << 16 | (g / n) << 8 | b / n);
        }
    }
    BgraImage { px, w, h }
}

fn turned(im: &BgraImage) -> BgraImage {
    let (w, h) = (im.w as usize, im.h as usize);
    let mut px = Vec::with_capacity(w * h);
    for x in 0..w {
        px.extend((0..h).rev().map(|y| im.px[y * w + x]));
    }
    BgraImage { px, w: im.h, h: im.w }
}

/// A printer and the pages the user chose in the dialog of Windows. Can go to another thread.
pub struct PrintJob {
    dc: isize,
    /// First and last page, counted from 1.
    pages: Option<(u32, u32)>,
}

impl Drop for PrintJob {
    fn drop(&mut self) {
        // SAFETY: the DC came from PrintDlgW and belongs to this job alone.
        let _ = unsafe { windows::Win32::Graphics::Gdi::DeleteDC(windows::Win32::Graphics::Gdi::HDC(self.dc as *mut _)) };
    }
}

/// Ask for a printer. None = the user changed their mind.
pub fn ask_printer(owner: HWND, pages: u32) -> Option<PrintJob> {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::UI::Controls::Dialogs::{
        PrintDlgW, PD_NOSELECTION, PD_PAGENUMS, PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW,
    };
    // SAFETY: a plain structure; its two handles are given back.
    unsafe {
        let mut d: PRINTDLGW = std::mem::zeroed();
        d.lStructSize = std::mem::size_of::<PRINTDLGW>() as u32;
        d.hwndOwner = owner;
        d.Flags = PD_RETURNDC | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE;
        d.nCopies = 1;
        let last = pages.min(u32::from(u16::MAX)) as u16;
        (d.nMinPage, d.nMaxPage, d.nFromPage, d.nToPage) = (1, last, 1, last);
        let ok = PrintDlgW(&mut d).as_bool() && !d.hDC.is_invalid();
        if !d.hDevMode.is_invalid() {
            let _ = GlobalFree(Some(d.hDevMode));
        }
        if !d.hDevNames.is_invalid() {
            let _ = GlobalFree(Some(d.hDevNames));
        }
        let some = (d.Flags.0 & PD_PAGENUMS.0) != 0;
        ok.then(|| PrintJob { dc: d.hDC.0 as isize, pages: some.then_some((u32::from(d.nFromPage), u32::from(d.nToPage))) })
    }
}

/// Print pages as large as the paper allows, turned when they lie the other way. `page(number from 0, width in pixels)`.
pub fn print_pages(job: PrintJob, title: &str, count: u32, page: impl Fn(u32, u32) -> Result<BgraImage, String>) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        GetDeviceCaps, SetStretchBltMode, StretchDIBits as Stretch, BITMAPINFO as Info, BITMAPINFOHEADER as Head, BI_RGB as RGB,
        DIB_RGB_COLORS as COLORS, HALFTONE, HDC, HORZRES, SRCCOPY as COPY, VERTRES,
    };
    use windows::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
    let dc = HDC(job.dc as *mut _);
    let (from, to) = job.pages.unwrap_or((1, count));
    let name = to_wide_z(title);
    // SAFETY: the DC of a printer that lives as long as `job`; every picture holds w*h pixels.
    unsafe {
        let (pw, ph) = (GetDeviceCaps(Some(dc), HORZRES).max(1), GetDeviceCaps(Some(dc), VERTRES).max(1));
        SetStretchBltMode(dc, HALFTONE);
        let di = DOCINFOW {
            cbSize: std::mem::size_of::<DOCINFOW>() as i32,
            lpszDocName: PCWSTR(name.as_ptr()),
            lpszOutput: PCWSTR::null(),
            lpszDatatype: PCWSTR::null(),
            fwType: 0,
        };
        if StartDocW(dc, &di) <= 0 {
            return Err("Windows could not start printing".into());
        }
        for i in from.max(1)..=to.min(count) {
            let im = page(i - 1, pw.max(ph) as u32).map(|im| if (im.w > im.h) != (pw > ph) { turned(&im) } else { im });
            let im = match im {
                Ok(im) => im,
                Err(e) => {
                    AbortDoc(dc);
                    return Err(e);
                }
            };
            let k = (pw as f64 / im.w.max(1) as f64).min(ph as f64 / im.h.max(1) as f64);
            let (w, h) = (((im.w as f64 * k) as i32).clamp(1, pw), ((im.h as f64 * k) as i32).clamp(1, ph));
            let bi = Info {
                bmiHeader: Head { biSize: std::mem::size_of::<Head>() as u32, biWidth: im.w as i32, biHeight: -(im.h as i32), biPlanes: 1, biBitCount: 32, biCompression: RGB.0, ..std::mem::zeroed() },
                bmiColors: [std::mem::zeroed()],
            };
            let ok = StartPage(dc) > 0 && Stretch(dc, (pw - w) / 2, (ph - h) / 2, w, h, 0, 0, im.w as i32, im.h as i32, Some(im.px.as_ptr().cast()), &bi, COLORS, COPY) != 0 && EndPage(dc) > 0;
            if !ok {
                AbortDoc(dc);
                return Err("The printer stopped. Look at its queue in Windows".into());
            }
        }
        if EndDoc(dc) <= 0 {
            return Err("The printer stopped. Look at its queue in Windows".into());
        }
    }
    Ok(())
}

/// File Open dialog with custom filter label & spec (e.g. `("PDF Documents", "*.pdf")`).
pub fn open_file_dialog(owner: HWND, filter_name: &str, filter_spec: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST,
        FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH,
    };
    let nw = to_wide_z(filter_name);
    let sw = to_wide_z(filter_spec);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST).ok()?;
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: pcw(&nw), pszSpec: pcw(&sw) }]).ok()?;
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(Into::into)
    }
}

/// Multi-file Open dialog (e.g. selecting multiple PDFs to merge).
pub fn open_multi_files_dialog(owner: HWND, filter_name: &str, filter_spec: &str) -> Vec<std::path::PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT,
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH,
    };
    let nw = to_wide_z(filter_name);
    let sw = to_wide_z(filter_spec);
    let mut out = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(d): windows::core::Result<IFileOpenDialog> =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
        else {
            return out;
        };
        if let Ok(opts) = d.GetOptions() {
            let _ = d.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_ALLOWMULTISELECT);
        }
        let _ = d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: pcw(&nw), pszSpec: pcw(&sw) }]);
        if d.Show(Some(owner)).is_err() {
            return out;
        }
        if let Ok(arr) = d.GetResults() {
            let count = arr.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(item) = arr.GetItemAt(i) {
                    if let Ok(p) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                        if let Ok(s) = p.to_string() {
                            out.push(s.into());
                        }
                        CoTaskMemFree(Some(p.0.cast()));
                    }
                }
            }
        }
    }
    out
}

/// Save file dialog with suggested filename and default extension filter.
pub fn save_file_dialog(owner: HWND, default_name: &str, filter_name: &str, filter_spec: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        Common::COMDLG_FILTERSPEC, FileSaveDialog, IFileSaveDialog, FOS_FORCEFILESYSTEM,
        FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH,
    };
    let def_w = to_wide_z(default_name);
    let nw = to_wide_z(filter_name);
    let sw = to_wide_z(filter_spec);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT).ok()?;
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: pcw(&nw), pszSpec: pcw(&sw) }]).ok()?;
        d.SetFileName(pcw(&def_w)).ok()?;
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(Into::into)
    }
}
