//! Dolphin-style file operations:
//! - Ctrl+Shift+D: duplicate the selection in the same folder ("name - Copy.ext").
//! - F2 with several items: batch rename via the address box (pattern `#` = zero-padded sequence number).
//! - Total size of the selection (including folder contents) in the status bar, computed on a background thread.
//!
//! All file changes go through IFileOperation, so there are Windows progress/conflict dialogs and undo works (Ctrl+Z).

use aether_core::few::SortFew;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFolderView2, IShellItem, IShellItemArray, FOF_ALLOWUNDO, FOF_NOCONFIRMMKDIR,
    FOF_RENAMEONCOLLISION, SIGDN_FILESYSPATH, SVGIO_FLAG_VIEWORDER, SVGIO_SELECTION, _SVGIO,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW, SetWindowTextW, WM_APP};
use windows::Win32::UI::Controls::EM_SETSEL;

use crate::files::app::{fm_active, fm_current_view, fm_status};
use crate::files::state::FmWin;

/// Selection size result: WPARAM = generation, LPARAM = Box<SizeMsg>.
pub(crate) const MSG_SELSIZE: u32 = WM_APP + 0x50;

/// Per-window operation state.
#[derive(Default)]
pub struct OpsState {
    /// Address box input waiting for Enter (batch rename / tags).
    prompt: Option<Prompt>,
    /// Fingerprint of the last selection (so the size is not recomputed without a change).
    sel_key: u64,
    /// (bytes, finished?, files, folders) for the current selection.
    pub sel_size: Option<(u64, bool, u64, u64)>,
    /// Largest file in a multi-file selection (`71-11` / `B6`).
    pub sel_largest: Option<(String, u64)>,
    /// Rating/tags of the single selected file (props.rs).
    meta: Option<String>,
    /// (folder, time, text) of the last drive free space.
    free: Option<(String, Instant, Option<String>)>,
    /// Window placement before full screen (F11, viewopts.rs).
    pub full: Option<windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT>,
}

struct SizeMsg {
    bytes: u64,
    done: bool,
    files: u64,
    dirs: u64,
    largest: Option<(String, u64)>,
}

/// Address box input waiting for Enter.
pub(crate) enum Prompt {
    Rename(Vec<PathBuf>),
    Tags(Vec<PathBuf>),
}

static GEN: AtomicU64 = AtomicU64::new(0);

/// Active view selection in view order.
pub(crate) fn selection(w: &mut FmWin) -> Option<IShellItemArray> {
    let fv = fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok())?;
    // SAFETY: active view owned by the UI thread.
    unsafe { fv.Items::<IShellItemArray>(_SVGIO(SVGIO_SELECTION.0 | SVGIO_FLAG_VIEWORDER.0)) }.ok()
}

fn fs_path(it: &IShellItem) -> Option<PathBuf> {
    // SAFETY: the GetDisplayName string is freed with CoTaskMemFree.
    unsafe {
        let p = it.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

/// File system paths of the selection (used by props.rs / services.rs).
pub(crate) fn selected(w: &mut FmWin) -> Vec<PathBuf> {
    selection_paths(w)
}

/// File system paths of all selected items (non-file items like This PC are skipped).
fn selection_paths(w: &mut FmWin) -> Vec<PathBuf> {
    let Some(arr) = selection(w) else { return Vec::new() };
    // SAFETY: array owned by the UI thread.
    let n = unsafe { arr.GetCount() }.unwrap_or(0);
    (0..n).filter_map(|i| unsafe { arr.GetItemAt(i) }.ok()).filter_map(|it| fs_path(&it)).collect()
}

fn item_of(p: &Path) -> Option<IShellItem> {
    // SAFETY: absolute path; no bind context.
    unsafe { windows::Win32::UI::Shell::SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None) }.ok()
}

/// (base name, ".ext") — folders do not get their extension split.
fn split_name(p: &Path) -> (String, String) {
    let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if p.is_dir() {
        return (name, String::new());
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name, String::new()),
    }
}

/// Unix-ms time of the last untracked file operation handled directly by DefView
/// (single-item inline F2 rename or in-view drag-drop).
static LAST_SHELL_OP_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
struct DeletedItem {
    orig_path: PathBuf,
    deleted_after_ms: u64,
}

#[derive(Clone)]
enum UndoOp {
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

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn mark_shell_op() {
    LAST_SHELL_OP_MS.store(now_ms(), Ordering::Relaxed);
}

fn push_undo(at_ms: u64, op: UndoOp) {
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

/// Consume completed transfer blocks written by `aethercopy.exe` and merge them into `UNDO_STACK`.
fn ingest_copy_journal() {
    let path = crate::copy_dlg::undo_journal_path();
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let _ = std::fs::remove_file(&path);

    let mut parsed: Vec<UndoRecord> = Vec::new();
    let mut cur_ts = now_ms();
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
                cur_ts = ts_s.trim().parse::<u64>().unwrap_or_else(|_| now_ms());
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
            cur_ts = now_ms();
            cur_move = Some(line == "move");
        } else if let Some((s, d)) = line.split_once('\t') {
            if cur_move.is_some() {
                cur_pairs.push((PathBuf::from(s), PathBuf::from(d)));
            }
        }
    }
    flush(&mut parsed, cur_ts, cur_move, &mut cur_pairs);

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

fn notify_dir_changed(dir: &Path) {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_UPDATEDIR, SHCNF_PATHW};
    let w = crate::wide::to_wide_z(&dir.to_string_lossy());
    unsafe {
        SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(w.as_ptr() as *const std::ffi::c_void), None);
    }
}

fn refresh_tab_views(w: &mut FmWin) {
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

/// Delete the active view's selection (soft delete to Recycle Bin unless `permanent` / Shift is held)
/// and record the deleted items so Ctrl+Z reliably restores them.
pub(crate) fn delete_selection(w: &mut FmWin, permanent: bool) {
    use windows::Win32::UI::Shell::{FOFX_RECYCLEONDELETE, FOF_WANTNUKEWARNING, FILEOPERATION_FLAGS};
    let Some(arr) = selection(w) else { return };
    let paths = selection_paths(w);
    if paths.is_empty() {
        return;
    }
    ingest_copy_journal();
    let before_ms = now_ms().saturating_sub(2000);
    let flags = if permanent {
        FILEOPERATION_FLAGS(FOF_WANTNUKEWARNING.0)
    } else {
        // FOFX_ADDUNDORECORD (0x20000000) | FOFX_RECYCLEONDELETE | FOF_ALLOWUNDO | FOF_WANTNUKEWARNING
        FILEOPERATION_FLAGS(FOF_ALLOWUNDO.0 | FOFX_RECYCLEONDELETE.0 | FOF_WANTNUKEWARNING.0 | 0x2000_0000)
    };
    let res = unsafe {
        (|| -> windows::core::Result<bool> {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            op.SetOwnerWindow(w.h)?;
            op.SetOperationFlags(flags)?;
            let unk: windows::core::IUnknown = arr.cast()?;
            op.DeleteItems(&unk)?;
            op.PerformOperations()?;
            Ok(op.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false))
        })()
    };
    match res {
        Ok(true) => {
            fm_status(w, "Delete canceled", false);
        }
        Ok(false) => {
            if !permanent {
                let deleted: Vec<DeletedItem> = paths
                    .iter()
                    .filter(|p| !p.exists())
                    .cloned()
                    .map(|orig_path| DeletedItem { orig_path, deleted_after_ms: before_ms })
                    .collect();
                if !deleted.is_empty() {
                    let n = deleted.len();
                    for item in &deleted {
                        if let Some(dir) = item.orig_path.parent() {
                            notify_dir_changed(dir);
                        }
                    }
                    push_undo(now_ms(), UndoOp::Delete { items: deleted });
                    refresh_tab_views(w);
                    fm_status(w, &format!("Moved {n} item(s) to Recycle Bin · Ctrl+Z to undo"), false);
                    return;
                }
            }
            refresh_tab_views(w);
            fm_status(w, "Deleted", false);
        }
        Err(e) => {
            fm_status(w, &format!("Could not delete: {}", e.message()), true);
        }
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

fn file_op(owner: HWND, flags: u32) -> windows::core::Result<IFileOperation> {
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
    let dir_s = crate::files::extras::cur_path(w);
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
        crate::files::bar::fm_nav_refresh(w);
        fm_status(w, &format!("Created {name}"), false);
    }
}

/// Ctrl+Shift+N / New folder: create a unique "New folder" in the active directory via IFileOperation
/// (so Ctrl+Z undo works), ensure it is visible in DefView without duplicates, and enter inline rename (F2).
pub(crate) fn new_folder(w: &mut FmWin) {
    let dir_s = crate::files::extras::cur_path(w);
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
        crate::files::app::fm_focus_view(t);
        if let Some(sv) = crate::files::app::fm_current_view(t) {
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
        crate::files::app::fm_focus_view(t);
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

/// Interactive theme-aware Batch Rename dialog with live `old -> new` preview and collision check (`B2`).
pub(crate) fn show_batch_rename_dialog(owner: HWND, paths: &[PathBuf]) -> Option<String> {
    use std::cell::RefCell;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateFontW, CreateSolidBrush, DeleteObject, GetStockObject, SetBkColor, SetTextColor,
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_GUI_FONT,
        DEFAULT_PITCH, FF_SWISS, FW_NORMAL, FW_SEMIBOLD, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::*;

    if paths.len() < 2 {
        return None;
    }

    const ID_EDIT: i32 = 101;
    const ID_PREVIEW: i32 = 102;
    const ID_STATUS: i32 = 103;
    const ID_OK: i32 = 1;
    const ID_CANCEL: i32 = 2;

    struct State {
        paths: Vec<PathBuf>,
        edit: HWND,
        preview: HWND,
        status: HWND,
        ok_btn: HWND,
        dark: bool,
        bg_brush: HBRUSH,
        edit_brush: HBRUSH,
        result: Option<String>,
        done: bool,
    }

    thread_local! {
        static DLG_STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn refresh_preview() {
        DLG_STATE.with(|s| {
            let Ok(st) = s.try_borrow() else { return };
            let Some(st) = st.as_ref() else { return };
            let mut buf = [0u16; 512];
            let len = unsafe { GetWindowTextW(st.edit, &mut buf) } as usize;
            let pat = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
            match batch_rename_plan(&st.paths, &pat) {
                Ok(plan) => {
                    let mut lines = String::new();
                    for (old, new_name) in plan.iter().take(200) {
                        let old_name = old.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
                        lines.push_str(&format!("{old_name}  \u{2192}  {new_name}\r\n"));
                    }
                    if plan.len() > 200 {
                        lines.push_str(&format!("... and {} more items\r\n", plan.len() - 200));
                    }
                    let w_lines = crate::wide::to_wide_z(&lines);
                    let w_ok = crate::wide::to_wide_z(&format!("Ready to rename {} items (Undo supported)", plan.len()));
                    unsafe {
                        let _ = SetWindowTextW(st.preview, crate::wide::pcw(&w_lines));
                        let _ = SetWindowTextW(st.status, crate::wide::pcw(&w_ok));
                        let _ = EnableWindow(st.ok_btn, true);
                    }
                }
                Err(err) => {
                    let w_err = crate::wide::to_wide_z(&err);
                    unsafe {
                        let _ = SetWindowTextW(st.status, crate::wide::pcw(&w_err));
                        let _ = EnableWindow(st.ok_btn, false);
                    }
                }
            }
        });
    }

    unsafe extern "system" fn dlg_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC => {
                let hdc = HDC(wp.0 as *mut _);
                let out = DLG_STATE.with(|s| {
                    let g = s.borrow();
                    let st = g.as_ref()?;
                    let (fg, bg, br) = if st.dark { (0x00F0_F0F0, 0x0020_2020, st.bg_brush) } else { (0x001A_1A1A, 0x00F6_F6F6, st.bg_brush) };
                    unsafe {
                        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(fg));
                        SetBkColor(hdc, windows::Win32::Foundation::COLORREF(bg));
                    }
                    Some(LRESULT(br.0 as isize))
                });
                if let Some(r) = out {
                    return r;
                }
            }
            WM_CTLCOLOREDIT => {
                let hdc = HDC(wp.0 as *mut _);
                let out = DLG_STATE.with(|s| {
                    let g = s.borrow();
                    let st = g.as_ref()?;
                    let (fg, bg, br) = if st.dark { (0x00F4_F4F4, 0x002A_2A2A, st.edit_brush) } else { (0x0011_1111, 0x00FF_FFFF, st.edit_brush) };
                    unsafe {
                        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(fg));
                        SetBkColor(hdc, windows::Win32::Foundation::COLORREF(bg));
                    }
                    Some(LRESULT(br.0 as isize))
                });
                if let Some(r) = out {
                    return r;
                }
            }
            WM_COMMAND => {
                let id = (wp.0 & 0xFFFF) as i32;
                let code = ((wp.0 >> 16) & 0xFFFF) as u32;
                if id == ID_EDIT && code == EN_CHANGE {
                    refresh_preview();
                    return LRESULT(0);
                }
                if id == ID_OK {
                    let pat = DLG_STATE.with(|s| {
                        let g = s.borrow();
                        let st = g.as_ref()?;
                        let mut buf = [0u16; 512];
                        let len = unsafe { GetWindowTextW(st.edit, &mut buf) } as usize;
                        let p = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
                        batch_rename_plan(&st.paths, &p).ok().map(|_| p)
                    });
                    if let Some(p) = pat {
                        DLG_STATE.with(|s| {
                            if let Some(st) = s.borrow_mut().as_mut() {
                                st.result = Some(p);
                                st.done = true;
                            }
                        });
                        let _ = unsafe { DestroyWindow(h) };
                    }
                    return LRESULT(0);
                }
                if id == ID_CANCEL {
                    DLG_STATE.with(|s| {
                        if let Some(st) = s.borrow_mut().as_mut() {
                            st.done = true;
                        }
                    });
                    let _ = unsafe { DestroyWindow(h) };
                    return LRESULT(0);
                }
            }
            WM_CLOSE => {
                DLG_STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.done = true;
                    }
                });
                let _ = unsafe { DestroyWindow(h) };
                return LRESULT(0);
            }
            _ => {}
        }
        unsafe { DefWindowProcW(h, m, wp, lp) }
    }

    let dark = crate::app_frame::want_dark();
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as i32;
    let sc = |v: i32| (v * dpi) / 96;
    let cls = w!("AetherRSBatchRenameDlg");
    let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(dlg_proc),
        hInstance: hinst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: cls,
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dw = sc(560);
    let dh = sc(400);
    let mut orc = RECT::default();
    let _ = unsafe { GetWindowRect(owner, &mut orc) };
    let x = orc.left + ((orc.right - orc.left) - dw) / 2;
    let y = orc.top + ((orc.bottom - orc.top) - dh) / 2;
    let title = crate::wide::to_wide_z(&format!("Batch Rename ({} items)", paths.len()));
    let Ok(dlg) = (unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            cls,
            crate::wide::pcw(&title),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            x.max(40),
            y.max(40),
            dw,
            dh,
            Some(owner),
            None,
            Some(hinst.into()),
            None,
        )
    }) else {
        return None;
    };
    crate::app_frame::apply_frame(dlg, dark, false);

    let font: HFONT = unsafe {
        let f = CreateFontW(
            -sc(14),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            w!("Segoe UI"),
        );
        if f.0.is_null() { HFONT(GetStockObject(DEFAULT_GUI_FONT).0) } else { f }
    };
    let font_b: HFONT = unsafe {
        CreateFontW(
            -sc(14),
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            w!("Segoe UI"),
        )
    };

    let mut crc = RECT::default();
    let _ = unsafe { GetClientRect(dlg, &mut crc) };
    let cw = crc.right;
    let ch = crc.bottom;
    let pad = sc(16);

    let set_f = |hw: HWND, f: HFONT| unsafe {
        let _ = SendMessageW(hw, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
    };
    let mk = |class: PCWSTR, text: &str, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE, x: i32, y: i32, w: i32, h: i32, id: i32| -> HWND {
        let wt = crate::wide::to_wide_z(text);
        let hw = unsafe {
            CreateWindowExW(
                ex,
                class,
                crate::wide::pcw(&wt),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                w,
                h,
                Some(dlg),
                Some(HMENU(id as isize as *mut _)),
                Some(hinst.into()),
                None,
            )
        }
        .unwrap_or_default();
        set_f(hw, font);
        hw
    };

    let lbl1 = mk(w!("STATIC"), "Rename pattern:", WINDOW_STYLE(0), WINDOW_EX_STYLE(0), pad, sc(12), cw - 2 * pad, sc(20), 0);
    if !font_b.0.is_null() {
        set_f(lbl1, font_b);
    }
    let digits = paths.len().to_string().len().max(2);
    let def_pat = format!("{} {}", split_name(&paths[0]).0, "#".repeat(digits));
    let edit = mk(
        w!("EDIT"),
        &def_pat,
        WINDOW_STYLE(ES_AUTOHSCROLL as u32) | WS_TABSTOP | WS_BORDER,
        WINDOW_EX_STYLE(0),
        pad,
        sc(36),
        cw - 2 * pad,
        sc(28),
        ID_EDIT,
    );
    let _hint = mk(
        w!("STATIC"),
        "Patterns:  photo_##   |   2026_{name}   |   s/old/new/   |   lower:   |   upper:",
        WINDOW_STYLE(0),
        WINDOW_EX_STYLE(0),
        pad,
        sc(70),
        cw - 2 * pad,
        sc(18),
        0,
    );
    let lbl2 = mk(w!("STATIC"), "Live preview:", WINDOW_STYLE(0), WINDOW_EX_STYLE(0), pad, sc(96), cw - 2 * pad, sc(20), 0);
    if !font_b.0.is_null() {
        set_f(lbl2, font_b);
    }
    let preview = mk(
        w!("EDIT"),
        "",
        WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_AUTOHSCROLL) as u32) | WS_VSCROLL | WS_BORDER,
        WINDOW_EX_STYLE(0),
        pad,
        sc(118),
        cw - 2 * pad,
        (ch - sc(196)).max(sc(80)),
        ID_PREVIEW,
    );
    let status = mk(w!("STATIC"), "", WINDOW_STYLE(0), WINDOW_EX_STYLE(0), pad, ch - sc(68), cw - 2 * pad, sc(20), ID_STATUS);
    let btn_w = sc(96);
    let btn_h = sc(30);
    let ok_btn = mk(
        w!("BUTTON"),
        "Rename",
        WINDOW_STYLE(BS_DEFPUSHBUTTON as u32) | WS_TABSTOP,
        WINDOW_EX_STYLE(0),
        cw - pad - btn_w * 2 - sc(8),
        ch - pad - btn_h,
        btn_w,
        btn_h,
        ID_OK,
    );
    let _cancel_btn = mk(
        w!("BUTTON"),
        "Cancel",
        WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP,
        WINDOW_EX_STYLE(0),
        cw - pad - btn_w,
        ch - pad - btn_h,
        btn_w,
        btn_h,
        ID_CANCEL,
    );

    let bg_brush = unsafe { CreateSolidBrush(windows::Win32::Foundation::COLORREF(if dark { 0x0020_2020 } else { 0x00F6_F6F6 })) };
    let edit_brush = unsafe { CreateSolidBrush(windows::Win32::Foundation::COLORREF(if dark { 0x002A_2A2A } else { 0x00FF_FFFF })) };
    DLG_STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            paths: paths.to_vec(),
            edit,
            preview,
            status,
            ok_btn,
            dark,
            bg_brush,
            edit_brush,
            result: None,
            done: false,
        });
    });
    refresh_preview();

    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = SetFocus(Some(edit));
        let _ = SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
    let mut msg = MSG::default();
    while !DLG_STATE.with(|s| s.borrow().as_ref().is_none_or(|st| st.done)) {
        if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 <= 0 {
            break;
        }
        if msg.message == WM_KEYDOWN {
            if msg.wParam.0 == 0x1B {
                let _ = unsafe { PostMessageW(Some(dlg), WM_COMMAND, WPARAM(ID_CANCEL as usize), LPARAM(0)) };
                continue;
            }
            if msg.wParam.0 == 0x0D {
                let _ = unsafe { PostMessageW(Some(dlg), WM_COMMAND, WPARAM(ID_OK as usize), LPARAM(0)) };
                continue;
            }
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    unsafe {
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
        let _ = DeleteObject(bg_brush.into());
        let _ = DeleteObject(edit_brush.into());
        if !font_b.0.is_null() {
            let _ = DeleteObject(font_b.into());
        }
        let _ = DeleteObject(font.into());
    }
    DLG_STATE.with(|s| s.borrow_mut().take().and_then(|st| st.result))
}

/// F2 with more than one item selected (or right-click "Batch rename..."): open live-preview Batch Rename dialog.
pub(crate) fn rename_begin(w: &mut FmWin) -> bool {
    if w.n_sel < 2 {
        return false;
    }
    let paths = selection_paths(w);
    if paths.len() < 2 {
        return false;
    }
    if let Some(pattern) = show_batch_rename_dialog(w.h, &paths) {
        w.ops.prompt = Some(Prompt::Rename(paths));
        rename_apply(w, &pattern);
    }
    true
}

/// Lets the person type a new name for the focused item, in its place.
pub(crate) fn rename_focused(w: &mut FmWin) {
    use windows::Win32::UI::Shell::SVSI_EDIT;
    let Some(fv) = fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok()) else { return };
    // SAFETY: active view owned by the UI thread.
    unsafe {
        if let Ok(i) = fv.GetFocusedItem() {
            let _ = fv.SelectItem(i, SVSI_EDIT.0 as u32);
        }
    }
}

/// Puts the selected items on the clipboard, for Explorer and every other program.
pub(crate) fn to_clipboard(w: &mut FmWin, cut: bool) -> bool {
    use windows::Win32::System::Com::{IBindCtx, IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::OleSetClipboard;
    use windows::Win32::UI::Shell::BHID_DataObject;
    const COPY_OR_LINK: u32 = 5;
    const MOVE: u32 = 2;
    let Some(arr) = selection(w) else { return false };
    // SAFETY: the block holds one u32, and the data object takes it over.
    unsafe {
        if arr.GetCount().unwrap_or(0) == 0 {
            return false;
        }
        let Ok(data) = arr.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) else { return false };
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, 4) else { return false };
        let p = GlobalLock(mem).cast::<u32>();
        if p.is_null() {
            return false;
        }
        p.write(if cut { MOVE } else { COPY_OR_LINK });
        let _ = GlobalUnlock(mem);
        let kind = FORMATETC {
            cfFormat: RegisterClipboardFormatW(windows::core::w!("Preferred DropEffect")) as u16,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let block = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: mem }, ..Default::default() };
        // Without this a cut would become a copy.
        data.SetData(&kind, &block, true).is_ok() && OleSetClipboard(&data).is_ok()
    }
}

/// Use the address box as input `text` (all selected) for `p`.
pub(crate) fn prompt_begin(w: &mut FmWin, p: Prompt, text: &str) {
    w.ops.prompt = Some(p);
    crate::files::chrome::addr_edit(w, true);
    let t = crate::wide::to_wide_z(text);
    // SAFETY: address box owned by this window.
    unsafe {
        let _ = SetWindowTextW(w.addr, crate::wide::pcw(&t));
        let _ = SendMessageW(w.addr, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

pub(crate) fn rename_pending(w: &FmWin) -> bool {
    w.ops.prompt.is_some()
}

/// Esc / the address box lost focus.
pub(crate) fn rename_cancel(w: &mut FmWin) {
    if w.ops.prompt.take().is_some() {
        fm_status(w, "", false);
    }
}

/// Name `i` (starting at 1) from the pattern: a run of `#` becomes a zero-padded number; without `#` the number is appended.
pub(crate) fn expand(pattern: &str, i: usize) -> String {
    let Some(start) = pattern.find('#') else { return format!("{pattern} {i}") };
    let len = pattern[start..].chars().take_while(|&c| c == '#').count();
    format!("{}{:0len$}{}", &pattern[..start], i, &pattern[start + len..])
}

/// Build a validated, collision-checked batch rename plan (`B2` / `71-2`).
/// Supported patterns:
/// - `prefix_##` (zero-padded counter at `#` run)
/// - `{name}` (original stem), `{n}` (1-based counter) — e.g. `2026_{name}` or `{name}_{n}`
/// - `s/find/replace/` (replace substring in original stem)
/// - `lower:` / `upper:` (case transform on original stem)
pub fn batch_rename_plan(paths: &[PathBuf], pattern: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let pat = pattern.trim();
    if pat.is_empty() {
        return Err("Empty rename pattern".into());
    }
    let mut plan = Vec::with_capacity(paths.len());
    let mut seen: Vec<(PathBuf, String)> = Vec::with_capacity(paths.len());

    let replace_pair = pat
        .strip_prefix("s/")
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|inner| inner.split_once('/'));

    for (idx, p) in paths.iter().enumerate() {
        let (stem, ext) = split_name(p);
        let new_stem = if let Some((from, to)) = replace_pair {
            if from.is_empty() {
                return Err("Find text cannot be empty".into());
            }
            stem.replace(from, to)
        } else if pat.eq_ignore_ascii_case("lower:") {
            stem.to_lowercase()
        } else if pat.eq_ignore_ascii_case("upper:") {
            stem.to_uppercase()
        } else if pat.contains("{name}") || pat.contains("{n}") {
            let mut s = pat.replace("{name}", &stem).replace("{n}", &(idx + 1).to_string());
            if s.contains('#') {
                s = expand(&s, idx + 1);
            }
            s
        } else {
            expand(pat, idx + 1)
        };
        if new_stem.is_empty() || new_stem.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            return Err(format!("Invalid resulting name: {new_stem}"));
        }
        let full_name = format!("{new_stem}{ext}");
        let parent = p.parent().unwrap_or(Path::new("")).to_path_buf();
        let low = full_name.to_ascii_lowercase();
        if seen.iter().any(|(d, n)| *d == parent && *n == low) {
            return Err(format!("Name collision: \"{full_name}\" would be produced twice"));
        }
        seen.push((parent, low));
        plan.push((p.clone(), full_name));
    }
    Ok(plan)
}

/// Enter in the address box during batch rename.
pub(crate) fn rename_apply(w: &mut FmWin, pattern: &str) {
    let paths = match w.ops.prompt.take() {
        Some(Prompt::Rename(p)) => p,
        Some(Prompt::Tags(p)) => return crate::files::props::tags_apply(w, p, pattern),
        None => return,
    };
    let plan = match batch_rename_plan(&paths, pattern) {
        Ok(p) => p,
        Err(msg) => {
            fm_status(w, &msg, true);
            return;
        }
    };
    ingest_copy_journal();
    let mut rename_pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
    let res = (|| -> windows::core::Result<()> {
        let op = file_op(w.h, 0)?;
        for (p, name) in &plan {
            let Some(item) = item_of(p) else { continue };
            if let Some(parent) = p.parent() {
                rename_pairs.push((p.clone(), parent.join(name)));
            }
            // SAFETY: valid item; the name is copied by IFileOperation.
            unsafe { op.RenameItem(&item, &HSTRING::from(name.as_str()), None)? };
        }
        // SAFETY: operation owned by the UI thread.
        unsafe { op.PerformOperations() }
    })();
    match res {
        Ok(()) => {
            let done: Vec<(PathBuf, PathBuf)> = rename_pairs
                .into_iter()
                // Skipped items keep their old name; the new name then belongs to another file.
                .filter(|(old, np)| np.exists() && !old.exists())
                .collect();
            if !done.is_empty() {
                push_undo(now_ms(), UndoOp::Rename { pairs: done });
            }
            fm_status(w, &format!("{} item(s) renamed", paths.len()), false);
        }
        Err(e) => fm_status(w, &format!("Could not rename: {}", e.message()), true),
    }
}

/// Run a shell verb (`pintohome`, ...) on `target`; false when the verb is unavailable.
pub(crate) fn invoke_verb(owner: HWND, target: &str, verb: &str) -> bool {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    let (f, v) = (HSTRING::from(target), HSTRING::from(verb));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        hwnd: owner,
        lpVerb: windows::core::PCWSTR(v.as_ptr()),
        lpFile: windows::core::PCWSTR(f.as_ptr()),
        nShow: 1,
        ..Default::default()
    };
    // SAFETY: strings live for the duration of the call.
    unsafe { ShellExecuteExW(&mut sei) }.is_ok()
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

pub(crate) fn pinned_folders() -> Vec<String> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::{
        IEnumIDList, IShellFolder, IShellItem2, SHCreateItemWithParent, BHID_SFObject, SHCONTF_FOLDERS, SHGDN_FORPARSING,
    };
    let mut out = Vec::new();
    // SAFETY: COM STA on the UI thread; child PIDLs are freed with CoTaskMemFree, STRRET via StrRetToStrW.
    unsafe {
        let mut key = PROPERTYKEY::default();
        if PSGetPropertyKeyFromName(&HSTRING::from("System.Home.IsPinned"), &mut key).is_err() {
            return out;
        }
        let Ok(qa) = windows::Win32::UI::Shell::SHCreateItemFromParsingName::<_, _, IShellItem>(
            &HSTRING::from("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"),
            None,
        ) else {
            return out;
        };
        // Folders only: the built-in Windows 11 Quick access enumeration includes recent files.
        let Ok(sf) = qa.BindToHandler::<_, IShellFolder>(None, &BHID_SFObject) else { return out };
        let mut en: Option<IEnumIDList> = None;
        if sf.EnumObjects(HWND::default(), SHCONTF_FOLDERS.0 as u32, &mut en).is_err() {
            return out;
        }
        let Some(en) = en else { return out };
        loop {
            let mut it = [std::ptr::null_mut()];
            let mut got = 0u32;
            if en.Next(&mut it, Some(&mut got)).is_err() || got == 0 || it[0].is_null() {
                break;
            }
            let pinned = SHCreateItemWithParent::<_, IShellItem2>(None, &sf, it[0])
                .and_then(|i| i.GetBool(&key))
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let mut sr = windows::Win32::UI::Shell::Common::STRRET::default();
            if pinned && sf.GetDisplayNameOf(it[0], SHGDN_FORPARSING, &mut sr).is_ok() {
                let mut p = windows::core::PWSTR::null();
                if windows::Win32::UI::Shell::StrRetToStrW(&mut sr, Some(it[0]), &mut p).is_ok() && !p.is_null() {
                    out.push(p.to_string().unwrap_or_default().trim_end_matches('\\').to_string());
                    CoTaskMemFree(Some(p.0 as *const _));
                }
            }
            CoTaskMemFree(Some(it[0] as *const _));
        }
    }
    out
}

pub(crate) fn is_pinned(list: &[String], t: &str) -> bool {
    list.iter().any(|q| q.eq_ignore_ascii_case(t.trim_end_matches('\\')))
}

/// Ctrl+B: pin a folder to Quick access (shown in the navigation tree, like Dolphin's Places), or unpin it when
/// already pinned. Target: the selected folders, or the current folder when no folder is selected.
pub(crate) fn toggle_pin(w: &mut FmWin) {
    let mut targets: Vec<String> =
        selection_paths(w).into_iter().filter(|p| p.is_dir()).map(|p| p.to_string_lossy().into_owned()).collect();
    if targets.is_empty() {
        if let Some(p) = crate::files::bar::fm_tab_path(w, w.tabs.active) {
            targets.push(p);
        }
    }
    let before = pinned_folders();
    for t in &targets {
        // Windows 11 does not know `unpinfromhome` via ShellExecute and `pintohome` toggles there;
        // the final state is read again below, so the message always matches reality.
        if !(is_pinned(&before, t) && invoke_verb(w.h, t, "unpinfromhome")) {
            let _ = invoke_verb(w.h, t, "pintohome");
        }
    }
    let after = pinned_folders();
    let (mut pinned, mut unpinned) = (0, 0);
    for t in &targets {
        match (is_pinned(&before, t), is_pinned(&after, t)) {
            (false, true) => pinned += 1,
            (true, false) => unpinned += 1,
            _ => {}
        }
    }
    let msg = match (pinned, unpinned) {
        (0, 0) => {
            fm_status(w, "This folder cannot be pinned to Quick access", true);
            return;
        }
        (p, 0) => format!("{p} folder(s) pinned to Quick access · Ctrl+B again to unpin"),
        (0, u) => format!("{u} folder(s) unpinned from Quick access"),
        (p, u) => format!("{p} folder(s) pinned, {u} unpinned"),
    };
    fm_status(w, &msg, false);
    crate::files::sidebar::refresh_drives(w.sidebar);
}
/// Ctrl+A select all; Ctrl+Shift+A invert selection (Dolphin).
pub(crate) fn select_all(w: &mut FmWin, invert: bool) {
    use windows::Win32::UI::Shell::{IFolderView, SVGIO_ALLVIEW, SVSI_DESELECT, SVSI_SELECT};
    let Some(fv) = fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok()) else {
        return;
    };
    let fv1: IFolderView = fv.clone().into();
    // SAFETY: active view owned by the UI thread.
    unsafe {
        let n = fv1.ItemCount(SVGIO_ALLVIEW).unwrap_or(0).max(0) as usize;
        let mut sel = vec![false; n];
        if invert {
            let mut i = -1;
            while let Ok(k) = fv.GetSelectedItem(i + 1) {
                if k < 0 || k as usize >= n || k <= i {
                    break;
                }
                sel[k as usize] = true;
                i = k;
            }
        }
        for (i, s) in sel.iter().enumerate() {
            let on = !*s;
            let _ = fv1.SelectItem(i as i32, if on { SVSI_SELECT.0 as u32 } else { SVSI_DESELECT.0 as u32 });
        }
    }
}

/// Ctrl+H: show/hide hidden files (the same Windows setting as Explorer's
/// View > Show > Hidden items), then refresh all tabs.
pub(crate) fn toggle_hidden(w: &mut FmWin) {
    use windows::Win32::UI::Shell::{SHGetSetSettings, SHELLSTATEA, SSF_SHOWALLOBJECTS};
    let mut ss = SHELLSTATEA::default();
    // SAFETY: local struct; only the fShowAllObjects bit (bit 0) is read/written.
    let on = unsafe {
        SHGetSetSettings(Some(&mut ss), SSF_SHOWALLOBJECTS, false);
        let on = ss._bitfield1 & 1 == 0;
        ss._bitfield1 = (ss._bitfield1 & !1) | on as i32;
        SHGetSetSettings(Some(&mut ss), SSF_SHOWALLOBJECTS, true);
        on
    };
    for t in w.tab.iter() {
        if let Some(sv) = fm_current_view(t) {
            // SAFETY: view owned by the UI thread.
            let _ = unsafe { sv.Refresh() };
        }
    }
    fm_status(w, if on { "Hidden items shown · Ctrl+H to hide" } else { "Hidden items hidden" }, false);
}

/// Free space of the active folder's drive ("120 GB free"), cached per folder for 5 seconds.
pub(crate) fn free_label(w: &mut FmWin) -> Option<String> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path = crate::files::bar::fm_tab_path(w, w.tabs.active)?;
    if let Some((p, at, s)) = &w.ops.free {
        if *p == path && at.elapsed() < Duration::from_secs(5) {
            return s.clone();
        }
    }
    let mut free = 0u64;
    let is_fs = path.len() >= 2 && (path.as_bytes()[1] == b':' || path.starts_with("\\\\"));
    // SAFETY: local NUL-terminated path.
    let ok = is_fs && unsafe { GetDiskFreeSpaceExW(&HSTRING::from(path.as_str()), Some(&mut free), None, None) }.is_ok();
    let s = ok.then(|| format!("{} free", fmt_size(free)));
    w.ops.free = Some((path, Instant::now(), s.clone()));
    s
}

// ---- selection size ----

/// Called after the selection status is refreshed: recompute the size when the selection changed.
pub(crate) fn sel_changed(w: &mut FmWin) {
    let paths = if w.n_sel > 0 { selection_paths(w) } else { Vec::new() };
    let mut hs = DefaultHasher::new();
    paths.hash(&mut hs);
    let key = hs.finish();
    if key == w.ops.sel_key {
        return;
    }
    w.ops.sel_key = key;
    w.ops.sel_size = None;
    w.ops.sel_largest = None;
    w.ops.meta = if paths.len() == 1 { crate::files::props::meta_label(&paths[0]) } else { None };
    let gen = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    if paths.is_empty() {
        return;
    }
    let h = w.h.0 as isize;
    std::thread::spawn(move || measure(h, gen, paths));
}

/// Sizes on their way from `measure` to the frame window.
static SIZES: aether_core::sync::Mailbox<SizeMsg> = aether_core::sync::Mailbox::new();

fn post(h: isize, gen: u64, bytes: u64, done: bool, files: u64, dirs: u64, largest: Option<(String, u64)>) {
    let _ = SIZES.post_raw(h, MSG_SELSIZE, gen as usize, SizeMsg { bytes, done, files, dirs, largest });
}

/// Background thread: sum file sizes; symbolic links/junctions are not followed. Stops when the selection changes.
fn measure(h: isize, gen: u64, paths: Vec<PathBuf>) {
    let mut total = 0u64;
    let (mut files, mut dirs) = (0u64, 0u64);
    let mut stack: Vec<PathBuf> = Vec::new();
    let mut any_dir = false;
    let mut top_files = 0u64;
    let mut top_dirs = 0u64;
    let mut largest: Option<(String, u64)> = None;
    for p in paths {
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.is_dir() => {
                any_dir = true;
                top_dirs += 1;
                stack.push(p);
            }
            Ok(m) => {
                top_files += 1;
                let sz = m.len();
                total += sz;
                if largest.as_ref().is_none_or(|(_, prev)| sz > *prev) {
                    if let Some(n) = p.file_name().map(|x| x.to_string_lossy().into_owned()) {
                        largest = Some((n, sz));
                    }
                }
            }
            Err(_) => {}
        }
    }
    let mut last = Instant::now();
    while let Some(dir) = stack.pop() {
        if GEN.load(Ordering::Relaxed) != gen {
            return;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                dirs += 1;
                stack.push(e.path());
            } else if let Ok(m) = e.metadata() {
                files += 1;
                let sz = m.len();
                total += sz;
                if largest.as_ref().is_none_or(|(_, prev)| sz > *prev) {
                    if let Some(n) = e.file_name().to_str().map(str::to_string) {
                        largest = Some((n, sz));
                    }
                }
            }
        }
        if last.elapsed() > Duration::from_millis(400) {
            last = Instant::now();
            post(h, gen, total, false, files, dirs, largest.clone());
        }
    }
    let (f, d) = if any_dir { (files + top_files, dirs + top_dirs) } else if top_files > 1 { (top_files, 0) } else { (u64::MAX, 0) };
    let show_largest = (top_files + top_dirs > 1 || any_dir).then_some(largest).flatten();
    post(h, gen, total, true, f, d, show_largest);
}

/// MSG_SELSIZE on the frame window.
pub(crate) fn on_msg(h: HWND, wp: WPARAM, lp: LPARAM) {
    if let Some(m) = SIZES.take(h, lp) {
        crate::files::app::fm_with_win(h, |w| show_size(w, wp, m));
    }
}

fn show_size(w: &mut FmWin, wp: WPARAM, m: SizeMsg) {
    if wp.0 as u64 != GEN.load(Ordering::Relaxed) {
        return;
    }
    w.ops.sel_size = Some((m.bytes, m.done, m.files, m.dirs));
    w.ops.sel_largest = m.largest;
    // SAFETY: window owned by this thread.
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false);
    }
}

/// "12.4 MB" (1024 units, like Explorer).
pub(crate) fn fmt_size(b: u64) -> String {
    const U: [&str; 5] = ["byte", "KB", "MB", "GB", "TB"];
    if b < 1024 {
        return format!("{b} byte{}", if b == 1 { "" } else { "s" });
    }
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let s = if v < 10.0 { format!("{v:.2}") } else if v < 100.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {}", s, U[i])
}

/// Extra status bar text for the selection.
pub(crate) fn sel_label(w: &FmWin) -> Option<String> {
    let meta = w.ops.meta.clone();
    let Some((b, done, files, dirs)) = w.ops.sel_size else { return meta };
    let mut s = if done { fmt_size(b) } else { format!("{}…", fmt_size(b)) };
    // Folder contents summary (Dolphin: information panel): files and subfolders inside the selection.
    if done && files != u64::MAX {
        s.push_str(&format!("  \u{00B7}  {files} files, {dirs} folders"));
    }
    if done {
        if let Some((ref name, sz)) = w.ops.sel_largest {
            if sz > 0 {
                s.push_str(&format!("  \u{00B7}  largest: {name} ({})", fmt_size(sz)));
            }
        }
    }
    if let Some(m) = meta {
        s.push_str("  ·  ");
        s.push_str(&m);
    }
    Some(s)
}

/// Force re-reading the selection's rating/tags (after props.rs writes).
pub(crate) fn meta_invalidate(w: &mut FmWin) {
    w.ops.sel_key = 0;
    sel_changed(w);
}
