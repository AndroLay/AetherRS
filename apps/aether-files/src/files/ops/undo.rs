//! What Ctrl+Z takes back: deleted files, renames, and what was copied, moved, or made here.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{FileOperation, FOF_NOCONFIRMMKDIR, IFileOperation, IShellItem};
use windows::core::{HSTRING, Interface};

use aether_core::few::SortFew;
use crate::files::state::FmWin;
use crate::files::win::{fm_current_view, fm_status};

pub(crate) fn item_of(p: &Path) -> Option<IShellItem> {
    // SAFETY: absolute path; no bind context.
    unsafe { windows::Win32::UI::Shell::SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None) }.ok()
}

/// Unix-ms time of the last untracked file operation handled directly by DefView
/// (single-item inline F2 rename or in-view drag-drop).
static LAST_SHELL_OP_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub(crate) struct DeletedItem {
    pub(crate) orig_path: PathBuf,
    pub(crate) deleted_after_ms: u64,
}

#[derive(Clone)]
pub(crate) enum UndoOp {
    /// Items deleted to Recycle Bin; undo restores them via Recycle Bin shell folder.
    Delete { items: Vec<DeletedItem> },
    /// Items moved `(orig_src, current_dst)`; undo moves `current_dst` back to `orig_src`.
    Move { pairs: Vec<(PathBuf, PathBuf)> },
    /// Items copied or newly created (`created_path`); undo moves them to Recycle Bin.
    Create { created: Vec<PathBuf> },
    /// Items renamed `(old_path, new_path)`; undo renames `new_path` back to `old_path`.
    Rename { pairs: Vec<(PathBuf, PathBuf)> },
}

#[derive(Clone)]
struct UndoRecord {
    at_ms: u64,
    op: UndoOp,
}

thread_local! {
    static UNDO_STACK: std::cell::RefCell<Vec<UndoRecord>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn mark_shell_op() {
    LAST_SHELL_OP_MS.store(now_ms(), Ordering::Relaxed);
}

pub(crate) fn push_undo(at_ms: u64, op: UndoOp) {
    UNDO_STACK.with(|s| {
        let mut st = s.borrow_mut();
        st.push(UndoRecord { at_ms, op });
        if st.len() > 64 {
            let drain = st.len() - 64;
            st.drain(0..drain);
        }
    });
}

/// Record a copy or move done outside `aethercopy.exe` (e.g. split-pane Shift+F5/F6).
pub(crate) fn record_transfer(is_move: bool, pairs: Vec<(PathBuf, PathBuf)>) {
    ingest_copy_journal();
    let ts = now_ms();
    if is_move {
        if !pairs.is_empty() {
            push_undo(ts, UndoOp::Move { pairs });
        }
    } else {
        let created: Vec<PathBuf> = pairs.into_iter().map(|(_, d)| d).collect();
        if !created.is_empty() {
            push_undo(ts, UndoOp::Create { created });
        }
    }
}

/// What a journal says, in the order of the file. Lines that make no sense are left out.
fn read_journal(text: &str, now: u64) -> Vec<UndoRecord> {
    let mut parsed: Vec<UndoRecord> = Vec::new();
    let mut cur_ts = now;
    let mut cur_move: Option<bool> = None;
    let mut cur_pairs: Vec<(PathBuf, PathBuf)> = Vec::new();

    let flush = |parsed: &mut Vec<UndoRecord>, ts: u64, mv: Option<bool>, pairs: &mut Vec<(PathBuf, PathBuf)>| {
        let Some(is_move) = mv else {
            pairs.clear();
            return;
        };
        if pairs.is_empty() {
            return;
        }
        if is_move {
            parsed.push(UndoRecord {
                at_ms: ts,
                op: UndoOp::Move { pairs: std::mem::take(pairs) },
            });
        } else {
            let created = pairs.drain(..).map(|(_, d)| d).collect();
            parsed.push(UndoRecord {
                at_ms: ts,
                op: UndoOp::Create { created },
            });
        }
    };

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("OP\t") {
            flush(&mut parsed, cur_ts, cur_move, &mut cur_pairs);
            if let Some((ts_s, kind)) = rest.split_once('\t') {
                cur_ts = ts_s.trim().parse::<u64>().unwrap_or(now);
                cur_move = match kind.trim() {
                    "move" => Some(true),
                    "copy" => Some(false),
                    _ => None,
                };
            }
        } else if let Some(rest) = line.strip_prefix("ITEM\t") {
            if let Some((s, d)) = rest.split_once('\t') {
                cur_pairs.push((PathBuf::from(s), PathBuf::from(d)));
            }
        } else if line == "move" || line == "copy" {
            // Legacy single-block fallback format
            flush(&mut parsed, cur_ts, cur_move, &mut cur_pairs);
            cur_ts = now;
            cur_move = Some(line == "move");
        } else if let Some((s, d)) = line.split_once('\t') {
            if cur_move.is_some() {
                cur_pairs.push((PathBuf::from(s), PathBuf::from(d)));
            }
        }
    }
    flush(&mut parsed, cur_ts, cur_move, &mut cur_pairs);
    parsed
}

/// Consume completed transfer blocks written by `aethercopy.exe` and merge them into `UNDO_STACK`.
pub(crate) fn ingest_copy_journal() {
    let path = aether_shell_core::files::file_locks::undo_journal_path();
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let _ = std::fs::remove_file(&path);

    let parsed = read_journal(&text, now_ms());
    if !parsed.is_empty() {
        UNDO_STACK.with(|s| {
            let mut st = s.borrow_mut();
            st.extend(parsed);
            st.sort_few_by_key(|r| r.at_ms);
            if st.len() > 64 {
                let drain = st.len() - 64;
                st.drain(0..drain);
            }
        });
    }
}

pub(crate) fn notify_dir_changed(dir: &Path) {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_UPDATEDIR, SHCNF_PATHW};
    let w = crate::wide::to_wide_z(&dir.to_string_lossy());
    unsafe {
        SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(w.as_ptr() as *const std::ffi::c_void), None);
    }
}

pub(crate) fn refresh_tab_views(w: &mut FmWin) {
    for t in w.tab.iter() {
        if let Some(sv) = fm_current_view(t) {
            let _ = unsafe { sv.Refresh() };
        }
    }
}

fn ft_to_unix_ms(ft: windows::Win32::Foundation::FILETIME) -> u64 {
    let t = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    // 11644473600 seconds between 1601-01-01 and 1970-01-01 in 100ns ticks
    t.saturating_sub(116_444_736_000_000_000) / 10_000
}

fn norm_dir_key(s: &str) -> String {
    s.trim().trim_end_matches('\\').to_ascii_lowercase()
}

/// Restore items previously deleted to the Windows Recycle Bin (`FOLDERID_RecycleBinFolder`).
/// Returns the number of items requested for restore that were matched and restored.
fn restore_from_recycle_bin(owner: HWND, wanted: &[DeletedItem]) -> usize {
    use std::ffi::c_void;
    use windows::core::PCSTR;
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::{
        FOLDERID_RecycleBinFolder, IContextMenu, IEnumIDList, IShellFolder, IShellFolder2, IShellItem2,
        SHBindToObject, SHCreateItemWithParent, SHGetKnownFolderIDList, SHGDN_INFOLDER, SHCONTF_FOLDERS,
        SHCONTF_INCLUDEHIDDEN, SHCONTF_NONFOLDERS, CMF_NORMAL, CMINVOKECOMMANDINFO, GCS_VERBW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, MENUITEMINFOW, MIIM_ID, MIIM_SUBMENU,
        SW_SHOWNORMAL,
    };

    if wanted.is_empty() {
        return 0;
    }

    unsafe fn find_undelete_id(cm: &IContextMenu, menu: windows::Win32::UI::WindowsAndMessaging::HMENU) -> u32 {
        let n = GetMenuItemCount(Some(menu));
        for i in 0..n {
            let mut mi = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_ID | MIIM_SUBMENU,
                ..Default::default()
            };
            if GetMenuItemInfoW(menu, i as u32, true, &mut mi).is_err() {
                continue;
            }
            if !mi.hSubMenu.0.is_null() {
                let sub = find_undelete_id(cm, mi.hSubMenu);
                if sub != 0 {
                    return sub;
                }
                continue;
            }
            if !(1..=0x7FFF).contains(&mi.wID) {
                continue;
            }
            let mut buf = [0u16; 64];
            if cm
                .GetCommandString((mi.wID - 1) as usize, GCS_VERBW, None, windows::core::PSTR(buf.as_mut_ptr() as *mut u8), 64)
                .is_ok()
            {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                let v = String::from_utf16_lossy(&buf[..len]);
                if v.eq_ignore_ascii_case("undelete") {
                    return mi.wID;
                }
            }
        }
        0
    }

    // Build lookup keys for targets we want to restore
    let targets: Vec<(String, String, u64)> = wanted
        .iter()
        .filter_map(|w| {
            let p = w.orig_path.parent()?.to_string_lossy();
            let n = w.orig_path.file_name()?.to_string_lossy().to_ascii_lowercase();
            Some((norm_dir_key(&p), n, w.deleted_after_ms))
        })
        .collect();
    if targets.is_empty() {
        return 0;
    }

    // Best match `(date_ms, rel_pidl)` per target index
    let mut best: Vec<Option<(u64, *mut ITEMIDLIST)>> = vec![None; targets.len()];

    unsafe {
        let Ok(rb_pidl) = SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, 0, None) else {
            return 0;
        };
        let sf2_res: windows::core::Result<IShellFolder2> = SHBindToObject(None, rb_pidl, None);
        CoTaskMemFree(Some(rb_pidl as *const c_void));
        let Ok(sf2) = sf2_res else { return 0 };
        let sf: IShellFolder = match sf2.cast() {
            Ok(s) => s,
            Err(_) => return 0,
        };

        let mut k_from = PROPERTYKEY::default();
        let mut k_name = PROPERTYKEY::default();
        let mut k_date = PROPERTYKEY::default();
        let has_from = PSGetPropertyKeyFromName(&HSTRING::from("System.Recycle.DeletedFrom"), &mut k_from).is_ok();
        let has_name = PSGetPropertyKeyFromName(&HSTRING::from("System.FileName"), &mut k_name).is_ok();
        let has_date = PSGetPropertyKeyFromName(&HSTRING::from("System.Recycle.DateDeleted"), &mut k_date).is_ok();
        if !has_from {
            return 0;
        }

        let mut en: Option<IEnumIDList> = None;
        let flags = (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0 | SHCONTF_INCLUDEHIDDEN.0) as u32;
        if sf2.EnumObjects(HWND::default(), flags, &mut en).is_err() {
            return 0;
        }
        let Some(en) = en else { return 0 };

        loop {
            let mut rel: [*mut ITEMIDLIST; 1] = [std::ptr::null_mut()];
            let mut got = 0u32;
            if en.Next(&mut rel, Some(&mut got)).is_err() || got == 0 || rel[0].is_null() {
                break;
            }
            let pidl = rel[0];
            let mut keep_pidl = false;

            if let Ok(item2) = SHCreateItemWithParent::<_, IShellItem2>(None, &sf, pidl) {
                let from_dir = item2
                    .GetString(&k_from)
                    .ok()
                    .map(|p| {
                        let s = p.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(p.0 as *const c_void));
                        norm_dir_key(&s)
                    })
                    .unwrap_or_default();

                let mut fname = if has_name {
                    item2
                        .GetString(&k_name)
                        .ok()
                        .map(|p| {
                            let s = p.to_string().unwrap_or_default();
                            CoTaskMemFree(Some(p.0 as *const c_void));
                            s.to_ascii_lowercase()
                        })
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                if fname.is_empty() {
                    let mut sr = windows::Win32::UI::Shell::Common::STRRET::default();
                    if sf2.GetDisplayNameOf(pidl, SHGDN_INFOLDER, &mut sr).is_ok() {
                        let mut p = windows::core::PWSTR::null();
                        if windows::Win32::UI::Shell::StrRetToStrW(&mut sr, Some(pidl), &mut p).is_ok() && !p.is_null() {
                            fname = p.to_string().unwrap_or_default().to_ascii_lowercase();
                            CoTaskMemFree(Some(p.0 as *const c_void));
                        }
                    }
                }

                let del_ms = if has_date {
                    item2.GetFileTime(&k_date).map(ft_to_unix_ms).unwrap_or(0)
                } else {
                    0
                };

                if !from_dir.is_empty() && !fname.is_empty() {
                    for (idx, (tdir, tname, after_ms)) in targets.iter().enumerate() {
                        if from_dir == *tdir && fname == *tname && (del_ms == 0 || del_ms + 5000 >= *after_ms) {
                            let better = best[idx].as_ref().is_none_or(|(prev_ms, _)| del_ms >= *prev_ms);
                            if better {
                                if let Some((_, old_pidl)) = best[idx].replace((del_ms, pidl)) {
                                    CoTaskMemFree(Some(old_pidl as *const c_void));
                                }
                                keep_pidl = true;
                            }
                            break;
                        }
                    }
                }
            }

            if !keep_pidl {
                CoTaskMemFree(Some(pidl as *const c_void));
            }
        }

        let matched: Vec<*const ITEMIDLIST> = best.iter().filter_map(|b| b.map(|(_, p)| p as *const ITEMIDLIST)).collect();
        let mut restored = 0usize;
        if !matched.is_empty() {
            if let Ok(cm) = sf.GetUIObjectOf::<IContextMenu>(owner, &matched, None) {
                if let Ok(menu) = CreatePopupMenu() {
                    let _ = cm.QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL);
                    let id = find_undelete_id(&cm, menu);
                    if id != 0 {
                        let mut ici: CMINVOKECOMMANDINFO = std::mem::zeroed();
                        ici.cbSize = std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32;
                        ici.hwnd = owner;
                        ici.lpVerb = PCSTR((id - 1) as usize as *const u8);
                        ici.nShow = SW_SHOWNORMAL.0;
                        if cm.InvokeCommand(&ici).is_ok() {
                            restored = matched.len();
                        }
                    }
                    let _ = DestroyMenu(menu);
                }
            }
            // Fallback via IFileOperation::MoveItem if undelete verb was unavailable
            if restored == 0 {
                if let Ok(op) = CoCreateInstance::<_, IFileOperation>(&FileOperation, None, CLSCTX_ALL) {
                    let _ = op.SetOwnerWindow(owner);
                    let _ = op.SetOperationFlags(FOF_NOCONFIRMMKDIR);
                    let mut queued = 0usize;
                    for (idx, slot) in best.iter().enumerate() {
                        let Some((_, pidl)) = *slot else { continue };
                        let Some(orig_parent) = wanted[idx].orig_path.parent() else { continue };
                        let Some(orig_name) = wanted[idx].orig_path.file_name() else { continue };
                        if let (Ok(item), Some(dest)) = (
                            SHCreateItemWithParent::<_, IShellItem>(None, &sf, pidl),
                            item_of(orig_parent),
                        ) {
                            if op.MoveItem(&item, &dest, &HSTRING::from(orig_name), None).is_ok() {
                                queued += 1;
                            }
                        }
                    }
                    if queued > 0 && op.PerformOperations().is_ok() {
                        restored = queued;
                    }
                }
            }
        }

        for slot in best.into_iter().flatten() {
            CoTaskMemFree(Some(slot.1 as *const c_void));
        }
        restored
    }
}

/// Undo the newest File Explorer action (`Delete`, `Move`, `Copy`/`Create`, `Rename`) via `UNDO_STACK`
/// or `aethercopy` journal. Returns `false` if an untracked DefView action is newer or stack is empty.
pub(crate) fn undo_tracked(w: &mut FmWin) -> bool {
    use windows::Win32::UI::Shell::{SHCreateItemFromParsingName, FOFX_RECYCLEONDELETE, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, FILEOPERATION_FLAGS};
    ingest_copy_journal();
    let last_shell = LAST_SHELL_OP_MS.load(Ordering::Relaxed);
    let rec = UNDO_STACK.with(|s| {
        let mut st = s.borrow_mut();
        if st.last().is_some_and(|r| r.at_ms >= last_shell) {
            st.pop()
        } else {
            None
        }
    });
    let Some(rec) = rec else {
        return false;
    };

    match rec.op {
        UndoOp::Delete { items } => {
            let n = restore_from_recycle_bin(w.h, &items);
            for it in &items {
                if let Some(dir) = it.orig_path.parent() {
                    notify_dir_changed(dir);
                }
            }
            refresh_tab_views(w);
            if n > 0 {
                fm_status(w, &format!("Undo: restored {n} item(s) from Recycle Bin"), false);
            } else {
                fm_status(w, "Undo: item not found in Recycle Bin", true);
            }
            true
        }
        UndoOp::Move { pairs } => {
            let valid: Vec<(PathBuf, PathBuf)> = pairs.into_iter().filter(|(_, d)| d.exists()).collect();
            if valid.is_empty() {
                fm_status(w, "Undo: moved items no longer exist", true);
                return true;
            }
            let ok = unsafe {
                (|| -> windows::core::Result<()> {
                    let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                    op.SetOwnerWindow(w.h)?;
                    op.SetOperationFlags(FOF_NOCONFIRMMKDIR)?;
                    for (src, dst) in &valid {
                        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(dst.as_os_str()), None)?;
                        let (Some(dir), Some(name)) = (src.parent(), src.file_name()) else { continue };
                        let _ = std::fs::create_dir_all(dir);
                        let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(dir.as_os_str()), None)?;
                        op.MoveItem(&item, &folder, &HSTRING::from(name), None)?;
                    }
                    op.PerformOperations()
                })()
            }
            .is_ok();
            for (src, dst) in &valid {
                if let Some(p) = src.parent() {
                    notify_dir_changed(p);
                }
                if let Some(p) = dst.parent() {
                    notify_dir_changed(p);
                }
            }
            refresh_tab_views(w);
            fm_status(w, if ok { "Undo: moved items back" } else { "Undo move failed" }, !ok);
            true
        }
        UndoOp::Create { created } => {
            let existing: Vec<PathBuf> = created.into_iter().filter(|p| p.exists()).collect();
            if existing.is_empty() {
                fm_status(w, "Undo: item already removed", true);
                return true;
            }
            let ok = unsafe {
                (|| -> windows::core::Result<()> {
                    let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                    op.SetOwnerWindow(w.h)?;
                    op.SetOperationFlags(FILEOPERATION_FLAGS(
                        // Where there is no Recycle Bin (USB sticks, network), Windows asks before deleting for good.
                        FOFX_RECYCLEONDELETE.0 | FOF_NOCONFIRMATION.0 | FOF_WANTNUKEWARNING.0,
                    ))?;
                    for p in &existing {
                        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(p.as_os_str()), None) {
                            op.DeleteItem(&item, None)?;
                        }
                    }
                    op.PerformOperations()?;
                    if op.GetAnyOperationsAborted()?.as_bool() {
                        return Err(windows::core::Error::empty());
                    }
                    Ok(())
                })()
            }
            .is_ok();
            for p in &existing {
                if let Some(dir) = p.parent() {
                    notify_dir_changed(dir);
                }
            }
            refresh_tab_views(w);
            fm_status(w, if ok { "Undo: created/copied items moved to Recycle Bin" } else { "Undo failed" }, !ok);
            true
        }
        UndoOp::Rename { pairs } => {
            let valid: Vec<(PathBuf, PathBuf)> = pairs.into_iter().filter(|(_, new_p)| new_p.exists()).collect();
            if valid.is_empty() {
                fm_status(w, "Undo: renamed items no longer exist", true);
                return true;
            }
            let ok = unsafe {
                (|| -> windows::core::Result<()> {
                    let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                    op.SetOwnerWindow(w.h)?;
                    op.SetOperationFlags(FOF_NOCONFIRMMKDIR)?;
                    for (old_p, new_p) in &valid {
                        let Some(old_name) = old_p.file_name() else { continue };
                        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(new_p.as_os_str()), None)?;
                        op.RenameItem(&item, &HSTRING::from(old_name), None)?;
                    }
                    op.PerformOperations()
                })()
            }
            .is_ok();
            for (old_p, _) in &valid {
                if let Some(dir) = old_p.parent() {
                    notify_dir_changed(dir);
                }
            }
            refresh_tab_views(w);
            fm_status(w, if ok { "Undo: renamed items back" } else { "Undo rename failed" }, !ok);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(text: &str) -> Vec<String> {
        let name = |p: &PathBuf| p.display().to_string();
        read_journal(text, 9)
            .iter()
            .map(|r| match &r.op {
                UndoOp::Move { pairs } => format!("{} move {}", r.at_ms, pairs.iter().map(|(a, b)| format!("{}>{}", name(a), name(b))).collect::<Vec<_>>().join(",")),
                UndoOp::Create { created } => format!("{} copy {}", r.at_ms, created.iter().map(name).collect::<Vec<_>>().join(",")),
                _ => "?".into(),
            })
            .collect()
    }

    #[test]
    fn the_journal_of_copies_is_read() {
        assert_eq!(told("OP\t5\tmove\nITEM\ta\tb\nITEM\tc\td\nOP\t6\tcopy\r\nITEM\te\tf\r\n"), ["5 move a>b,c>d", "6 copy f"]);
        // The older form, a time that is no number, and lines without a sense.
        assert_eq!(told("copy\na\tb\nOP\tx\tmove\nITEM\tc\td\n"), ["9 copy b", "9 move c>d"]);
        assert!(told("ITEM\ta\tb\nOP\t5\tdelete\nITEM\ta\tb\nOP\t5\tmove\nOP\nITEM\tonly\n").is_empty());
    }
}
