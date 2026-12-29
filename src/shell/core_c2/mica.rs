// ---------------------------------------------------------------- Mica: the blurred wallpaper as glass
// Finds the wallpaper, blurs a small copy of it and keeps that as the glass behind panels and pills.

use std::ffi::c_void;

use windows::Win32::Foundation::{GENERIC_READ, HANDLE, POINT};
use windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP;
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
};
use windows::Win32::Graphics::Direct2D::ID2D1BitmapBrush;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetSysColor, ReleaseDC,
    SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, CAPTUREBLT, COLOR_DESKTOP, DIB_RGB_COLORS, HALFTONE, HGDIOBJ, ROP_CODE, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{IWICBitmap, WICDecodeMetadataCacheOnDemand};
use windows::Win32::Storage::FileSystem::{
    GetFileAttributesExW, GetFileAttributesW, GetFileExInfoStandard, INVALID_FILE_ATTRIBUTES,
    WIN32_FILE_ATTRIBUTE_DATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, SetPropW, SystemParametersInfoW, SPI_GETDESKWALLPAPER,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WINDOWPOS,
};

use crate::reg;
use crate::ui_logic::w12_average_rgb;
use crate::wide::{pcw, to_wide_z};

use super::core_c1::{apply_wallpaper_surface_tint, d2d_bitmap_from_wic, WALLPAPER_TINT};
use super::state::{
    GLASS, GLASS_OK, MICA_FILE_SIZE, MICA_FILE_WRITE, MICA_FULLSCREEN_SNAPSHOT, MICA_PATH,
};

/// How much smaller the glass is than the wallpaper: 1920x1200 -> 120x75 px.
pub const MICA_K: i32 = 16;
/// Capacity of the wallpaper's path, NUL included.
const MICA_PATH_MAX: usize = 260;
/// The wallpaper settings in HKCU.
const DESKTOP_KEY: &str = "Control Panel\\Desktop";

/// The wallpaper of the main screen, made smaller and blurred.
pub static MICA_SRC: SyncCell<RefCell<Option<IWICBitmap>>> = SyncCell::new(RefCell::new(None));
/// The bitmap of `MICA_SRC` (made in `mica_fill` when `MICA_GEN` doesn't match).
pub static MICA_BMP: SyncCell<RefCell<Option<ID2D1Bitmap>>> = SyncCell::new(RefCell::new(None));
/// The bitmap brush of `MICA_BMP` (made in `mica_fill`).
pub static MICA_BR: SyncCell<RefCell<Option<ID2D1BitmapBrush>>> = SyncCell::new(RefCell::new(None));
/// `RT_GEN` when bitmap and brush were made; -1 = not yet.
pub static MICA_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// The part of the screen (px) the bitmap stands for.
pub static MICA_MON: SyncCell<Cell<RECT>> =
    SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
/// The screen position of the render target's (0,0), set by `mica_begin`.
pub static MICA_ORG: SyncCell<Cell<POINT>> = SyncCell::new(Cell::new(POINT { x: 0, y: 0 }));

/// a buffer of `n` zero bytes; `None` without memory.
pub(crate) fn mica_alloc(n: usize) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0);
    Some(v)
}

/// Keeps at most MAX_PATH - 1 characters.
fn mica_clip(s: &str) -> String {
    let units: Vec<u16> = s.encode_utf16().take(MICA_PATH_MAX - 1).collect();
    String::from_utf16_lossy(&units)
}

/// Skips leading spaces, takes an optional sign and decimal digits; otherwise 0.
fn wtoi(s: &str) -> i32 {
    let t = s.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
    let (neg, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let mut v: i64 = 0;
    for b in digits.bytes() {
        if !b.is_ascii_digit() {
            break;
        }
        v = (v * 10 + (b - b'0') as i64).min(i32::MAX as i64 + 1);
    }
    (if neg { -v } else { v }).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// separable box blur, two passes (horizontal, then vertical); indices are clamped at the edges.
pub(crate) fn mica_blur(px: &mut [u8], w: i32, h: i32, r: i32) {
    let (wu, hu) = (w as usize, h as usize);
    let Some(mut tmp) = mica_alloc(wu * hu * 4) else {
        return;
    };
    let n = 2 * r + 1;
    for _ in 0..2 {
        for y in 0..hu {
            for x in 0..wu {
                for c in 0..4 {
                    let mut s = 0i32;
                    for k in -r..=r {
                        let xx = (x as i32 + k).clamp(0, w - 1) as usize;
                        s += px[(y * wu + xx) * 4 + c] as i32;
                    }
                    tmp[(y * wu + x) * 4 + c] = (s / n) as u8;
                }
            }
        }
        for y in 0..hu {
            for x in 0..wu {
                for c in 0..4 {
                    let mut s = 0i32;
                    for k in -r..=r {
                        let yy = (y as i32 + k).clamp(0, h - 1) as usize;
                        s += tmp[(yy * wu + x) * 4 + c] as i32;
                    }
                    px[(y * wu + x) * 4 + c] = (s / n) as u8;
                }
            }
        }
    }
}

/// the active wallpaper; when the file is gone, the copy `TranscodedWallpaper` in `%APPDATA%` (slideshow/Spotlight).
pub(crate) fn mica_resolve_wallpaper_path() -> String {
    // AetherRS slideshow picture first, so the glass matches the desktop (slideshow.rs).
    if let Some(p) = super::slideshow::slideshow_current() {
        if p.encode_utf16().count() < MICA_PATH_MAX {
            return p;
        }
    }
    let mut buf = [0u16; MICA_PATH_MAX];
    // SAFETY: buf has MICA_PATH_MAX characters, and uiparam says so.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            MICA_PATH_MAX as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..len]);
    // Solid color background: Windows clears the path; the old TranscodedWallpaper copy must not show.
    if path.is_empty()
        && crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers", "BackgroundType")
            == Some(1)
    {
        return path;
    }
    let missing = path.is_empty() || {
        let w = to_wide_z(&path);
        // SAFETY: w ends with a NUL.
        unsafe { GetFileAttributesW(pcw(&w)) == INVALID_FILE_ATTRIBUTES }
    };
    if missing {
        if let Some(ad) = std::env::var_os("APPDATA") {
            let ad = ad.to_string_lossy().into_owned();
            // An empty value or one longer than MAX_PATH doesn't count.
            if !ad.is_empty() && ad.encode_utf16().count() < MICA_PATH_MAX {
                return mica_clip(&format!(
                    "{ad}\\Microsoft\\Windows\\Themes\\TranscodedWallpaper"
                ));
            }
        }
    }
    path
}

/// size and time of the file; (0, 0) without a path or on failure.
pub(crate) fn mica_wallpaper_stamp(path: &str) -> (u64, u64) {
    if path.is_empty() {
        return (0, 0);
    }
    let w = to_wide_z(path);
    let mut data = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: data is a WIN32_FILE_ATTRIBUTE_DATA, as GetFileExInfoStandard wants.
    let ok = unsafe {
        GetFileAttributesExW(
            pcw(&w),
            GetFileExInfoStandard,
            &mut data as *mut WIN32_FILE_ATTRIBUTE_DATA as *mut c_void,
        )
        .is_ok()
    };
    if !ok {
        return (0, 0);
    }
    let size = ((data.nFileSizeHigh as u64) << 32) | data.nFileSizeLow as u64;
    let write = ((data.ftLastWriteTime.dwHighDateTime as u64) << 32)
        | data.ftLastWriteTime.dwLowDateTime as u64;
    (size, write)
}

/// keeps the path (cut) with its file's stamp.
fn mica_remember_wallpaper(path: &str) {
    let clipped = mica_clip(path);
    let (size, write) = mica_wallpaper_stamp(&clipped);
    MICA_PATH.replace(clipped);
    MICA_FILE_SIZE.set(size);
    MICA_FILE_WRITE.set(write);
}

/// A REG_SZ from `Control Panel\Desktop` (HKCU). A value longer than 7 characters is ignored and the default is used.
fn reg_wallpaper_value(name: &str, default: &str) -> String {
    reg::get_string(DESKTOP_KEY, name)
        .filter(|v| v.encode_utf16().count() <= 7)
        .unwrap_or_else(|| default.to_string())
}

/// Decodes, scales and copies the wallpaper. Its pixels replace `px` without blending.
fn mica_paint_wallpaper(
    wic: &IWICImagingFactory,
    path: &str,
    style: i32,
    mw: i32,
    mh: i32,
    tw: i32,
    th: i32,
    px: &mut [u8],
) {
    if path.is_empty() {
        return;
    }
    let wz = to_wide_z(path);
    // SAFETY: wz ends with a NUL; the factory belongs to this thread.
    unsafe {
        let Ok(dec) = wic.CreateDecoderFromFilename(
            pcw(&wz),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        ) else {
            return;
        };
        let Ok(fr) = dec.GetFrame(0) else {
            return;
        };
        let (mut iw, mut ih) = (0u32, 0u32);
        if fr.GetSize(&mut iw, &mut ih).is_err() || iw == 0 || ih == 0 {
            return;
        }
        let (mut sx, mut sy) = (mw as f32 / iw as f32, mh as f32 / ih as f32);
        if style == 6 {
            // pas
            let m = sx.min(sy);
            sx = m;
            sy = m;
        } else if style == 0 {
            // center
            sx = 1.0;
            sy = 1.0;
        } else if style != 2 {
            // fill, span (stretch = sx/sy as they are)
            let m = sx.max(sy);
            sx = m;
            sy = m;
        }
        let dw = ((iw as f32 * sx / MICA_K as f32).round() as i32).clamp(1, 4 * tw);
        let dh = ((ih as f32 * sy / MICA_K as f32).round() as i32).clamp(1, 4 * th);
        let Some(mut im) = mica_alloc(dw as usize * dh as usize * 4) else {
            return;
        };
        let Ok(sc) = wic.CreateBitmapScaler() else {
            return;
        };
        if sc
            .Initialize(&*fr, dw as u32, dh as u32, WICBitmapInterpolationModeFant)
            .is_err()
        {
            return;
        }
        let Ok(cv) = wic.CreateFormatConverter() else {
            return;
        };
        if cv
            .Initialize(
                &*sc,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None::<&IWICPalette>,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .is_err()
        {
            return;
        }
        if cv.CopyPixels(std::ptr::null(), (dw * 4) as u32, &mut im).is_err() {
            return;
        }
        let ox = (tw - dw) / 2;
        let oy = (th - dh) / 2;
        for y in 0..dh {
            let ty = y + oy;
            if ty < 0 || ty >= th {
                continue;
            }
            for x in 0..dw {
                let tx = x + ox;
                if tx < 0 || tx >= tw {
                    continue;
                }
                let s = ((y * dw + x) * 4) as usize;
                let d = ((ty * tw + tx) * 4) as usize;
                px[d..d + 4].copy_from_slice(&im[s..s + 4]);
            }
        }
    }
}

/// Everything the small picture of the wallpaper depends on.
#[derive(Clone, PartialEq)]
struct MicaWant {
    path: String,
    stamp: (u64, u64),
    style: i32,
    mw: i32,
    mh: i32,
    /// The color of the desktop: red, green, blue.
    ground: [u8; 3],
}

impl MicaWant {
    fn small(&self) -> (i32, i32) {
        ((self.mw + MICA_K - 1) / MICA_K, (self.mh + MICA_K - 1) / MICA_K)
    }
}

/// The small picture that was made last. Reading a large wallpaper takes up to a second; changing a setting must not
/// wait for that again.
static MICA_READY: std::sync::Mutex<Option<(MicaWant, Vec<u8>)>> = std::sync::Mutex::new(None);

fn mica_want(path: &str) -> MicaWant {
    let st = reg_wallpaper_value("WallpaperStyle", "10");
    let tl = reg_wallpaper_value("TileWallpaper", "0");
    let (size, write) = mica_wallpaper_stamp(path);
    // SAFETY: only asks.
    let (mw, mh, bg) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), GetSysColor(COLOR_DESKTOP)) };
    MicaWant {
        path: path.to_string(),
        stamp: (size, write),
        style: if wtoi(&tl) == 1 { 10 } else { wtoi(&st) }, // tiling is treated like fill
        mw,
        mh,
        // COLORREF: low byte = R, then G, then B
        ground: [bg as u8, (bg >> 8) as u8, (bg >> 16) as u8],
    }
}

/// Reads the wallpaper and makes it small. On any thread.
fn mica_make(w: &MicaWant) -> Option<Vec<u8>> {
    // SAFETY: an own factory for this thread; COM is there on the UI thread and in `mica_ahead`.
    let wic: IWICImagingFactory = unsafe {
        windows::Win32::System::Com::CoCreateInstance(&windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)
    }
    .ok()?;
    let (tw, th) = w.small();
    if tw <= 0 || th <= 0 {
        return None;
    }
    let mut px = mica_alloc(tw as usize * th as usize * 4)?;
    let [r, g, b] = w.ground;
    px.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[b, g, r, 255]));
    mica_paint_wallpaper(&wic, &w.path, w.style, w.mw, w.mh, tw, th, &mut px);
    Some(px)
}

/// True: the picture of this wallpaper is ready, or has to be made right now because there is none yet. False: it is being
/// made beside the window, and `done` is posted when it is there.
pub fn mica_ahead(done: u32) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BUSY: AtomicBool = AtomicBool::new(false);
    let want = mica_want(&mica_resolve_wallpaper_path());
    if MICA_READY.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_none_or(|k| k.0 == want) {
        return true;
    }
    if !BUSY.swap(true, Ordering::AcqRel) {
        let to = MSG.get().0 as isize;
        let run = move || {
            // SAFETY: COM for this thread only; the message goes to our own window or, when it is gone, nowhere.
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                if let Some(px) = mica_make(&want) {
                    *MICA_READY.lock().unwrap_or_else(|e| e.into_inner()) = Some((want, px));
                }
                windows::Win32::System::Com::CoUninitialize();
                BUSY.store(false, Ordering::Release);
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(to as *mut _)), done, WPARAM(0), LPARAM(0));
            }
        };
        if std::thread::Builder::new().name("wallpaper-glass".into()).spawn(run).is_err() {
            BUSY.store(false, Ordering::Release);
            return true;
        }
    }
    false
}

/// loads the wallpaper, makes it 1/MICA_K as large and blurs it. `false` = no glass. Fills `MICA_SRC`, `MICA_MON` and
/// `WALLPAPER_TINT`.
pub fn mica_load() -> bool {
    // SafeRelease(g_micaBr, g_micaBmp, g_micaSrc)
    MICA_BR.replace(None);
    MICA_BMP.replace(None);
    MICA_SRC.replace(None);
    MICA_GEN.set(-1);
    let path = mica_resolve_wallpaper_path();
    mica_remember_wallpaper(&path);
    let want = mica_want(&path);
    MICA_MON.set(RECT {
        left: 0,
        top: 0,
        right: want.mw,
        bottom: want.mh,
    });
    let (tw, th) = want.small();
    let ([r, g, b], known) = (want.ground, MICA_READY.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|k| k.0 == want).map(|k| k.1.clone()));
    let Some(mut px) = known.or_else(|| {
        let px = mica_make(&want)?;
        *MICA_READY.lock().unwrap_or_else(|e| e.into_inner()) = Some((want.clone(), px.clone()));
        Some(px)
    }) else {
        return false;
    };
    // Tint: the wallpaper's average color over the desktop background
    let (mut red, mut green, mut blue) = (0u64, 0u64, 0u64);
    for p in px.chunks_exact(4) {
        let inv = 255 - p[3] as u32;
        red += ((p[2] as u32 + r as u32 * inv + 127) / 255) as u64;
        green += ((p[1] as u32 + g as u32 * inv + 127) / 255) as u64;
        blue += ((p[0] as u32 + b as u32 * inv + 127) / 255) as u64;
    }
    WALLPAPER_TINT.set(w12_average_rgb(red, green, blue, (tw * th) as u32));
    // Extract dominant chromatic hue from the already-downscaled buffer (0 extra allocations)
    // and publish it so shell + every open AetherRS app follow the wallpaper color live.
    let dom = crate::app_frame::dominant_wallpaper_rgb(&px, (r, g, b));
    crate::app_frame::publish_wallpaper_accent(dom);
    super::core_c1::load_accent_colors();
    if !super::core_c1::glass_wanted() {
        return false; // also off with Windows' Transparency effects
    }
    for p in px.chunks_exact_mut(4) {
        p[3] = 255; // the glass is always solid; the color layer above it sets the transparency
    }
    mica_blur(&mut px, tw, th, 2);
    let Some(wic) = WIC.borrow().as_ref().cloned() else {
        return false;
    };
    let src = unsafe {
        wic.CreateBitmapFromMemory(
            tw as u32,
            th as u32,
            &GUID_WICPixelFormat32bppPBGRA,
            (tw * 4) as u32,
            &px,
        )
    };
    MICA_SRC.replace(src.ok());
    let ok = MICA_SRC.borrow().is_some();
    ok
}


