//! The theme pack in use (`[shell] pack`, crate::themepack): its icons and pointers.
//!
//! Nothing of it is written into Windows. The pointers are lent to Windows until signing out (`SetSystemCursor`), and
//! come back at once when the pack is given up, when AetherRS ends, or when Windows loads its own again.

use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use aether_shell_rt::prefs::ini_string;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::reload_icons;
use aether_shell_rt::theme::LIGHT;
use crate::themepack as tp;

/// Set while pointers are lent, so that a shell that ended without a word is tidied up after.
const LENT: &str = "PointersLent";

static NOW_ICONS: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static NOW_CURSORS: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static NOW_FRAME: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// `[shell] ownicons` goes up whenever the user chose an icon for a program or took it back.
static NOW_OWN: AtomicI32 = AtomicI32::new(0);

fn themes() -> PathBuf {
    crate::log::exe_dir().join("themes")
}

fn folder(name: &str) -> Option<PathBuf> {
    tp::folder_of(&themes(), name)
}

/// Active uniform fallback icon frame mode (`0=Off, 1=Squircle, 2=Rounded, 3=Circle`).
fn frame_mode() -> i32 {
    aether_shell_rt::prefs::ICON_FRAME.get().clamp(0, 3)
}

/// Read `[shell] iconpack`, `[shell] cursorpack`, `[shell] pack`, and `[shell] iconframe`.
/// Supports P1 per-part selection: icons and pointers may come from different packs!
pub fn reload_only() -> bool {
    let base = ini_string("shell", "pack", "", 80).trim().to_string();
    let raw_i = ini_string("shell", "iconpack", "", 80).trim().to_string();
    let raw_c = ini_string("shell", "cursorpack", "", 80).trim().to_string();
    let want_i = if raw_i.eq_ignore_ascii_case("none") {
        String::new()
    } else if !raw_i.is_empty() {
        raw_i
    } else {
        base.clone()
    };
    let want_c = if raw_c.eq_ignore_ascii_case("none") {
        String::new()
    } else if !raw_c.is_empty() {
        raw_c
    } else {
        base
    };
    let dir_i = folder(&want_i);
    let dir_c = folder(&want_c);
    let name_i = if dir_i.is_some() { want_i } else { String::new() };
    let name_c = if dir_c.is_some() { want_c } else { String::new() };
    let frame = frame_mode();

    let own = aether_shell_rt::prefs::ini_int("shell", "ownicons", 0);
    let own_changed = NOW_OWN.swap(own, Ordering::Relaxed) != own;
    let icons_changed = own_changed || *NOW_ICONS.borrow() != name_i || NOW_FRAME.get() != frame;
    let cursors_changed = *NOW_CURSORS.borrow() != name_c;

    if icons_changed {
        *NOW_ICONS.borrow_mut() = name_i;
        NOW_FRAME.set(frame);
        tp::use_icons(dir_i.as_deref(), &themes());
    }
    if cursors_changed {
        let had = !NOW_CURSORS.replace(name_c).is_empty();
        if had {
            give_back();
        }
        lend();
    } else if NOW_CURSORS.borrow().is_empty() && crate::reg::our_dword(LENT) != 0 {
        give_back();
    }
    icons_changed || cursors_changed
}

/// Read the setting again. Also the start.
pub fn reload() {
    if reload_only() {
        reload_icons();
        crate::shell::hooks::invalidate_pills(true, true);
    }
}

/// Windows loaded its own pointers again (another scheme, another scale): lend ours once more.
pub fn pointers_again() {
    lend();
}

fn lend() {
    let Some(dir) = folder(&NOW_CURSORS.borrow()) else { return };
    let mut n = 0;
    for (id, file) in tp::pointers(&dir) {
        // The file was checked when the pack was opened, but somebody may have changed it since.
        let whole = std::fs::read(&file).is_ok_and(|b| if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("ani")) { tp::is_animated(&b) } else { tp::is_cursor(&b) });
        if !whole {
            continue;
        }
        let w = to_wide_z(&file.to_string_lossy());
        // SAFETY: the path ends with a zero; Windows owns the pointer after SetSystemCursor and frees it.
        unsafe {
            if let Ok(c) = LoadImageW(None, pcw(&w), IMAGE_CURSOR, 0, 0, LR_LOADFROMFILE | LR_DEFAULTSIZE) {
                n += i32::from(SetSystemCursor(HCURSOR(c.0), SYSTEM_CURSOR_ID(id)).is_ok());
            }
        }
    }
    if n > 0 {
        crate::reg::set_our_dword(LENT, 1);
    }
}

fn give_back() {
    // SAFETY: no parameters: Windows loads the user's own pointers.
    let _ = unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    crate::reg::set_our_dword(LENT, 0);
}

pub fn stop() {
    if crate::reg::our_dword(LENT) != 0 {
        give_back();
    }
}

/// The picture of the pack for a program, `size` pixels wide. Works on every thread that uses COM.
pub fn icon(what: &str, size: i32) -> Option<IWICBitmapSource> {
    let file = tp::icon_for(what)?;
    if !std::fs::read(&file).is_ok_and(|b| tp::is_icon(&b)) {
        return None;
    }
    let px = size.max(1) as u32;
    // SAFETY: COM objects made and used here; the texts live for the calls.
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let d = f.CreateDecoderFromFilename(&windows::core::HSTRING::from(file.as_path()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(&d.GetFrame(0).ok()?, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let s = f.CreateBitmapScaler().ok()?;
        s.Initialize(&c, px, px, WICBitmapInterpolationModeFant).ok()?;
        // A copy in memory: the file is free again, and can be deleted with its pack.
        let b = f.CreateBitmapFromSource(&s, windows::Win32::Graphics::Imaging::WICBitmapCacheOnLoad).ok()?;
        windows::core::Interface::cast(&b).ok()
    }
}

/// P3: Wrap a native application icon inside a uniform translucent frame (squircle, rounded tile,
/// or circle) when the active icon pack does not ship an icon for that app.
pub fn frame_fallback(src: IWICBitmapSource, size: i32) -> IWICBitmapSource {
    let mode = frame_mode();
    if mode == 0 || size < 12 {
        return src;
    }
    let side = size.clamp(16, 128) as u32;
    let inner = ((side as f32 * 0.72).round() as u32).clamp(10, side);
    let off = (side - inner) / 2;
    let light = LIGHT.get();
    // SAFETY: WIC objects live strictly inside this scope.
    let framed: Option<IWICBitmapSource> = (|| -> Option<IWICBitmapSource> {
        unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let conv = f.CreateFormatConverter().ok()?;
            conv.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            let sc = f.CreateBitmapScaler().ok()?;
            sc.Initialize(&conv, inner, inner, WICBitmapInterpolationModeFant).ok()?;
            let mut fg = vec![0u8; (inner * inner * 4) as usize];
            sc.CopyPixels(std::ptr::null(), inner * 4, &mut fg).ok()?;

            let mut out = vec![0u8; (side * side * 4) as usize];
            let half = side as f32 * 0.5;
            let rad = match mode {
                3 => half - 1.0,
                2 => side as f32 * 0.20,
                _ => side as f32 * 0.28,
            };
            let (bg_r, bg_g, bg_b, bg_a) = if light { (246.0f32, 248.0, 252.0, 0.86) } else { (34.0, 38.0, 48.0, 0.84) };
            let (rim_r, rim_g, rim_b, rim_a) = if light { (0.0f32, 0.0, 0.0, 0.14) } else { (255.0, 255.0, 255.0, 0.18) };
            for y in 0..side {
                for x in 0..side {
                    let px = x as f32 + 0.5 - half;
                    let py = y as f32 + 0.5 - half;
                    let bx = (half - 1.0 - rad).max(0.0);
                    let qx = px.abs() - bx;
                    let qy = py.abs() - bx;
                    let d = (qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)) - rad;
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov <= 0.001 {
                        continue;
                    }
                    let is_rim = d > -1.3;
                    let (mut r, mut g, mut b, mut a) = if is_rim {
                        let ra = rim_a * cov;
                        let ba = bg_a * cov * (1.0 - ra);
                        (rim_r * ra + bg_r * ba, rim_g * ra + bg_g * ba, rim_b * ra + bg_b * ba, ra + ba)
                    } else {
                        let ba = bg_a * cov;
                        (bg_r * ba, bg_g * ba, bg_b * ba, ba)
                    };
                    if x >= off && x < off + inner && y >= off && y < off + inner {
                        let idx = (((y - off) * inner + (x - off)) * 4) as usize;
                        let fb = fg[idx] as f32;
                        let fg_g = fg[idx + 1] as f32;
                        let fr = fg[idx + 2] as f32;
                        let fa = fg[idx + 3] as f32 / 255.0;
                        // Premultiplied Porter-Duff source-over
                        r = fr + r * (1.0 - fa);
                        g = fg_g + g * (1.0 - fa);
                        b = fb + b * (1.0 - fa);
                        a = fa + a * (1.0 - fa);
                    }
                    let oidx = ((y * side + x) * 4) as usize;
                    out[oidx] = b.clamp(0.0, 255.0) as u8;
                    out[oidx + 1] = g.clamp(0.0, 255.0) as u8;
                    out[oidx + 2] = r.clamp(0.0, 255.0) as u8;
                    out[oidx + 3] = (a * 255.0).clamp(0.0, 255.0) as u8;
                }
            }
            let bmp = f.CreateBitmapFromMemory(side, side, &GUID_WICPixelFormat32bppPBGRA, side * 4, &out).ok()?;
            windows::core::Interface::cast(&bmp).ok()
        }
    })();
    framed.unwrap_or(src)
}
