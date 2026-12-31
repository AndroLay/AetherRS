//! The picture on the desktop: which one, and how it lies on the screens. Made on a thread of its own; the result comes to
//! the tasks window as `WM_W12_WALL`, and `desktop::window::desk_wall_apply` puts it on the desktop.

use std::ffi::c_void;
use std::sync::atomic::Ordering;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGR, IWICBitmapSource, IWICImagingFactory, IWICPalette,
    WICBitmapCacheOnLoad, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
use aether_shell_core::media::screen_pictures::{self, Own};
use aether_shell_rt::ids::WM_W12_WALL;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::DESK;
use crate::features::task_requests::TK_MSG;
use crate::features::wallpaper::WALL_GEN;
use crate::tasks_logic::w12_wall_rect;

// Styles as in Windows Settings (HKCU\Control Panel\Desktop): 10 Fill, 6 Fit, 2 Stretch, 0 Center, 22 Span (one
// picture over all screens), TileWallpaper=1 means Tile. Background color: Control Panel\Colors\Background.

const DESK_KEY: &str = "Control Panel\\Desktop";
const COLORS_KEY: &str = "Control Panel\\Colors";
const ZERO_RECT: RECT = RECT { left: 0, top: 0, right: 0, bottom: 0 };

/// A wallpaper job for the background thread. It holds no raw pointers, so it can be sent to a thread.
struct WallJob {
    gen: i32,
    style: i32,
    /// The background color as a 0x00RRGGBB pixel.
    bg: u32,
    virt: RECT,
    /// Each screen and its picture; one entry over everything when the picture spans all of them.
    mon: Vec<(RECT, String)>,
    /// All screens show the same picture, so tiles go on from one to the next.
    same: bool,
    /// A live wallpaper app draws behind the desktop (wallpaper/host.rs): no picture, alpha 1/255 so clicks still land.
    see_through: bool,
}

/// The number at the start of the text (leading spaces skipped), 0 when there is none.
fn wtoi(s: &str) -> i32 {
    let t = s.trim_start();
    let mut end = 0usize;
    for (i, c) in t.char_indices() {
        let sign = i == 0 && (c == '-' || c == '+');
        if !(c.is_ascii_digit() || sign) {
            break;
        }
        end = i + c.len_utf8();
    }
    t[..end].parse::<i32>().unwrap_or(0)
}

/// The style from the registry. -1 means Tile (WallpaperStyle 0 and TileWallpaper 1).
fn desk_wall_style() -> i32 {
    let st = reg::get_string(DESK_KEY, "WallpaperStyle").map(|v| wtoi(&v)).unwrap_or(0);
    let tile = reg::get_string(DESK_KEY, "TileWallpaper").map(|v| wtoi(&v)).unwrap_or(0);
    if st == 0 && tile == 1 {
        -1
    } else {
        st
    }
}

static LAST_STATIC_WALL: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
const SAVED_WALL_KEY: &str = r"Software\AetherRS";

/// Snapshot the current real Windows wallpaper path before a live wallpaper app (Wallpaper Engine)
/// can overwrite or clear `HKCU\Control Panel\Desktop\WallPaper`.
pub fn remember_static_wallpaper() {
    let cand = reg::get_string(DESK_KEY, "WallPaper").unwrap_or_default();
    let picked = if !cand.is_empty() && std::path::Path::new(&cand).is_file() {
        Some(cand)
    } else if let Ok(ad) = std::env::var("APPDATA") {
        let tc = format!("{ad}\\Microsoft\\Windows\\Themes\\TranscodedWallpaper");
        std::path::Path::new(&tc).is_file().then_some(tc)
    } else {
        None
    };
    if let Some(p) = picked {
        if let Ok(mut g) = LAST_STATIC_WALL.lock() {
            *g = p.clone();
        }
        let _ = reg::set_string(SAVED_WALL_KEY, "LastWallpaper", &p);
    }
}

fn fallback_static_wallpaper() -> Option<String> {
    if let Ok(g) = LAST_STATIC_WALL.lock() {
        if !g.is_empty() && std::path::Path::new(g.as_str()).is_file() {
            return Some(g.clone());
        }
    }
    if let Some(saved) = reg::get_string(SAVED_WALL_KEY, "LastWallpaper") {
        if !saved.is_empty() && std::path::Path::new(&saved).is_file() {
            return Some(saved);
        }
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        let tc = format!("{ad}\\Microsoft\\Windows\\Themes\\TranscodedWallpaper");
        if std::path::Path::new(&tc).is_file() {
            return Some(tc);
        }
    }
    if let Ok(sr) = std::env::var("SystemRoot") {
        let def = format!("{sr}\\Web\\Wallpaper\\Windows\\img0.jpg");
        if std::path::Path::new(&def).is_file() {
            return Some(def);
        }
    }
    None
}

/// Fills `j`: style, background color, and the screens with their pictures.
fn desk_wall_read(j: &mut WallJob) {
    let bg_type = reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers", "BackgroundType");
    // When Windows Personalization is set to "Solid color" (BackgroundType = 1), render the solid color directly.
    let mut path = if bg_type == Some(1) {
        String::new()
    } else {
        // AetherRS slideshow picture first (Windows' slideshow stops without Explorer: wallpaper/slideshow.rs).
        super::slideshow::slideshow_current()
            .unwrap_or_else(|| reg::get_string(DESK_KEY, "WallPaper").unwrap_or_default())
    };
    if bg_type != Some(1) && path.is_empty() {
        let mut buf = [0u16; MAX_PATH as usize];
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETDESKWALLPAPER,
                MAX_PATH,
                Some(buf.as_mut_ptr() as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok();
        if ok {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            path = from_wide(&buf[..end]);
        }
    }

    // The original file is gone or was emptied by Wallpaper Engine: use the saved wallpaper / TranscodedWallpaper /
    // Bloom.
    if path.is_empty() || !std::path::Path::new(&path).exists() {
        if let Some(fb) = fallback_static_wallpaper() {
            path = fb;
        }
    } else if !super::windows::wallapps_active() {
        if let Ok(mut g) = LAST_STATIC_WALL.lock() {
            if *g != path {
                *g = path.clone();
                let _ = reg::set_string(SAVED_WALL_KEY, "LastWallpaper", &path);
            }
        }
    }
    let mine = super::desk_picture::mine();
    if let Some(p) = &mine {
        path = p.clone();
    }
    j.see_through = super::windows::wallapps_active();
    j.style = desk_wall_style();

    let c = reg::get_string(COLORS_KEY, "Background").unwrap_or_default();
    let mut rgb = [0i32; 3];
    for (i, t) in c.split_whitespace().take(3).enumerate() {
        match t.parse::<i32>() {
            Ok(v) => rgb[i] = v,
            Err(_) => break,
        }
    }
    // Each component is cut to a byte.
    j.bg = ((rgb[0] as u8 as u32) << 16) | ((rgb[1] as u8 as u32) << 8) | (rgb[2] as u8 as u32);

    let (x, y, cx, cy) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    j.virt = RECT { left: x, top: y, right: x + cx, bottom: y + cy };
    // The slideshow and the picture of a virtual desktop are for all screens.
    let own = if mine.is_some() || super::slideshow::slideshow_current().is_some() { Own::default() } else { screen_pictures::load() };
    if j.style != 22 {
        let all = aether_core::screens::all();
        j.mon = all.iter().map(|s| (s.monitor, own.of(&all, s).unwrap_or(&path).to_string())).collect();
    }
    if j.mon.is_empty() {
        j.mon.push((j.virt, path));
    }
    j.same = j.mon.iter().all(|m| m.1 == j.mon[0].1);
}

/// Copies the visible part of the picture into the DIB, in virtual screen coordinates. `d` = (width, height, dx, dy)
/// of the scaled picture on monitor `m`.
fn wall_copy(
    src: &IWICBitmapSource,
    d: (i32, i32, i32, i32),
    m: &RECT,
    virt: &RECT,
    base: *mut u8,
    stride: i32,
) {
    let (dw, dh, dx, dy) = d;
    let mw = m.right - m.left;
    let mh = m.bottom - m.top;
    let x0 = if dx < 0 { -dx } else { 0 };
    let y0 = if dy < 0 { -dy } else { 0 };
    let x1 = dw.min(mw - dx);
    let y1 = dh.min(mh - dy);
    if x1 > x0 && y1 > y0 {
        let r = WICRect { X: x0, Y: y0, Width: x1 - x0, Height: y1 - y0 };
        let len = (stride * (r.Height - 1) + r.Width * 4) as usize;
        let off = ((m.top - virt.top + dy + y0) as isize) * (stride as isize)
            + ((m.left - virt.left + dx + x0) as isize) * 4;
        // SAFETY: x0..x1 and y0..y1 are cut to the monitor, which lies inside the bitmap of the whole desktop.
        let buf = unsafe { std::slice::from_raw_parts_mut(base.offset(off), len) };
        let _ = unsafe { src.CopyPixels(&r as *const WICRect, stride as u32, buf) };
    }
}

/// Scales the picture for the style (when needed) and copies it to one monitor. A monitor whose scaling fails is
/// skipped.
fn wall_place(
    f: &IWICImagingFactory,
    src: &IWICBitmapSource,
    sw: u32,
    sh: u32,
    style: i32,
    m: &RECT,
    virt: &RECT,
    base: *mut u8,
    stride: i32,
) {
    // The monitors may have changed since the bitmap was made; writing outside it would crash.
    if m.left < virt.left || m.top < virt.top || m.right > virt.right || m.bottom > virt.bottom {
        return;
    }
    let mw = m.right - m.left;
    let mh = m.bottom - m.top;
    let (mut dw, mut dh, mut dx, mut dy) = (0i32, 0i32, 0i32, 0i32);
    w12_wall_rect(style, sw as i32, sh as i32, mw, mh, &mut dw, &mut dh, &mut dx, &mut dy);
    if dw != sw as i32 || dh != sh as i32 {
        let Ok(scl) = (unsafe { f.CreateBitmapScaler() }) else {
            return;
        };
        if unsafe { scl.Initialize(src, dw as u32, dh as u32, WICBitmapInterpolationModeFant) }
            .is_err()
        {
            return;
        }
        wall_copy(&scl, (dw, dh, dx, dy), m, virt, base, stride);
    } else {
        wall_copy(src, (dw, dh, dx, dy), m, virt, base, stride);
    }
}

/// Puts the pictures into the DIB, each decoded once. Where a step fails, the DIB keeps the background color.
fn wall_decode(job: &WallJob, base: *mut u8, stride: i32) {
    let f: IWICImagingFactory = match unsafe {
        CoCreateInstance(&CLSID_WICImagingFactory, None::<&IUnknown>, CLSCTX_INPROC_SERVER)
    } {
        Ok(v) => v,
        Err(_) => return,
    };
    for (n, (_, path)) in job.mon.iter().enumerate() {
        if !path.is_empty() && !job.mon[..n].iter().any(|m| m.1 == *path) {
            picture_decode(&f, job, path, base, stride);
        }
    }
}

/// One picture on every screen that shows it.
fn picture_decode(f: &IWICImagingFactory, job: &WallJob, path: &str, base: *mut u8, stride: i32) {
    let wpath = to_wide_z(path);
    let Ok(dec) = (unsafe {
        f.CreateDecoderFromFilename(
            pcw(&wpath),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )
    }) else {
        return;
    };
    let Ok(fr) = (unsafe { dec.GetFrame(0) }) else {
        return;
    };
    let fsrc: &IWICBitmapSource = &fr;
    let Ok(cv) = (unsafe { f.CreateFormatConverter() }) else {
        return;
    };
    let init = unsafe {
        cv.Initialize(
            fsrc,
            &GUID_WICPixelFormat32bppBGR,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
    };
    if init.is_err() {
        return;
    }
    let (mut sw, mut sh) = (0u32, 0u32);
    if unsafe { cv.GetSize(&mut sw, &mut sh) }.is_err() || sw == 0 || sh == 0 {
        return;
    }
    let src: &IWICBitmapSource = &cv;

    if job.style == -1 {
        // Tile: the source becomes a bitmap once and is repeated from the top left of the virtual screen, or of the
        // screen when each has its own picture.
        let Ok(mem) = (unsafe { f.CreateBitmapFromSource(src, WICBitmapCacheOnLoad) }) else {
            return;
        };
        if job.same {
            wall_tile(&mem, (sw as i32, sh as i32), &job.virt, &job.virt, base, stride);
        } else {
            for (m, _) in job.mon.iter().filter(|m| m.1 == path) {
                wall_tile(&mem, (sw as i32, sh as i32), m, &job.virt, base, stride);
            }
        }
    } else {
        for (m, _) in job.mon.iter().filter(|m| m.1 == path) {
            wall_place(f, src, sw, sh, job.style, m, &job.virt, base, stride);
        }
    }
}

/// Repeats the picture over `area`.
fn wall_tile(mem: &IWICBitmapSource, (sw, sh): (i32, i32), area: &RECT, virt: &RECT, base: *mut u8, stride: i32) {
    // The monitors may have changed since the bitmap was made; writing outside it would crash.
    if area.left < virt.left || area.top < virt.top || area.right > virt.right || area.bottom > virt.bottom {
        return;
    }
    let mut y = area.top;
    while y < area.bottom {
        let mut x = area.left;
        while x < area.right {
            let r = WICRect { X: 0, Y: 0, Width: sw.min(area.right - x), Height: sh.min(area.bottom - y) };
            let len = (stride * (r.Height - 1) + r.Width * 4) as usize;
            let off = ((y - virt.top) as isize) * (stride as isize) + ((x - virt.left) as isize) * 4;
            // SAFETY: the tile is cut to `area`, which lies inside the bitmap of the whole desktop.
            let buf = unsafe { std::slice::from_raw_parts_mut(base.offset(off), len) };
            let _ = unsafe { mem.CopyPixels(&r as *const WICRect, stride as u32, buf) };
            x += sw;
        }
        y += sh;
    }
}

/// Makes a top-down 32-bit DIB as large as the virtual screen and fills it. None when it can't be made.
fn wall_render(job: &WallJob) -> Option<HBITMAP> {
    let vw = job.virt.right - job.virt.left;
    let vh = job.virt.bottom - job.virt.top;
    if vw <= 0 || vh <= 0 {
        return None;
    }
    // BITMAPINFO has no Default; it is plain data and zero is valid.
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = vw;
    bi.bmiHeader.biHeight = -vh;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    let n = (vw as usize) * (vh as usize);
    let stride = vw * 4;
    let base = bits as *mut u8;

    if job.see_through {
        // Premultiplied black at alpha 1: the live wallpaper below shows, the desktop still takes clicks.
        // SAFETY: `bits` belongs to a bitmap of `n` pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(bits as *mut u32, n) };
        px.fill(0x0100_0000);
        unsafe {
            let _ = GdiFlush();
        }
        return Some(bmp);
    }
    // First the background, then the picture, then full alpha.
    {
        // SAFETY: `bits` belongs to a bitmap of `n` pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(bits as *mut u32, n) };
        px.fill(job.bg);
    }
    wall_decode(job, base, stride);
    {
        // SAFETY: `bits` belongs to a bitmap of `n` pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(bits as *mut u32, n) };
        for p in px.iter_mut() {
            *p |= 0xFF00_0000;
        }
    }
    unsafe {
        let _ = GdiFlush();
    }
    Some(bmp)
}

/// Set once the first desktop wallpaper frame has painted; keeps initial boot paint at normal priority.
static FIRST_WALL_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The background thread: draws the wallpaper and sends the HBITMAP to the tasks window with WM_W12_WALL.
fn wall_thread(job: Box<WallJob>) {
    if FIRST_WALL_DONE.load(Ordering::Relaxed) {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
    }
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let bmp = wall_render(&job);
    // The HBITMAP is sent as an isize; the tasks window owns it in the end (desk_wall_apply).
    let lp = bmp.map(|b| b.0 as isize).unwrap_or(0);
    let tk = TK_MSG.get();
    let posted = !tk.0.is_null()
        && unsafe {
            PostMessageW(Some(tk), WM_W12_WALL, WPARAM(job.gen as u32 as usize), LPARAM(lp))
        }
        .is_ok();
    if !posted {
        if let Some(b) = bmp {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(b.0));
            }
        }
    }
    if com_ok {
        unsafe { CoUninitialize() };
    }
}

/// Starts loading the wallpaper in the background. Results of an older generation are ignored.
pub fn desk_wall_load() {
    if DESK.get().0.is_null() || TK_MSG.get().0.is_null() {
        return;
    }
    let mut job = Box::new(WallJob {
        gen: 0,
        style: 0,
        bg: 0,
        virt: ZERO_RECT,
        mon: Vec::new(),
        same: true,
        see_through: false,
    });
    desk_wall_read(&mut job);
    // the new value = the old one + 1.
    job.gen = WALL_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    // When the thread can't start, the closure and its job are dropped.
    aether_core::background::aside("wallpaper", move || wall_thread(job));
}

/// The first picture is on the screen: from now on pictures are made in the background, without hurry.
pub fn first_shown() {
    FIRST_WALL_DONE.store(true, Ordering::Relaxed);
}
