//! Dragging icons out (SHDoDragDrop) and dropping on the desktop or on an icon (IDropTarget, passed on).

use std::collections::HashSet;
use windows::Win32::Foundation::POINTL;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl,
    OleInitialize, RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    CLSID_DragDropHelper, FOLDERID_Desktop, IDropTargetHelper, ILClone, ILFree, IShellFolder, SHBindToParent,
    SHDoDragDrop, SHGetKnownFolderIDList,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::core::implement;
use aether_shell_rt::prelude::*;
use super::draw::{invalidate_all, invalidate_icon};
use super::icons::{all_columns, desk_icons_layout, schedule_reload, work_area};
use super::items::desktop_folder;
use super::selection::{Pidls, hit, selected_pidls};
use super::slots::{find_free_slot, icon_key, save_slots};
use super::state::{desk_hwnd, state, state_mut};

thread_local! {
    /// The registered drop target (RegisterDragDrop holds its own reference).
    static DROP_TARGET: RefCell<Option<IDropTarget>> = const { RefCell::new(None) };
}

fn ensure_ole() -> bool {
    if let Some(v) = state().ole_ok {
        return v;
    }
    // SAFETY: the main thread is an STA (RoInitialize); OleInitialize adds a reference that is never released.
    let ok = unsafe { OleInitialize(None) }.is_ok();
    if !ok {
        log("desk: OleInitialize failed; drag and drop on the desktop is off");
    }
    state_mut().ole_ok = Some(ok);
    ok
}

pub(super) fn start_drag(start_pt: POINT) {
    let pidls = selected_pidls();
    if pidls.0.is_empty() || !ensure_ole() {
        return;
    }
    // Snapshot selected icons' current grid cells so dropping on the desktop background repositions them cleanly.
    let wa = work_area();
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    {
        let mut st = state_mut();
        if let Some(m) = st.m {
            let ox = wa.left - vx + m.margin;
            let oy = wa.top - vy + m.margin;
            let items: Vec<(String, i32, i32)> = st
                .icons
                .iter()
                .filter(|ic| ic.selected)
                .map(|ic| {
                    let c = ((ic.x - ox) as f32 / m.cell_w as f32).round() as i32;
                    let r = ((ic.y - oy) as f32 / m.cell_h as f32).round() as i32;
                    (icon_key(ic), c.max(0), r.max(0))
                })
                .collect();
            if !items.is_empty() {
                st.internal_drag = Some((start_pt, items));
            }
        }
    }
    let Some(sf) = desktop_folder() else {
        state_mut().internal_drag = None;
        return;
    };
    // SAFETY: the copied pidls live during the call.
    let Ok(data) = (unsafe { sf.GetUIObjectOf::<IDataObject>(desk_hwnd(), &pidls.arr(), None) }) else {
        state_mut().internal_drag = None;
        return;
    };
    // SHDoDragDrop brings the shell's own drag source and picture.
    let _ = unsafe {
        SHDoDragDrop(
            Some(desk_hwnd()),
            &data,
            None::<&windows::Win32::System::Ole::IDropSource>,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
        )
    };
    state_mut().internal_drag = None;
}

struct DropSt {
    data: Option<IDataObject>,
    cur: Option<IDropTarget>,
    /// The target icon (-1 = the desktop background).
    cur_idx: i32,
    helper: Option<IDropTargetHelper>,
}

#[implement(IDropTarget)]
struct DeskDrop {
    st: RefCell<DropSt>,
}

impl IDropTarget_Impl for DeskDrop_Impl {
    fn DragEnter(
        &self,
        pdataobj: windows_core::Ref<'_, IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let data: Option<IDataObject> = pdataobj.ok().ok().cloned();
        let (idx, t) = target_at(pt);
        let mut st = self.st.borrow_mut();
        if st.helper.is_none() {
            st.helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }.ok();
        }
        // SAFETY: pdweffect comes from OLE and is valid during the call.
        unsafe {
            let mut eff = *pdweffect;
            if let (Some(t), Some(d)) = (&t, &data) {
                if t.DragEnter(d, grfkeystate, *pt, &mut eff).is_err() {
                    eff = DROPEFFECT_NONE;
                }
            } else {
                eff = DROPEFFECT_NONE;
            }
            if let (Some(hp), Some(d)) = (&st.helper, &data) {
                let p = POINT { x: pt.x, y: pt.y };
                let _ = hp.DragEnter(desk_hwnd(), d, &p, eff);
            }
            *pdweffect = eff;
        }
        st.data = data;
        st.cur = t;
        st.cur_idx = idx;
        drop(st);
        drop_hover(if idx >= 0 { idx } else { -1 });
        Ok(())
    }

    fn DragOver(&self, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> windows_core::Result<()> {
        let (idx, t) = target_at(pt);
        let mut st = self.st.borrow_mut();
        // SAFETY: pdweffect comes from OLE.
        let is_internal_bg = idx < 0 && state().internal_drag.is_some();
        unsafe {
            let mut eff = *pdweffect;
            if is_internal_bg {
                if idx != st.cur_idx {
                    if let Some(old) = st.cur.take() {
                        let _ = old.DragLeave();
                    }
                    st.cur = t;
                    st.cur_idx = idx;
                }
                eff = DROPEFFECT_MOVE;
            } else if idx != st.cur_idx {
                if let Some(old) = st.cur.take() {
                    let _ = old.DragLeave();
                }
                st.cur = t;
                st.cur_idx = idx;
                match (&st.cur, &st.data) {
                    (Some(c), Some(d)) => {
                        if c.DragEnter(d, grfkeystate, *pt, &mut eff).is_err() {
                            eff = DROPEFFECT_NONE;
                        }
                    }
                    _ => eff = DROPEFFECT_NONE,
                }
            } else if let Some(c) = &st.cur {
                if c.DragOver(grfkeystate, *pt, &mut eff).is_err() {
                    eff = DROPEFFECT_NONE;
                }
            } else {
                eff = DROPEFFECT_NONE;
            }
            if let Some(hp) = &st.helper {
                let p = POINT { x: pt.x, y: pt.y };
                let _ = hp.DragOver(&p, eff);
            }
            *pdweffect = eff;
        }
        drop(st);
        drop_hover(if idx >= 0 { idx } else { -1 });
        Ok(())
    }

    fn DragLeave(&self) -> windows_core::Result<()> {
        let mut st = self.st.borrow_mut();
        // SAFETY: a valid COM object.
        unsafe {
            if let Some(c) = st.cur.take() {
                let _ = c.DragLeave();
            }
            if let Some(hp) = &st.helper {
                let _ = hp.DragLeave();
            }
        }
        st.data = None;
        st.cur_idx = -1;
        drop(st);
        drop_hover(-1);
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: windows_core::Ref<'_, IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let data: Option<IDataObject> = pdataobj.ok().ok().cloned();
        let (cur, cur_idx, helper) = {
            let mut st = self.st.borrow_mut();
            st.data = None;
            let ci = std::mem::replace(&mut st.cur_idx, -1);
            (st.cur.take(), ci, st.helper.clone())
        };
        // Reposition dragged desktop icons freely when dropped onto empty desktop background.
        if cur_idx < 0 {
            let dragged = state_mut().internal_drag.take();
            if let Some((start_pt, items)) = dragged {
                let dp = client_pt(pt);
                let wa = work_area();
                let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
                let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
                let slots_copy = {
                    let mut st = state_mut();
                    if let Some(m) = st.m {
                        let ox = wa.left - vx + m.margin;
                        let oy = wa.top - vy + m.margin;
                        let rows = (((wa.bottom - wa.top) - 2 * m.margin) / m.cell_h).max(1);
                        let cols = (((wa.right - wa.left) - 2 * m.margin) / m.cell_w).max(1);
                        let dc = ((dp.x - start_pt.x) as f32 / m.cell_w as f32).round() as i32;
                        let dr = ((dp.y - start_pt.y) as f32 / m.cell_h as f32).round() as i32;
                        let dragged_keys: HashSet<&str> = items.iter().map(|(k, _, _)| k.as_str()).collect();
                        let mut occupied: HashSet<(i32, i32)> = HashSet::new();
                        for ic in &st.icons {
                            let k = icon_key(ic);
                            if !dragged_keys.contains(k.as_str()) {
                                let c = ((ic.x - ox) as f32 / m.cell_w as f32).round() as i32;
                                let r = ((ic.y - oy) as f32 / m.cell_h as f32).round() as i32;
                                occupied.insert((c.max(0), r.clamp(0, rows - 1)));
                            }
                        }
                        for (k, oc, or) in items {
                            let snapped = find_free_slot((oc + dc, or + dr), all_columns(ox, m.cell_w, cols), rows, &occupied);
                            occupied.insert(snapped);
                            st.slots.insert(k, snapped);
                        }
                    }
                    st.slots.clone()
                };
                save_slots(&slots_copy);
                desk_icons_layout();
                invalidate_all();
                unsafe {
                    if let (Some(hp), Some(d)) = (&helper, &data) {
                        let p = POINT { x: pt.x, y: pt.y };
                        let _ = hp.Drop(d, &p, DROPEFFECT_MOVE);
                    }
                    *pdweffect = DROPEFFECT_MOVE;
                }
                drop_hover(-1);
                return Ok(());
            }
        }
        // SAFETY: pdweffect comes from OLE.
        unsafe {
            let mut eff = *pdweffect;
            match (&cur, &data) {
                (Some(c), Some(d)) => {
                    if c.Drop(d, grfkeystate, *pt, &mut eff).is_err() {
                        eff = DROPEFFECT_NONE;
                    }
                }
                _ => eff = DROPEFFECT_NONE,
            }
            if let (Some(hp), Some(d)) = (&helper, &data) {
                let p = POINT { x: pt.x, y: pt.y };
                let _ = hp.Drop(d, &p, eff);
            }
            *pdweffect = eff;
        }
        drop_hover(-1);
        schedule_reload(300);
        Ok(())
    }
}

fn client_pt(pt: &POINTL) -> POINT {
    let mut p = POINT { x: pt.x, y: pt.y };
    // SAFETY: our own desktop window.
    let _ = unsafe { ScreenToClient(desk_hwnd(), &mut p) };
    p
}

/// The target at this point: an icon that takes drops (folder, program, Recycle Bin), otherwise the background.
fn target_at(pt: &POINTL) -> (i32, Option<IDropTarget>) {
    let p = client_pt(pt);
    if let Some(i) = hit(p.x, p.y) {
        let (pidl, sel) = {
            let st = state();
            let ic = &st.icons[i];
            // SAFETY: Pidls owns the copy.
            (Pidls(vec![unsafe { ILClone(ic.pidl) }]), ic.selected)
        };
        // An item being dragged is not its own target.
        if !sel {
            if let Some(sf) = desktop_folder() {
                // SAFETY: pidl is valid during the call.
                if let Ok(t) = unsafe { sf.GetUIObjectOf::<IDropTarget>(desk_hwnd(), &pidl.arr(), None) } {
                    return (i as i32, Some(t));
                }
            }
        }
    }
    (-1, desktop_item_ui::<IDropTarget>())
}

fn drop_hover(idx: i32) {
    let old = {
        let mut st = state_mut();
        std::mem::replace(&mut st.hover, idx)
    };
    if old != idx {
        invalidate_icon(old);
        invalidate_icon(idx);
    }
}

/// The IContextMenu or IDropTarget of the user's Desktop folder itself (for Paste, and drops on the background).
fn desktop_item_ui<T: Interface>() -> Option<T> {
    // SAFETY: the absolute pidl is freed at the end; `last` points into it and is used before ILFree.
    unsafe {
        let abs = SHGetKnownFolderIDList(&FOLDERID_Desktop, 0, None).ok()?;
        let mut last: *mut ITEMIDLIST = std::ptr::null_mut();
        let out = SHBindToParent::<IShellFolder>(abs, Some(&mut last))
            .ok()
            .and_then(|parent| parent.GetUIObjectOf::<T>(desk_hwnd(), &[last as *const ITEMIDLIST], None).ok());
        ILFree(Some(abs));
        out
    }
}

pub(super) fn ensure_drop_target() {
    let h = desk_hwnd();
    if h.0.is_null() || DROP_TARGET.with(|d| d.borrow().is_some()) || !ensure_ole() {
        return;
    }
    let t: IDropTarget = DeskDrop {
        st: RefCell::new(DropSt { data: None, cur: None, cur_idx: -1, helper: None }),
    }
    .into();
    // SAFETY: h is our own desktop window; revoked in desk_icons_clear.
    if unsafe { RegisterDragDrop(h, &t) }.is_ok() {
        DROP_TARGET.with(|d| *d.borrow_mut() = Some(t));
    } else {
        log("desk: RegisterDragDrop failed");
    }
}

pub(super) fn drop_target_off(h: HWND) {
    if DROP_TARGET.with(|d| d.borrow_mut().take()).is_some() && !h.0.is_null() {
        // SAFETY: h was registered by ensure_drop_target.
        let _ = unsafe { RevokeDragDrop(h) };
    }
}
