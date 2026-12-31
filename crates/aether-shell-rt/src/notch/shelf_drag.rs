//! Dragging files into the notch and out of it (OLE).

use std::path::Path;
use windows::Win32::Foundation::{DV_E_FORMATETC, E_NOTIMPL, E_POINTER, OLE_E_ADVISENOTSUPPORTED, POINTL, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA,
    STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropSource, IDropTarget,
    IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    DROPFILES, DragQueryFileW, HDROP, ILFindLastID, ILFree, IShellFolder, SHBindToParent, SHDoDragDrop,
    SHParseDisplayName,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GUI_INMOVESIZE, GetGUIThreadInfo};
use windows::core::{BOOL, Error as WinError, implement};
use crate::prelude::*;
use super::ids::{NI_SHELF_DRAG_ALL, NI_SHELF_ITEM, NTT_SHELF};
use super::open::{nt_open, nt_open_for_drop};
use super::parts::nt_inval;
use super::place::EdgeSample;
use super::shelf::{NT_SHELF_MAX, nt_shelf_add_paths, nt_shelf_set_status};
use super::state::NOTCH;

/// Files dragged over the notch.
pub(super) struct DropState {
    pub(super) hover: Cell<bool>,
    pub(super) peek: Cell<bool>,
}

impl DropState {
    pub(super) const fn new() -> Self {
        Self {
            hover: Cell::new(false),
            peek: Cell::new(false),
        }
    }
}

static NT_DROP_TARGET: SyncCell<RefCell<Option<windows::Win32::System::Ole::IDropTarget>>> =
    SyncCell::new(RefCell::new(None));

/// Files dragged to the top edge open the drop area: the drag must have started elsewhere and rest on the first row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DropHold {
    /// The button went down away from the edge, so this is a drag and not a click there.
    pub(super) dragging: bool,
    pub(super) since: Option<u64>,
}

impl DropHold {
    pub fn step(&mut self, p: EdgeSample) -> bool {
        if !p.down {
            *self = DropHold::default();
            return false;
        }
        if p.y != 0 || p.x.abs() > p.half {
            *self = DropHold { dragging: true, since: None };
            return false;
        }
        if !self.dragging {
            return false;
        }
        let t = *self.since.get_or_insert(p.now);
        if p.now.saturating_sub(t) < 300 {
            return false;
        }
        *self = DropHold::default();
        true
    }
}

pub(super) const NT_CF_HDROP: u16 = 15;

pub(super) fn nt_is_window_movesize() -> bool {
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

pub(super) fn nt_alloc_hdrop(paths: &[String]) -> Option<HGLOBAL> {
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
    // SAFETY: the block has room for the head and all names.
    unsafe {
        let df = ptr as *mut DROPFILES;
        (*df).pFiles = hdr_bytes as u32;
        (*df).fWide = BOOL(1);
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr.add(hdr_bytes), wide.len() * 2);
        let _ = GlobalUnlock(g);
    }
    Some(g)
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

pub(super) fn nt_shelf_start_drag(h: HWND, hit_id: i32) {
    let paths: Vec<String> = if hit_id == NI_SHELF_DRAG_ALL {
        NOTCH.shelf.items.borrow().iter().map(|i| i.path.clone()).collect()
    } else if (NI_SHELF_ITEM..NI_SHELF_ITEM + NT_SHELF_MAX as i32).contains(&hit_id) {
        let idx = (hit_id - NI_SHELF_ITEM) as usize;
        NOTCH.shelf.items.borrow().get(idx).map(|i| vec![i.path.clone()]).unwrap_or_default()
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
    NOTCH.drop.hover.set(true);
    let eff = unsafe {
        SHDoDragDrop(
            Some(h),
            &data,
            None::<&IDropSource>,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
        )
    };
    NOTCH.drop.hover.set(false);
    if let Ok(done_eff) = eff {
        if done_eff == DROPEFFECT_MOVE {
            let mut list = NOTCH.shelf.items.borrow_mut();
            list.retain(|it| Path::new(&it.path).exists());
            nt_shelf_set_status("Moved to destination");
        } else if done_eff == DROPEFFECT_COPY {
            nt_shelf_set_status("Copied to destination");
        }
    }
    nt_inval();
}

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
            NOTCH.drop.hover.set(true);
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
            unsafe { *pdweffect = if NOTCH.drop.hover.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows_core::Result<()> {
        NOTCH.drop.hover.set(false);
        NOTCH.drop.peek.set(false);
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
        NOTCH.drop.hover.set(false);
        NOTCH.drop.peek.set(false);
        if !pdweffect.is_null() {
            // SAFETY: pdweffect is provided by OLE.
            unsafe { *pdweffect = if paths.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY } };
        }
        if !paths.is_empty() {
            let added = nt_shelf_add_paths(&paths);
            let total = NOTCH.shelf.items.borrow().len();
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

pub(super) fn nt_shelf_register_drop(h: HWND) {
    // SAFETY: OleInitialize and RegisterDragDrop on our own notch window.
    unsafe {
        let _ = OleInitialize(None);
        let dt: IDropTarget = NotchDropTarget.into();
        if RegisterDragDrop(h, &dt).is_ok() {
            *NT_DROP_TARGET.borrow_mut() = Some(dt);
        }
    }
}

pub(super) fn nt_shelf_unregister_drop(h: HWND) {
    if NT_DROP_TARGET.borrow_mut().take().is_some() {
        // SAFETY: RevokeDragDrop matches the successful RegisterDragDrop call.
        let _ = unsafe { RevokeDragDrop(h) };
    }
}
