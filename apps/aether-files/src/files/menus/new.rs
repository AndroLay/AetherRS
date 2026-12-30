//! "New": folder, and what Windows and other programs offer to make.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject};
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::UI::Shell::{
    CLSID_NewMenu, CMF_NORMAL, CMINVOKECOMMANDINFO, IContextMenu, IContextMenu2, IContextMenu3, IShellExtInit,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetSubMenu, SW_SHOWNORMAL, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR,
};
use windows::core::{Interface, PCSTR};

use crate::files::menus::popup::screen_pt;
use crate::files::state::FmWin;
use crate::files::win::{cur_path, fm_active, fm_current_view, fm_status};

thread_local! {
    static ACTIVE_MENU: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
}

/// Called by wndproc for WM_INITMENUPOPUP/DRAWITEM/MEASUREITEM/MENUCHAR while a shell menu is open.
pub(crate) fn menu_msg(m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if !matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        return None;
    }
    let cm = ACTIVE_MENU.with(|c| c.borrow().clone())?;
    if let Ok(cm3) = cm.cast::<IContextMenu3>() {
        let mut r = LRESULT(0);
        if unsafe { cm3.HandleMenuMsg2(m, wp, lp, Some(&mut r)) }.is_ok() {
            return Some(r);
        }
        return None;
    }
    if m == WM_MENUCHAR {
        return None;
    }
    if let Ok(cm2) = cm.cast::<IContextMenu2>() {
        if unsafe { cm2.HandleMenuMsg(m, wp, lp) }.is_ok() {
            return Some(LRESULT(if m == WM_INITMENUPOPUP { 0 } else { 1 }));
        }
    }
    None
}

fn invoke(cm: &IContextMenu, id: u32, h: HWND) -> bool {
    let mut ici: CMINVOKECOMMANDINFO = unsafe { std::mem::zeroed() };
    ici.cbSize = std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32;
    ici.hwnd = h;
    ici.lpVerb = PCSTR(id as usize as *const u8);
    ici.nShow = SW_SHOWNORMAL.0;
    unsafe { cm.InvokeCommand(&ici) }.is_ok()
}

/// "New" menu like Explorer: contents from CLSID_NewMenu (ShellNew in the registry). Fallback: create a new folder.
pub(crate) fn new_menu(w: &mut FmWin, anchor: RECT) {
    let Some(t) = fm_active(w) else { return };
    let cur = t.cur;
    let view = fm_current_view(t);
    if cur.is_null() {
        return;
    }
    let cm: Option<IContextMenu> =
        unsafe { CoCreateInstance(&CLSID_NewMenu, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok();
    let Some(cm) = cm else {
        crate::files::ops::create::new_folder(w);
        return;
    };
    if let Ok(init) = cm.cast::<IShellExtInit>() {
        let _ = unsafe { init.Initialize(Some(cur as *const ITEMIDLIST), None::<&IDataObject>, None) };
    }
    // Site = the folder view: the new item is selected right away and enters rename mode, like Explorer.
    let site = cm.cast::<IObjectWithSite>().ok();
    if let (Some(s), Some(v)) = (site.as_ref(), view.as_ref()) {
        let _ = unsafe { s.SetSite(v) };
    }
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let ok = unsafe { cm.QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL) }.is_ok();
    let sub = unsafe { GetSubMenu(menu, 0) };
    let target = if !ok {
        None
    } else if sub.is_invalid() {
        Some(menu)
    } else {
        Some(sub)
    };
    let mut done = false;
    if let Some(target) = target {
        use crate::files::menus::popup::{FmMenuItem, show_animated_menu};
        use windows::Win32::UI::WindowsAndMessaging::{GetMenuItemCount, GetMenuItemID, GetMenuStringW, MF_BYPOSITION};
        let mut items = Vec::new();
        let count = unsafe { GetMenuItemCount(Some(target)) };
        for i in 0..count {
            let cmd_id = unsafe { GetMenuItemID(target, i) };
            if cmd_id == 0 || cmd_id == u32::MAX {
                if !items.is_empty() && !matches!(items.last(), Some(FmMenuItem::Sep)) {
                    items.push(FmMenuItem::sep());
                }
                continue;
            }
            let mut buf = [0u16; 256];
            let n = unsafe { GetMenuStringW(target, i as u32, Some(&mut buf), MF_BYPOSITION) };
            if n == 0 {
                continue;
            }
            let raw = String::from_utf16_lossy(&buf[..n as usize]).replace('&', "");
            let low = raw.to_ascii_lowercase();
            let glyph = if low.contains("folder") {
                "\u{E8F4}"
            } else if low.contains("shortcut") {
                "\u{E71B}"
            } else if low.contains("zip") || low.contains("compress") {
                "\u{F012}"
            } else {
                "\u{E8A5}"
            };
            items.push(FmMenuItem::action(cmd_id as usize, glyph, raw, "", false, true));
        }
        let pt0 = screen_pt(w.h, anchor.left, anchor.top);
        let pt1 = screen_pt(w.h, anchor.right, anchor.bottom);
        let chosen = show_animated_menu(
            w.h,
            w.dark,
            w.accent,
            RECT { left: pt0.x, top: pt0.y, right: pt1.x, bottom: pt1.y },
            items,
        );
        if let Some(id) = chosen {
            if id > 0 {
                let dir_before = cur_path(w);
                let before_entries: std::collections::HashSet<std::ffi::OsString> = if !dir_before.is_empty() {
                    std::fs::read_dir(&dir_before)
                        .ok()
                        .map(|rd| rd.flatten().map(|e| e.file_name()).collect())
                        .unwrap_or_default()
                } else {
                    Default::default()
                };
                done = invoke(&cm, (id - 1) as u32, w.h);
                if !done {
                    fm_status(w, "The new item could not be created", true);
                } else if !dir_before.is_empty() {
                    if let Ok(rd) = std::fs::read_dir(&dir_before) {
                        let created: Vec<(std::path::PathBuf, std::path::PathBuf)> = rd
                            .flatten()
                            .filter(|e| !before_entries.contains(&e.file_name()))
                            .map(|e| {
                                let p = e.path();
                                (p.clone(), p)
                            })
                            .collect();
                        if !created.is_empty() {
                            crate::files::ops::undo::record_transfer(false, created);
                        }
                    }
                }
            }
        } else {
            done = true;
        }
    }
    let _ = unsafe { DestroyMenu(menu) };
    if let Some(s) = site {
        let _ = unsafe { s.SetSite(None::<&windows::core::IUnknown>) };
    }
    if !done && target.is_none() {
        crate::files::ops::create::new_folder(w);
    }
}
