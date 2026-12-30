// Notch Multi-File & App Drag-and-Drop Shelf (Drop Tray):
// - Accepts multi-file/folder/app drops from anywhere via OLE IDropTarget (CF_HDROP)
// - Auto-reveals at the top screen edge when dragging files (without interfering with Snap Layouts)
// - Holds up to 64 items with smooth scrolling in a clean 2-column grid
// - Supports native drag-out (SHDoDragDrop) for 1 item or Drag All (Copy & Move), plus Copy All / Cut-Move All clipboard actions.
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use std::path::Path;
use windows::core::{implement, Error as WinError, BOOL};
use windows::Win32::Foundation::{
    DV_E_FORMATETC, E_NOTIMPL, E_POINTER, OLE_E_ADVISENOTSUPPORTED, POINTL, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{
    IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, DATADIR_GET, DVASPECT_CONTENT,
    FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::GMEM_ZEROINIT;
use windows::Win32::System::Ole::{
    IDropSource, IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    DragQueryFileW, ILFindLastID, ILFree, IShellFolder, SHBindToParent, SHDoDragDrop, SHParseDisplayName, DROPFILES,
    HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GUITHREADINFO, GUI_INMOVESIZE};

const NT_CF_HDROP: u16 = 15;

fn nt_is_window_movesize() -> bool {
    let mut gti = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: gti is initialized with cbSize and lives for the call.
    if unsafe { GetGUIThreadInfo(0, &mut gti) }.is_ok() {
        (gti.flags.0 & GUI_INMOVESIZE.0) != 0
    } else {
        false
    }
}

fn nt_shelf_set_status(msg: &str) {
    *NT_SHELF_STATUS.borrow_mut() = (msg.to_string(), nt_tick64());
}

fn nt_shelf_make_item(path: &str) -> Option<ShelfItem> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = Path::new(trimmed);
    let md = std::fs::metadata(p).ok();
    let is_dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| trimmed.to_string());
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let is_app = !is_dir && matches!(ext.as_str(), "exe" | "lnk" | "msi" | "bat" | "cmd" | "appref-ms");
    let meta = if is_dir {
        "Folder".to_string()
    } else if is_app {
        if ext == "lnk" { "App shortcut".to_string() } else { "Application".to_string() }
    } else if let Some(m) = md {
        crate::fmt::fmt_bytes(m.len())
    } else {
        "File".to_string()
    };
    Some(ShelfItem {
        path: trimmed.to_string(),
        name,
        meta,
        is_dir,
        is_app,
    })
}

fn nt_shelf_add_paths(paths: &[String]) -> usize {
    let mut list = NT_SHELF.borrow_mut();
    let mut added = 0usize;
    for raw in paths {
        if list.len() >= NT_SHELF_MAX {
            break;
        }
        let low = raw.to_ascii_lowercase();
        if list.iter().any(|it| it.path.to_ascii_lowercase() == low) {
            continue;
        }
        if let Some(item) = nt_shelf_make_item(raw) {
            list.push(item);
            added += 1;
        }
    }
    added
}

fn nt_shelf_item_glyph(item: &ShelfItem) -> u16 {
    if item.is_dir {
        return 0xE8B7; // folder
    }
    if item.is_app {
        return 0xE74C; // app / executable
    }
    let ext = Path::new(&item.path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ico" => 0xEB9F,
        "mp4" | "mkv" | "webm" | "mov" | "avi" => 0xE714,
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" => 0xE8D6,
        "zip" | "7z" | "rar" | "tar" | "gz" => 0xF012,
        "pdf" | "doc" | "docx" | "txt" | "md" | "rs" | "json" | "toml" => 0xE8A5,
        _ => 0xE8A5,
    }
}

fn nt_alloc_hdrop(paths: &[String]) -> Option<HGLOBAL> {
    if paths.is_empty() {
        return None;
    }
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(p.encode_utf16());
        wide.push(0);
    }
    wide.push(0); // double NUL terminator
    let hdr_bytes = std::mem::size_of::<DROPFILES>();
    let total_bytes = hdr_bytes + wide.len() * 2;
    // SAFETY: GlobalAlloc allocates movable memory for CF_HDROP.
    let g = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) }.ok()?;
    let ptr = unsafe { GlobalLock(g) } as *mut u8;
    if ptr.is_null() {
        let _ = unsafe { GlobalFree(Some(g)) };
        return None;
    }
    unsafe {
        let df = ptr as *mut DROPFILES;
        (*df).pFiles = hdr_bytes as u32;
        (*df).fWide = BOOL(1);
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr.add(hdr_bytes), wide.len() * 2);
        let _ = GlobalUnlock(g);
    }
    Some(g)
}

fn nt_shelf_clipboard(paths: &[String], cut_move: bool) -> bool {
    let Some(g_drop) = nt_alloc_hdrop(paths) else {
        return false;
    };
    let wnd = NT_WND.get();
    // SAFETY: standard Win32 clipboard sequence for CF_HDROP + Preferred DropEffect.
    unsafe {
        if OpenClipboard(Some(wnd)).is_err() {
            let _ = GlobalFree(Some(g_drop));
            return false;
        }
        let _ = EmptyClipboard();
        if SetClipboardData(NT_CF_HDROP as u32, Some(HANDLE(g_drop.0))).is_err() {
            let _ = GlobalFree(Some(g_drop));
            let _ = CloseClipboard();
            return false;
        }
        let fmt_eff = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if fmt_eff != 0 {
            if let Ok(g_eff) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4) {
                let p = GlobalLock(g_eff) as *mut u32;
                if !p.is_null() {
                    *p = if cut_move { DROPEFFECT_MOVE.0 } else { DROPEFFECT_COPY.0 };
                    let _ = GlobalUnlock(g_eff);
                    if SetClipboardData(fmt_eff, Some(HANDLE(g_eff.0))).is_err() {
                        let _ = GlobalFree(Some(g_eff));
                    }
                } else {
                    let _ = GlobalFree(Some(g_eff));
                }
            }
        }
        let _ = CloseClipboard();
    }
    true
}

fn nt_shelf_copy_one(idx: usize) {
    let path = NT_SHELF.borrow().get(idx).map(|i| (i.path.clone(), i.name.clone()));
    if let Some((p, name)) = path {
        if nt_shelf_clipboard(&[p], false) {
            nt_shelf_set_status(&format!("Copied \"{}\" \u{2014} Ctrl+V to paste", name));
        }
    }
}

// Lightweight CF_HDROP IDataObject for cross-folder multi-file drag-out via SHDoDragDrop.
#[implement(IDataObject)]
struct ShelfDataObject {
    paths: Vec<String>,
}

fn nt_is_hdrop_fmt(fmt: *const FORMATETC) -> bool {
    if fmt.is_null() {
        return false;
    }
    // SAFETY: caller provides a valid FORMATETC pointer.
    let f = unsafe { &*fmt };
    f.cfFormat == NT_CF_HDROP
        && (f.dwAspect & DVASPECT_CONTENT.0) != 0
        && (f.tymed & TYMED_HGLOBAL.0 as u32) != 0
}

impl IDataObject_Impl for ShelfDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> windows_core::Result<STGMEDIUM> {
        if !nt_is_hdrop_fmt(pformatetcin) {
            return Err(WinError::from(DV_E_FORMATETC));
        }
        let g = nt_alloc_hdrop(&self.paths).ok_or_else(|| WinError::from(DV_E_FORMATETC))?;
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: g },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        })
    }

    fn GetDataHere(&self, _pformatetc: *const FORMATETC, _pmedium: *mut STGMEDIUM) -> windows_core::Result<()> {
        Err(WinError::from(E_NOTIMPL))
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> windows_core::HRESULT {
        if nt_is_hdrop_fmt(pformatetc) { S_OK } else { DV_E_FORMATETC }
    }

    fn GetCanonicalFormatEtc(
        &self,
        _pformatectin: *const FORMATETC,
        pformatetcout: *mut FORMATETC,
    ) -> windows_core::HRESULT {
        if pformatetcout.is_null() {
            return E_POINTER;
        }
        // SAFETY: pformatetcout was checked for null.
        unsafe { (*pformatetcout).ptd = std::ptr::null_mut() };
        S_FALSE
    }

    fn SetData(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *const STGMEDIUM,
        _frelease: BOOL,
    ) -> windows_core::Result<()> {
        Err(WinError::from(E_NOTIMPL))
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> windows_core::Result<IEnumFORMATETC> {
        if dwdirection != DATADIR_GET.0 as u32 {
            return Err(WinError::from(E_NOTIMPL));
        }
        let fmt = [FORMATETC {
            cfFormat: NT_CF_HDROP,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        }];
        // SAFETY: fmt slice lives for the call.
        unsafe { windows::Win32::UI::Shell::SHCreateStdEnumFmtEtc(&fmt) }
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: windows_core::Ref<'_, IAdviseSink>,
    ) -> windows_core::Result<u32> {
        Err(WinError::from(OLE_E_ADVISENOTSUPPORTED))
    }

    fn DUnadvise(&self, _dwconnection: u32) -> windows_core::Result<()> {
        Err(WinError::from(OLE_E_ADVISENOTSUPPORTED))
    }

    fn EnumDAdvise(&self) -> windows_core::Result<IEnumSTATDATA> {
        Err(WinError::from(OLE_E_ADVISENOTSUPPORTED))
    }
}

fn nt_build_data_object(h: HWND, paths: &[String]) -> Option<IDataObject> {
    if paths.is_empty() {
        return None;
    }
    // Fast native Shell IDataObject (includes shell drag thumbnail) when all items share one parent folder.
    let first_parent = Path::new(&paths[0]).parent().map(|p| p.to_string_lossy().to_ascii_lowercase());
    let same_parent = first_parent.is_some()
        && paths
            .iter()
            .all(|p| Path::new(p).parent().map(|pp| pp.to_string_lossy().to_ascii_lowercase()) == first_parent);
    if same_parent {
        let mut abs_pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
        let mut ok = true;
        for p in paths {
            let w = to_wide_z(p);
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            let res = unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None) };
            if res.is_ok() && !pidl.is_null() {
                abs_pidls.push(pidl);
            } else {
                ok = false;
                break;
            }
        }
        let built = if ok && !abs_pidls.is_empty() {
            let parent: Option<IShellFolder> = unsafe { SHBindToParent(abs_pidls[0], None) }.ok();
            parent.and_then(|sf| {
                let children: Vec<*const ITEMIDLIST> =
                    abs_pidls.iter().map(|&p| unsafe { ILFindLastID(p) } as *const ITEMIDLIST).collect();
                unsafe { sf.GetUIObjectOf::<IDataObject>(h, &children, None) }.ok()
            })
        } else {
            None
        };
        for p in abs_pidls {
            unsafe { ILFree(Some(p)) };
        }
        if let Some(d) = built {
            return Some(d);
        }
    }
    // Fallback for multi-folder collections: clean CF_HDROP IDataObject supporting arbitrary paths together.
    Some(ShelfDataObject { paths: paths.to_vec() }.into())
}

fn nt_shelf_start_drag(h: HWND, hit_id: i32) {
    let paths: Vec<String> = if hit_id == NI_SHELF_DRAG_ALL {
        NT_SHELF.borrow().iter().map(|i| i.path.clone()).collect()
    } else if (NI_SHELF_ITEM..NI_SHELF_ITEM + NT_SHELF_MAX as i32).contains(&hit_id) {
        let idx = (hit_id - NI_SHELF_ITEM) as usize;
        NT_SHELF.borrow().get(idx).map(|i| vec![i.path.clone()]).unwrap_or_default()
    } else {
        Vec::new()
    };
    if paths.is_empty() {
        return;
    }
    let Some(data) = nt_build_data_object(h, &paths) else {
        return;
    };
    // Prevent WM_ACTIVATE from closing while SHDoDragDrop runs a modal drag loop.
    NT_DROP_HOVER.set(true);
    let eff = unsafe {
        SHDoDragDrop(
            Some(h),
            &data,
            None::<&IDropSource>,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
        )
    };
    NT_DROP_HOVER.set(false);
    if let Ok(done_eff) = eff {
        if done_eff == DROPEFFECT_MOVE {
            let mut list = NT_SHELF.borrow_mut();
            list.retain(|it| Path::new(&it.path).exists());
            nt_shelf_set_status("Moved to destination");
        } else if done_eff == DROPEFFECT_COPY {
            nt_shelf_set_status("Copied to destination");
        }
    }
    nt_inval();
}

// ---------------------------------------------------------------- OLE IDropTarget (Drag-IN to Notch Shelf)

fn nt_data_has_hdrop(data: &IDataObject) -> bool {
    let fmt = FORMATETC {
        cfFormat: NT_CF_HDROP,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: fmt is valid for the call.
    unsafe { data.QueryGetData(&fmt) == S_OK }
}

fn nt_extract_hdrop_paths(data: &IDataObject) -> Vec<String> {
    let fmt = FORMATETC {
        cfFormat: NT_CF_HDROP,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let Ok(mut stg) = (unsafe { data.GetData(&fmt) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    unsafe {
        if (stg.tymed & TYMED_HGLOBAL.0 as u32) != 0 {
            let hdrop = HDROP(stg.u.hGlobal.0);
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            for i in 0..count.min(NT_SHELF_MAX as u32) {
                let len = DragQueryFileW(hdrop, i, None);
                if len > 0 {
                    let mut buf = vec![0u16; len as usize + 1];
                    let got = DragQueryFileW(hdrop, i, Some(&mut buf));
                    if got > 0 {
                        out.push(String::from_utf16_lossy(&buf[..got as usize]));
                    }
                }
            }
        }
        ReleaseStgMedium(&mut stg);
    }
    out
}

#[implement(IDropTarget)]
struct NotchDropTarget;

impl IDropTarget_Impl for NotchDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: windows_core::Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let accepts = pdataobj.ok().ok().map(nt_data_has_hdrop).unwrap_or(false);
        if !pdweffect.is_null() {
            // SAFETY: pdweffect is provided by OLE.
            unsafe { *pdweffect = if accepts { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        }
        if accepts {
            NT_DROP_HOVER.set(true);
            nt_open_for_drop();
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        if !pdweffect.is_null() {
            // SAFETY: pdweffect is provided by OLE.
            unsafe { *pdweffect = if NT_DROP_HOVER.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows_core::Result<()> {
        NT_DROP_HOVER.set(false);
        NT_DROP_PEEK.set(false);
        nt_inval();
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: windows_core::Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let paths = pdataobj.ok().ok().map(nt_extract_hdrop_paths).unwrap_or_default();
        NT_DROP_HOVER.set(false);
        NT_DROP_PEEK.set(false);
        if !pdweffect.is_null() {
            // SAFETY: pdweffect is provided by OLE.
            unsafe { *pdweffect = if paths.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY } };
        }
        if !paths.is_empty() {
            let added = nt_shelf_add_paths(&paths);
            let total = NT_SHELF.borrow().len();
            if added > 0 {
                nt_shelf_set_status(&format!("Added {} item(s) \u{00B7} {} total held", added, total));
            } else {
                nt_shelf_set_status("Item(s) already in Shelf");
            }
            nt_open(NTT_SHELF);
        } else {
            nt_inval();
        }
        Ok(())
    }
}

fn nt_shelf_register_drop(h: HWND) {
    // SAFETY: OleInitialize and RegisterDragDrop on our own notch window.
    unsafe {
        let _ = OleInitialize(None);
        let dt: IDropTarget = NotchDropTarget.into();
        if RegisterDragDrop(h, &dt).is_ok() {
            *NT_DROP_TARGET.borrow_mut() = Some(dt);
        }
    }
}

fn nt_shelf_unregister_drop(h: HWND) {
    if NT_DROP_TARGET.borrow_mut().take().is_some() {
        // SAFETY: RevokeDragDrop matches the successful RegisterDragDrop call.
        let _ = unsafe { RevokeDragDrop(h) };
    }
}

// ---------------------------------------------------------------- Shelf UI & actions

fn nt_shelf_wheel(delta: i32) {
    let total = NT_SHELF.borrow().len() as i32;
    let rows = (total + 1) / 2;
    let max_scroll = (rows - 3).max(0);
    if max_scroll == 0 {
        NT_SHELF_SCROLL.set(0);
        return;
    }
    let step = if delta < 0 { 1 } else { -1 };
    let next = (NT_SHELF_SCROLL.get() + step).clamp(0, max_scroll);
    if next != NT_SHELF_SCROLL.get() {
        NT_SHELF_SCROLL.set(next);
        nt_inval();
    }
}

fn nt_shelf_act(id: i32) -> bool {
    if id == NI_SHELF_CLEAR {
        NT_SHELF.borrow_mut().clear();
        NT_SHELF_SCROLL.set(0);
        nt_shelf_set_status("Shelf cleared");
        nt_inval();
        return true;
    }
    if id == NI_SHELF_COPY_ALL {
        let paths: Vec<String> = NT_SHELF.borrow().iter().map(|i| i.path.clone()).collect();
        if nt_shelf_clipboard(&paths, false) {
            nt_shelf_set_status(&format!("Copied {} item(s) \u{2014} Ctrl+V to paste", paths.len()));
        }
        nt_inval();
        return true;
    }
    if id == NI_SHELF_CUT_ALL {
        let paths: Vec<String> = NT_SHELF.borrow().iter().map(|i| i.path.clone()).collect();
        if nt_shelf_clipboard(&paths, true) {
            nt_shelf_set_status(&format!("Cut {} item(s) \u{2014} Ctrl+V to move", paths.len()));
        }
        nt_inval();
        return true;
    }
    if id == NI_SHELF_DRAG_ALL {
        // Click without dragging: hint to user that they can drag this button or use Copy/Move.
        nt_shelf_set_status("Drag this chip into any folder or app to drop all");
        nt_inval();
        return true;
    }
    if (NI_SHELF_DEL..NI_SHELF_DEL + NT_SHELF_MAX as i32).contains(&id) {
        let idx = (id - NI_SHELF_DEL) as usize;
        let mut list = NT_SHELF.borrow_mut();
        if idx < list.len() {
            list.remove(idx);
            let rows = (list.len() as i32 + 1) / 2;
            let max_scroll = (rows - 3).max(0);
            NT_SHELF_SCROLL.set(NT_SHELF_SCROLL.get().min(max_scroll));
        }
        drop(list);
        nt_inval();
        return true;
    }
    if (NI_SHELF_ITEM..NI_SHELF_ITEM + NT_SHELF_MAX as i32).contains(&id) {
        let idx = (id - NI_SHELF_ITEM) as usize;
        let path = NT_SHELF.borrow().get(idx).map(|i| i.path.clone());
        if let Some(p) = path {
            nt_close(false);
            super::hooks::shell_open(&p);
        }
        return true;
    }
    false
}

fn nt_shelf_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(12.0);
    let items: Vec<ShelfItem> = NT_SHELF.borrow().clone();
    let count = items.len();

    // Header row: status/title on left, compact action chips on right
    let (st_msg, st_t) = NT_SHELF_STATUS.borrow().clone();
    let show_st = !st_msg.is_empty() && nt_tick64().wrapping_sub(st_t) < 3500;
    let hdr_txt = if show_st {
        st_msg
    } else if count == 0 {
        "Drop Shelf \u{00B7} Hold apps & files".to_string()
    } else {
        format!("Drop Shelf \u{00B7} {} held (drag out or right-click)", count)
    };
    let btns_w = if count > 0 { sf(254.0) } else { 0.0 };
    let hdr_r = (r - pad - btns_w).max(l + pad + sf(60.0));
    let hdr_fit = nt_fit(&hdr_txt, TF_SS.borrow().as_ref(), hdr_r - (l + pad));
    let hdr_c = if show_st { p.accent_ink } else { p.sub };
    text(&hdr_fit, TF_SS.borrow().as_ref(), l + pad, t + sf(10.0), hdr_r, t + sf(30.0), hdr_c, 1.0);

    if count > 0 {
        let by0 = t + sf(8.0);
        let by1 = t + sf(30.0);
        let mut bx = r - pad;
        let w_clr = sf(48.0);
        nt_chip(bx - w_clr, by0, bx, by1, "Clear", NI_SHELF_CLEAR, false);
        bx -= w_clr + sf(5.0);
        let w_cut = sf(52.0);
        nt_chip(bx - w_cut, by0, bx, by1, "Move", NI_SHELF_CUT_ALL, false);
        bx -= w_cut + sf(5.0);
        let w_cpy = sf(52.0);
        nt_chip(bx - w_cpy, by0, bx, by1, "Copy", NI_SHELF_COPY_ALL, false);
        bx -= w_cpy + sf(5.0);
        let w_drg = sf(76.0);
        nt_chip(bx - w_drg, by0, bx, by1, "Drag All", NI_SHELF_DRAG_ALL, true);
    }

    let body_t = t + sf(38.0);
    let body_b = b - pad;

    if NT_DROP_HOVER.get() {
        bt_card(l + pad, body_t, r - pad, body_b, sf(14.0), &p.accent_soft, &p.accent_line, 1.0);
        let cx = (l + r) * 0.5;
        let cy = (body_t + body_b) * 0.5;
        glyph(0xE896, TF_GLYPH_LG.borrow().as_ref(), cx, cy - sf(18.0), sf(15.0), p.accent, 1.0);
        wf_text_c("Release to drop into Shelf", TF_SS.borrow().as_ref(), cx, cy + sf(2.0), cy + sf(22.0), &p.text);
        wf_text_c("Supports multiple files, folders, and app shortcuts", TF_XS.borrow().as_ref(), cx, cy + sf(22.0), cy + sf(38.0), &p.sub);
        return;
    }

    if count == 0 {
        let cx = (l + r) * 0.5;
        let cy = (body_t + body_b) * 0.5;
        glyph(0xE8B7, TF_GLYPH_LG.borrow().as_ref(), cx, cy - sf(20.0), sf(15.0), p.accent, 0.9);
        wf_text_c("Drag & drop files, folders, or apps here", TF_SS.borrow().as_ref(), cx, cy + sf(2.0), cy + sf(22.0), &p.text);
        wf_text_c("Collect items from anywhere, then drag out or use Copy / Move", TF_XS.borrow().as_ref(), cx, cy + sf(22.0), cy + sf(38.0), &p.sub);
        return;
    }

    // 2-column scrollable grid (6 visible slots at once, up to 64 total)
    let cols = 2usize;
    let vis_rows = 3usize;
    let total_rows = (count + cols - 1) / cols;
    let max_scroll = (total_rows as i32 - vis_rows as i32).max(0);
    let scroll = NT_SHELF_SCROLL.get().clamp(0, max_scroll);
    NT_SHELF_SCROLL.set(scroll);

    let gap = sf(8.0);
    let sb_w = if max_scroll > 0 { sf(8.0) } else { 0.0 };
    let grid_r = r - pad - sb_w;
    let cell_w = ((grid_r - (l + pad) - gap) / 2.0).max(sf(80.0));
    let cell_h = ((body_b - body_t - gap * (vis_rows as f32 - 1.0)) / vis_rows as f32).max(sf(38.0));

    let start_idx = scroll as usize * cols;
    let end_idx = (start_idx + vis_rows * cols).min(count);
    for idx in start_idx..end_idx {
        let rel = idx - start_idx;
        let row = rel / cols;
        let col = rel % cols;
        let x0 = l + pad + col as f32 * (cell_w + gap);
        let y0 = body_t + row as f32 * (cell_h + gap);
        let x1 = x0 + cell_w;
        let y1 = y0 + cell_h;
        let item = &items[idx];
        let item_id = NI_SHELF_ITEM + idx as i32;
        let del_id = NI_SHELF_DEL + idx as i32;

        bt_card(x0, y0, x1, y1, sf(11.0), &p.panel, &p.line, 0.78);
        nt_hover(x0, y0, x1, y1, sf(11.0), item_id);

        let ic_x = x0 + sf(20.0);
        let ic_y = (y0 + y1) * 0.5;
        let ic_c = if item.is_dir {
            rgba(235, 184, 58, 1.0)
        } else if item.is_app {
            p.accent
        } else {
            p.glyph
        };
        fill_rr(ic_x - sf(13.0), ic_y - sf(13.0), ic_x + sf(13.0), ic_y + sf(13.0), sf(8.0), p.chip_hover, 0.9);
        glyph(nt_shelf_item_glyph(item), TF_GLYPH_SM.borrow().as_ref(), ic_x, ic_y, sf(8.0), ic_c, 1.0);

        let tx0 = x0 + sf(39.0);
        let tx1 = x1 - sf(26.0);
        let max_tw = (tx1 - tx0).max(sf(30.0));
        let name_fit = nt_fit(&item.name, TF_SS.borrow().as_ref(), max_tw);
        let meta_fit = nt_fit(&item.meta, TF_XS.borrow().as_ref(), max_tw);
        let mid = (y0 + y1) * 0.5;
        text(crate::lang::keep(&name_fit), TF_SS.borrow().as_ref(), tx0, y0 + sf(5.0), tx1, mid + sf(2.0), p.text, 1.0);
        text(&meta_fit, TF_XS.borrow().as_ref(), tx0, mid, tx1, y1 - sf(4.0), p.sub, 1.0);

        // Per-item remove button (registered after card hit so click takes priority)
        let dx = x1 - sf(13.0);
        nt_round_btn(dx, ic_y, sf(9.5), del_id, None);
        glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), dx, ic_y, sf(6.0), p.sub, 0.9);
    }

    // Minimal scrollbar thumb when more than 6 items are held
    if max_scroll > 0 {
        let track_h = (body_b - body_t).max(sf(20.0));
        let thumb_h = (track_h * (vis_rows as f32 / total_rows as f32)).max(sf(18.0));
        let frac = scroll as f32 / max_scroll as f32;
        let ty0 = body_t + frac * (track_h - thumb_h);
        let sx = r - pad - sf(3.0);
        fill_rr(sx, body_t, sx + sf(3.0), body_b, sf(1.5), p.track, 0.5);
        fill_rr(sx, ty0, sx + sf(3.0), ty0 + thumb_h, sf(1.5), p.sub, 0.7);
    }
}
