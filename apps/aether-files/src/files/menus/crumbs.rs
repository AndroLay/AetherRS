//! The arrow between two crumbs: the folders beside the one that is open.

use std::ffi::c_void;

use windows::Win32::Foundation::{RECT, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP, HGDIOBJ};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::System::SystemServices::{SFGAO_FOLDER, SFGAO_HIDDEN, SFGAO_STREAM};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, IShellItemImageFactory,
    SHCreateItemFromIDList, SHGetIDListFromObject, SIGDN_NORMALDISPLAY, SIIGBF_ICONONLY,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, MENUITEMINFOW, MF_STRING, MIIM_BITMAP, SetMenuItemInfoW, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_TOPALIGN, TrackPopupMenu,
};
use windows::core::{Interface, PCWSTR};

use aether_core::few::SortFew;
use crate::files::menus::popup::screen_pt;
use crate::files::nav::browse::fm_browse;
use crate::files::state::FmWin;
use crate::files::win::{fm_active, free_pidl};

/// PIDL of breadcrumb segment `k` (-1 = Desktop root). The caller frees it with free_pidl.
fn crumb_pidl(w: &mut FmWin, k: i32) -> *mut ITEMIDLIST {
    let n = w.crumbs.len() as i32;
    let Some(t) = fm_active(w) else { return std::ptr::null_mut() };
    if t.cur.is_null() {
        return std::ptr::null_mut();
    }
    let p = unsafe { windows::Win32::UI::Shell::ILClone(t.cur) };
    if p.is_null() {
        return p;
    }
    for _ in 0..(n - 1 - k).max(0) {
        if !unsafe { windows::Win32::UI::Shell::ILRemoveLastID(Some(p)) }.as_bool() {
            break;
        }
    }
    p
}

fn item_name(it: &IShellItem) -> Vec<u16> {
    match unsafe { it.GetDisplayName(SIGDN_NORMALDISPLAY) } {
        Ok(s) => {
            let v = unsafe { s.as_wide() }.to_vec();
            unsafe { CoTaskMemFree(Some(s.0 as *const c_void)) };
            v
        }
        Err(_) => Vec::new(),
    }
}

fn item_icon(it: &IShellItem, px: i32) -> HBITMAP {
    let bmp = match it.cast::<IShellItemImageFactory>() {
        Ok(f) => unsafe { f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY) }.unwrap_or_default(),
        Err(_) => HBITMAP::default(),
    };
    if !bmp.is_invalid() {
        menu_bmp_premultiply(bmp);
    }
    bmp
}

/// Win32 menus draw `hbmpItem` as premultiplied BGRA. Shell image factories may hand back straight alpha
/// (dark halos) or no alpha at all (black box around the glyph), so fix the DIB in place.
pub(crate) fn menu_bmp_premultiply(bmp: HBITMAP) {
    use windows::Win32::Graphics::Gdi::{GetObjectW, DIBSECTION};
    let mut ds = DIBSECTION::default();
    let sz = std::mem::size_of::<DIBSECTION>() as i32;
    // SAFETY: ds is a local DIBSECTION; GetObjectW writes at most sz bytes.
    let got = unsafe { GetObjectW(HGDIOBJ(bmp.0), sz, Some(&mut ds as *mut DIBSECTION as *mut c_void)) };
    if got != sz || ds.dsBm.bmBitsPixel != 32 || ds.dsBm.bmBits.is_null() {
        return;
    }
    let n = (ds.dsBm.bmWidth.max(0) as usize).saturating_mul(ds.dsBm.bmHeight.unsigned_abs() as usize);
    // SAFETY: a 32-bpp DIB section holds width*height u32 pixels at bmBits.
    let px = unsafe { std::slice::from_raw_parts_mut(ds.dsBm.bmBits as *mut u32, n) };
    if !px.iter().any(|&p| (p >> 24) != 0) {
        for p in px.iter_mut() {
            if *p & 0x00FF_FFFF != 0 {
                *p |= 0xFF00_0000;
            }
        }
        return;
    }
    let straight = px.iter().any(|&p| {
        let a = p >> 24;
        ((p >> 16) & 0xFF) > a || ((p >> 8) & 0xFF) > a || (p & 0xFF) > a
    });
    if straight {
        for p in px.iter_mut() {
            let a = *p >> 24;
            let r = (((*p >> 16) & 0xFF) * a + 127) / 255;
            let g = (((*p >> 8) & 0xFF) * a + 127) / 255;
            let b = ((*p & 0xFF) * a + 127) / 255;
            *p = (a << 24) | (r << 16) | (g << 8) | b;
        }
    }
}

/// Click on the chevron after segment `k`: list that segment's subfolders (max. 64), pick one to open.
pub(crate) fn chevron_menu(w: &mut FmWin, k: i32, anchor: RECT) {
    let parent = crumb_pidl(w, k);
    if parent.is_null() {
        return;
    }
    let item: Option<IShellItem> = unsafe { SHCreateItemFromIDList(parent) }.ok();
    free_pidl(parent);
    let Some(item) = item else { return };
    let Ok(en) = (unsafe { item.BindToHandler::<_, IEnumShellItems>(None::<&IBindCtx>, &BHID_EnumItems) }) else {
        return;
    };
    let mut kids: Vec<(Vec<u16>, IShellItem)> = Vec::new();
    loop {
        let mut one = [None];
        let mut got = 0u32;
        if unsafe { en.Next(&mut one, Some(&mut got)) }.is_err() || got == 0 {
            break;
        }
        let Some(c) = one[0].take() else { break };
        let mask = SFGAO_FOLDER | SFGAO_HIDDEN | SFGAO_STREAM;
        let a = unsafe { c.GetAttributes(mask) }.unwrap_or_default();
        // Folders only; zip files (folder + stream) and hidden items are skipped, like the Explorer dropdown.
        if a.0 & SFGAO_FOLDER.0 == 0 || a.0 & SFGAO_STREAM.0 != 0 || a.0 & SFGAO_HIDDEN.0 != 0 {
            continue;
        }
        kids.push((item_name(&c), c));
        if kids.len() >= 64 {
            break;
        }
    }
    if kids.is_empty() {
        return;
    }
    // Normal folders are sorted like Explorer (case-insensitive); the Desktop root keeps the shell order.
    if k >= 0 {
        kids.sort_few_by_key(|(n, _)| String::from_utf16_lossy(n).to_lowercase());
    }
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(w.h) } as i32;
    let icon_px = 16 * dpi.max(96) / 96;
    let mut bmps: Vec<HBITMAP> = Vec::new();
    for (i, (name, it)) in kids.iter().enumerate() {
        let mut s = name.clone();
        s.push(0);
        let _ = unsafe { crate::lang::AppendMenuW(menu, MF_STRING, i + 1, PCWSTR(s.as_ptr())) };
        let bmp = item_icon(it, icon_px);
        if !bmp.is_invalid() {
            let mii = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_BITMAP,
                hbmpItem: bmp,
                ..Default::default()
            };
            let _ = unsafe { SetMenuItemInfoW(menu, (i + 1) as u32, false, &mii) };
            bmps.push(bmp);
        }
    }
    let pt = screen_pt(w.h, anchor.left, anchor.bottom);
    let id = unsafe { TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN, pt.x, pt.y, None, w.h, None) }.0;
    let _ = unsafe { DestroyMenu(menu) };
    for b in bmps {
        let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
    }
    if id > 0 {
        if let Some((_, it)) = kids.get((id - 1) as usize) {
            if let Ok(p) = unsafe { SHGetIDListFromObject(it) } {
                if let Some(t) = fm_active(w) {
                    let _ = fm_browse(t, p);
                }
                free_pidl(p);
            }
        }
    }
}
