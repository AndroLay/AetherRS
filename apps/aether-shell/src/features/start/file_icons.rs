//! The icons of files in the results, one per ending, also used where a program is shown by its path.

use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SHGetImageList, SHIL_EXTRALARGE, SHIL_LARGE,
};
use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
use aether_shell_rt::icons::{Icon, icon_free, icon_from_hicon};
use aether_shell_rt::prelude::*;
use super::file_rows::FileKind;

const FS_FOLDER_SLOT: usize = 32; // the folder icon's slot
const FS_ICON_SLOTS: usize = 33; // 32 extensions + the folder

/// Icon slots (UI only).
static FS_ICON: SyncCell<RefCell<Vec<Icon>>> = SyncCell::new(RefCell::new(Vec::new()));
static FS_ICON_USED: SyncCell<RefCell<Vec<bool>>> = SyncCell::new(RefCell::new(Vec::new()));
static FS_ICON_KEY: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));
static FS_ICON_PX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// Makes the 33 icon slots when they don't exist yet.
fn fs_icon_ensure() {
    {
        let mut v = FS_ICON.borrow_mut();
        if v.len() != FS_ICON_SLOTS {
            v.clear();
            v.resize_with(FS_ICON_SLOTS, Icon::default);
        }
    }
    {
        let mut u = FS_ICON_USED.borrow_mut();
        if u.len() != FS_ICON_SLOTS {
            u.clear();
            u.resize(FS_ICON_SLOTS, false);
        }
    }
    {
        let mut k = FS_ICON_KEY.borrow_mut();
        if k.len() != FS_ICON_SLOTS {
            k.clear();
            k.resize(FS_ICON_SLOTS, String::new());
        }
    }
}

/// ASCII A-Z to a-z, for ".lnk" and extension keys.
fn fs_ascii_lower(c: u16) -> u16 {
    if (u16::from(b'A')..=u16::from(b'Z')).contains(&c) {
        c + 32
    } else {
        c
    }
}

/// The icon key = the extension after the last dot (a separator starts over), A-Z to a-z, at most 15 units. Empty
/// without an extension.
fn fs_ext_key(path: &[u16]) -> String {
    let mut dot: Option<usize> = None;
    for (i, &c) in path.iter().enumerate() {
        if c == u16::from(b'\\') || c == u16::from(b'/') {
            dot = None; // a dot before a separator is not an extension
        } else if c == u16::from(b'.') {
            dot = Some(i);
        }
    }
    let mut key: Vec<u16> = Vec::new();
    if let Some(d) = dot {
        for &c in path[d + 1..].iter().take(15) {
            if c == 0 {
                break; // stop at a NUL
            }
            key.push(fs_ascii_lower(c));
        }
    }
    String::from_utf16_lossy(&key)
}

/// The system's icon for an extension (or folder) at px. Only attributes are used, so the file doesn't have to exist.
/// px <= 32 uses the 32 px image list, otherwise the 48 px one.
fn fs_icon_src(path: &str, folder: bool, px: i32) -> Option<IWICBitmapSource> {
    // SAFETY: SHFILEINFOW only holds integers and arrays, so all zero bits are valid.
    let mut sfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let wide = to_wide_z(path);
    let attr = if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    // SAFETY: wide lives during the call; sfi is a valid output buffer.
    let got = unsafe {
        SHGetFileInfoW(
            pcw(&wide),
            attr,
            Some(&mut sfi as *mut SHFILEINFOW),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if got == 0 {
        return None;
    }
    let list: i32 = if px <= 32 { SHIL_LARGE as i32 } else { SHIL_EXTRALARGE as i32 };
    // SAFETY: SHGetImageList gives an IImageList with a reference of ours; dropping it releases that.
    let il: IImageList = unsafe { SHGetImageList::<IImageList>(list) }.ok()?;
    // SAFETY: il is valid; SHGetFileInfoW filled in sfi.iIcon above.
    let hi = unsafe { il.GetIcon(sfi.iIcon, ILD_TRANSPARENT.0) }.ok()?;
    if hi.0.is_null() {
        return None;
    }
    let src = icon_from_hicon(hi, px);
    // SAFETY: hi was made by GetIcon and is no longer used; IconFromHICON doesn't destroy it.
    let _ = unsafe { DestroyIcon(hi) };
    src
}

/// The icon of one result. Folders use FS_FOLDER_SLOT; files use one slot per extension (32 slots). Entries of Recent
/// use their target's extension (without ".lnk"). None when there is no icon or no slot is free; the caller then
/// draws a generic one. UI thread only.
pub fn fs_icon(path: &str, kind: FileKind, px: i32) -> Option<IWICBitmapSource> {
    fs_icon_ensure();
    if px != FS_ICON_PX.get() {
        fs_icon_free_all();
        FS_ICON_PX.set(px);
    }
    let mut units: Vec<u16> = path.encode_utf16().collect();
    if kind == FileKind::Recent && units.len() >= 4 {
        let lnk: Vec<u16> = ".lnk".encode_utf16().collect();
        let start = units.len() - 4;
        let is_lnk = units[start..]
            .iter()
            .zip(lnk.iter())
            .all(|(&a, &b)| fs_ascii_lower(a) == b);
        if is_lnk {
            units.truncate(start);
        }
    }
    let full = String::from_utf16_lossy(&units);
    if kind == FileKind::Folder {
        let mut icon = FS_ICON.borrow_mut();
        let mut used = FS_ICON_USED.borrow_mut();
        let mut keys = FS_ICON_KEY.borrow_mut();
        if !used[FS_FOLDER_SLOT] {
            used[FS_FOLDER_SLOT] = true;
            keys[FS_FOLDER_SLOT].clear();
            icon[FS_FOLDER_SLOT] = Icon::default();
            icon[FS_FOLDER_SLOT].src = fs_icon_src(&full, true, px);
        }
        return icon[FS_FOLDER_SLOT].src.clone();
    }
    let key = fs_ext_key(&units);
    let mut icon = FS_ICON.borrow_mut();
    let mut used = FS_ICON_USED.borrow_mut();
    let mut keys = FS_ICON_KEY.borrow_mut();
    for i in 0..FS_FOLDER_SLOT {
        if used[i] && keys[i] == key {
            // a missing icon is remembered too, so that it isn't tried again
            return icon[i].src.clone();
        }
    }
    for i in 0..FS_FOLDER_SLOT {
        if used[i] {
            continue;
        }
        used[i] = true;
        keys[i] = key;
        icon[i] = Icon::default();
        icon[i].src = fs_icon_src(&full, false, px);
        return icon[i].src.clone();
    }
    None // no slot is free: use the generic icon
}

/// Frees all icons, when Start closes or when the icon size changes.
pub fn fs_icon_free_all() {
    let mut icon = FS_ICON.borrow_mut();
    let mut used = FS_ICON_USED.borrow_mut();
    let mut keys = FS_ICON_KEY.borrow_mut();
    let n = icon.len().min(used.len()).min(keys.len());
    for i in 0..n {
        if used[i] {
            icon_free(&mut icon[i]);
        }
        icon[i] = Icon::default();
        used[i] = false;
        keys[i].clear();
    }
    FS_ICON_PX.set(0);
}
