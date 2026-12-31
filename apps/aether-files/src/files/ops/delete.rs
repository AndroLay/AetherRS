//! Moves the selection to the Recycle Bin.

use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::{FileOperation, FOF_ALLOWUNDO, IFileOperation};
use windows::core::Interface;

use crate::files::ops::undo::{
    DeletedItem, ingest_copy_journal, notify_dir_changed, now_ms, push_undo, refresh_tab_views, UndoOp,
};
use crate::files::state::FmWin;
use crate::files::win::{fm_status, selection, selection_paths};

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
                    crate::files::asks::found_gone(w.h);
                    fm_status(w, &format!("Moved {n} item(s) to Recycle Bin · Ctrl+Z to undo"), false);
                    return;
                }
            }
            refresh_tab_views(w);
            crate::files::asks::found_gone(w.h);
            fm_status(w, "Deleted", false);
        }
        Err(e) => {
            fm_status(w, &format!("Could not delete: {}", e.message()), true);
        }
    }
}
