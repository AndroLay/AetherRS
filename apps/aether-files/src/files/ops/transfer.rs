//! Copy, cut, and sending files to the other pane.

use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::{
    FileOperation, FOF_ALLOWUNDO, FOF_NOCONFIRMMKDIR, IFileOperation, IFolderView2, IShellItem, IShellItemArray,
    SHCreateItemFromIDList,
};
use windows::core::Interface;

use crate::files::state::FmWin;
use crate::files::win::{fm_active, fm_current_view, fm_status, selection, visible_pair};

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

/// Shift+F5 (copy) / Shift+F6 (move): the active pane's selection to the other pane's folder.
pub(crate) fn transfer(w: &mut FmWin, mv: bool) {
    let Some((lp, rp)) = visible_pair(w) else {
        fm_status(w, "Open the split view (Ctrl+Shift+S) first", true);
        return;
    };
    let other = if w.tabs.active as usize == lp { rp } else { lp };
    let dest_pidl = w.tab[other].cur;
    if dest_pidl.is_null() {
        return;
    }
    let sel: Option<IShellItemArray> = fm_active(w)
        .and_then(|t| fm_current_view(t))
        .and_then(|sv| sv.cast::<IFolderView2>().ok())
        // SAFETY: active view; GetSelection(false) = selected items only.
        .and_then(|fv| unsafe { fv.GetSelection(false) }.ok());
    let n = sel.as_ref().and_then(|a| unsafe { a.GetCount() }.ok()).unwrap_or(0);
    let Some(sel) = sel.filter(|_| n > 0) else {
        fm_status(w, "Select files or folders first", true);
        return;
    };
    let src_paths = crate::files::win::selected(w);
    let dst_dir = crate::files::state::pidl_to_path(dest_pidl).map(std::path::PathBuf::from);
    // Only names that are free now: undo must never touch a file that was there before the operation.
    let expected_pairs: Vec<(std::path::PathBuf, std::path::PathBuf)> = dst_dir
        .as_ref()
        .map(|d| {
            src_paths
                .iter()
                .filter_map(|s| Some((s.clone(), d.join(s.file_name()?))))
                .filter(|(_, d)| !d.exists())
                .collect()
        })
        .unwrap_or_default();

    // SAFETY: COM on the UI thread (STA); the progress dialog is owned by this window.
    let res = unsafe {
        (|| -> windows::core::Result<bool> {
            let dest: IShellItem = SHCreateItemFromIDList(dest_pidl)?;
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            op.SetOwnerWindow(w.h)?;
            op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR)?;
            if mv {
                op.MoveItems(&sel, &dest)?;
            } else {
                op.CopyItems(&sel, &dest)?;
            }
            op.PerformOperations()?;
            Ok(op.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false))
        })()
    };
    // The progress/conflict dialog takes focus: return it to the view so the next arrow/Shift+F5 works.
    if let Some(t) = fm_active(w) {
        crate::files::layout::fm_focus_view(t);
    }
    let verb = if mv { "moved" } else { "copied" };
    match res {
        Ok(true) => fm_status(w, "Canceled", false),
        Ok(false) => {
            let done_pairs: Vec<(std::path::PathBuf, std::path::PathBuf)> =
                expected_pairs.into_iter().filter(|(_, d)| d.exists()).collect();
            if !done_pairs.is_empty() {
                crate::files::ops::undo::record_transfer(mv, done_pairs);
            }
            fm_status(w, &format!("{n} item(s) {verb} to the other pane"), false);
        }
        Err(e) => fm_status(w, &format!("Failed: {}", e.message()), true),
    }
}
