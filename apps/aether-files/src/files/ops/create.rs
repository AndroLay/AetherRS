//! New folders and files, and duplicates.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::{
    FileOperation, FOF_ALLOWUNDO, FOF_NOCONFIRMMKDIR, FOF_RENAMEONCOLLISION, IFileOperation, IFolderView2,
};
use windows::core::{HSTRING, Interface};

use crate::files::ops::undo::{ingest_copy_journal, item_of, notify_dir_changed, now_ms, push_undo, UndoOp};
use crate::files::state::FmWin;
use crate::files::win::{fm_active, fm_status, selection_paths};

/// (base name, ".ext") — folders do not get their extension split.
pub(crate) fn split_name(p: &Path) -> (String, String) {
    let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if p.is_dir() {
        return (name, String::new());
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name, String::new()),
    }
}

pub(crate) fn file_op(owner: HWND, flags: u32) -> windows::core::Result<IFileOperation> {
    // SAFETY: COM STA on the UI thread.
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOwnerWindow(owner)?;
        op.SetOperationFlags(
            windows::Win32::UI::Shell::FILEOPERATION_FLAGS(FOF_ALLOWUNDO.0 | FOF_NOCONFIRMMKDIR.0 | flags | 0x2000_0000),
        )?;
        Ok(op)
    }
}

/// Create a unique "New Text Document.txt" in the active folder (undoable with Ctrl+Z).
pub(crate) fn new_text_file(w: &mut FmWin) {
    let dir_s = crate::files::win::cur_path(w);
    if dir_s.is_empty() {
        return;
    }
    let dir = PathBuf::from(&dir_s);
    if !dir.is_dir() {
        return;
    }
    ingest_copy_journal();
    let mut name = "New Text Document.txt".to_string();
    let mut k = 2u32;
    while dir.join(&name).exists() && k < 10_000 {
        name = format!("New Text Document ({k}).txt");
        k += 1;
    }
    let target = dir.join(&name);
    let ok = (|| -> windows::core::Result<()> {
        let op = file_op(w.h, 0)?;
        let Some(dest) = item_of(&dir) else {
            return Err(windows::core::Error::from_win32());
        };
        unsafe {
            op.NewItem(
                &dest,
                windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL.0,
                &HSTRING::from(name.as_str()),
                None,
                None,
            )?;
            op.PerformOperations()
        }
    })()
    .is_ok()
        || std::fs::File::create(&target).is_ok();
    if ok {
        push_undo(now_ms(), UndoOp::Create { created: vec![target] });
        notify_dir_changed(&dir);
        crate::files::nav::refresh::fm_nav_refresh(w);
        fm_status(w, &format!("Created {name}"), false);
    }
}

/// Ctrl+Shift+N / New folder: create a unique "New folder" in the active directory via IFileOperation
/// (so Ctrl+Z undo works), ensure it is visible in DefView without duplicates, and enter inline rename (F2).
pub(crate) fn new_folder(w: &mut FmWin) {
    let dir_s = crate::files::win::cur_path(w);
    if dir_s.is_empty() {
        fm_status(w, "Cannot create a new folder in this location", true);
        return;
    }
    let dir = PathBuf::from(&dir_s);
    if !dir.is_dir() {
        fm_status(w, "Cannot create a new folder in this location", true);
        return;
    }
    let mut name = "New folder".to_string();
    let mut k = 2u32;
    while dir.join(&name).exists() && k < 10_000 {
        name = format!("New folder ({k})");
        k += 1;
    }
    let created = (|| -> windows::core::Result<()> {
        let op = file_op(w.h, 0)?;
        let Some(dest) = item_of(&dir) else {
            return Err(windows::core::Error::from_win32());
        };
        unsafe {
            op.NewItem(
                &dest,
                windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY.0,
                &HSTRING::from(name.as_str()),
                None,
                None,
            )?;
            op.PerformOperations()
        }
    })()
    .is_ok()
        || std::fs::create_dir(dir.join(&name)).is_ok();

    if !created {
        fm_status(w, "Could not create new folder", true);
        return;
    }
    ingest_copy_journal();
    push_undo(now_ms(), UndoOp::Create { created: vec![dir.join(&name)] });

    // Focus the view, ensure the new folder appears (when explorer.exe is off), and start inline rename.
    if let Some(t) = fm_active(w) {
        crate::files::layout::fm_focus_view(t);
        if let Some(sv) = crate::files::win::fm_current_view(t) {
            unsafe {
                use windows::Win32::System::Com::CoTaskMemFree;
                use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
                use windows::Win32::UI::Shell::{
                    IFolderView, IShellFolder, IShellFolderView, StrRetToStrW, SHGDNF, SHGDN_FORPARSING,
                    SHGDN_INFOLDER, SVGIO_ALLVIEW, SVSI_DESELECTOTHERS, SVSI_EDIT, SVSI_ENSUREVISIBLE,
                    SVSI_FOCUSED, SVSI_SELECT,
                };
                if let (Ok(fv2), Ok(fv), Ok(sfv)) = (
                    sv.cast::<IFolderView2>(),
                    sv.cast::<IFolderView>(),
                    sv.cast::<IShellFolderView>(),
                ) {
                    if let Ok(sf) = fv.GetFolder::<IShellFolder>() {
                        let find_idx = |fv: &IFolderView, sf: &IShellFolder, target: &str| -> Option<i32> {
                            let n = fv.ItemCount(SVGIO_ALLVIEW).unwrap_or(0);
                            for i in 0..n {
                                if let Ok(p) = fv.Item(i) {
                                    let mut sr = STRRET::default();
                                    let matched = sf
                                        .GetDisplayNameOf(p, SHGDNF(SHGDN_INFOLDER.0 | SHGDN_FORPARSING.0), &mut sr)
                                        .is_ok()
                                        && {
                                            let mut pw = windows::core::PWSTR::null();
                                            let ok = StrRetToStrW(&mut sr, Some(p), &mut pw).is_ok();
                                            let m = ok
                                                && pw
                                                    .to_string()
                                                    .is_ok_and(|s| s.eq_ignore_ascii_case(target));
                                            if ok {
                                                CoTaskMemFree(Some(pw.0 as *const _));
                                            }
                                            m
                                        };
                                    CoTaskMemFree(Some(p as *const _));
                                    if matched {
                                        return Some(i);
                                    }
                                }
                            }
                            None
                        };

                        let mut idx = find_idx(&fv, &sf, &name);
                        if idx.is_none() {
                            let wn = crate::wide::to_wide_z(&name);
                            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                            if sf
                                .ParseDisplayName(
                                    HWND::default(),
                                    None,
                                    windows::core::PCWSTR(wn.as_ptr()),
                                    None,
                                    &mut pidl,
                                    std::ptr::null_mut(),
                                )
                                .is_ok()
                                && !pidl.is_null()
                            {
                                let _ = sfv.AddObject(pidl);
                                CoTaskMemFree(Some(pidl as *const _));
                                idx = find_idx(&fv, &sf, &name);
                            }
                        }
                        if let Some(i) = idx {
                            let flags = (SVSI_SELECT.0
                                | SVSI_DESELECTOTHERS.0
                                | SVSI_FOCUSED.0
                                | SVSI_ENSUREVISIBLE.0
                                | SVSI_EDIT.0) as u32;
                            let _ = fv2.SelectItem(i, flags);
                        }
                    }
                }
            }
        }
    }
    fm_status(w, &format!("Created {name}"), false);
}

/// Ctrl+Shift+D: a copy of each selected item next to it.
pub(crate) fn duplicate(w: &mut FmWin) {
    let paths = selection_paths(w);
    if paths.is_empty() {
        fm_status(w, "Select files or folders to duplicate", true);
        return;
    }
    ingest_copy_journal();
    let mut created_list: Vec<PathBuf> = Vec::new();
    let res = (|| -> windows::core::Result<()> {
        let op = file_op(w.h, FOF_RENAMEONCOLLISION.0)?;
        for p in &paths {
            let (Some(dir), Some(item)) = (p.parent(), item_of(p)) else { continue };
            let Some(dest) = item_of(dir) else { continue };
            let (stem, ext) = split_name(p);
            let mut name = format!("{stem} - Copy{ext}");
            let mut k = 2;
            while dir.join(&name).exists() {
                name = format!("{stem} - Copy ({k}){ext}");
                k += 1;
            }
            created_list.push(dir.join(&name));
            // SAFETY: valid item and destination folder; the name is copied by IFileOperation.
            unsafe { op.CopyItem(&item, &dest, &HSTRING::from(name.as_str()), None)? };
        }
        // SAFETY: operation owned by the UI thread.
        unsafe { op.PerformOperations() }
    })();
    if let Some(t) = fm_active(w) {
        crate::files::layout::fm_focus_view(t);
    }
    match res {
        Ok(()) => {
            let made: Vec<PathBuf> = created_list.into_iter().filter(|p| p.exists()).collect();
            if !made.is_empty() {
                push_undo(now_ms(), UndoOp::Create { created: made });
            }
            fm_status(w, &format!("{} item(s) duplicated", paths.len()), false);
        }
        Err(e) => fm_status(w, &format!("Could not duplicate: {}", e.message()), true),
    }
}

/// Folders pinned to Quick access (`System.Home.IsPinned`), as parsing paths without a trailing `\`.
/// `dir\\stem+ext`, or with " (2)", " (3)", ... when that is taken.
pub(crate) fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}{ext}"));
    let mut k = 2;
    while p.exists() {
        p = dir.join(format!("{stem} ({k}){ext}"));
        k += 1;
    }
    p
}
