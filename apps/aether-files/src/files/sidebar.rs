//! Windows Explorer-style expandable navigation tree sidebar with Dolphin-style disk usage bars,
//! OneDrive integration, live USB/MTP connected devices (phones, flashdrives), and a draggable
//! right-edge resize splitter.
//!
//! Works 100% standalone without AetherRS shell or explorer.exe, using minimal memory.

use aether_core::few::SortFew;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FillRect, GetStockObject, IntersectClipRect, InvalidateRect, LineTo,
    MoveToEx, RestoreDC, RoundRect, SaveDC, ScreenToClient, SelectObject, SetBkMode, SetTextColor,
    DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, HFONT,
    HGDIOBJ, NULL_PEN, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::{
    FOLDERID_ComputerFolder, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
    FOLDERID_NetworkFolder, FOLDERID_Pictures, FOLDERID_RecycleBinFolder, FOLDERID_Videos, IEnumIDList,
    ILCombine, ILGetSize, IShellFolder, KF_FLAG_DEFAULT, SHBindToObject, SHCONTF_FOLDERS, SHGDN_NORMAL,
    SHGetKnownFolderIDList, SHGetKnownFolderPath, SHGetPathFromIDListW, StrRetToStrW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetCursorPos, KillTimer, LoadCursorW, RegisterClassExW, SetCursor,
    SetTimer, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, IDC_SIZEWE, WINDOW_EX_STYLE, WM_ERASEBKGND,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCDESTROY, WM_PAINT, WM_SETCURSOR, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_VISIBLE,
};

use crate::files::chrome;
use crate::files::state::HOME_ADDRESS;
use crate::sync::SyncCell;
use crate::wide::{pcw, to_wide, to_wide_z};

const CLASS_NAME: &str = "AetherRSFilesSidebar";
pub(crate) const SIDEBAR_W_DEFAULT_DIP: i32 = 228;
pub(crate) const SIDEBAR_W_MIN_DIP: i32 = 152;
pub(crate) const SIDEBAR_W_MAX_DIP: i32 = 460;
pub(crate) const SIDEBAR_MIN_WIN_DIP: i32 = 520;
const SPLITTER_HIT_DIP: i32 = 6;

#[derive(Clone)]
struct TreeNode {
    /// Index in the system image list; ICON_UNSET until `resolve_icons` runs, negative = draw `glyph`.
    icon: i32,
    /// Tag color (0xRRGGBB), 0 for everything else.
    tint: u32,
    label: String,
    glyph: &'static str,
    path: Option<String>,
    /// Serialized absolute PIDL bytes (supports virtual folders & MTP USB phones/cameras).
    pidl: Option<Vec<u8>>,
    /// For drives/flashdrives: `(used_bytes, total_bytes)` -> draws Dolphin-style thin usage bar.
    drive_space: Option<(u64, u64)>,
    has_children: bool,
    expanded: bool,
    loaded: bool,
    children: Vec<TreeNode>,
}

const ICON_UNSET: i32 = -2;
const T_REPAINT: usize = 78;

struct FlatRow {
    icon: i32,
    tint: u32,
    /// First row of a new section: a thin divider is drawn above it.
    gap: bool,
    /// Path of indices into `roots` tree (e.g. `[2, 0, 3]`).
    index_path: Vec<usize>,
    depth: i32,
    label: String,
    glyph: &'static str,
    path: Option<String>,
    has_children: bool,
    expanded: bool,
    drive_space: Option<(u64, u64)>,
}

struct SbState {
    frame: HWND,
    roots: Vec<TreeNode>,
    /// Newest tree rebuild; an older one that arrives later is dropped.
    gen: u32,
    flat: Vec<FlatRow>,
    active_path: String,
    hover: i32,
    hover_split: bool,
    drag_split: bool,
    scroll: i32,
    scroll_f: f32,
    scroll_to: f32,
    scroll_x: i32,
    scroll_x_f: f32,
    scroll_x_to: f32,
    max_content_w: i32,
    scroll_t: Option<std::time::Instant>,
    tracking: bool,
    /// Row under a drag, -1 for none.
    drop_row: i32,
    /// Row the keyboard is on while the sidebar has focus.
    key_row: i32,
    /// System image list with the small icons (HIMAGELIST).
    himl: isize,
    dark: bool,
    accent: COLORREF,
}

static STATES: SyncCell<RefCell<BTreeMap<isize, SbState>>> = SyncCell::new(RefCell::new(BTreeMap::new()));

fn dpi_of(h: HWND) -> i32 {
    let d = unsafe { GetDpiForWindow(h) } as i32;
    if d == 0 { 96 } else { d }
}

fn px(dip: i32, dpi: i32) -> i32 {
    (dip as i64 * dpi as i64 + 48) as i32 / 96
}

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c >> 16) & 0xFF) | (c & 0xFF00) | ((c & 0xFF) << 16))
}

unsafe fn pidl_to_bytes(pidl: *const ITEMIDLIST) -> Option<Vec<u8>> {
    if pidl.is_null() {
        return None;
    }
    let sz = ILGetSize(Some(pidl)) as usize;
    if sz < 2 || sz > 65536 {
        return None;
    }
    let slice = std::slice::from_raw_parts(pidl as *const u8, sz);
    Some(slice.to_vec())
}

pub(crate) unsafe fn bytes_to_cotask_pidl(bytes: &[u8]) -> *mut ITEMIDLIST {
    if bytes.len() < 2 {
        return std::ptr::null_mut();
    }
    let mem = CoTaskMemAlloc(bytes.len());
    if mem.is_null() {
        return std::ptr::null_mut();
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), mem as *mut u8, bytes.len());
    mem as *mut ITEMIDLIST
}

fn pidl_fs_path(pidl: *const ITEMIDLIST) -> Option<String> {
    crate::files::state::pidl_to_path(pidl)
}

fn known_folder_path(id: &GUID) -> Option<String> {
    let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    let s = unsafe { p.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    s.filter(|v| !v.is_empty() && Path::new(v).is_dir())
}

fn known_folder_pidl_bytes(id: &GUID) -> Option<Vec<u8>> {
    let p = unsafe { SHGetKnownFolderIDList(id, 0, None) }.ok()?;
    let b = unsafe { pidl_to_bytes(p) };
    unsafe { CoTaskMemFree(Some(p as *const c_void)) };
    b
}

pub(crate) fn query_drive_space(root: &str) -> Option<(u64, u64)> {
    let w = to_wide_z(root);
    let mut free_avail = 0u64;
    let mut total = 0u64;
    let mut free_total = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(pcw(&w), Some(&mut free_avail), Some(&mut total), Some(&mut free_total))
    }
    .is_ok();
    if ok && total > 0 {
        Some((total.saturating_sub(free_total), total))
    } else {
        None
    }
}

fn dir_has_subdirs(dir: &str) -> bool {
    const HIDDEN_SYS: u32 = 0x2 | 0x4;
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    for e in rd.flatten().take(64) {
        if let Ok(md) = e.metadata() {
            if md.is_dir() && (md.file_attributes() & HIDDEN_SYS == 0) {
                return true;
            }
        }
    }
    false
}

fn load_fs_children(dir: &str) -> Vec<TreeNode> {
    const HIDDEN_SYS: u32 = 0x2 | 0x4;
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut dirs: Vec<(String, String)> = Vec::new();
    for e in rd.flatten().take(400) {
        let Ok(md) = e.metadata() else { continue };
        if !md.is_dir() || (md.file_attributes() & HIDDEN_SYS != 0) {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('$') {
            continue;
        }
        let full = e.path().to_string_lossy().into_owned();
        dirs.push((name, full));
    }
    dirs.sort_few_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    dirs.into_iter()
        .map(|(label, path)| {
            let has_children = dir_has_subdirs(&path);
            TreeNode {
            icon: ICON_UNSET,
            tint: 0,
                label,
                glyph: "\u{E8B7}",
                path: Some(path),
                pidl: None,
                drive_space: None,
                has_children,
                expanded: false,
                loaded: false,
                children: Vec::new(),
            }
        })
        .collect()
}

/// Enumerate children of a Shell folder PIDL (supports This PC drives, USB flashdrives, MTP phones, Network).
fn load_shell_children(parent_bytes: &[u8], is_this_pc: bool) -> Vec<TreeNode> {
    let mut out = Vec::new();
    unsafe {
        let parent_pidl = bytes_to_cotask_pidl(parent_bytes);
        if parent_pidl.is_null() {
            return out;
        }
        let sf_res: windows::core::Result<IShellFolder> = SHBindToObject(None, parent_pidl, None);
        if let Ok(sf) = sf_res {
            let mut enum_obj: Option<IEnumIDList> = None;
            if sf.EnumObjects(HWND::default(), SHCONTF_FOLDERS.0 as u32, &mut enum_obj).is_ok() {
                if let Some(en) = enum_obj {
                    for _ in 0..128 {
                        let mut rel: [*mut ITEMIDLIST; 1] = [std::ptr::null_mut()];
                        let mut got = 0u32;
                        if en.Next(&mut rel, Some(&mut got)).is_err() || got == 0 || rel[0].is_null() {
                            break;
                        }
                        let mut sr = STRRET::default();
                        let label = if sf.GetDisplayNameOf(rel[0], SHGDN_NORMAL, &mut sr).is_ok() {
                            let mut p = PWSTR::null();
                            if StrRetToStrW(&mut sr, Some(rel[0]), &mut p).is_ok() {
                                let s = p.to_string().unwrap_or_default();
                                CoTaskMemFree(Some(p.0 as *const c_void));
                                s
                            } else {
                                String::new()
                            }
                        } else {
                            String::new()
                        };
                        let full_pidl = ILCombine(Some(parent_pidl), Some(rel[0]));
                        CoTaskMemFree(Some(rel[0] as *const c_void));
                        if full_pidl.is_null() || label.trim().is_empty() {
                            if !full_pidl.is_null() {
                                CoTaskMemFree(Some(full_pidl as *const c_void));
                            }
                            continue;
                        }
                        let fs_path = pidl_fs_path(full_pidl);
                        let bytes = pidl_to_bytes(full_pidl);
                        CoTaskMemFree(Some(full_pidl as *const c_void));

                        let (glyph, drive_space, has_children) = if let Some(ref p) = fs_path {
                            let is_root = p.len() <= 3 && p.ends_with('\\');
                            if is_root {
                                let wz = to_wide_z(p);
                                let dtype = GetDriveTypeW(pcw(&wz));
                                let g = match dtype {
                                    2 => "\u{E88E}", // USB / removable flashdrive
                                    4 => "\u{E8CE}", // Network drive
                                    5 => "\u{E958}", // Optical CD/DVD
                                    _ => "\u{EDA2}", // Local HDD/SSD
                                };
                                (g, query_drive_space(p), true)
                            } else {
                                ("\u{E8B7}", None, dir_has_subdirs(p))
                            }
                        } else if is_this_pc {
                            // Virtual device under This PC -> MTP/WPD phone, tablet, or camera over USB!
                            ("\u{E8EA}", None, true)
                        } else {
                            ("\u{E8B7}", None, true)
                        };

                        out.push(TreeNode {
            icon: ICON_UNSET,
            tint: 0,
                            label,
                            glyph,
                            path: fs_path,
                            pidl: bytes,
                            drive_space,
                            has_children,
                            expanded: false,
                            loaded: false,
                            children: Vec::new(),
                        });
                    }
                }
            }
        }
        CoTaskMemFree(Some(parent_pidl as *const c_void));
    }
    // Sort This PC nicely: local/removable drives first (by drive letter), then MTP/USB phones & virtual devices
    if is_this_pc {
        out.sort_few_by(|a, b| {
            let a_drv = a.path.as_deref().is_some_and(|p| p.len() <= 3 && p.ends_with('\\'));
            let b_drv = b.path.as_deref().is_some_and(|p| p.len() <= 3 && p.ends_with('\\'));
            b_drv
                .cmp(&a_drv)
                .then_with(|| a.path.as_deref().unwrap_or(&a.label).to_ascii_lowercase().cmp(&b.path.as_deref().unwrap_or(&b.label).to_ascii_lowercase()))
        });
    } else {
        out.sort_few_by(|a, b| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()));
    }
    out
}

/// Everything in This PC with a large icon, for its own page (thispc.rs). Can take seconds.
pub(crate) fn places() -> Vec<crate::files::thispc::Place> {
    // SAFETY: the PIDL is copied, then freed.
    let pc = unsafe {
        let Ok(p) = windows::Win32::UI::Shell::SHGetKnownFolderIDList(&windows::Win32::UI::Shell::FOLDERID_ComputerFolder, 0, None) else {
            return Vec::new();
        };
        let b = pidl_to_bytes(p);
        CoTaskMemFree(Some(p as *const c_void));
        b
    };
    let nodes = pc.map(|b| load_shell_children(&b, true)).unwrap_or_default();
    nodes
        .into_iter()
        // The profile folders Windows also lists here are in the sidebar already.
        .filter(|n| n.path.as_deref().is_none_or(|p| p.len() <= 3))
        .map(|n| {
            let icon = n.path.as_deref().and_then(|p| crate::files::openwith::shell_imagelist_hicon(p, false, 48));
            crate::files::thispc::Place {
                removable: n.glyph == "\u{E88E}",
                icon: icon.map_or(0, |h| h.0 as isize),
                label: n.label,
                path: n.path,
                pidl: n.pidl,
                space: n.drive_space,
                glyph: n.glyph,
            }
        })
        .collect()
}

fn detect_onedrive_dirs() -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Ok(val) = std::env::var(var) {
            let v = val.trim().to_string();
            if !v.is_empty() && Path::new(&v).is_dir() {
                let low = v.to_ascii_lowercase();
                if !seen.contains(&low) {
                    seen.push(low);
                    let lbl = Path::new(&v)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("OneDrive")
                        .to_string();
                    found.push((lbl, v));
                }
            }
        }
    }
    if found.is_empty() {
        if let Ok(prof) = std::env::var("USERPROFILE") {
            let cand = Path::new(&prof).join("OneDrive");
            if cand.is_dir() {
                found.push(("OneDrive".into(), cand.to_string_lossy().into_owned()));
            }
        }
    }
    found
}

// ---- Cloud storage providers ----
//
// Same sources as the Windows navigation pane: OneDrive (environment), namespace folders pinned to the tree
// (`Desktop\NameSpace` CLSIDs with `System.IsPinnedToNameSpaceTree=1` and a `TargetFolderPath`, used by
// pCloud, MEGA, Dropbox, Box, iCloud, Google Drive mirror, ...) and Cloud Files sync roots
// (`SyncRootManager`). Entries are real folders, so the built-in view shows the provider's sync-status icons
// and "Always keep on this device" / "Free up space" verbs. Virtual drives (Google Drive G:, pCloud P:)
// appear under This PC.

mod cloud_reg {
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegGetValueW, RegOpenKeyExW, HKEY, KEY_READ,
        RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };
    use windows::Win32::Foundation::ERROR_SUCCESS;

    fn wz(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn str_val(root: HKEY, sub: &str, name: Option<&str>) -> Option<String> {
        let sub_w = wz(sub);
        let name_w = name.map(wz);
        let mut buf = vec![0u16; 2048];
        let mut cb = (buf.len() * 2) as u32;
        // SAFETY: buffers outlive the call; cb is the buffer size in bytes.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(sub_w.as_ptr()),
                name_w.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut c_void),
                Some(&mut cb),
            )
        };
        if r != ERROR_SUCCESS {
            return None;
        }
        let n = (cb as usize / 2).min(buf.len());
        let v = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').trim().to_string();
        (!v.is_empty()).then_some(v)
    }

    pub fn dword_val(root: HKEY, sub: &str, name: &str) -> Option<u32> {
        let (sub_w, name_w) = (wz(sub), wz(name));
        let mut v = 0u32;
        let mut cb = 4u32;
        // SAFETY: v and cb are locals that outlive the call.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(sub_w.as_ptr()),
                PCWSTR(name_w.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut v as *mut u32 as *mut c_void),
                Some(&mut cb),
            )
        };
        (r == ERROR_SUCCESS).then_some(v)
    }

    fn open(root: HKEY, sub: &str) -> Option<HKEY> {
        let sub_w = wz(sub);
        let mut k = HKEY::default();
        // SAFETY: k receives an opened key that the caller closes.
        (unsafe { RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut k) } == ERROR_SUCCESS).then_some(k)
    }

    pub fn subkeys(root: HKEY, sub: &str) -> Vec<String> {
        let mut out = Vec::new();
        let Some(k) = open(root, sub) else { return out };
        for i in 0..256u32 {
            let mut name = [0u16; 260];
            let mut len = name.len() as u32;
            // SAFETY: name/len are locals; k is open.
            let r = unsafe { RegEnumKeyExW(k, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) };
            if r != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        // SAFETY: k was opened above.
        let _ = unsafe { RegCloseKey(k) };
        out
    }

    /// String values of a key as `(name, data)`.
    pub fn values(root: HKEY, sub: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let Some(k) = open(root, sub) else { return out };
        for i in 0..64u32 {
            let mut name = [0u16; 260];
            let mut nlen = name.len() as u32;
            let mut data = [0u16; 1024];
            let mut dlen = (data.len() * 2) as u32;
            let mut ty = 0u32;
            // SAFETY: all buffers are locals sized as declared.
            let r = unsafe {
                RegEnumValueW(
                    k,
                    i,
                    Some(windows::core::PWSTR(name.as_mut_ptr())),
                    &mut nlen,
                    None,
                    Some(&mut ty as *mut u32),
                    Some(data.as_mut_ptr() as *mut u8),
                    Some(&mut dlen),
                )
            };
            if r != ERROR_SUCCESS {
                break;
            }
            let n = (dlen as usize / 2).min(data.len());
            let d = String::from_utf16_lossy(&data[..n]).trim_end_matches('\0').to_string();
            out.push((String::from_utf16_lossy(&name[..nlen as usize]), d));
        }
        // SAFETY: k was opened above.
        let _ = unsafe { RegCloseKey(k) };
        out
    }
}

/// Resolve `@dll,-id` style display names.
fn indirect_name(s: &str) -> String {
    if !s.starts_with('@') {
        return s.to_string();
    }
    let src = crate::wide::to_wide_z(s);
    let mut out = [0u16; 260];
    // SAFETY: src is NUL-terminated; out is a local buffer.
    if unsafe { windows::Win32::UI::Shell::SHLoadIndirectString(crate::wide::pcw(&src), &mut out, None) }.is_ok() {
        let n = out.iter().position(|&c| c == 0).unwrap_or(out.len());
        return String::from_utf16_lossy(&out[..n]);
    }
    String::new()
}

/// Every cloud storage folder Windows would show in its navigation pane: `(label, folder path)`.
fn detect_cloud_dirs() -> Vec<(String, String)> {
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let mut found = detect_onedrive_dirs();
    let mut seen: Vec<String> = found.iter().map(|(_, p)| p.trim_end_matches('\\').to_ascii_lowercase()).collect();
    let mut push = |label: String, path: String, found: &mut Vec<(String, String)>| {
        let key = path.trim_end_matches('\\').to_ascii_lowercase();
        if label.trim().is_empty() || !Path::new(&path).is_dir() || seen.contains(&key) {
            return;
        }
        seen.push(key);
        found.push((label.trim().to_string(), path));
    };
    const NS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace";
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for clsid in cloud_reg::subkeys(hive, NS) {
            if !clsid.starts_with('{') {
                continue;
            }
            let ck = format!(r"CLSID\{clsid}");
            if cloud_reg::dword_val(HKEY_CLASSES_ROOT, &ck, "System.IsPinnedToNameSpaceTree") != Some(1) {
                continue;
            }
            let Some(target) = cloud_reg::str_val(HKEY_CLASSES_ROOT, &format!(r"{ck}\Instance\InitPropertyBag"), Some("TargetFolderPath")) else {
                continue;
            };
            let label = cloud_reg::str_val(HKEY_CLASSES_ROOT, &ck, None)
                .map(|s| indirect_name(&s))
                .or_else(|| cloud_reg::str_val(hive, &format!(r"{NS}\{clsid}"), None))
                .unwrap_or_default();
            push(label, target, &mut found);
        }
    }
    const SRM: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";
    for id in cloud_reg::subkeys(HKEY_LOCAL_MACHINE, SRM) {
        let base = format!(r"{SRM}\{id}");
        let label = cloud_reg::str_val(HKEY_LOCAL_MACHINE, &base, Some("DisplayNameResource"))
            .map(|s| indirect_name(&s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| id.split('!').next().unwrap_or(&id).to_string());
        for (_, path) in cloud_reg::values(HKEY_LOCAL_MACHINE, &format!(r"{base}\UserSyncRoots")) {
            push(label.clone(), path, &mut found);
        }
    }
    found
}

/// Posted to the sidebar when the pinned folders turn out to differ from the remembered ones.
const MSG_PINS: u32 = 0x8000 + 0x31;

static PINS: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

/// Pinned folders as last seen. Asking Windows takes up to 0.3 s, so windows open with the remembered list
/// and `check_pins` corrects it in the background.
fn known_pins() -> Vec<String> {
    let mut g = PINS.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(|| {
        crate::reg::get_string(r"Software\AetherRS\Files", "Pins")
            .unwrap_or_default()
            .split('|')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    })
    .clone()
}

fn check_pins(h: HWND) {
    if cfg!(test) {
        return; // on a PC that never saved its pins this loads the real folders into a test's tree
    }
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    let h = h.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM is initialized and released on this thread; posting to a closed window just fails.
        let now = unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return;
            }
            let v = crate::files::ops::pinned_folders();
            CoUninitialize();
            v
        };
        if now == known_pins() {
            return;
        }
        let _ = crate::reg::set_string(r"Software\AetherRS\Files", "Pins", &now.join("|"));
        *PINS.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(h as *mut c_void)), MSG_PINS, WPARAM(0), LPARAM(0))
        };
    });
}

fn build_roots() -> Vec<TreeNode> {
    let mut roots = Vec::new();

    // 1. Quick access / Home (expanded)
    let mut qa_kids = Vec::new();
    let places: [(&str, &GUID, &str); 6] = [
        ("Desktop", &FOLDERID_Desktop, "\u{E7F4}"),
        ("Downloads", &FOLDERID_Downloads, "\u{E896}"),
        ("Documents", &FOLDERID_Documents, "\u{E8A5}"),
        ("Pictures", &FOLDERID_Pictures, "\u{EB9F}"),
        ("Music", &FOLDERID_Music, "\u{E8D6}"),
        ("Videos", &FOLDERID_Videos, "\u{E714}"),
    ];
    for (label, guid, glyph) in places {
        if let Some(p) = known_folder_path(guid) {
            let has_children = dir_has_subdirs(&p);
            qa_kids.push(TreeNode {
            icon: ICON_UNSET,
            tint: 0,
                label: label.into(),
                glyph,
                path: Some(p),
                pidl: None,
                drive_space: None,
                has_children,
                expanded: false,
                loaded: false,
                children: Vec::new(),
            });
        }
    }
    // Folders the user pinned to Quick access, after the standard ones.
    for p in known_pins() {
        let known = qa_kids.iter().any(|k| k.path.as_deref().is_some_and(|q| q.eq_ignore_ascii_case(p.trim_end_matches('\\'))));
        let path = Path::new(&p);
        if known || !path.is_dir() {
            continue;
        }
        qa_kids.push(TreeNode {
            icon: ICON_UNSET,
            tint: 0,
            label: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone()),
            glyph: "\u{E8B7}",
            has_children: dir_has_subdirs(&p),
            path: Some(p),
            pidl: None,
            drive_space: None,
            expanded: false,
            loaded: false,
            children: Vec::new(),
        });
    }
    roots.push(TreeNode {
            icon: ICON_UNSET,
            tint: 0,
        label: "Home".into(),
        glyph: "\u{E80F}",
        path: Some(HOME_ADDRESS.into()),
        pidl: None,
        drive_space: None,
        has_children: !qa_kids.is_empty(),
        expanded: true,
        loaded: true,
        children: qa_kids,
    });

    // 2. Cloud storage: OneDrive, pCloud, MEGA, Dropbox, Google Drive, iCloud, Box, ...
    for (label, path) in detect_cloud_dirs() {
        let has_children = dir_has_subdirs(&path);
        roots.push(TreeNode {
            icon: ICON_UNSET,
            tint: 0,
            label,
            glyph: "\u{E753}", // Cloud icon
            path: Some(path),
            pidl: None,
            drive_space: None,
            has_children,
            expanded: false,
            loaded: false,
            children: Vec::new(),
        });
    }

    // 3. This PC (expanded: Local Disks + USB Flashdrives + MTP/USB Phones & Cameras)
    if let Some(pc_bytes) = known_folder_pidl_bytes(&FOLDERID_ComputerFolder) {
        let kids = load_shell_children(&pc_bytes, true);
        roots.push(TreeNode {
            icon: ICON_UNSET,
            tint: 0,
            label: "This PC".into(),
            glyph: "\u{E7F4}",
            path: None,
            pidl: Some(pc_bytes),
            drive_space: None,
            has_children: !kids.is_empty(),
            expanded: true,
            loaded: true,
            children: kids,
        });
    }

    // 4. Network
    if let Some(net_bytes) = known_folder_pidl_bytes(&FOLDERID_NetworkFolder) {
        roots.push(TreeNode {
            icon: ICON_UNSET,
            tint: 0,
            label: "Network".into(),
            glyph: "\u{E968}",
            path: None,
            pidl: Some(net_bytes),
            drive_space: None,
            has_children: true,
            expanded: false,
            loaded: false,
            children: Vec::new(),
        });
    }

    // 5. Recycle Bin (always visible in Explorer navigation pane)
    let rb_pidl = known_folder_pidl_bytes(&FOLDERID_RecycleBinFolder);
    roots.push(TreeNode {
            icon: ICON_UNSET,
            tint: 0,
        label: "Recycle Bin".into(),
        glyph: "\u{E74D}",
        path: Some("shell:::{645FF040-5081-101B-9F08-00AA002F954E}".into()),
        pidl: rb_pidl,
        drive_space: None,
        has_children: false,
        expanded: false,
        loaded: true,
        children: Vec::new(),
    });

    // 6. File Tags (local lightweight tags in file-tags.ini)
    let tag_defs = crate::files::tags::list_tags();
    let tag_kids: Vec<TreeNode> = tag_defs
        .into_iter()
        .map(|t| TreeNode {
            icon: ICON_UNSET,
            tint: t.color,
            label: if t.count > 0 { format!("{} ({})", t.name, t.count) } else { t.name.clone() },
            glyph: "\u{E8EC}",
            path: Some(format!("{}{}", crate::files::tags::TAG_URI_PREFIX, t.name)),
            pidl: None,
            drive_space: None,
            has_children: false,
            expanded: false,
            loaded: true,
            children: Vec::new(),
        })
        .collect();
    if !tag_kids.is_empty() {
        roots.push(TreeNode {
            icon: ICON_UNSET,
            tint: 0,
            label: "Tags".into(),
            glyph: "\u{E8EC}",
            path: Some(crate::files::tags::TAG_URI_PREFIX.to_string()),
            pidl: None,
            drive_space: None,
            has_children: true,
            expanded: true,
            loaded: true,
            children: tag_kids,
        });
    }

    roots
}

fn flatten_nodes(nodes: &[TreeNode], depth: i32, prefix: &mut Vec<usize>, out: &mut Vec<FlatRow>) {
    for (i, n) in nodes.iter().enumerate() {
        prefix.push(i);
        out.push(FlatRow {
            icon: n.icon,
            tint: n.tint,
            gap: false,
            index_path: prefix.clone(),
            depth,
            label: n.label.clone(),
            glyph: n.glyph,
            path: n.path.clone(),
            has_children: n.has_children,
            expanded: n.expanded,
            drive_space: n.drive_space,
        });
        if n.expanded && !n.children.is_empty() {
            flatten_nodes(&n.children, depth + 1, prefix, out);
        }
        prefix.pop();
    }
}

/// Same colored icons as the file list, from the system image list. Only new nodes are looked up.
fn resolve_icons(nodes: &mut [TreeNode], himl: &mut isize) {
    use windows::Win32::UI::Shell::{
        SHGetFileInfoW, SHParseDisplayName, SHFILEINFOW, SHGFI_FLAGS, SHGFI_PIDL, SHGFI_SMALLICON, SHGFI_SYSICONINDEX,
        SHGFI_USEFILEATTRIBUTES,
    };
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_FLAGS_AND_ATTRIBUTES};
    let mut look = |name: PCWSTR, attrs: u32, flags: SHGFI_FLAGS| -> i32 {
        let mut fi = SHFILEINFOW::default();
        // SAFETY: name is a NUL-terminated string or a PIDL (SHGFI_PIDL) that outlives the call.
        let il = unsafe {
            SHGetFileInfoW(
                name,
                FILE_FLAGS_AND_ATTRIBUTES(attrs),
                Some(&mut fi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                flags | SHGFI_SYSICONINDEX | SHGFI_SMALLICON,
            )
        };
        if il == 0 {
            return -1;
        }
        *himl = il as isize;
        fi.iIcon
    };
    let mut todo: Vec<&mut TreeNode> = nodes.iter_mut().collect();
    while let Some(n) = todo.pop() {
        if n.icon == ICON_UNSET {
            n.icon = if n.glyph == "\u{E8EC}" {
                -1
            } else if n.glyph == "\u{E8B7}" && n.path.is_some() {
                // Plain subfolders: the generic icon, without touching the disk.
                look(windows::core::w!("folder"), FILE_ATTRIBUTE_DIRECTORY.0, SHGFI_USEFILEATTRIBUTES)
            } else if let Some(b) = &n.pidl {
                // SAFETY: the PIDL copy is freed right after the lookup.
                unsafe {
                    let pidl = bytes_to_cotask_pidl(b);
                    let i = if pidl.is_null() { -1 } else { look(PCWSTR(pidl as *const u16), 0, SHGFI_PIDL) };
                    CoTaskMemFree(Some(pidl as *const c_void));
                    i
                }
            } else if let Some(p) = n.path.as_deref() {
                let wz = to_wide_z(p);
                if p.starts_with("shell:") {
                    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                    // SAFETY: SHParseDisplayName allocates the PIDL; it is freed here.
                    unsafe {
                        let ok = SHParseDisplayName(pcw(&wz), None, &mut pidl, 0, None).is_ok() && !pidl.is_null();
                        let i = if ok { look(PCWSTR(pidl as *const u16), 0, SHGFI_PIDL) } else { -1 };
                        CoTaskMemFree(Some(pidl as *const c_void));
                        i
                    }
                } else {
                    look(pcw(&wz), 0, SHGFI_FLAGS(0))
                }
            } else {
                -1
            };
        }
        todo.extend(n.children.iter_mut());
    }
}

fn rebuild_flat(st: &mut SbState) {
    resolve_icons(&mut st.roots, &mut st.himl);
    st.flat.clear();
    let mut prefix = Vec::new();
    flatten_nodes(&st.roots, 0, &mut prefix, &mut st.flat);
    // Sections: Home, cloud drives, this PC (with Network and Recycle Bin), tags.
    let section = |g: &str| match g {
        "\u{E80F}" => 0,
        "\u{E753}" => 1,
        "\u{E8EC}" => 3,
        _ => 2,
    };
    let mut last = None;
    for r in st.flat.iter_mut().filter(|r| r.depth == 0) {
        let now = section(r.glyph);
        r.gap = last.is_some_and(|l| l != now);
        last = Some(now);
    }
}

fn node_mut<'a>(roots: &'a mut [TreeNode], path: &[usize]) -> Option<&'a mut TreeNode> {
    let (&first, rest) = path.split_first()?;
    let mut cur = roots.get_mut(first)?;
    for &idx in rest {
        cur = cur.children.get_mut(idx)?;
    }
    Some(cur)
}

/// Read a node's subfolders the first time it is opened.
fn load_children(n: &mut TreeNode) {
    if n.loaded || !n.has_children {
        return;
    }
    n.children = match (&n.path, &n.pidl) {
        (Some(p), _) if p.starts_with("shell:::") => Vec::new(),
        (Some(p), _) => load_fs_children(p),
        (None, Some(pb)) => load_shell_children(pb, false),
        _ => Vec::new(),
    };
    n.loaded = true;
    n.has_children = !n.children.is_empty();
}

/// Open or close a row whose subfolders are loaded already.
fn toggle_expand(st: &mut SbState, row_idx: usize) {
    let Some(idx_path) = st.flat.get(row_idx).map(|r| r.index_path.clone()) else { return };
    if let Some(n) = node_mut(&mut st.roots, &idx_path) {
        if n.loaded && n.has_children {
            n.expanded = !n.expanded;
        }
    }
    rebuild_flat(st);
}

/// Work finished by a sidebar worker after its caller stopped waiting.
enum Late {
    Children { h: isize, at: Vec<usize>, node: TreeNode, himl: isize },
    Roots { h: isize, gen: u32, roots: Vec<TreeNode>, himl: isize },
}

static LATE: std::sync::Mutex<Vec<Late>> = std::sync::Mutex::new(Vec::new());
const MSG_LATE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x37;

/// Read folders on a worker thread. A quick answer (nearly always) comes back right here; a slow disk or a
/// disconnected network drive answers later through `MSG_LATE`, and the window keeps working meanwhile.
fn off_thread(h: HWND, wait_ms: u64, work: impl FnOnce() -> Late + Send + 'static) -> Option<Late> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    let (tx, rx) = std::sync::mpsc::sync_channel::<Late>(0);
    let to = h.0 as isize;
    let run = move || {
        // SAFETY: COM is initialized and released on this thread; posting to a closed window just fails.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let done = work();
            // A rendezvous channel: this fails exactly when nobody waits any more.
            if let Err(late) = tx.send(done) {
                LATE.lock().unwrap_or_else(|e| e.into_inner()).push(late.0);
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(to as *mut c_void)), MSG_LATE, WPARAM(0), LPARAM(0));
            }
            if com {
                CoUninitialize();
            }
        }
    };
    std::thread::Builder::new().name("sidebar".into()).spawn(run).ok()?;
    rx.recv_timeout(std::time::Duration::from_millis(wait_ms)).ok()
}

fn take_late(h: HWND) {
    let key = h.0 as isize;
    let mine: Vec<Late> = {
        let mut q = LATE.lock().unwrap_or_else(|e| e.into_inner());
        let (a, b) = q.drain(..).partition(|l| match l {
            Late::Children { h, .. } | Late::Roots { h, .. } => *h == key,
        });
        *q = b;
        a
    };
    for l in mine {
        accept(l, true);
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

/// Put finished work into the tree. `open`: the user asked for this branch while it was still loading.
fn accept(l: Late, open: bool) {
    match l {
        Late::Children { h, at, mut node, himl } => {
            if let Some(st) = STATES.borrow_mut().get_mut(&h) {
                st.himl = himl;
                node.expanded = open && node.has_children;
                // The tree may have been rebuilt meanwhile; then the row is simply opened again by the user.
                if let Some(slot) = node_mut(&mut st.roots, &at).filter(|s| s.path == node.path && s.label == node.label && !s.loaded) {
                    *slot = node;
                }
                rebuild_flat(st);
            }
        }
        Late::Roots { h, gen, roots, himl } => {
            if let Some(st) = STATES.borrow_mut().get_mut(&h).filter(|st| st.gen == gen) {
                st.roots = roots;
                st.himl = himl;
                rebuild_flat(st);
            }
        }
    }
}

/// Load a row's subfolders before it is opened. Runs without holding the state: reading shell folders can
/// deliver window messages (paints, timers) that need it.
fn preload(h: HWND, row: i32) {
    let key = h.0 as isize;
    let found = STATES.borrow_mut().get_mut(&key).and_then(|st| {
        let ip = st.flat.get(usize::try_from(row).ok()?)?.index_path.clone();
        let n = node_mut(&mut st.roots, &ip)?;
        (!n.loaded && n.has_children).then(|| (ip.clone(), n.clone(), st.himl))
    });
    let Some((at, mut node, mut himl)) = found else { return };
    let done = off_thread(h, 150, move || {
        load_children(&mut node);
        resolve_icons(&mut node.children, &mut himl);
        Late::Children { h: key, at, node, himl }
    });
    if let Some(l) = done {
        accept(l, false); // the caller opens it
    }
}

/// Build the tree again but keep the branches the user opened or closed. Never called with the state borrowed.
fn rebuild_roots(h: HWND) {
    load_roots(h, 200);
}

/// Wait (briefly) for the sidebar started by `create`, so a new window shows complete.
pub(crate) fn settle(h: HWND, wait_ms: u64) {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms);
    let key = h.0 as isize;
    if h.0.is_null() {
        return;
    }
    loop {
        let ready = LATE.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|l| matches!(l, Late::Roots { h, .. } if *h == key));
        if ready {
            take_late(h);
            return;
        }
        if STATES.borrow().get(&key).is_none_or(|st| !st.roots.is_empty()) || std::time::Instant::now() >= end {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn load_roots(h: HWND, wait_ms: u64) {
    fn key(parent: &str, n: &TreeNode) -> String {
        // Tag labels carry a count that changes; their path does not.
        format!("{parent}/{}", n.path.as_deref().unwrap_or(&n.label))
    }
    fn collect(nodes: &[TreeNode], parent: &str, out: &mut BTreeMap<String, bool>) {
        for n in nodes.iter().filter(|n| n.has_children) {
            let k = key(parent, n);
            collect(&n.children, &k, out);
            out.insert(k, n.expanded);
        }
    }
    fn apply(nodes: &mut [TreeNode], parent: &str, open: &BTreeMap<String, bool>) {
        for n in nodes.iter_mut() {
            let k = key(parent, n);
            if let Some(&e) = open.get(&k) {
                if e {
                    load_children(n);
                }
                n.expanded = e && n.has_children;
            }
            apply(&mut n.children, &k, open);
        }
    }
    let mut open = BTreeMap::new();
    let (mut himl, gen) = match STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        Some(st) => {
            collect(&st.roots, "", &mut open);
            st.gen = st.gen.wrapping_add(1);
            (st.himl, st.gen)
        }
        None => return,
    };
    let key = h.0 as isize;
    let done = off_thread(h, wait_ms, move || {
        let mut roots = build_roots();
        apply(&mut roots, "", &open);
        resolve_icons(&mut roots, &mut himl);
        Late::Roots { h: key, gen, roots, himl }
    });
    if let Some(l) = done {
        accept(l, false);
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

/// A sidebar row as seen by drag and drop and the right-click menu.
pub(crate) struct Node {
    pub index: i32,
    pub label: String,
    pub path: Option<String>,
    pub pidl: Option<Vec<u8>>,
    pub has_children: bool,
    pub expanded: bool,
    pub removable: bool,
    pub is_pc: bool,
    pub is_network: bool,
}

fn node_of(st: &mut SbState, index: i32) -> Option<Node> {
    let row = st.flat.get(usize::try_from(index).ok()?)?;
    let (ip, depth) = (row.index_path.clone(), row.depth);
    let n = node_mut(&mut st.roots, &ip)?;
    Some(Node {
        index,
        label: n.label.clone(),
        path: n.path.clone(),
        pidl: n.pidl.clone(),
        has_children: n.has_children,
        expanded: n.expanded,
        removable: matches!(n.glyph, "\u{E88E}" | "\u{E958}"),
        is_pc: depth == 0 && n.glyph == "\u{E7F4}",
        is_network: n.glyph == "\u{E968}",
    })
}

/// The row at client height `y`.
pub(crate) fn node_at(h: HWND, y: i32) -> Option<Node> {
    let mut states = STATES.borrow_mut();
    let st = states.get_mut(&(h.0 as isize))?;
    let i = hit_row(st, y, dpi_of(h));
    node_of(st, i)
}

pub(crate) fn set_drop_row(h: HWND, row: i32) {
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        if st.drop_row == row {
            return;
        }
        st.drop_row = row;
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

pub(crate) fn toggle_row(h: HWND, row: i32) {
    preload(h, row);
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        toggle_expand(st, row.max(0) as usize);
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

pub(crate) fn expand_row(h: HWND, row: i32) {
    let closed = STATES.borrow().get(&(h.0 as isize)).is_some_and(|st| st.flat.get(row.max(0) as usize).is_some_and(|r| !r.expanded));
    if closed {
        toggle_row(h, row);
    }
}

/// Give the sidebar the keyboard, starting on the open folder.
pub(crate) fn focus(h: HWND) {
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        let at = st.flat.iter().position(|r| path_matches(&st.active_path, r.path.as_deref()));
        st.key_row = at.unwrap_or(0) as i32;
    }
    // SAFETY: h is our window.
    unsafe {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(h));
        let _ = InvalidateRect(Some(h), None, false);
    }
}

/// Keys the sidebar uses itself while it has the focus.
pub(crate) fn wants_key(vk: u32) -> bool {
    // Enter, Space, End, Home, arrows, and the menu key.
    matches!(vk, 0x0D | 0x20 | 0x23 | 0x24 | 0x25..=0x28 | 0x5D)
}

/// Explorer's tree keys: Up/Down move, Right/Left open and close, Enter goes there.
fn on_key(h: HWND, vk: u32) {
    let dpi = dpi_of(h);
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let mut go = None;
    let mut menu = None;
    if vk == 0x27 {
        let row = STATES.borrow().get(&(h.0 as isize)).map_or(-1, |st| st.key_row);
        preload(h, row);
    }
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        let last = st.flat.len() as i32 - 1;
        if last < 0 {
            return;
        }
        let cur = st.key_row.clamp(0, last);
        let row = &st.flat[cur as usize];
        let (depth, has, open) = (row.depth, row.has_children, row.expanded);
        st.key_row = match vk {
            0x26 => (cur - 1).max(0),
            0x28 => (cur + 1).min(last),
            0x24 => 0,
            0x23 => last,
            0x27 if has && !open => {
                toggle_expand(st, cur as usize);
                cur
            }
            0x27 if has => (cur + 1).min(last),
            0x25 if has && open => {
                toggle_expand(st, cur as usize);
                cur
            }
            // Left on a closed row: its parent.
            0x25 => (0..cur).rev().find(|&i| st.flat[i as usize].depth < depth).unwrap_or(cur),
            _ => cur,
        };
        // Keep the row in view.
        let top: i32 = px(6, dpi) + st.flat[..st.key_row as usize].iter().map(|r| row_h(r, dpi)).sum::<i32>();
        let bottom = top + row_h(&st.flat[st.key_row as usize], dpi);
        let max = (total_height(&st.flat, dpi) - rc.bottom).max(0);
        let s = if top < st.scroll { top - px(6, dpi) } else if bottom > st.scroll + rc.bottom { bottom - rc.bottom + px(6, dpi) } else { st.scroll };
        st.scroll = s.clamp(0, max);
        st.scroll_f = st.scroll as f32;
        st.scroll_to = st.scroll_f;
        let frame = st.frame;
        let key_row = st.key_row;
        match vk {
            0x0D | 0x20 => go = node_of(st, key_row).map(|n| (frame, n)),
            0x5D => menu = node_of(st, key_row).map(|n| (frame, n, POINT { x: px(40, dpi), y: bottom - st.scroll })),
            _ => {}
        }
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
    if let Some((frame, n)) = go {
        navigate_node(frame, n.path, n.pidl, false);
    }
    if let Some((frame, n, at)) = menu {
        crate::files::navdrop::sidebar_menu(h, frame, n, at);
    }
}

pub(crate) fn fmt_gb(bytes: u64) -> String {
    const TB: f64 = 1099511627776.0;
    const GB: f64 = 1073741824.0;
    const MB: f64 = 1048576.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.1} TB", b / TB)
    } else if b >= GB {
        format!("{:.0} GB", (b / GB).floor()) // rounded down, like Windows
    } else {
        format!("{:.0} MB", b / MB)
    }
}

/// Space above a section's first row, holding its divider.
fn gap_h(row: &FlatRow, dpi: i32) -> i32 {
    if row.gap { px(13, dpi) } else { 0 }
}

fn row_h(row: &FlatRow, dpi: i32) -> i32 {
    gap_h(row, dpi)
        + if row.drive_space.is_some() {
            px(50, dpi) // Label, usage bar and free space
        } else {
            px(32, dpi)
        }
}

fn total_height(flat: &[FlatRow], dpi: i32) -> i32 {
    px(8, dpi) + flat.iter().map(|r| row_h(r, dpi)).sum::<i32>() + px(8, dpi)
}

fn hit_row(st: &SbState, y: i32, dpi: i32) -> i32 {
    let mut cy = px(6, dpi) - st.scroll;
    for (i, r) in st.flat.iter().enumerate() {
        let h = row_h(r, dpi);
        if y >= cy && y < cy + h {
            return i as i32;
        }
        cy += h;
    }
    -1
}

fn path_matches(active: &str, item: Option<&str>) -> bool {
    let Some(item) = item else { return false };
    if active.is_empty() || item.is_empty() {
        return false;
    }
    fn norm(s: &str) -> &str {
        let t = s.trim().trim_end_matches('\\');
        t.strip_prefix("shell:").unwrap_or(t)
    }
    norm(active).eq_ignore_ascii_case(norm(item))
}

fn paint(h: HWND, dc: HDC) {
    use windows::Win32::UI::Controls::{ImageList_Draw, ImageList_GetIconSize, HIMAGELIST, ILD_TRANSPARENT};
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let (cw, ch) = (rc.right, rc.bottom);
    let dpi = dpi_of(h);
    // A paint may arrive while the state is in use; paint again shortly instead of ending the program.
    let Ok(mut states) = STATES.try_borrow_mut() else {
        let _ = unsafe { SetTimer(Some(h), T_REPAINT, 30, None) };
        return;
    };
    let Some(st) = states.get_mut(&(h.0 as isize)) else { return };
    let dark = st.dark;
    let p = chrome::pal(dark);
    let Some(sf) = chrome::Surface::new(cw, ch) else { return };
    let mem = sf.dc;
    chrome::fill(mem, &rc, p.tabrow);
    let acc = chrome::accent_rgb(st.accent);

    let f_lbl = chrome::font(dpi, 9, "Segoe UI Variable Text");
    let f_on = chrome::font_w(dpi, 9, "Segoe UI Variable Text", 600);
    let f_sub = chrome::font(dpi, 8, "Segoe UI Variable Small");
    let f_ico = chrome::font(dpi, 11, "Segoe Fluent Icons");
    let f_chev = chrome::font(dpi, 7, "Segoe Fluent Icons");
    let (mut iw, mut ih) = (px(16, dpi), px(16, dpi));
    if st.himl != 0 {
        // SAFETY: the system image list lives as long as the process.
        let _ = unsafe { ImageList_GetIconSize(HIMAGELIST(st.himl), Some(&mut iw), Some(&mut ih)) };
    }

    let pad_x = px(8, dpi);
    // Measure horizontal extent of the expanded tree so Shift+wheel / touchpad can pan deep or long labels.
    let mut widest = cw;
    for row in &st.flat {
        let tx0 = pad_x + px(6, dpi) + row.depth * px(14, dpi) + px(18, dpi) + iw + px(9, dpi);
        let lbl_tr = crate::lang::tr(&row.label);
        let lw = chrome::text_width(mem, &to_wide(&lbl_tr), f_on);
        widest = widest.max(tx0 + lw + pad_x + px(12, dpi));
    }
    st.max_content_w = widest;
    let max_sx = (widest - cw).max(0);
    if st.scroll_x > max_sx {
        st.scroll_x = max_sx;
        st.scroll_x_f = max_sx as f32;
        st.scroll_x_to = st.scroll_x_to.min(max_sx as f32);
    }
    let sx = st.scroll_x;

    let focused = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == h;
    let left_mid = if max_sx > 0 { DT_LEFT | DT_VCENTER } else { DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS };
    let mut cy = px(6, dpi) - st.scroll;
    for (i, row) in st.flat.iter().enumerate() {
        let rh = row_h(row, dpi);
        let gap = gap_h(row, dpi);
        if cy + rh < 0 {
            cy += rh;
            continue;
        }
        if cy > ch {
            break;
        }
        if row.gap {
            let y = cy + gap / 2;
            chrome::fill(mem, &RECT { left: pad_x + px(8, dpi), top: y, right: cw - pad_x - px(8, dpi), bottom: y + 1 }, p.line);
        }
        let is_hot = st.hover == i as i32 && !st.hover_split;
        // This PC and Network are opened by PIDL and have no path of their own.
        let place = match row.glyph {
            "\u{E7F4}" if row.depth == 0 => Some("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"),
            "\u{E968}" => Some("::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}"),
            _ => None,
        };
        let active = path_matches(&st.active_path, row.path.as_deref().or(place));
        let bx = RECT { left: pad_x, top: cy + gap + px(1, dpi), right: cw - pad_x, bottom: cy + rh - px(1, dpi) };
        if active {
            chrome::round_fill(mem, &bx, px(7, dpi), chrome::blend(p.tabrow, acc, if dark { 0.20 } else { 0.14 }));
        } else if is_hot {
            chrome::round_fill(mem, &bx, px(7, dpi), p.hover);
        }
        let ring = |c: u32, inner: u32| {
            chrome::round_fill(mem, &bx, px(7, dpi), c);
            let e = px(2, dpi).max(1);
            let r = RECT { left: bx.left + e, top: bx.top + e, right: bx.right - e, bottom: bx.bottom - e };
            chrome::round_fill(mem, &r, px(7, dpi) - e, inner);
        };
        if st.drop_row == i as i32 {
            ring(acc, chrome::blend(p.tabrow, acc, 0.28));
        } else if focused && st.key_row == i as i32 {
            ring(p.sub, if active { chrome::blend(p.tabrow, acc, if dark { 0.20 } else { 0.14 }) } else { p.tabrow });
        }
        if active {
            let mid = (bx.top + bx.bottom) / 2;
            let half = px(8, dpi);
            chrome::round_fill(
                mem,
                &RECT { left: bx.left, top: mid - half, right: bx.left + px(3, dpi), bottom: mid + half },
                px(2, dpi),
                acc,
            );
        }

        let saved_dc = unsafe { SaveDC(mem) };
        let _ = unsafe { IntersectClipRect(mem, bx.left + px(4, dpi), bx.top, bx.right - px(4, dpi), bx.bottom) };

        let x0 = bx.left + px(6, dpi) + row.depth * px(14, dpi) - sx;
        let line_b = if row.drive_space.is_some() { bx.top + px(25, dpi) } else { bx.bottom };
        if row.has_children {
            let glyph = if row.expanded { "\u{E70D}" } else { "\u{E76C}" };
            let r = RECT { left: x0, top: bx.top, right: x0 + px(14, dpi), bottom: line_b };
            chrome::text(mem, &r, glyph, if is_hot { p.text } else { p.dim }, f_chev, DT_CENTER | DT_VCENTER);
        }

        let ix = x0 + px(18, dpi);
        let mid = (bx.top + line_b) / 2;
        if row.icon >= 0 && st.himl != 0 {
            // SAFETY: valid image list and memory DC.
            let _ = unsafe { ImageList_Draw(HIMAGELIST(st.himl), row.icon, mem, ix, mid - ih / 2, ILD_TRANSPARENT) };
        } else if row.tint != 0 {
            let d = px(10, dpi);
            let l = ix + (iw - d) / 2;
            chrome::round_fill(mem, &RECT { left: l, top: mid - d / 2, right: l + d, bottom: mid - d / 2 + d }, d / 2, row.tint);
        } else {
            let r = RECT { left: ix, top: bx.top, right: ix + iw, bottom: line_b };
            chrome::text(mem, &r, row.glyph, p.sub, f_ico, DT_CENTER | DT_VCENTER);
        }

        let tx = ix + iw + px(9, dpi);
        let tr = RECT { left: tx, top: bx.top, right: (bx.right - px(8, dpi)).max(tx + widest), bottom: line_b };
        chrome::text(mem, &tr, &row.label, p.text, if active { f_on } else { f_lbl }, left_mid);

        // Usage bar and free space under drives.
        if let Some((used, total)) = row.drive_space.filter(|d| d.1 > 0) {
            let frac = (used as f64 / total as f64).clamp(0.0, 1.0);
            let bh = px(4, dpi).max(3);
            let bar = RECT {
                left: tx,
                top: line_b,
                right: (bx.right - px(10, dpi)).max(tx + px(24, dpi)),
                bottom: line_b + bh,
            };
            chrome::round_fill(mem, &bar, bh / 2, p.sep);
            let fw = (((bar.right - bar.left) as f64) * frac).round() as i32;
            if fw > 0 {
                let c = if frac >= 0.90 { 0xE5484D } else if frac >= 0.80 { 0xE59838 } else { acc };
                chrome::round_fill(mem, &RECT { right: (bar.left + fw.max(bh)).min(bar.right), ..bar }, bh / 2, c);
            }
            // "169 of 475 GB free": the unit is only repeated when the two differ.
            let (free, all) = (fmt_gb(total.saturating_sub(used)), fmt_gb(total));
            let free = match (free.split_once(' '), all.split_once(' ')) {
                (Some((n, a)), Some((_, b))) if a == b => n.to_string(),
                _ => free,
            };
            let cap = format!("{free} of {all} free");
            let sr = RECT { left: tx, top: bar.bottom + px(1, dpi), right: bar.right, bottom: bx.bottom - px(1, dpi) };
            chrome::text(mem, &sr, &cap, p.sub, f_sub, left_mid);
        }
        if saved_dc != 0 {
            let _ = unsafe { RestoreDC(mem, saved_dc) };
        }
        cy += rh;
    }

    // Subtle horizontal scroll indicator along the bottom when wide tree items exceed the sidebar width.
    if max_sx > 0 && (sx > 0 || st.hover >= 0) {
        let track_l = pad_x;
        let track_w = (cw - pad_x * 2).max(px(24, dpi));
        let thumb_w = ((track_w as f64 * (cw as f64 / widest as f64)).round() as i32).clamp(px(22, dpi), track_w);
        let frac = sx as f64 / max_sx as f64;
        let thumb_x = track_l + ((track_w - thumb_w) as f64 * frac).round() as i32;
        let th = px(3, dpi).max(2);
        chrome::round_fill(mem, &RECT { left: thumb_x, top: ch - th - px(2, dpi), right: thumb_x + thumb_w, bottom: ch - px(2, dpi) }, th / 2, p.dim);
    }

    // The splitter is invisible until the pointer reaches it.
    if st.drag_split || st.hover_split {
        let w = px(3, dpi).max(2);
        chrome::round_fill(mem, &RECT { left: cw - w, top: px(10, dpi), right: cw, bottom: ch - px(10, dpi) }, w / 2, acc);
    }

    // SAFETY: both DCs are valid; the fonts were created above.
    unsafe {
        let _ = BitBlt(dc, 0, 0, cw, ch, Some(mem), 0, 0, SRCCOPY);
        for f in [f_lbl, f_on, f_sub, f_ico, f_chev] {
            let _ = DeleteObject(HGDIOBJ(f.0));
        }
    }
}

pub(crate) fn navigate_node(frame: HWND, path: Option<String>, pidl_bytes: Option<Vec<u8>>, new_tab: bool) {
    crate::files::app::fm_with_win(frame, |w| {
        if let Some(ref p) = path {
            if new_tab {
                crate::files::bar::fm_new_tab_at(w, p);
            } else {
                let _ = crate::files::app::fm_navigate_to(w, p, false);
            }
            return;
        }
        if let Some(ref bytes) = pidl_bytes {
            let pidl = unsafe { bytes_to_cotask_pidl(bytes) };
            if !pidl.is_null() {
                if let Some(t) = crate::files::app::fm_active(w) {
                    let _ = crate::files::app::fm_browse(t, pidl);
                }
                crate::files::app::free_pidl(pidl);
            }
        }
    });
}

fn save_sidebar_width(dip: i32) {
    let _ = crate::reg::set_dword(r"Software\AetherRS\Files", "SidebarW", dip.max(SIDEBAR_W_MIN_DIP) as u32);
}

pub(crate) fn load_sidebar_width() -> i32 {
    crate::reg::get_dword(r"Software\AetherRS\Files", "SidebarW")
        .map(|v| (v as i32).clamp(SIDEBAR_W_MIN_DIP, SIDEBAR_W_MAX_DIP))
        .unwrap_or(SIDEBAR_W_DEFAULT_DIP)
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            paint(h, dc);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let on_split = STATES
                .borrow()
                .get(&(h.0 as isize))
                .is_some_and(|st| st.hover_split || st.drag_split);
            if on_split {
                if let Ok(cur) = LoadCursorW(None, IDC_SIZEWE) {
                    let _ = SetCursor(Some(cur));
                    return LRESULT(1);
                }
            }
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let dpi = dpi_of(h);
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let cw = rc.right - rc.left;
            let split_zone = px(SPLITTER_HIT_DIP, dpi);

            let drag_frame = STATES
                .borrow()
                .get(&(h.0 as isize))
                .and_then(|st| st.drag_split.then_some(st.frame));
            if let Some(frame) = drag_frame {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() && ScreenToClient(frame, &mut pt).as_bool() {
                    let new_dip = ((pt.x as i64 * 96) / dpi.max(96) as i64) as i32;
                    let clamped = new_dip.clamp(SIDEBAR_W_MIN_DIP, SIDEBAR_W_MAX_DIP);
                    let moved = crate::files::app::fm_with_win(frame, |w| {
                        let moved = w.sidebar_w != clamped;
                        if moved {
                            w.sidebar_w = clamped;
                            crate::files::app::fm_layout(w);
                        }
                        moved
                    });
                    if moved == Some(true) {
                        crate::files::app::fm_flush_paint(frame);
                    }
                }
                return LRESULT(0);
            }

            let mut changed = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                if !st.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: h,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.tracking = true;
                }
                let on_split = cw > 0 && x >= cw - split_zone;
                let hit = if on_split { -1 } else { hit_row(st, y, dpi) };
                if on_split != st.hover_split || hit != st.hover {
                    st.hover_split = on_split;
                    st.hover = hit;
                    changed = true;
                }
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let mut changed = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                st.tracking = false;
                if st.hover != -1 || st.hover_split {
                    st.hover = -1;
                    st.hover_split = false;
                    changed = true;
                }
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            const MK_SHIFT_BIT: usize = 0x0004;
            const MK_CTRL_BIT: usize = 0x0008;
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            let dpi = dpi_of(h);
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let (cw, ch) = (rc.right - rc.left, rc.bottom - rc.top);
            let horiz = (wp.0 & (MK_SHIFT_BIT | MK_CTRL_BIT)) == MK_SHIFT_BIT;
            let mut start_timer = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                let step = px(48, dpi) as f32;
                if horiz {
                    let max_sx = (st.max_content_w - cw).max(0) as f32;
                    st.scroll_x_to = (st.scroll_x_to - (delta / 120.0) * step).clamp(0.0, max_sx);
                } else {
                    let max_s = (total_height(&st.flat, dpi) - ch).max(0) as f32;
                    st.scroll_to = (st.scroll_to - (delta / 120.0) * step).clamp(0.0, max_s);
                }
                if aether_core::anim::is_enabled() {
                    st.scroll_t = Some(std::time::Instant::now());
                    start_timer = true;
                } else {
                    st.scroll_f = st.scroll_to;
                    st.scroll = st.scroll_f.round() as i32;
                    st.scroll_x_f = st.scroll_x_to;
                    st.scroll_x = st.scroll_x_f.round() as i32;
                }
            }
            if start_timer {
                aether_core::anim::beat(h, 77);
            } else {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEHWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            let dpi = dpi_of(h);
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let cw = rc.right - rc.left;
            let mut start_timer = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                let max_sx = (st.max_content_w - cw).max(0) as f32;
                let step = px(48, dpi) as f32;
                // Positive WM_MOUSEHWHEEL delta tilts right.
                st.scroll_x_to = (st.scroll_x_to + (delta / 120.0) * step).clamp(0.0, max_sx);
                if aether_core::anim::is_enabled() {
                    st.scroll_t = Some(std::time::Instant::now());
                    start_timer = true;
                } else {
                    st.scroll_x_f = st.scroll_x_to;
                    st.scroll_x = st.scroll_x_f.round() as i32;
                }
            }
            if start_timer {
                aether_core::anim::beat(h, 77);
            } else {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == 77 => {
            if !aether_core::anim::beat_taken(h, 77) {
                return LRESULT(0);
            }
            let mut keep = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                let now = std::time::Instant::now();
                let dt = st.scroll_t.map(|t| now.saturating_duration_since(t).as_secs_f32()).unwrap_or(0.016).min(0.05);
                st.scroll_t = Some(now);
                st.scroll_f = aether_core::anim::exp_smooth(st.scroll_f, st.scroll_to, 18.0, dt);
                st.scroll_x_f = aether_core::anim::exp_smooth(st.scroll_x_f, st.scroll_x_to, 18.0, dt);
                let dy = (st.scroll_f - st.scroll_to).abs();
                let dx = (st.scroll_x_f - st.scroll_x_to).abs();
                if dy < 0.5 {
                    st.scroll_f = st.scroll_to;
                } else {
                    keep = true;
                }
                if dx < 0.5 {
                    st.scroll_x_f = st.scroll_x_to;
                } else {
                    keep = true;
                }
                if !keep {
                    st.scroll_t = None;
                }
                st.scroll = st.scroll_f.round() as i32;
                st.scroll_x = st.scroll_x_f.round() as i32;
            }
            if !keep {
                aether_core::anim::beat_end(h, 77);
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let mut done_frame = None;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                if st.drag_split {
                    st.drag_split = false;
                    done_frame = Some(st.frame);
                }
            }
            if let Some(frame) = done_frame {
                if GetCapture() == h {
                    let _ = ReleaseCapture();
                }
                crate::files::app::fm_with_win(frame, |w| save_sidebar_width(w.sidebar_w));
                crate::files::app::fm_refresh_active_view(frame);
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
        }
        0x0215 /* WM_CAPTURECHANGED */ => {
            if let Ok(mut map) = STATES.try_borrow_mut() {
                if let Some(st) = map.get_mut(&(h.0 as isize)) {
                    if st.drag_split {
                        st.drag_split = false;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let dpi = dpi_of(h);
            let mut toggled = false;
            if let Some(n) = node_at(h, y) {
                preload(h, n.index);
            }
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                let idx = hit_row(st, y, dpi);
                if idx >= 0 {
                    toggle_expand(st, idx as usize);
                    toggled = true;
                }
            }
            if toggled {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let dpi = dpi_of(h);
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let cw = rc.right - rc.left;
            if msg == WM_LBUTTONDOWN && cw > 0 && x >= cw - px(SPLITTER_HIT_DIP, dpi) {
                if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                    st.drag_split = true;
                }
                let _ = SetCapture(h);
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }

            let mut toggled_only = false;
            let mut open_row = None;
            let mut nav_target: Option<(HWND, Option<String>, Option<Vec<u8>>)> = None;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                let idx = hit_row(st, y, dpi);
                if idx >= 0 {
                    if let Some(row) = st.flat.get(idx as usize) {
                        let chev_left = px(8, dpi) + px(6, dpi) + row.depth * px(14, dpi) - st.scroll_x;
                        let chev_right = chev_left + px(18, dpi);
                        if msg == WM_LBUTTONDOWN && row.has_children && x >= chev_left - px(4, dpi) && x <= chev_right {
                            open_row = Some(idx);
                            toggled_only = true;
                        } else {
                            let idx_path = row.index_path.clone();
                            let frame = st.frame;
                            if let Some(n) = node_mut(&mut st.roots, &idx_path) {
                                nav_target = Some((frame, n.path.clone(), n.pidl.clone()));
                            }
                        }
                    }
                }
            }
            if let Some(i) = open_row {
                toggle_row(h, i);
            }
            if toggled_only {
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
            if let Some((frame, path, pidl_bytes)) = nav_target {
                navigate_node(frame, path, pidl_bytes, msg == WM_MBUTTONDOWN);
            }
            return LRESULT(0);
        }
        0x0205 /* WM_RBUTTONUP */ => {
            let at = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let frame = STATES.borrow().get(&(h.0 as isize)).map(|st| st.frame);
            if let (Some(frame), Some(n)) = (frame, node_at(h, at.y)) {
                crate::files::navdrop::sidebar_menu(h, frame, n, at);
            }
            return LRESULT(0);
        }
        0x0100 /* WM_KEYDOWN */ => {
            on_key(h, wp.0 as u32);
            return LRESULT(0);
        }
        0x0007 | 0x0008 /* WM_SETFOCUS, WM_KILLFOCUS */ => {
            let _ = InvalidateRect(Some(h), None, false);
        }
        WM_TIMER if wp.0 == T_REPAINT => {
            let _ = KillTimer(Some(h), T_REPAINT);
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        MSG_PINS => {
            rebuild_roots(h);
            return LRESULT(0);
        }
        MSG_LATE => {
            take_late(h);
            return LRESULT(0);
        }
        0x0002 /* WM_DESTROY */ => crate::files::navdrop::revoke(h),
        0x002B | 0x002C | 0x0117 | 0x0120 => {
            if let Some(r) = crate::files::foreign::menu_msg(msg, wp) {
                return r;
            }
        }
        WM_NCDESTROY => {
            STATES.borrow_mut().remove(&(h.0 as isize));
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub(crate) fn create(frame: HWND, dark: bool, accent: COLORREF) -> HWND {
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls = to_wide_z(CLASS_NAME);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassExW(&wc) };
    let h = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
            0,
            0,
            0,
            0,
            Some(frame),
            None,
            Some(inst.into()),
            None,
        )
    }
    .unwrap_or_default();
    if !h.0.is_null() {
        let mut st = SbState {
            frame,
            roots: Vec::new(),
            gen: 0,
            flat: Vec::new(),
            active_path: String::new(),
            hover: -1,
            hover_split: false,
            drag_split: false,
            scroll: 0,
            scroll_f: 0.0,
            scroll_to: 0.0,
            scroll_x: 0,
            scroll_x_f: 0.0,
            scroll_x_to: 0.0,
            max_content_w: 0,
            scroll_t: None,
            tracking: false,
            drop_row: -1,
            key_row: -1,
            himl: 0,
            dark,
            accent,
        };
        rebuild_flat(&mut st);
        STATES.borrow_mut().insert(h.0 as isize, st);
        // The folder view loads meanwhile; `settle` collects the result just before the window shows.
        load_roots(h, 0);
        crate::files::navdrop::register(h, true);
        check_pins(h);
    }
    h
}

pub(crate) fn set_theme(h: HWND, dark: bool, accent: COLORREF) {
    if h.0.is_null() {
        return;
    }
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        st.dark = dark;
        st.accent = accent;
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

pub(crate) fn set_active_path(h: HWND, path: &str) {
    if h.0.is_null() {
        return;
    }
    let mut changed = false;
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        if !st.active_path.eq_ignore_ascii_case(path) {
            st.active_path = path.to_string();
            changed = true;
        }
    }
    if changed {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

/// Rebuild drives / MTP connected devices / OneDrive (called on F5 and WM_DEVICECHANGE).
pub(crate) fn refresh_drives(h: HWND) {
    if h.0.is_null() {
        return;
    }
    rebuild_roots(h);
    check_pins(h);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::POINTL;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::System::Ole::{OleInitialize, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE};
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, DispatchMessageW, PeekMessageW, SetWindowPos, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOZORDER, WS_POPUP};

    fn dir_node(label: &str, path: &Path) -> TreeNode {
        let p = path.to_string_lossy().into_owned();
        TreeNode {
            icon: -1,
            tint: 0,
            label: label.into(),
            glyph: "\u{E8B7}",
            has_children: dir_has_subdirs(&p),
            path: Some(p),
            pidl: None,
            drive_space: None,
            expanded: false,
            loaded: false,
            children: Vec::new(),
        }
    }

    /// The sidebar state belongs to one UI thread, so these tests take turns.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A never shown sidebar holding only `nodes`.
    fn sidebar_with(nodes: Vec<TreeNode>) -> (HWND, HWND) {
        unsafe {
            let _ = OleInitialize(None);
            let frame = CreateWindowExW(
                WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), PCWSTR::null(), WS_POPUP, 0, 0, 400, 400, None, None, None, None,
            )
            .unwrap();
            let h = create(frame, true, COLORREF(0));
            // The real folders come first, also on a slow PC; they must not arrive in the middle of a test.
            settle(h, 20_000);
            let _ = SetWindowPos(h, None, 0, 0, 300, 400, SWP_NOZORDER | SWP_NOACTIVATE);
            let mut s = STATES.borrow_mut();
            let st = s.get_mut(&(h.0 as isize)).unwrap();
            st.roots = nodes;
            st.gen += 1; // a slow first load must not replace them
            rebuild_flat(st);
            (frame, h)
        }
    }

    fn screen_of_row(h: HWND, row: i32) -> POINTL {
        let dpi = dpi_of(h);
        let mut p = POINT { x: px(60, dpi), y: px(6, dpi) + px(32, dpi) * row + px(16, dpi) };
        let _ = unsafe { ClientToScreen(h, &mut p) };
        POINTL { x: p.x, y: p.y }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("aether-side-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn dropping_a_file_on_a_row_copies_it_there() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let d = scratch("drop");
        let (a, b, src) = (d.join("a"), d.join("b"), d.join("note.txt"));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        std::fs::write(&src, b"hello").unwrap();
        let (frame, h) = sidebar_with(vec![dir_node("a", &a), dir_node("b", &b)]);
        let t = crate::files::navdrop::new_target(h, true);
        let data = crate::files::openwith::data_object_for_path(&src).unwrap();
        let both = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0);
        const CTRL_LEFT: MODIFIERKEYS_FLAGS = MODIFIERKEYS_FLAGS(0x0008 | 0x0001);
        unsafe {
            let mut e = both;
            t.DragEnter(&data, CTRL_LEFT, screen_of_row(h, 0), &mut e).unwrap();
            assert_eq!(e, DROPEFFECT_COPY);
            assert_eq!(STATES.borrow().get(&(h.0 as isize)).unwrap().drop_row, 0);
            e = both;
            t.DragOver(CTRL_LEFT, screen_of_row(h, 1), &mut e).unwrap();
            assert_eq!(STATES.borrow().get(&(h.0 as isize)).unwrap().drop_row, 1);
            // Below the last row nothing accepts the drop.
            e = both;
            t.DragOver(CTRL_LEFT, screen_of_row(h, 8), &mut e).unwrap();
            assert_eq!(e.0, 0);
            e = both;
            t.DragOver(CTRL_LEFT, screen_of_row(h, 1), &mut e).unwrap();
            e = both;
            t.Drop(&data, MODIFIERKEYS_FLAGS(0x0008), screen_of_row(h, 1), &mut e).unwrap();
            // The shell copies in the background.
            for _ in 0..100 {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                if b.join("note.txt").exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert_eq!(std::fs::read(b.join("note.txt")).unwrap(), b"hello");
            assert!(src.exists() && !a.join("note.txt").exists());
            assert_eq!(STATES.borrow().get(&(h.0 as isize)).unwrap().drop_row, -1);
            let _ = DestroyWindow(frame);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn arrow_keys_open_and_close_branches() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let d = scratch("keys");
        std::fs::create_dir_all(d.join("a").join("inner")).unwrap();
        std::fs::create_dir_all(d.join("b")).unwrap();
        let (frame, h) = sidebar_with(vec![dir_node("a", &d.join("a")), dir_node("b", &d.join("b"))]);
        let state = || STATES.borrow().get(&(h.0 as isize)).map(|s| (s.key_row, s.flat.len())).unwrap();
        STATES.borrow_mut().get_mut(&(h.0 as isize)).unwrap().key_row = 0;
        on_key(h, 0x27); // Right opens
        assert_eq!(state(), (0, 3));
        on_key(h, 0x27); // Right again enters
        assert_eq!(state(), (1, 3));
        on_key(h, 0x25); // Left goes to the parent
        assert_eq!(state(), (0, 3));
        on_key(h, 0x25); // Left closes
        assert_eq!(state(), (0, 2));
        on_key(h, 0x23);
        on_key(h, 0x28); // Down stops at the end
        assert_eq!(state(), (1, 2));
        let _ = unsafe { DestroyWindow(frame) };
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A folder that answers too late does not hold the window up, and opens once it is there.
    #[test]
    fn a_slow_folder_opens_later() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let mut n = dir_node("Slow", Path::new(r"C:\slow"));
        (n.loaded, n.has_children, n.children) = (false, true, Vec::new());
        let (frame, h) = sidebar_with(vec![n.clone()]);
        let key = h.0 as isize;
        let t = std::time::Instant::now();
        let got = off_thread(h, 60, move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            n.children = vec![dir_node("Inside", Path::new(r"C:\slow\inside"))];
            n.loaded = true;
            Late::Children { h: key, at: vec![0], node: n, himl: 0 }
        });
        assert!(got.is_none() && t.elapsed().as_millis() < 300, "the caller must not wait for the disk");
        let rows = || STATES.borrow().get(&key).unwrap().flat.iter().map(|r| r.label.clone()).collect::<Vec<_>>();
        assert_eq!(rows(), ["Slow"]);
        let mut m = MSG::default();
        while t.elapsed().as_millis() < 3000 && rows().len() < 2 {
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(rows(), ["Slow", "Inside"]);
        let _ = unsafe { DestroyWindow(frame) };
    }
}
