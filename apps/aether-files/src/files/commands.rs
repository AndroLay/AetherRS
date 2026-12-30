//! Copy, cut, paste, delete, rename, properties: what a button, a key, or a menu can ask for by name.

use std::ffi::c_void;

use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, CMF_NORMAL, CMINVOKECOMMANDINFO, GCS_VERBW, IContextMenu,
    IFolderView2, IShellItemArray, IShellView, SIGDN_FILESYSPATH, SVGIO_ALLVIEW, SVGIO_BACKGROUND, SVSI_DESELECT,
    SVSI_SELECT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW, MIIM_ID, MIIM_SUBMENU,
    SW_SHOWNORMAL,
};
use windows::core::{Interface, PCSTR, PSTR};

use crate::files::state::FmWin;
use crate::files::win::{clip_set, cur_path, fm_active, fm_current_view, fm_status, folder_view, free_pidl};
use crate::wide::to_wide;

/// Try pasting clipboard files (`CF_HDROP`) into the active filesystem folder via `aethercopy.exe`
/// when `[apps] copy` is enabled. Returns `true` if handed off, `false` to fall back to shell paste.
fn try_aethercopy_paste(w: &mut FmWin) -> bool {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::UI::Shell::{DragQueryFileW, SHGetPathFromIDListW, HDROP};

    let copy_exe = if aether_shell_core::programs::apps::enabled(&aether_shell_core::programs::apps::COPY_DLG) {
        aether_shell_core::programs::apps::exe_path(&aether_shell_core::programs::apps::COPY_DLG)
    } else {
        let local = crate::log::exe_dir().join("aethercopy.exe");
        if local.is_file() {
            local
        } else {
            return false;
        }
    };
    let mut dst_buf = [0u16; 260];
    let has_dst = match fm_active(w) {
        Some(tab) if !tab.cur.is_null() => unsafe { SHGetPathFromIDListW(tab.cur, &mut dst_buf) }.as_bool(),
        _ => false,
    };
    if !has_dst {
        return false;
    }
    let dst_len = dst_buf.iter().position(|&c| c == 0).unwrap_or(dst_buf.len());
    let dst = String::from_utf16_lossy(&dst_buf[..dst_len]);
    if dst.is_empty() || !std::path::Path::new(&dst).is_dir() {
        return false;
    }

    let mut sources: Vec<String> = Vec::new();
    let mut is_move = false;
    unsafe {
        if OpenClipboard(Some(w.h)).is_err() {
            return false;
        }
        if let Ok(hdrop_h) = GetClipboardData(15 /* CF_HDROP */) {
            if !hdrop_h.0.is_null() {
                let hdrop = HDROP(hdrop_h.0);
                let count = DragQueryFileW(hdrop, u32::MAX, None);
                for i in 0..count {
                    let need = DragQueryFileW(hdrop, i, None);
                    if need > 0 {
                        let mut b = vec![0u16; need as usize + 1];
                        let got = DragQueryFileW(hdrop, i, Some(&mut b)) as usize;
                        if got > 0 {
                            let p = String::from_utf16_lossy(&b[..got]);
                            if std::path::Path::new(&p).exists() {
                                sources.push(p);
                            }
                        }
                    }
                }
            }
        }
        let fmt_w = to_wide("Preferred DropEffect");
        let fmt = RegisterClipboardFormatW(windows::core::PCWSTR(fmt_w.as_ptr()));
        if fmt != 0 {
            if let Ok(heff) = GetClipboardData(fmt) {
                if !heff.0.is_null() {
                    let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(heff.0)) as *const u32;
                    if !ptr.is_null() {
                        is_move = (*ptr & 2 /* DROPEFFECT_MOVE */) != 0;
                        let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(heff.0));
                    }
                }
            }
        }
        let _ = CloseClipboard();
    }
    if sources.is_empty() {
        return false;
    }
    let mut cmd = std::process::Command::new(copy_exe);
    if is_move {
        cmd.arg("--move");
    }
    cmd.arg(format!("--to={dst}"));
    for s in &sources {
        cmd.arg(s);
    }
    if cmd.spawn().is_ok() {
        fm_status(w, if is_move { "Moving files..." } else { "Copying files..." }, false);
        return true;
    }
    false
}

/// Run a canonical verb (cut, copy, paste, delete, rename, NewFolder)
/// through the shell context menu. `background` = the folder background menu; otherwise = the selected items.
pub(crate) fn fm_run_verb(w: &mut FmWin, background: bool, verb: &[u16]) {
    let verb_s = String::from_utf16_lossy(verb).trim_end_matches('\0').to_string();
    if background && verb_s.eq_ignore_ascii_case("paste") {
        if try_aethercopy_paste(w) {
            return;
        }
    }
    if !background && verb_s.eq_ignore_ascii_case("delete") && !crate::files::win::in_recycle_bin(w) {
        let shift = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT.0 as i32) } < 0;
        crate::files::ops::delete::delete_selection(w, shift);
        return;
    }
    let in_bin = crate::files::win::in_recycle_bin(w);
    if !background && !in_bin && matches!(verb_s.as_str(), "cut" | "copy") {
        let ok = crate::files::ops::transfer::to_clipboard(w, verb_s == "cut");
        fm_status(w, if ok { "" } else { "Select an item first" }, !ok);
        return;
    }
    if !background && verb_s == "rename" {
        if !crate::files::ops::rename::rename_begin(w) {
            crate::files::ops::rename::rename_focused(w);
        }
        return;
    }
    // The menus of other programs stay outside. In the Recycle Bin there is only Windows' own, and sharing needs this
    // window.
    if !in_bin && verb_s != "Windows.ModernShare" {
        let what = if background {
            fm_active(w).and_then(|t| crate::files::foreign::inside(t.cur))
        } else {
            crate::files::win::selection(w).and_then(|a| crate::files::foreign::all(&a))
        };
        if let Some(what) = what {
            if verb_s != "properties" {
                crate::files::ops::undo::mark_shell_op();
            }
            if aether_shell_core::links::foreign_menu::verb(what, &verb_s) {
                fm_status(w, "", false);
                return;
            }
        }
    }
    // Non-mutating verbs (cut/copy/properties/undelete) must not invalidate newer entries on the undo stack.
    if !matches!(verb_s.to_ascii_lowercase().as_str(), "copy" | "cut" | "properties" | "undelete") {
        crate::files::ops::undo::mark_shell_op();
    }
    let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) else {
        return;
    };
    let cm = if background {
        unsafe { sv.GetItemObject::<IContextMenu>(SVGIO_BACKGROUND) }.ok()
    } else {
        fm_selection_menu(&sv)
    };
    let Some(cm) = cm else {
        let msg = if background {
            "This command is not available in this folder"
        } else {
            "Select an item first"
        };
        fm_status(w, msg, true);
        return;
    };
    let menu = unsafe { CreatePopupMenu() }.ok();
    let mut id = 0u32;
    if let Some(menu) = menu {
        // The QueryContextMenu HRESULT is ignored, same as C. Id range 1..=0x7FFF.
        let _ = unsafe { cm.QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL) };
        id = fm_find_verb(&cm, menu, verb);
    }
    let mut ok = false;
    if id != 0 {
        let mut ici: CMINVOKECOMMANDINFO = unsafe { std::mem::zeroed() }; // SAFETY: C POD struct; zero is a valid value.
        ici.cbSize = std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32;
        ici.hwnd = w.h;
        // MAKEINTRESOURCEA(id - 1): the offset from idCmdFirst = 1.
        ici.lpVerb = PCSTR((id - 1) as usize as *const u8);
        ici.nShow = SW_SHOWNORMAL.0;
        ok = unsafe { cm.InvokeCommand(&ici) }.is_ok();
    }
    if let Some(menu) = menu {
        let _ = unsafe { DestroyMenu(menu) };
    }
    drop(cm);
    drop(sv);
    if ok {
        fm_status(w, "", false);
    } else if id != 0 {
        fm_status(w, "The command failed", true);
    } else {
        fm_status(w, "This command is not available in this folder", true);
    }
}

/// Context menu of the selected items; None when nothing is selected.
fn fm_selection_menu(sv: &IShellView) -> Option<IContextMenu> {
    let fv: IFolderView2 = sv.cast().ok()?;
    let psia = unsafe { fv.GetSelection(false) }.ok()?;
    if unsafe { psia.GetCount() }.unwrap_or(0) == 0 {
        return None;
    }
    unsafe { psia.BindToHandler::<_, IContextMenu>(None::<&IBindCtx>, &BHID_SFUIObject) }.ok()
}

/// Find the command id (1..=0x7FFF) whose canonical verb equals `verb`;
/// recursive into submenus. 0 when not found.
fn fm_find_verb(cm: &IContextMenu, menu: HMENU, verb: &[u16]) -> u32 {
    let n = unsafe { GetMenuItemCount(Some(menu)) };
    for i in 0..n {
        let mut mi: MENUITEMINFOW = unsafe { std::mem::zeroed() }; // SAFETY: C POD struct; zero is a valid value.
        mi.cbSize = std::mem::size_of::<MENUITEMINFOW>() as u32;
        mi.fMask = MIIM_ID | MIIM_SUBMENU;
        if unsafe { GetMenuItemInfoW(menu, i as u32, true, &mut mi) }.is_err() {
            continue;
        }
        if !mi.hSubMenu.0.is_null() {
            let sub = fm_find_verb(cm, mi.hSubMenu, verb);
            if sub != 0 {
                return sub;
            }
            continue;
        }
        if !(1..=0x7FFF).contains(&mi.wID) {
            continue;
        }
        let mut buf = [0u16; 128];
        let got = unsafe {
            cm.GetCommandString((mi.wID - 1) as usize, GCS_VERBW, None, PSTR(buf.as_mut_ptr() as *mut u8), 128)
        };
        if got.is_ok() && wide_eq_icase(&buf, verb) {
            return mi.wID;
        }
    }
    0
}

/// UTF-16 comparison ignoring ASCII case (replaces `_wcsicmp` for ASCII verbs). A trailing NUL is ignored.
fn wide_eq_icase(buf: &[u16], verb: &[u16]) -> bool {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let verb = verb.strip_suffix(&[0u16]).unwrap_or(verb);
    buf[..len].iter().map(|&c| fold_ascii(c)).eq(verb.iter().map(|&c| fold_ascii(c)))
}

fn fold_ascii(c: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&c) {
        c + 32
    } else {
        c
    }
}

pub(crate) fn select_all(w: &mut FmWin, mode: u8) {
    let Some(fv) = folder_view(w) else { return };
    let n = unsafe { fv.ItemCount(SVGIO_ALLVIEW) }.unwrap_or(0);
    for i in 0..n {
        let flag = match mode {
            0 => SVSI_SELECT.0,
            1 => SVSI_DESELECT.0,
            _ => {
                // Invert: check the selection state per item (child PIDL relative to IFolderView::Item).
                let sel = match unsafe { fv.Item(i) } {
                    Ok(p) => {
                        let s = unsafe { fv.GetSelectionState(p) }.unwrap_or(0);
                        free_pidl(p);
                        s & SVSI_SELECT.0 as u32 != 0
                    }
                    Err(_) => false,
                };
                if sel {
                    SVSI_DESELECT.0
                } else {
                    SVSI_SELECT.0
                }
            }
        };
        let _ = unsafe { fv.SelectItem(i, flag as u32) };
    }
    crate::files::nav::refresh::fm_refresh_selection(w);
}

/// Format variants for Advanced Copy Path (`B1` / `71-1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyPathKind {
    Quoted,
    Unquoted,
    FileName,
    ParentDir,
    FileUri,
    WslPath,
}

/// Format a filesystem path according to `CopyPathKind`.
pub fn format_path_as(path: &std::path::Path, kind: CopyPathKind) -> String {
    let raw = path.to_string_lossy();
    match kind {
        CopyPathKind::Quoted => format!("\"{raw}\""),
        CopyPathKind::Unquoted => raw.into_owned(),
        CopyPathKind::FileName => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.into_owned()),
        CopyPathKind::ParentDir => path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.into_owned()),
        CopyPathKind::FileUri => {
            let slash = raw.replace('\\', "/");
            let mut enc = String::with_capacity(slash.len() + 16);
            enc.push_str("file:///");
            for b in slash.trim_start_matches('/').bytes() {
                match b {
                    b' ' => enc.push_str("%20"),
                    b'#' => enc.push_str("%23"),
                    b'%' => enc.push_str("%25"),
                    b'?' => enc.push_str("%3F"),
                    _ => enc.push(b as char),
                }
            }
            enc
        }
        CopyPathKind::WslPath => {
            let b = raw.as_bytes();
            if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
                let drive = (b[0] as char).to_ascii_lowercase();
                let rest = raw[2..].replace('\\', "/");
                let rest = rest.trim_start_matches('/');
                if rest.is_empty() {
                    format!("/mnt/{drive}")
                } else {
                    format!("/mnt/{drive}/{rest}")
                }
            } else {
                raw.replace('\\', "/")
            }
        }
    }
}

/// Copy paths of the selected items (or active folder) in any `CopyPathKind` format (`B1`).
pub(crate) fn copy_path_as(w: &mut FmWin, kind: CopyPathKind) {
    let mut out: Vec<String> = Vec::new();
    if let Some(fv) = folder_view(w) {
        if let Ok(arr) = unsafe { fv.GetSelection(false) } {
            let arr: IShellItemArray = arr;
            let n = unsafe { arr.GetCount() }.unwrap_or(0);
            for i in 0..n {
                if let Ok(it) = unsafe { arr.GetItemAt(i) } {
                    if let Ok(s) = unsafe { it.GetDisplayName(SIGDN_FILESYSPATH) } {
                        let p = String::from_utf16_lossy(unsafe { s.as_wide() });
                        out.push(format_path_as(std::path::Path::new(&p), kind));
                        unsafe { CoTaskMemFree(Some(s.0 as *const c_void)) };
                    }
                }
            }
        }
    }
    if out.is_empty() {
        let p = cur_path(w);
        if !p.is_empty() {
            out.push(format_path_as(std::path::Path::new(&p), kind));
        }
    }
    if out.is_empty() {
        fm_status(w, "This location has no file path", true);
        return;
    }
    let n = out.len();
    if clip_set(w.h, &out.join("\r\n")) {
        fm_status(w, &if n == 1 { "Path copied".to_string() } else { format!("{} paths copied", n) }, false);
    }
}

/// Ctrl+Shift+C: copy the paths of the selected items (quoted, one per line) or the active folder, like "Copy as path".
pub(crate) fn copy_path(w: &mut FmWin) {
    copy_path_as(w, CopyPathKind::Quoted);
}
