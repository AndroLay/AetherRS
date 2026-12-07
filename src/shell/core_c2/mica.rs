// ---------------------------------------------------------------- Mica: wallpaper buram sebagai kaca
// Sumber: aethershell.cpp:2024-2164 (MicaBlur, MicaResolveWallpaperPath, MicaGetWallpaperStamp,
// MicaRememberWallpaper, MicaLoad). Mica(b) diport: MicaCaptureFullscreen (C++ 2166-2235),
// MicaRestoreWallpaper (2237-2243), MicaBegin/MicaMoved (2246-2261), MicaFill (2264-2292), Surface (2295-2332).
// PORT: `RegGetValueW` -> `reg::get_string` (HKCU); `GetEnvironmentVariableW` -> `std::env::var_os`
// (dipilih `std::env` agar tidak memanggil API; fitur `Win32_System_Environment` sudah aktif); `malloc` -> `Vec` dengan `try_reserve_exact`.
// PORT: nilai `INT_PTR` pada `SetPropW`/`GetPropW` (MicaBegin/MicaMoved) diwakili `prop_value` (HANDLE dari isize).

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

/// `MICA_K` (C++ 2025): faktor perkecil; 1920x1200 -> 120x75 px.
pub const MICA_K: i32 = 16;
/// `MAX_PATH` (C++ 2032): kapasitas jalur wallpaper termasuk NUL.
const MICA_PATH_MAX: usize = 260;
/// Kunci pengaturan wallpaper di HKCU (C++ 2101-2103).
const DESKTOP_KEY: &str = "Control Panel\\Desktop";

/// `g_micaSrc` (C++ 2026): wallpaper monitor utama, diperkecil dan diburamkan.
pub static MICA_SRC: SyncCell<RefCell<Option<IWICBitmap>>> = SyncCell::new(RefCell::new(None));
/// `g_micaBmp` (C++ 2027): ID2D1Bitmap dari `MICA_SRC` (dibuat di `mica_fill` bila `MICA_GEN` tidak cocok).
pub static MICA_BMP: SyncCell<RefCell<Option<ID2D1Bitmap>>> = SyncCell::new(RefCell::new(None));
/// `g_micaBr` (C++ 2028): kuas bitmap dari `MICA_BMP` (dibuat di `mica_fill`).
pub static MICA_BR: SyncCell<RefCell<Option<ID2D1BitmapBrush>>> = SyncCell::new(RefCell::new(None));
/// `g_micaGen` (C++ 2029): `RT_GEN` saat bitmap/kuas dibuat; -1 = belum.
pub static MICA_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// `g_micaMon` (C++ 2030): area layar (px) yang diwakili bitmap.
pub static MICA_MON: SyncCell<Cell<RECT>> =
    SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
/// `g_micaOrg` (C++ 2031): posisi layar titik (0,0) render target saat `mica_begin` (diisi di sana).
pub static MICA_ORG: SyncCell<Cell<POINT>> = SyncCell::new(Cell::new(POINT { x: 0, y: 0 }));

/// `mica_alloc`: buffer `n` byte berisi nol; `None` bila alokasi gagal (padanan `malloc` NULL di C++).
fn mica_alloc(n: usize) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0);
    Some(v)
}

/// Pemotongan jalur seperti `wcsncpy(g_micaPath, path, MAX_PATH - 1)` (C++ 2083-2084).
fn mica_clip(s: &str) -> String {
    let units: Vec<u16> = s.encode_utf16().take(MICA_PATH_MAX - 1).collect();
    String::from_utf16_lossy(&units)
}

/// `_wtoi` (CRT): lewati spasi awal, tanda opsional, lalu digit desimal; selain itu 0.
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

/// `MicaBlur` (C++ 2035-2057): box blur terpisah, dua lintasan (horizontal lalu vertikal); indeks dijepit di tepi.
fn mica_blur(px: &mut [u8], w: i32, h: i32, r: i32) {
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

/// `MicaResolveWallpaperPath` (C++ 2059-2069): wallpaper aktif; bila berkas tidak ada, pakai salinan
/// `TranscodedWallpaper` di `%APPDATA%` (Slideshow/Spotlight).
pub(crate) fn mica_resolve_wallpaper_path() -> String {
    // AetherRS slideshow picture first, so the glass matches the desktop (slideshow.rs).
    if let Some(p) = super::slideshow::slideshow_current() {
        if p.encode_utf16().count() < MICA_PATH_MAX {
            return p;
        }
    }
    let mut buf = [0u16; MICA_PATH_MAX];
    // SAFETY: buf berukuran MICA_PATH_MAX; uiparam = kapasitas dalam karakter (C++ 2063).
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
        // SAFETY: w berakhir NUL.
        unsafe { GetFileAttributesW(pcw(&w)) == INVALID_FILE_ATTRIBUTES }
    };
    if missing {
        if let Some(ad) = std::env::var_os("APPDATA") {
            let ad = ad.to_string_lossy().into_owned();
            // GetEnvironmentVariableW (C++ 2066) gagal bila nilai kosong atau tidak muat di MAX_PATH.
            if !ad.is_empty() && ad.encode_utf16().count() < MICA_PATH_MAX {
                return mica_clip(&format!(
                    "{ad}\\Microsoft\\Windows\\Themes\\TranscodedWallpaper"
                ));
            }
        }
    }
    path
}

/// `MicaGetWallpaperStamp` (C++ 2071-2079): ukuran dan waktu tulis berkas; (0, 0) bila jalur kosong atau gagal.
pub(crate) fn mica_wallpaper_stamp(path: &str) -> (u64, u64) {
    if path.is_empty() {
        return (0, 0);
    }
    let w = to_wide_z(path);
    let mut data = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: data bertipe WIN32_FILE_ATTRIBUTE_DATA, sesuai level GetFileExInfoStandard.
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

/// `MicaRememberWallpaper` (C++ 2081-2086): simpan jalur (dipotong) beserta stempel berkasnya.
fn mica_remember_wallpaper(path: &str) {
    let clipped = mica_clip(path);
    let (size, write) = mica_wallpaper_stamp(&clipped);
    MICA_PATH.replace(clipped);
    MICA_FILE_SIZE.set(size);
    MICA_FILE_WRITE.set(write);
}

/// Nilai REG_SZ di `Control Panel\Desktop` (HKCU) seperti `RegGetValueW` ke buffer `st[8]` (C++ 2099-2103):
/// nilai yang lebih dari 7 karakter tidak muat, sehingga nilai awal dipakai.
fn reg_wallpaper_value(name: &str, default: &str) -> String {
    reg::get_string(DESKTOP_KEY, name)
        .filter(|v| v.encode_utf16().count() <= 7)
        .unwrap_or_else(|| default.to_string())
}

/// Bagian decode-skala-salin `MicaLoad` (C++ 2118-2144). Piksel wallpaper menimpa `px` tanpa blend.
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
    // SAFETY: wz berakhir NUL; antarmuka WIC dipakai di utas UI yang sama.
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
            // tengah
            sx = 1.0;
            sy = 1.0;
        } else if style != 2 {
            // isi, bentang (regang = sx/sy apa adanya)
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

/// `MicaLoad` (C++ 2089-2164): muat wallpaper, perkecil 1/MICA_K, buramkan. `false` = kaca mati.
/// Mengisi `MICA_SRC`, `MICA_MON`, dan `WALLPAPER_TINT` (C++ 2157).
pub fn mica_load() -> bool {
    // SafeRelease(g_micaBr, g_micaBmp, g_micaSrc) (C++ 2091-2094)
    MICA_BR.replace(None);
    MICA_BMP.replace(None);
    MICA_SRC.replace(None);
    MICA_GEN.set(-1);
    let Some(wic) = WIC.borrow().as_ref().cloned() else {
        return false;
    };
    let path = mica_resolve_wallpaper_path();
    mica_remember_wallpaper(&path);
    let st = reg_wallpaper_value("WallpaperStyle", "10");
    let tl = reg_wallpaper_value("TileWallpaper", "0");
    let style = if wtoi(&tl) == 1 { 10 } else { wtoi(&st) }; // ubin didekati sebagai isi (C++ 2104)
    let (mw, mh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    MICA_MON.set(RECT {
        left: 0,
        top: 0,
        right: mw,
        bottom: mh,
    });
    let tw = (mw + MICA_K - 1) / MICA_K;
    let th = (mh + MICA_K - 1) / MICA_K;
    if tw <= 0 || th <= 0 {
        return false;
    }
    let Some(mut px) = mica_alloc(tw as usize * th as usize * 4) else {
        return false;
    };
    // COLORREF: byte rendah = R, lalu G, lalu B (C++ 2111-2112)
    let bg = unsafe { GetSysColor(COLOR_DESKTOP) };
    let (r, g, b) = (
        (bg & 0xff) as u8,
        ((bg >> 8) & 0xff) as u8,
        ((bg >> 16) & 0xff) as u8,
    );
    for p in px.chunks_exact_mut(4) {
        p[0] = b;
        p[1] = g;
        p[2] = r;
        p[3] = 255;
    }
    mica_paint_wallpaper(&wic, &path, style, mw, mh, tw, th, &mut px);
    // Tint: rata-rata warna wallpaper di atas latar desktop (C++ 2149-2157)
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
        return false; // C++ 2158; also off with Windows' Transparency effects
    }
    for p in px.chunks_exact_mut(4) {
        p[3] = 255; // kaca selalu padat; transparansi diatur lapisan warna di atasnya (C++ 2159)
    }
    mica_blur(&mut px, tw, th, 2);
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


