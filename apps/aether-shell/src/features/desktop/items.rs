//! What is on the desktop: the shell's Desktop namespace (the user's and the public Desktop together). Names follow the
//! setting that hides extensions; system icons follow "Desktop icon settings" (HideDesktopIcons\NewStartPanel).

use std::ffi::c_void;
use std::mem::zeroed;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_PublicDesktop, IEnumIDList, ILFree, IShellFolder, KF_FLAG_DEFAULT, SHGDNF,
    SHGetDesktopFolder, SHGetKnownFolderPath, StrCmpLogicalW, StrRetToStrW,
};
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use aether_core::few::SortFew;
use aether_shell_rt::prelude::*;
use super::icons::desk_icons_hidden;
use super::state::{SFGAO_FILESYSTEM, SFGAO_FOLDER, SFGAO_LINK, SFGAO_STREAM, desk_hwnd};

pub(super) const RECYCLE_CLSID: &str = "{645FF040-5081-101B-9F08-00AA002F954E}";
/// Most icons, so that the grid doesn't run far off the screen.
const MAX_ICONS: usize = 400;
// SHGDN_*
const SHGDN_NORMAL: u32 = 0;
pub(super) const SHGDN_INFOLDER: u32 = 1;
pub(super) const SHGDN_FOREDITING: u32 = 0x1000;
const SHGDN_FORPARSING: u32 = 0x8000;
// SHCONTF_*
const SHCONTF_FOLDERS: u32 = 0x20;
const SHCONTF_NONFOLDERS: u32 = 0x40;

pub(super) fn desktop_folder() -> Option<IShellFolder> {
    // SAFETY: only needs COM on this thread (RoInitialize in w_win_main).
    unsafe { SHGetDesktopFolder() }.ok()
}

pub(super) fn display_name(sf: &IShellFolder, pidl: *const ITEMIDLIST, flags: u32) -> String {
    let mut sr: STRRET = unsafe { zeroed() };
    // SAFETY: pidl belongs to the caller and lives during the call; the string is freed with CoTaskMemFree.
    unsafe {
        if sf.GetDisplayNameOf(pidl, SHGDNF(flags), &mut sr).is_err() {
            return String::new();
        }
        let mut p = PWSTR::null();
        if StrRetToStrW(&mut sr, Some(pidl), &mut p).is_err() || p.is_null() {
            return String::new();
        }
        let s = from_pcwstr(p.0);
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

fn known_folder_path(id: &GUID) -> Option<String> {
    // SAFETY: the string is freed with CoTaskMemFree.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = from_pcwstr(p.0);
        CoTaskMemFree(Some(p.0 as *const c_void));
        (!s.is_empty()).then_some(s)
    }
}

pub(super) fn user_desktop_dir() -> String {
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)
            .ok()
            .map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const c_void));
                s
            })
            .unwrap_or_default()
    }
}

fn desktop_dirs() -> Vec<String> {
    [&FOLDERID_Desktop, &FOLDERID_PublicDesktop]
        .into_iter()
        .filter_map(known_folder_path)
        .map(|s| s.trim_end_matches('\\').to_lowercase())
        .collect()
}

/// A virtual icon is shown when HideDesktopIcons\NewStartPanel\{CLSID} = 0. Without a value only the Recycle Bin is
/// shown (the Windows default).
fn virtual_visible(clsid: &str) -> bool {
    let k = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\HideDesktopIcons\\NewStartPanel";
    match reg::get_dword(k, clsid) {
        Some(v) => v == 0,
        None => clsid.eq_ignore_ascii_case(RECYCLE_CLSID),
    }
}

/// Says once that some items have no icon, not again at every change on the desktop.
fn tell_left_out(n: usize) {
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if SAID.swap(n > 0, std::sync::atomic::Ordering::Relaxed) || n == 0 {
        return;
    }
    log(&format!("desk: {n} items have no icon, the limit is {MAX_ICONS}"));
    let text = crate::lang::tr("The desktop has room for 400 icons. {} more are in the Desktop folder").replace("{}", &n.to_string());
    crate::shell::toast::toast_from_thread(text, 0xE7BA);
}

/// Lists the Desktop's items by Explorer's rules. Gives (label, path, pidl owned by the caller, attributes).
pub(super) fn enumerate() -> Vec<(String, String, *mut ITEMIDLIST, u32)> {
    let mut out = Vec::new();
    if desk_icons_hidden() {
        return out;
    }
    let Some(sf) = desktop_folder() else { return out };
    let dirs = desktop_dirs();
    let mut en: Option<IEnumIDList> = None;
    // SAFETY: the shell fills in en; the owner HWND may be null.
    let hr = unsafe { sf.EnumObjects(desk_hwnd(), SHCONTF_FOLDERS | SHCONTF_NONFOLDERS, &mut en) };
    let Some(en) = en.filter(|_| hr.is_ok()) else { return out };
    let mut left_out = 0;
    loop {
        let mut one: [*mut ITEMIDLIST; 1] = [std::ptr::null_mut()];
        let mut got = 0u32;
        // SAFETY: one slot; the caller owns the pidl.
        if unsafe { en.Next(&mut one, Some(&mut got)) } != S_OK || got == 0 || one[0].is_null() {
            break;
        }
        let pidl = one[0];
        let path = display_name(&sf, pidl, SHGDN_FORPARSING);
        let keep = if let Some(rest) = path.strip_prefix("::") {
            virtual_visible(rest)
        } else {
            let parent = path.rsplit_once('\\').map(|(p, _)| p.to_lowercase()).unwrap_or_default();
            dirs.contains(&parent)
        };
        if !keep || out.len() >= MAX_ICONS {
            left_out += usize::from(keep);
            // SAFETY: the pidl is ours and no longer used.
            unsafe { ILFree(Some(pidl)) };
            continue;
        }
        let mut attrs: u32 = SFGAO_FOLDER | SFGAO_STREAM | SFGAO_LINK | SFGAO_FILESYSTEM;
        let arr = [pidl as *const ITEMIDLIST];
        // SAFETY: one child pidl of this folder.
        if unsafe { sf.GetAttributesOf(&arr, &mut attrs) }.is_err() {
            attrs = 0;
        }
        let label = display_name(&sf, pidl, SHGDN_NORMAL);
        out.push((label, path, pidl, attrs));
    }
    tell_left_out(left_out);
    // System icons first (like Explorer), then by name.
    out.sort_few_by(|a, b| {
        let va = a.1.starts_with("::");
        let vb = b.1.starts_with("::");
        vb.cmp(&va).then_with(|| {
            let wa = to_wide_z(&a.0);
            let wb = to_wide_z(&b.0);
            // SAFETY: two strings with NUL that live during the call.
            unsafe { StrCmpLogicalW(pcw(&wa), pcw(&wb)) }.cmp(&0)
        })
    });
    out
}
