//! The theme pack in use (`[shell] pack`, crate::themepack): its icons and pointers.
//!
//! Nothing of it is written into Windows. The pointers are lent to Windows until signing out (`SetSystemCursor`), and
//! come back at once when the pack is given up, when AetherRS ends, or when Windows loads its own again.

use super::prelude::*;
use crate::themepack as tp;
use std::path::PathBuf;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Set while pointers are lent, so that a shell that ended without a word is tidied up after.
const LENT: &str = "PointersLent";

static NOW: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));

fn folder(name: &str) -> Option<PathBuf> {
    tp::folder_of(&crate::log::exe_dir().join("themes"), name)
}

/// Read the setting again without triggering `reload_icons()` itself. Returns true when the active pack changed.
pub fn reload_only() -> bool {
    let name = ini_string("shell", "pack", "", 80);
    let dir = folder(name.trim());
    let name = if dir.is_some() { name.trim().to_string() } else { String::new() };
    if *NOW.borrow() == name {
        if name.is_empty() && crate::reg::our_dword(LENT) != 0 {
            give_back();
        }
        return false;
    }
    let had = !NOW.replace(name).is_empty();
    tp::use_icons(dir.as_deref());
    if had {
        give_back();
    }
    lend();
    true
}

/// Read the setting again. Also the start.
pub fn reload() {
    if reload_only() {
        reload_icons();
        invalidate_pills(true, true);
    }
}

/// Windows loaded its own pointers again (another scheme, another scale): lend ours once more.
pub fn pointers_again() {
    lend();
}

fn lend() {
    let Some(dir) = folder(&NOW.borrow()) else { return };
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
