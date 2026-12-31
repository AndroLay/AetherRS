//! The blurred wallpaper behind the bar, panels, notch and widgets (Mica).

use crate::drawing::stroke_rr;
use crate::contrast;
use std::ffi::c_void;
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::{
    GetFileAttributesExW, GetFileAttributesW, GetFileExInfoStandard, INVALID_FILE_ATTRIBUTES, WIN32_FILE_ATTRIBUTE_DATA,
};
use windows_numerics::Matrix3x2;
use crate::{hooks, reg};
use crate::bar::{PILLS, WG_MODE, WG_PILL};
use crate::drawing::{BR, RT, RT_GEN, WIC, fill_rr, gstop, rf, rgba, rrect, set_color, v2};
use crate::prelude::*;
use crate::theme::{GLASS_OK, LIGHT, PALETTE, WALLPAPER_TINT};
use crate::ui_logic::w12_average_rgb;
use crate::win::{MSG, sf, w12_invalidate};

#[inline]
pub(super) fn prop_value(v: i32) -> HANDLE {
    HANDLE(v as isize as *mut std::ffi::c_void)
}

/// Cached linear gradient brushes for `surface()` dark glass sheen & rim (bound to `RT_GEN`).
pub static SURF_BRUSHES: SyncCell<
    RefCell<(i32, Option<ID2D1LinearGradientBrush>, Option<ID2D1LinearGradientBrush>)>,
> = SyncCell::new(RefCell::new((-1, None, None)));

/// Remembers where on the screen the window being drawn is.
pub fn mica_begin(h: HWND, wr: &RECT) {
    MICA_ORG.set(POINT { x: wr.left, y: wr.top });
    unsafe {
        let _ = SetPropW(h, w!("w12mx"), Some(prop_value(wr.left + 0x40000)));
        let _ = SetPropW(h, w!("w12my"), Some(prop_value(wr.top + 0x40000)));
    }
}

/// The window moved since it was drawn: draw it again.
pub fn mica_moved(h: HWND, lp: LPARAM) {
    if !GLASS_OK.get() || lp.0 == 0 {
        return;
    }
    if matches!(WG_MODE.get(), 2 | 4) && WG_PILL.get() >= 0 {
        if let Some(p) = PILLS.borrow().get(WG_PILL.get() as usize) {
            if p.h == h {
                return;
            }
        }
    }
    // SAFETY: a WINDOWPOS that lives during WM_WINDOWPOSCHANGED.
    let p = unsafe { &*(lp.0 as *const WINDOWPOS) };
    if (p.flags.0 & SWP_NOMOVE.0) != 0 {
        return;
    }
    let mx = unsafe { GetPropW(h, w!("w12mx")) };
    if mx.0.is_null() {
        return;
    }
    let my = unsafe { GetPropW(h, w!("w12my")) };
    if (mx.0 as isize) != ((p.x + 0x40000) as isize) || (my.0 as isize) != ((p.y + 0x40000) as isize) {
        w12_invalidate(h, None, false);
    }
}

/// Fills a shape with the blurred wallpaper that lies behind it on the screen.
pub fn mica_fill(l: f32, t: f32, r: f32, b: f32, rad: f32) -> bool {
    let rad = aether_core::corners::round(r - l, b - t, rad, sf(1.0));
    if !GLASS_OK.get() {
        return false;
    }
    let Some(src) = MICA_SRC.borrow().as_ref().cloned() else { return false };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return false };
    if MICA_GEN.get() != RT_GEN.get() || MICA_BR.borrow().is_none() {
        MICA_BR.replace(None);
        MICA_BMP.replace(None);
        let Ok(bmp) = (unsafe { rt.CreateBitmapFromWicBitmap(&src, None) }) else { return false };
        MICA_BMP.replace(Some(bmp.clone()));
        let bp = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        let Ok(br) = (unsafe { rt.CreateBitmapBrush(&bmp, Some(&bp as *const _), None) }) else { return false };
        MICA_BR.replace(Some(br));
        MICA_GEN.set(RT_GEN.get());
    }
    let Some(br) = MICA_BR.borrow().as_ref().cloned() else { return false };
    let mut m = Matrix3x2::default();
    unsafe { rt.GetTransform(&mut m) };
    if m.M11.abs() < 1e-4 || m.M22.abs() < 1e-4 {
        return false;
    }
    let k = MICA_K as f32;
    let mon = MICA_MON.get();
    let org = MICA_ORG.get();
    let bm = Matrix3x2 {
        M11: k / m.M11,
        M12: 0.0,
        M21: 0.0,
        M22: k / m.M22,
        M31: ((mon.left - org.x) as f32 - m.M31) / m.M11,
        M32: ((mon.top - org.y) as f32 - m.M32) / m.M22,
    };
    unsafe {
        br.SetTransform(&bm);
        if rad > 0.0 {
            rt.FillRoundedRectangle(&rrect(l, t, r, b, rad), &br);
        } else {
            rt.FillRectangle(&rf(l, t, r, b), &br);
        }
    }
    true
}

/// Mica glass (when on), the color layer, and a 1 px border.
pub fn surface(l: f32, t: f32, r: f32, b: f32, rad: f32, mut fill: D2D1_COLOR_F) {
    if hooks::wallapps_live_here() {
        fill.a = fill.a.max(0.94);
    } else {
        mica_fill(l, t, r, b, rad);
    }
    fill_rr(l, t, r, b, rad, fill, 1.0);
    if contrast::now().is_some() {
        return stroke_rr(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rad, PALETTE.borrow().line, 1.0, 1.0);
    }
    let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
    let ed = rrect(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rr);
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if GLASS_OK.get() && !LIGHT.get() {
        let gen = RT_GEN.get();
        let (sh_br, rim_br) = {
            let mut cache = SURF_BRUSHES.borrow_mut();
            if cache.0 != gen || cache.1.is_none() || cache.2.is_none() {
                let sh = [gstop(0.0, rgba(255, 255, 255, 0.055)), gstop(1.0, rgba(255, 255, 255, 0.0))];
                let rim = [gstop(0.0, rgba(255, 255, 255, 0.20)), gstop(1.0, rgba(255, 255, 255, 0.06))];
                let p0 = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v2(0.0, 0.0), endPoint: v2(0.0, 1.0) };
                let b1 = unsafe {
                    rt.CreateGradientStopCollection(&sh, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                        .ok()
                        .and_then(|sc| rt.CreateLinearGradientBrush(&p0, None, &sc).ok())
                };
                let b2 = unsafe {
                    rt.CreateGradientStopCollection(&rim, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                        .ok()
                        .and_then(|sc| rt.CreateLinearGradientBrush(&p0, None, &sc).ok())
                };
                *cache = (gen, b1, b2);
            }
            (cache.1.clone(), cache.2.clone())
        };
        unsafe {
            if let Some(lb) = sh_br {
                lb.SetStartPoint(v2(l, t));
                lb.SetEndPoint(v2(l, t + (b - t) * 0.55));
                rt.FillRoundedRectangle(&rrect(l, t, r, b, rad), &lb);
            }
            if let Some(lb) = rim_br {
                lb.SetStartPoint(v2(l, t));
                lb.SetEndPoint(v2(l, b));
                rt.DrawRoundedRectangle(&ed, &lb, 1.0, None::<&ID2D1StrokeStyle>);
                return;
            }
        }
    }
    set_color(PALETTE.borrow().line, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawRoundedRectangle(&ed, br, 1.0, None::<&ID2D1StrokeStyle>) };
    }
}

pub static MICA_PATH: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static MICA_FILE_SIZE: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
pub static MICA_FILE_WRITE: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
/// How much smaller the glass is than the wallpaper: 1920x1200 -> 120x75 px.
pub const MICA_K: i32 = 16;
/// Capacity of the wallpaper's path, NUL included.
pub(super) const MICA_PATH_MAX: usize = 260;
/// The wallpaper settings in HKCU.
pub(super) const DESKTOP_KEY: &str = "Control Panel\\Desktop";
/// The wallpaper of the screen with the taskbar, made smaller and blurred.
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
pub fn mica_alloc(n: usize) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0);
    Some(v)
}

/// Keeps at most MAX_PATH - 1 characters.
pub(super) fn mica_clip(s: &str) -> String {
    let units: Vec<u16> = s.encode_utf16().take(MICA_PATH_MAX - 1).collect();
    String::from_utf16_lossy(&units)
}

/// Skips leading spaces, takes an optional sign and decimal digits; otherwise 0.
pub(super) fn wtoi(s: &str) -> i32 {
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
pub fn mica_blur(px: &mut [u8], w: i32, h: i32, r: i32) {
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
pub fn mica_resolve_wallpaper_path() -> String {
    // AetherRS slideshow picture first, so the glass matches the desktop (wallpaper/slideshow.rs).
    if let Some(p) = crate::hooks::slideshow_current() {
        if p.encode_utf16().count() < MICA_PATH_MAX {
            return p;
        }
    }
    windows_wallpaper()
}

/// The same for the wallpaper that is set in Windows, whatever AetherRS shows instead of it.
pub fn windows_wallpaper() -> String {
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
    // The glass lies on the screen with the taskbar, which may show a picture of its own.
    let all = crate::monitors::enumerate_monitors();
    if let Some(own) = aether_shell_core::media::screen_pictures::load().of(&all, &crate::monitors::target_monitor()) {
        return mica_clip(own);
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
pub fn mica_wallpaper_stamp(path: &str) -> (u64, u64) {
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
pub(super) fn mica_remember_wallpaper(path: &str) {
    let clipped = mica_clip(path);
    let (size, write) = mica_wallpaper_stamp(&clipped);
    MICA_PATH.replace(clipped);
    MICA_FILE_SIZE.set(size);
    MICA_FILE_WRITE.set(write);
}

/// A REG_SZ from `Control Panel\Desktop` (HKCU). A value longer than 7 characters is ignored and the default is used.
pub(super) fn reg_wallpaper_value(name: &str, default: &str) -> String {
    reg::get_string(DESKTOP_KEY, name)
        .filter(|v| v.encode_utf16().count() <= 7)
        .unwrap_or_else(|| default.to_string())
}

/// Decodes, scales and copies the wallpaper. Its pixels replace `px` without blending.
pub(super) fn mica_paint_wallpaper(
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
pub(super) struct MicaWant {
    pub(super) path: String,
    pub(super) stamp: (u64, u64),
    pub(super) style: i32,
    pub(super) mw: i32,
    pub(super) mh: i32,
    /// The upper left corner of the screen it lies on: the one with the taskbar.
    pub(super) at: (i32, i32),
    /// The color of the desktop: red, green, blue.
    pub(super) ground: [u8; 3],
}

impl MicaWant {
    fn small(&self) -> (i32, i32) {
        ((self.mw + MICA_K - 1) / MICA_K, (self.mh + MICA_K - 1) / MICA_K)
    }
}

/// The small picture that was made last. Reading a large wallpaper takes up to a second; changing a setting must not
/// wait for that again.
pub(super) static MICA_READY: std::sync::Mutex<Option<(MicaWant, Vec<u8>)>> = std::sync::Mutex::new(None);

/// How light the wallpaper is behind `area` of the screen (0 = black, 1 = white, Rec. 709), and how much that differs
/// within it. Read from the small picture that is there anyway, so it costs next to nothing.
pub fn wallpaper_light(area: RECT) -> Option<(f32, f32)> {
    let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let middle = POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 };
    // SAFETY: a question about a screen; the result is a local with its size.
    if !unsafe { GetMonitorInfoW(MonitorFromPoint(middle, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool() {
        return None;
    }
    let s = m.rcMonitor;
    let (w, h) = ((s.right - s.left).max(1) as f32, (s.bottom - s.top).max(1) as f32);
    let part = [(area.left - s.left) as f32 / w, (area.top - s.top) as f32 / h, (area.right - s.left) as f32 / w, (area.bottom - s.top) as f32 / h];
    let ready = MICA_READY.lock().unwrap_or_else(|e| e.into_inner());
    let (want, px) = ready.as_ref()?;
    let (tw, th) = want.small();
    light_of(px, tw as usize, th as usize, part)
}

/// Mean and spread of 8 x 8 points in `part` (left, top, right, bottom; 0..1) of a picture in BGRA.
fn light_of(px: &[u8], w: usize, h: usize, part: [f32; 4]) -> Option<(f32, f32)> {
    const N: usize = 8;
    if w == 0 || h == 0 || px.len() < w * h * 4 {
        return None;
    }
    let (mut sum, mut low, mut high) = (0.0f32, 1.0f32, 0.0f32);
    for i in 0..N * N {
        let at = |a: f32, b: f32, k: usize, size: usize| {
            (((a + (b - a) * (k as f32 + 0.5) / N as f32) * size as f32).max(0.0) as usize).min(size - 1)
        };
        let (x, y) = (at(part[0], part[2], i % N, w), at(part[1], part[3], i / N, h));
        let p = &px[(y * w + x) * 4..][..3];
        let l = (0.0722 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.2126 * p[2] as f32) / 255.0;
        (sum, low, high) = (sum + l, low.min(l), high.max(l));
    }
    Some((sum / (N * N) as f32, high - low))
}

pub(super) fn mica_want(path: &str) -> MicaWant {
    let st = reg_wallpaper_value("WallpaperStyle", "10");
    let tl = reg_wallpaper_value("TileWallpaper", "0");
    let (size, write) = mica_wallpaper_stamp(path);
    let screen = crate::monitors::target_monitor().monitor;
    // SAFETY: only asks.
    let bg = unsafe { GetSysColor(COLOR_DESKTOP) };
    MicaWant {
        path: path.to_string(),
        stamp: (size, write),
        style: if wtoi(&tl) == 1 { 10 } else { wtoi(&st) }, // tiling is treated like fill
        mw: screen.right - screen.left,
        mh: screen.bottom - screen.top,
        at: (screen.left, screen.top),
        // COLORREF: low byte = R, then G, then B
        ground: [bg as u8, (bg >> 8) as u8, (bg >> 16) as u8],
    }
}

/// Reads the wallpaper and makes it small. On any thread.
pub(super) fn mica_make(w: &MicaWant) -> Option<Vec<u8>> {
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
        if !aether_core::background::aside("wallpaper-glass", run) {
            BUSY.store(false, Ordering::Release);
            return true;
        }
    }
    false
}

/// Width, height and pixels (BGRA).
pub type SmallPicture = (u32, u32, Vec<u8>);

/// Makes small copies of pictures as they would lie on the main screen, beside the window. `one` gets each, on the
/// other thread.
pub fn small_pictures(paths: &[String], one: impl Fn(String, SmallPicture) + Send + 'static) {
    let wants: Vec<MicaWant> = paths.iter().map(|p| mica_want(p)).collect();
    aether_core::background::aside("small-pictures", move || {
        // SAFETY: COM for this thread only; everything made with it is gone before the second call.
        let com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        for w in wants {
            if let Some(px) = mica_make(&w) {
                let (tw, th) = w.small();
                one(w.path, (tw as u32, th as u32, px));
            }
        }
        if com.is_ok() {
            // SAFETY: the counterpart of the call above.
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    });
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
        left: want.at.0,
        top: want.at.1,
        right: want.at.0 + want.mw,
        bottom: want.at.1 + want.mh,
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
    crate::theme::load_accent_colors();
    if !crate::theme::glass_wanted() {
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

#[cfg(test)]
mod tests {
    use super::light_of;

    #[test]
    fn the_light_is_that_of_the_part_behind_the_widget() {
        // The left half is black, the right half white.
        let px: Vec<u8> = (0..16 * 16).flat_map(|i| [if i % 16 < 8 { 0u8 } else { 255 }; 4]).collect();
        let close = |a: Option<(f32, f32)>, b: (f32, f32)| a.is_some_and(|a| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
        assert!(close(light_of(&px, 16, 16, [0.0, 0.0, 0.5, 1.0]), (0.0, 0.0)));
        assert!(close(light_of(&px, 16, 16, [0.5, 0.2, 1.0, 0.4]), (1.0, 0.0)));
        assert!(close(light_of(&px, 16, 16, [0.0, 0.0, 1.0, 1.0]), (0.5, 1.0)));
        assert!(close(light_of(&px, 16, 16, [0.9, 0.9, 1.4, 1.4]), (1.0, 0.0)), "partly outside of the screen");
        assert_eq!(light_of(&px, 0, 0, [0.0; 4]), None);
        assert_eq!(light_of(&px[..8], 16, 16, [0.0, 0.0, 1.0, 1.0]), None);
    }
}
