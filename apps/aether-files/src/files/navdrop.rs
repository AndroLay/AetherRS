//! Drag and drop onto the sidebar, the tabs and the breadcrumbs, and the sidebar's right-click menu.
//! Dropping is delegated to the target folder's own shell drop handler, so copy/move rules, the right-button
//! drag menu, progress and conflicts behave exactly as in the file list.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::time::Instant;

use windows::core::{implement, Interface, Ref, Result, HSTRING, PCSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, POINTL, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IBindCtx, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, RevokeDragDrop, DROPEFFECT, DROPEFFECT_LINK, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, CLSID_DragDropHelper, IContextMenu, IContextMenu3, IDropTargetHelper, IShellItem, IShellItemArray,
    SHCreateItemFromIDList, SHCreateItemFromParsingName, SHCreateShellItemArrayFromDataObject, CMF_EXTENDEDVERBS,
    CMF_NORMAL, CMINVOKECOMMANDINFO, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetClientRect, PostMessageW, SendMessageW, TrackPopupMenuEx, SW_SHOWNORMAL,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_MOUSEWHEEL,
};

use crate::files::app::{dpi_of, fm_with_win, px};
use crate::files::popup::{show_animated_menu, FmMenuItem};
use crate::files::sidebar::{self, Node};
use crate::files::state::{FM_HIT_CRUMB, FM_HIT_TAB, FM_HIT_TABCLOSE};
use crate::files::tags;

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

fn shell_item(path: Option<&str>, pidl: Option<&[u8]>) -> Option<IShellItem> {
    // SAFETY: the PIDL copy is freed after the item is created.
    unsafe {
        if let Some(b) = pidl {
            let p = sidebar::bytes_to_cotask_pidl(b);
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
    fn hwnd(&self) -> HWND {
        HWND(self.h as *mut c_void)
    }

    fn place(&self, pt: &POINTL) -> Option<Place> {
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
                    path: crate::files::bar::fm_tab_path(w, hit.index),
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

    fn leave_target(&self) {
        let old = self.over.borrow_mut().take();
        if let Some(t) = old.and_then(|o| o.target) {
            let _ = unsafe { t.DragLeave() };
        }
    }

    fn update(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) {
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
            if let (Some(t), Some(d)) = (&target, self.data.borrow().as_ref()) {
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
    fn spring(&self) {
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
                        crate::files::bar::fm_activate_tab(w);
                    }
                });
            }
            Spring::None => {}
        }
    }

    fn edge_scroll(&self, pt: &POINTL) {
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

    fn finish(&self) {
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
        crate::files::ops::mark_shell_op();
        match o.target {
            Some(t) => unsafe { t.Drop(d, keys, *pt, eff) },
            None => Ok(()),
        }
    }
}

// ---- right-click menu ----

thread_local! {
    /// The classic menu being shown, which draws its own submenus.
    static CLASSIC: RefCell<Option<IContextMenu3>> = const { RefCell::new(None) };
}

/// Messages the classic menu needs while it is open (sidebar window procedure).
pub(crate) fn menu_msg(m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    // WM_DRAWITEM, WM_MEASUREITEM, WM_INITMENUPOPUP, WM_MENUCHAR
    if !matches!(m, 0x002B | 0x002C | 0x0117 | 0x0120) {
        return None;
    }
    let cm = CLASSIC.with(|c| c.borrow().clone())?;
    let mut r = LRESULT(0);
    unsafe { cm.HandleMenuMsg2(m, wp, lp, Some(&mut r)) }.ok().map(|_| r)
}

/// Every command Windows and installed apps offer for the item.
fn classic_menu(owner: HWND, n: &Node, at: POINT) {
    let Some(item) = shell_item(n.path.as_deref(), n.pidl.as_deref()) else { return };
    // SAFETY: the menu is destroyed below; verbs are passed as command offsets.
    unsafe {
        let Ok(cm) = item.BindToHandler::<_, IContextMenu>(None::<&IBindCtx>, &BHID_SFUIObject) else { return };
        let Ok(menu) = CreatePopupMenu() else { return };
        if cm.QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXTENDEDVERBS).is_ok() {
            CLASSIC.with(|c| *c.borrow_mut() = cm.cast().ok());
            let id = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, owner, None).0;
            CLASSIC.with(|c| c.borrow_mut().take());
            if id > 0 {
                let ci = CMINVOKECOMMANDINFO {
                    cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd: owner,
                    lpVerb: PCSTR((id - 1) as usize as *const u8),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                let _ = cm.InvokeCommand(&ci);
            }
        }
        let _ = DestroyMenu(menu);
    }
}

/// Right-click (or the menu key) on a sidebar row. `at` is in sidebar client coordinates.
pub(crate) fn sidebar_menu(h: HWND, frame: HWND, n: Node, at: POINT) {
    let Some((dark, accent)) = fm_with_win(frame, |w| (w.dark, w.accent)) else { return };
    let mut pt = at;
    // SAFETY: h is our window.
    let _ = unsafe { ClientToScreen(h, &mut pt) };
    let is_tag = n.path.as_deref().is_some_and(|p| p.starts_with(tags::TAG_URI_PREFIX));
    let dir = n.path.clone().filter(|p| !is_tag && std::path::Path::new(p).is_dir());
    let drive = dir.as_deref().is_some_and(|p| p.len() <= 3);
    let bin = n.path.as_deref().is_some_and(|p| p.to_ascii_uppercase().contains("645FF040"));
    let removable = drive && n.removable;
    let mut m = vec![
        FmMenuItem::action(1, "\u{E838}", "Open", "Enter", false, true),
        FmMenuItem::action(2, "\u{E8A0}", "Open in new tab", "", false, n.path.is_some()),
        FmMenuItem::action(3, "\u{E8A7}", "Open in new window", "", false, dir.is_some()),
    ];
    if n.has_children {
        m.push(if n.expanded {
            FmMenuItem::action(4, "\u{E70E}", "Collapse", "", false, true)
        } else {
            FmMenuItem::action(4, "\u{E70D}", "Expand", "", false, true)
        });
    }
    if let Some(d) = &dir {
        m.push(FmMenuItem::sep());
        if !drive {
            let pinned = crate::files::ops::is_pinned(&crate::files::ops::pinned_folders(), d);
            let (g, l) = if pinned { ("\u{E77A}", "Unpin from Quick access") } else { ("\u{E718}", "Pin to Quick access") };
            m.push(FmMenuItem::action(5, g, l, "", false, true));
        }
        m.push(FmMenuItem::action(6, "\u{E756}", "Open in Terminal", "", false, true));
        m.push(FmMenuItem::action(7, "\u{E8C8}", "Copy path", "", false, true));
    }
    if removable {
        m.push(FmMenuItem::action(8, "\u{F847}", "Eject", "", false, true));
    }
    if bin {
        m.push(FmMenuItem::action(9, "\u{E74D}", "Empty Recycle Bin", "", false, true));
    }
    if n.is_pc || n.is_network {
        m.push(FmMenuItem::sep());
        m.push(FmMenuItem::action(12, "\u{E8CE}", "Map network drive...", "", false, true));
        m.push(FmMenuItem::action(13, "\u{E8CD}", "Disconnect network drive...", "", false, true));
    }
    if !is_tag {
        m.push(FmMenuItem::sep());
        m.push(FmMenuItem::action(10, "\u{E946}", "Properties", "", false, true));
        m.push(FmMenuItem::action(11, "\u{E712}", "Show more options", "", false, true));
    }
    let anchor = RECT { left: pt.x, top: pt.y, right: pt.x + 1, bottom: pt.y + 1 };
    let Some(id) = show_animated_menu(frame, dark, accent, anchor, m) else { return };
    match id {
        1 => sidebar::navigate_node(frame, n.path, n.pidl, false),
        2 => sidebar::navigate_node(frame, n.path, n.pidl, true),
        3 => {
            crate::files::frame::fm_open(dir.as_deref(), false);
        }
        4 => sidebar::toggle_row(h, n.index),
        5 => {
            let d = dir.unwrap_or_default();
            let before = crate::files::ops::is_pinned(&crate::files::ops::pinned_folders(), &d);
            if !(before && crate::files::ops::invoke_verb(frame, &d, "unpinfromhome")) {
                crate::files::ops::invoke_verb(frame, &d, "pintohome");
            }
            sidebar::refresh_drives(h);
        }
        6 => {
            let d = dir.unwrap_or_default();
            fm_with_win(frame, |w| {
                if !w.term_on {
                    crate::files::extras::term_toggle(w);
                }
                if !w.term.0.is_null() {
                    crate::files::term::term_sync(w.term, &d);
                }
            });
        }
        7 => {
            let s = format!("\"{}\"", dir.unwrap_or_default());
            fm_with_win(frame, |w| {
                if crate::files::extras::clip_set(w.h, &s) {
                    crate::files::app::fm_status(w, "Path copied", false);
                }
            });
        }
        8 => {
            let d = dir.unwrap_or_default();
            let ok = crate::files::ops::invoke_verb(frame, &d, "eject");
            fm_with_win(frame, |w| {
                let s = if ok { "Ejecting the drive..." } else { "This drive is busy — inspecting open handles..." };
                crate::files::app::fm_status(w, s, !ok);
            });
            if !ok && !d.is_empty() {
                let owner_raw = frame.0 as isize;
                let path_buf = std::path::PathBuf::from(d);
                std::thread::spawn(move || {
                    crate::copy_dlg::problem::show_locks_dialog(
                        HWND(owner_raw as *mut c_void),
                        &path_buf,
                    );
                });
            }
        }
        9 => {
            // Windows asks for confirmation itself.
            let _ = unsafe { windows::Win32::UI::Shell::SHEmptyRecycleBinW(Some(frame), None, 0) };
        }
        10 => {
            if let Some(item) = shell_item(n.path.as_deref(), n.pidl.as_deref()) {
                // SAFETY: the verb string is static.
                unsafe {
                    if let Ok(cm) = item.BindToHandler::<_, IContextMenu>(None::<&IBindCtx>, &BHID_SFUIObject) {
                        let ci = CMINVOKECOMMANDINFO {
                            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                            hwnd: frame,
                            lpVerb: windows::core::s!("properties"),
                            nShow: SW_SHOWNORMAL.0,
                            ..Default::default()
                        };
                        let _ = cm.InvokeCommand(&ci);
                    }
                }
            }
        }
        11 => classic_menu(h, &n, pt),
        12 | 13 => network_drive_dialog(frame, id == 12),
        _ => {}
    }
}

/// Windows' own dialogs for connecting and disconnecting network drives.
pub(crate) fn network_drive_dialog(frame: HWND, connect: bool) {
    #[link(name = "mpr")]
    extern "system" {
        fn WNetConnectionDialog(h: *mut c_void, kind: u32) -> u32;
        fn WNetDisconnectDialog(h: *mut c_void, kind: u32) -> u32;
    }
    const RESOURCETYPE_DISK: u32 = 1;
    let owner = frame.0 as isize;
    // On its own thread: the dialog is modal and the window must keep painting meanwhile.
    std::thread::spawn(move || {
        let h = owner as *mut c_void;
        // SAFETY: the owner is our window; both dialogs return a status code.
        unsafe {
            if connect {
                WNetConnectionDialog(h, RESOURCETYPE_DISK);
            } else {
                WNetDisconnectDialog(h, RESOURCETYPE_DISK);
            }
            // New drives arrive as a device change; ask for a refresh as well in case none is sent.
            let _ = PostMessageW(Some(HWND(h)), 0x0219, WPARAM(0), LPARAM(0));
        }
    });
}
