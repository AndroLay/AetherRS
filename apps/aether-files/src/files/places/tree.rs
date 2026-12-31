//! The rows of the sidebar: reads folders, drives, and places, and finds their icons.

use std::ffi::c_void;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_ComputerFolder, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
    FOLDERID_NetworkFolder, FOLDERID_Pictures, FOLDERID_RecycleBinFolder, FOLDERID_Videos, IEnumIDList, ILCombine,
    ILGetSize, IShellFolder, KF_FLAG_DEFAULT, SHBindToObject, SHCONTF_FOLDERS, SHGDN_NORMAL, SHGetKnownFolderIDList,
    SHGetKnownFolderPath, StrRetToStrW,
};
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::core::{GUID, PCWSTR, PWSTR};

use aether_core::few::SortFew;
use crate::files::places::cloud::detect_cloud_dirs;
use crate::files::places::linux;
use crate::files::places::pins::known_pins;
use crate::files::state::HOME_ADDRESS;
use crate::files::win::bytes_to_cotask_pidl;
use crate::wide::{pcw, to_wide_z};

#[derive(Clone)]
pub(crate) struct TreeNode {
    /// Index in the system image list; ICON_UNSET until `resolve_icons` runs, negative = draw `glyph`.
    pub(crate) icon: i32,
    /// Tag color (0xRRGGBB), 0 for everything else.
    pub(crate) tint: u32,
    pub(crate) label: String,
    pub(crate) glyph: &'static str,
    pub(crate) path: Option<String>,
    /// Serialized absolute PIDL bytes (supports virtual folders & MTP USB phones/cameras).
    pub(crate) pidl: Option<Vec<u8>>,
    /// For drives/flashdrives: `(used_bytes, total_bytes)` -> draws Dolphin-style thin usage bar.
    pub(crate) drive_space: Option<(u64, u64)>,
    pub(crate) has_children: bool,
    pub(crate) expanded: bool,
    pub(crate) loaded: bool,
    pub(crate) children: Vec<TreeNode>,
}

const ICON_UNSET: i32 = -2;

pub(crate) struct FlatRow {
    pub(crate) icon: i32,
    pub(crate) tint: u32,
    /// First row of a new section: a thin divider is drawn above it.
    pub(crate) gap: bool,
    /// Path of indices into `roots` tree (e.g. `[2, 0, 3]`).
    pub(crate) index_path: Vec<usize>,
    pub(crate) depth: i32,
    pub(crate) label: String,
    pub(crate) glyph: &'static str,
    pub(crate) path: Option<String>,
    pub(crate) has_children: bool,
    pub(crate) expanded: bool,
    pub(crate) drive_space: Option<(u64, u64)>,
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

pub(crate) fn dir_has_subdirs(dir: &str) -> bool {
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

/// Everything in This PC with a large icon, for its own page (this_pc.rs). Can take seconds.
pub(crate) fn places() -> Vec<crate::files::places::this_pc::Place> {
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
            crate::files::places::this_pc::Place {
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

pub(crate) fn build_roots() -> Vec<TreeNode> {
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

    // 5. Linux: its folders are read when somebody opens one
    let systems = linux::systems();
    if !systems.is_empty() {
        let node = |label: String, path: String, icon: i32, children: Vec<TreeNode>| TreeNode {
            icon,
            tint: 0,
            label,
            glyph: "\u{E756}",
            path: Some(path),
            pidl: None,
            drive_space: None,
            has_children: true,
            expanded: false,
            loaded: !children.is_empty(),
            children,
        };
        // No picture from Windows for one system: asking for it would start Linux.
        let kids = systems.into_iter().map(|(name, path)| node(name, path, -1, Vec::new())).collect();
        roots.push(node("Linux".into(), linux::ALL.into(), ICON_UNSET, kids));
    }

    // 6. Recycle Bin (always visible in Explorer navigation pane)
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

    // 7. File Tags (local lightweight tags in file-tags.ini)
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

pub(crate) fn flatten_nodes(nodes: &[TreeNode], depth: i32, prefix: &mut Vec<usize>, out: &mut Vec<FlatRow>) {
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
pub(crate) fn resolve_icons(nodes: &mut [TreeNode], himl: &mut isize) {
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

/// Read a node's subfolders the first time it is opened.
pub(crate) fn load_children(n: &mut TreeNode) {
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
