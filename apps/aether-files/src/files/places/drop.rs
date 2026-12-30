//! Drag and drop onto the sidebar, the tabs and the breadcrumbs, and the sidebar's right-click menu.
//! Dropping is delegated to the target folder's own shell drop handler, so copy/move rules, the right-button
//! drag menu, progress and conflicts behave exactly as in the file list.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::time::Instant;

use windows::core::{implement, Ref, Result, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, POINTL, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IBindCtx, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, RevokeDragDrop, DROPEFFECT, DROPEFFECT_LINK, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, CLSID_DragDropHelper, IDropTargetHelper, IShellItem, IShellItemArray,
    SHCreateItemFromIDList, SHCreateItemFromParsingName, SHCreateShellItemArrayFromDataObject, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, SendMessageW, WM_MOUSEWHEEL,
};

use crate::files::win::{dpi_of, fm_with_win, px};
use crate::files::{tags, win};
use crate::files::places::sidebar;
use crate::files::state::{FM_HIT_CRUMB, FM_HIT_TAB, FM_HIT_TABCLOSE};

/// What the pointer is over: a stable key plus how to reach the folder.
struct Place {
    key: String,
    path: Option<String>,
    pidl: Option<Vec<u8>>,
    /// Opens by itself when the drag rests here.
    spring: Spring,
}

#[derive(Clone, Copy, PartialEq)]
enum Spring {
    None,
    Expand(i32),
    Tab(i32),
}

struct Over {
    key: String,
    target: Option<IDropTarget>,
    tag: Option<String>,
    since: Instant,
    spring: Spring,
}

#[implement(IDropTarget)]
struct Target {
    h: isize,
    is_sidebar: bool,
    data: RefCell<Option<IDataObject>>,
    over: RefCell<Option<Over>>,
    helper: Option<IDropTargetHelper>,
    scrolled: Cell<Option<Instant>>,
}

const SPRING_MS: u128 = 750;

/// Accept drops on a window of ours (the frame or its sidebar).
pub(crate) fn register(h: HWND, is_sidebar: bool) {
    // SAFETY: OLE is initialized on this thread (fm_main); the window outlives the registration (see revoke).
    let _ = unsafe { RegisterDragDrop(h, &new_target(h, is_sidebar)) };
}

pub(crate) fn new_target(h: HWND, is_sidebar: bool) -> IDropTarget {
    Target {
        h: h.0 as isize,
        is_sidebar,
        data: RefCell::new(None),
        over: RefCell::new(None),
        // SAFETY: COM is initialized on this thread.
        helper: unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok(),
        scrolled: Cell::new(None),
    }
    .into()
}

pub(crate) fn revoke(h: HWND) {
    // SAFETY: harmless when the window was never registered.
    let _ = unsafe { RevokeDragDrop(h) };
}

pub(crate) fn shell_item(path: Option<&str>, pidl: Option<&[u8]>) -> Option<IShellItem> {
    // SAFETY: the PIDL copy is freed after the item is created.
    unsafe {
        if let Some(b) = pidl {
            let p = win::bytes_to_cotask_pidl(b);
            if p.is_null() {
                return None;
            }
            let it = SHCreateItemFromIDList(p).ok();
            CoTaskMemFree(Some(p as *const c_void));
            return it;
        }
        SHCreateItemFromParsingName(&HSTRING::from(path?), None::<&IBindCtx>).ok()
    }
}

/// File paths in a drag.
fn dragged_paths(data: &IDataObject) -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: each display name is freed after it is copied.
    unsafe {
        let Ok(arr) = SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(data) else { return out };
        for i in 0..arr.GetCount().unwrap_or(0) {
            if let Ok(p) = arr.GetItemAt(i).and_then(|it| it.GetDisplayName(SIGDN_FILESYSPATH)) {
                out.push(String::from_utf16_lossy(p.as_wide()));
                CoTaskMemFree(Some(p.0 as *const c_void));
            }
        }
    }
    out
}

impl Target_Impl {
    pub(crate) fn hwnd(&self) -> HWND {
        HWND(self.h as *mut c_void)
    }

    pub(crate) fn place(&self, pt: &POINTL) -> Option<Place> {
        let h = self.hwnd();
        let mut c = POINT { x: pt.x, y: pt.y };
        // SAFETY: h is our window.
        let _ = unsafe { ScreenToClient(h, &mut c) };
        if self.is_sidebar {
            let n = sidebar::node_at(h, c.y)?;
            return Some(Place {
                key: format!("s{}:{}", n.index, n.label),
                spring: if n.has_children && !n.expanded { Spring::Expand(n.index) } else { Spring::None },
                path: n.path,
                pidl: n.pidl,
            });
        }
        fm_with_win(h, |w| {
            let hit = crate::files::chrome::hit_test(w, c.x, c.y);
            match hit.kind {
                FM_HIT_TAB | FM_HIT_TABCLOSE => Some(Place {
                    key: format!("t{}", hit.index),
                    path: crate::files::win::fm_tab_path(w, hit.index),
                    pidl: None,
                    spring: if hit.index == w.tabs.active { Spring::None } else { Spring::Tab(hit.index) },
                }),
                FM_HIT_CRUMB => Some(Place {
                    key: format!("c{}", hit.index),
                    path: crate::files::chrome::crumb_path(w, hit.index),
                    pidl: None,
                    spring: Spring::None,
                }),
                _ => None,
            }
        })
        .flatten()
    }

    pub(crate) fn leave_target(&self) {
        let old = self.over.borrow_mut().take();
        if let Some(t) = old.and_then(|o| o.target) {
            let _ = unsafe { t.DragLeave() };
        }
    }

    pub(crate) fn update(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) {
        // SAFETY: OLE passes a valid effect pointer; it is restored to the source's allowed effects before each call.
        let allowed = unsafe { *eff };
        let place = self.place(pt);
        let key = place.as_ref().map(|p| p.key.clone());
        let same = self.over.borrow().as_ref().map(|o| o.key.clone()) == key;
        if !same {
            self.leave_target();
            if self.is_sidebar {
                let row = place.as_ref().and_then(|p| p.key[1..].split(':').next().and_then(|n| n.parse().ok()));
                sidebar::set_drop_row(self.hwnd(), row.unwrap_or(-1));
            }
            let Some(p) = place else {
                unsafe { *eff = DROPEFFECT_NONE };
                return;
            };
            let tag = p.path.as_deref().and_then(|s| s.strip_prefix(tags::TAG_URI_PREFIX)).map(str::to_string);
            let target = if tag.is_some() {
                None
            } else {
                shell_item(p.path.as_deref(), p.pidl.as_deref())
                    .and_then(|it| unsafe { it.BindToHandler::<_, IDropTarget>(None::<&IBindCtx>, &BHID_SFUIObject) }.ok())
            };
            // Copied: the target belongs to another program, and it may let messages through while it answers.
            let data = self.data.borrow().clone();
            if let (Some(t), Some(d)) = (&target, &data) {
                if unsafe { t.DragEnter(d, keys, *pt, eff) }.is_err() {
                    unsafe { *eff = DROPEFFECT_NONE };
                }
            }
            *self.over.borrow_mut() = Some(Over { key: p.key, target, tag, since: Instant::now(), spring: p.spring });
        } else if let Some(t) = self.over.borrow().as_ref().and_then(|o| o.target.clone()) {
            if unsafe { t.DragOver(keys, *pt, eff) }.is_err() {
                unsafe { *eff = DROPEFFECT_NONE };
            }
        }
        // Tags take links; everything without a handler refuses the drop.
        let (is_tag, has_target) = self.over.borrow().as_ref().map_or((false, false), |o| {
            (o.tag.as_deref().is_some_and(|t| !t.is_empty()), o.target.is_some())
        });
        if is_tag {
            let link = if allowed.0 & DROPEFFECT_LINK.0 != 0 { DROPEFFECT_LINK } else { DROPEFFECT(allowed.0 & 1) };
            unsafe { *eff = link };
        } else if !has_target {
            unsafe { *eff = DROPEFFECT_NONE };
        }
        self.spring();
        self.edge_scroll(pt);
    }

    /// Open the tab or expand the folder the drag has been resting on.
    pub(crate) fn spring(&self) {
        let act = {
            let mut o = self.over.borrow_mut();
            match o.as_mut() {
                Some(o) if o.spring != Spring::None && o.since.elapsed().as_millis() >= SPRING_MS => {
                    std::mem::replace(&mut o.spring, Spring::None)
                }
                _ => return,
            }
        };
        match act {
            Spring::Expand(i) => sidebar::expand_row(self.hwnd(), i),
            Spring::Tab(i) => {
                fm_with_win(self.hwnd(), |w| {
                    if i < w.tabs.n {
                        w.tabs.active = i;
                        crate::files::asks::show_tab(w);
                    }
                });
            }
            Spring::None => {}
        }
    }

    pub(crate) fn edge_scroll(&self, pt: &POINTL) {
        if !self.is_sidebar || self.scrolled.get().is_some_and(|t| t.elapsed().as_millis() < 90) {
            return;
        }
        let h = self.hwnd();
        let (mut c, mut rc) = (POINT { x: pt.x, y: pt.y }, RECT::default());
        // SAFETY: h is our window.
        unsafe {
            let _ = ScreenToClient(h, &mut c);
            let _ = GetClientRect(h, &mut rc);
        }
        let edge = px(24, dpi_of(h));
        let delta: i32 = if c.y < edge {
            60
        } else if c.y > rc.bottom - edge {
            -60
        } else {
            return;
        };
        self.scrolled.set(Some(Instant::now()));
        let _ = unsafe { SendMessageW(h, WM_MOUSEWHEEL, Some(WPARAM((delta as u32 as usize) << 16)), Some(LPARAM(0))) };
    }

    pub(crate) fn finish(&self) {
        self.data.borrow_mut().take();
        self.over.borrow_mut().take();
        if self.is_sidebar {
            sidebar::set_drop_row(self.hwnd(), -1);
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        *self.data.borrow_mut() = data.cloned();
        self.update(keys, pt, eff);
        if let (Some(hp), Some(d)) = (&self.helper, data.as_ref()) {
            let _ = unsafe { hp.DragEnter(self.hwnd(), d, &POINT { x: pt.x, y: pt.y }, *eff) };
        }
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        self.update(keys, pt, eff);
        if let Some(hp) = &self.helper {
            let _ = unsafe { hp.DragOver(&POINT { x: pt.x, y: pt.y }, *eff) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(hp) = &self.helper {
            let _ = unsafe { hp.DragLeave() };
        }
        self.leave_target();
        self.finish();
        Ok(())
    }

    fn Drop(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        if let (Some(hp), Some(d)) = (&self.helper, data.as_ref()) {
            let _ = unsafe { hp.Drop(d, &POINT { x: pt.x, y: pt.y }, *eff) };
        }
        let over = self.over.borrow_mut().take();
        self.finish();
        let (Some(o), Some(d)) = (over, data.as_ref()) else {
            unsafe { *eff = DROPEFFECT_NONE };
            return Ok(());
        };
        if let Some(tag) = o.tag.filter(|t| !t.is_empty()) {
            for p in dragged_paths(d) {
                let p = std::path::Path::new(&p);
                if !tags::has_tag(&tag, p) {
                    tags::toggle_tag(&tag, p);
                }
            }
            if self.is_sidebar {
                sidebar::refresh_drives(self.hwnd());
            }
            unsafe { *eff = DROPEFFECT_LINK };
            return Ok(());
        }
        crate::files::ops::undo::mark_shell_op();
        match o.target {
            Some(t) => unsafe { t.Drop(d, keys, *pt, eff) },
            None => Ok(()),
        }
    }
}

// ---- right-click menu ----
