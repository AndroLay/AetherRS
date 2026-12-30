//! Drives, the Recycle Bin, recent files and pictures of a folder.

use std::ffi::c_void;
use aether_core::few::SortFew;
use crate::widget_logic as wl;
use crate::base_prelude::*;
use super::feeds::{Drive, Photo, extra, tick_now};

pub(super) fn load_drives() -> bool {
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let w = to_wide_z(&root);
        if unsafe { GetDriveTypeW(pcw(&w)) } != FIXED {
            continue; // network and card drives can hang or be empty
        }
        let (mut free, mut total) = (0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(pcw(&w), Some(&mut free), Some(&mut total), None) }.is_ok() && total > 0 {
            out.push(Drive { name: root[..2].to_string(), free, total });
        }
    }
    let mut e = extra();
    // Free space moves all the time: only a change you could see counts.
    let same = e.drives.len() == out.len()
        && e.drives.iter().zip(&out).all(|(a, b)| a.name == b.name && a.total == b.total && wl::size_text(a.free) == wl::size_text(b.free));
    e.drives = out;
    !same
}

pub(super) fn load_bin() -> bool {
    use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let mut q = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    let got = unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut q) }.is_ok();
    let new = got.then_some((q.i64NumItems.max(0) as u64, q.i64Size.max(0) as u64));
    let mut e = extra();
    let changed = e.bin != new;
    e.bin = new;
    changed
}

pub(super) fn load_recents() -> bool {
    let mut list: Vec<(std::time::SystemTime, String, String)> = Vec::new();
    if let Ok(ad) = std::env::var("APPDATA") {
        if let Ok(rd) = std::fs::read_dir(format!("{ad}\\Microsoft\\Windows\\Recent")) {
            for f in rd.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                let Some(stem) = name.strip_suffix(".lnk") else { continue };
                // Files keep their extension in the shortcut's name; entries without one are folders and links.
                if !stem.contains('.') || stem.starts_with("ms-") || stem.contains("http") {
                    continue;
                }
                if let Ok(t) = f.metadata().and_then(|m| m.modified()) {
                    list.push((t, stem.to_string(), f.path().to_string_lossy().into_owned()));
                }
            }
        }
    }
    list.sort_few_by(|a, b| b.0.cmp(&a.0));
    let new: Vec<(String, String)> = list.into_iter().take(10).map(|(_, n, p)| (n, p)).collect();
    let mut e = extra();
    let changed = e.recents != new;
    e.recents = new;
    changed
}

/// `[widgets] photos`, or the user's Pictures folder.
pub(super) fn photo_folder() -> String {
    let set = crate::core_c1::ini_string("widgets", "photos", "", 260);
    if !set.trim().is_empty() && std::path::Path::new(set.trim()).is_dir() {
        return set.trim().to_string();
    }
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Pictures)
}

pub(super) fn known_folder(id: &windows::core::GUID) -> String {
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY: the returned string is copied, then freed.
    unsafe {
        let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) else { return String::new() };
        let s = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

/// Pick another picture (never the same one twice in a row) and load it through the shell's thumbnail service,
/// which knows about rotation and HEIC.
pub(super) fn load_photo(folder: &str) -> bool {
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};
    let mut files: Vec<String> = Vec::new();
    let mut dirs = vec![(std::path::PathBuf::from(folder), 0)];
    let mut seen = 0;
    while let Some((d, depth)) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for f in rd.flatten() {
            seen += 1;
            if seen > 4000 {
                dirs.clear();
                break;
            }
            let Ok(ft) = f.file_type() else { continue };
            let p = f.path();
            if ft.is_dir() {
                let skip = f.file_name().to_string_lossy().to_ascii_lowercase().contains("screenshot");
                if depth < 2 && !skip {
                    dirs.push((p, depth + 1));
                }
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["jpg", "jpeg", "png", "webp", "heic"].iter().any(|x| e.eq_ignore_ascii_case(x))
            }) {
                // Online-only OneDrive files would be downloaded just to be shown: skip them.
                use std::os::windows::fs::MetadataExt;
                if f.metadata().is_ok_and(|m| m.file_attributes() & 0x0044_1000 == 0) {
                    files.push(p.to_string_lossy().into_owned());
                }
            }
        }
    }
    let last = extra().photo.path.clone();
    if files.len() > 1 {
        files.retain(|f| *f != last);
    }
    if files.is_empty() {
        let mut e = extra();
        return !std::mem::replace(&mut e.photo_none, true);
    }
    let start = (tick_now() as usize).wrapping_mul(2_654_435_761) >> 7;
    for i in 0..files.len().min(4) {
        let path = &files[(start + i * 7) % files.len()];
        let wide = to_wide_z(path);
        // SAFETY: `wide` outlives the call; the bitmap is freed after its pixels are copied.
        let hb = unsafe {
            SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(pcw(&wide), None)
                .and_then(|f| f.GetImage(SIZE { cx: 640, cy: 640 }, SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY))
        };
        let Ok(hb) = hb else { continue };
        let got = bitmap_pixels(hb);
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hb.0));
        }
        if let Some((w, h, px)) = got {
            let mut e = extra();
            let serial = e.photo.serial.wrapping_add(1);
            e.photo = Photo { path: path.clone(), w, h, px, serial };
            e.photo_none = false;
            return true;
        }
    }
    let mut e = extra();
    let shown = e.photo.w > 0;
    !shown && !std::mem::replace(&mut e.photo_none, true)
}

fn bitmap_pixels(hb: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Gdi::{GetDIBits, GetObjectW, BITMAP};
    let mut bm = BITMAP::default();
    // SAFETY: valid bitmap handle; the buffer is sized for 32-bit rows.
    unsafe {
        if GetObjectW(HGDIOBJ(hb.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
            return None;
        }
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let n = GetDIBits(dc, hb, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n == 0 {
            return None;
        }
        for p in px.chunks_exact_mut(4) {
            p[3] = 255; // photos are opaque
        }
        Some((w as u32, h as u32, px))
    }
}
