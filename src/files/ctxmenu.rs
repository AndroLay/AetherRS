//! Subclasses `SHELLDLL_DefView` inside `IExplorerBrowser` so right-clicking files in File Explorer
//! keeps 100% of native Windows shell extensions while upgrading "Open with" to list all matching
//! applications (via `SHAssocEnumHandlers`) and routing "Choose another app..." / `openas` to our
//! centered Win11 Mica "Open with" dialog (never clipped at the top-left corner).

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;

use windows::core::{Interface, PCSTR, PCWSTR, PSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyState, VK_SHIFT};
use windows::Win32::UI::Shell::{
    DefSubclassProc, IContextMenu, IContextMenu2, IContextMenu3, IFolderView2, IShellItem,
    IShellView, RemoveWindowSubclass, SetWindowSubclass, BHID_DataObject, BHID_SFUIObject,
    CMF_CANRENAME, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFOEX,
    GCS_VERBW, SIGDN_FILESYSPATH, SVSI_EDIT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const CMIC_MASK_UNICODE: u32 = 0x0000_4000;

use crate::files::app::{fm_active, fm_current_view, fm_win_of};
use crate::files::openwith::{self, OpenWithMenu, OW_CMD_CHOOSE, OW_CMD_FIRST};
use crate::wide::{from_wide, pcw, to_wide_z};

const SUBCLASS_ID: usize = 0x5731_434D; // "W1CM"
const CM_FIRST: u32 = 1;
const CM_LAST: u32 = 0x5FFF;

struct ActiveCtx {
    cm: IContextMenu,
    ow_menu: Option<HMENU>,
    ow_more: Option<HMENU>,
}

thread_local! {
    static ACTIVE_CTX: RefCell<Option<ActiveCtx>> = const { RefCell::new(None) };
}

/// Attach the context-menu subclass to the `SHELLDLL_DefView` window created by `IExplorerBrowser`.
pub(crate) fn attach(sv: &IShellView, frame_hwnd: HWND) {
    let Ok(view_hwnd) = (unsafe { sv.GetWindow() }) else {
        return;
    };
    if view_hwnd.0.is_null() {
        return;
    }
    // SAFETY: subclass removed automatically on WM_NCDESTROY; ref_data carries frame_hwnd.
    let _ = unsafe { SetWindowSubclass(view_hwnd, Some(defview_subclass), SUBCLASS_ID, frame_hwnd.0 as usize) };
}

fn class_name(h: HWND) -> String {
    if h.0.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut buf) }.max(0) as usize;
    from_wide(&buf[..n.min(buf.len())])
}

fn menu_text(menu: HMENU, pos: u32) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetMenuStringW(menu, pos, Some(&mut buf), MF_BYPOSITION) } as usize;
    from_wide(&buf[..n.min(buf.len())])
}

fn command_verb(cm: &IContextMenu, id: u32) -> String {
    if id < CM_FIRST || id > CM_LAST {
        return String::new();
    }
    let mut buf = [0u16; 128];
    let ok = unsafe {
        cm.GetCommandString((id - CM_FIRST) as usize, GCS_VERBW, None, PSTR(buf.as_mut_ptr() as *mut u8), 128)
    }
    .is_ok();
    if !ok {
        return String::new();
    }
    from_wide(&buf).to_ascii_lowercase()
}

fn fs_path(it: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let p = it.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

/// Find the position of the existing "Open with" item or submenu in `menu` so we can replace it
/// in place with our complete `SHAssocEnumHandlers` submenu.
fn find_openwith_slot(cm: &IContextMenu, menu: HMENU) -> Option<u32> {
    let n = unsafe { GetMenuItemCount(Some(menu)) };
    for i in 0..n {
        let pos = i as u32;
        let sub = unsafe { GetSubMenu(menu, i) };
        let clean = menu_text(menu, pos).replace('&', "").trim().to_ascii_lowercase();
        if clean == "open with" || clean == "open with..." || clean == "buka dengan" || clean == "buka dengan..." {
            return Some(pos);
        }
        if sub.0.is_null() {
            let id = unsafe { GetMenuItemID(menu, i) };
            if id != u32::MAX && command_verb(cm, id) == "openas" {
                return Some(pos);
            }
        }
    }
    None
}

/// Show the enhanced native Windows shell context menu for the selected items in `frame_hwnd`.
/// Returns `true` if handled, `false` to fall back to `DefSubclassProc`.
fn show_selection_context_menu(view_hwnd: HWND, frame_hwnd: HWND, wp: WPARAM, lp: LPARAM) -> bool {
    // Let native DefView handle right-clicks on column headers or active rename EDIT boxes.
    let target = HWND(wp.0 as *mut c_void);
    if class_name(target).eq_ignore_ascii_case("SysHeader32") {
        return false;
    }
    let focused = unsafe { GetFocus() };
    if class_name(focused).eq_ignore_ascii_case("Edit") {
        return false;
    }

    let Some(w) = fm_win_of(frame_hwnd) else { return false };
    let dark = w.dark;
    let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) else { return false };
    let Ok(fv2) = sv.cast::<IFolderView2>() else { return false };
    let Ok(psia) = (unsafe { fv2.GetSelection(false) }) else { return false };
    let count = unsafe { psia.GetCount() }.unwrap_or(0);
    if count == 0 {
        return false; // Folder background click: keep native DefView background menu.
    }

    let Ok(cm) = (unsafe { psia.BindToHandler::<_, IContextMenu>(None::<&IBindCtx>, &BHID_SFUIObject) }) else {
        return false;
    };

    // Determine single selected file path (for accurate "Open with" enrichment).
    let single_file: Option<PathBuf> = if count == 1 {
        unsafe { psia.GetItemAt(0) }
            .ok()
            .and_then(|it| fs_path(&it))
            .filter(|p| p.is_file())
    } else {
        None
    };

    // Bind view site so shell commands (Open, Cut, Copy, Properties, etc.) work identically to Explorer.
    let site = cm.cast::<IObjectWithSite>().ok();
    if let Some(s) = site.as_ref() {
        let _ = unsafe { s.SetSite(&sv) };
    }

    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        if let Some(s) = site {
            let _ = unsafe { s.SetSite(None::<&windows::core::IUnknown>) };
        }
        return false;
    };

    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    let mut flags = CMF_NORMAL | CMF_CANRENAME;
    if shift {
        flags |= CMF_EXTENDEDVERBS;
    }
    if unsafe { cm.QueryContextMenu(menu, 0, CM_FIRST, CM_LAST, flags) }.is_err() {
        let _ = unsafe { DestroyMenu(menu) };
        if let Some(s) = site {
            let _ = unsafe { s.SetSite(None::<&windows::core::IUnknown>) };
        }
        return false;
    }

    // Upgrade or insert the "Open with" submenu for single files.
    let dpi = unsafe { GetDpiForWindow(frame_hwnd) }.max(96) as i32;
    let icon_px = (16 * dpi) / 96;
    let mut ow_opt: Option<OpenWithMenu> = None;
    if let Some(ref fp) = single_file {
        if let Some(ow) = openwith::build_submenu(fp, icon_px) {
            let title = to_wide_z("Open wit&h");
            if let Some(slot) = find_openwith_slot(&cm, menu) {
                let _ = unsafe { DeleteMenu(menu, slot, MF_BYPOSITION) };
                let _ = unsafe { InsertMenuW(menu, slot, MF_BYPOSITION | MF_POPUP, ow.menu.0 as usize, pcw(&title)) };
            } else {
                // Insert right after the default Open verb (index 1, or 0 if menu is empty).
                let pos = if unsafe { GetMenuItemCount(Some(menu)) } > 0 { 1 } else { 0 };
                let _ = unsafe { InsertMenuW(menu, pos, MF_BYPOSITION | MF_POPUP, ow.menu.0 as usize, pcw(&title)) };
            }
            ow_opt = Some(ow);
        }
    }

    // Resolve popup position (handle Shift+F10 / Apps key where lp == -1).
    let mut pt = POINT { x: (lp.0 as i32) as i16 as i32, y: ((lp.0 as i32) >> 16) as i16 as i32 };
    if pt.x == -1 && pt.y == -1 {
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(view_hwnd, &mut rc) }.is_ok() {
            pt = POINT { x: rc.left + 48, y: rc.top + 48 };
            if let Ok(fi) = unsafe { fv2.GetFocusedItem() } {
                if let Ok(pidl) = unsafe { fv2.Item(fi) } {
                    if let Ok(mut p) = unsafe { fv2.GetItemPosition(pidl) } {
                        p.x += 24;
                        p.y += 24;
                        let _ = unsafe { ClientToScreen(view_hwnd, &mut p) };
                        pt = p;
                    }
                    unsafe { CoTaskMemFree(Some(pidl as *const c_void)) };
                }
            }
        } else {
            let _ = unsafe { GetCursorPos(&mut pt) };
        }
    }

    crate::app_frame::menu_theme(dark);

    ACTIVE_CTX.with(|c| {
        *c.borrow_mut() = Some(ActiveCtx {
            cm: cm.clone(),
            ow_menu: ow_opt.as_ref().map(|o| o.menu),
            ow_more: ow_opt.as_ref().and_then(|o| o.more_menu),
        });
    });

    let cmd = unsafe {
        TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN).0,
            pt.x,
            pt.y,
            view_hwnd,
            None,
        )
    }
    .0 as u32;

    ACTIVE_CTX.with(|c| *c.borrow_mut() = None);

    // Prepare IDataObject before releasing selection/menu if an OpenWith command was chosen.
    let data_obj = if cmd >= OW_CMD_FIRST {
        unsafe { psia.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }.ok()
    } else {
        None
    };

    if cmd == OW_CMD_CHOOSE {
        if let Some(ref fp) = single_file {
            let _ = unsafe { DestroyMenu(menu) };
            if let Some(mut ow) = ow_opt {
                ow.cleanup_bitmaps();
            }
            if let Some(s) = site {
                let _ = unsafe { s.SetSite(None::<&windows::core::IUnknown>) };
            }
            openwith::show_dialog(frame_hwnd, fp, data_obj);
            return true;
        }
    } else if cmd >= OW_CMD_FIRST && cmd < OW_CMD_CHOOSE {
        let idx = (cmd - OW_CMD_FIRST) as usize;
        if let (Some(ref fp), Some(ref ow)) = (&single_file, &ow_opt) {
            if let Some(app) = ow.handlers.get(idx) {
                let _ = openwith::invoke_handler(frame_hwnd, app, data_obj.as_ref(), fp);
            }
        }
    } else if cmd >= CM_FIRST && cmd <= CM_LAST {
        let verb = command_verb(&cm, cmd);
        if verb == "openas" {
            if let Some(ref fp) = single_file {
                let pdo = unsafe { psia.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }.ok();
                let _ = unsafe { DestroyMenu(menu) };
                if let Some(mut ow) = ow_opt {
                    ow.cleanup_bitmaps();
                }
                if let Some(s) = site {
                    let _ = unsafe { s.SetSite(None::<&windows::core::IUnknown>) };
                }
                openwith::show_dialog(frame_hwnd, fp, pdo);
                return true;
            }
        } else if verb == "open" && single_file.as_ref().is_some_and(|fp| crate::apps::open_file(&fp.to_string_lossy())) {
            // Handled by enabled AetherRS replacement app (Photos / Media Player / Notepad).
        } else if verb == "open" && single_file.as_ref().is_some_and(|fp| !openwith::has_default_assoc(fp)) {
            if let Some(ref fp) = single_file {
                let pdo = unsafe { psia.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }.ok();
                let _ = unsafe { DestroyMenu(menu) };
                if let Some(mut ow) = ow_opt {
                    ow.cleanup_bitmaps();
                }
                if let Some(s) = site {
                    let _ = unsafe { s.SetSite(None::<&windows::core::IUnknown>) };
                }
                openwith::show_dialog(frame_hwnd, fp, pdo);
                return true;
            }
        } else if verb == "rename" {
            // Trigger inline rename directly on the focused item (matching native DefView).
            if let Ok(fi) = unsafe { fv2.GetFocusedItem() } {
                let _ = unsafe { fv2.SelectItem(fi, SVSI_EDIT.0 as u32) };
            }
        } else {
            let mut ici: CMINVOKECOMMANDINFOEX = unsafe { std::mem::zeroed() };
            ici.cbSize = std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32;
            ici.fMask = CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE;
            ici.hwnd = frame_hwnd;
            ici.lpVerb = PCSTR((cmd - CM_FIRST) as usize as *const u8);
            ici.lpVerbW = PCWSTR((cmd - CM_FIRST) as usize as *const u16);
            ici.nShow = SW_SHOWNORMAL.0;
            ici.ptInvoke = pt;
            let _ = unsafe { cm.InvokeCommand(&ici as *const CMINVOKECOMMANDINFOEX as *const _) };
        }
    }

    let _ = unsafe { DestroyMenu(menu) };
    if let Some(mut ow) = ow_opt {
        ow.cleanup_bitmaps();
    }
    if let Some(s) = site {
        let _ = unsafe { s.SetSite(None::<&windows::core::IUnknown>) };
    }
    true
}

fn forward_menu_msg(m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if !matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        return None;
    }
    let (cm, skip) = ACTIVE_CTX.with(|c| {
        let b = c.borrow();
        let ctx = b.as_ref()?;
        let hm = HMENU(wp.0 as *mut c_void);
        let skip = m == WM_INITMENUPOPUP && (ctx.ow_menu == Some(hm) || ctx.ow_more == Some(hm));
        Some((ctx.cm.clone(), skip))
    })?;
    if skip {
        return Some(LRESULT(0));
    }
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

unsafe extern "system" fn defview_subclass(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    ref_data: usize,
) -> LRESULT {
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(defview_subclass), uid);
        }
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => {
            if let Some(r) = forward_menu_msg(msg, wp, lp) {
                return r;
            }
        }
        WM_CONTEXTMENU => {
            let frame = HWND(ref_data as *mut c_void);
            if show_selection_context_menu(h, frame, wp, lp) {
                return LRESULT(0);
            }
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}
