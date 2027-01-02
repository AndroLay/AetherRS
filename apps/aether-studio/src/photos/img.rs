//! Photos image loading: WIC decoding on a worker thread, EXIF orientation, and the folder list.
//!
//! The UI thread asks for a list of paths (current picture first, then neighbors to prefetch). The worker
//! decodes them one by one into premultiplied BGRA and posts each result back as `WM_DECODED`.

pub use aether_shell_core::media::media_meta::logical_cmp;
use aether_shell_core::media::media_meta::hidden;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

use windows::core::{w, Interface, HSTRING};
use windows::Win32::Foundation::{
    E_OUTOFMEMORY, HWND, WINCODEC_ERR_BADIMAGE, WINCODEC_ERR_COMPONENTNOTFOUND,
    WINCODEC_ERR_UNKNOWNIMAGEFORMAT,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToUInt32WithDefault, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
    SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Posted to the viewer window with `LPARAM` = `Box<Decoded>` raw pointer.
pub const WM_DECODED: u32 = WM_APP + 1;
/// Posted to the viewer window when background Gallery folder scan finishes (`LPARAM` = `Box<Vec<GalleryItem>>`).
pub const WM_GALLERY_SCANNED: u32 = WM_APP + 2;

#[derive(Clone, Debug)]
pub struct GalleryItem {
    pub path: String,
    pub folder_name: String,
    pub folder_path: String,
    pub modified_secs: u64,
    pub size_bytes: u64,
    pub month_key: u32,
    pub month_label: String,
    pub is_screenshot: bool,
    pub is_camera: bool,
}

/// Largest side decoded for viewport display; matches full-HD/WUXGA displays cleanly while keeping RAM ultra-low.
pub static MAX_SIDE: AtomicU32 = AtomicU32::new(1920);
/// DPI-aware target thumbnail dimension in physical pixels (Part G2: sharp Fant downscaling, never upscaled 220px).
pub static THUMB_SIDE: AtomicU32 = AtomicU32::new(320);
/// Cap decoded pixel buffer (~9.2 MB BGRA max) so opening 4K images stays fast and memory-efficient.
const MAX_PIXELS: u64 = 2_350_000;

/// Used when WIC cannot list its decoders.
const FALLBACK_EXTS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "bmp", "dib", "rle", "gif", "tif", "tiff", "ico", "jxr", "wdp", "hdp", "webp",
    "heic", "heif", "avif", "dds", "dng", "psd", "tga", "hdr", "icns", "svg", "cr2", "cr3", "nef", "arw", "raf", "orf",
    "rw2", "jp2",
];

pub struct Decoded {
    pub path: String,
    /// Size of `px` (may be smaller than the source for huge pictures).
    pub w: u32,
    pub h: u32,
    /// Size of the source picture.
    pub src_w: u32,
    pub src_h: u32,
    /// EXIF orientation, 1..=8.
    pub orient: u32,
    pub frames: u32,
    /// Premultiplied BGRA, stride `w * 4`.
    pub px: Vec<u8>,
    /// Multi-frame animation frames (premultiplied BGRA + delay in ms) for animated GIF/WebP.
    pub anim: Vec<(Vec<u8>, u32)>,
    /// Multi-resolution icon layers `(label, w, h, pbgra)` for ICO/ICNS.
    pub layers: Vec<(String, u32, u32, Vec<u8>)>,
    /// Compact filmstrip thumbnail (premultiplied BGRA, stride `tw * 4`).
    pub thumb: Vec<u8>,
    pub tw: u32,
    pub th: u32,
    pub err: Option<String>,
}

impl Decoded {
    /// Bytes held by the pixel buffer (for the cache budget).
    pub fn bytes(&self) -> usize {
        self.px.len()
            + self.anim.iter().map(|(b, _)| b.len()).sum::<usize>()
            + self.layers.iter().map(|(_, _, _, b)| b.len()).sum::<usize>()
            + self.thumb.len()
    }
}

struct Req {
    hwnd: isize,
    path: String,
    thumb_only: bool,
}

struct Queue {
    list: Mutex<VecDeque<Req>>,
    cv: Condvar,
}

static QUEUE: OnceLock<Queue> = OnceLock::new();

fn queue() -> &'static Queue {
    let mut fresh = false;
    let q = QUEUE.get_or_init(|| {
        fresh = true;
        Queue { list: Mutex::new(VecDeque::new()), cv: Condvar::new() }
    });
    if fresh {
        // Bounded parallel WIC worker pool (2..=4 threads) for fast Gallery thumbnail loading (Part G2).
        let workers = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 4));
        for _ in 0..workers {
            std::thread::spawn(worker);
        }
    }
    q
}

/// Replace the pending work with `(path, thumb_only)` pairs (viewer navigation).
pub fn request(hwnd: HWND, paths: Vec<(String, bool)>) {
    let q = queue();
    if let Ok(mut l) = q.list.lock() {
        l.clear();
        l.extend(paths.into_iter().map(|(path, thumb_only)| Req { hwnd: hwnd.0 as isize, path, thumb_only }));
        q.cv.notify_all();
    }
}

/// Queue gallery thumbnail requests WITHOUT wiping previously queued slow/4K paths.
/// Visible viewport paths are prioritized at the front and deduplicated cleanly.
pub fn enqueue_thumbs(hwnd: HWND, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    let q = queue();
    if let Ok(mut l) = q.list.lock() {
        for path in paths.into_iter().rev() {
            if !l.iter().any(|r| r.thumb_only && r.path.eq_ignore_ascii_case(&path)) {
                l.push_front(Req { hwnd: hwnd.0 as isize, path, thumb_only: true });
            }
        }
        while l.len() > 96 {
            l.pop_back();
        }
        q.cv.notify_all();
    }
}

/// Fast Windows Shell thumbnail cache lookup (`IShellItemImageFactory`).
/// Instantly loads 4K PNGs and OneDrive ReparsePoint screenshots without decoding multi-megabyte sources.
pub fn shell_thumbnail(path: &str, target: u32) -> Option<(Vec<u8>, u32, u32)> {
    let sz = windows::Win32::Foundation::SIZE { cx: target as i32, cy: target as i32 };
    let hpath = HSTRING::from(path);
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&hpath, None).ok()?;
        let hbmp: HBITMAP = factory
            .GetImage(sz, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK)
            .or_else(|_| factory.GetImage(sz, SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK))
            .ok()?;
        let out = hbitmap_to_pbgra(hbmp);
        let _ = DeleteObject(hbmp.into());
        out
    }
}

/// Extract top-down premultiplied 32-bit BGRA pixels from a GDI `HBITMAP`.
pub unsafe fn hbitmap_to_pbgra(hbmp: HBITMAP) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(hbmp.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
            return None;
        }
        let w = bm.bmWidth.max(0) as u32;
        let h = bm.bmHeight.unsigned_abs();
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return None;
        }
        let lines = GetDIBits(hdc, hbmp, 0, h, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteDC(hdc);
        if lines == 0 {
            return None;
        }
        // Check if GDI returned 0-alpha opaque pixels (common for JPEG/BMP shell thumbnails).
        let any_alpha = buf.chunks_exact(4).any(|px| px[3] != 0);
        if !any_alpha {
            for px in buf.chunks_exact_mut(4) {
                px[3] = 255;
            }
        } else {
            for px in buf.chunks_exact_mut(4) {
                let a = px[3] as u32;
                if a < 255 {
                    px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
                    px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
                    px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
                }
            }
        }
        Some((buf, w, h))
    }
}

fn worker() {
    // SAFETY: STA COM is required by `IShellItemImageFactory` and also supports in-proc WIC.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // SAFETY: in-process WIC factory, used only on this thread.
    let wic: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok();
    let q = queue();
    loop {
        let req = {
            let Ok(mut l) = q.list.lock() else { return };
            while l.is_empty() {
                l = match q.cv.wait(l) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            match l.pop_front() {
                Some(r) => r,
                None => continue,
            }
        };
        let d = if req.thumb_only {
            let target = THUMB_SIDE.load(Ordering::Relaxed).clamp(220, 480);
            if let Some((thumb, tw, th)) = shell_thumbnail(&req.path, target) {
                let mut ok = failed(&req.path, String::new());
                ok.err = None;
                ok.thumb = thumb;
                ok.tw = tw;
                ok.th = th;
                ok
            } else {
                match &wic {
                    Some(f) => decode(f, &req.path, true),
                    None => failed(&req.path, "Windows Imaging Component is not available.".into()),
                }
            }
        } else {
            match &wic {
                Some(f) => decode(f, &req.path, false),
                None => failed(&req.path, "Windows Imaging Component is not available.".into()),
            }
        };
        let _ = DECODED.post_raw(req.hwnd, WM_DECODED, 0, d);
    }
}

fn failed(path: &str, err: String) -> Decoded {
    Decoded {
        path: path.to_string(),
        w: 0,
        h: 0,
        src_w: 0,
        src_h: 0,
        orient: 1,
        frames: 0,
        px: Vec::new(),
        anim: Vec::new(),
        layers: Vec::new(),
        thumb: Vec::new(),
        tw: 0,
        th: 0,
        err: Some(err),
    }
}

/// Synchronously decode a picture on demand (e.g. when entering Edit mode, running OCR/Copy,
/// or recovering from a lost D2D target) after viewer mode released CPU pixels to keep idle RAM low.
pub fn decode_sync(path: &str) -> Option<Decoded> {
    // SAFETY: in-process WIC factory on the calling STA thread (`OleInitialize` already ran in `win::run`).
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let d = decode(&wic, path, false);
    (d.err.is_none() && d.w > 0 && !d.px.is_empty()).then_some(d)
}

fn decode(f: &IWICImagingFactory, path: &str, thumb_only: bool) -> Decoded {
    let mut d = failed(path, String::new());
    d.err = None;
    let ext = ext_of(path);
    if super::formats::is_native_ext(&ext) {
        match super::formats::decode_native(f, path) {
            Ok(nat) => {
                d.src_w = nat.w;
                d.src_h = nat.h;
                d.orient = 1;
                d.frames = nat.layers.len().max(1) as u32;
                let target_side = THUMB_SIDE.load(Ordering::Relaxed).clamp(220, 480);
                let (tb, tw, th) = super::formats::make_thumb_pbgra(&nat.px, nat.w, nat.h, target_side);
                d.thumb = tb;
                d.tw = tw;
                d.th = th;
                if !thumb_only {
                    let side = MAX_SIDE.load(Ordering::Relaxed).clamp(1024, 2560) as f64;
                    let mut k = (side / nat.w.max(nat.h) as f64).min(1.0);
                    let pxc = nat.w as f64 * nat.h as f64 * k * k;
                    if pxc > MAX_PIXELS as f64 {
                        k *= (MAX_PIXELS as f64 / pxc).sqrt();
                    }
                    if k < 0.999 {
                        let dw = ((nat.w as f64 * k).round() as u32).max(1);
                        let dh = ((nat.h as f64 * k).round() as u32).max(1);
                        d.px = super::formats::downscale_pbgra(&nat.px, nat.w, nat.h, dw, dh);
                        d.w = dw;
                        d.h = dh;
                    } else {
                        d.px = nat.px;
                        d.w = nat.w;
                        d.h = nat.h;
                    }
                    d.layers = nat.layers;
                }
            }
            Err(e) => {
                d.err = Some(e);
            }
        }
        return d;
    }
    // SAFETY: WIC objects are created and used on this thread only.
    if let Err(e) = unsafe { decode_into(f, path, thumb_only, &mut d) } {
        // Camera RAW fallback: extract embedded full-size JPEG preview if Windows RAW codec isn't installed.
        if super::formats::is_raw_ext(&ext) {
            if let Ok(nat) = super::formats::decode_raw_preview(f, path) {
                d.src_w = nat.w;
                d.src_h = nat.h;
                d.orient = 1;
                d.frames = 1;
                let target_side = THUMB_SIDE.load(Ordering::Relaxed).clamp(220, 480);
                let (tb, tw, th) = super::formats::make_thumb_pbgra(&nat.px, nat.w, nat.h, target_side);
                d.thumb = tb;
                d.tw = tw;
                d.th = th;
                if !thumb_only {
                    let side = MAX_SIDE.load(Ordering::Relaxed).clamp(1024, 2560) as f64;
                    let k = (side / nat.w.max(nat.h) as f64).min(1.0);
                    if k < 0.999 {
                        let dw = ((nat.w as f64 * k).round() as u32).max(1);
                        let dh = ((nat.h as f64 * k).round() as u32).max(1);
                        d.px = super::formats::downscale_pbgra(&nat.px, nat.w, nat.h, dw, dh);
                        d.w = dw;
                        d.h = dh;
                    } else {
                        d.px = nat.px;
                        d.w = nat.w;
                        d.h = nat.h;
                    }
                }
                d.err = None;
                return d;
            }
        }
        d.px = Vec::new();
        d.err = Some(explain(&e, path));
    }
    d
}

unsafe fn decode_into(f: &IWICImagingFactory, path: &str, thumb_only: bool, d: &mut Decoded) -> windows::core::Result<()> {
    unsafe {
        let dec = aether_shell_core::media::picfile::decoder(&f, std::path::Path::new(path))?;
        d.frames = dec.GetFrameCount().unwrap_or(1);
        let frame = dec.GetFrame(0)?;
        let (mut sw, mut sh) = (0u32, 0u32);
        frame.GetSize(&mut sw, &mut sh)?;
        if sw == 0 || sh == 0 {
            return Err(windows::core::Error::new(WINCODEC_ERR_BADIMAGE, "empty picture"));
        }
        d.src_w = sw;
        d.src_h = sh;
        d.orient = if self_oriented(path) { 1 } else { orientation(&frame) };

        // Build DPI-aware crisp thumbnail with Fant downscaling + EXIF orientation applied (Part G2).
        let target_side = THUMB_SIDE.load(Ordering::Relaxed).clamp(220, 480) as f64;
        let tk = (target_side / sw.max(sh) as f64).min(1.0);
        let tw = ((sw as f64 * tk).round() as u32).max(1);
        let th = ((sh as f64 * tk).round() as u32).max(1);
        if let Ok(sc) = f.CreateBitmapScaler() {
            if sc.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).is_ok() {
                let mut src_thumb: IWICBitmapSource = sc.cast()?;
                let mut out_w = tw;
                let mut out_h = th;
                // Apply EXIF orientation into the Gallery thumbnail so portrait photos are always upright.
                let opt = match d.orient {
                    2 => Some(WICBitmapTransformFlipHorizontal),
                    3 => Some(WICBitmapTransformRotate180),
                    4 => Some(WICBitmapTransformFlipVertical),
                    5 => Some(WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0)),
                    6 => Some(WICBitmapTransformRotate90),
                    7 => Some(WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0)),
                    8 => Some(WICBitmapTransformRotate270),
                    _ => None,
                };
                if let Some(tr) = opt {
                    if let Ok(rot) = f.CreateBitmapFlipRotator() {
                        if rot.Initialize(&src_thumb, tr).is_ok() {
                            if let Ok(rsrc) = rot.cast::<IWICBitmapSource>() {
                                let (mut rw, mut rh) = (out_w, out_h);
                                if rsrc.GetSize(&mut rw, &mut rh).is_ok() && rw > 0 && rh > 0 {
                                    out_w = rw;
                                    out_h = rh;
                                    src_thumb = rsrc;
                                }
                            }
                        }
                    }
                }
                if let Ok(tcv) = f.CreateFormatConverter() {
                    if tcv
                        .Initialize(&src_thumb, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)
                        .is_ok()
                    {
                        let mut tbuf = vec![0u8; (out_w * out_h * 4) as usize];
                        if tcv.CopyPixels(std::ptr::null(), out_w * 4, &mut tbuf).is_ok() {
                            d.thumb = tbuf;
                            d.tw = out_w;
                            d.th = out_h;
                        }
                    }
                }
            }
        }
        if thumb_only {
            return Ok(());
        }

        let side = MAX_SIDE.load(Ordering::Relaxed).clamp(1024, 2560) as f64;
        let mut k = (side / sw.max(sh) as f64).min(1.0);
        let px = sw as f64 * sh as f64 * k * k;
        if px > MAX_PIXELS as f64 {
            k *= (MAX_PIXELS as f64 / px).sqrt();
        }
        let src: IWICBitmapSource = if k < 1.0 {
            let (w, h) = (((sw as f64 * k) as u32).max(1), ((sh as f64 * k) as u32).max(1));
            let sc = f.CreateBitmapScaler()?;
            sc.Initialize(&frame, w, h, WICBitmapInterpolationModeHighQualityCubic)?;
            sc.cast()?
        } else {
            frame.cast()?
        };
        let cv = f.CreateFormatConverter()?;
        cv.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0u32, 0u32);
        cv.GetSize(&mut w, &mut h)?;
        let size = w as usize * h as usize * 4;
        let mut buf = Vec::new();
        buf.try_reserve_exact(size).map_err(|_| windows::core::Error::from(E_OUTOFMEMORY))?;
        buf.resize(size, 0);
        cv.CopyPixels(std::ptr::null(), w * 4, &mut buf)?;
        d.w = w;
        d.h = h;
        d.px = buf;

        let ext = ext_of(path);
        // Multi-resolution ICO layers: extract every embedded resolution layer and show the largest crisp layer.
        if d.frames > 1 && ext == "ico" {
            let mut layers = Vec::new();
            for fi in 0..d.frames.min(16) {
                let Ok(fr) = dec.GetFrame(fi) else { continue };
                let (mut fw, mut fh) = (0u32, 0u32);
                if fr.GetSize(&mut fw, &mut fh).is_err() || fw == 0 || fh == 0 || fw > 2048 || fh > 2048 {
                    continue;
                }
                let Ok(cv_l) = f.CreateFormatConverter() else { continue };
                if cv_l
                    .Initialize(&fr, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)
                    .is_err()
                {
                    continue;
                }
                let mut lbuf = vec![0u8; (fw as usize) * (fh as usize) * 4];
                if cv_l.CopyPixels(std::ptr::null(), fw * 4, &mut lbuf).is_ok() {
                    layers.push((format!("{fw}×{fh}"), fw, fh, lbuf));
                }
            }
            layers.sort_by(|a, b| (b.1 * b.2).cmp(&(a.1 * a.2)));
            if let Some((_, lw, lh, lpx)) = layers.first() {
                d.w = *lw;
                d.h = *lh;
                d.src_w = *lw;
                d.src_h = *lh;
                d.px = lpx.clone();
            }
            d.layers = layers;
            return Ok(());
        }

        // Animated GIF (proper canvas compositing with Left/Top/Disposal) or multi-frame WebP (up to 120 frames / 64 MB).
        if d.frames > 1 && size <= 8 * 1024 * 1024 {
            let max_frames = d.frames.min(120);
            let mut anim = Vec::with_capacity(max_frames as usize);
            let mut total_bytes = 0usize;
            if ext == "gif" {
                let cw = sw.min(2048);
                let ch = sh.min(2048);
                let csize = (cw as usize) * (ch as usize) * 4;
                if csize <= 8 * 1024 * 1024 {
                    let mut canvas = vec![0u8; csize];
                    for fi in 0..max_frames {
                        if total_bytes + size > 64 * 1024 * 1024 {
                            break;
                        }
                        let Ok(fr) = dec.GetFrame(fi) else { break };
                        let (mut fw, mut fh) = (0u32, 0u32);
                        if fr.GetSize(&mut fw, &mut fh).is_err() || fw == 0 || fh == 0 {
                            break;
                        }
                        let (fl, ft, disposal, delay) = gif_frame_meta(&fr);
                        let saved_prev = if disposal == 3 { Some(canvas.clone()) } else { None };
                        let Ok(cv_f) = f.CreateFormatConverter() else { break };
                        if cv_f
                            .Initialize(&fr, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)
                            .is_err()
                        {
                            break;
                        }
                        let mut fbuf = vec![0u8; (fw as usize) * (fh as usize) * 4];
                        if cv_f.CopyPixels(std::ptr::null(), fw * 4, &mut fbuf).is_err() {
                            break;
                        }
                        // Porter-Duff SrcOver onto persistent canvas at (fl, ft).
                        for fy in 0..fh {
                            let dy = ft + fy;
                            if dy >= ch {
                                break;
                            }
                            for fx in 0..fw {
                                let dx = fl + fx;
                                if dx >= cw {
                                    break;
                                }
                                let si = ((fy * fw + fx) * 4) as usize;
                                let di = ((dy * cw + dx) * 4) as usize;
                                let sa = fbuf[si + 3] as u32;
                                if sa == 255 {
                                    canvas[di..di + 4].copy_from_slice(&fbuf[si..si + 4]);
                                } else if sa > 0 {
                                    let inv = 255 - sa;
                                    canvas[di] = (fbuf[si] as u32 + (canvas[di] as u32 * inv + 127) / 255).min(255) as u8;
                                    canvas[di + 1] = (fbuf[si + 1] as u32 + (canvas[di + 1] as u32 * inv + 127) / 255).min(255) as u8;
                                    canvas[di + 2] = (fbuf[si + 2] as u32 + (canvas[di + 2] as u32 * inv + 127) / 255).min(255) as u8;
                                    canvas[di + 3] = (sa + (canvas[di + 3] as u32 * inv + 127) / 255).min(255) as u8;
                                }
                            }
                        }
                        let snapped = if cw != w || ch != h {
                            super::formats::downscale_pbgra(&canvas, cw, ch, w, h)
                        } else {
                            canvas.clone()
                        };
                        total_bytes += snapped.len();
                        anim.push((snapped, delay));
                        if disposal == 2 {
                            for fy in 0..fh {
                                let dy = ft + fy;
                                if dy >= ch {
                                    break;
                                }
                                for fx in 0..fw {
                                    let dx = fl + fx;
                                    if dx >= cw {
                                        break;
                                    }
                                    let di = ((dy * cw + dx) * 4) as usize;
                                    canvas[di..di + 4].fill(0);
                                }
                            }
                        } else if let Some(prev) = saved_prev {
                            canvas = prev;
                        }
                    }
                }
            } else {
                for fi in 0..max_frames {
                    let Ok(fr) = dec.GetFrame(fi) else { break };
                    let delay = frame_delay_ms(&fr);
                    if fi == 0 {
                        total_bytes += d.px.len();
                        anim.push((d.px.clone(), delay));
                        continue;
                    }
                    if total_bytes + size > 64 * 1024 * 1024 {
                        break;
                    }
                    let src_f: IWICBitmapSource = if w != sw || h != sh {
                        let Ok(sc) = f.CreateBitmapScaler() else { break };
                        if sc.Initialize(&fr, w, h, WICBitmapInterpolationModeLinear).is_err() {
                            break;
                        }
                        let Ok(s) = sc.cast() else { break };
                        s
                    } else {
                        let Ok(s) = fr.cast() else { break };
                        s
                    };
                    let Ok(cv_f) = f.CreateFormatConverter() else { break };
                    if cv_f
                        .Initialize(
                            &src_f,
                            &GUID_WICPixelFormat32bppPBGRA,
                            WICBitmapDitherTypeNone,
                            None::<&IWICPalette>,
                            0.0,
                            WICBitmapPaletteTypeCustom,
                        )
                        .is_err()
                    {
                        break;
                    }
                    let mut fbuf = vec![0u8; size];
                    if cv_f.CopyPixels(std::ptr::null(), w * 4, &mut fbuf).is_ok() {
                        total_bytes += fbuf.len();
                        anim.push((fbuf, delay));
                    }
                }
            }
            if anim.len() > 1 {
                d.px = anim[0].0.clone();
                d.anim = anim;
            }
        }
        Ok(())
    }
}

unsafe fn gif_frame_meta(frame: &IWICBitmapFrameDecode) -> (u32, u32, u32, u32) {
    unsafe {
        let Ok(q) = frame.GetMetadataQueryReader() else { return (0, 0, 0, 100) };
        let read_u32 = |name: windows::core::PCWSTR, def: u32| -> u32 {
            let mut pv = PROPVARIANT::default();
            if q.GetMetadataByName(name, &mut pv).is_ok() {
                let v = PropVariantToUInt32WithDefault(&pv, def);
                let _ = PropVariantClear(&mut pv);
                v
            } else {
                def
            }
        };
        let left = read_u32(w!("/imgdesc/Left"), 0);
        let top = read_u32(w!("/imgdesc/Top"), 0);
        let disposal = read_u32(w!("/grctlext/Disposal"), 0);
        let delay = read_u32(w!("/grctlext/Delay"), 10).saturating_mul(10).clamp(20, 5000);
        (left, top, disposal, delay)
    }
}

unsafe fn frame_delay_ms(frame: &IWICBitmapFrameDecode) -> u32 {
    unsafe {
        let Ok(q) = frame.GetMetadataQueryReader() else { return 100 };
        let mut pv = PROPVARIANT::default();
        if q.GetMetadataByName(w!("/grctlext/Delay"), &mut pv).is_ok() {
            let cs = PropVariantToUInt32WithDefault(&pv, 10);
            let _ = PropVariantClear(&mut pv);
            return (cs.saturating_mul(10)).clamp(20, 5000);
        }
        100
    }
}

/// HEIF/AVIF decoders already apply the container's rotation; their EXIF tag must not be applied twice.
fn self_oriented(path: &str) -> bool {
    matches!(ext_of(path).as_str(), "heic" | "heif" | "hif" | "avif")
}

pub(super) unsafe fn orientation(frame: &IWICBitmapFrameDecode) -> u32 {
    unsafe {
        let Ok(q) = frame.GetMetadataQueryReader() else { return 1 };
        for name in [w!("System.Photo.Orientation"), w!("/app1/ifd/{ushort=274}"), w!("/ifd/{ushort=274}")] {
            let mut pv = PROPVARIANT::default();
            if q.GetMetadataByName(name, &mut pv).is_ok() {
                let v = PropVariantToUInt32WithDefault(&pv, 1);
                let _ = PropVariantClear(&mut pv);
                if (1..=8).contains(&v) {
                    return v;
                }
            }
        }
        1
    }
}

fn explain(e: &windows::core::Error, path: &str) -> String {
    const NOT_FOUND: [u32; 2] = [0x8007_0002, 0x8007_0003];
    /// Types Windows always decodes: when they fail, the file itself is the problem.
    const BUILT_IN: &[&str] = &["jpg", "jpeg", "jpe", "jfif", "png", "bmp", "dib", "gif", "tif", "tiff", "ico", "jxr", "wdp"];
    let code = e.code().0 as u32;
    if code == WINCODEC_ERR_COMPONENTNOTFOUND.0 as u32 || code == WINCODEC_ERR_UNKNOWNIMAGEFORMAT.0 as u32 || code == WINCODEC_ERR_BADIMAGE.0 as u32 {
        if BUILT_IN.contains(&ext_of(path).as_str()) {
            "The file is damaged or isn't really a picture.".into()
        } else {
            "This file type isn't supported. You may need an image extension from the Microsoft Store.".into()
        }
    } else if NOT_FOUND.contains(&code) {
        "The file can't be found. It may have been moved or deleted.".into()
    } else if code == 0x8007_0005 {
        "Access to this file was denied.".into()
    } else if code == E_OUTOFMEMORY.0 as u32 {
        "There isn't enough memory to open this picture.".into()
    } else {
        let m = e.message();
        if m.trim().is_empty() { format!("This file can't be opened (0x{code:08X}).") } else { m.trim().to_string() }
    }
}

pub fn ext_of(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// File extensions (lowercase, without dot) that the installed WIC decoders can open.
pub fn image_exts() -> &'static [String] {
    static EXTS: OnceLock<Vec<String>> = OnceLock::new();
    EXTS.get_or_init(|| {
        let mut v: Vec<String> = FALLBACK_EXTS.iter().map(|s| s.to_string()).collect();
        // SAFETY: a local WIC factory and enumerator; buffers are sized by the reported length.
        unsafe {
            if let Ok(f) = CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) {
                if let Ok(en) = f.CreateComponentEnumerator(WICDecoder.0 as u32, WICComponentEnumerateDefault.0 as u32) {
                    loop {
                        let mut one = [None];
                        let mut got = 0u32;
                        if en.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                            break;
                        }
                        let Some(info) = one[0].take().and_then(|u| u.cast::<IWICBitmapCodecInfo>().ok()) else { continue };
                        let mut need = 0u32;
                        let _ = info.GetFileExtensions(&mut [], &mut need);
                        if need == 0 || need > 4096 {
                            continue;
                        }
                        let mut buf = vec![0u16; need as usize];
                        if info.GetFileExtensions(&mut buf, &mut need).is_ok() {
                            let s = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]);
                            for e in s.split(',') {
                                let e = e.trim().trim_start_matches('.').to_ascii_lowercase();
                                if !e.is_empty() && !v.contains(&e) {
                                    v.push(e);
                                }
                            }
                        }
                    }
                }
            }
        }
        v
    })
}

pub fn is_image(path: &str) -> bool {
    let e = ext_of(path);
    !e.is_empty() && image_exts().contains(&e)
}

/// Pictures in the folder of `file`, in Explorer name order, and the index of `file` in that list.
pub fn folder_images(file: &str) -> (Vec<String>, usize) {
    let p = Path::new(file);
    let mut list: Vec<String> = Vec::new();
    if let Some(dir) = p.parent() {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    continue;
                }
                let s = e.path().to_string_lossy().into_owned();
                if is_image(&s) && !hidden(&s) {
                    list.push(s);
                }
            }
        }
    }
    list.sort_by(|a, b| logical_cmp(name_of(a), name_of(b)));
    let idx = match list.iter().position(|s| s.eq_ignore_ascii_case(file)) {
        Some(i) => i,
        None => {
            let at = list.iter().position(|s| logical_cmp(name_of(s), name_of(file)).is_gt()).unwrap_or(list.len());
            list.insert(at, file.to_string());
            at
        }
    };
    (list, idx)
}

pub fn name_of(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Convert Unix timestamp (seconds) into `(YYYY*100 + MM, "Month YYYY")` using Hinnant's civil-from-days algorithm.
pub fn month_from_unix(secs: u64) -> (u32, String) {
    if secs == 0 {
        return (0, "Unknown date".to_string());
    }
    let z = (secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (if m <= 2 { y + 1 } else { y }).max(1970) as u32;
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    let mname = MONTHS.get(m.saturating_sub(1) as usize).copied().unwrap_or("Unknown");
    (year * 100 + m, format!("{mname} {year}"))
}

/// Returns `true` if a folder name is hidden, a dev/cache directory, or a raw Windows GUID (`{...}`).
pub fn is_hidden_or_guid_folder(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    if low.is_empty() || low.starts_with('.') || low.starts_with('$') {
        return true;
    }
    if low.starts_with('{') && low.ends_with('}') && low.len() >= 16 {
        return true;
    }
    matches!(
        low.as_str(),
        "node_modules" | "appdata" | "target" | "dist" | "build" | "__pycache__" | "system volume information"
    )
}

fn scan_dir_images(
    dir: &Path,
    depth: u8,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<GalleryItem>,
) {
    if out.len() >= 900 || depth > 2 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let folder_path = dir.to_string_lossy().into_owned();
    let folder_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder_path.clone());
    let low_dir = folder_path.to_ascii_lowercase();
    let dir_is_shot = low_dir.contains("screenshot") || low_dir.contains("tangkapan");
    let dir_is_cam = low_dir.contains("camera roll") || low_dir.contains("dcim") || low_dir.contains("kamera");

    for entry in rd.flatten() {
        if out.len() >= 900 {
            break;
        }
        let Ok(ft) = entry.file_type() else { continue };
        let path = entry.path();
        let path_str = path.to_string_lossy().into_owned();
        if ft.is_dir() {
            let dname = entry.file_name().to_string_lossy().into_owned();
            if is_hidden_or_guid_folder(&dname) || hidden(&path_str) {
                continue;
            }
            if depth < 2 {
                scan_dir_images(&path, depth + 1, seen, out);
            }
            continue;
        }
        if !ft.is_file() || !is_image(&path_str) || hidden(&path_str) {
            continue;
        }
        let key = path_str.to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        let meta = entry.metadata().ok();
        let modified_secs = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let (month_key, month_label) = month_from_unix(modified_secs);
        let low_name = name_of(&path_str).to_ascii_lowercase();
        let is_screenshot = dir_is_shot || low_name.starts_with("screenshot") || low_name.contains("snip");
        let is_camera = dir_is_cam || low_name.starts_with("img_") || low_name.starts_with("pxl_") || low_name.starts_with("dsc");
        out.push(GalleryItem {
            path: path_str,
            folder_name: folder_name.clone(),
            folder_path: folder_path.clone(),
            modified_secs,
            size_bytes,
            month_key,
            month_label,
            is_screenshot,
            is_camera,
        });
    }
}

/// Scan Pictures (incl. OneDrive Pictures, Screenshots, Camera Roll), Downloads, Desktop, and custom folders.
pub fn scan_gallery_folders(extra_folders: &[String]) -> Vec<GalleryItem> {
    // Where Windows has them now, and below also where they were before OneDrive or the user moved them.
    use aether_core::folders as f;
    let mut roots: Vec<std::path::PathBuf> = [f::pictures(), f::downloads(), f::desktop()].into_iter().flatten().collect();
    if let Some(home) = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from) {
        for rel in [
            "Pictures",
            "OneDrive\\Pictures",
            "OneDrive\\Gambar",
            "Downloads",
            "Desktop",
        ] {
            let p = home.join(rel);
            if p.is_dir() {
                roots.push(p);
            }
        }
    }
    if let Some(pub_dir) = std::env::var_os("PUBLIC").map(std::path::PathBuf::from) {
        let p = pub_dir.join("Pictures");
        if p.is_dir() {
            roots.push(p);
        }
    }
    for ef in extra_folders {
        let p = std::path::PathBuf::from(ef);
        if p.is_dir() && !roots.iter().any(|r| r.to_string_lossy().eq_ignore_ascii_case(ef)) {
            roots.push(p);
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for r in roots {
        scan_dir_images(&r, 0, &mut seen, &mut out);
    }
    out.sort_by(|a, b| b.modified_secs.cmp(&a.modified_secs).then_with(|| logical_cmp(name_of(&a.path), name_of(&b.path))));
    out.truncate(800);
    out
}

/// Read pictures and scanned folders on their way to the window that asked.
pub static DECODED: aether_core::sync::Mailbox<Decoded> = aether_core::sync::Mailbox::new();
pub static SCANNED: aether_core::sync::Mailbox<Vec<GalleryItem>> = aether_core::sync::Mailbox::new();

/// Scan gallery folders on a background thread and send them to `hwnd` through `SCANNED`.
pub fn scan_gallery_async(hwnd: HWND, extra_folders: Vec<String>) {
    let raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        let items = scan_gallery_folders(&extra_folders);
        let _ = SCANNED.post_raw(raw, WM_GALLERY_SCANNED, 0, items);
    });
}
