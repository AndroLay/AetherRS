//! What can be done with the icons and the desktop: the menu of an icon with the entries of Windows and other programs
//! (`foreign_menu`), paste, new, open.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::time::Instant;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IDataObject};
use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
use windows::Win32::UI::Shell::{
    CLSID_NewMenu, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, FOLDERID_Desktop, IContextMenu, IContextMenu2,
    IContextMenu3, ILFree, IShellExtInit, KF_FLAG_DEFAULT, SHEmptyRecycleBinW, SHGetKnownFolderIDList,
    SHGetKnownFolderPath,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::core::PCSTR;
use aether_shell_core::links::menu_link::What;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DIR, SHELL_MODE};
use aether_shell_core::links::foreign_menu::NoMenu;
use crate::shell::open::shell_open;
use super::icons::{desk_icons_reload, schedule_reload};
use super::items::user_desktop_dir;
use super::rename::begin_rename;
use super::selection::{pidl_bytes, selected_indices, selected_items};
use super::state::{desk_hwnd, state, state_mut};

/// Ids of the shell menu's commands (idCmdFirst..idCmdLast).
/// Menu ids for "New" on the desktop background (CLSID_NewMenu).
const NEW_FIRST: u32 = 0x1000;
const NEW_LAST: u32 = 0x1FFF;
// CMF_* and CMIC_MASK_*
const CMF_NORMAL: u32 = 0;
const CMF_CANRENAME: u32 = 0x10;
const CMF_EXTENDEDVERBS: u32 = 0x100;
const CMIC_MASK_UNICODE: u32 = 0x4000;
const CMIC_MASK_SHIFT_DOWN: u32 = 0x1000_0000;
const CMIC_MASK_CONTROL_DOWN: u32 = 0x4000_0000;
const CMIC_MASK_PTINVOKE: u32 = 0x2000_0000;
const CF_HDROP: u32 = 15;

thread_local! {
    /// The shell menu that is open; menu messages are passed to it (Open with, Send to, New).
    static ACTIVE_CM: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
}

/// desk_proc passes WM_INITMENUPOPUP/DRAWITEM/MEASUREITEM/MENUCHAR here while a shell menu is open.
pub(super) fn menu_msg(m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if !matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        return None;
    }
    let cm = ACTIVE_CM.with(|c| c.borrow().clone())?;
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

/// Shows a menu while its messages are passed on (the shell's submenus are filled on WM_INITMENUPOPUP). Gives the id.
fn track_shell_menu(hm: HMENU, pt: POINT, cm: Option<IContextMenu>) -> i32 {
    let h = desk_hwnd();
    ACTIVE_CM.with(|c| *c.borrow_mut() = cm);
    let id = crate::shell::menu::track_menu_ex(
        hm,
        h,
        pt,
        (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN).0,
    );
    ACTIVE_CM.with(|c| *c.borrow_mut() = None);
    id
}

fn key_mods() -> u32 {
    let mut f = 0;
    // SAFETY: GetKeyState takes no pointers.
    unsafe {
        if GetKeyState(VK_SHIFT.0 as i32) < 0 {
            f |= CMIC_MASK_SHIFT_DOWN;
        }
        if GetKeyState(VK_CONTROL.0 as i32) < 0 {
            f |= CMIC_MASK_CONTROL_DOWN;
        }
    }
    f
}

fn invoke_id(cm: &IContextMenu, id: usize, pt: Option<POINT>) -> bool {
    let mut ici: CMINVOKECOMMANDINFOEX = unsafe { zeroed() };
    ici.cbSize = size_of::<CMINVOKECOMMANDINFOEX>() as u32;
    ici.fMask = CMIC_MASK_UNICODE | key_mods() | if pt.is_some() { CMIC_MASK_PTINVOKE } else { 0 };
    ici.hwnd = desk_hwnd();
    ici.lpVerb = PCSTR(id as *const u8);
    ici.lpVerbW = PCWSTR(id as *const u16);
    ici.nShow = SW_SHOWNORMAL.0;
    if let Some(p) = pt {
        ici.ptInvoke = p;
    }
    // SAFETY: CMINVOKECOMMANDINFOEX starts with CMINVOKECOMMANDINFO; cbSize tells that it is the EX version.
    unsafe { cm.InvokeCommand(&ici as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO) }.is_ok()
}

/// Runs a verb on the selection (delete, copy, cut, properties) without showing a menu.
pub(super) fn verb_on_selection(verb: &str) {
    if let Some(what) = selected_items() {
        aether_shell_core::links::foreign_menu::verb(what, verb);
    }
}

/// The right-click menu of the selected icons: what Windows and other programs offer. "Rename" and "Open" are handled
/// here, everything else by the menu helper.
pub(super) fn item_menu(pt: POINT, extended: bool) {
    let Some(what) = selected_items() else { return };
    let flags = CMF_NORMAL | CMF_CANRENAME | if extended { CMF_EXTENDEDVERBS } else { 0 };
    let asked = aether_shell_core::links::foreign_menu::ask(what, flags);
    let (_open, entries) = match asked.wait(std::time::Duration::from_secs(8)) {
        Ok(menu) => menu,
        Err(NoMenu::Replaced) => return,
        Err(NoMenu::Failed) => return crate::shell::toast::hk_toast("The menu could not be opened. Please try again", 0xE7BA),
    };
    // SAFETY: a new menu, destroyed below.
    let Ok(hm) = (unsafe { CreatePopupMenu() }) else { return };
    aether_shell_core::links::foreign_menu::fill(hm, &entries);
    let cmd = track_shell_menu(hm, pt, None);
    let _ = unsafe { DestroyMenu(hm) };
    let Ok(id @ 1..) = u32::try_from(cmd) else { return };
    // The commands of a submenu came later; none of them is handled here.
    let verb = entries.iter().find(|e| e.id == id).map(|e| e.verb.clone()).unwrap_or_default();
    let sel = selected_indices();
    match verb.as_str() {
        "rename" => {
            let f = state().focus;
            let i = if f >= 0 && sel.contains(&(f as usize)) { Some(f as usize) } else { sel.first().copied() };
            if let Some(i) = i {
                begin_rename(i);
            }
        }
        // Folders open in aetherfiles (there is no Explorer in shell mode).
        "open" | "explore" | "opennewwindow" if sel.len() == 1 && state().icons[sel[0]].is_folder() => {
            open_icon(sel[0]);
        }
        "open" if sel.len() == 1 && SHELL_MODE.get() && !state().icons[sel[0]].is_folder() => {
            open_icon(sel[0]);
        }
        "openas" if sel.len() == 1 && !state().icons[sel[0]].is_folder() => {
            let p = state().icons[sel[0]].path.clone();
            let exe = format!("{}\\aetherfiles.exe", DIR.borrow());
            if !p.is_empty()
                && std::path::Path::new(&exe).is_file()
                && std::process::Command::new(&exe).args(["--openwith-pick", &p]).spawn().is_ok()
            {
                return;
            }
            aether_shell_core::links::foreign_menu::run(id, pt);
        }
        _ => {
            aether_shell_core::links::foreign_menu::run(id, pt);
        }
    }
}

/// Desktop background context menu: opens our Windows 11-style Direct2D/Mica Fluent Context Menu.
pub fn desk_background_menu(pt: POINT) {
    super::menu::desk_menu_open(pt);
}

pub(super) fn can_paste() -> bool {
    // SAFETY: no pointers.
    unsafe {
        let idl = RegisterClipboardFormatW(w!("Shell IDList Array"));
        IsClipboardFormatAvailable(CF_HDROP).is_ok() || (idl != 0 && IsClipboardFormatAvailable(idl).is_ok())
    }
}

pub(super) fn paste(verb: &str) {
    aether_shell_core::links::foreign_menu::verb(What::Desktop, verb);
}

pub fn desk_paste(shortcut: bool) {
    paste(if shortcut { "pastelink" } else { "paste" });
}

/// The "New" menu (CLSID_NewMenu) for the user's Desktop folder.
fn new_menu() -> Option<IContextMenu> {
    // SAFETY: an in-process COM object; the folder's pidl is freed after Initialize (NewMenu copies it).
    unsafe {
        let cm: IContextMenu = CoCreateInstance(&CLSID_NewMenu, None::<&IUnknown>, CLSCTX_INPROC_SERVER).ok()?;
        let abs = SHGetKnownFolderIDList(&FOLDERID_Desktop, 0, None).ok()?;
        if let Ok(init) = cm.cast::<IShellExtInit>() {
            let _ = init.Initialize(Some(abs as *const ITEMIDLIST), None::<&IDataObject>, None);
        }
        ILFree(Some(abs));
        Some(cm)
    }
}

/// Fallback: open the native Windows shell `NewMenu` popup for third-party file templates.
pub fn desk_open_classic_new_menu(pt: POINT) {
    let Some(cm) = new_menu() else { return };
    let Ok(hm) = (unsafe { CreatePopupMenu() }) else { return };
    let added = unsafe { cm.QueryContextMenu(hm, 0, NEW_FIRST, NEW_LAST, CMF_NORMAL).is_ok() };
    if added {
        let c = track_shell_menu(hm, pt, Some(cm.clone()));
        let _ = unsafe { DestroyMenu(hm) };
        if c >= NEW_FIRST as i32 && c <= NEW_LAST as i32 {
            state_mut().pending_new = Some(Instant::now());
            let _ = invoke_id(&cm, (c as u32 - NEW_FIRST) as usize, Some(pt));
        }
    } else {
        let _ = unsafe { DestroyMenu(hm) };
    }
}

/// Create a new Folder or Text Document directly on the user's Desktop and trigger inline rename.
pub fn desk_create_new_item(is_folder: bool) {
    let base_dir = user_desktop_dir();
    if base_dir.is_empty() {
        return;
    }
    let dir = std::path::Path::new(&base_dir);
    let mut chosen = None;
    for n in 1..=999 {
        let name = if is_folder {
            if n == 1 { "New folder".to_string() } else { format!("New folder ({n})") }
        } else if n == 1 {
            "New Text Document.txt".to_string()
        } else {
            format!("New Text Document ({n}).txt")
        };
        let cand = dir.join(&name);
        if !cand.exists() {
            chosen = Some(cand);
            break;
        }
    }
    let Some(path) = chosen else { return };
    let ok = if is_folder {
        std::fs::create_dir(&path).is_ok()
    } else {
        std::fs::write(&path, b"").is_ok()
    };
    if ok {
        state_mut().rename_path = Some(path.to_string_lossy().into_owned());
        desk_icons_reload();
    }
}

/// Launch the native Windows "Create Shortcut" wizard targeting the Desktop folder.
pub fn desk_create_shortcut_wizard() {
    let dir = user_desktop_dir();
    if dir.is_empty() {
        return;
    }
    let _ = std::process::Command::new("rundll32.exe")
        .args(["appwiz.cpl,NewLinkHere", &dir])
        .spawn();
}

pub(super) fn open_desktop_terminal() {
    let desktop_dir = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)
            .ok()
            .map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const c_void));
                s
            })
            .unwrap_or_default()
    };
    let dir_arg = if desktop_dir.is_empty() { ".".to_string() } else { desktop_dir };
    let _ = aether_shell_core::programs::terminal_shell::open_external(None, &dir_arg);
}

/// Empties the Recycle Bin. Flags 0: Windows shows its own question and progress.
pub fn desk_recycle_empty() {
    let h = desk_hwnd();
    let owner = (!h.0.is_null()).then_some(h);
    // SAFETY: a null root means every drive.
    let r = unsafe { SHEmptyRecycleBinW(owner, PCWSTR::null(), 0) };
    log(&format!("desk: empty Recycle Bin -> {}", if r.is_ok() { "ok" } else { "cancelled or failed" }));
    schedule_reload(200);
}

pub(super) fn open_icon(i: usize) {
    let (path, folder) = {
        let st = state();
        let Some(ic) = st.icons.get(i) else { return };
        (ic.path.clone(), ic.is_folder())
    };
    if folder {
        // Folders (also virtual ones: This PC, Recycle Bin) are opened by aetherfiles, without Explorer.
        let p = match path.strip_prefix("::") {
            Some(rest) => format!("shell:::{rest}"),
            None => path,
        };
        crate::shell::open::open_folder_window(&p);
    } else if !path.starts_with("::") {
        let p = std::path::Path::new(&path);
        let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
        let is_direct_exec = matches!(
            ext.as_str(),
            "" | "exe" | "lnk" | "bat" | "cmd" | "com" | "msi" | "msc" | "cpl" | "url" | "ps1" | "scr"
        );
        if SHELL_MODE.get() && p.is_file() && !is_direct_exec {
            let exe = format!("{}\\aetherfiles.exe", DIR.borrow());
            if std::path::Path::new(&exe).is_file()
                && std::process::Command::new(&exe).args(["--open", &path]).spawn().is_ok()
            {
                return;
            }
        }
        shell_open(&path);
    } else {
        // A virtual item that isn't a folder (e.g. Control Panel): the default verb of its shell menu.
        let item = state().icons.get(i).filter(|i| !i.pidl.is_null()).map(|i| pidl_bytes(i.pidl));
        if let Some(item) = item {
            aether_shell_core::links::foreign_menu::verb(What::Items(vec![item]), "");
        }
    }
}
